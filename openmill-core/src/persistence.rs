//! Atomic replacement shared by project, bundle and recovery writers.
use anyhow::{Context, Result};
use std::{fs::File, io::Write, path::Path};

pub fn write_atomic_with(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).context("Create temporary project file")?;
    write(temporary.as_file_mut())?;
    temporary.as_file_mut().flush()?;
    temporary.as_file_mut().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| error.error)
        .context("Replace project file atomically")?;
    Ok(())
}
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    write_atomic_with(path, |file| {
        file.write_all(bytes)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_write_preserves_previous_project_and_success_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("job.json");
        write_atomic(&target, b"original").unwrap();
        assert!(write_atomic_with(&target, |file| {
            file.write_all(b"truncated")?;
            anyhow::bail!("simulated failure")
        })
        .is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        write_atomic(&target, b"replacement").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"replacement");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
