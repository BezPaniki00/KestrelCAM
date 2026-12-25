//! STEP import through the Open CASCADE CAD kernel in an isolated Python process.
//! The CAM engine continues to consume a tessellated mesh, in millimetres.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::WorkpieceModel;

const ADAPTER: &str = include_str!("step_mesh.py");
pub const MAX_STEP_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepSolid {
    pub id: u32,
    pub name: String,
    pub color_rgb: Option<[u8; 3]>,
    pub face_count: usize,
    pub triangle_count: usize,
}

#[derive(Deserialize, Default)]
struct StepFaceMeta {
    #[serde(default)]
    area_mm2: Option<f64>,
    #[serde(default)]
    axis_or_normal: Option<[f64; 3]>,
    #[serde(default)]
    origin_mm: Option<[f64; 3]>,
    #[serde(default)]
    radius_mm: Option<f64>,
}

#[derive(Deserialize)]
struct StepTreeFile {
    #[serde(default)]
    solids: Vec<StepSolid>,
    #[serde(default)]
    face_colors: Vec<Option<[u8; 3]>>,
    #[serde(default)]
    face_meta: Vec<StepFaceMeta>,
}

#[derive(Clone, Debug)]
pub struct StepFace {
    pub id: u32,
    pub solid: Option<u32>,
    pub surface: &'static str,
    pub color_rgb: Option<[u8; 3]>,
    pub triangles: std::ops::Range<usize>,
    pub area_mm2: Option<f64>,
    pub axis_or_normal: Option<[f64; 3]>,
    pub origin_mm: Option<[f64; 3]>,
    pub radius_mm: Option<f64>,
}

fn decode_faces(bytes: &[u8], retained: &[bool]) -> Result<Vec<StepFace>> {
    let mut faces = Vec::new();
    let mut raw = 0usize;
    let mut kept = 0usize;
    ensure!(bytes.len() % 9 == 0, "Incomplete STEP face record");
    for (index, record) in bytes.chunks_exact(9).enumerate() {
        let count = u32::from_le_bytes(record[..4].try_into().unwrap()) as usize;
        let solid = u32::from_le_bytes(record[4..8].try_into().unwrap());
        ensure!(
            count > 0 && count <= retained.len() - raw,
            "Invalid STEP face range"
        );
        let start = kept;
        kept += retained[raw..raw + count].iter().filter(|&&b| b).count();
        raw += count;
        let surface = [
            "Other", "Plane", "Cylinder", "Cone", "Sphere", "Torus", "B-Spline", "Bézier",
        ]
        .get(record[8] as usize)
        .context("Unknown STEP surface code")?;
        faces.push(StepFace {
            id: index as u32 + 1,
            solid: (solid != 0).then_some(solid),
            surface,
            color_rgb: None,
            triangles: start..kept,
            area_mm2: None,
            axis_or_normal: None,
            origin_mm: None,
            radius_mm: None,
        });
    }
    ensure!(
        raw == retained.len(),
        "STEP face index does not cover the mesh"
    );
    Ok(faces)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepImportOptions {
    /// Absolute chordal deflection in mm (not relative to part size).
    pub linear_deflection: f64,
    /// Angular deflection in radians.
    pub angular_deflection: f64,
    pub max_triangles: u32,
    /// Run Open CASCADE `ShapeFix_Shape` before tessellation and face extraction.
    #[serde(default)]
    pub heal_geometry: bool,
}

impl Default for StepImportOptions {
    fn default() -> Self {
        Self {
            linear_deflection: 0.05,
            angular_deflection: 0.2,
            max_triangles: 2_000_000,
            heal_geometry: false,
        }
    }
}

impl StepImportOptions {
    pub fn validate(self) -> Result<()> {
        ensure!(
            self.linear_deflection.is_finite() && self.linear_deflection >= 0.0001,
            "STEP linear deflection must be finite and >= 0.0001 mm"
        );
        ensure!(
            self.angular_deflection.is_finite()
                && (0.001..=std::f64::consts::PI).contains(&self.angular_deflection),
            "STEP angular deflection must be between 0.001 and pi radians"
        );
        ensure!(
            (1..=2_000_000).contains(&self.max_triangles),
            "STEP triangle limit must be between 1 and 2000000"
        );
        Ok(())
    }
}

pub fn import_step(path: &Path) -> Result<WorkpieceModel> {
    import_step_with_options(path, StepImportOptions::default())
}

pub fn import_step_with_options(path: &Path, options: StepImportOptions) -> Result<WorkpieceModel> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("Cannot open STEP: {}", path.display()))?;
    import_step_reader_with_options(file, options)
        .with_context(|| format!("Failed to import STEP: {}", path.display()))
}

pub fn import_step_reader(reader: impl Read) -> Result<WorkpieceModel> {
    import_step_reader_with_options(reader, StepImportOptions::default())
}

pub fn import_step_reader_with_options(
    reader: impl Read,
    options: StepImportOptions,
) -> Result<WorkpieceModel> {
    let never_cancel = AtomicBool::new(false);
    import_step_reader_cancellable(reader, options, &never_cancel, None)
}

/// Import STEP geometry with cooperative cancellation and optional timeout.
/// When cancelled or timed out, the isolated Open CASCADE child process is
/// terminated immediately and its temporary working directory is cleaned up.
pub fn import_step_reader_cancellable(
    reader: impl Read,
    options: StepImportOptions,
    cancel: &AtomicBool,
    timeout: Option<Duration>,
) -> Result<WorkpieceModel> {
    options.validate()?;
    ensure!(!cancel.load(Ordering::Relaxed), "STEP import cancelled");
    // Unique directory per call: safe for parallel imports and OMP byte readers.
    let temp = tempfile::Builder::new()
        .prefix("openmill-step-")
        .tempdir()
        .context("Create STEP work directory")?;
    let source = temp.path().join("model.step");
    let mesh = temp.path().join("model.stl");
    // The UI already owns the source bytes for OMP. Stream them into the
    // temporary file instead of making a second copy of the input in RAM.
    {
        let mut out = std::fs::File::create(&source).context("Stage STEP source")?;
        let mut input = reader.take(MAX_STEP_BYTES + 1);
        let mut chunk = [0u8; 65536];
        let mut total = 0u64;
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "STEP import cancelled");
            let n = match input.read(&mut chunk) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                result => result.context("Read STEP input")?,
            };
            if n == 0 {
                break;
            }
            total += n as u64;
            ensure!(
                total <= MAX_STEP_BYTES,
                "STEP file exceeds the 256 MiB input limit"
            );
            out.write_all(&chunk[..n]).context("Stage STEP source")?;
        }
        ensure!(total > 0, "STEP file is empty");
        ensure!(!cancel.load(Ordering::Relaxed), "STEP import cancelled");
    }
    let python = step_python();
    let mut command = Command::new(&python);
    command
        .arg("-I")
        .arg("-c")
        .arg(ADAPTER)
        .arg(&source)
        .arg(&mesh)
        .arg(options.linear_deflection.to_string())
        .arg(options.angular_deflection.to_string())
        .arg(options.max_triangles.to_string())
        .arg(if options.heal_geometry { "1" } else { "0" })
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().with_context(|| {
        format!(
            "Cannot start STEP adapter with {}. Set OPENMILL_PYTHON to a Python interpreter with cadquery-ocp installed",
            python.display()
        )
    })?;
    // Drain stderr on a tiny helper thread so a verbose adapter can never block on pipe backpressure.
    let stderr_handle = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut pipe).take(64 * 1024).read_to_end(&mut buf);
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
            buf
        })
    });
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            bail!("STEP import cancelled");
        }
        if let Some(limit) = timeout {
            if started.elapsed() > limit {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                bail!("STEP import timed out after {:.1} s", limit.as_secs_f64());
            }
        }
        match child.try_wait() {
            Ok(Some(exit)) => break exit,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return Err(error).context("Poll STEP adapter process");
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    ensure!(
        status.success(),
        "STEP adapter failed: {}",
        String::from_utf8_lossy(&stderr_bytes).trim()
    );
    ensure!(!cancel.load(Ordering::Relaxed), "STEP import cancelled");
    let mut retained = Vec::new();
    let mut reader = std::io::BufReader::new(std::fs::File::open(&mesh)?);
    let mut model = super::stl::import_with_filter(&mut reader, Some(&mut retained))
        .context("Read tessellated STEP geometry")?;
    let catalog =
        std::fs::read(mesh.with_extension("stl.faces")).context("Read STEP face index")?;
    let mut faces = decode_faces(&catalog, &retained)?;
    let mut solids: Vec<StepSolid> = Vec::new();
    let tree_path = mesh.with_extension("stl.tree.json");
    if let Ok(tree_bytes) = std::fs::read(&tree_path) {
        if let Ok(tree) = serde_json::from_slice::<StepTreeFile>(&tree_bytes) {
            for (idx, face) in faces.iter_mut().enumerate() {
                if let Some(col) = tree.face_colors.get(idx).copied().flatten() {
                    face.color_rgb = Some(col);
                }
                if let Some(meta) = tree.face_meta.get(idx) {
                    face.area_mm2 = meta.area_mm2;
                    face.axis_or_normal = meta.axis_or_normal;
                    face.origin_mm = meta.origin_mm;
                    face.radius_mm = meta.radius_mm;
                }
            }
            solids = tree.solids;
            for solid in &mut solids {
                solid.triangle_count = faces
                    .iter()
                    .filter(|f| f.solid == Some(solid.id))
                    .map(|f| f.triangles.len())
                    .sum();
            }
        }
    }
    model.step_faces = faces.into();
    model.step_solids = solids.into();
    Ok(model)
}

fn step_python() -> PathBuf {
    if let Some(path) = std::env::var_os("OPENMILL_PYTHON") {
        return PathBuf::from(path);
    }
    let dev_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut roots = vec![dev_root.to_path_buf()];
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        roots.extend(exe.ancestors().skip(1).take(3).map(Path::to_path_buf));
    }
    for root in roots {
        let relative = if cfg!(windows) {
            ".venv-step/Scripts/python.exe"
        } else {
            ".venv-step/bin/python"
        };
        let candidate = root.join(relative);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(if cfg!(windows) { "python" } else { "python3" })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_options_before_starting_adapter() {
        for linear_deflection in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let options = StepImportOptions {
                linear_deflection,
                ..Default::default()
            };
            assert!(import_step_reader_with_options(&b"invalid"[..], options).is_err());
        }
        assert!(import_step_reader(&b""[..])
            .err()
            .unwrap()
            .to_string()
            .contains("empty"));
    }

    #[test]
    fn step_face_index_accounts_for_discarded_triangles() {
        let index = [2, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 2, 0, 0, 0, 2];
        let faces = decode_faces(&index, &[false, true, true]).unwrap();
        assert_eq!(faces[0].triangles, 0..1);
        assert_eq!(faces[0].solid, None);
        assert_eq!(faces[1].triangles, 1..2);
        assert_eq!(faces[1].solid, Some(2));
        assert!(decode_faces(&index[..17], &[true; 3]).is_err());
        assert!(decode_faces(&index, &[true; 2]).is_err());
    }

    #[test]
    fn cancellation_stops_staging_at_chunk_boundary() {
        let cancel = AtomicBool::new(false);
        struct FirstChunk<'a>(&'a AtomicBool);
        impl Read for FirstChunk<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert!(
                    !self.0.swap(true, Ordering::Relaxed),
                    "read after cancellation"
                );
                buf.fill(1);
                Ok(buf.len())
            }
        }
        let error =
            import_step_reader_cancellable(FirstChunk(&cancel), Default::default(), &cancel, None)
                .err()
                .unwrap();
        assert!(error.to_string().contains("cancelled"));
    }

    #[test]
    #[ignore = "requires Python and cadquery-ocp; run explicitly"]
    fn step_timeout_reaps_adapter_before_retry() {
        let bytes = include_bytes!("../../tests/fixtures/box_mm.step");
        let error = import_step_reader_cancellable(
            &bytes[..],
            Default::default(),
            &AtomicBool::new(false),
            Some(Duration::ZERO),
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains("timed out"), "{error:#}");
        assert!(import_step_reader(&bytes[..]).is_ok());
    }

    #[test]
    fn pre_cancelled_step_import_aborts_before_spawning_adapter() {
        let cancel = AtomicBool::new(true);
        let err = import_step_reader_cancellable(
            &b"ISO-10303-21;"[..],
            StepImportOptions::default(),
            &cancel,
            None,
        )
        .err()
        .unwrap();
        assert!(err.to_string().contains("cancelled"), "{err:#}");
    }

    #[test]
    fn step_import_options_roundtrip_serde() {
        let opts = StepImportOptions {
            linear_deflection: 0.01,
            angular_deflection: 0.1,
            max_triangles: 500_000,
            heal_geometry: true,
        };
        let json = serde_json::to_string(&opts).unwrap();
        let back: StepImportOptions = serde_json::from_str(&json).unwrap();
        assert_eq!(opts, back);
        assert!(back.validate().is_ok());

        let legacy: StepImportOptions =
            serde_json::from_str(r#"{"linear_deflection":0.02,"angular_deflection":0.15,"max_triangles":100000}"#).unwrap();
        assert!(!legacy.heal_geometry);
    }
}
