//! Millimetre, f64 vector geometry. Source curves survive flattening; region
//! operations use an explicit even/odd fill rule and bounded approximation.
pub mod bezier_fit;
pub mod cad_ops;
mod envelope;
mod trim;
pub mod export;
pub use bezier_fit::{fit_cubic_beziers, fit_entity_beziers};
pub use envelope::deform_selection;
pub mod floor;
mod join;
mod nodes;
pub use nodes::NodeEdit;
pub mod medial;
pub mod reachability;
mod simplify;
pub mod text;
pub mod typeset;
pub use cad_ops::{
    align_entities, apply_polygon_corner_relief, array_circular, array_circular_group, array_rectangular,
    distribute_entities, entity_bounds, mirror_entity, AlignMode, CornerReliefKind,
    DistributeAxis, MirrorAxis,
};
pub use text::{create_text_entity, layout_text_paths, TextAlign, TextOnArc, TextOptions, TextStyle};
pub use join::join_paths;
pub use simplify::{simplify_region, SimplifiedRegion};
mod path;
mod region;
pub mod trace;
pub use path::{Affine2, Curve2, Path2, Point2};
pub use region::{inspect_contours, BooleanOp, ContourIssue, Region2};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorFillRule {
    #[default]
    EvenOdd,
    NonZero,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorLayer {
    pub id: String,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorEntity {
    pub id: String,
    pub name: String,
    pub layer_id: String,
    pub paths: Vec<Path2>,
    pub transform: Affine2,
    pub revision: u64,
    #[serde(default)]
    pub fill_rule: VectorFillRule,
    #[serde(default)]
    pub source_image_id: Option<String>,
    #[serde(default)]
    pub source_trace: Option<trace::TraceOptions>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub source_text: Option<std::sync::Arc<typeset::TextSource>>,
}
/// Drawing aids in world millimetres. They are never cutting contours.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub vertical: bool,
    pub position_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Dimension {
    pub start: Point2,
    pub end: Point2,
    pub inches: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorDocument {
    pub layers: Vec<VectorLayer>,
    pub entities: Vec<VectorEntity>,
    pub tolerance_mm: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<Dimension>,
    /// Flat selection groups preserve individual IDs and all CAM references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if="crate::production::plates::PlateLibrary::is_empty")]
    pub plates: crate::production::plates::PlateLibrary,
}
impl Default for VectorDocument {
    fn default() -> Self {
        Self {
            layers: vec![VectorLayer {
                id: "default".into(),
                name: "Drawing".into(),
                visible: true,
                locked: false,
                color: None,
            }],
            entities: vec![],
            tolerance_mm: 0.01,
            guides: vec![],
            dimensions: vec![],
            groups: vec![],
            plates: Default::default(),
        }
    }
}
impl VectorDocument {
    pub fn add(&mut self, name: impl Into<String>, paths: Vec<Path2>) -> String {
        let id = crate::job::new_entity_id();
        let layer_id = self
            .layers
            .first()
            .map(|l| l.id.clone())
            .unwrap_or_else(|| "default".into());
        self.entities.push(VectorEntity {
            id: id.clone(),
            name: name.into(),
            layer_id,
            paths,
            transform: Affine2::default(),
            revision: 0,
            fill_rule: VectorFillRule::EvenOdd,
            source_image_id: None,
            source_trace: None,
            source_text: None,
        });
        id
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        self.plates.validate(&self.layers)?;
        anyhow::ensure!(
            self.guides.len() <= 1000 && self.guides.iter().all(|g| g.position_mm.is_finite()),
            "Invalid guides or guide limit exceeded"
        );
        anyhow::ensure!(
            self.dimensions.len() <= 1000 && self.dimensions.iter().all(|d| {
                d.start.iter().chain(&d.end).all(|x| x.is_finite())
                    && d.start != d.end && distance(d.start, d.end).is_finite()
            }),
            "Invalid dimensions or dimension limit exceeded"
        );
        anyhow::ensure!(
            self.tolerance_mm.is_finite() && self.tolerance_mm >= 1e-7,
            "Invalid drawing tolerance"
        );
        anyhow::ensure!(
            self.entities.len() <= 10000,
            "Drawing exceeds 10000 objects"
        );
        anyhow::ensure!(!self.layers.is_empty(), "Drawing needs at least one layer");
        let mut ids = std::collections::HashSet::new();
        for layer in &self.layers {
            anyhow::ensure!(
                !layer.id.is_empty() && ids.insert(&layer.id),
                "Duplicate or empty layer identity"
            );
        }
        let mut entities = std::collections::HashSet::new();
        for entity in &self.entities {
            anyhow::ensure!(
                !entity.id.is_empty()
                    && entities.insert(&entity.id)
                    && ids.contains(&entity.layer_id),
                "Invalid vector identity or layer reference"
            );
            anyhow::ensure!(!entity.paths.is_empty(), "Vector entity has no paths");
            if let Some(trace) = &entity.source_trace {
                trace.picture.validate()?;
            }
            if let Some(text)=&entity.source_text {
                text.validate()?;
            }
            for path in &entity.paths {
                path.flatten(self.tolerance_mm, entity.transform)?;
            }
        }
        let mut members = std::collections::HashSet::new();
        for group in &self.groups {
            anyhow::ensure!(
                group.len()>=2 && group.iter().all(|id| entities.contains(id) && members.insert(id)),
                "Unknown or repeated selection group member"
            );
        }
        Ok(())
    }
    pub fn region(&self, ids: &[String]) -> anyhow::Result<Region2> {
        self.region_with_tolerance(ids, self.tolerance_mm)
    }

    /// At shallow included angles, radial errors are amplified in Z by
    /// 1/tan(half angle). Refine curves for this operation only.
    pub fn vcarve_region(
        &self,
        ids: &[String],
        bit: medial::VBit,
        tolerance_mm: f64,
    ) -> anyhow::Result<Region2> {
        bit.validate()?;
        anyhow::ensure!(tolerance_mm.is_finite() && tolerance_mm >= 1e-6,
            "Invalid V-carve tolerance");
        let radial = tolerance_mm * bit.tangent().min(1.);
        self.region_with_tolerance(ids, self.tolerance_mm.min(radial))
    }

    fn region_with_tolerance(&self, ids: &[String], tolerance: f64) -> anyhow::Result<Region2> {
        anyhow::ensure!(
            !ids.is_empty(),
            "Select closed vector outlines for V-carving"
        );
        let mut rings = Vec::new();
        for id in ids {
            let entity = self
                .entities
                .iter()
                .find(|e| &e.id == id)
                .ok_or_else(|| anyhow::anyhow!("Vector entity {id} no longer exists"))?;
            let layer = self
                .layers
                .iter()
                .find(|l| l.id == entity.layer_id)
                .ok_or_else(|| anyhow::anyhow!("Vector layer is missing"))?;
            anyhow::ensure!(layer.visible, "Selected outlines are on a hidden layer");
            let mut entity_rings = Vec::new();
            for path in &entity.paths {
                anyhow::ensure!(path.closed, "Open vectors cannot define a V-carve region");
                entity_rings.push(path.flatten(tolerance, entity.transform)?);
            }
            // Resolve each explicitly filled object before strict region
            // validation. SVG self-intersecting filled paths have defined
            // even/odd or winding semantics; source curves remain editable.
            use i_overlay::{
                core::fill_rule::FillRule,
                float::{overlay::OverlayOptions, simplify::SimplifyShape},
            };
            let rule = match entity.fill_rule {
                VectorFillRule::EvenOdd => FillRule::EvenOdd,
                VectorFillRule::NonZero => FillRule::NonZero,
            };
            // OGC extraction splits a boundary that revisits a contact vertex
            // into simple rings, without closing the pixel-sized passage.
            rings.extend(
                entity_rings
                    .simplify_shape_custom_as::<i64>(
                        rule,
                        OverlayOptions::ogc(),
                        Default::default(),
                    )
                    .into_iter()
                    .flatten(),
            );
        }
        Region2::new(rings, tolerance)
    }

    /// Flatten selected vector entities into open and/or closed XY polylines.
    /// Rejects missing entities and hidden layers; never guesses geometry.
    pub fn profile_paths(&self, ids: &[String]) -> anyhow::Result<Vec<(Vec<Point2>, bool)>> {
        anyhow::ensure!(!ids.is_empty(), "Select vector paths for 2D profiling");
        let mut out = Vec::new();
        for id in ids {
            let entity = self
                .entities
                .iter()
                .find(|e| &e.id == id)
                .ok_or_else(|| anyhow::anyhow!("Vector entity {id} no longer exists"))?;
            let layer = self
                .layers
                .iter()
                .find(|l| l.id == entity.layer_id)
                .ok_or_else(|| anyhow::anyhow!("Vector layer is missing"))?;
            anyhow::ensure!(layer.visible, "Selected vectors are on a hidden layer");
            for path in &entity.paths {
                let pts = path.flatten(self.tolerance_mm, entity.transform)?;
                anyhow::ensure!(pts.len() >= 2, "Degenerate vector path");
                out.push((pts, path.closed));
            }
        }
        anyhow::ensure!(!out.is_empty(), "Selected vector entities contain no paths");
        Ok(out)
    }
}

pub(crate) fn sub(a: Point2, b: Point2) -> Point2 {
    [a[0] - b[0], a[1] - b[1]]
}
pub(crate) fn cross(a: Point2, b: Point2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
pub(crate) fn distance(a: Point2, b: Point2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
pub(crate) fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
pub(crate) fn segment_distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let d = sub(b, a);
    let len = d[0] * d[0] + d[1] * d[1];
    if len == 0. {
        return distance(p, a);
    }
    let q = sub(p, a);
    let t = ((q[0] * d[0] + q[1] * d[1]) / len).clamp(0., 1.);
    distance(p, lerp(a, b, t))
}
