//! Immutable import revisions shared by undo/redo. Never reread a changed file
//! when restoring a known revision, even if two imports used the same path.
use crate::bundle::ModelBlob;
use anyhow::Result;
use openmill_core::{Job, StockDef, StockShape, WorkpieceModel};
use parry3d::shape::TriMesh;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Default)]
pub struct ModelSources {
    sources: BTreeMap<String, (ModelBlob, WorkpieceModel)>,
    stock_sources: BTreeMap<String, (ModelBlob, Arc<TriMesh>)>,
    next_id: u64,
}
impl ModelSources {
    pub fn remember(&mut self, job: &mut Job, blob: &ModelBlob, model: &WorkpieceModel) {
        let id = job.model_source_id.clone().unwrap_or_else(|| loop {
            self.next_id += 1;
            let id = format!("source-{}", self.next_id);
            if !self.sources.contains_key(&id) {
                break id;
            }
        });
        self.sources
            .insert(id.clone(), (blob.clone(), model.clone()));
        job.model_source_id = Some(id);
    }

    #[allow(dead_code)]
    pub fn remember_stock(&mut self, job: &mut Job, blob: &ModelBlob, mesh: Arc<TriMesh>) {
        let id = job.stock_source_id.clone().unwrap_or_else(|| loop {
            self.next_id += 1;
            let id = format!("stock-{}", self.next_id);
            if !self.stock_sources.contains_key(&id) {
                break id;
            }
        });
        self.stock_sources.insert(id.clone(), (blob.clone(), mesh));
        job.stock_source_id = Some(id);
    }

    pub fn restore_stock(&self, job: &Job) -> Result<Option<(ModelBlob, Arc<TriMesh>)>> {
        if !matches!(job.stock, StockDef::MeshFile { .. }) {
            return Ok(None);
        }
        let id = job
            .stock_source_id
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Missing stock mesh revision"))?;
        let entry = self
            .stock_sources
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Missing stock mesh revision {id}"))?
            .clone();
        Ok(Some(entry))
    }

    pub fn restore(&self, job: &Job) -> Result<Option<(ModelBlob, WorkpieceModel)>> {
        job.stock.validate()?;
        anyhow::ensure!(
            job.model_position
                .iter()
                .all(|v| v.is_finite() && v.abs() <= f32::MAX as f64),
            "Invalid model position"
        );
        anyhow::ensure!(
            job.model_scale
                .iter()
                .all(|v| v.is_finite() && (0.001..=1000.0).contains(v)),
            "Invalid model scale"
        );
        if job.model_path.is_none() {
            anyhow::ensure!(
                !matches!(job.stock, StockDef::ImportedModel),
                "Missing model for imported stock"
            );
            return Ok(None);
        }
        let id = job.model_source_id.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Missing model revision"))?;
        let (blob, mut model) = self.sources.get(id)
            .ok_or_else(|| anyhow::anyhow!("Missing model revision {id}"))?
            .clone();
        let stock_mesh = self.restore_stock(job)?.map(|(_, mesh)| mesh);
        Self::position_with_stock(job, &mut model, stock_mesh.as_ref())?;
        Ok(Some((blob, model)))
    }

    pub fn position(job: &Job, model: &mut WorkpieceModel) -> Result<()> {
        Self::position_with_stock(job, model, None)
    }

    pub fn position_with_stock(
        job: &Job,
        model: &mut WorkpieceModel,
        stock_mesh: Option<&Arc<TriMesh>>,
    ) -> Result<()> {
        model.stock = match (&job.stock, stock_mesh) {
            (StockDef::MeshFile { .. }, Some(mesh)) => StockShape::Mesh { mesh: mesh.clone() },
            _ => job.stock.to_shape(),
        };
        model.set_transform_full(
            nalgebra::Vector3::from(job.model_position),
            job.model_rotation_deg,
            job.model_scale,
        );
        model.validate_stock()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    fn source() -> (ModelBlob, WorkpieceModel) {
        let blob = ModelBlob {
            filename: "missing.stl".into(),
            ext: "stl".into(),
            bytes: include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl").to_vec(),
        };
        let model = blob.parse().unwrap();
        (blob, model)
    }
    #[test]
    fn undo_redo_restores_source_position_and_stock_without_disk() {
        let mut job = Job::default();
        let mut history = History::new(&job);
        let mut sources = ModelSources::default();
        let (blob, model) = source();
        job.model_path = Some("deleted.stl".into());
        sources.remember(&mut job, &blob, &model);
        // Commit the first import as an undo step.
        assert!(history.undo(&mut job));
        assert!(sources.restore(&job).unwrap().is_none());
        assert!(history.redo(&mut job));
        let first_id = job.model_source_id.clone();
        job.model_position = [12., -4., 8.];
        job.stock = openmill_core::StockDef::Cylinder {
            diameter: 40.,
            height: 30.,
        };
        let (_, restored) = sources.restore(&job).unwrap().unwrap();
        assert_eq!(restored.position, nalgebra::Vector3::new(12., -4., 8.));
        assert_eq!(
            restored.stock_aabb().maxs.z - restored.stock_aabb().mins.z,
            30.
        );
        assert!(history.undo(&mut job));
        let (_, restored) = sources.restore(&job).unwrap().unwrap();
        assert_eq!(restored.position, nalgebra::Vector3::zeros());
        assert_eq!(job.model_source_id, first_id);
        assert!(history.redo(&mut job));
        assert_eq!(sources.restore(&job).unwrap().unwrap().1.position.x, 12.);
    }
    #[test]
    fn same_path_imports_keep_separate_revisions() {
        let (blob, model) = source();
        let mut sources = ModelSources::default();
        let mut job = Job::default();
        job.model_path = Some("same.stl".into());
        sources.remember(&mut job, &blob, &model);
        let first = job.clone();
        let mut second = model.clone();
        second.mesh_orig = second.mesh_orig.scaled(&nalgebra::Vector3::repeat(2.));
        job.model_source_id = None;
        sources.remember(&mut job, &blob, &second);
        assert_ne!(job.model_source_id, first.model_source_id);
        let a = sources.restore(&first).unwrap().unwrap().1.aabb;
        let b = sources.restore(&job).unwrap().unwrap().1.aabb;
        assert_eq!(b.maxs.x - a.mins.x, 2. * (a.maxs.x - a.mins.x));
    }

    #[test]
    fn undo_redo_restores_mesh_stock_without_disk() {
        let mut job = Job::default();
        let mut history = History::new(&job);
        let mut sources = ModelSources::default();
        let (part_blob, part_model) = source();
        job.model_path = Some("deleted_part.stl".into());
        sources.remember(&mut job, &part_blob, &part_model);
        assert!(history.undo(&mut job));
        assert!(history.redo(&mut job));

        let stock_bytes = include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl").to_vec();
        let stock_blob = ModelBlob {
            filename: "nonexistent_stock.stl".into(),
            ext: "stl".into(),
            bytes: stock_bytes.clone(),
        };
        let stock_mesh = openmill_core::load_stock_mesh_bytes("stl", &stock_bytes).unwrap();
        job.stock = StockDef::MeshFile {
            path: "deleted_dir/nonexistent_stock.stl".into(),
        };
        sources.remember_stock(&mut job, &stock_blob, stock_mesh.clone());
        assert!(history.undo(&mut job));
        assert!(sources.restore_stock(&job).unwrap().is_none());
        let (_, before_redo) = sources.restore(&job).unwrap().unwrap();
        assert!(matches!(before_redo.stock, StockShape::BoundingBox { .. }));

        assert!(history.redo(&mut job));
        let (restored_blob, restored_mesh) = sources.restore_stock(&job).unwrap().unwrap();
        assert_eq!(restored_blob.bytes, stock_bytes);
        assert!(Arc::ptr_eq(&restored_mesh, &stock_mesh));
        let (_, restored_model) = sources.restore(&job).unwrap().unwrap();
        assert!(matches!(restored_model.stock, StockShape::Mesh { .. }));
        assert_eq!(restored_model.stock_aabb(), *stock_mesh.local_aabb());
    }
}
