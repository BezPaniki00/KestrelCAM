use serde::{Deserialize, Serialize};

use crate::fixture::Fixture;
use crate::kinematics::MachineConfig;
use crate::tool::{Coolant, Tool};
use crate::toolpath::LeadConfig;

pub const SCHEMA_VERSION: u32 = 5;
fn schema_version() -> u32 {
    SCHEMA_VERSION
}
fn read_schema<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(deserializer)?;
    if version > SCHEMA_VERSION {
        return Err(serde::de::Error::custom(format!(
            "Unsupported project schema {version}; supported: {SCHEMA_VERSION}"
        )));
    }
    Ok(SCHEMA_VERSION)
}
pub fn new_entity_id() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{time:x}-{:x}-{counter:x}", std::process::id())
}

/// The versioned document is still compatible with the original Job API.
pub type ProjectDocument = Job;

/// Top-level project container holding everything needed to machine a part.
///
/// A `Job` is the unit of save/load — it captures the full machining setup
/// so it can be serialized to JSON, stored on disk, and reopened later.
///
/// The part geometry (`model_path`) is referenced by file path rather than
/// embedded, keeping the JSON compact.  Call [`import_stl`] or [`import_3mf`]
/// at load time to populate the in-memory [`WorkpieceModel`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    #[serde(default = "schema_version", deserialize_with = "read_schema")]
    pub schema_version: u32,
    #[serde(default = "new_entity_id")]
    pub document_id: String,
    #[serde(default)]
    pub assets: crate::AssetStore,
    #[serde(default)]
    pub vectors: crate::geometry2d::VectorDocument,
    #[serde(default)]
    pub relief: crate::ReliefDocument,
    /// Human-readable project name.
    pub name: String,
    /// Path to the part mesh file (STL or 3MF), relative to the job file.
    pub model_path: Option<String>,
    /// Use the saved sculpted mesh as the source for relief machining.
    #[serde(default)]
    pub model_is_sculpted: bool,
    /// Identity of the immutable imported source revision (independent of path).
    #[serde(default)]
    pub model_source_id: Option<String>,
    /// Identity of an external mesh stock source (for `.omp` portability / undo-redo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_source_id: Option<String>,
    /// Multi-setup machining definitions (top/bottom/indexed sides with WCS offsets).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setups: Vec<MachiningSetup>,
    /// Index of the active setup inside [`setups`].
    #[serde(default)]
    pub active_setup: usize,
    /// Replay the same mesh repair on the original embedded source when reopening.
    #[serde(default)]
    pub repair_imported_mesh: bool,
    /// Translation applied to the imported mesh to place it in the work area.
    /// Persisted so the part shows up in the same position when a saved job
    /// is reopened. Defaults to zero for backward compatibility.
    #[serde(default)]
    pub model_position: [f64; 3],
    /// Euler XYZ orientation [degrees] applied around the imported mesh centroid.
    #[serde(default)]
    pub model_rotation_deg: [f64; 3],
    /// Non-uniform scale factors (X, Y, Z) applied around the imported mesh centroid before rotation.
    #[serde(default = "default_model_scale")]
    pub model_scale: [f64; 3],
    /// Selected raw stock material preset ID (from `MaterialLibrary`).
    #[serde(default)]
    pub material_id: Option<String>,
    /// Work origin preset relative to stock/model bounds.
    #[serde(default)]
    pub work_origin: WorkOriginPreset,
    /// Older projects used the preset as a visual reference only.
    #[serde(default)]
    pub program_uses_work_origin: bool,
    /// Physical machine-coordinate readings at the project origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_travel_reference: Option<MachineTravelReference>,
    /// Stock definition.
    pub stock: StockDef,
    /// Machine configuration for this job.
    pub machine: MachineConfig,
    /// Tool library available for this job.
    pub tools: Vec<Tool>,
    /// Fixture / clamp definitions the tool must avoid.
    #[serde(default)]
    pub fixtures: Vec<Fixture>,
    /// Ordered list of machining operations.
    pub operations: Vec<Operation>,
    /// Global settings.
    pub settings: JobSettings,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineTravelReference {
    /// Machine X and Y at project X=0, Y=0, with A=C=0.
    pub project_zero_machine_xy: [f64; 2],
    /// Machine Z with each corresponding tool's tip at project Z=0.
    /// This includes the actual length/offset used on the controller.
    pub tool_machine_z: std::collections::BTreeMap<u32, f64>,
}

impl MachineTravelReference {
    pub fn machine_offset(&self, tool_id: u32) -> Option<nalgebra::Vector3<f64>> {
        let [x, y] = self.project_zero_machine_xy;
        Some(nalgebra::Vector3::new(x, y, *self.tool_machine_z.get(&tool_id)?))
    }
}

fn default_setup_wcs() -> String {
    "G54".to_string()
}

/// Which physical orientation of the workpiece a machining setup addresses (E1.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkSide {
    #[default]
    Top,
    Bottom,
    Indexed,
}

/// A named machining setup binding side, work offset (G54–G59.3), and work origin (E1.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachiningSetup {
    #[serde(default = "new_entity_id")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub side: WorkSide,
    #[serde(default = "default_setup_wcs")]
    pub wcs_offset: String,
    #[serde(default)]
    pub work_origin: WorkOriginPreset,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_axis: Option<crate::FlipAxis>,
}

/// Active G54 work coordinate zero preset relative to stock or model bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WorkOriginPreset {
    #[default]
    TopFrontLeft,
    TopCenter,
    BottomFrontLeft,
    BottomCenter,
    ModelOrigin,
}

impl WorkOriginPreset {
    /// Compute the 3D origin coordinate `[x, y, z]` given an axis-aligned bounds box.
    pub fn point_on_bounds(self, min: [f32; 3], max: [f32; 3]) -> [f32; 3] {
        match self {
            WorkOriginPreset::TopFrontLeft => [min[0], min[1], max[2]],
            WorkOriginPreset::TopCenter => [
                (min[0] + max[0]) * 0.5,
                (min[1] + max[1]) * 0.5,
                max[2],
            ],
            WorkOriginPreset::BottomFrontLeft => [min[0], min[1], min[2]],
            WorkOriginPreset::BottomCenter => [
                (min[0] + max[0]) * 0.5,
                (min[1] + max[1]) * 0.5,
                min[2],
            ],
            WorkOriginPreset::ModelOrigin => [0.0, 0.0, 0.0],
        }
    }
}

/// Stock definition stored in the job file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum StockDef {
    /// The imported closed model is the initial, already-machined stock.
    ImportedModel,
    /// Fixed rectangular block with explicit W × D × H dimensions [mm].
    FixedBox {
        width: f64,
        depth: f64,
        height: f64,
    },
    /// Bounding-box stock with per-axis margin [mm].
    BoundingBox { margin: [f64; 3] },
    /// Cylindrical stock.
    Cylinder { diameter: f64, height: f64 },
    /// Stock defined by a separate mesh file.
    MeshFile { path: String },
}

impl Default for StockDef {
    fn default() -> Self {
        StockDef::BoundingBox {
            margin: [5.0, 5.0, 5.0],
        }
    }
}

impl StockDef {
    pub fn validate(&self) -> anyhow::Result<()> {
        match self {
            Self::ImportedModel => {}
            Self::FixedBox {
                width,
                depth,
                height,
            } => anyhow::ensure!(
                width.is_finite()
                    && *width > 0.
                    && depth.is_finite()
                    && *depth > 0.
                    && height.is_finite()
                    && *height > 0.,
                "Fixed stock width, depth, and height must be positive"
            ),
            Self::BoundingBox { margin } => anyhow::ensure!(
                margin.iter().all(|v| v.is_finite() && *v >= 0.),
                "Stock margins must be finite and non-negative"
            ),
            Self::Cylinder { diameter, height } => anyhow::ensure!(
                diameter.is_finite() && *diameter > 0. && height.is_finite() && *height > 0.,
                "Stock diameter and height must be positive"
            ),
            Self::MeshFile { path } => {
                anyhow::ensure!(
                    !path.trim().is_empty(),
                    "Stock mesh file path cannot be empty"
                );
            }
        }
        Ok(())
    }
    /// Convert the job-level stock definition into a core `StockShape`.
    pub fn to_shape(&self) -> crate::model::StockShape {
        match self {
            StockDef::ImportedModel => crate::model::StockShape::ImportedModel,
            StockDef::FixedBox {
                width,
                depth,
                height,
            } => crate::model::StockShape::FixedBox {
                width: *width,
                depth: *depth,
                height: *height,
            },
            StockDef::BoundingBox { margin } => crate::model::StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(margin[0], margin[1], margin[2]),
            },
            StockDef::Cylinder { diameter, height } => crate::model::StockShape::Cylinder {
                diameter: *diameter,
                height: *height,
            },
            StockDef::MeshFile { .. } => {
                // Placeholder: fallback to bounding box for now if mesh isn't loaded
                crate::model::StockShape::BoundingBox {
                    margin: nalgebra::Vector3::new(5.0, 5.0, 5.0),
                }
            }
        }
    }
}

/// A single machining operation in the job's operation list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Operation {
    /// Stable identity independent of position/name in the operation list.
    #[serde(default = "new_entity_id")]
    pub id: String,
    /// Display name.
    pub name: String,
    /// Which tool (by id) from `Job::tools`.
    pub tool_id: u32,
    /// Strategy name (e.g. "3+2 Indexed", "Adaptive Clearing").
    pub strategy: String,
    /// Strategy parameters serialized as JSON value (strategy-specific).
    pub params: serde_json::Value,
    /// Spindle speed [RPM].
    pub spindle_speed: f64,
    /// Cutting feed rate [mm/min] for lateral moves. `0.0` means "use whatever
    /// the strategy embeds in each toolpath point".
    #[serde(default)]
    pub feed_rate: f64,
    /// Plunge feed rate [mm/min] for axial entry moves. `0.0` falls back to
    /// `feed_rate * 0.5`.
    #[serde(default)]
    pub plunge_rate: f64,
    /// Coolant mode active for this operation.
    #[serde(default)]
    pub coolant: Coolant,
    /// Free-form G-code injected at the start of this operation, after the
    /// spindle and coolant have been turned on. Use for probing, axis homing,
    /// or any controller-specific setup.
    #[serde(default)]
    pub gcode_command: String,
    /// Stock to leave on the finished part [mm]. Roughing ops typically set
    /// this to 0.2–0.5 mm so a finishing op can come back and skim to size.
    /// At generate time the value is auto-injected into the strategy's
    /// `stock_to_leave` parameter (when the strategy honours it).
    #[serde(default)]
    pub stock_to_leave: f64,
    /// Lead-in / lead-out shaping applied as a post-pass to the generated
    /// toolpath. Default `LeadKind::None` keeps the strategy's plunge
    /// entry, so existing jobs round-trip unchanged.
    #[serde(default)]
    pub leads: LeadConfig,
    /// Whether this operation is enabled.
    pub enabled: bool,
}

/// Global job settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSettings {
    /// Safe Z height for rapid retracts above the stock [mm].
    pub safe_z: f64,
    /// Clearance height above the stock top for rapid traverse [mm].
    pub clearance_z: f64,
    /// Lead-in distance for plunge moves [mm].
    pub lead_in: f64,
    /// Global tolerance for toolpath linearization [mm].
    pub tolerance: f64,
    /// Tessellation options for Open CASCADE STEP import.
    #[serde(default)]
    pub step_import: crate::StepImportOptions,
}

impl Default for JobSettings {
    fn default() -> Self {
        JobSettings {
            safe_z: 25.0,
            clearance_z: 5.0,
            lead_in: 2.0,
            tolerance: 0.01,
            step_import: crate::StepImportOptions::default(),
        }
    }
}

impl Default for Job {
    fn default() -> Self {
        use crate::kinematics::default_machines::default_trunnion_config;

        Job {
            schema_version: SCHEMA_VERSION,
            document_id: new_entity_id(),
            assets: Default::default(),
            vectors: Default::default(),
            relief: Default::default(),
            name: "Untitled Job".into(),
            model_path: None,
            model_is_sculpted: false,
            model_source_id: None,
            stock_source_id: None,
            setups: Vec::new(),
            active_setup: 0,
            repair_imported_mesh: false,
            model_position: [0.0, 0.0, 0.0],
            model_rotation_deg: [0.0, 0.0, 0.0],
            model_scale: [1.0, 1.0, 1.0],
            material_id: Some("al-6061".into()),
            work_origin: WorkOriginPreset::default(),
            program_uses_work_origin: false,
            machine_travel_reference: None,
            stock: StockDef::default(),
            machine: default_trunnion_config(),
            tools: vec![
                Tool::flat_end(1, "6mm Flat End", 6.0, 20.0),
                Tool::ball_end(2, "6mm Ball End", 6.0, 20.0),
            ],
            fixtures: Vec::new(),
            operations: Vec::new(),
            settings: JobSettings::default(),
        }
    }
}

impl Job {
    /// Ensure at least one default setup exists reflecting the current WCS and origin.
    pub fn ensure_default_setup(&mut self) {
        if self.setups.is_empty() {
            let wcs = if self.machine.post_config.work_offset.trim().is_empty() {
                "G54".to_string()
            } else {
                self.machine.post_config.work_offset.clone()
            };
            self.setups.push(MachiningSetup {
                id: new_entity_id(),
                name: format!("Strona górna ({wcs})"),
                side: WorkSide::Top,
                wcs_offset: wcs,
                work_origin: self.work_origin,
                flip_axis: None,
            });
            self.active_setup = 0;
        } else if self.active_setup >= self.setups.len() {
            self.active_setup = 0;
        }
    }

    /// Add a new validated machining setup (top, bottom, or indexed side) and return its index.
    pub fn add_setup(
        &mut self,
        name: impl Into<String>,
        side: WorkSide,
        wcs_offset: impl Into<String>,
        work_origin: WorkOriginPreset,
        flip_axis: Option<crate::FlipAxis>,
    ) -> anyhow::Result<usize> {
        let name = name.into();
        anyhow::ensure!(!name.trim().is_empty(), "Setup name cannot be empty");
        let wcs = wcs_offset.into().trim().to_ascii_uppercase();
        let valid_wcs = matches!(
            wcs.as_str(),
            "G54" | "G55" | "G56" | "G57" | "G58" | "G59" | "G59.1" | "G59.2" | "G59.3"
        );
        anyhow::ensure!(valid_wcs, "Unsupported WCS offset for setup: {wcs}");
        self.ensure_default_setup();
        self.setups.push(MachiningSetup {
            id: new_entity_id(),
            name,
            side,
            wcs_offset: wcs,
            work_origin,
            flip_axis,
        });
        Ok(self.setups.len() - 1)
    }

    /// Activate the setup at `index`, synchronizing the machine WCS offset and work origin.
    pub fn activate_setup(&mut self, index: usize) -> anyhow::Result<()> {
        let setup = self
            .setups
            .get(index)
            .ok_or_else(|| anyhow::anyhow!("Setup index {index} out of bounds"))?
            .clone();
        self.active_setup = index;
        self.machine.post_config.work_offset = setup.wcs_offset;
        self.work_origin = setup.work_origin;
        self.program_uses_work_origin = true;
        Ok(())
    }

    /// Convert legacy inline images once, at the document boundary.
    pub fn migrate_image_assets(&mut self) -> anyhow::Result<()> {
        use anyhow::Context;
        for entity in &self.vectors.entities {
            if let Some(id) = &entity.source_image_id {
                self.assets.get(id).with_context(|| format!(
                    "Vector '{}': restore image {id} or import the source again", entity.name
                ))?;
            }
        }
        for component in &self.relief.components {
            if let crate::ReliefSource::BitmapHeight { image_asset_id: id, .. } = &component.source {
                self.assets.get(id).with_context(|| format!(
                    "Relief '{}': restore image {id} or choose another bitmap", component.name
                ))?;
            }
        }
        for operation in &mut self.operations {
            if let Some(value) = operation
                .params
                .get("image")
                .filter(|image| !image.is_null())
                .cloned()
            {
                let id = serde_json::from_value(value)
                    .map_err(anyhow::Error::from)
                    .and_then(|image| self.assets.insert(image))
                    .with_context(|| format!(
                        "Operation '{}': import a valid bitmap again", operation.name
                    ))?;
                operation.params.as_object_mut().unwrap().remove("image");
                operation.params["image_asset_id"] = serde_json::Value::String(id);
            }
            if let Some(id) = operation.params.get("image_asset_id").filter(|v| !v.is_null()) {
                let id = id.as_str().with_context(|| format!(
                    "Operation '{}': invalid image ID, import the source again", operation.name
                ))?;
                self.assets.get(id).with_context(|| format!(
                    "Operation '{}': restore image {id} or import the source again", operation.name
                ))?;
            }
        }
        Ok(())
    }
    /// Sources are immutable and referenced by IDs, so history and generation
    /// stamps need no pixel payload. Restore snapshots with the session store.
    pub fn state_snapshot(&self) -> Result<Vec<u8>, serde_json::Error> {
        self.snapshot(true)
    }

    /// Fixture geometry and the machine reference affect verification and the
    /// viewport. Toolpath generation does not consume them.
    pub fn toolpath_snapshot(&self) -> Result<Vec<u8>, serde_json::Error> {
        self.snapshot(false)
    }

    fn snapshot(&self, include_verification: bool) -> Result<Vec<u8>, serde_json::Error> {
        let mut state = self.clone();
        state.assets = Default::default();
        if !include_verification {
            state.vectors.guides.clear();
            state.vectors.dimensions.clear();
            state.vectors.groups.clear();
            state.vectors.plates = Default::default();
            for entity in &mut state.vectors.entities {
                entity.source_text = None;
            }
            state.fixtures.clear();
            state.machine_travel_reference = None;
            state.machine.geometry = Default::default();
        }
        serde_json::to_vec(&state)
    }

    /// Resolve `self.stock` into a concrete [`crate::model::StockShape`],
    /// using `stock_mesh` (if already loaded/cached) or loading from `MeshFile::path`.
    pub fn resolve_stock_shape(
        &self,
        stock_mesh: Option<&std::sync::Arc<parry3d::shape::TriMesh>>,
    ) -> anyhow::Result<crate::model::StockShape> {
        match &self.stock {
            StockDef::MeshFile { path } => {
                if let Some(mesh) = stock_mesh {
                    crate::stock_grid::ValidatedSolid::from_mesh(mesh)
                        .map_err(|e| anyhow::anyhow!("Stock mesh is not a closed manifold solid: {e:#}"))?;
                    Ok(crate::model::StockShape::Mesh { mesh: mesh.clone() })
                } else {
                    anyhow::ensure!(
                        !path.trim().is_empty(),
                        "Stock mesh file path cannot be empty"
                    );
                    let mesh = load_stock_mesh(std::path::Path::new(path))?;
                    Ok(crate::model::StockShape::Mesh { mesh })
                }
            }
            other => {
                other.validate()?;
                Ok(other.to_shape())
            }
        }
    }
    pub fn validate_document(&self) -> anyhow::Result<()> {
        self.vectors.validate()?;
        self.relief.validate()?;
        anyhow::ensure!(
            self.schema_version <= SCHEMA_VERSION,
            "Unsupported project schema"
        );
        anyhow::ensure!(!self.document_id.is_empty(), "Project identity is missing");
        self.stock.validate()?;
        self.machine.geometry.validate()?;
        self.settings.step_import.validate()?;
        anyhow::ensure!(
            self.model_position
                .iter()
                .all(|v| v.is_finite() && v.abs() <= f32::MAX as f64),
            "Invalid model position"
        );
        anyhow::ensure!(
            self.model_scale
                .iter()
                .all(|v| v.is_finite() && (0.001..=1000.0).contains(v)),
            "Invalid model scale"
        );
        let mut ids = std::collections::HashSet::new();
        for operation in &self.operations {
            anyhow::ensure!(
                !operation.id.is_empty() && ids.insert(&operation.id),
                "Duplicate or empty operation identity"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_reference_round_trips_without_invalidating_toolpaths() {
        let mut job = Job::default();
        let generation = job.toolpath_snapshot().unwrap();
        let document = job.state_snapshot().unwrap();
        let reference = MachineTravelReference {
            project_zero_machine_xy: [110., 50.],
            tool_machine_z: [(1, -70.), (2, -30.)].into(),
        };
        job.machine_travel_reference = Some(reference.clone());
        assert_eq!(job.toolpath_snapshot().unwrap(), generation);
        assert_ne!(job.state_snapshot().unwrap(), document);
        let decoded: Job = serde_json::from_slice(&job.state_snapshot().unwrap()).unwrap();
        assert_eq!(decoded.machine_travel_reference, Some(reference));
    }

    #[test]
    fn job_serde_roundtrip() {
        let job = Job::default();
        let json = serde_json::to_string_pretty(&job).unwrap();
        let decoded: Job = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.name, "Untitled Job");
        assert_eq!(decoded.tools.len(), 2);
        assert_eq!(decoded.machine.name, "Hobby A-C Trunnion");
    }
    #[test]
    fn unversioned_jobs_migrate_and_future_schemas_are_rejected() {
        let mut value = serde_json::to_value(Job::default()).unwrap();
        value.as_object_mut().unwrap().remove("schema_version");
        value.as_object_mut().unwrap().remove("document_id");
        value["operations"] = serde_json::json!([{"name":"old","tool_id":1,"strategy":"3+2 Indexed","params":{},"spindle_speed":10000.,"enabled":true}]);
        let migrated: Job = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(migrated.schema_version, SCHEMA_VERSION);
        assert!(!migrated.operations[0].id.is_empty());
        let restored: Job =
            serde_json::from_slice(&serde_json::to_vec(&migrated).unwrap()).unwrap();
        assert_eq!(restored.document_id, migrated.document_id);
        assert_eq!(restored.operations[0].id, migrated.operations[0].id);
        value["schema_version"] = serde_json::json!(SCHEMA_VERSION + 1);
        assert!(serde_json::from_value::<Job>(value).is_err());
    }
    #[test]
    fn missing_image_names_the_affected_operation_or_relief() {
        let mut job = Job::default();
        job.relief.components.push(serde_json::from_value(serde_json::json!({
            "id":"a", "name":"Medalion", "enabled":true, "source":{
                "kind":"bitmap_height", "image_asset_id":"missing_img",
                "origin":[0.,0.], "width_mm":20., "height_mm":20., "z_height_mm":2.
            }
        })).unwrap());
        let error = job.migrate_image_assets().unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("Medalion") && message.contains("missing_img"), "{message}");
        job.relief.components.clear();
        job.operations.push(serde_json::from_value(serde_json::json!({
            "name":"Monogram", "tool_id":1, "strategy":"Projected V-Carve",
            "params":{"image_asset_id":"missing_img"}, "spindle_speed":10000., "enabled":true
        })).unwrap());
        let error = job.migrate_image_assets().unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("Monogram") && message.contains("missing_img"), "{message}");
    }

    #[test]
    fn migrated_snapshots_contain_references_instead_of_repeated_pixels() {
        let mut job = Job::default();
        let operation:Operation=serde_json::from_value(serde_json::json!({"name":"image","tool_id":1,"strategy":"Projected V-Carve","params":{"image":{"width":512,"height":512,"pixels":vec![0_u8;512*512]}},"spindle_speed":10000.,"enabled":true})).unwrap();
        job.operations.push(operation.clone());
        let mut second = operation;
        second.id = new_entity_id();
        job.operations.push(second);
        job.migrate_image_assets().unwrap();
        assert!(job.state_snapshot().unwrap().len() < 16_000);
        assert_eq!(
            job.operations[0].params["image_asset_id"],
            job.operations[1].params["image_asset_id"]
        );
        let id = job.operations[0].params["image_asset_id"].as_str().unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &job.assets.get(id).unwrap(),
            &job.clone().assets.get(id).unwrap()
        ));
        assert!(serde_json::to_vec(&job).unwrap().len() > 500_000);
    }

    #[test]
    fn work_origin_preset_defaults_and_points() {
        let def = WorkOriginPreset::default();
        assert_eq!(def, WorkOriginPreset::TopFrontLeft);

        let min = [-100.0, -75.0, 0.0];
        let max = [100.0, 75.0, 24.0];
        assert_eq!(WorkOriginPreset::TopFrontLeft.point_on_bounds(min, max), [-100.0, -75.0, 24.0]);
        assert_eq!(WorkOriginPreset::TopCenter.point_on_bounds(min, max), [0.0, 0.0, 24.0]);
        assert_eq!(WorkOriginPreset::BottomFrontLeft.point_on_bounds(min, max), [-100.0, -75.0, 0.0]);
        assert_eq!(WorkOriginPreset::BottomCenter.point_on_bounds(min, max), [0.0, 0.0, 0.0]);
        assert_eq!(WorkOriginPreset::ModelOrigin.point_on_bounds(min, max), [0.0, 0.0, 0.0]);

        let json = serde_json::to_value(Job::default()).unwrap();
        let mut stripped = json.clone();
        stripped.as_object_mut().unwrap().remove("work_origin");
        let parsed: Job = serde_json::from_value(stripped).unwrap();
        assert_eq!(parsed.work_origin, WorkOriginPreset::TopFrontLeft);
    }

    #[test]
    fn multi_setup_switches_wcs_origin_and_roundtrips_json() {
        let mut job = Job::default();
        let bottom_idx = job
            .add_setup(
                "Strona dolna",
                WorkSide::Bottom,
                "G55",
                WorkOriginPreset::BottomFrontLeft,
                Some(crate::FlipAxis::FlipAroundX),
            )
            .unwrap();
        assert_eq!(bottom_idx, 1);
        job.activate_setup(bottom_idx).unwrap();
        assert_eq!(job.machine.post_config.work_offset, "G55");
        assert_eq!(job.work_origin, WorkOriginPreset::BottomFrontLeft);
        assert!(job.program_uses_work_origin);
        assert!(job.add_setup("Bad", WorkSide::Top, "G99", WorkOriginPreset::TopCenter, None).is_err());

        let json = serde_json::to_string(&job).unwrap();
        let back: Job = serde_json::from_str(&json).unwrap();
        assert_eq!(back.setups.len(), 2);
        assert_eq!(back.active_setup, 1);
        assert_eq!(back.setups[1].wcs_offset, "G55");
        assert_eq!(back.setups[1].flip_axis, Some(crate::FlipAxis::FlipAroundX));
    }

    #[test]
    fn model_scale_defaults_roundtrips_and_validates() {
        let mut json = serde_json::to_value(Job::default()).unwrap();
        json.as_object_mut().unwrap().remove("model_scale");
        let back_compat: Job = serde_json::from_value(json).unwrap();
        assert_eq!(back_compat.model_scale, [1.0, 1.0, 1.0]);

        let mut scaled = Job::default();
        scaled.model_scale = [1.5, 0.75, 2.0];
        scaled.validate_document().unwrap();
        let encoded = serde_json::to_string(&scaled).unwrap();
        let decoded: Job = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.model_scale, [1.5, 0.75, 2.0]);

        for bad in [[0.0, 1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, f64::NAN], [1001.0, 1.0, 1.0]] {
            let mut invalid = Job::default();
            invalid.model_scale = bad;
            assert!(invalid.validate_document().is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn stock_mesh_loader_accepts_closed_stl_and_rejects_open_mesh() {
        let mut buf = Vec::new();
        let v = |x: f32, y: f32, z: f32| stl_io::Vector::new([x, y, z]);
        let tri = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| stl_io::Triangle {
            normal: stl_io::Vector::new([0.0, 0.0, 0.0]),
            vertices: [v(a[0], a[1], a[2]), v(b[0], b[1], b[2]), v(c[0], c[1], c[2])],
        };
        let s = 20.0f32;
        let cube = vec![
            tri([0., 0., 0.], [s, s, 0.], [s, 0., 0.]),
            tri([0., 0., 0.], [0., s, 0.], [s, s, 0.]),
            tri([0., 0., s], [s, 0., s], [s, s, s]),
            tri([0., 0., s], [s, s, s], [0., s, s]),
            tri([0., 0., 0.], [s, 0., 0.], [s, 0., s]),
            tri([0., 0., 0.], [s, 0., s], [0., 0., s]),
            tri([0., s, 0.], [s, s, s], [s, s, 0.]),
            tri([0., s, 0.], [0., s, s], [s, s, s]),
            tri([0., 0., 0.], [0., s, s], [0., s, 0.]),
            tri([0., 0., 0.], [0., 0., s], [0., s, s]),
            tri([s, 0., 0.], [s, s, 0.], [s, s, s]),
            tri([s, 0., 0.], [s, s, s], [s, 0., s]),
        ];
        stl_io::write_stl(&mut buf, cube.iter().cloned()).unwrap();
        let mesh = load_stock_mesh_bytes("stl", &buf).unwrap();
        assert_eq!(mesh.indices().len(), 12);

        let mut job = Job::default();
        job.stock = StockDef::MeshFile {
            path: "relocated/stock.stl".into(),
        };
        job.stock.validate().unwrap();
        let resolved = job.resolve_stock_shape(Some(&mesh)).unwrap();
        assert!(matches!(resolved, crate::model::StockShape::Mesh { .. }));

        // Open mesh (missing top face) must be rejected
        let mut open_buf = Vec::new();
        stl_io::write_stl(&mut open_buf, cube[..10].iter().cloned()).unwrap();
        assert!(load_stock_mesh_bytes("stl", &open_buf).is_err());

        // Empty MeshFile path fails validation
        let bad_def = StockDef::MeshFile {
            path: "   ".into(),
        };
        assert!(bad_def.validate().is_err());
    }
}

/// Load a raw stock mesh file (`.stl` or `.3mf`) and validate it as a closed manifold solid.
pub fn load_stock_mesh(path: &std::path::Path) -> anyhow::Result<std::sync::Arc<parry3d::shape::TriMesh>> {
    use anyhow::Context;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let bytes = std::fs::read(path)
        .with_context(|| format!("Cannot read stock mesh file: {}", path.display()))?;
    load_stock_mesh_bytes(ext, &bytes)
        .with_context(|| format!("Invalid stock mesh file: {}", path.display()))
}

/// Parse raw stock mesh bytes (`"stl"` or `"3mf"`) and validate closed manifold topology.
pub fn load_stock_mesh_bytes(
    ext: &str,
    bytes: &[u8],
) -> anyhow::Result<std::sync::Arc<parry3d::shape::TriMesh>> {
    use anyhow::Context;
    let norm = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let mut cursor = std::io::Cursor::new(bytes);
    let model = match norm.as_str() {
        "stl" => crate::import::import_stl_reader(&mut cursor)?,
        "3mf" => crate::import::import_3mf_reader(cursor)?,
        _ => anyhow::bail!("Unsupported stock mesh extension '.{norm}'; expected .stl or .3mf"),
    };
    crate::stock_grid::ValidatedSolid::from_mesh(&model.mesh)
        .context("Stock mesh must be a closed, manifold solid")?;
    Ok(std::sync::Arc::new(model.mesh))
}

fn default_model_scale() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}
