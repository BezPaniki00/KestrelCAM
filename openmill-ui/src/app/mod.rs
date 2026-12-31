mod contacts;
mod deviation;
mod design;
mod file_actions;
mod fixtures;
mod gizmo;
mod machine_geometry;
mod logo;
mod menu;
mod panels;
mod projection_face;
mod shortcuts;
mod sidebar;
mod smoke;
mod strategy_params;
mod tabs;
mod theme;
mod tooltips;
mod viewcube;
mod workflow_wizard;

use strategy_params::{default_params_for, show_strategy_params};

use std::path::PathBuf;

use eframe::egui;
use eframe::egui_wgpu;
use openmill_core::*;

use crate::autosave::{self, Autosave, Recovery};
use crate::bundle::ModelBlob;
use crate::generate::{GenMsg, GenerationTask};
use crate::history::History;
use crate::viewport::{OrbitCamera, Viewport};

// ── Strategy names ──────────────────────────────────────────────────────────

const STRATEGIES: &[&str] = &[
    "3+2 Indexed",
    "4+1 Indexed",
    "Adaptive Clearing",
    "Pocket Clearing",
    "Contour Parallel",
    "Surface Normal 5-Axis",
    "Swarf 5-Axis",
    "Geodesic Parallel",
    "5-Axis Pencil Tracing",
    "5-Axis Drilling",
    "Tapping",
    "Thread Milling",
    "Simultaneous 4-Axis",
    "Simultaneous 5-Axis Roughing",
    "Projected V-Carve",
    "Outline V-Carve",
    "2D Profile",
    "2D Pocket",
    "Chamfer 2D",
    "Relief Roughing",
    "Relief Finishing",
    "Fluting",
    "Quick Engrave",
    "V-Carve Inlay",
    "Profile Inlay",
    "Prism Carving",
    "Moulding",
    "Photo V-Carve",
    "Sketch Carve",
    "Diamond Drag",
    "Texture",
    "Laser Cut / Engrave",
];

// ── App state ───────────────────────────────────────────────────────────────

pub struct OpenMillApp {
    design: design::DesignState,
    job: Job,
    model: Option<WorkpieceModel>,

    // Per-operation generated toolpaths (parallel to job.operations).
    toolpaths: Vec<Vec<Toolpath>>,
    toolpaths_job: Option<Vec<u8>>,
    job_timing: crate::setup_sheet::JobTiming,
    generation_problem: Option<String>,

    // Selection
    selected_tool: Option<usize>,
    selected_op: Option<usize>,
    selected_fixture: Option<usize>,
    placing_fixture: bool,
    show_fixtures: bool,
    show_machine_bodies: bool,

    // 3D viewport
    render_state: Option<egui_wgpu::RenderState>,
    viewport: Option<Viewport>,
    camera: OrbitCamera,

    // Status log
    log: Vec<String>,

    // Simulation
    sim_playing: bool,
    sim_play_all: bool,
    sim_progress: f32,
    sim_prev_progress: f64,
    sim_playback_progress: f64,
    sim_use_nc_time: bool,
    sim_nc_seconds: Option<f64>,
    sim_speed: f32,
    sim_dwells: openmill_core::toolpath::playback::PlaybackDwells,
    sim_gcode: Vec<(String, Option<usize>)>,
    nc_follow: panels::NcFollow,
    sim_rotary_angles: Vec<[f64; 2]>,
    sim_show_full_path: bool,
    sim_show_path: bool,
    sim_show_tool: bool,
    sim_show_guides: bool,
    sim_show_reference: bool,
    sim_color_operations: bool,
    sim_material: Option<&'static str>,
    sim_op_idx: Option<usize>,
    sim_collisions: Vec<nalgebra::Point3<f32>>,
    verified_contact: Option<contacts::VerifiedContact>,
    /// State of the per-frame voxel fast-forward. When the user
    /// switches to operation `target_op` we have to replay every
    /// prior op's carving onto a fresh voxel grid; doing all of it in
    /// one frame freezes the UI on heavy multi-orientation jobs (12+
    /// toolpaths × hundreds of points). Instead we record where we
    /// are in the replay and process a small budget of carves per
    /// frame — see `process_voxel_replay`.
    pending_voxel_replay: Option<PendingVoxelReplay>,

    /// Current 3D viewport mode. `Plan` shows the original part mesh for path
    /// setup; `Simulation` hides the mesh and shows the carved voxel stock so
    /// the user sees what material is left after each operation.
    view_mode: ViewMode,

    /// Unit displayed in the stock-size editor (mm or decimal inch). Doesn't
    /// affect the underlying job — the data model is always millimetres.
    stock_units: StockUnits,

    /// Recognised geometric features on the current model (holes, etc.).
    /// Populated by `Detect Holes` in the Features section, used by ops like
    /// 5-Axis Drilling. Cleared when a new model is imported.
    features: Vec<openmill_core::Feature>,

    /// When `true`, a left-click in the viewport raycasts the mesh and
    /// flood-fills coplanar neighbours into a `Feature` (auto-classified by
    /// normal direction). Drag still orbits the camera so the user can keep
    /// the same UX.
    pick_face_mode: bool,
    projection_picker: projection_face::FacePicker,
    active_heightfield: Option<openmill_core::Heightfield>,
    sculpt_pending: bool,
    sculpt_mode: bool,
    sculpt_kind: openmill_core::SculptBrushKind,
    sculpt_radius_mm: f64,
    sculpt_strength: f64,
    sculpt_preserve_zero: bool,
    sculpt_last_xy: Option<[f64; 2]>,
    curved_kind_idx: usize,
    curved_radius_mm: f64,
    relief_gap_above_mm: f64,
    relief_target_thickness_mm: f64,
    relief_history: openmill_core::ReliefDeltaHistory,
    tile_axis: openmill_core::TileAxis,
    tile_size_mm: f64,
    tile_overlap_mm: f64,
    wrap_axis: openmill_core::WrapAxis,
    wrap_radius_mm: f64,

    /// When `true`, the viewport renders the machine's linear-travel limits
    /// as a wireframe box. Off by default to keep the scene uncluttered;
    /// users flip it on to verify their part is inside the work area.
    show_envelope: bool,

    /// "Verify" view: shade the carved stock surface by signed distance to
    /// the target part mesh — Fusion-style deviation heatmap. The SDF is
    /// computed lazily the first time the toggle flips on, then cached.
    verify_mode: bool,
    verify_tolerance_mm: f32,
    deviation: deviation::DeviationState,

    /// Render the simulated stock as a marching-cubes iso-surface
    /// (smooth lit mesh) instead of ray-marching the voxel volume.
    /// Off by default; the ray-march is the path that supports Verify
    /// mode's deviation heatmap and updates incrementally during play.
    show_iso_surface: bool,
    // Tab system
    active_tab: AppTab,

    // Libraries
    machine_library: MachineLibrary,

    // Undo / redo + autosave
    history: History,
    autosave: Autosave,
    /// If `Some`, the previous session had an unsaved autosave on disk.
    /// A modal is shown until the user picks Recover or Discard.
    recovery_offer: Option<Recovery>,

    /// Raw bytes of the currently imported model, kept so a `.omp` bundle
    /// save can re-embed the original file faithfully. `None` if no model
    /// has been imported, or if the model was loaded by re-deriving from
    /// a non-bundled source we can't preserve.
    imported_model: Option<ModelBlob>,
    stock_blob: Option<ModelBlob>,
    stock_mesh: Option<std::sync::Arc<parry3d::shape::TriMesh>>,
    stock_mesh_error: Option<String>,
    tool_library_doc: Option<ToolLibraryDocument>,
    model_sources: crate::model_sources::ModelSources,
    smoke_test: Option<smoke::SmokeTest>,

    /// Active background-generation task, if any. While `Some`, the UI shows
    /// a progress bar + cancel button and routes finished toolpaths into
    /// `self.toolpaths` as messages arrive.
    generation: Option<GenerationTask>,
    nc_check: Option<file_actions::PendingNc>,
    /// Active background model-import task (non-blocking STEP/STL/3MF import).
    model_import: Option<crate::import_task::ModelImportTask>,
    /// Active background 256³ model-stock mask initialization task.
    stock_mask_task: Option<crate::stock_cache::StockMaskTask>,
    /// Live UI language (`Lang::Pl` or `Lang::En`).
    lang: theme::Lang,
    ui_mode: theme::UiMode,
    /// Expandable log drawer inside the bottom status bar.
    show_log_drawer: bool,
    /// Categorized strategy picker dialog (`+ Add Operation`).
    show_add_op_modal: bool,
    /// Viewport stock rendering style (Solid, Translucent, Wireframe, Auto).
    stock_render_mode: crate::viewport::StockRenderMode,
    /// Alpha opacity for translucent stock preview (`0.12..=0.92`).
    stock_opacity: f32,
    /// Draw projected X/Y/Z stock dimensions & G54 badge in the 3D viewport.
    show_stock_dims: bool,
    /// Render the slotted CNC spoilboard table beneath the workpiece.
    show_spoilboard: bool,
    /// PrusaSlicer-style floating 3D manipulation toolbar & gizmo state.
    manip3d: gizmo::Gizmo3DState,
    /// CNC Streamer / TCP Bridge UI state (E15F).
    streamer_ui: StreamerUiState,
    /// Shared library package UI state (E15C).
    shared_lib_read_only: bool,
    shared_lib_status: Option<String>,
    /// General freeform mesh UV mapping options (E14.2).
    uv_align_normal: bool,
    uv_max_stretch: f64,
    /// Declarative JSON command script panel state (E15B).
    command_script_text: String,
    command_script_status: Option<String>,
    /// Internal clipboard for 3D fixtures, operations, or model transform (Ctrl+C/X/V).
    clipboard_3d: Option<shortcuts::Clipboard3D>,
    /// Startup workflow decision-tree wizard & dismissible next-step guide.
    wizard: workflow_wizard::WizardState,
}

#[derive(Debug, Clone)]
pub(super) struct StreamerUiState {
    pub use_tcp_bridge: bool,
    pub tcp_addr: String,
    pub check_work_offset: bool,
    pub last_status: Option<String>,
    pub last_report: Option<String>,
    pub last_error: Option<String>,
}

impl Default for StreamerUiState {
    fn default() -> Self {
        Self {
            use_tcp_bridge: false,
            tcp_addr: "127.0.0.1:23".into(),
            check_work_offset: true,
            last_status: None,
            last_report: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTab {
    Setup,
    Design,
    Sculpt,
    Manufacturing,
    Simulate,
    Machine,
    Tools,
}

/// Cursor through the voxel-carve replay that follows an
/// op-selection change in Simulation view. The replay walks
/// `toolpaths[0..target_op]` in order, calling `carve_voxel` for
/// every cutting point pair. To avoid blocking the UI when the
/// previous op is a 12-pass Multi-Axis Roughing job (~10 000 carve
/// dispatches), we process at most [`VOXEL_REPLAY_BUDGET_PER_FRAME`]
/// carves per frame and request a repaint until the cursors reach
/// `target_op`.
#[derive(Debug, Clone, Copy)]
pub struct PendingVoxelReplay {
    pub target_op: usize,
    pub cur_op: usize,
    pub cur_tp: usize,
    pub cur_pt: usize,
    /// Optional partial starting progress (`0.0..=1.0`) for `cur_op` when
    /// resuming cumulatively from an already-carved prior operation.
    pub start_progress: Option<f64>,
}

/// How many GPU carve dispatches we permit per frame while
/// fast-forwarding the voxel grid through prior operations.
/// The cursor resumes next frame when this dispatch budget is exhausted.
const VOXEL_REPLAY_BUDGET_PER_FRAME: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// Show the original part mesh — used for setting up jobs and reviewing
    /// generated toolpaths.
    Plan,
    /// Hide the part mesh, show the voxel stock as it gets carved — used to
    /// verify what material is left after each operation.
    Simulation,
}

/// Where to send a feature when the user clicks "→ <Strategy>" in the
/// Features panel. Each variant maps to a strategy name and knows how to
/// append to (or replace) the op's feature-driven list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeatureAssignTarget {
    Drilling,
    Tapping,
    ThreadMill,
    PocketClearing,
}

fn feature_to_axial_hole(feature: &openmill_core::Feature) -> Option<openmill_core::strategies::Hole> {
    let mut hole = openmill_core::feature_to_hole(feature)?;
    // A detected feature describes depth into the material. The drilling and
    // tapping strategies need the tool axis pointing toward the spindle.
    hole.axis = -hole.axis;
    Some(hole)
}

impl FeatureAssignTarget {
    fn expected_strategy(self) -> &'static str {
        match self {
            FeatureAssignTarget::Drilling => "5-Axis Drilling",
            FeatureAssignTarget::Tapping => "Tapping",
            FeatureAssignTarget::ThreadMill => "Thread Milling",
            FeatureAssignTarget::PocketClearing => "Pocket Clearing",
        }
    }
    /// Append the feature to the op's list. Returns the new list length, or
    /// `None` if the feature kind is incompatible.
    fn append_one(
        self,
        op: &mut openmill_core::Operation,
        f: &openmill_core::Feature,
    ) -> Option<usize> {
        match self {
            FeatureAssignTarget::Drilling => {
                let hole = feature_to_axial_hole(f)?;
                let mut p: openmill_core::DrillingParams =
                    openmill_core::decode_params(&op.params).ok()?;
                if p.holes.contains(&hole) {
                    return None;
                }
                p.holes.push(hole);
                let n = p.holes.len();
                op.params = serde_json::to_value(&p).unwrap();
                Some(n)
            }
            FeatureAssignTarget::Tapping => {
                let hole = feature_to_axial_hole(f)?;
                let mut p: openmill_core::TappingParams =
                    openmill_core::decode_params(&op.params).ok()?;
                if p.holes.contains(&hole) {
                    return None;
                }
                p.holes.push(hole);
                let n = p.holes.len();
                op.params = serde_json::to_value(&p).unwrap();
                Some(n)
            }
            FeatureAssignTarget::ThreadMill => {
                let hole = openmill_core::feature_to_hole(f)?;
                let mut p: openmill_core::ThreadMillingParams =
                    openmill_core::decode_params(&op.params).ok()?;
                if p.holes.contains(&hole) {
                    return None;
                }
                p.holes.push(hole);
                let n = p.holes.len();
                op.params = serde_json::to_value(&p).unwrap();
                Some(n)
            }
            FeatureAssignTarget::PocketClearing => {
                let pocket = openmill_core::PocketRef::from_feature(f)?;
                let mut p: openmill_core::PocketClearingParams =
                    openmill_core::decode_params(&op.params).ok()?;
                if p.pockets.contains(&pocket) {
                    return None;
                }
                p.pockets.push(pocket);
                let n = p.pockets.len();
                op.params = serde_json::to_value(&p).unwrap();
                Some(n)
            }
        }
    }
    /// Replace the op's list with every compatible feature. Returns the new length.
    fn replace_all(
        self,
        op: &mut openmill_core::Operation,
        features: &[openmill_core::Feature],
    ) -> usize {
        match self {
            FeatureAssignTarget::Drilling => {
                let mut p: openmill_core::DrillingParams =
                    match openmill_core::decode_params(&op.params) {
                        Ok(params) => params,
                        Err(_) => return 0,
                    };
                p.holes = features
                    .iter()
                    .filter_map(feature_to_axial_hole)
                    .collect();
                let n = p.holes.len();
                op.params = serde_json::to_value(&p).unwrap();
                n
            }
            FeatureAssignTarget::Tapping => {
                let mut p: openmill_core::TappingParams =
                    match openmill_core::decode_params(&op.params) {
                        Ok(params) => params,
                        Err(_) => return 0,
                    };
                p.holes = features
                    .iter()
                    .filter_map(feature_to_axial_hole)
                    .collect();
                let n = p.holes.len();
                op.params = serde_json::to_value(&p).unwrap();
                n
            }
            FeatureAssignTarget::ThreadMill => {
                let mut p: openmill_core::ThreadMillingParams =
                    match openmill_core::decode_params(&op.params) {
                        Ok(params) => params,
                        Err(_) => return 0,
                    };
                p.holes = features
                    .iter()
                    .filter_map(openmill_core::feature_to_hole)
                    .collect();
                let n = p.holes.len();
                op.params = serde_json::to_value(&p).unwrap();
                n
            }
            FeatureAssignTarget::PocketClearing => {
                let mut p: openmill_core::PocketClearingParams =
                    match openmill_core::decode_params(&op.params) {
                        Ok(params) => params,
                        Err(_) => return 0,
                    };
                p.pockets = features
                    .iter()
                    .filter_map(openmill_core::PocketRef::from_feature)
                    .collect();
                let n = p.pockets.len();
                op.params = serde_json::to_value(&p).unwrap();
                n
            }
        }
    }
}

/// Unit displayed in the stock-size editor. The on-disk data model always
/// stores millimetres; this only affects what the user sees and edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockUnits {
    Mm,
    /// Decimal inches (e.g. 1.5 in, not 1-1/2).
    Inch,
}

impl StockUnits {
    /// One unit in millimetres.
    pub fn to_mm(self) -> f64 {
        match self {
            StockUnits::Mm => 1.0,
            StockUnits::Inch => 25.4,
        }
    }
    pub fn suffix(self) -> &'static str {
        match self {
            StockUnits::Mm => " mm",
            StockUnits::Inch => " in",
        }
    }
}

impl OpenMillApp {
    fn blank_job() -> Job {
        Job {
            stock: StockDef::FixedBox {
                width: 200.0,
                depth: 150.0,
                height: 24.0,
            },
            material_id: Some("hardwood".into()),
            work_origin: WorkOriginPreset::ModelOrigin,
            program_uses_work_origin: true,
            ..Job::default()
        }
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);
        let mut app = Self::initial_state(cc.wgpu_render_state.clone(), None);
        app.load_tools_from_dir();
        // Loading tools mutates the job. Keep it outside undo history.
        app.history.reset(&app.job);
        app.autosave = Autosave::new(&app.job);
        app.recovery_offer = app.autosave.load_recovery(&mut app.log);
        app.refresh_viewport_stock();
        let wizard_prefs = workflow_wizard::load_prefs();
        app.wizard.show_on_startup = wizard_prefs.show_on_startup;
        app.wizard.sync_from_job(&app.job);
        app.wizard.open = wizard_prefs.show_on_startup && app.recovery_offer.is_none();
        if let Some(vp) = &app.viewport {
            if let Some((bmin, bmax)) = vp.stock_bounds {
                app.camera.focus_on_aabb(bmin, bmax);
            }
        }
        app
    }

    fn initial_state(render_state: Option<egui_wgpu::RenderState>, recovery_offer: Option<Recovery>) -> Self {
        let viewport = render_state.as_ref().map(Viewport::new);

        let job = Self::blank_job();

        Self {
            design: Default::default(),
            history: History::new(&job),
            autosave: Autosave::new(&job),
            recovery_offer,
            imported_model: None,
            stock_blob: None,
            stock_mesh: None,
            stock_mesh_error: None,
            tool_library_doc: None,
            model_sources: Default::default(),
            smoke_test: None,
            generation: None,
            nc_check: None,
            model_import: None,
            stock_mask_task: None,
            lang: theme::Lang::default(),
            ui_mode: theme::UiMode::default(),
            show_log_drawer: false,
            show_add_op_modal: false,
            stock_render_mode: crate::viewport::StockRenderMode::Auto,
            stock_opacity: 0.38,
            show_stock_dims: true,
            show_spoilboard: true,
            manip3d: gizmo::Gizmo3DState::default(),
            streamer_ui: StreamerUiState::default(),
            shared_lib_read_only: true,
            shared_lib_status: None,
            uv_align_normal: true,
            uv_max_stretch: 4.0,
            command_script_text: String::new(),
            command_script_status: None,
            clipboard_3d: None,
            wizard: workflow_wizard::WizardState::new_closed(),
            job,
            model: None,
            toolpaths: Vec::new(),
            toolpaths_job: None,
            job_timing: Default::default(),
            generation_problem: None,
            selected_tool: None,
            selected_op: None,
            selected_fixture: None,
            placing_fixture: false,
            show_fixtures: true,
            show_machine_bodies: false,
            render_state,
            viewport,
            camera: OrbitCamera::default(),
            log: vec![theme::tr(theme::Lang::default(), "Uruchomiono KestrelCAM.", "KestrelCAM started.").into()],
            sim_playing: false,
            sim_play_all: false,
            sim_progress: 0.0,
            sim_prev_progress: 0.0,
            sim_playback_progress: 0.0,
            sim_use_nc_time: false,
            sim_nc_seconds: None,
            sim_speed: 1.0,
            sim_dwells: Default::default(),
            sim_gcode: Vec::new(),
            nc_follow: Default::default(),
            sim_rotary_angles: Vec::new(),
            sim_show_full_path: false,
            sim_show_path: false,
            sim_show_tool: false,
            sim_show_guides: false,
            sim_show_reference: false,
            sim_color_operations: false,
            sim_material: None,
            sim_op_idx: None,
            sim_collisions: Vec::new(),
            verified_contact: None,
            pending_voxel_replay: None,
            view_mode: ViewMode::Plan,
            stock_units: StockUnits::Mm,
            features: Vec::new(),
            pick_face_mode: false,
            projection_picker: Default::default(),
            active_heightfield: None,
            sculpt_pending: false,
            sculpt_mode: false,
            sculpt_kind: openmill_core::SculptBrushKind::Raise,
            sculpt_radius_mm: 8.0,
            sculpt_strength: 0.35,
            sculpt_preserve_zero: false,
            sculpt_last_xy: None,
            curved_kind_idx: 0,
            curved_radius_mm: 180.0,
            relief_gap_above_mm: 1.0,
            relief_target_thickness_mm: 12.0,
            relief_history: openmill_core::ReliefDeltaHistory::new(64),
            tile_axis: openmill_core::TileAxis::AlongX,
            tile_size_mm: 200.0,
            tile_overlap_mm: 2.0,
            wrap_axis: openmill_core::WrapAxis::AroundX,
            wrap_radius_mm: 30.0,
            show_envelope: false,
            verify_mode: false,
            verify_tolerance_mm: 0.05,
            deviation: Default::default(),
            show_iso_surface: false,
            active_tab: AppTab::Setup,
            machine_library: MachineLibrary::load("machines").unwrap_or_default(),
        }
    }

    fn load_tools_from_dir(&mut self) {
        let dir = PathBuf::from("tools");
        if !dir.exists() {
            let _ = std::fs::create_dir(&dir);
            return;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().extension().map_or(false, |ext| ext == "json") {
                    if let Ok(content) = std::fs::read_to_string(entry.path()) {
                        if let Ok(tool) = serde_json::from_str::<Tool>(&content) {
                            if !self.job.tools.iter().any(|t| t.id == tool.id) {
                                self.job.tools.push(tool);
                            }
                        }
                    }
                }
            }
        }
    }

    fn save_tool_to_dir(tool: &Tool) -> anyhow::Result<()> {
        let dir = PathBuf::from("tools");
        std::fs::create_dir_all(&dir)?;
        let filename = format!("tool_{}.json", tool.id);
        let path = dir.join(filename);
        persistence::write_atomic(&path, &serde_json::to_vec_pretty(tool)?)
    }
}

// ── eframe::App ─────────────────────────────────────────────────────────────

impl eframe::App for OpenMillApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.recovery_offer.is_some() {
            egui::CentralPanel::default().show(ctx, |_| {});
            self.show_recovery_modal(ctx);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.autosave.is_dirty(&self.job) {
            if self.confirm_replace_job() {
                self.autosave.clear();
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        self.handle_shortcuts(ctx);

        let replay_caught_up = self.pending_voxel_replay.is_none()
            && (self.sim_op_idx != self.selected_op
                || self.sim_prev_progress + 1e-6 >= f64::from(self.sim_progress));
        if self.sim_playing {
            if replay_caught_up {
                let dt = ctx.input(|i| i.stable_dt).min(0.1);
                self.step_playback_frame(f64::from(dt * self.sim_speed));
                if self.sim_progress >= 1.0 {
                    self.sim_progress = 1.0;
                    if self.sim_play_all {
                        if let Some(next_op) = self.next_enabled_sim_op() {
                            self.select_simulation_operation(next_op);
                            self.sim_playing = true;
                        } else {
                            self.sim_playing = false;
                            self.sim_play_all = false;
                        }
                    } else {
                        self.sim_playing = false;
                    }
                }
            }
            ctx.request_repaint();
        }

        self.update_simulation(ctx);

        let carving_active = self.pending_voxel_replay.is_some()
            || (self.sim_op_idx == self.selected_op
                && self.sim_prev_progress + 1e-6 < f64::from(self.sim_progress));
        let sim_tool_data = if self.view_mode == ViewMode::Simulation
            && (self.sim_playing || carving_active || self.sim_show_tool)
        {
            self.get_sim_tool_pose()
        } else {
            None
        };

        // Upload the tool continuously if simulation is active or we are paused at a progress
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            if let Some((pose, tool)) = &sim_tool_data {
                vp.upload_tool(&rs.device, Some(pose), Some(tool));
            } else {
                vp.upload_tool(&rs.device, None, None);
            }
        }

        self.show_top_header(ctx);
        self.show_workflow_guide_banner(ctx);
        self.sync_projection_face();

        match self.active_tab {
            AppTab::Setup => {
                self.show_bottom_panel(ctx);
                self.show_setup_workspace(ctx);
                self.show_central_panel(ctx);
            }
            AppTab::Design => {
                self.show_bottom_panel(ctx);
                self.show_design_tab(ctx);
            }
            AppTab::Sculpt => {
                self.show_bottom_panel(ctx);
                self.show_sculpt_workspace(ctx);
                self.show_central_panel(ctx);
            }
            AppTab::Manufacturing => {
                self.show_bottom_panel(ctx);
                self.show_cam_workspace(ctx);
                self.show_central_panel(ctx);
            }
            AppTab::Simulate => {
                self.show_bottom_panel(ctx);
                self.show_right_panel(ctx);
                self.show_central_panel(ctx);
            }
            AppTab::Machine => {
                self.show_bottom_panel(ctx);
                self.show_machine_tab(ctx);
            }
            AppTab::Tools => {
                self.show_bottom_panel(ctx);
                self.show_tools_tab(ctx);
            }
        }
        if self.show_add_op_modal {
            self.show_strategy_picker_modal(ctx);
        }
        if self.wizard.open {
            self.show_workflow_wizard_modal(ctx);
        }

        if self.paths_are_stale() {
            self.invalidate_toolpaths();
        }
        // Drain any messages the background generator or model importer emitted this frame.
        self.poll_model_import(ctx);
        self.poll_stock_mask(ctx);
        self.poll_stock_comparison(ctx);
        self.poll_generation(ctx);
        self.poll_nc_check(ctx);

        // After all panels have run their mutating callbacks: snapshot for
        // undo and tick the autosave timer.
        let snapshot = self.history.frame(&self.job);
        if self.verified_contact.as_ref().is_some_and(|contact| contact.snapshot != snapshot) {
            self.verified_contact = None;
            ctx.request_repaint();
        }
        if self.smoke_test.is_none() {
            match self.autosave.tick_with_stock(
                &self.job,
                self.imported_model.as_ref(),
                self.stock_blob.as_ref(),
            ) {
                Ok(Some(p)) => self.log.push(format!(
                    "{} {}",
                    theme::tr(self.lang, "Autozapisano do", "Autosaved to"),
                    p.display()
                )),
                Ok(None) => {}
                Err(error) => self.log.push(format!(
                    "{}: {error:#}",
                    theme::tr(self.lang, "Błąd autozapisu", "Autosave failed")
                )),
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(autosave::INTERVAL_SECS));
        }
        self.tick_smoke_test(ctx);
    }
}

// ── Background generation ───────────────────────────────────────────────────

impl OpenMillApp {
    pub(super) fn refresh_viewport_stock(&mut self) {
        self.deviation.reset_field();
        self.verify_mode = false;
        if let Some(prev) = self.stock_mask_task.take() {
            prev.request_cancel();
            prev.join();
        }
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            if let Some(model) = &self.model {
                self.stock_mask_task = vp.upload_stock_or_spawn(
                    &rs.device,
                    &rs.queue,
                    &model.aabb,
                    &model.stock,
                    &model.mesh,
                );
            } else {
                let (origin_aabb, stock, has_blank) = if matches!(self.job.stock, StockDef::MeshFile { .. }) {
                    if let Some(mesh) = &self.stock_mesh {
                        (
                            *mesh.local_aabb(),
                            StockShape::Mesh { mesh: mesh.clone() },
                            true,
                        )
                    } else {
                        (
                            parry3d::bounding_volume::Aabb::new(
                                nalgebra::Point3::origin(),
                                nalgebra::Point3::origin(),
                            ),
                            self.job.stock.to_shape(),
                            false,
                        )
                    }
                } else {
                    let blank = crate::generate::blank_stock_reference(&self.job.stock);
                    let origin_aabb = blank.unwrap_or_else(|| {
                        parry3d::bounding_volume::Aabb::new(
                            nalgebra::Point3::origin(),
                            nalgebra::Point3::origin(),
                        )
                    });
                    (origin_aabb, self.job.stock.to_shape(), blank.is_some())
                };
                if self.view_mode == ViewMode::Simulation && has_blank {
                    vp.upload_blank_stock(&rs.device, &rs.queue, &origin_aabb, &stock);
                } else {
                    vp.upload_stock_wireframe_only(&rs.device, &origin_aabb, &stock);
                }
            }
            if let Some((bmin, bmax)) = vp.stock_bounds {
                let origin_pt = self.job.work_origin.point_on_bounds(bmin, bmax);
                let dx = bmax[0] - bmin[0];
                let dy = bmax[1] - bmin[1];
                let dz = bmax[2] - bmin[2];
                let diag = (dx * dx + dy * dy + dz * dz).sqrt();
                vp.upload_origin_gizmo(&rs.device, origin_pt, (diag * 0.14).clamp(2.5, 35.0));
            }
        }
    }

    fn poll_stock_mask(&mut self, ctx: &egui::Context) {
        let outcome = {
            let Some(task) = self.stock_mask_task.as_ref() else {
                return;
            };
            task.poll()
        };
        let Some(outcome) = outcome else {
            ctx.request_repaint();
            return;
        };
        if let Some(task) = self.stock_mask_task.take() {
            task.join();
        }
        match outcome {
            crate::stock_cache::StockMaskOutcome::Ready { mesh, spec, cells } => {
                if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
                    match vp.apply_model_stock_mask(&rs.queue, &mesh, spec, cells) {
                        Ok(()) => {
                            self.sim_op_idx = None;
                            self.sim_prev_progress = 0.0;
                            self.log.push(
                                theme::tr(
                                    self.lang,
                                    "Zainicjowano maskę materiału modelu w tle.",
                                    "Model stock mask initialized in background.",
                                )
                                .into(),
                            );
                        }
                        Err(e) => {
                            self.log.push(format!(
                                "{}: {e:#}",
                                theme::tr(
                                    self.lang,
                                    "Nie można zastosować maski materiału modelu",
                                    "Failed to apply model stock mask",
                                )
                            ));
                        }
                    }
                }
            }
            crate::stock_cache::StockMaskOutcome::Cancelled => {
                self.log.push(
                    theme::tr(
                        self.lang,
                        "Anulowano inicjalizację maski materiału modelu.",
                        "Model stock mask initialization cancelled.",
                    )
                    .into(),
                );
            }
            crate::stock_cache::StockMaskOutcome::Failed(error) => {
                self.log.push(format!(
                    "{}: {error}",
                    theme::tr(
                        self.lang,
                        "Błąd maski materiału modelu",
                        "Model stock mask failed",
                    )
                ));
            }
        }
    }

    /// Drain messages from the background generator and merge results into
    /// `self.toolpaths`. Called once per frame.
    fn poll_generation(&mut self, ctx: &egui::Context) {
        if self
            .generation
            .as_ref()
            .is_some_and(|task| !task.matches_job(&self.job))
        {
            self.invalidate_toolpaths();
            self.log
                .push(theme::tr(self.lang, "Projekt zmienił się podczas generowania. Odrzucono nieaktualne wyniki.", "Job changed during generation; discarded outdated results.").into());
            return;
        }
        // Pull all pending messages out of the task in a scoped borrow so
        // we can call mutating methods on `self` (update_sim_*) below.
        let (msgs, task_finished) = {
            let Some(task) = self.generation.as_mut() else {
                return;
            };
            let finished = task.is_finished();
            (task.poll(), finished)
        };
        let mut any_finished = false;
        let mut done = false;
        for msg in msgs {
            match msg {
                GenMsg::Started { op_idx, op_name } => {
                    self.log
                        .push(format!("{} {}: \"{}\"...", theme::tr(self.lang, "Generowanie operacji", "Generating op"), op_idx + 1, op_name));
                }
                GenMsg::Finished { op_idx, paths } => {
                    if let Some(check) = paths.iter().find_map(|path| path.projection_residual) {
                        self.log.push(format!("  #{} {}", op_idx + 1, projection_residual_label(self.lang, check)));
                    }
                    if let Some(area) = paths.iter().find_map(|path| path.partial_outline) {
                        self.log.push(format!("  ⚠ #{} {}", op_idx + 1, partial_outline_label(self.lang, area)));
                    }
                    let total_pts: usize = paths.iter().map(|p| p.points.len()).sum();
                    let name = self
                        .job
                        .operations
                        .get(op_idx)
                        .map(|o| o.name.clone())
                        .unwrap_or_default();
                    self.log.push(format!(
                        "  ✓ {name} — {} {}, {} {total_pts}",
                        theme::tr(self.lang, "ścieżki", "paths"), paths.len(),
                        theme::tr(self.lang, "punkty", "points"),
                    ));
                    while self.toolpaths.len() <= op_idx {
                        self.toolpaths.push(Vec::new());
                    }
                    self.toolpaths[op_idx] = paths;
                    self.toolpaths_job = self.job.toolpath_snapshot().ok();
                    any_finished = true;
                }
                GenMsg::Failed {
                    op_idx,
                    op_name,
                    error,
                } => {
                    let error = generation_error_text(self.lang, &error);
                    self.log
                        .push(format!("  ✗ op {} \"{}\": {error}", op_idx + 1, op_name));
                    self.generation_problem.get_or_insert_with(|| format!("{op_name} — {error}"));
                }
                GenMsg::Skipped {
                    op_idx,
                    op_name,
                    reason,
                } => {
                    self.log.push(format!(
                        "  – {} {} \"{}\": {reason}",
                        theme::tr(self.lang, "Pominięto operację", "Skipped op"),
                        op_idx + 1,
                        op_name
                    ));
                    self.generation_problem.get_or_insert_with(|| format!("{op_name} — {reason}"));
                }
                GenMsg::Done { cancelled } => {
                    self.log.push(if cancelled {
                        theme::tr(self.lang, "Anulowano generowanie ścieżek.", "Generation cancelled.").into()
                    } else if self.generation_problem.is_some() {
                        theme::tr(self.lang, "Część operacji nie ma ścieżek.", "Some operations have no toolpaths.").into()
                    } else {
                        theme::tr(self.lang, "Ścieżki są gotowe.", "Generation complete.").into()
                    });
                    done = true;
                }
            }
        }
        if any_finished {
            if !self.selected_op.and_then(|index| self.toolpaths.get(index))
                .is_some_and(|paths| !paths.is_empty())
            {
                self.selected_op = self.toolpaths.iter().position(|paths| !paths.is_empty());
            }
            // Refresh the G-code panel + toolpath overlay for the currently
            // selected op, in case its result just landed.
            self.update_sim_gcode();
            self.update_sim_viewport();
        }
        if done || task_finished {
            if !done {
                self.log.push(theme::tr(self.lang, "Generowanie ścieżek zostało przerwane.", "Generation worker stopped unexpectedly.").into());
                self.generation_problem.get_or_insert_with(|| {
                    theme::tr(self.lang, "Generowanie przerwane.", "Generation stopped unexpectedly.").into()
                });
            }
            if self.active_tab == AppTab::Manufacturing {
                self.focus_selected_toolpath();
            }
            if let Some(task) = self.generation.take() {
                task.join();
            }
            self.job_timing = file_actions::estimate_job_timing_with_stock(
                &self.job,
                self.model.as_ref(),
                &self.toolpaths,
                self.stock_mesh.as_ref(),
            );
        } else {
            // Keep repainting while the worker is running so the progress
            // bar animates smoothly even without user input.
            ctx.request_repaint();
        }
    }

    /// Spawn the background worker for every enabled operation in the job.
    fn action_generate_all(&mut self) {
        self.start_generation(None);
    }

    fn start_generation(&mut self, selected: Option<usize>) {
        self.generation_problem = None;
        if let Err(error) = self.job.stock.validate() {
            self.log.push(error.to_string());
            self.generation_problem = Some(error.to_string());
            return;
        }
        if self.generation.is_some() {
            self.log.push(theme::tr(self.lang, "Trwa generowanie ścieżek.", "Generation already running.").into());
            return;
        }
        if selected.is_none() || self.paths_are_stale() {
            self.invalidate_toolpaths();
        }
        if !self.job.operations.iter().enumerate().any(|(index, op)| {
            op.enabled && selected.is_none_or(|target| index == target)
        }) {
            self.generation_problem = Some(theme::tr(
                self.lang, "Dodaj lub włącz operację obróbki.", "Add or enable a machining operation."
            ).into());
            return;
        }
        self.cancel_nc_check();
        // Pre-size toolpaths so completed messages can index in directly.
        self.job_timing = Default::default();
        self.toolpaths
            .resize_with(self.job.operations.len(), Vec::new);
        if let Some(index) = selected {
            self.verified_contact = None;
            self.toolpaths[index].clear();
            // Later residual results depended on the removed moves.
            for path in self.toolpaths.iter_mut().skip(index + 1).flatten() {
                if path.projection_residual.is_some() {
                    path.projection_residual = Some(openmill_core::surface::residual_finish::ProjectionResidual::PreviousUnavailable);
                }
            }
            self.reset_playback();
            self.update_sim_gcode();
            self.update_sim_viewport();
        }
        let task = GenerationTask::spawn_with_cached_and_stock(
            &self.job,
            self.model.as_ref(),
            selected,
            &self.toolpaths,
            self.stock_mesh.clone(),
        );
        self.log
            .push(format!("{} {}", theme::tr(self.lang, "Liczba operacji do przeliczenia", "Operations to generate"), task.total));
        self.generation = Some(task);
    }
}

fn projection_residual_label(lang: theme::Lang, check: openmill_core::surface::residual_finish::ProjectionResidual) -> String {
    use openmill_core::surface::residual_finish::ProjectionResidual::*;
    let number = |x: f64| {
        let s = format!("{x:.4}");
        if lang == theme::Lang::Pl { s.replace('.', ",") } else { s }
    };
    match check {
        Covered { residual_upper_mm, .. } => format!("{} {} mm", theme::tr(lang,
            "Cały wzór · pozostałość do", "Whole design · residual at most"),
            number((residual_upper_mm * 10000.).ceil() / 10000.)),
        Witness { xy, residual_lower_mm, .. } => {
            let lower = number((residual_lower_mm * 10000.).floor() / 10000.);
            format!("{} {} mm · X{} Y{}", theme::tr(lang,
                "Po tej operacji zostaje co najmniej",
                "Remaining after this operation, at least"), lower, number(xy[0]), number(xy[1]))
        }
        NoWitness { threshold_mm } => format!("{} {} mm. {}", theme::tr(lang,
            "W próbkach nie potwierdzono resztek powyżej", "No sampled residual confirmed above"),
            number(threshold_mm), theme::tr(lang, "Sprawdź cały wzór w symulacji.", "Check the whole pattern in simulation.")),
        PreviousUnavailable => theme::tr(lang, "Brak aktualnego wyniku po wcześniejszych operacjach. Wygeneruj wszystkie ścieżki.",
            "Earlier operations have no current result. Generate all toolpaths.").into(),
        Unavailable => theme::tr(lang, "Nie udało się sprawdzić resztek dla tej sekwencji ruchów i półfabrykatu.",
            "Residual check unavailable for this sequence and stock.").into(),
    }
}

fn partial_outline_label(lang: theme::Lang, area: openmill_core::toolpath::PartialOutline) -> String {
    let mut label = theme::tr(lang, "Obróbka częściowa", "Partial cut").to_string();
    for (name, value) in [
        (theme::tr(lang, "Pominięto u góry", "Omitted at top"), area.top_mm2),
        (theme::tr(lang, "Pominięto na dnie", "Omitted at floor"), area.floor_mm2),
    ] {
        if value > 0. {
            let mut size = if value < 0.0001 { "< 0.0001".to_string() } else { format!("≈ {value:.4}") };
            if lang == theme::Lang::Pl { size = size.replace('.', ","); }
            label.push_str(&format!("\n{name} {size} mm²"));
        }
    }
    label
}

fn generation_error_text(lang: theme::Lang, error: &anyhow::Error) -> String {
    use openmill_core::strategies::projected_vcarve::BitmapError;
    use openmill_core::surface::envelope::ExcessSlope;
    use openmill_core::toolpath::projection::ProjectionError;
    use openmill_core::geometry2d::medial::VCarveError;
    if lang != theme::Lang::Pl {
        return format!("{error:#}");
    }
    let mm = |value: f64| {
        format!("{value:.6}").trim_end_matches('0').trim_end_matches('.').replace('.', ",")
    };
    use openmill_core::surface::selection::SelectionError;
    use openmill_core::surface::outline_finish::FinishError;
    if let Some(problem) = error.downcast_ref::<FinishError>() {
        return match *problem {
            FinishError::Tool => "Do wykańczania wybierz drugi frez V z ostrym końcem i mniejszym kątem.".into(),
            FinishError::Process => "Sprawdź posuw, obroty, zejście i odstęp ścieżek frezu wykańczającego.".into(),
            FinishError::History => "Wygeneruj wcześniejsze operacje. Przy wykańczaniu wyłącz własne komendy, ograniczenie Z, odwrócenie kierunku i powtórzenia.".into(),
            FinishError::Incomplete => "Nie udało się potwierdzić wykończenia całego obrysu. Sprawdź, czy półfabrykat to zamknięty model, lub podziel wzór.".into(),
            FinishError::Budget => "Wykończenie przekracza limit obliczeń. Podziel wzór na mniejsze obszary.".into(),
            FinishError::Residual { limit, x, y } => format!("Po wykończeniu zostaje ponad {} mm w pobliżu X{} Y{}. Zmniejsz odstęp ścieżek lub wybierz inny frez V.", mm(limit), mm(x), mm(y)),
        };
    }
    if let Some(problem) = error.downcast_ref::<SelectionError>() {
        return match *problem {
            SelectionError::Miss => "Kliknij powierzchnię na modelu.".into(),
            SelectionError::Stale => "Siatka modelu zmieniła się. Wskaż powierzchnię ponownie.".into(),
            SelectionError::Vertical => "Nie można rzutować pionowo na tę ścianę. Wskaż powierzchnię widoczną z góry.".into(),
            SelectionError::Hidden => "Inna powierzchnia zasłania lub przecina wybrany obszar. Wskaż powierzchnię dostępną z góry.".into(),
            SelectionError::Outside {x,y} => format!("Wzór wykracza poza wybraną powierzchnię w pobliżu X{} Y{}. Przesuń wzór lub wskaż inną powierzchnię.", mm(x), mm(y)),
            SelectionError::Angle => "Kąt łączenia ścian musi być w zakresie od 0° do 45°.".into(),
            SelectionError::Complex => "Zbyt złożona powierzchnia. Zmniejsz rozdzielczość siatki lub podziel operację.".into(),
        };
    }
    if let Some(p) = error.downcast_ref::<ExcessSlope>() {
        return format!("Nachylenie {}° w X{} Y{} przekracza limit {}°. Przesuń wzór na łagodniejszy fragment powierzchni.",
            mm(p.actual), mm(p.x), mm(p.y), mm(p.limit));
    }
    if let Some(problem) = error.downcast_ref::<ProjectionError>() {
        return match *problem {
            ProjectionError::Missing { x, y } => format!("Brak powierzchni modelu w X{} Y{}. Przesuń wzór lub zmniejsz jego rozmiar.", mm(x), mm(y)),
            ProjectionError::Gap { x, y, end_x, end_y } => format!("Brak powierzchni modelu od X{} Y{} do X{} Y{}. Przesuń wzór lub podziel go na części.", mm(x), mm(y), mm(end_x), mm(end_y)),
            ProjectionError::Jump { x, y } => format!("Skok wysokości w X{} Y{}. Podziel wzór lub wybierz ciągłą powierzchnię.", mm(x), mm(y)),
            ProjectionError::Below { x, y, z, floor } => format!("W X{} Y{} frez schodzi do Z{} poniżej dna modelu Z{}. Zmniejsz głębokość grawerowania.", mm(x), mm(y), mm(z), mm(floor)),
        };
    }
    if let Some(problem) = error.downcast_ref::<BitmapError>() {
        return match *problem {
            BitmapError::MissingModel => "Projekcja 3D wymaga modelu. Wybierz „Płaszczyzna 2D” lub wczytaj model.".into(),
            BitmapError::Surface => "Ustaw powierzchnię bitmapy na Z = 0, aby grawerować na płycie.".into(),
            BitmapError::Outside => "Frez wykracza poza płytę. Kliknij „Dopasuj i wyśrodkuj” lub zmniejsz szerokość obrazu.".into(),
            BitmapError::Below => "Ścieżka schodzi poniżej dna materiału. Zmniejsz głębokość lub wybierz grubszą płytę.".into(),
            BitmapError::Depth { limit } => format!("Przekroczono limit głębokości frezu wynoszący {} mm. Zmniejsz głębokość lub zmień frez.", mm(limit)),
            BitmapError::EmptyPhoto => "Brak rowków do wycięcia. Sprawdź jasność zdjęcia i minimalną głębokość.".into(),
            BitmapError::EmptySketch => "Brak konturów i kreskowania. Zmień próg krawędzi lub próg cieni.".into(),
            BitmapError::EmptyRaster => "Przy tym progu jasności obraz nie zawiera pól do wycięcia.".into(),
        };
    }
    let Some(problem) = error.downcast_ref::<VCarveError>() else { return format!("{error:#}"); };
    match *problem {
        VCarveError::UnreachableFloor { area } => format!(
            "Frez V nie dosięga {} mm² dna w zadanej tolerancji. Wybierz węższą końcówkę lub zmniejsz głębokość dna.", mm(area)),
        VCarveError::OperationDepth { required, limit } => format!(
            "Obrys wymaga głębokości {} mm, a limit operacji wynosi {} mm. Wybierz większy kąt frezu V lub włącz płaskie dno w granicach limitu.",
            mm(required), mm(limit)),
        VCarveError::FluteDepth { required, limit } => format!(
            "Obrys wymaga głębokości {} mm. Część skrawająca ma tylko {} mm. Wybierz dłuższe ostrze lub płytsze płaskie dno.",
            mm(required), mm(limit)),
        VCarveError::DiameterDepth { required, limit } => format!(
            "Obrys wymaga głębokości {} mm. Frez V osiąga pełną średnicę przy {} mm. Wybierz większą średnicę frezu lub płytsze płaskie dno.",
            mm(required), mm(limit)),
        VCarveError::NoTipFit { tip } => format!(
            "Końcówka Ø{} mm nie mieści się w żadnym miejscu obrysu. Wybierz węższą końcówkę lub poszerz wzór.", mm(tip)),
        VCarveError::IncompleteOutline { tip, tolerance } => format!(
            "Końcówka Ø{} mm nie dosięga części obrysu w tolerancji {} mm. Wybierz ostrzejszy frez lub zaokrąglij ciasne narożniki.",
            mm(tip), mm(tolerance)),
    }
}

#[test]
fn vcarve_generation_errors_preserve_limits_in_both_languages() {
    use openmill_core::geometry2d::medial::VCarveError;
    let error = anyhow::Error::new(VCarveError::OperationDepth { required: 1., limit: 0.998 });
    let pl = generation_error_text(theme::Lang::Pl, &error);
    assert!(pl.contains("1 mm") && pl.contains("0,998 mm") && pl.contains("płaskie dno"));
    let en = generation_error_text(theme::Lang::En, &error);
    assert!(en.contains("0.998") && en.contains("flat bottom"));
}

// ── Undo / redo support ─────────────────────────────────────────────────────

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_import_preserves_old_model_and_cam_until_success() {
    let ctx = egui::Context::default();
    let mut app = OpenMillApp::initial_state(None, None);
    let tmp = tempfile::tempdir().unwrap();
    let old = tmp.path().join("before.stl");
    std::fs::write(&old, include_bytes!("../../../openmill-core/tests/fixtures/box_mm.stl")).unwrap();
    let blob = ModelBlob::from_path(&old).unwrap();
    let model = blob.parse().unwrap();
    app.install_model(blob, model, &old, false).unwrap();
    app.toolpaths = vec![vec![Toolpath::new(1, OperationType::Roughing, "Before")]];
    app.toolpaths_job = Some(app.job.state_snapshot().unwrap());
    app.sim_gcode.push(("G1 X1".into(), None));
    app.sim_progress = 0.6;
    let before = app.job.state_snapshot().unwrap();
    let source = tmp.path().join("after.STP");
    let bytes = include_bytes!("../../../openmill-core/tests/fixtures/box_mm.step");
    for mode in ["corrupt", "cancel", "success"] {
        let data: &[u8] = if mode == "corrupt" { b"invalid" } else { bytes };
        std::fs::write(&source, data).unwrap();
        let task = crate::import_task::ModelImportTask::spawn(
            source.clone(), app.job.stock.clone(), app.job.settings.step_import);
        if mode == "cancel" { task.request_cancel(); }
        app.model_import = Some(task);
        let start = std::time::Instant::now();
        while app.model_import.is_some() {
            assert!(start.elapsed().as_secs() < 45);
            app.poll_model_import(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.model.is_some());
        if mode != "success" {
            assert_eq!(app.job.state_snapshot().unwrap(), before);
            assert_eq!(app.imported_model.as_ref().unwrap().filename, "before.stl");
            assert_eq!(app.toolpaths[0].len(), 1);
            assert!(app.toolpaths_job.is_some());
            assert_eq!(app.sim_gcode.len(), 1);
            assert_eq!(app.sim_progress, 0.6);
        }
    }
    assert_eq!(app.imported_model.as_ref().unwrap().bytes, bytes);
    assert_ne!(app.job.state_snapshot().unwrap(), before);
    assert!(app.toolpaths.iter().flatten().next().is_none());
    assert!(app.toolpaths_job.is_none() && app.sim_gcode.is_empty());
    assert_eq!(app.sim_progress, 0.);
}

#[test]
fn queued_cam_results_respect_edits_and_late_cancel() {
    let ctx = egui::Context::default();
    for action in ["fixture", "geometry", "cancel"] {
        let mut app = OpenMillApp::initial_state(None, None);
        app.job.tools[0] = Tool::flat_end(1, "2 mm", 2., 10.);
        let id = app.job.vectors.add("Profile", vec![
            geometry2d::Path2::rectangle(-6., -6., 12., 12.).unwrap(),
        ]);
        app.job.operations.push(serde_json::from_value(serde_json::json!({
            "name":"Queued profile", "tool_id":1, "strategy":"2D Profile",
            "params":{"vector_ids":[id], "cut_depth_mm":2.},
            "spindle_speed":10000., "enabled":true
        })).unwrap());
        app.start_generation(None);
        let task = app.generation.as_ref().unwrap();
        let start = std::time::Instant::now();
        while !task.is_finished() {
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // All messages, including Done, are queued before this UI event.
        match action {
            "fixture" => app.job.fixtures.push(Fixture::new_box("A", [1.; 3], [50., 0., 0.])),
            "geometry" => app.job.vectors.entities[0].transform.0[4] += 3.,
            _ => task.request_cancel(),
        }
        app.poll_generation(&ctx);
        assert!(app.generation.is_none());
        assert_eq!(app.toolpaths.iter().flatten().any(|p| !p.is_empty()), action == "fixture",
            "{action}: {:?}", app.log);
        assert_eq!(app.toolpaths_job.is_some(), action == "fixture");
    }
}

#[test]
fn missing_history_revision_cannot_replace_the_scene_or_consume_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("part.stl");
    let mesh = include_bytes!("../../../openmill-core/tests/fixtures/box_mm.stl");
    std::fs::write(&path, mesh).unwrap();
    let mut app = OpenMillApp::initial_state(None, None);
    app.job.model_path = Some(path.to_string_lossy().into_owned());
    app.job.model_source_id = Some("lost-revision".into());
    app.job.model_position = [9., 0., 0.];
    app.history.reset(&app.job);
    // A valid but different revision now occupies the original file path.
    let blob = ModelBlob::from_path(&path).unwrap();
    let model = blob.parse().unwrap();
    app.install_model(blob.clone(), model.clone(), &path, false).unwrap();
    app.sim_progress = 0.6;
    let current = app.job.state_snapshot().unwrap();
    app.step_history(false);
    assert_eq!(app.job.model_position, [0.; 3]);
    assert_eq!(app.job.state_snapshot().unwrap(), current);
    assert_eq!(app.sim_progress, 0.6);
    assert_eq!(app.model.as_ref().unwrap().position.x, 0.);
    assert!(app.history.can_undo() && !app.history.can_redo());
    assert!(app.log.last().unwrap().contains("lost-revision"));
    // Once the missing revision is available the same undo can be retried.
    let mut earlier = app.job.clone();
    earlier.model_source_id = Some("lost-revision".into());
    app.model_sources.remember(&mut earlier, &blob, &model);
    app.step_history(false);
    assert_eq!(app.model.as_ref().unwrap().position.x, 9.);
    assert_eq!(app.sim_progress, 0.);
    app.step_history(true);
    assert_eq!(app.job.state_snapshot().unwrap(), current);
}

#[test]
fn displayed_sim_progress_tracks_carved_voxel_cursor_during_simulation() {
    let mut app = OpenMillApp::initial_state(None, None);
    app.selected_op = Some(0);
    app.sim_progress = 0.75;
    app.sim_prev_progress = 0.25;
    // Outside Simulation view the requested slider position is shown directly.
    app.view_mode = ViewMode::Plan;
    assert_eq!(app.displayed_sim_progress(), 0.75);
    // In Simulation view when caught-up replay matches the selected op, show carved edge.
    app.view_mode = ViewMode::Simulation;
    app.sim_op_idx = Some(0);
    assert_eq!(app.displayed_sim_progress(), 0.25);
    // While fast-forwarding prior operations, fall back to requested progress.
    app.pending_voxel_replay = Some(PendingVoxelReplay {
        target_op: 0,
        cur_op: 0,
        cur_tp: 0,
        cur_pt: 0,
        start_progress: None,
    });
    assert_eq!(app.displayed_sim_progress(), 0.75);
}

#[test]
fn step_sim_move_advances_and_rewinds_by_single_toolpath_point() {
    let mut app = OpenMillApp::initial_state(None, None);
    let mut path = openmill_core::Toolpath::new(1, openmill_core::OperationType::Contour, "cut");
    for x in 0..5 {
        path.points.push(openmill_core::ToolpathPoint::rapid(
            nalgebra::Point3::new(x as f64, 0.0, 0.0),
        ));
    }
    app.toolpaths = vec![vec![path]];
    app.selected_op = Some(0);
    app.sim_op_idx = Some(0);
    app.view_mode = ViewMode::Simulation;
    app.sim_playing = true;
    app.sim_show_tool = false;
    app.sim_progress = 0.0;
    app.sim_prev_progress = 0.0;

    app.step_sim_move(1);
    assert!(!app.sim_playing);
    assert!(app.sim_show_tool);
    assert!((app.sim_progress - 0.25).abs() < 1e-6);
    app.sim_prev_progress = f64::from(app.sim_progress);

    app.step_sim_move(1);
    assert!((app.sim_progress - 0.5).abs() < 1e-6);
    app.sim_prev_progress = f64::from(app.sim_progress);

    app.step_sim_move(-1);
    assert!((app.sim_progress - 0.25).abs() < 1e-6);
    app.sim_prev_progress = f64::from(app.sim_progress);

    app.step_sim_move(-10);
    assert_eq!(app.sim_progress, 0.0);
    app.sim_prev_progress = 0.0;

    app.step_sim_move(10);
    assert_eq!(app.sim_progress, 1.0);
}

#[test]
fn step_sim_move_forward_during_catchup_never_rewinds_target() {
    let mut app = OpenMillApp::initial_state(None, None);
    let mut path = openmill_core::Toolpath::new(1, openmill_core::OperationType::Contour, "cut");
    for x in 0..5 {
        path.points.push(openmill_core::ToolpathPoint::rapid(
            nalgebra::Point3::new(x as f64, 0.0, 0.0),
        ));
    }
    app.toolpaths = vec![vec![path]];
    app.selected_op = Some(0);
    app.sim_op_idx = Some(0);
    app.view_mode = ViewMode::Simulation;
    // GPU voxel carving is still catching up from 0.0 toward requested target 0.5.
    app.sim_progress = 0.5;
    app.sim_prev_progress = 0.0;

    app.step_sim_move(1);
    assert!((app.sim_progress - 0.75).abs() < 1e-6);
}

impl OpenMillApp {
    pub(super) fn resolved_stock_shape(&self) -> StockShape {
        if matches!(self.job.stock, StockDef::MeshFile { .. }) {
            if let Some(mesh) = &self.stock_mesh {
                return StockShape::Mesh { mesh: mesh.clone() };
            }
        }
        self.job.stock.to_shape()
    }

    pub(super) fn on_active_machine_changed(&mut self) {
        let lang = self.lang;
        let has_linked = self.job.tools.iter().any(|t| t.library.is_some());
        if has_linked {
            if let Some(doc) = self.tool_library_doc.as_ref() {
                match doc.apply_to_job(&mut self.job) {
                    Ok(updated) if updated > 0 => {
                        self.log.push(format!(
                            "{} {} ({})",
                            theme::tr(lang, "Zaktualizowano narzędzia dla maszyny:", "Updated linked tools for machine:"),
                            self.job.machine.name,
                            updated
                        ));
                    }
                    Ok(_) => {}
                    Err(err) => {
                        self.log.push(format!(
                            "{}: {err:#}",
                            theme::tr(lang, "Konflikt przypisań narzędzi dla maszyny", "Machine tool assignment conflict")
                        ));
                    }
                }
            }
        }
        let mat_id = self.job.material_id.as_deref().unwrap_or("");
        let machine_name = self.job.machine.name.as_str();
        let mut preset_refreshed = 0usize;
        for tool in &mut self.job.tools {
            if tool.presets.is_empty() {
                continue;
            }
            let best = tool
                .presets
                .iter()
                .position(|p| {
                    p.applies_to(machine_name)
                        && !mat_id.is_empty()
                        && (p.material.eq_ignore_ascii_case(mat_id)
                            || p.name.eq_ignore_ascii_case(mat_id))
                })
                .or_else(|| {
                    tool.presets.iter().position(|p| {
                        p.cutting
                            .as_ref()
                            .is_some_and(|c| c.machine_id.as_deref() == Some(machine_name))
                    })
                })
                .or_else(|| tool.presets.iter().position(|p| p.applies_to(machine_name)));
            if let Some(idx) = best {
                if tool.default_preset != Some(idx) {
                    tool.default_preset = Some(idx);
                    preset_refreshed += 1;
                }
            }
        }
        if preset_refreshed > 0 {
            self.log.push(format!(
                "{} {} ({preset_refreshed})",
                theme::tr(lang, "Odświeżono domyślne presety narzędzi dla:", "Refreshed default tool presets for:"),
                self.job.machine.name
            ));
        }
    }

    fn replace_document(
        &mut self,
        job: Job,
        model_blob: Option<ModelBlob>,
        model: Option<WorkpieceModel>,
    ) {
        self.replace_document_with_stock(job, model_blob, model, None, None);
    }

    pub(super) fn replace_document_with_stock(
        &mut self,
        mut job: Job,
        model_blob: Option<ModelBlob>,
        model: Option<WorkpieceModel>,
        stock_blob: Option<ModelBlob>,
        stock_mesh: Option<std::sync::Arc<parry3d::shape::TriMesh>>,
    ) {
        if let Some(task) = self.model_import.take() {
            task.request_cancel();
        }
        self.design = Default::default();
        self.relief_history.clear();
        self.show_add_op_modal = false;
        self.selected_tool = None;
        self.selected_op = None;
        self.pick_face_mode = false;
        self.stock_mesh_error = None;
        self.switch_workflow_tab(AppTab::Setup);
        self.model_sources = Default::default();
        if let (Some(blob), Some(model)) = (&model_blob, &model) {
            if job.model_path.is_none() {
                job.model_path = Some(blob.filename.clone());
            }
            self.model_sources.remember(&mut job, blob, model);
        }
        if let (Some(sblob), Some(smesh)) = (&stock_blob, &stock_mesh) {
            self.model_sources.remember_stock(&mut job, sblob, smesh.clone());
        }
        self.stock_blob = stock_blob;
        self.stock_mesh = stock_mesh;
        self.job = job;
        self.on_job_replaced();
        self.history.reset(&self.job);
        let bounds = self.viewport.as_ref().and_then(|vp| vp.stock_bounds)
            .or_else(|| self.model.as_ref().map(|m| (m.aabb.mins.into(), m.aabb.maxs.into())));
        if let Some((min, max)) = bounds {
            self.camera.focus_on_aabb(min, max);
        }
    }

    fn paths_are_stale(&self) -> bool {
        self.toolpaths_job
            .as_ref()
            .is_some_and(|snapshot| self.job.toolpath_snapshot().ok().as_ref() != Some(snapshot))
    }

    fn step_history(&mut self, redo: bool) {
        let before = self.job.toolpath_snapshot().ok();
        let step = self.history.try_step(&mut self.job, redo, |target| {
            if before.as_deref() == Some(target.toolpath_snapshot()?.as_slice()) {
                return Ok(None);
            }
            self.model_sources.restore_stock(target)?;
            self.model_sources.restore(target).map(Some)
        });
        let prepared = match step {
            Ok(Some(prepared)) => prepared,
            Ok(None) => return,
            Err(error) => {
                let message = theme::tr(self.lang,
                    "Nie można odtworzyć projektu. Sprawdź źródło modelu lub ponownie otwórz plik OMP.",
                    "Cannot restore project. Check the model source or reopen the OMP bundle.");
                self.log.push(format!("{message} {error:#}"));
                return;
            }
        };
        if let Some(scene) = prepared {
            self.install_restored_scene(scene);
        } else {
            self.selected_fixture = None;
            self.placing_fixture = false;
        }
        self.log.push(if redo {
            theme::tr(self.lang, "Ponów", "Redo")
        } else {
            theme::tr(self.lang, "Cofnij", "Undo")
        }.into());
    }

    fn invalidate_toolpaths(&mut self) {
        self.cancel_nc_check();
        self.verified_contact = None;
        self.generation_problem = None;
        if let Some(task) = self.generation.take() {
            task.request_cancel();
        }
        self.toolpaths = vec![Vec::new(); self.job.operations.len()];
        self.toolpaths_job = None;
        self.job_timing = Default::default();
        self.sim_gcode.clear();
        self.nc_follow = Default::default();
        self.sim_rotary_angles.clear();
        self.sim_dwells = Default::default();
        self.reset_playback();
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.upload_toolpath(&rs.device, &[], None, &[]);
        }
    }

    pub(super) fn apply_model_transform(
        &mut self,
        position: [f64; 3],
        rotation_deg: [f64; 3],
        scale: [f64; 3],
    ) {
        let clean_scale = scale.map(|s| {
            if s.is_finite() {
                s.clamp(0.001, 1000.0)
            } else {
                1.0
            }
        });
        self.job.model_position = position;
        self.job.model_rotation_deg = rotation_deg;
        self.job.model_scale = clean_scale;
        if let Some(m) = self.model.as_mut() {
            m.set_transform_full(
                nalgebra::Vector3::from(position),
                rotation_deg,
                clean_scale,
            );
            let mesh_clone = m.mesh.clone();
            if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
                vp.upload_mesh(&rs.device, &mesh_clone);
            }
            self.refresh_viewport_stock();
            self.sim_op_idx = None;
            self.sim_progress = 0.0;
            self.sim_prev_progress = 0.0;
            self.verified_contact = None;
            self.deviation.reset_field();
        }
    }

    pub(super) fn current_nc_program_text(&self) -> anyhow::Result<String> {
        if !self.sim_gcode.is_empty() {
            let text = self
                .sim_gcode
                .iter()
                .map(|(line, _)| line.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Ok(text);
        }
        let any_paths = self.toolpaths.iter().any(|ops| !ops.is_empty());
        anyhow::ensure!(
            any_paths,
            "{}",
            theme::tr(
                self.lang,
                "Brak wygenerowanego kodu NC. Najpierw wygeneruj ścieżki.",
                "No generated NC code yet. Generate toolpaths first.",
            )
        );
        let post = openmill_post::get_post(&self.job.machine.post_processor);
        let checked = file_actions::build_nc_program(
            post.as_ref(),
            &self.job,
            self.model.as_ref(),
            &self.toolpaths,
        )?;
        Ok(checked.text)
    }

    pub(super) fn action_stream_current_nc(&mut self) -> anyhow::Result<openmill_post::StreamReport> {
        let program = self.current_nc_program_text()?;
        let units = self.job.machine.post_config.units;
        let expected_offset = self
            .streamer_ui
            .check_work_offset
            .then(|| self.job.machine.post_config.work_offset.clone());
        let report = if self.streamer_ui.use_tcp_bridge {
            let addr = self.streamer_ui.tcp_addr.trim().to_string();
            let transport = openmill_post::TcpBridgeTransport::connect(
                &addr,
                std::time::Duration::from_secs(3),
            )?;
            let mut streamer = openmill_post::GrblStreamer::new(transport, units);
            streamer.verify_work_offset(&program, expected_offset.as_deref())?;
            streamer.stream_program(&program)?
        } else {
            let mut streamer =
                openmill_post::GrblStreamer::new(openmill_post::LoopbackTransport::new(), units);
            streamer.verify_work_offset(&program, expected_offset.as_deref())?;
            streamer.stream_program(&program)?
        };
        let mode = if self.streamer_ui.use_tcp_bridge {
            "TCP"
        } else {
            "Loopback"
        };
        let summary = format!(
            "{mode}: {:?} · {}/{} {}",
            report.state,
            report.lines_acked,
            report.lines_total,
            theme::tr(self.lang, "linii OK", "lines acked")
        );
        self.streamer_ui.last_status = report.last_status.clone();
        self.streamer_ui.last_report = Some(summary.clone());
        self.streamer_ui.last_error = None;
        self.log.push(format!("CNC Streamer — {summary}"));
        Ok(report)
    }

    pub(super) fn action_streamer_realtime(&mut self, byte: u8) -> anyhow::Result<Option<String>> {
        let units = self.job.machine.post_config.units;
        let status = if self.streamer_ui.use_tcp_bridge {
            let addr = self.streamer_ui.tcp_addr.trim().to_string();
            let transport = openmill_post::TcpBridgeTransport::connect(
                &addr,
                std::time::Duration::from_secs(2),
            )?;
            let mut streamer = openmill_post::GrblStreamer::new(transport, units);
            match byte {
                b'?' => streamer.query_status()?,
                b'!' => {
                    streamer.feed_hold()?;
                    Some(theme::tr(self.lang, "Wysłano Pauza (!)", "Hold sent (!)").into())
                }
                b'~' => {
                    streamer.cycle_start()?;
                    Some(theme::tr(self.lang, "Wysłano Wznów (~)", "Resume sent (~)").into())
                }
                0x18 => {
                    streamer.soft_reset()?;
                    Some(
                        theme::tr(
                            self.lang,
                            "Wysłano miękki reset (Ctrl-X)",
                            "Soft-reset sent (Ctrl-X)",
                        )
                        .into(),
                    )
                }
                _ => anyhow::bail!("Unsupported realtime byte 0x{byte:02x}"),
            }
        } else {
            let mut streamer =
                openmill_post::GrblStreamer::new(openmill_post::LoopbackTransport::new(), units);
            match byte {
                b'?' => streamer.query_status()?,
                b'!' => {
                    streamer.feed_hold()?;
                    Some(theme::tr(self.lang, "Loopback Pauza (!)", "Loopback Hold (!)").into())
                }
                b'~' => {
                    streamer.cycle_start()?;
                    Some(theme::tr(self.lang, "Loopback Wznów (~)", "Loopback Resume (~)").into())
                }
                0x18 => {
                    streamer.soft_reset()?;
                    Some(
                        theme::tr(
                            self.lang,
                            "Loopback miękki reset (Ctrl-X)",
                            "Loopback Soft-reset (Ctrl-X)",
                        )
                        .into(),
                    )
                }
                _ => anyhow::bail!("Unsupported realtime byte 0x{byte:02x}"),
            }
        };
        if let Some(ref s) = status {
            self.streamer_ui.last_status = Some(s.clone());
            self.log.push(format!("CNC Streamer: {s}"));
        }
        self.streamer_ui.last_error = None;
        Ok(status)
    }

    pub(super) fn action_export_shared_library(
        &mut self,
        path: &std::path::Path,
        package_id: &str,
        version: &str,
        read_only: bool,
    ) -> anyhow::Result<String> {
        let mat_lib = MaterialLibrary::default();
        let doc = ToolLibraryDocument::from_legacy_tools(
            &self.job.tools,
            &self.job.machine.name,
            &mat_lib,
        );
        let access = if read_only {
            LibraryAccessMode::ReadOnly
        } else {
            LibraryAccessMode::Editable
        };
        let pkg = SharedLibraryPackage::new(
            package_id,
            version,
            access,
            format!("kestrelcam:{}", self.job.machine.name),
            doc,
            mat_lib.materials,
        )?;
        let checksum = pkg.fnv1a64_checksum.clone();
        let json = serde_json::to_vec_pretty(&pkg)?;
        persistence::write_atomic(path, &json)?;
        let msg = format!(
            "{} {} (FNV-1a: {})",
            theme::tr(self.lang, "Zapisano pakiet:", "Exported package:"),
            path.file_name().and_then(|n| n.to_str()).unwrap_or("package.json"),
            checksum
        );
        self.shared_lib_status = Some(msg.clone());
        self.log.push(msg);
        Ok(checksum)
    }

    pub(super) fn action_import_shared_library(
        &mut self,
        path: &std::path::Path,
    ) -> anyhow::Result<(usize, MergeReport, bool)> {
        let text = std::fs::read_to_string(path)?;
        let pkg: SharedLibraryPackage = serde_json::from_str(&text)?;
        pkg.verify_integrity()?;
        let was_forked = pkg.access_mode == LibraryAccessMode::ReadOnly;
        let incoming = if was_forked {
            pkg.fork_editable(format!("{}-local", pkg.package_id), pkg.version.clone())?
        } else {
            pkg
        };
        let mat_lib = MaterialLibrary::default();
        let local_doc = ToolLibraryDocument::from_legacy_tools(
            &self.job.tools,
            &self.job.machine.name,
            &mat_lib,
        );
        let mut local_pkg = SharedLibraryPackage::new(
            "local-workspace",
            "1.0",
            LibraryAccessMode::Editable,
            "local",
            local_doc,
            mat_lib.materials,
        )?;
        let merge_report = local_pkg.merge_non_destructive(&incoming.library, &incoming.materials)?;
        let imported = tabs::import_assigned_tools(&mut self.job, &incoming.library)?;
        self.tool_library_doc = Some(incoming.library);
        self.selected_tool = self.job.tools.iter().position(|t| t.library.is_some());
        let msg = format!(
            "{}: +{}/{} {} ({})",
            theme::tr(self.lang, "Scalono pakiet", "Merged package"),
            merge_report.added_tools,
            imported,
            theme::tr(self.lang, "narzędzi", "tools"),
            if was_forked { "fork ReadOnly" } else { "Editable" }
        );
        self.shared_lib_status = Some(msg.clone());
        self.log.push(msg);
        Ok((imported, merge_report, was_forked))
    }

    pub(super) const SAMPLE_COMMAND_SCRIPT: &'static str = r#"[
  { "cmd": "add_rectangle", "name": "ScriptPanel", "x": 0.0, "y": 0.0, "width": 40.0, "height": 25.0 },
  { "cmd": "apply_corner_relief", "entity_name": "ScriptPanel", "radius_mm": 2.0, "kind": "dog_bone" },
  { "cmd": "array_rectangular", "entity_name": "ScriptPanel", "cols": 2, "rows": 2, "dx_mm": 50.0, "dy_mm": 35.0 }
]"#;

    pub(super) fn action_run_command_script(
        &mut self,
        json: &str,
    ) -> anyhow::Result<openmill_core::CommandBatchReport> {
        let cmds = openmill_core::parse_command_script_json(json)?;
        let report = openmill_core::run_command_script(&mut self.job, &cmds)?;
        self.toolpaths
            .resize_with(self.job.operations.len(), Vec::new);
        self.design.fit = true;
        let msg = format!(
            "{}: {} {} ({})",
            theme::tr(self.lang, "Wykonano skrypt", "Executed script"),
            report.steps.len(),
            theme::tr(self.lang, "kroków", "steps"),
            if report.error_budget_ok { "OK" } else { "⚠ budget" }
        );
        self.command_script_status = Some(msg.clone());
        self.log.push(msg);
        Ok(report)
    }

    pub(super) fn action_map_uv_selected(&mut self) -> anyhow::Result<UvDistortionReport> {
        let idx = self
            .selected_op
            .ok_or_else(|| anyhow::anyhow!("Select an operation first"))?;
        let model = self
            .model
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Import a 3D model first"))?;
        let paths = self
            .toolpaths
            .get(idx)
            .ok_or_else(|| anyhow::anyhow!("Selected operation has no generated toolpaths"))?;
        anyhow::ensure!(!paths.is_empty(), "Generate toolpath before UV mapping");

        let patch = UvSurfacePatch::from_mesh_top_projection(&model.mesh)?;
        let aabb = model.aabb;
        let params = UvMapParams {
            xy_origin: [aabb.mins.x as f64, aabb.mins.y as f64],
            xy_size: [
                (aabb.maxs.x - aabb.mins.x).max(1e-4) as f64,
                (aabb.maxs.y - aabb.mins.y).max(1e-4) as f64,
            ],
            u_range: [0.0, 1.0],
            v_range: [0.0, 1.0],
            surface_offset_mm: 0.0,
            align_to_normal: self.uv_align_normal,
            max_stretch_ratio: self.uv_max_stretch.max(1.0),
            max_anisotropy: self.uv_max_stretch.max(1.0),
            reject_excessive_distortion: true,
            max_segment_mm: Some(1.0),
        };
        let mut mapped = Vec::with_capacity(paths.len());
        let mut worst: Option<UvDistortionReport> = None;
        for tp in paths {
            let (m, rep) = map_toolpath_uv(tp, &patch, &params)?;
            mapped.push(m);
            worst = Some(match worst {
                None => rep,
                Some(prev) => UvDistortionReport {
                    max_stretch: prev.max_stretch.max(rep.max_stretch),
                    min_stretch: prev.min_stretch.min(rep.min_stretch),
                    max_anisotropy: prev.max_anisotropy.max(rep.max_anisotropy),
                    out_of_chart_points: prev.out_of_chart_points + rep.out_of_chart_points,
                    exceeds_threshold: prev.exceeds_threshold || rep.exceeds_threshold,
                },
            });
        }
        let report = worst.ok_or_else(|| anyhow::anyhow!("UV mapping produced no paths"))?;
        self.replace_mapped_paths(idx, mapped)?;
        self.log.push(match self.lang {
            theme::Lang::Pl => format!(
                "Mapowanie UV operacji #{}: rozciągnięcie {:.2}x, anizotropia {:.2}x",
                idx + 1,
                report.max_stretch,
                report.max_anisotropy
            ),
            theme::Lang::En => format!(
                "UV-mapped operation #{}: stretch {:.2}x, anisotropy {:.2}x",
                idx + 1,
                report.max_stretch,
                report.max_anisotropy
            ),
        });
        Ok(report)
    }

    pub(super) fn action_repair_model_mesh(&mut self) -> anyhow::Result<openmill_core::MeshRepairReport> {
        let model = self
            .model
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Import a 3D model first"))?;
        anyhow::ensure!(!self.job.repair_imported_mesh, "Mesh repair already applied");
        let report = crate::bundle::repair_imported_mesh(model)?;
        self.job.repair_imported_mesh = true;
        if let Some(blob) = &self.imported_model {
            self.job.model_source_id = None;
            self.model_sources.remember(&mut self.job, blob, model);
        }
        let mesh_clone = model.mesh.clone();
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.upload_mesh(&rs.device, &mesh_clone);
        }
        self.refresh_viewport_stock();
        self.invalidate_toolpaths();
        self.log.push(match self.lang {
            theme::Lang::Pl => format!(
                "Naprawa siatki: złączono {}, usunięto {}, odwrócono {} (krawędzie brzegowe {} → {}, odwrócone {} → {}, szczelna: {}).",
                report.welded_vertices,
                report.removed_degenerate,
                report.flipped_triangles,
                report.before.boundary_edges,
                report.after.boundary_edges,
                report.before.inverted_winding_edges,
                report.after.inverted_winding_edges,
                report.after.is_watertight,
            ),
            theme::Lang::En => format!(
                "Mesh repair: welded {}, removed {}, flipped {} (boundary {} → {}, inverted {} → {}, watertight: {}).",
                report.welded_vertices,
                report.removed_degenerate,
                report.flipped_triangles,
                report.before.boundary_edges,
                report.after.boundary_edges,
                report.before.inverted_winding_edges,
                report.after.inverted_winding_edges,
                report.after.is_watertight,
            ),
        });
        Ok(report)
    }

    fn replace_mapped_paths(&mut self, idx: usize, paths: Vec<Toolpath>) -> anyhow::Result<()> {
        anyhow::ensure!(self.generation.is_none(), "Wait for toolpath generation to finish");
        anyhow::ensure!(!paths.is_empty(), "Mapping produced no paths");
        self.cancel_nc_check();
        self.verified_contact = None;
        self.toolpaths[idx] = paths;
        for path in self.toolpaths.iter_mut().skip(idx + 1).flatten() {
            if path.projection_residual.is_some() {
                path.projection_residual = Some(openmill_core::surface::residual_finish::ProjectionResidual::PreviousUnavailable);
            }
        }
        self.reset_playback();
        self.update_sim_gcode();
        self.job_timing = file_actions::estimate_job_timing_with_stock(
            &self.job,
            self.model.as_ref(),
            &self.toolpaths,
            self.stock_mesh.as_ref(),
        );
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.upload_toolpath(&rs.device, &self.toolpaths[idx], None, &[]);
        }
        Ok(())
    }

    pub(super) fn action_tile_selected_toolpath(&mut self) -> anyhow::Result<usize> {
        let idx = self
            .selected_op
            .ok_or_else(|| anyhow::anyhow!("Select an operation first"))?;
        let paths = self
            .toolpaths
            .get(idx)
            .ok_or_else(|| anyhow::anyhow!("Selected operation has no generated toolpaths"))?;
        anyhow::ensure!(!paths.is_empty(), "Generate toolpath before tiling");
        let safe_z = paths
            .iter()
            .flat_map(|p| &p.points)
            .map(|pt| pt.position.z)
            .fold(f64::NEG_INFINITY, f64::max)
            .max(5.0);
        let params = openmill_core::TilingParams {
            axis: self.tile_axis,
            tile_size_mm: self.tile_size_mm,
            overlap_mm: self.tile_overlap_mm,
            origin_mm: 0.0,
            safe_z,
            reset_tile_origin: false,
        };
        let mut tiled = Vec::new();
        for tp in paths {
            for tile in openmill_core::tile_toolpath(tp, &params)? {
                tiled.push(tile.toolpath);
            }
        }
        let count = tiled.len();
        self.replace_mapped_paths(idx, tiled)?;
        self.log.push(format!(
            "{} #{}: {count}",
            theme::tr(self.lang, "Kafelkowanie operacji", "Tiled operation"),
            idx + 1
        ));
        Ok(count)
    }

    pub(super) fn action_project_normal_selected(&mut self) -> anyhow::Result<usize> {
        let idx = self
            .selected_op
            .ok_or_else(|| anyhow::anyhow!("Select an operation first"))?;
        let model = self
            .model
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Import a 3D model first"))?;
        let paths = self
            .toolpaths
            .get(idx)
            .ok_or_else(|| anyhow::anyhow!("Selected operation has no generated toolpaths"))?;
        anyhow::ensure!(!paths.is_empty(), "Generate toolpath before projection");
        let params = openmill_core::NormalProjectionParams {
            reference_z: 0.0,
            ..Default::default()
        };
        let mut projected = Vec::with_capacity(paths.len());
        for tp in paths {
            projected.push(openmill_core::project_toolpath_normal(tp, model, &params)?);
        }
        let count = projected.len();
        self.replace_mapped_paths(idx, projected)?;
        self.log.push(format!(
            "{} #{}: {count}",
            theme::tr(self.lang, "Rzut po normalnej 5-osiowej operacji", "Projected 5-axis normal op"),
            idx + 1
        ));
        Ok(count)
    }

    pub(super) fn action_wrap_cylinder_selected(
        &mut self,
        radius_mm: f64,
        axis: openmill_core::WrapAxis,
    ) -> anyhow::Result<usize> {
        let idx = self
            .selected_op
            .ok_or_else(|| anyhow::anyhow!("Select an operation first"))?;
        let paths = self
            .toolpaths
            .get(idx)
            .ok_or_else(|| anyhow::anyhow!("Selected operation has no generated toolpaths"))?;
        anyhow::ensure!(!paths.is_empty(), "Generate toolpath before wrapping");
        let params = openmill_core::RotaryWrapParams {
            axis,
            cylinder_radius_mm: radius_mm,
            reference_z: 0.0,
            ..Default::default()
        };
        let mut wrapped = Vec::with_capacity(paths.len());
        for tp in paths {
            wrapped.push(openmill_core::wrap_toolpath_cylinder(tp, &params)?);
        }
        let count = wrapped.len();
        self.replace_mapped_paths(idx, wrapped)?;
        self.log.push(format!(
            "{} #{}: {count} (R={radius_mm:.1} mm)",
            theme::tr(self.lang, "Owinięto na walec operację", "Wrapped operation onto cylinder"),
            idx + 1
        ));
        Ok(count)
    }

    pub(super) fn action_optimize_selected_toolpaths(&mut self) {
        let targets: Vec<usize> = match self.selected_op {
            Some(i) if self.toolpaths.get(i).is_some_and(|v| !v.is_empty()) => vec![i],
            Some(_) => return,
            None => self
                .toolpaths
                .iter()
                .enumerate()
                .filter_map(|(i, v)| (!v.is_empty()).then_some(i))
                .collect(),
        };
        if targets.is_empty() {
            return;
        }
        let rapid_dist = |paths: &[openmill_core::Toolpath]| -> f64 {
            let mut d = 0.0;
            for tp in paths {
                for w in tp.points.windows(2) {
                    if matches!(w[1].move_type, openmill_core::MoveType::Rapid | openmill_core::MoveType::Retract) {
                        d += (w[1].position - w[0].position).norm();
                    }
                }
            }
            for w in paths.windows(2) {
                if let (Some(a), Some(b)) = (w[0].points.last(), w[1].points.first()) {
                    d += (b.position - a.position).norm();
                }
            }
            d
        };
        let mut before_total = 0.0;
        let mut after_total = 0.0;
        let mut any_changed = false;
        for idx in targets {
            let before = rapid_dist(&self.toolpaths[idx]);
            let safe_z = self.toolpaths[idx]
                .iter()
                .flat_map(|p| &p.points)
                .map(|pt| pt.position.z)
                .fold(f64::NEG_INFINITY, f64::max)
                .max(5.0);
            match openmill_core::merge_and_optimize_toolpaths(&self.toolpaths[idx], safe_z) {
                Ok(optimized) if !optimized.is_empty() => {
                    let optimized_vec = vec![optimized];
                    let after = rapid_dist(&optimized_vec);
                    if !after.is_finite() || after >= before {
                        self.log.push(format!("{} #{}", theme::tr(self.lang,
                            "Pozostawiono krótsze lub równe przejazdy operacji",
                            "Kept shorter or equal rapids for operation"), idx + 1));
                        continue;
                    }
                    before_total += before;
                    after_total += after;
                    self.toolpaths[idx] = optimized_vec;
                    any_changed = true;
                }
                Ok(_) => {}
                Err(err) => {
                    self.log.push(match self.lang {
                        theme::Lang::Pl => format!(
                            "Pominięto optymalizację przejazdów dla operacji #{}: {err:#}",
                            idx + 1
                        ),
                        theme::Lang::En => format!(
                            "Optimize rapids skipped for op #{}: {err:#}",
                            idx + 1
                        ),
                    });
                }
            }
        }
        if any_changed {
            self.reset_playback();
            self.job_timing = file_actions::estimate_job_timing_with_stock(
                &self.job,
                self.model.as_ref(),
                &self.toolpaths,
                self.stock_mesh.as_ref(),
            );
            self.update_sim_gcode();
            self.update_sim_viewport();
            let saved = (before_total - after_total).max(0.0);
            self.log.push(format!(
                "{} {:.1} mm -> {:.1} mm (-{:.1} mm).",
                theme::tr(
                    self.lang,
                    "Optymalizacja przejazdów G0:",
                    "Rapid G0 optimization:",
                ),
                before_total,
                after_total,
                saved
            ));
        }
    }

    pub(super) fn displayed_sim_progress(&self) -> f32 {
        if self.view_mode == ViewMode::Simulation
            && self.sim_op_idx == self.selected_op
            && self.pending_voxel_replay.is_none()
        {
            (self.sim_prev_progress as f32).clamp(0.0, 1.0)
        } else {
            self.sim_progress
        }
    }

    pub(super) fn step_sim_move(&mut self, delta: isize) {
        let total_points = self
            .selected_op
            .and_then(|i| self.toolpaths.get(i))
            .map_or(0, |paths| {
                paths.iter().map(|path| path.points.len()).sum::<usize>()
            });
        if total_points < 2 {
            return;
        }
        let max_idx = (total_points - 1) as isize;
        let current = (self.sim_progress * max_idx as f32).round() as isize;
        let next = (current + delta).clamp(0, max_idx) as usize;
        self.sim_progress = next as f32 / max_idx as f32;
        self.sim_playback_progress = f64::from(self.sim_progress);
        self.sim_playing = false;
        self.sim_nc_seconds = None;
        self.sim_show_tool = true;
    }

    fn step_playback_frame(&mut self, dt_seconds: f64) {
        let has_nc_clock = self
            .selected_op
            .and_then(|i| self.job_timing.playback(i))
            .is_some();
        if self.sim_use_nc_time && has_nc_clock {
            self.advance_preview(dt_seconds);
            return;
        }
        if self.sim_playback_progress as f32 != self.sim_progress {
            self.sim_playback_progress = f64::from(self.sim_progress);
            self.sim_nc_seconds = None;
        }
        self.sim_nc_seconds = None;
        let total_points = self
            .selected_op
            .and_then(|i| self.toolpaths.get(i))
            .map_or(0, |paths| {
                paths.iter().map(|path| path.points.len()).sum::<usize>()
            });
        let travel_seconds = ((total_points as f64) / 200.0).clamp(10.0, 90.0);
        let max_step = (VOXEL_REPLAY_BUDGET_PER_FRAME as f64)
            / total_points.saturating_sub(1).max(1) as f64;
        let prev = self.sim_playback_progress;
        let advanced = self.sim_dwells.advance(prev, dt_seconds, travel_seconds);
        self.sim_playback_progress = advanced.min(prev + max_step).min(1.0);
        self.sim_progress = self.sim_playback_progress as f32;
    }

    fn advance_preview(&mut self, elapsed_seconds: f64) {
        if self.sim_playback_progress as f32 != self.sim_progress {
            self.sim_playback_progress = f64::from(self.sim_progress);
            self.sim_nc_seconds = None;
        }
        let clock = self.selected_op.and_then(|i| self.job_timing.playback(i));
        if let Some(clock) = clock.filter(|_| self.sim_use_nc_time) {
            let before = self.sim_nc_seconds
                .unwrap_or_else(|| clock.seconds_at(self.sim_playback_progress));
            let now = (before + elapsed_seconds).min(clock.duration());
            self.sim_nc_seconds = Some(now);
            self.sim_playback_progress = clock.progress_at(now);
        } else {
            self.sim_nc_seconds = None;
            self.sim_playback_progress = self.sim_dwells.advance(
                self.sim_playback_progress, elapsed_seconds, 10.,
            );
        }
        self.sim_progress = self.sim_playback_progress as f32;
    }

    fn reset_playback(&mut self) {
        self.deviation.reset_stock();
        self.sim_playing = false;
        self.sim_play_all = false;
        self.sim_op_idx = None;
        self.sim_progress = 0.0;
        self.sim_prev_progress = 0.0;
        self.sim_playback_progress = 0.0;
        self.sim_nc_seconds = None;
        self.sim_collisions.clear();
        self.pending_voxel_replay = None;
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            if self.view_mode == ViewMode::Simulation {
                vp.reset_voxel(&rs.queue);
            }
            vp.upload_collisions(&rs.device, &[]);
        }
    }

    pub(super) fn next_enabled_sim_op(&self) -> Option<usize> {
        let start = self.selected_op.map_or(0, |i| i + 1);
        (start..self.job.operations.len()).find(|&idx| {
            self.job.operations[idx].enabled
                && self
                    .toolpaths
                    .get(idx)
                    .is_some_and(|paths| paths.iter().any(|p| !p.is_empty()))
        })
    }

    pub(super) fn first_enabled_sim_op(&self) -> Option<usize> {
        (0..self.job.operations.len()).find(|&idx| {
            self.job.operations[idx].enabled
                && self
                    .toolpaths
                    .get(idx)
                    .is_some_and(|paths| paths.iter().any(|p| !p.is_empty()))
        })
    }

    /// Aspire-style cumulative operation switching: moving forward from a carved
    /// operation preserves the existing voxel stock and finishes only the missing
    /// delta before carving `new_op` on top. Moving backward resets and replays.
    pub(super) fn select_simulation_operation(&mut self, new_op: usize) {
        let prev_op = self.sim_op_idx;
        let prev_progress = self.sim_prev_progress;
        self.deviation.reset_stock();
        self.sim_nc_seconds = None;
        self.selected_op = Some(new_op);
        self.sim_progress = 0.0;
        self.sim_prev_progress = 0.0;
        self.sim_playback_progress = 0.0;

        if let Some(prev) = prev_op {
            if new_op == prev && self.pending_voxel_replay.is_none() {
                self.sim_progress = prev_progress as f32;
                self.sim_prev_progress = prev_progress;
                self.sim_playback_progress = prev_progress;
                return;
            }
            if new_op > prev && self.pending_voxel_replay.is_none() {
                let any_between = (prev + 1..new_op).any(|i| {
                    self.job.operations.get(i).is_some_and(|op| op.enabled)
                        && self.toolpaths.get(i).is_some_and(|ps| ps.iter().any(|p| !p.is_empty()))
                });
                if prev_progress >= 1.0 - 1e-6 && !any_between {
                    // Direct cumulative handoff — zero voxel wipe!
                    self.sim_op_idx = Some(new_op);
                    self.pending_voxel_replay = None;
                    self.update_sim_gcode();
                    self.update_sim_viewport();
                    return;
                }
                // Keep existing carved material and fast-forward remaining delta from prev -> new_op.
                self.sim_op_idx = None;
                self.pending_voxel_replay = Some(PendingVoxelReplay {
                    target_op: new_op,
                    cur_op: prev,
                    cur_tp: 0,
                    cur_pt: 0,
                    start_progress: Some(prev_progress),
                });
                self.update_sim_gcode();
                self.update_sim_viewport();
                return;
            }
        }

        // Backward jump or cold start: rebuild cumulatively from blank through 0..new_op.
        self.sim_op_idx = None;
        self.sim_collisions.clear();
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            if self.view_mode == ViewMode::Simulation {
                vp.reset_voxel(&rs.queue);
            }
            vp.upload_collisions(&rs.device, &[]);
        }
        self.pending_voxel_replay = Some(PendingVoxelReplay {
            target_op: new_op,
            cur_op: 0,
            cur_tp: 0,
            cur_pt: 0,
            start_progress: None,
        });
        self.update_sim_gcode();
        self.update_sim_viewport();
    }

    pub(super) fn start_preview_all_operations(&mut self) {
        let Some(first) = self.first_enabled_sim_op() else {
            return;
        };
        if self.view_mode != ViewMode::Simulation {
            self.enter_simulation_view();
        }
        let at_end = self.sim_progress >= 1.0 - 1e-6 && self.next_enabled_sim_op().is_none();
        if at_end || self.selected_op.is_none() {
            self.reset_playback();
            self.select_simulation_operation(first);
        } else if self.sim_progress >= 1.0 - 1e-6 {
            if let Some(next) = self.next_enabled_sim_op() {
                self.select_simulation_operation(next);
            }
        }
        self.sim_play_all = true;
        self.sim_playing = true;
    }

    fn focus_selected_toolpath(&mut self) {
        let Some(paths) = self.selected_op.and_then(|index| self.toolpaths.get(index)) else {
            return;
        };
        let mut points = paths.iter().flat_map(|path| &path.points);
        let Some(first) = points.next() else {
            return;
        };
        let mut min = first.position.cast::<f32>();
        let mut max = min;
        for point in points {
            let position = point.position.cast::<f32>();
            min = min.inf(&position);
            max = max.sup(&position);
        }
        self.camera.focus_on_aabb(min.into(), max.into());
        if self.projection_picker.showing() {
            self.camera.distance *= 1.65;
        }
    }

    /// Reset transient state that depends on the structure of `job`. Called
    /// after an undo/redo replaces the job, since the operation/tool indices
    /// may now point to different (or removed) items.
    fn on_job_replaced(&mut self) {
        let scene = self.model_sources.restore(&self.job).unwrap_or_else(|error| {
            self.log.push(format!(
                "{}: {error:#}",
                theme::tr(
                    self.lang,
                    "Nie można odtworzyć modelu",
                    "Cannot restore model",
                )
            ));
            None
        });
        self.install_restored_scene(scene);
    }

    fn install_restored_scene(&mut self, scene: Option<(ModelBlob, WorkpieceModel)>) {
        self.projection_picker = Default::default();
        self.selected_fixture = None;
        self.placing_fixture = false;
        self.reset_bitmap_trace();
        self.active_heightfield = None;
        self.sculpt_pending = false;
        self.sculpt_mode = false;
        self.stock_mesh_error = None;
        self.invalidate_toolpaths();
        (self.imported_model, self.model) = scene.unzip();
        if matches!(self.job.stock, StockDef::MeshFile { .. }) {
            match self.model_sources.restore_stock(&self.job) {
                Ok(Some((sblob, smesh))) => {
                    self.stock_blob = Some(sblob);
                    self.stock_mesh = Some(smesh);
                }
                Ok(None) => {
                    self.stock_blob = None;
                    self.stock_mesh = None;
                }
                Err(error) => {
                    self.log.push(format!(
                        "{}: {error:#}",
                        theme::tr(self.lang, "Nie można odtworzyć siatki półfabrykatu", "Cannot restore stock mesh")
                    ));
                }
            }
        } else {
            self.stock_blob = None;
            self.stock_mesh = None;
        }
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.clear_model();
            if let Some(model) = &self.model {
                vp.upload_mesh(&rs.device, &model.mesh);
            }
        }
        self.refresh_viewport_stock();
        self.toolpaths = vec![Vec::new(); self.job.operations.len()];
        if let Some(idx) = self.selected_op {
            if idx >= self.job.operations.len() {
                self.selected_op = None;
            }
        }
        if let Some(idx) = self.selected_tool {
            if idx >= self.job.tools.len() {
                self.selected_tool = None;
            }
        }
        self.sim_op_idx = None;
        self.sim_progress = 0.0;
        self.sim_prev_progress = 0.0;
        self.sim_collisions.clear();
        self.sim_gcode.clear();
        self.nc_follow = Default::default();
        self.sim_rotary_angles.clear();
        // Features were detected against the live model and don't live in the
        // job — clear them so stale picks don't reference removed ops.
        self.features.clear();
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.upload_collisions(&rs.device, &[]);
            vp.clear_pick();
        }
    }

    /// Replay prior operations and the selected range using actual CAM edges.
    /// Seeking backwards rebuilds the stock; a long forward seek is batched.
    fn update_simulation(&mut self, ctx: &egui::Context) {
        if self.view_mode != ViewMode::Simulation || self.stock_mask_task.is_some() {
            return;
        }
        let Some(target) = self.selected_op else {
            return;
        };
        let desired = self.sim_progress as f64;
        let changed = self.pending_voxel_replay
            .map_or(self.sim_op_idx != Some(target), |p| p.target_op != target);
        let backwards = desired < self.sim_prev_progress;
        if changed || backwards {
            self.sim_op_idx = None;
            if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
                vp.reset_voxel(&rs.queue);
                vp.upload_collisions(&rs.device, &[]);
            }
            self.sim_collisions.clear();
            self.sim_prev_progress = 0.;
            self.pending_voxel_replay = Some(PendingVoxelReplay {
                target_op: target,
                cur_op: 0,
                cur_tp: 0,
                cur_pt: 0,
                start_progress: None,
            });
        }
        self.process_voxel_replay(ctx);
        if self.pending_voxel_replay.is_some()
            || self.sim_op_idx != Some(target)
            || desired <= self.sim_prev_progress
        {
            return;
        }
        let Some(paths) = self.toolpaths.get(target) else {
            return;
        };
        let batch = openmill_core::toolpath::playback::cutting_slices(
            paths,
            self.sim_prev_progress,
            desired,
            VOXEL_REPLAY_BUDGET_PER_FRAME,
        );
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            for slice in &batch.segments {
                let Some(tool) = self.job.tools.iter().find(|t| t.id == slice.tool_id) else {
                    continue;
                };
                let start = slice.start.cast::<f32>();
                let end = slice.end.cast::<f32>();
                vp.carve_voxel(&rs.device, &rs.queue, &start, &end, tool, target as u32);
                if let Some(model) = &self.model {
                    if let Some(hit) = openmill_core::holder_collision(tool, &end, &model.mesh) {
                        self.sim_collisions.push(hit);
                    }
                }
            }
            if !batch.segments.is_empty() {
                vp.upload_collisions(&rs.device, &self.sim_collisions);
                if self.show_iso_surface {
                    vp.extract_iso_surface(&rs.device, &rs.queue);
                }
            }
        }
        self.sim_prev_progress = batch.completed_progress;
        if self.sim_prev_progress < desired {
            ctx.request_repaint();
        }
    }

    /// Drain up to [`VOXEL_REPLAY_BUDGET_PER_FRAME`] carves of the
    /// pending replay queue, then either finalise (cursor reached
    /// `target_op`) or request a repaint so the next frame can pick
    /// up where we left off. No-op when there's nothing pending.
    fn process_voxel_replay(&mut self, ctx: &egui::Context) {
        let Some(mut pending) = self.pending_voxel_replay.take() else {
            return;
        };
        let target = pending.target_op;
        let Some(rs) = self.render_state.as_ref() else {
            // Render state missing — can't carve. Drop the pending
            // job so we don't loop forever.
            return;
        };
        let Some(vp) = self.viewport.as_mut() else {
            return;
        };

        let mut budget = VOXEL_REPLAY_BUDGET_PER_FRAME;
        while budget > 0 && pending.cur_op < target {
            // Skip disabled operations or ops that have no toolpath yet.
            if pending.cur_op >= self.toolpaths.len()
                || !self
                    .job
                    .operations
                    .get(pending.cur_op)
                    .is_some_and(|op| op.enabled)
            {
                pending.cur_op += 1;
                pending.cur_tp = 0;
                pending.cur_pt = 0;
                pending.start_progress = None;
                continue;
            }
            let paths = &self.toolpaths[pending.cur_op];
            if let Some(start_p) = pending.start_progress {
                let batch = openmill_core::toolpath::playback::cutting_slices(
                    paths,
                    start_p,
                    1.0,
                    budget,
                );
                for slice in &batch.segments {
                    if let Some(tool) = self.job.tools.iter().find(|t| t.id == slice.tool_id) {
                        let start = slice.start.cast::<f32>();
                        let end = slice.end.cast::<f32>();
                        vp.carve_voxel(
                            &rs.device,
                            &rs.queue,
                            &start,
                            &end,
                            tool,
                            pending.cur_op as u32,
                        );
                    }
                }
                budget = budget.saturating_sub(batch.segments.len());
                if batch.completed_progress >= 1.0 - 1e-6 || batch.segments.is_empty() {
                    pending.cur_op += 1;
                    pending.cur_tp = 0;
                    pending.cur_pt = 0;
                    pending.start_progress = None;
                } else {
                    pending.start_progress = Some(batch.completed_progress);
                    break;
                }
                continue;
            }
            if pending.cur_tp >= paths.len() {
                pending.cur_op += 1;
                pending.cur_tp = 0;
                pending.cur_pt = 0;
                continue;
            }
            let tp = &paths[pending.cur_tp];
            if pending.cur_pt + 1 >= tp.points.len() {
                pending.cur_tp += 1;
                pending.cur_pt = 0;
                continue;
            }

            // Look up the tool — early-out if missing.
            let Some(tool) = self.job.tools.iter().find(|t| t.id == tp.tool_id) else {
                pending.cur_tp += 1;
                pending.cur_pt = 0;
                continue;
            };

            let pt1 = &tp.points[pending.cur_pt];
            let pt2 = &tp.points[pending.cur_pt + 1];
            pending.cur_pt += 1;

            if !pt2.move_type.is_cutting() {
                continue;
            }

            let pose1 = openmill_core::toolpath::playback::point_pose(pt1).cast::<f32>();
            let pose2 = openmill_core::toolpath::playback::point_pose(pt2).cast::<f32>();
            vp.carve_voxel(
                &rs.device,
                &rs.queue,
                &pose1,
                &pose2,
                tool,
                pending.cur_op as u32,
            );
            budget -= 1;
        }

        if pending.cur_op >= target {
            // Replay finished — promote sim_op_idx and refresh the
            // iso-surface once if Smooth is on.
            self.sim_op_idx = Some(target);
            if self.show_iso_surface {
                vp.extract_iso_surface(&rs.device, &rs.queue);
            }
        } else {
            // Still work to do — come back next frame.
            self.pending_voxel_replay = Some(pending);
            ctx.request_repaint();
        }
    }

    /// Re-extract the iso-surface from the current voxel state. Called
    /// from the UI when the user toggles Smooth on, and from the update
    /// loop whenever the voxel volume has been carved.
    pub(super) fn extract_iso_surface_once(&mut self) {
        let Some(rs) = self.render_state.as_ref() else {
            return;
        };
        let Some(vp) = self.viewport.as_mut() else {
            return;
        };
        vp.extract_iso_surface(&rs.device, &rs.queue);
    }

    fn show_recovery_modal(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut decision: Option<bool> = None; // Some(true) = recover, Some(false) = discard
        let info = self.recovery_offer.as_ref().map(|r| {
            let when = r
                .modified
                .map(autosave::relative_age)
                .unwrap_or_else(|| theme::tr(lang, "nieznany czas", "unknown time").into());
            (
                r.job.name.clone(),
                r.job.operations.len(),
                r.job.tools.len(),
                when,
            )
        });
        if let Some((name, n_ops, n_tools, when)) = info {
            egui::Window::new(theme::tr(lang, "Odzyskać niezapisany projekt?", "Recover unsaved job?"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(theme::tr(
                        lang,
                        "Znaleziono autozapis z poprzedniej sesji:",
                        "An autosave from a previous session was found:",
                    ));
                    ui.add_space(4.0);
                    ui.label(format!("  {}: {}", theme::tr(lang, "Nazwa", "Name"), name));
                    ui.label(format!(
                        "  {}: {} / {}: {}",
                        theme::tr(lang, "Operacje", "Ops"),
                        n_ops,
                        theme::tr(lang, "Narzędzia", "Tools"),
                        n_tools
                    ));
                    ui.label(format!(
                        "  {}: {}",
                        theme::tr(lang, "Ostatni zapis", "Last saved"),
                        when
                    ));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(theme::tr(lang, "Odzyskaj", "Recover")).clicked() {
                            decision = Some(true);
                        }
                        if ui.button(theme::tr(lang, "Odrzuć", "Discard")).clicked() {
                            decision = Some(false);
                        }
                    });
                });
        }
        match decision {
            Some(true) => {
                if let Some(r) = self.recovery_offer.take() {
                    self.replace_document_with_stock(
                        r.job,
                        r.model_blob,
                        r.model,
                        r.stock_blob,
                        r.stock_mesh,
                    );
                    self.autosave.mark_recovered(&self.job);
                    self.log.push(
                        theme::tr(lang, "Odzyskano projekt z autozapisu.", "Recovered job from autosave.")
                            .into(),
                    );
                }
            }
            Some(false) => {
                self.autosave.clear();
                self.recovery_offer = None;
                self.log.push(
                    theme::tr(lang, "Odrzucono autozapis.", "Discarded autosave.").into(),
                );
            }
            None => {}
        }
    }
}

