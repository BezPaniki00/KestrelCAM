//! One-entry, exact-identity cache and non-blocking background builder for the
//! immutable initial model stock mask.
use openmill_core::stock_grid::{GridSpec, InitialStockGrid, ValidatedSolid};
use parry3d::shape::TriMesh;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{channel, Receiver, TryRecvError},
    Arc,
};
use std::thread::JoinHandle;

#[derive(PartialEq, Eq)]
struct MeshKey {
    vertices: Vec<[u32; 3]>,
    triangles: Vec<[u32; 3]>,
}
impl MeshKey {
    fn new(mesh: &TriMesh) -> Self {
        Self {
            vertices: mesh
                .vertices()
                .iter()
                .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
                .collect(),
            triangles: mesh.indices().to_vec(),
        }
    }
}
struct Entry {
    mesh: MeshKey,
    spec: GridSpec,
    cells: Arc<[u32]>,
}
#[derive(Default)]
pub struct StockMaskCache {
    entry: Option<Entry>,
}
impl StockMaskCache {
    pub fn lookup(&self, mesh: &TriMesh, spec: GridSpec) -> Option<Arc<[u32]>> {
        let entry = self.entry.as_ref()?;
        if entry.spec == spec && entry.mesh == MeshKey::new(mesh) {
            Some(entry.cells.clone())
        } else {
            None
        }
    }

    pub fn insert(
        &mut self,
        mesh: &TriMesh,
        spec: GridSpec,
        cells: Arc<[u32]>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            cells.len() == spec.len(),
            "Cached model stock has incorrect dimensions"
        );
        self.entry = Some(Entry {
            mesh: MeshKey::new(mesh),
            spec,
            cells,
        });
        Ok(())
    }

    pub fn model_mask(&mut self, mesh: &TriMesh, spec: GridSpec) -> anyhow::Result<Arc<[u32]>> {
        self.resolve(mesh, spec, || {
            let solid = ValidatedSolid::from_mesh(mesh)?;
            Ok(InitialStockGrid::from_solid(&solid, spec)?.base_cells())
        })
    }
    fn resolve(
        &mut self,
        mesh: &TriMesh,
        spec: GridSpec,
        build: impl FnOnce() -> anyhow::Result<Arc<[u32]>>,
    ) -> anyhow::Result<Arc<[u32]>> {
        if let Some(cells) = self.lookup(mesh, spec) {
            return Ok(cells);
        }
        let cells = build()?;
        self.insert(mesh, spec, cells.clone())?;
        Ok(cells)
    }
}

pub enum StockMaskOutcome {
    Ready {
        mesh: TriMesh,
        spec: GridSpec,
        cells: Arc<[u32]>,
    },
    Cancelled,
    Failed(String),
}

pub struct StockMaskTask {
    cancel: Arc<AtomicBool>,
    completed_columns: Arc<AtomicUsize>,
    total_columns: usize,
    rx: Receiver<StockMaskOutcome>,
    handle: Option<JoinHandle<()>>,
}

impl StockMaskTask {
    pub fn spawn(mesh: TriMesh, spec: GridSpec) -> Self {
        Self::spawn_with_cancel(mesh, spec, Arc::new(AtomicBool::new(false)))
    }

    pub fn spawn_with_cancel(mesh: TriMesh, spec: GridSpec, cancel: Arc<AtomicBool>) -> Self {
        let total_columns = (spec.resolution()[0] as usize)
            .saturating_mul(spec.resolution()[1] as usize)
            .max(1);
        let completed_columns = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = channel();
        let worker_cancel = cancel.clone();
        let worker_done = completed_columns.clone();

        let handle = std::thread::spawn(move || {
            let outcome = if worker_cancel.load(Ordering::Relaxed) {
                StockMaskOutcome::Cancelled
            } else {
                let result = (|| -> anyhow::Result<Arc<[u32]>> {
                    let solid = ValidatedSolid::from_mesh(&mesh)?;
                    let grid = InitialStockGrid::from_solid_cancellable(
                        &solid,
                        spec,
                        &worker_cancel,
                        Some(&worker_done),
                    )?;
                    Ok(grid.base_cells())
                })();
                if worker_cancel.load(Ordering::Relaxed) {
                    StockMaskOutcome::Cancelled
                } else {
                    match result {
                        Ok(cells) => StockMaskOutcome::Ready { mesh, spec, cells },
                        Err(e) => StockMaskOutcome::Failed(format!("{e:#}")),
                    }
                }
            };
            let _ = tx.send(outcome);
        });

        Self {
            cancel,
            completed_columns,
            total_columns,
            rx,
            handle: Some(handle),
        }
    }

    pub fn progress(&self) -> f32 {
        (self.completed_columns.load(Ordering::Relaxed) as f32 / self.total_columns as f32)
            .clamp(0.0, 1.0)
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn poll(&self) -> Option<StockMaskOutcome> {
        match self.rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(StockMaskOutcome::Failed("Stock mask worker disconnected".into()))
            }
        }
    }

    pub fn join(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::Point3;
    #[test]
    fn cache_reuses_only_identical_mesh_and_grid_and_retains_previous_entry_on_failure() {
        let model = openmill_core::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../openmill-core/tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        let spec = GridSpec::new([0., 0., 0.], [10., 20., 5.], [4, 4, 4]).unwrap();
        let mut cache = StockMaskCache::default();
        let first = cache.model_mask(&model.mesh, spec).unwrap();
        let second = cache
            .resolve(&model.mesh, spec, || {
                panic!("identical stock must reuse the mask")
            })
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        let translated = GridSpec::new([1., 0., 0.], [11., 20., 5.], [4, 4, 4]).unwrap();
        assert!(cache
            .resolve(&model.mesh, translated, || anyhow::bail!(
                "synthetic failure"
            ))
            .is_err());
        let old = cache
            .resolve(&model.mesh, spec, || {
                panic!("failed computation must retain original mask")
            })
            .unwrap();
        assert!(Arc::ptr_eq(&first, &old));
        let mut vertices = model.mesh.vertices().to_vec();
        vertices[0] += nalgebra::Vector3::new(0.1, 0., 0.);
        let different = TriMesh::new(vertices, model.mesh.indices().to_vec());
        let replacement: Arc<[u32]> = Arc::from(vec![1; spec.len()]);
        let changed = cache
            .resolve(&different, spec, || Ok(replacement.clone()))
            .unwrap();
        assert!(Arc::ptr_eq(&changed, &replacement));
        assert_ne!(Point3::origin(), different.vertices()[0]);
    }

    #[test]
    fn async_stock_mask_task_computes_and_supports_cancellation() {
        let model = openmill_core::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../openmill-core/tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        let spec = GridSpec::new([-1., -1., -1.], [11., 21., 6.], [8, 8, 8]).unwrap();
        let task = StockMaskTask::spawn(model.mesh.clone(), spec);
        let outcome = loop {
            if let Some(res) = task.poll() {
                break res;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!((task.progress() - 1.0).abs() < 1e-6);
        task.join();
        match outcome {
            StockMaskOutcome::Ready { cells, .. } => assert_eq!(cells.len(), spec.len()),
            StockMaskOutcome::Cancelled => panic!("unexpected cancellation"),
            StockMaskOutcome::Failed(err) => panic!("mask failed: {err}"),
        }

        let cancel = Arc::new(AtomicBool::new(true));
        let cancelled = StockMaskTask::spawn_with_cancel(model.mesh, spec, cancel);
        let res = loop {
            if let Some(res) = cancelled.poll() {
                break res;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        cancelled.join();
        assert!(matches!(res, StockMaskOutcome::Cancelled));
    }
}
