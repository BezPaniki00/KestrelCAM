//! Non-blocking background model import (STL / 3MF / STEP) with cooperative
//! cancellation and configurable STEP tessellation options (E3 / INT07).
//!
//! While an import is running, the live `Job` and `WorkpieceModel` remain
//! completely untouched. Failed or cancelled imports never corrupt project
//! state or drop the previously loaded model.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use openmill_core::{StepImportOptions, StockDef, WorkpieceModel};

use crate::bundle::ModelBlob;

/// Read and validate an external stock mesh file (`.stl` or `.3mf`) as a closed manifold solid.
#[allow(dead_code)]
pub fn load_stock_mesh_blob(
    path: &std::path::Path,
) -> anyhow::Result<(ModelBlob, Arc<parry3d::shape::TriMesh>)> {
    let blob = ModelBlob::from_path(path)?;
    let mesh = openmill_core::load_stock_mesh_bytes(&blob.ext, &blob.bytes)?;
    Ok((blob, mesh))
}

/// Final outcome emitted once when the background import finishes.
pub enum ImportOutcome {
    Loaded {
        path: PathBuf,
        blob: ModelBlob,
        model: WorkpieceModel,
    },
    Cancelled {
        path: PathBuf,
    },
    Failed {
        path: PathBuf,
        error: String,
    },
}

#[repr(u8)]
pub enum ImportPhase {
    Read,
    Mesh,
    Validate,
}

pub struct ModelImportTask {
    pub path: PathBuf,
    pub started_at: Instant,
    cancel: Arc<AtomicBool>,
    phase: Arc<AtomicU8>,
    rx: Receiver<ImportOutcome>,
    handle: Option<JoinHandle<()>>,
}

impl ModelImportTask {
    pub fn spawn(
        path: PathBuf,
        stock: StockDef,
        step_options: StepImportOptions,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        Self::spawn_with_cancel(path, stock, step_options, cancel, Some(Duration::from_secs(300)))
    }

    pub fn spawn_with_cancel(
        path: PathBuf,
        stock: StockDef,
        step_options: StepImportOptions,
        cancel: Arc<AtomicBool>,
        timeout: Option<Duration>,
    ) -> Self {
        let (tx, rx) = channel();
        let worker_path = path.clone();
        let worker_cancel = cancel.clone();
        let phase = Arc::new(AtomicU8::new(ImportPhase::Read as u8));
        let worker_phase = phase.clone();

        let handle = std::thread::spawn(move || {
            let outcome = run_import(&worker_path, &stock, step_options, &worker_cancel, timeout, &worker_phase);
            let _ = tx.send(outcome);
        });

        Self {
            path,
            started_at: Instant::now(),
            cancel,
            phase,
            rx,
            handle: Some(handle),
        }
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn phase(&self) -> ImportPhase {
        match self.phase.load(Ordering::Relaxed) {
            n if n == ImportPhase::Mesh as u8 => ImportPhase::Mesh,
            n if n == ImportPhase::Validate as u8 => ImportPhase::Validate,
            _ => ImportPhase::Read,
        }
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn poll(&self) -> Option<ImportOutcome> {
        match self.rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(ImportOutcome::Failed {
                path: self.path.clone(),
                error: "Import worker terminated unexpectedly".into(),
            }),
        }
    }

    pub fn join(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn run_import(
    path: &PathBuf,
    stock: &StockDef,
    step_options: StepImportOptions,
    cancel: &AtomicBool,
    timeout: Option<Duration>,
    phase: &AtomicU8,
) -> ImportOutcome {
    if cancel.load(Ordering::Relaxed) {
        return ImportOutcome::Cancelled { path: path.clone() };
    }
    let result = (|| -> anyhow::Result<(ModelBlob, WorkpieceModel)> {
        stock.validate()?;
        step_options.validate()?;
        let blob = ModelBlob::from_path(path)?;
        phase.store(ImportPhase::Mesh as u8, Ordering::Relaxed);
        let mut model = blob.parse_cancellable(step_options, cancel, timeout)?;
        phase.store(ImportPhase::Validate as u8, Ordering::Relaxed);
        model.stock = stock.to_shape();
        model.validate_stock()?;
        Ok((blob, model))
    })();

    if cancel.load(Ordering::Relaxed) {
        return ImportOutcome::Cancelled { path: path.clone() };
    }
    match result {
        Ok((blob, model)) => ImportOutcome::Loaded {
            path: path.clone(),
            blob,
            model,
        },
        Err(e) => {
            if cancel.load(Ordering::Relaxed) {
                ImportOutcome::Cancelled { path: path.clone() }
            } else {
                ImportOutcome::Failed {
                    path: path.clone(),
                    error: format!("{e:#}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_stl_import_loads_cleanly_off_ui_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("box.stl");
        std::fs::write(
            &path,
            include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl"),
        )
        .unwrap();
        let task = ModelImportTask::spawn(path.clone(), StockDef::default(), StepImportOptions::default());
        let outcome = loop {
            if let Some(res) = task.poll() {
                break res;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(task.phase(), ImportPhase::Validate));
        task.join();
        match outcome {
            ImportOutcome::Loaded { blob, model, .. } => {
                assert_eq!(blob.ext, "stl");
                assert!(model.mesh.indices().len() >= 12);
            }
            ImportOutcome::Cancelled { .. } => panic!("unexpected cancellation"),
            ImportOutcome::Failed { error, .. } => panic!("import failed: {error}"),
        }
    }

    #[test]
    fn cancelled_step_import_exits_cleanly_without_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.step");
        std::fs::write(&path, b"ISO-10303-21;").unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        let task = ModelImportTask::spawn_with_cancel(
            path,
            StockDef::default(),
            StepImportOptions::default(),
            cancel,
            None,
        );
        let outcome = loop {
            if let Some(res) = task.poll() {
                break res;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        task.join();
        assert!(matches!(outcome, ImportOutcome::Cancelled { .. }));
    }

    #[test]
    fn missing_file_reports_failure_without_panicking() {
        let task = ModelImportTask::spawn(
            PathBuf::from("nonexistent_model_file_12345.stl"),
            StockDef::default(),
            StepImportOptions::default(),
        );
        let outcome = loop {
            if let Some(res) = task.poll() {
                break res;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        task.join();
        assert!(matches!(outcome, ImportOutcome::Failed { .. }));
    }
}
