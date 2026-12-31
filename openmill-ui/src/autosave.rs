//! Background autosave + crash recovery.
//!
//! Writes the current `Job` to a known path on a fixed interval. Writes are
//! atomic (write-to-temp, rename) so a crash mid-write can never produce a
//! truncated file. Startup tries the portable bundle before legacy JSON.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use crate::bundle::{self, ModelBlob};
use openmill_core::Job;

/// How often to attempt an autosave write. Cheap on a small job.
pub const INTERVAL_SECS: u64 = 30;

/// File name for the autosave; lives in [`autosave_dir`].
const FILE_NAME: &str = "autosave.omp";

pub struct Autosave {
    last_attempt: Instant,
    saved_job: Option<Vec<u8>>,
    recovered_job: Option<Vec<u8>>,
    dir: PathBuf,
    claimed: std::collections::BTreeMap<PathBuf, Stamp>,
    unreadable: Option<Stamp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp(SystemTime, u64);

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let metadata = path.metadata()?;
    Ok(Stamp(metadata.modified()?, metadata.len()))
}

impl Autosave {
    pub fn new(job: &Job) -> Self {
        Self {
            // Start with `now` so we don't write on the very first frame.
            last_attempt: Instant::now(),
            saved_job: serde_json::to_vec(job).ok(),
            recovered_job: None,
            dir: autosave_dir(),
            claimed: Default::default(),
            unreadable: None,
        }
    }

    /// Call each frame. Writes to disk only when the interval has elapsed
    /// AND the job differs from the last successful write.
    #[allow(dead_code)]
    pub fn tick(
        &mut self,
        job: &Job,
        model: Option<&ModelBlob>,
    ) -> anyhow::Result<Option<PathBuf>> {
        self.tick_with_stock(job, model, None)
    }

    /// Call each frame, embedding both the optional model and optional mesh stock blob.
    pub fn tick_with_stock(
        &mut self,
        job: &Job,
        model: Option<&ModelBlob>,
        stock: Option<&ModelBlob>,
    ) -> anyhow::Result<Option<PathBuf>> {
        if self.last_attempt.elapsed().as_secs() < INTERVAL_SECS {
            return Ok(None);
        }
        self.last_attempt = Instant::now();

        let bytes = serde_json::to_vec(job)?;
        if self.saved_job.as_ref() == Some(&bytes) {
            if self.recovered_job.take().is_some() {
                self.clear();
            }
            return Ok(None);
        }
        if self.recovered_job.as_ref() == Some(&bytes) {
            return Ok(None);
        }
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(FILE_NAME);
        if path.try_exists()? {
            let current = stamp(&path)?;
            if self.unreadable == Some(current) {
                // Preserve even a newer-format or temporarily unreadable file.
                // Do this only when a new autosave actually needs the slot.
                let backup = self.dir.join(format!(
                    "autosave-preserved-{}.omp", openmill_core::job::new_entity_id()
                ));
                if std::fs::hard_link(&path, &backup).is_err() {
                    let mut output = std::fs::File::create_new(&backup)?;
                    std::io::copy(&mut std::fs::File::open(&path)?, &mut output)?;
                    output.sync_all()?;
                }
                self.claimed.insert(path.clone(), current);
                self.unreadable = None;
            }
            anyhow::ensure!(
                self.claimed.get(&path) == Some(&current),
                "Autosave changed outside this session. Save your project as a separate OMP."
            );
        }
        bundle::save_bundle_with_stock(&path, job, model, stock)?;
        self.claimed.insert(path.clone(), stamp(&path)?);
        self.recovered_job = Some(bytes);
        Ok(Some(path))
    }

    pub fn is_dirty(&self, job: &Job) -> bool {
        self.saved_job.is_none() || serde_json::to_vec(job).ok().as_ref() != self.saved_job.as_ref()
    }

    pub fn mark_recovered(&mut self, job: &Job) {
        self.saved_job = None;
        self.recovered_job = serde_json::to_vec(job).ok();
    }

    pub fn mark_saved(&mut self, job: &Job) {
        self.clear();
        self.last_attempt = Instant::now();
        self.recovered_job = None;
        self.saved_job = serde_json::to_vec(job).ok();
    }

    /// Only clear files successfully read or written by this session.
    pub fn clear(&mut self) {
        self.claimed.retain(|path, expected| {
            stamp(path).ok() == Some(*expected) && std::fs::remove_file(path).is_err()
        });
    }
}

/// Recovery payload found at startup.
pub struct Recovery {
    pub job: Job,
    pub modified: Option<SystemTime>,
    pub model_blob: Option<ModelBlob>,
    pub model: Option<openmill_core::WorkpieceModel>,
    #[allow(dead_code)]
    pub stock_blob: Option<ModelBlob>,
    #[allow(dead_code)]
    pub stock_mesh: Option<std::sync::Arc<parry3d::shape::TriMesh>>,
}

impl Autosave {
    pub fn load_recovery(&mut self, log: &mut Vec<String>) -> Option<Recovery> {
        for name in [FILE_NAME, "autosave.json"] {
            let path = self.dir.join(name);
            let before = match stamp(&path) {
                Ok(value) => value,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    log.push(format!("Cannot inspect {}: {error}", path.display()));
                    continue;
                }
            };
            let result = if name == FILE_NAME {
                bundle::load_bundle(&path)
            } else {
                bundle::load_json_job(&path)
            };
            match result {
                Ok(loaded) => {
                    self.claimed.insert(path, before);
                    return Some(Recovery {
                        job: loaded.job,
                        model_blob: loaded.model_blob,
                        model: loaded.model,
                        stock_blob: loaded.stock_blob,
                        stock_mesh: loaded.stock_mesh,
                        modified: Some(before.0),
                    });
                }
                Err(error) => {
                    if name == FILE_NAME {
                        self.unreadable = Some(before);
                    }
                    log.push(format!(
                        "Cannot recover {}: {error:#}. Check this file or autosave-preserved-*.omp in the same folder.",
                        path.display()
                    ));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isolated(dir: &Path) -> Autosave {
        let mut autosave = Autosave::new(&Job::default());
        autosave.dir = dir.to_owned();
        autosave
    }

    fn due(autosave: &mut Autosave) {
        autosave.last_attempt = Instant::now() - std::time::Duration::from_secs(INTERVAL_SECS);
    }

    #[test]
    fn failed_recovery_preserves_original_and_uses_valid_legacy_model() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, b"incomplete archive").unwrap();
        let mut job = Job::default();
        job.model_path = Some("old.stl".into());
        job.model_source_id = Some("old-source".into());
        std::fs::write(dir.path().join("old.stl"),
            include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl")).unwrap();
        std::fs::write(path.with_extension("json"), serde_json::to_vec(&job).unwrap()).unwrap();
        let mut a = isolated(dir.path());
        let mut log = vec![];
        let mut restored = a.load_recovery(&mut log).unwrap();
        assert!(restored.model.is_some());
        assert!(log[0].contains("autosave.omp"));
        a.mark_recovered(&restored.job);
        assert!(a.is_dirty(&restored.job));
        due(&mut a);
        assert!(a.tick(&restored.job, restored.model_blob.as_ref()).unwrap().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), b"incomplete archive");
        restored.job.name = "restored".into();
        due(&mut a);
        a.tick(&restored.job, restored.model_blob.as_ref()).unwrap();
        assert_eq!(bundle::load_bundle(&path).unwrap().job.name, "restored");
        a.mark_saved(&restored.job);
        assert!(!path.exists() && !path.with_extension("json").exists());
        let backup = dir.path().read_dir().unwrap().flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with("autosave-preserved-"))
            .unwrap();
        assert_eq!(std::fs::read(backup.path()).unwrap(), b"incomplete archive");
    }

    #[test]
    fn another_sessions_autosave_is_neither_erased_nor_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut a = isolated(dir.path());
        let mut job = Job::default();
        due(&mut a);
        a.tick(&job, None).unwrap();
        std::fs::write(&path, b"other session").unwrap();
        job.name.push('X');
        due(&mut a);
        assert!(a.tick(&job, None).is_err());
        a.mark_saved(&job);
        assert_eq!(std::fs::read(&path).unwrap(), b"other session");
    }

    #[test]
    fn portable_recovery_restores_model_after_original_source_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autosave.omp");
        let mut job = Job::default();
        job.model_path = Some("deleted/model.stl".into());
        job.model_position = [7., 8., 9.];
        let blob = ModelBlob {
            filename: "model.stl".into(),
            ext: "stl".into(),
            bytes: include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl").to_vec(),
        };
        bundle::save_bundle(&path, &job, Some(&blob)).unwrap();
        let recovery = isolated(dir.path()).load_recovery(&mut vec![]).unwrap();
        assert_eq!(recovery.job.model_position, [7., 8., 9.]);
        assert_eq!(recovery.model_blob.unwrap().bytes, blob.bytes);
        assert!(recovery.model.is_some());
    }
    #[test]
    fn legacy_json_recovery_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autosave.omp");
        let job = Job::default();
        std::fs::write(
            path.with_extension("json"),
            serde_json::to_vec(&job).unwrap(),
        )
        .unwrap();
        let recovery = isolated(dir.path()).load_recovery(&mut vec![]).unwrap();
        assert_eq!(recovery.job.document_id, job.document_id);
    }
}

/// Per-OS config directory: `%APPDATA%/OpenMill` on Windows,
/// `~/Library/Application Support/OpenMill` on macOS, `$XDG_CONFIG_HOME` or
/// `~/.config/OpenMill` on Linux. Falls back to the system temp dir.
pub fn config_dir() -> PathBuf {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    let base = base.unwrap_or_else(std::env::temp_dir);
    base.join("OpenMill")
}

fn autosave_dir() -> PathBuf {
    config_dir()
}

/// Human-friendly relative timestamp ("just now", "5 minutes ago", "2h ago").
pub fn relative_age(t: SystemTime) -> String {
    let dur = SystemTime::now().duration_since(t).unwrap_or_default();
    let s = dur.as_secs();
    if s < 60 {
        "just now".into()
    } else if s < 3600 {
        format!("{} min ago", s / 60)
    } else if s < 86400 {
        format!("{}h {}m ago", s / 3600, (s % 3600) / 60)
    } else {
        format!("{} day(s) ago", s / 86400)
    }
}
