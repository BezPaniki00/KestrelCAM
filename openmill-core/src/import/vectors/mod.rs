//! Bounded vector imports with explicit units and unsupported-content reports.
mod dxf;
mod svg;
use crate::geometry2d::{
    Affine2, Path2, VectorDocument, VectorEntity, VectorFillRule, VectorLayer,
};
use anyhow::{ensure, Result};
pub use dxf::import_dxf;
use std::{collections::BTreeMap, path::Path};
pub use svg::import_svg;

#[derive(Debug, Clone)]
pub struct VectorImportOptions {
    /// Required when a DXF has absent/zero INSUNITS. No implicit mm/inch guess.
    pub unitless_dxf_mm_per_unit: Option<f64>,
    pub allow_flatten_elevation: bool,
    /// Partial imports omit unsupported objects and return warnings. Strict
    /// imports fail before any geometry is committed to the application.
    pub allow_partial: bool,
    pub tolerance_mm: f64,
}
impl Default for VectorImportOptions {
    fn default() -> Self {
        Self {
            unitless_dxf_mm_per_unit: None,
            allow_flatten_elevation: false,
            allow_partial: false,
            tolerance_mm: 0.01,
        }
    }
}
#[derive(Debug, Clone)]
pub struct ImportedVector {
    pub name: String,
    pub layer: String,
    pub paths: Vec<Path2>,
    pub transform: Affine2,
    pub fill_rule: VectorFillRule,
}
#[derive(Debug, Clone)]
pub struct ImportedLayer {
    pub name: String,
    pub visible: bool,
    pub locked: bool,
}
#[derive(Debug, Clone, Default)]
pub struct VectorImport {
    pub entities: Vec<ImportedVector>,
    pub layers: Vec<ImportedLayer>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}
impl VectorImport {
    fn push(&mut self, entity: ImportedVector) -> Result<()> {
        let count = self
            .entities
            .iter()
            .chain(std::iter::once(&entity))
            .flat_map(|e| &e.paths)
            .map(|p| p.segments.len() + 1)
            .sum::<usize>();
        ensure!(
            count <= 100000 && self.entities.len() < 10000,
            "Vector import exceeds its object/segment budget"
        );
        self.entities.push(entity);
        Ok(())
    }
    pub fn append_to(&self, document: &mut VectorDocument) -> Result<Vec<String>> {
        // Transactional: validate the full candidate, including all curves,
        // before replacing the caller's persistent vector document.
        let mut candidate = document.clone();
        let mut layer_ids = BTreeMap::new();
        for source in &self.layers {
            let id = crate::job::new_entity_id();
            layer_ids.insert(source.name.clone(), id.clone());
            candidate.layers.push(VectorLayer {
                id,
                name: source.name.clone(),
                visible: source.visible,
                locked: source.locked,
                color: None,
            });
        }
        let mut ids = Vec::new();
        for source in &self.entities {
            let layer_id = layer_ids
                .entry(source.layer.clone())
                .or_insert_with(|| {
                    let id = crate::job::new_entity_id();
                    candidate.layers.push(VectorLayer {
                        id: id.clone(),
                        name: source.layer.clone(),
                        visible: true,
                        locked: false,
                        color: None,
                    });
                    id
                })
                .clone();
            let id = crate::job::new_entity_id();
            ids.push(id.clone());
            candidate.entities.push(VectorEntity {
                id,
                name: source.name.clone(),
                layer_id,
                paths: source.paths.clone(),
                transform: source.transform,
                revision: 0,
                fill_rule: source.fill_rule,
                source_image_id: None,
                source_trace: None,
                source_text: None,
            });
        }
        candidate.validate()?;
        *document = candidate;
        Ok(ids)
    }
    fn finish(self, options: &VectorImportOptions) -> Result<Self> {
        ensure!(
            options.tolerance_mm.is_finite() && options.tolerance_mm >= 1e-7,
            "Invalid vector import tolerance"
        );
        ensure!(
            !self.entities.is_empty(),
            "Vector file contains no supported geometry{}",
            if self.warnings.is_empty() {
                String::new()
            } else {
                format!(": {}", self.warnings.join("; "))
            }
        );
        ensure!(
            self.entities.len() <= 10000,
            "Vector import exceeds 10000 objects"
        );
        ensure!(options.allow_partial || self.warnings.is_empty(),"Import requires review: {}. Enable partial import only to omit unsupported objects deliberately",self.warnings.join("; "));
        let mut validation = VectorDocument::default();
        validation.tolerance_mm = options.tolerance_mm;
        self.append_to(&mut validation)?;
        Ok(self)
    }
}
pub fn import_vector_file(path: &Path, options: &VectorImportOptions) -> Result<VectorImport> {
    ensure!(
        std::fs::metadata(path)?.len() <= 32 * 1024 * 1024,
        "Vector input exceeds 32 MiB"
    );
    let text = std::fs::read_to_string(path)?;
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "svg" => import_svg(&text, options),
        "dxf" => import_dxf(&text, options),
        other => anyhow::bail!("Unsupported vector extension: {other}"),
    }
}
