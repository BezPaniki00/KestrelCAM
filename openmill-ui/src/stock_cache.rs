//! Bounded LRU cache and non-blocking background builder for the immutable
//! initial model stock mask.
use openmill_core::stock_grid::{GridSpec, InitialStockGrid, ValidatedSolid};
use parry3d::shape::TriMesh;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{channel, Receiver, TryRecvError},
    Arc,
};
use std::thread::JoinHandle;

/// Maximum number of cached voxel stock masks retained in memory.
pub const MAX_ENTRIES: usize = 4;
/// Maximum total byte footprint (voxel cells + mesh keys) retained by [`StockMaskCache`].
pub const MAX_CACHE_BYTES: usize = 256 * 1024 * 1024;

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

    fn matches(&self, mesh: &TriMesh) -> bool {
        self.triangles.as_slice() == mesh.indices()
            && self.vertices.len() == mesh.vertices().len()
            && self
                .vertices
                .iter()
                .zip(mesh.vertices())
                .all(|(k, p)| *k == [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
    }

    fn byte_len(&self) -> usize {
        (self.vertices.len().saturating_add(self.triangles.len()))
            .saturating_mul(std::mem::size_of::<[u32; 3]>())
    }
}
struct Entry {
    mesh: MeshKey,
    spec: GridSpec,
    cells: Arc<[u32]>,
    bytes: usize,
}
#[derive(Default)]
pub struct StockMaskCache {
    /// Ordered from least-recently-used (`entries[0]`) to most-recently-used (`entries.last()`).
    entries: Vec<Entry>,
    total_bytes: usize,
}
impl StockMaskCache {
    #[allow(dead_code)]
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn lookup(&mut self, mesh: &TriMesh, spec: GridSpec) -> Option<Arc<[u32]>> {
        let idx = self
            .entries
            .iter()
            .position(|entry| entry.spec == spec && entry.mesh.matches(mesh))?;
        let entry = self.entries.remove(idx);
        let cells = entry.cells.clone();
        self.entries.push(entry);
        Some(cells)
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
        let mesh_key = MeshKey::new(mesh);
        let entry_bytes = cells
            .len()
            .saturating_mul(std::mem::size_of::<u32>())
            .saturating_add(mesh_key.byte_len());
        if let Some(idx) = self
            .entries
            .iter()
            .position(|entry| entry.spec == spec && entry.mesh == mesh_key)
        {
            let removed = self.entries.remove(idx);
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        }
        if entry_bytes > MAX_CACHE_BYTES {
            self.entries.clear();
            self.total_bytes = 0;
            return Ok(());
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_ENTRIES
                || self.total_bytes.saturating_add(entry_bytes) > MAX_CACHE_BYTES)
        {
            let evicted = self.entries.remove(0);
            self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes);
        }
        self.total_bytes = self.total_bytes.saturating_add(entry_bytes);
        self.entries.push(Entry {
            mesh: mesh_key,
            spec,
            cells,
            bytes: entry_bytes,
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

    #[test]
    fn lru_evicts_oldest_entry_past_max_entries_and_preserves_recently_used() {
        let model = openmill_core::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../openmill-core/tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        let mut cache = StockMaskCache::default();
        let specs: Vec<GridSpec> = (0..5)
            .map(|i| {
                let x = i as f64;
                GridSpec::new([x, 0., 0.], [x + 10., 20., 5.], [4, 4, 4]).unwrap()
            })
            .collect();
        let mut masks: Vec<Arc<[u32]>> = Vec::new();
        for (i, &spec) in specs.iter().take(4).enumerate() {
            let mask: Arc<[u32]> = Arc::from(vec![i as u32; spec.len()]);
            cache.insert(&model.mesh, spec, mask.clone()).unwrap();
            masks.push(mask);
        }
        assert_eq!(cache.entry_count(), MAX_ENTRIES);

        // Touch entry 0 so entry 1 becomes the least-recently-used entry.
        let hit0 = cache.lookup(&model.mesh, specs[0]).unwrap();
        assert!(Arc::ptr_eq(&hit0, &masks[0]));

        let fifth: Arc<[u32]> = Arc::from(vec![99; specs[4].len()]);
        cache.insert(&model.mesh, specs[4], fifth.clone()).unwrap();
        assert_eq!(cache.entry_count(), MAX_ENTRIES);

        assert!(cache.lookup(&model.mesh, specs[1]).is_none());
        assert!(Arc::ptr_eq(&cache.lookup(&model.mesh, specs[0]).unwrap(), &masks[0]));
        assert!(Arc::ptr_eq(&cache.lookup(&model.mesh, specs[2]).unwrap(), &masks[2]));
        assert!(Arc::ptr_eq(&cache.lookup(&model.mesh, specs[3]).unwrap(), &masks[3]));
        assert!(Arc::ptr_eq(&cache.lookup(&model.mesh, specs[4]).unwrap(), &fifth));
    }

    #[test]
    fn byte_budget_evicts_lru_entries_and_tracks_exact_footprint() {
        let model = openmill_core::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../openmill-core/tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        let mesh_bytes = (model.mesh.vertices().len() + model.mesh.indices().len()) * 12;
        let mut cache = StockMaskCache::default();

        // Each 256^3 grid is 16_777_216 cells * 4 bytes = 64 MiB (+ mesh_bytes).
        // 3 entries fit under 256 MiB; adding the 4th exceeds MAX_CACHE_BYTES
        // and must evict the LRU entry even though 4 <= MAX_ENTRIES.
        let specs: Vec<GridSpec> = (0..4)
            .map(|i| {
                let x = i as f64;
                GridSpec::new([x, 0., 0.], [x + 10., 10., 10.], [256, 256, 256]).unwrap()
            })
            .collect();

        let mut cells: Vec<Arc<[u32]>> = Vec::with_capacity(4);
        for (i, &spec) in specs.iter().enumerate() {
            let buf: Arc<[u32]> = Arc::from(vec![i as u32; spec.len()]);
            cells.push(buf);
        }

        for i in 0..3 {
            cache.insert(&model.mesh, specs[i], cells[i].clone()).unwrap();
        }
        assert_eq!(cache.entry_count(), 3);
        assert_eq!(
            cache.total_bytes(),
            3 * (specs[0].len() * 4 + mesh_bytes)
        );

        // Inserting the 4th entry exceeds 256 MiB by 4 * mesh_bytes, evicting specs[0].
        cache.insert(&model.mesh, specs[3], cells[3].clone()).unwrap();
        assert_eq!(cache.entry_count(), 3);
        assert!(cache.total_bytes() <= MAX_CACHE_BYTES);
        assert_eq!(
            cache.total_bytes(),
            3 * (specs[0].len() * 4 + mesh_bytes)
        );
        assert!(cache.lookup(&model.mesh, specs[0]).is_none());
        for i in 1..4 {
            assert!(Arc::ptr_eq(&cache.lookup(&model.mesh, specs[i]).unwrap(), &cells[i]));
        }
    }
}
