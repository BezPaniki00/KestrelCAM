//! Background toolpath generation.
//!
//! Generation runs on a worker thread so the UI stays responsive on long
//! strategies. The worker processes operations sequentially (the strategies
//! themselves already parallelise internally via rayon) and emits progress
//! through an mpsc channel. The UI polls each frame and merges completed
//! results into the live `toolpaths` vector.
//!
//! Cancellation is cooperative: the worker checks the `Arc<AtomicBool>`
//! flag between operations. Mid-strategy interruption isn't supported —
//! once an op starts it runs to completion, which keeps the model and
//! strategy params simple (no shared mutable state).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use openmill_core::strategies::projected_vcarve::BitmapError;

use openmill_core::{
    AdaptiveClearing, AdaptiveClearingParams, ContourParallel, ContourParallelParams,
    Drilling5Axis, DrillingParams, FourPlusOne, FourPlusOneParams, GeodesicParallel,
    GeodesicParams, Job, MachineConfig, MultiAxisRoughing, MultiAxisRoughingParams, Operation,
    PencilParams, PencilTracing, PocketClearing, PocketClearingParams, Simultaneous4Axis,
    Simultaneous4AxisParams, SurfaceNormal5Axis, SurfaceNormal5AxisParams, Swarf5Axis,
    Swarf5AxisParams, Tapping, TappingParams, ThreadMilling, ThreadMillingParams, ThreePlusTwo,
    ThreePlusTwoParams, Tool, Toolpath, ToolpathStrategy, WorkpieceModel,
};

// ── Public messages ─────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum GenMsg {
    /// Worker has begun the op at index `op_idx`.
    Started { op_idx: usize, op_name: String },
    /// Op finished with a generated toolpath set (possibly empty).
    Finished { op_idx: usize, paths: Vec<Toolpath> },
    /// Op failed to generate; the message describes why.
    Failed {
        op_idx: usize,
        op_name: String,
        error: anyhow::Error,
    },
    /// Op was skipped — disabled, missing tool, etc.
    Skipped {
        op_idx: usize,
        op_name: String,
        reason: String,
    },
    /// Worker has stopped. `cancelled` is true if the user cancelled.
    Done { cancelled: bool },
}

pub struct GenerationTask {
    cancel: Arc<AtomicBool>,
    rx: Receiver<GenMsg>,
    /// Number of enabled-and-eligible ops the worker plans to run. Used by
    /// the UI to size the progress bar.
    pub total: usize,
    /// Ops the worker has reported finished/failed/skipped.
    pub completed: usize,
    /// Index of the op currently being generated, if any.
    pub current: Option<usize>,
    handle: Option<JoinHandle<()>>,
    job_snapshot: Vec<u8>,
}

impl GenerationTask {
    #[cfg(test)]
    pub fn spawn(job: &Job, model: &WorkpieceModel) -> Self {
        Self::spawn_for(job, Some(model), None)
    }

    #[cfg(test)]
    pub fn spawn_for(job: &Job, model: Option<&WorkpieceModel>, selected: Option<usize>) -> Self {
        Self::spawn_with_cached(job, model, selected, &[])
    }

    #[allow(dead_code)]
    pub fn spawn_with_cached(job: &Job, model: Option<&WorkpieceModel>, selected: Option<usize>, cached: &[Vec<Toolpath>]) -> Self {
        Self::spawn_with_cached_and_stock(job, model, selected, cached, None)
    }

    pub fn spawn_with_cached_and_stock(
        job: &Job,
        model: Option<&WorkpieceModel>,
        selected: Option<usize>,
        cached: &[Vec<Toolpath>],
        stock_mesh: Option<Arc<parry3d::shape::TriMesh>>,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();

        // Snapshot everything the worker needs. Cheap: a few KB of strategy
        // params + one mesh clone.
        let ops: Vec<(usize, Operation)> = job
            .operations
            .iter()
            .enumerate()
            .filter(|(index, op)| op.enabled && selected.is_none_or(|target| *index == target))
            .map(|(index, op)| (index, op.clone()))
            .collect();
        let tools: Vec<Tool> = job.tools.clone();
        let machine: MachineConfig = job.machine.clone();
        let assets = job.assets.clone();
        let vectors = job.vectors.clone();
        let relief = if job.model_is_sculpted {
            openmill_core::ReliefDocument::default()
        } else {
            job.relief.clone()
        };
        let imported_model = model.is_some();
        let resolved_stock_res = if matches!(job.stock, openmill_core::StockDef::MeshFile { .. }) {
            Some(job.resolve_stock_shape(stock_mesh.as_ref()))
        } else {
            None
        };
        let (model_clone, stock_err) = match (model, resolved_stock_res) {
            (Some(m), Some(Ok(shape))) => {
                let mut mc = m.clone();
                mc.stock = shape;
                (Some(mc), None)
            }
            (Some(m), Some(Err(e))) => (Some(m.clone()), Some(format!("{e:#}"))),
            (Some(m), None) => (Some(m.clone()), None),
            (None, Some(Ok(openmill_core::StockShape::Mesh { mesh }))) => {
                (blank_stock_model_with_mesh(&job.stock, Some(&mesh)), None)
            }
            (None, Some(Ok(_))) => {
                (blank_stock_model_with_mesh(&job.stock, stock_mesh.as_ref()), None)
            }
            (None, Some(Err(e))) => (None, Some(format!("{e:#}"))),
            (None, None) => (blank_stock_model_with_mesh(&job.stock, stock_mesh.as_ref()), None),
        };
        let cancel_for_worker = cancel.clone();

        let total = ops.len();
        let mut history = ResidualHistory::default();
        if let Some(target) = selected.filter(|_| ops.iter().any(|(_, op)| projects_outline(op))) {
            for (idx, op) in job.operations.iter().enumerate().take(target).filter(|(_, op)| op.enabled) {
                history.record(op, cached.get(idx).map(Vec::as_slice).unwrap_or_default());
            }
        }

        let handle = std::thread::spawn(move || {
            run_worker(
                tx,
                cancel_for_worker,
                ops,
                tools,
                machine,
                model_clone,
                imported_model,
                stock_err,
                assets,
                vectors,
                relief,
                history,
            );
        });

        Self {
            cancel,
            rx,
            total,
            completed: 0,
            current: None,
            handle: Some(handle),
            job_snapshot: job.toolpath_snapshot().unwrap_or_default(),
        }
    }

    /// Drain pending messages from the worker. Returns each message in
    /// arrival order. The caller is expected to call this every frame and
    /// dispatch each `GenMsg` (e.g. merge `Finished` results into the live
    /// toolpaths vector).
    pub fn poll(&mut self) -> Vec<GenMsg> {
        let mut out = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            // Cancel can arrive after the worker sent Finished and Done but
            // before the next UI frame. Do not publish those queued paths.
            if self.is_cancelling() {
                if matches!(msg, GenMsg::Done { .. }) {
                    self.current = None;
                    out.push(GenMsg::Done { cancelled: true });
                }
                continue;
            }
            match &msg {
                GenMsg::Started { op_idx, .. } => self.current = Some(*op_idx),
                GenMsg::Finished { .. } | GenMsg::Failed { .. } | GenMsg::Skipped { .. } => {
                    self.completed += 1;
                    self.current = None;
                }
                GenMsg::Done { .. } => {}
            }
            out.push(msg);
        }
        out
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn matches_job(&self, job: &Job) -> bool {
        job.toolpath_snapshot()
            .is_ok_and(|snapshot| snapshot == self.job_snapshot)
    }

    pub fn is_finished(&self) -> bool {
        self.handle
            .as_ref()
            .map(|h| h.is_finished())
            .unwrap_or(true)
    }

    /// Join the worker thread. Best-effort: errors are dropped.
    pub fn join(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub fn blank_stock_reference(stock: &openmill_core::StockDef) -> Option<parry3d::bounding_volume::Aabb> {
    let openmill_core::StockDef::FixedBox { width, depth, height } = *stock else {
        return None;
    };
    if ![width, depth, height].iter().all(|n| (0.001..=1_000_000.0).contains(n)) {
        return None;
    }
    let bottom = nalgebra::Point3::new(0.0, 0.0, -(height as f32));
    Some(parry3d::bounding_volume::Aabb::new(bottom, bottom))
}

pub fn blank_stock_model(stock: &openmill_core::StockDef) -> Option<WorkpieceModel> {
    blank_stock_model_with_mesh(stock, None)
}

pub fn blank_stock_model_with_mesh(
    stock: &openmill_core::StockDef,
    stock_mesh: Option<&Arc<parry3d::shape::TriMesh>>,
) -> Option<WorkpieceModel> {
    if matches!(stock, openmill_core::StockDef::MeshFile { .. }) {
        let mesh = stock_mesh?;
        let bottom = mesh.local_aabb().mins.z;
        let ref_mesh = parry3d::shape::TriMesh::new(
            vec![
                nalgebra::Point3::new(-1.0, -1.0, bottom),
                nalgebra::Point3::new(1.0, -1.0, bottom),
                nalgebra::Point3::new(1.0, 1.0, bottom),
            ],
            vec![[0, 1, 2]],
        );
        return Some(WorkpieceModel::new(
            ref_mesh,
            openmill_core::StockShape::Mesh { mesh: mesh.clone() },
        ));
    }
    let bottom = blank_stock_reference(stock)?.mins.z;
    // Planar strategies need stock bounds. Keep this reference triangle
    // out of rendering, model collision checks and project persistence.
    let mesh = parry3d::shape::TriMesh::new(
        vec![
            nalgebra::Point3::new(-1.0, -1.0, bottom),
            nalgebra::Point3::new(1.0, -1.0, bottom),
            nalgebra::Point3::new(1.0, 1.0, bottom),
        ],
        vec![[0, 1, 2]],
    );
    Some(WorkpieceModel::new(mesh, stock.to_shape()))
}

fn validate_blank_outline(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    vectors: &openmill_core::geometry2d::VectorDocument,
) -> anyhow::Result<()> {
    let params: openmill_core::OutlineVCarveParams = openmill_core::decode_params(&op.params)?;
    anyhow::ensure!(
        !params.surface_projection.is_some_and(|projection| projection.enabled),
        "Outline V-Carve 3D projection requires a 3D model."
    );
    anyhow::ensure!(
        params.reference_z == 0.0,
        "Set the reference plane to Z = 0 for engraving directly on the blank."
    );
    let bit = openmill_core::geometry2d::medial::VBit::from_tool(tool)?;
    let region = vectors.vcarve_region(&params.vector_ids, bit, params.tolerance)?;
    let (min, max) = region.bounds().ok_or_else(|| anyhow::anyhow!("Select closed contours."))?;
    let stock = model.stock_aabb();
    anyhow::ensure!(
        min[0] >= f64::from(stock.mins.x) && min[1] >= f64::from(stock.mins.y)
            && max[0] <= f64::from(stock.maxs.x) && max[1] <= f64::from(stock.maxs.y),
        "The selected outlines extend beyond the blank. Move them or enlarge the stock."
    );
    Ok(())
}

fn validate_blank_bitmap(op: &Operation) -> anyhow::Result<()> {
    let z = match op.strategy.as_str() {
        "Projected V-Carve" => {
            let p: openmill_core::ProjectedVCarveParams = openmill_core::decode_params(&op.params)?;
            anyhow::ensure!(!p.project_on_model, BitmapError::MissingModel);
            p.reference_z
        }
        "Photo V-Carve" => openmill_core::decode_params::<openmill_core::PhotoVCarveParams>(&op.params)?.start_z,
        "Sketch Carve" => openmill_core::decode_params::<openmill_core::SketchCarveParams>(&op.params)?.surface_z,
        _ => anyhow::bail!("Unsupported bitmap strategy"),
    };
    anyhow::ensure!(z == 0., BitmapError::Surface);
    Ok(())
}

fn check_bitmap_bounds(paths: &[Toolpath], model: &WorkpieceModel, tool: &Tool) -> anyhow::Result<()> {
    let stock = model.stock_aabb();
    let vbit = if matches!(tool.shape, openmill_core::ToolShape::ChamferMill { .. }) {
        Some(openmill_core::geometry2d::medial::VBit::from_tool(tool)?)
    } else { None };
    for point in paths.iter().flat_map(|path| &path.points).filter(|p| p.move_type.is_cutting()) {
        let pos = point.position;
        // The V radius varies linearly over a straight feed. For other
        // cutters reserve their maximum diameter along the entire move.
        let r = vbit.map_or_else(|| tool.shape.diameter() * 0.5,
            |bit| bit.radius_at_depth((-pos.z).max(0.)));
        anyhow::ensure!(
            pos.x - r >= f64::from(stock.mins.x) - 1e-8 && pos.x + r <= f64::from(stock.maxs.x) + 1e-8
            && pos.y - r >= f64::from(stock.mins.y) - 1e-8 && pos.y + r <= f64::from(stock.maxs.y) + 1e-8,
            BitmapError::Outside
        );
    }
    Ok(())
}

// ── Worker ──────────────────────────────────────────────────────────────────

fn projects_outline(op: &Operation) -> bool {
    op.strategy == "Outline V-Carve"
        && op.params["surface_projection"]["enabled"].as_bool() == Some(true)
}

/// Store only the prefix needed by a later projected outline. Never drop
/// an enabled operation from the middle and then claim a complete trace.
#[derive(Default)]
pub(crate) struct ResidualHistory {
    paths: Vec<Toolpath>,
    points: usize,
    missing: bool,
}

impl ResidualHistory {
    pub(crate) fn record(&mut self, op: &Operation, paths: &[Toolpath]) {
        if self.missing { return; }
        self.points = paths.iter().fold(self.points, |n, p| n.saturating_add(p.points.len()));
        if paths.is_empty() || self.points > 40_000 || !op.gcode_command.trim().is_empty() {
            self.missing = true;
            self.paths.clear();
            return;
        }
        self.paths.extend_from_slice(paths);
    }

    pub(crate) fn verify_posted(&self, job: &Job, op: &Operation, model: &WorkpieceModel,
        paths: &[Toolpath], cancel: Option<&AtomicBool>) -> anyhow::Result<()> {
        use openmill_core::surface::{contact::{VCarveDepthField, BottomProfile},
            outline_finish::{FinishError, require_covered},
            sweep_contact::{check_cutter_sweep, CutterSweepCheck, SweepContactSettings}, SurfaceEnvelope};
        anyhow::ensure!(!self.missing, FinishError::History);
        let tool = job.tools.iter().find(|t| t.id == op.tool_id).ok_or(FinishError::Tool)?;
        require_covered(self.assess(op, model, tool, &job.tools, &job.vectors)?)?;
        // Passing the residual check alone would also accept a cut too deep.
        // Recheck the entire new sweep, including descent and retraction.
        let p: openmill_core::OutlineVCarveParams = openmill_core::decode_params(&op.params)?;
        let sp = p.surface_projection.ok_or(FinishError::Incomplete)?;
        let bit = openmill_core::geometry2d::medial::VBit::from_tool(tool)?;
        let region = job.vectors.vcarve_region(&p.vector_ids, bit, p.tolerance)?;
        let depth = p.flat_bottom.as_ref().map_or(p.max_depth, |f| f.depth_mm);
        let field = VCarveDepthField::new(&region, bit.included_angle_deg, Some(depth))?;
        let surface = SurfaceEnvelope::from_model(model)?;
        let settings = SweepContactSettings {
            allowed_gouge_mm: sp.allowed_gouge_mm,
            tolerance_mm: (sp.contact_tolerance_mm*0.4).max(1e-4).min(sp.lift_margin_mm*0.45),
            max_cells: 200_000, max_triangles: 100_000,
        };
        for path in paths {
            let tool = job.tools.iter().find(|t| t.id == path.tool_id).ok_or(FinishError::Tool)?;
            let profile = BottomProfile::from_tool(tool)?;
            for segment in path.points.windows(2) {
                anyhow::ensure!(!cancel.is_some_and(|c| c.load(Ordering::Relaxed)), "NC verification cancelled");
                if let CutterSweepCheck::Gouge { witness, .. } = check_cutter_sweep(
                    &surface, &field, profile, segment[0].position, segment[1].position, settings,
                )? {
                    anyhow::bail!("T{} exceeds the permitted gouge after posting near X{:.4} Y{:.4}",
                        tool.id, witness.surface_point.x, witness.surface_point.y);
                }
            }
        }
        Ok(())
    }

    fn assess(&self, op: &Operation, model: &WorkpieceModel, tool: &Tool, tools: &[Tool],
        vectors: &openmill_core::geometry2d::VectorDocument,
    ) -> anyhow::Result<openmill_core::surface::residual_finish::ProjectionResidual> {
        use openmill_core::surface::{contact::VCarveDepthField, residual_finish::check_projected_operation};
        let p: openmill_core::OutlineVCarveParams = openmill_core::decode_params(&op.params)?;
        let sp = p.surface_projection.filter(|sp| sp.enabled)
            .ok_or_else(|| anyhow::anyhow!("No surface projection"))?;
        let bit = openmill_core::geometry2d::medial::VBit::from_tool(tool)?;
        let region = vectors.vcarve_region(&p.vector_ids, bit, p.tolerance)?;
        let depth = p.flat_bottom.as_ref().map_or(p.max_depth, |f| f.depth_mm);
        let field = VCarveDepthField::new(&region, bit.included_angle_deg, Some(depth))?;
        let used: Vec<_> = tools.iter()
            .filter(|t| self.paths.iter().any(|p| p.tool_id == t.id)).cloned().collect();
        check_projected_operation(model, &field, &self.paths, &used, sp.residual_warning_mm)
    }
}

fn run_worker(
    tx: Sender<GenMsg>,
    cancel: Arc<AtomicBool>,
    ops: Vec<(usize, Operation)>,
    tools: Vec<Tool>,
    machine: MachineConfig,
    model: Option<WorkpieceModel>,
    imported_model: bool,
    stock_err: Option<String>,
    assets: openmill_core::AssetStore,
    vectors: openmill_core::geometry2d::VectorDocument,
    relief: openmill_core::ReliefDocument,
    mut history: ResidualHistory,
) {
    let last_projection = ops.iter().rev().find(|(_, op)| projects_outline(op)).map(|(i, _)| *i);
    for (idx, op) in &ops {
        let idx = *idx;
        if cancel.load(Ordering::Relaxed) {
            let _ = tx.send(GenMsg::Done { cancelled: true });
            return;
        }

        let Some(tool) = tools.iter().find(|t| t.id == op.tool_id) else {
            history.missing = true;
            let _ = tx.send(GenMsg::Skipped {
                op_idx: idx,
                op_name: op.name.clone(),
                reason: format!("tool T{} not found", op.tool_id),
            });
            continue;
        };

        let _ = tx.send(GenMsg::Started {
            op_idx: idx,
            op_name: op.name.clone(),
        });

        let result = openmill_core::toolpath::cancellation::with_cancel_flag(cancel.clone(), || -> anyhow::Result<_> {
            if let Some(err) = stock_err.as_deref() {
                anyhow::bail!("{err}");
            }
            let model = model.as_ref().ok_or_else(|| {
                anyhow::anyhow!("Import a 3D model or set a rectangular blank for planar machining.")
            })?;
            if !imported_model {
                match op.strategy.as_str() {
                    "2D Profile"
                    | "2D Pocket"
                    | "5-Axis Drilling"
                    | "Tapping"
                    | "Thread Milling"
                    | "Texture"
                    | "Fluting"
                    | "Chamfer 2D"
                    | "Quick Engrave"
                    | "V-Carve Inlay"
                    | "Profile Inlay"
                    | "Prism Carving"
                    | "Moulding"
                    | "Diamond Drag"
                    | "Laser Cut / Engrave" => {}
                    "Relief Roughing" | "Relief Finishing" => {
                        anyhow::ensure!(
                            !relief.components.is_empty(),
                            "Relief machining requires either Relief 3D components or an imported 3D model."
                        );
                    }
                    "Outline V-Carve" => validate_blank_outline(op, model, tool, &vectors)?,
                    "Projected V-Carve" | "Photo V-Carve" | "Sketch Carve" => validate_blank_bitmap(op)?,
                    _ => anyhow::bail!("This strategy requires a 3D model."),
                }
            }
            let mut paths = dispatch_in_sequence(
                op, model, tool, &machine, &assets, &vectors, &tools, &relief, &history,
            )?;
            anyhow::ensure!(paths.iter().any(|path| path.points.len() > 1), "No cutting paths were generated.");
            if !imported_model {
                let bottom = f64::from(model.stock_aabb().mins.z);
                anyhow::ensure!(
                    paths.iter().flat_map(|path| &path.points).all(|point| point.position.z >= bottom - 1e-6),
                    BitmapError::Below
                );
                if matches!(op.strategy.as_str(), "Projected V-Carve" | "Photo V-Carve" | "Sketch Carve") {
                    check_bitmap_bounds(&paths, model, tool)?;
                }
            }
            if last_projection.is_some_and(|last| idx <= last) {
                use openmill_core::surface::residual_finish::ProjectionResidual;
                let prior_missing = history.missing;
                // Include both tools and all final moves after clipping,
                // direction reversal, lead generation and repeats.
                history.record(op, &paths);
                if projects_outline(op) {
                    paths[0].projection_residual = Some(if prior_missing {
                        ProjectionResidual::PreviousUnavailable
                    } else if history.missing {
                        ProjectionResidual::Unavailable
                    } else {
                        history.assess(op, model, tool, &tools, &vectors).unwrap_or_else(|e| {
                            eprintln!("Projected outline residual check unavailable: {e:#}");
                            ProjectionResidual::Unavailable
                        })
                    });
                    if op.params["surface_projection"]["finish"].is_object() {
                        openmill_core::surface::outline_finish::require_covered(
                            paths[0].projection_residual.unwrap_or(ProjectionResidual::Unavailable),
                        )?;
                    }
                }
            }
            Ok(paths)
        });
        if cancel.load(Ordering::Relaxed) {
            let _ = tx.send(GenMsg::Done { cancelled: true });
            return;
        }
        match result {
            Ok(paths) => {
                let _ = tx.send(GenMsg::Finished { op_idx: idx, paths });
            }
            Err(e) => {
                history.missing = true;
                let _ = tx.send(GenMsg::Failed {
                    op_idx: idx,
                    op_name: op.name.clone(),
                    error: e,
                });
            }
        }
    }

    let _ = tx.send(GenMsg::Done { cancelled: false });
}

// ── Strategy dispatch ───────────────────────────────────────────────────────

/// Run the strategy named by `op.strategy` against the given model + tool.
/// Single source of truth for strategy → params decoding so the foreground
/// "Generate" button and the background worker stay in sync.
#[cfg(test)]
pub fn dispatch(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    machine: &MachineConfig,
) -> anyhow::Result<Vec<Toolpath>> {
    dispatch_with_assets(op, model, tool, machine, &Default::default())
}

#[cfg(test)]
pub fn dispatch_with_assets(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    machine: &MachineConfig,
    assets: &openmill_core::AssetStore,
) -> anyhow::Result<Vec<Toolpath>> {
    dispatch_with_document(
        op,
        model,
        tool,
        machine,
        assets,
        &Default::default(),
        std::slice::from_ref(tool),
    )
}

#[cfg(test)]
pub fn dispatch_with_document(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    machine: &MachineConfig,
    assets: &openmill_core::AssetStore,
    vectors: &openmill_core::geometry2d::VectorDocument,
    tools: &[Tool],
) -> anyhow::Result<Vec<Toolpath>> {
    dispatch_with_relief(
        op,
        model,
        tool,
        machine,
        assets,
        vectors,
        tools,
        &Default::default(),
    )
}

#[cfg(test)]
pub fn dispatch_with_relief(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    machine: &MachineConfig,
    assets: &openmill_core::AssetStore,
    vectors: &openmill_core::geometry2d::VectorDocument,
    tools: &[Tool],
    relief: &openmill_core::ReliefDocument,
) -> anyhow::Result<Vec<Toolpath>> {
    dispatch_in_sequence(op, model, tool, machine, assets, vectors, tools, relief, &ResidualHistory::default())
}

fn dispatch_in_sequence(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    machine: &MachineConfig,
    assets: &openmill_core::AssetStore,
    vectors: &openmill_core::geometry2d::VectorDocument,
    tools: &[Tool],
    relief: &openmill_core::ReliefDocument,
    history: &ResidualHistory,
) -> anyhow::Result<Vec<Toolpath>> {
    validate_operation(op)?;
    model.validate_stock()?;
    tool.shape.validate_profile()?;
    let common: openmill_core::CommonStrategyParams = openmill_core::decode_params(&op.params)?;
    common.validate()?;
    if projects_outline(op) && op.params["surface_projection"]["finish"].is_object() {
        anyhow::ensure!(!history.missing && op.gcode_command.trim().is_empty()
            && !common.z_range.is_active() && !common.spring_pass.enabled
            && common.direction != openmill_core::CutDirection::Conventional,
            openmill_core::surface::outline_finish::FinishError::History);
    }
    if matches!(op.strategy.as_str(), "Tapping" | "Thread Milling") {
        anyhow::ensure!(
            !op.leads.is_active()
                && !common.z_range.is_active()
                && !common.spring_pass.enabled
                && common.direction != openmill_core::CutDirection::Conventional,
            "{} uses dedicated approaches and exits. Set the thread direction and depth in the strategy and disable common leads, Z limits, reverse direction and spring passes",
            op.strategy
        );
        return dispatch_strategy(op, model, tool, machine, assets, vectors, tools, relief, &history.paths);
    }
    let mut paths = dispatch_strategy(op, model, tool, machine, assets, vectors, tools, relief, &history.paths)?;

    // Cross-strategy transforms: read the shared subset of fields from
    // the op's params JSON (anything the strategy didn't define just
    // takes the default), then apply uniformly to every emitted path.
    // Order matters — direction first (reverses cutting blocks), then
    // Z-range filtering, then leads (so the lead-in/out anchors are
    // already on the final, range-clipped passes).
    for tp in &mut paths {
        if tp.tool_id == op.tool_id && tp.process.is_none()
            && tp.operation != openmill_core::OperationType::Drilling
        {
            *tp = tp.with_op_feeds(op.feed_rate, operation_plunge_feed(op));
        }
        openmill_core::apply_common_with_stock(tp, &common, &model.stock_aabb(), 5.)?;
    }

    if op.leads.is_active() {
        apply_operation_leads(op, model, tool, vectors, &mut paths)?;
    }
    Ok(paths)
}

fn apply_operation_leads(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    vectors: &openmill_core::geometry2d::VectorDocument,
    paths: &mut [Toolpath],
) -> anyhow::Result<()> {
    let stock_xy = op.leads.limit_to_stock_xy.then(|| {
        let b = model.stock_aabb();
        ([b.mins.x as f64, b.mins.y as f64], [b.maxs.x as f64, b.maxs.y as f64])
    });
    let cutter_radius_mm = if op.leads.check_cutter_radius {
        tool.shape.diameter() * 0.5
    } else {
        0.0
    };
    let region_ids: Vec<String> = op
        .params
        .get("boundary_vector_ids")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let allowed_region = if op.leads.limit_to_stock_xy && !region_ids.is_empty() {
        Some(vectors.region(&region_ids)?)
    } else {
        None
    };
    let contact = openmill_core::LeadContactBounds {
        stock_xy,
        cutter_radius_mm,
        allowed_region: allowed_region.as_ref(),
    };
    for path in paths {
        openmill_core::apply_leads_with_contact_bounds(path, &op.leads, &contact)?;
    }
    Ok(())
}

pub(crate) fn quick_engrave_source(
    vectors: &openmill_core::geometry2d::VectorDocument,
    ids: &[String],
    pattern: openmill_core::QuickEngravePattern,
) -> anyhow::Result<openmill_core::Profile2DSource> {
    use openmill_core::{Profile2DSource, QuickEngravePattern};
    Ok(match pattern {
        QuickEngravePattern::Fill | QuickEngravePattern::CrossHatch => {
            Profile2DSource::Region(vectors.region(ids)?)
        }
        QuickEngravePattern::Outline => Profile2DSource::Paths(vectors.profile_paths(ids)?),
    })
}

fn dispatch_strategy(
    op: &Operation,
    model: &WorkpieceModel,
    tool: &Tool,
    machine: &MachineConfig,
    assets: &openmill_core::AssetStore,
    vectors: &openmill_core::geometry2d::VectorDocument,
    tools: &[Tool],
    relief: &openmill_core::ReliefDocument,
    prior: &[Toolpath],
) -> anyhow::Result<Vec<Toolpath>> {
    let params = inject_stock_to_leave(&op.params, op.stock_to_leave);
    match op.strategy.as_str() {
        "2D Profile" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "2D Profile has built-in ramping and entries; disable common leads"
            );
            let p: openmill_core::Profile2DParams = openmill_core::decode_params(&params)?;
            let source = match p.side {
                openmill_core::ProfileSide::OnLine => {
                    openmill_core::Profile2DSource::Paths(vectors.profile_paths(&p.vector_ids)?)
                }
                openmill_core::ProfileSide::Outside | openmill_core::ProfileSide::Inside => {
                    openmill_core::Profile2DSource::Region(vectors.region(&p.vector_ids)?)
                }
            };
            openmill_core::Profile2D { source }.generate(model, tool, machine, &p)
        }
        "2D Pocket" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "2D Pocket has built-in entries; disable common leads"
            );
            let p: openmill_core::Pocket2DParams = openmill_core::decode_params(&params)?;
            let region = vectors.region(&p.vector_ids)?;
            openmill_core::Pocket2D { region }.generate(model, tool, machine, &p)
        }
        "Outline V-Carve" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Outline V-Carve has dedicated entries; disable common leads"
            );
            let p: openmill_core::OutlineVCarveParams = openmill_core::decode_params(&params)?;
            let bit = openmill_core::geometry2d::medial::VBit::from_tool(tool)?;
            let region = vectors.vcarve_region(&p.vector_ids, bit, p.tolerance)?;
            let clearing = p
                .flat_bottom
                .as_ref()
                .and_then(|f| f.clearing.as_ref())
                .and_then(|c| tools.iter().find(|t| t.id == c.tool_id));
            openmill_core::OutlineVCarve { region }
                .generate_with_history(model, tool, clearing, machine, &p, prior, tools)
        }
        "Relief Roughing" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Relief Roughing manages axial entries/retracts; disable common leads"
            );
            let p: openmill_core::ReliefRoughingParams = openmill_core::decode_params(&params)?;
            let boundary = (!p.boundary_vector_ids.is_empty())
                .then(|| vectors.region(&p.boundary_vector_ids))
                .transpose()?;
            let heightfield = if !relief.components.is_empty() {
                relief.bake(vectors, assets)?
            } else {
                openmill_core::Heightfield::from_model_top(
                    model,
                    p.sample_step_mm.clamp(0.1, 2.0),
                )?
            };
            openmill_core::ReliefRoughing {
                heightfield,
                boundary,
            }
            .generate(model, tool, machine, &p)
        }
        "Relief Finishing" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Relief Finishing manages axial entries/retracts; disable common leads"
            );
            let p: openmill_core::ReliefFinishingParams = openmill_core::decode_params(&params)?;
            let boundary = (!p.boundary_vector_ids.is_empty())
                .then(|| vectors.region(&p.boundary_vector_ids))
                .transpose()?;
            let heightfield = if !relief.components.is_empty() {
                relief.bake(vectors, assets)?
            } else {
                openmill_core::Heightfield::from_model_top(
                    model,
                    p.sample_step_mm.clamp(0.1, 2.0),
                )?
            };
            let previous_tool = p
                .rest_previous_tool_id
                .and_then(|id| tools.iter().find(|t| t.id == id).cloned());
            openmill_core::ReliefFinishing {
                heightfield,
                boundary,
                previous_tool,
            }
            .generate(model, tool, machine, &p)
        }
        "Texture" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Texture manages smooth sinusoidal entries; disable common leads"
            );
            let p: openmill_core::TextureParams = openmill_core::decode_params(&params)?;
            let boundary = (!p.vector_ids.is_empty())
                .then(|| vectors.region(&p.vector_ids))
                .transpose()?;
            openmill_core::TextureToolpath { boundary }.generate(model, tool, machine, &p)
        }
        "Fluting" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Fluting has ramped path entry/exit; disable common leads"
            );
            let p: openmill_core::FlutingParams = openmill_core::decode_params(&params)?;
            let paths = vectors.profile_paths(&p.vector_ids)?;
            openmill_core::Fluting { paths }.generate(model, tool, machine, &p)
        }
        "Chamfer 2D" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Chamfer 2D uses dedicated contour entries; disable common leads"
            );
            let p: openmill_core::Chamfer2DParams = openmill_core::decode_params(&params)?;
            let source = match p.side {
                openmill_core::ProfileSide::OnLine => {
                    openmill_core::Profile2DSource::Paths(vectors.profile_paths(&p.vector_ids)?)
                }
                openmill_core::ProfileSide::Outside | openmill_core::ProfileSide::Inside => {
                    openmill_core::Profile2DSource::Region(vectors.region(&p.vector_ids)?)
                }
            };
            openmill_core::Chamfer2D { source }.generate(model, tool, machine, &p)
        }
        "Quick Engrave" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Quick Engrave uses dedicated contour/hatch entries; disable common leads"
            );
            let p: openmill_core::QuickEngraveParams = openmill_core::decode_params(&params)?;
            let source = quick_engrave_source(vectors, &p.vector_ids, p.pattern)?;
            openmill_core::QuickEngrave { source }.generate(model, tool, machine, &p)
        }
        "Profile Inlay" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Profile Inlay uses dedicated socket/plug entries; disable common leads"
            );
            let p: openmill_core::ProfileInlayParams = openmill_core::decode_params(&params)?;
            let region = vectors.region(&p.vector_ids)?;
            openmill_core::ProfileInlay { region }.generate(model, tool, machine, &p)
        }
        "V-Carve Inlay" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "V-Carve Inlay has dedicated entries; disable common leads"
            );
            let p: openmill_core::VCarveInlayParams = openmill_core::decode_params(&params)?;
            let region = vectors.region(&p.vector_ids)?;
            let clearing = p
                .clearing
                .as_ref()
                .and_then(|c| tools.iter().find(|t| t.id == c.tool_id));
            openmill_core::VCarveInlay { region }
                .generate_with_clearing_tool(model, tool, clearing, machine, &p)
        }
        "Prism Carving" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Prism Carving manages axial contour passes; disable common leads"
            );
            let p: openmill_core::PrismCarvingParams = openmill_core::decode_params(&params)?;
            let region = vectors.region(&p.vector_ids)?;
            openmill_core::PrismCarving { region }.generate(model, tool, machine, &p)
        }
        "Moulding" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Moulding manages drive-rail entries/retracts; disable common leads"
            );
            let p: openmill_core::MouldingParams = openmill_core::decode_params(&params)?;
            let rails = vectors.profile_paths(&p.vector_ids)?;
            openmill_core::Moulding { rails }.generate(model, tool, machine, &p)
        }
        "Photo V-Carve" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Photo V-Carve manages raster scanline entries; disable common leads"
            );
            let mut p: openmill_core::PhotoVCarveParams = openmill_core::decode_params(&params)?;
            if let Some(id) = p.image_asset_id.as_deref() {
                p.image = Some(assets.get(id)?.as_ref().clone());
            }
            openmill_core::PhotoVCarve.generate(model, tool, machine, &p)
        }
        "Sketch Carve" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Sketch Carve manages stroke entries/retracts; disable common leads"
            );
            let mut p: openmill_core::SketchCarveParams = openmill_core::decode_params(&params)?;
            if let Some(id) = p.image_asset_id.as_deref() {
                p.image = Some(assets.get(id)?.as_ref().clone());
            }
            openmill_core::SketchCarve { image: None }.generate(model, tool, machine, &p)
        }
        "Diamond Drag" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Diamond Drag manages spring preload entries; disable common leads"
            );
            let p: openmill_core::DiamondDragParams = openmill_core::decode_params(&params)?;
            let paths = vectors.profile_paths(&p.vector_ids)?;
            openmill_core::DiamondDragEngrave { paths }.generate(model, tool, machine, &p)
        }
        "Laser Cut / Engrave" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Laser Cut / Engrave uses dedicated kerf/overscan entry moves; disable common leads"
            );
            let p: openmill_core::LaserProcessParams = openmill_core::decode_params(&params)?;
            if let openmill_core::LaserMode::RasterImage {
                origin,
                width_mm,
                height_mm,
                threshold,
            } = p.mode
            {
                let id = p
                    .image_asset_id
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("Laser RasterImage mode requires a loaded bitmap asset"))?;
                let img = assets.get(id)?;
                let tp = openmill_core::LaserStrategy::generate_raster_image(
                    img.as_ref(),
                    tool,
                    &p,
                    origin,
                    width_mm,
                    height_mm,
                    threshold,
                )?;
                return Ok(vec![tp]);
            }
            let source = match p.mode {
                openmill_core::LaserMode::FillHatch { .. } => {
                    openmill_core::Profile2DSource::Region(vectors.region(&p.vector_ids)?)
                }
                openmill_core::LaserMode::Cut if p.kerf_mm > 1e-6 => {
                    openmill_core::Profile2DSource::Region(vectors.region(&p.vector_ids)?)
                }
                _ => openmill_core::Profile2DSource::Paths(vectors.profile_paths(&p.vector_ids)?),
            };
            openmill_core::LaserStrategy { source }.generate(model, tool, machine, &p)
        }
        "Projected V-Carve" => {
            anyhow::ensure!(
                !op.leads.is_active(),
                "Projected V-Carve has dedicated safe entries; disable common leads"
            );
            let mut p: openmill_core::ProjectedVCarveParams =
                openmill_core::decode_params(&params)?;
            if let Some(id) = params.get("image_asset_id").and_then(|id| id.as_str()) {
                p.image = Some(assets.get(id)?.as_ref().clone());
            }
            openmill_core::ProjectedVCarve.generate(model, tool, machine, &p)
        }
        "3+2 Indexed" => {
            let p: ThreePlusTwoParams = openmill_core::decode_params(&params)?;
            ThreePlusTwo.generate(model, tool, machine, &p)
        }
        "4+1 Indexed" => {
            let p: FourPlusOneParams = openmill_core::decode_params(&params)?;
            FourPlusOne.generate(model, tool, machine, &p)
        }
        "Adaptive Clearing" => {
            let p: AdaptiveClearingParams = openmill_core::decode_params(&params)?;
            AdaptiveClearing.generate(model, tool, machine, &p)
        }
        "Surface Normal 5-Axis" => {
            let p: SurfaceNormal5AxisParams = openmill_core::decode_params(&params)?;
            SurfaceNormal5Axis.generate(model, tool, machine, &p)
        }
        "Contour Parallel" => {
            let p: ContourParallelParams = openmill_core::decode_params(&params)?;
            ContourParallel.generate(model, tool, machine, &p)
        }
        "Swarf 5-Axis" => {
            let p: Swarf5AxisParams = openmill_core::decode_params(&params)?;
            Swarf5Axis.generate(model, tool, machine, &p)
        }
        "Geodesic Parallel" => {
            let p: GeodesicParams = openmill_core::decode_params(&params)?;
            GeodesicParallel.generate(model, tool, machine, &p)
        }
        "5-Axis Pencil Tracing" => {
            let p: PencilParams = openmill_core::decode_params(&params)?;
            PencilTracing.generate(model, tool, machine, &p)
        }
        "5-Axis Drilling" => {
            anyhow::ensure!(!op.leads.is_active(), "Drilling cycles have dedicated entries and retracts");
            let mut p: DrillingParams = openmill_core::decode_params(&params)?;
            let feed = operation_plunge_feed(op);
            if feed > 0. {
                p.feed_rate = feed;
            }
            Drilling5Axis.generate(model, tool, machine, &p)
        }
        "Tapping" => {
            let mut p: TappingParams = openmill_core::decode_params(&params)?;
            if p.spindle_rpm == 0. {
                p.spindle_rpm = op.spindle_speed;
            }
            let mut paths = Tapping.generate(model, tool, machine, &p)?;
            for path in &mut paths {
                path.process = Some(openmill_core::ToolpathProcess {
                    spindle_speed: p.spindle_rpm.round(),
                    coolant: op.coolant,
                });
            }
            Ok(paths)
        }
        "Thread Milling" => {
            let mut p: ThreadMillingParams = openmill_core::decode_params(&params)?;
            if op.feed_rate > 0. {
                p.feed_rate = op.feed_rate;
            }
            ThreadMilling.generate(model, tool, machine, &p)
        }
        "Pocket Clearing" => {
            let p: PocketClearingParams = openmill_core::decode_params(&params)?;
            PocketClearing.generate(model, tool, machine, &p)
        }
        "Simultaneous 4-Axis" => {
            let p: Simultaneous4AxisParams = openmill_core::decode_params(&params)?;
            Simultaneous4Axis.generate(model, tool, machine, &p)
        }
        "Simultaneous 5-Axis Roughing" => {
            let p: MultiAxisRoughingParams = openmill_core::decode_params(&params)?;
            MultiAxisRoughing.generate(model, tool, machine, &p)
        }
        other => anyhow::bail!("strategy \"{other}\" is not implemented"),
    }
}

/// Inject the op-level `stock_to_leave` into a strategy params blob.
/// Mirrors the implementation in `app.rs` so the worker and the foreground
/// path treat the field identically.
fn inject_stock_to_leave(params: &serde_json::Value, value: f64) -> serde_json::Value {
    let mut out = params.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.insert("stock_to_leave".into(), serde_json::Value::from(value));
    }
    out
}

/// Show the feeds actually used by with_op_feeds, including old presets.
pub(crate) fn engraving_feeds(op: &Operation, feed: f64, plunge: f64) -> (f64, f64) {
    let entry = operation_plunge_feed(op);
    (
        if op.feed_rate > 0. { op.feed_rate } else { feed },
        if entry > 0. { entry } else { plunge },
    )
}

pub(crate) fn set_engraving_feeds(op: &mut Operation, feed: &mut f64, plunge: &mut f64, values: (f64, f64)) {
    // Materialize the pair so the preset cannot override a manual edit.
    (*feed, *plunge) = values;
    op.feed_rate = 0.;
    op.plunge_rate = 0.;
}

fn operation_plunge_feed(op: &Operation) -> f64 {
    if op.plunge_rate > 0. {
        op.plunge_rate
    } else {
        op.feed_rate * 0.5
    }
}

fn validate_operation(op: &Operation) -> anyhow::Result<()> {
    for (name, value) in [
        ("cutting feed", op.feed_rate),
        ("plunge feed", op.plunge_rate),
        ("spindle speed", op.spindle_speed),
        ("stock to leave", op.stock_to_leave),
    ] {
        anyhow::ensure!(
            value.is_finite() && value >= 0.,
            "{name} must be finite and non-negative"
        );
    }
    anyhow::ensure!(
        op.params.is_object(),
        "Strategy parameters must be an object"
    );
    // Reject loop increments that could hang legacy strategy generators.
    for key in [
        "step_down",
        "step_over",
        "step_over_axial",
        "angular_resolution_deg",
        "tolerance",
        "thread_pitch",
        "c_step_deg",
    ] {
        if let Some(value) = op.params.get(key) {
            let number = value
                .as_f64()
                .ok_or_else(|| anyhow::anyhow!("{key} must be a number"))?;
            anyhow::ensure!(
                number.is_finite() && number > 0.,
                "{key} must be finite and positive"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmill_core::{ProjectedVCarveParams, RasterImage, ToolShape};
    fn setup() -> (Job, WorkpieceModel) {
        let data = include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl");
        let model = openmill_core::import_stl_reader(&mut std::io::Cursor::new(data)).unwrap();
        let mut job = Job::default();
        job.tools[0].shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        let params = ProjectedVCarveParams {
            image: Some(RasterImage {
                width: 2,
                height: 2,
                pixels: vec![0; 4],
            }),
            width_mm: 2.,
            origin_x: 1.,
            origin_y: 1.,
            max_depth: 0.3,
            ..Default::default()
        };
        job.operations.push(serde_json::from_value(serde_json::json!({"name":"image engraving","tool_id":1,"strategy":"Projected V-Carve","params":params,"spindle_speed":12000.,"enabled":true})).unwrap());
        (job, model)
    }
    #[test]
    fn lead_bounds_are_optional_and_use_the_project_stock() {
        let (mut job, model) = setup();
        let op = &mut job.operations[0];
        op.leads.kind = openmill_core::LeadKind::Ramp;
        op.leads.length_mm = 2.;
        let b = model.stock_aabb();
        let mut path = Toolpath::new(1, openmill_core::OperationType::Roughing, "lead");
        for (x,z) in [(1.,5.), (1.,0.), (3.,0.), (3.,5.)] {
            let mut p = openmill_core::ToolpathPoint::rapid(nalgebra::Point3::new(
                b.mins.x as f64 + x, b.center().y as f64, z));
            if z == 0. {
                p.move_type = openmill_core::MoveType::Linear;
                p.feed_rate = 100.;
            }
            path.points.push(p);
        }
        let tool = job.tools[0].clone();
        let vectors = job.vectors.clone();
        apply_operation_leads(op, &model, &tool, &vectors, &mut [path.clone()]).unwrap();
        op.leads.limit_to_stock_xy = true;
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("leads.omp");
        crate::bundle::save_bundle(&file, &job, None).unwrap();
        let mut restored = crate::bundle::load_bundle(&file).unwrap().job;
        let op = &mut restored.operations[0];
        let err = apply_operation_leads(op, &model, &tool, &vectors, &mut [path.clone()]).unwrap_err();
        assert!(err.to_string().contains("allowed XY contact area"));
        op.leads.length_mm = 0.5;
        apply_operation_leads(op, &model, &tool, &vectors, &mut [path]).unwrap();
    }

    #[test]
    fn dispatches_laser_raster_image_mode_with_embedded_asset() {
        let (mut job, model) = setup();
        let img_id = job
            .assets
            .insert(openmill_core::RasterImage {
                width: 4,
                height: 2,
                pixels: vec![0, 255, 0, 255, 255, 0, 255, 0],
            })
            .unwrap();
        let params = openmill_core::LaserProcessParams {
            mode: openmill_core::LaserMode::RasterImage {
                origin: [0.0, 0.0],
                width_mm: 20.0,
                height_mm: 10.0,
                threshold: 128,
            },
            image_asset_id: Some(img_id),
            overscan_mm: 2.0,
            ..Default::default()
        };
        let op: Operation = serde_json::from_value(serde_json::json!({
            "name": "Laser Raster",
            "tool_id": job.tools[0].id,
            "strategy": "Laser Cut / Engrave",
            "params": params,
            "spindle_speed": 0.0,
            "enabled": true
        }))
        .unwrap();
        let paths = dispatch_strategy(
            &op,
            &model,
            &job.tools[0],
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
            &[],
        )
        .unwrap();
        assert_eq!(paths.len(), 1);
        assert!(paths[0].laser.is_some());
        assert!(paths[0].machining_passes().is_some_and(|p| !p.is_empty()));
    }

    #[test]
    fn dispatch_and_worker_generate_embedded_image() {
        let (job, model) = setup();
        let paths = dispatch(&job.operations[0], &model, &job.tools[0], &job.machine).unwrap();
        assert!(!paths.is_empty());
        let (tx, rx) = channel();
        run_worker(
            tx,
            Arc::new(AtomicBool::new(false)),
            job.operations.into_iter().enumerate().collect(),
            job.tools,
            job.machine,
            Some(model),
            true,
            None,
            job.assets,
            job.vectors,
            job.relief,
            ResidualHistory::default(),
        );
        let messages: Vec<_> = rx.try_iter().collect();
        assert!(messages
            .iter()
            .any(|m| matches!(m,GenMsg::Finished {paths,..} if !paths.is_empty())));
        assert!(matches!(
            messages.last().unwrap(),
            GenMsg::Done { cancelled: false }
        ));
    }
    #[test]
    fn selected_projection_needs_cached_predecessors_and_rechecks_posted_cuts() {
        use openmill_core::surface::residual_finish::ProjectionResidual;
        use openmill_core::{MoveType, ToolpathPoint, OperationType};
        use nalgebra::{Point3, Vector3};
        let (mut job,mut model) = setup();
        model.stock = openmill_core::StockShape::ImportedModel;
        let id = job.vectors.add("slot", vec![
            openmill_core::geometry2d::Path2::rectangle(2.,9.,6.,2.).unwrap()
        ]);
        let op = &mut job.operations[0];
        op.strategy = "Outline V-Carve".into();
        op.params = serde_json::json!({
            "vector_ids":[id], "reference_z":5., "step_down":1., "max_depth":1.1,
            "surface_projection":{"enabled":true, "lift_margin_mm":0.2}
        });
        let mut prior = op.clone();
        prior.id = "prior".into();
        prior.tool_id = 12;
        job.operations.insert(0,prior);
        job.tools.push(Tool::flat_end(12,"test",8.,10.));
        let mut path = Toolpath::new(12, OperationType::Contour, "earlier cut");
        let safe = Point3::new(5.,10.,10.);
        path.points = vec![ToolpathPoint::rapid(safe), ToolpathPoint {
            position: Point3::new(5.,10.,4.), orientation: Vector3::z_axis(), feed_rate: 100.,
            move_type: MoveType::Linear,
        }, ToolpathPoint::retract(safe)];
        let run = |job: &Job, cached: &[Vec<Toolpath>]| {
            let mut task = GenerationTask::spawn_with_cached(job, Some(&model), Some(1), cached);
            task.handle.take().unwrap().join().unwrap();
            task.poll().into_iter().find_map(|msg| match msg {
                GenMsg::Finished {paths,..} => paths[0].projection_residual,
                GenMsg::Failed {error,..} => panic!("{error:#}"),
                _ => None,
            }).unwrap()
        };
        assert!(matches!(run(&job,&[]),ProjectionResidual::PreviousUnavailable));
        assert!(matches!(run(&job,&[vec![path.clone()]]),ProjectionResidual::Covered { .. }));
        job.operations[0].enabled = false;
        assert!(matches!(run(&job,&[vec![path.clone()]]),ProjectionResidual::Witness { .. }));
        // This flat plunge removes the entire design, but also gouges
        // its sloping edges. A coverage-only export check would pass it.
        let mut history = ResidualHistory::default();
        history.record(&job.operations[1], std::slice::from_ref(&path));
        let error = history.verify_posted(&job,&job.operations[1],&model,&[path],None).unwrap_err();
        assert!(error.to_string().contains("gouge"),"{error:#}");
    }

    #[test]
    fn outline_editor_matches_generated_feeds_after_preset_edit_and_reload() {
        use openmill_core::{MoveType, OutlineVCarveParams};
        let (mut job, model) = setup();
        let id = job.vectors.add("slot", vec![
            openmill_core::geometry2d::Path2::rectangle(1., 1., 2., 12.).unwrap()
        ]);
        let mut p = OutlineVCarveParams {
            vector_ids: vec![id],
            reference_z: 5.,
            ..Default::default()
        };
        let op = &mut job.operations[0];
        op.strategy = "Outline V-Carve".into();
        op.feed_rate = 350.;
        op.plunge_rate = 0.;
        assert_eq!(engraving_feeds(op, p.feed_rate, p.plunge_rate), (350., 175.));
        op.plunge_rate = 72.;
        assert_eq!(engraving_feeds(op, p.feed_rate, p.plunge_rate), (350., 72.));
        set_engraving_feeds(op, &mut p.feed_rate, &mut p.plunge_rate, (310., 72.));
        op.params = serde_json::to_value(&p).unwrap();
        let restored: Job = serde_json::from_slice(&job.state_snapshot().unwrap()).unwrap();
        let op = &restored.operations[0];
        let p: OutlineVCarveParams = openmill_core::decode_params(&op.params).unwrap();
        assert_eq!(engraving_feeds(op, p.feed_rate, p.plunge_rate), (310., 72.));
        let paths = dispatch_with_document(op, &model, &restored.tools[0], &restored.machine,
            &restored.assets, &restored.vectors, &restored.tools).unwrap();
        assert!(!paths.is_empty());
        for path in paths {
            for point in &path.points {
                match point.move_type {
                    MoveType::Linear => assert_eq!(point.feed_rate, 310.),
                    MoveType::LeadIn => assert_eq!(point.feed_rate, 72.),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn flat_floor_resolves_secondary_tool_without_overwriting_its_feeds_or_setup_sheet() {
        use openmill_core::{FlatBottomParams, FlatClearingParams, MoveType, OutlineVCarveParams};
        let (mut job, model) = setup();
        job.tools.truncate(1);
        job.tools.push(Tool::flat_end(8, "Floor cutter", 1.5, 10.));
        let id = job.vectors.add(
            "wide",
            vec![openmill_core::geometry2d::Path2::rectangle(1., 1., 8., 18.).unwrap()],
        );
        let op = &mut job.operations[0];
        op.strategy = "Outline V-Carve".into();
        op.feed_rate = 333.;
        op.plunge_rate = 77.;
        op.params = serde_json::to_value(OutlineVCarveParams {
            vector_ids: vec![id],
            reference_z: 5.,
            flat_bottom: Some(FlatBottomParams {
                depth_mm: 0.5,
                floor_tolerance_mm: 0.02,
                clearing: Some(FlatClearingParams {
                    tool_id: 8,
                    feed_rate: 600.,
                    plunge_rate: 150.,
                    spindle_speed: 8000.,
                    ..Default::default()
                }),
            }),
            ..Default::default()
        })
        .unwrap();
        let restored: Job = serde_json::from_slice(&job.state_snapshot().unwrap()).unwrap();
        let paths = dispatch_with_document(
            &restored.operations[0],
            &model,
            &restored.tools[0],
            &restored.machine,
            &restored.assets,
            &restored.vectors,
            &restored.tools,
        )
        .unwrap();
        assert!(paths.iter().any(|p| p.tool_id == 8));
        assert!(paths.iter().any(|p| p.tool_id == 1));
        for path in &paths {
            for point in &path.points {
                if point.move_type == MoveType::Linear {
                    assert_eq!(point.feed_rate, if path.tool_id == 8 { 600. } else { 333. });
                }
                if point.move_type == MoveType::LeadIn {
                    assert_eq!(point.feed_rate, if path.tool_id == 8 { 150. } else { 77. });
                }
            }
        }
        let sheet = crate::setup_sheet::render_html(&restored, &[paths], &Default::default());
        for text in ["T8 Floor cutter", "8000", "600 mm/min", "333 mm/min"] {
            assert!(sheet.contains(text), "Missing {text}");
        }
        job.tools.pop();
        assert!(dispatch_with_document(
            &job.operations[0],
            &model,
            &job.tools[0],
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools
        )
        .unwrap_err()
        .to_string()
        .contains("missing"));
    }
    #[test]
    fn invalid_new_parameters_fail_instead_of_resetting_defaults() {
        let (mut job, model) = setup();
        job.operations[0].params["feed_rate"] = serde_json::json!("bad");
        assert!(dispatch(&job.operations[0], &model, &job.tools[0], &job.machine).is_err());
    }
    #[test]
    fn legacy_strategies_reject_invalid_values_and_operation_stock_wins() {
        let (mut job, model) = setup();
        for strategy in [
            "3+2 Indexed",
            "4+1 Indexed",
            "Adaptive Clearing",
            "Contour Parallel",
            "Pocket Clearing",
        ] {
            job.operations[0].strategy = strategy.into();
            job.operations[0].params = serde_json::json!({"feed_rate":"bad"});
            assert!(
                dispatch(&job.operations[0], &model, &job.tools[0], &job.machine).is_err(),
                "{strategy}"
            );
            job.operations[0].params = serde_json::json!({"step_down":0.});
            assert!(
                dispatch(&job.operations[0], &model, &job.tools[0], &job.machine).is_err(),
                "{strategy}"
            );
        }
        assert_eq!(
            inject_stock_to_leave(&serde_json::json!({"stock_to_leave":9.}), 0.4)["stock_to_leave"],
            0.4
        );
    }
    #[test]
    fn operation_feeds_are_resolved_before_spring_scaling() {
        let (mut job, model) = setup();
        let op = &mut job.operations[0];
        op.feed_rate = 400.;
        op.plunge_rate = 50.;
        op.params["spring_pass"] = serde_json::json!({"enabled":true,"feed_fraction":0.5});
        let paths = dispatch(op, &model, &job.tools[0], &job.machine).unwrap();
        let feeds: Vec<_> = paths
            .iter()
            .flat_map(|p| &p.points)
            .filter(|p| p.move_type == openmill_core::MoveType::Linear)
            .map(|p| p.feed_rate)
            .collect();
        assert!(feeds.contains(&400.) && feeds.contains(&200.));
        let entries: Vec<_> = paths
            .iter()
            .flat_map(|p| &p.points)
            .filter(|p| p.move_type == openmill_core::MoveType::LeadIn)
            .map(|p| p.feed_rate)
            .collect();
        assert!(entries.contains(&50.) && entries.contains(&25.));
    }
    #[test]
    fn worker_snapshot_detects_changes() {
        let (mut job, model) = setup();
        let task = GenerationTask::spawn(&job, &model);
        assert!(task.matches_job(&job));
        job.operations[0].params["origin_x"] = serde_json::json!(20.);
        assert!(!task.matches_job(&job));
        task.request_cancel();
        task.join();
    }

    #[test]
    fn fixture_edits_keep_generation_current_but_change_saved_state() {
        let mut job = Job::default();
        let before = job.state_snapshot().unwrap();
        let task = GenerationTask::spawn_for(&job, None, None);
        job.fixtures.push(openmill_core::Fixture::new_box("Clamp", [1.; 3], [15., 0., 0.]));
        assert!(task.matches_job(&job));
        job.fixtures[0].position[0] = 0.;
        assert!(task.matches_job(&job));
        assert_ne!(before, job.state_snapshot().unwrap());
        job.machine.pivot_offset.x += 1.;
        assert!(!task.matches_job(&job));
    }
    #[test]
    fn worker_resolves_shared_image_sources_and_detects_reference_changes() {
        let (mut job, model) = setup();
        job.migrate_image_assets().unwrap();
        let paths = dispatch_with_assets(
            &job.operations[0],
            &model,
            &job.tools[0],
            &job.machine,
            &job.assets,
        )
        .unwrap();
        assert!(!paths.is_empty());
        let task = GenerationTask::spawn(&job, &model);
        assert!(task.matches_job(&job));
        let id = job
            .assets
            .insert(RasterImage {
                width: 2,
                height: 2,
                pixels: vec![255; 4],
            })
            .unwrap();
        job.operations[0].params["image_asset_id"] = serde_json::json!(id);
        assert!(!task.matches_job(&job));
        task.request_cancel();
        task.join();
    }
    #[test]
    fn worker_uses_vector_entities_and_rejects_results_after_node_edits() {
        let (mut job, model) = setup();
        let id = job.vectors.add(
            "rectangle",
            vec![openmill_core::geometry2d::Path2::rectangle(1., 1., 6., 2.).unwrap()],
        );
        job.operations[0].strategy = "Outline V-Carve".into();
        job.operations[0].params = serde_json::to_value(openmill_core::OutlineVCarveParams {
            vector_ids: vec![id],
            reference_z: 5.,
            ..Default::default()
        })
        .unwrap();
        let paths = dispatch_with_document(
            &job.operations[0],
            &model,
            &job.tools[0],
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
        )
        .unwrap();
        assert!(!paths.is_empty());
        let task = GenerationTask::spawn(&job, &model);
        assert!(task.matches_job(&job));
        job.vectors.entities[0].transform.0[4] += 1.;
        job.vectors.entities[0].revision += 1;
        assert!(!task.matches_job(&job));
        task.request_cancel();
        task.join();
    }

    #[test]
    fn bore_holds_the_same_feed_in_and_out_after_operation_overrides() {
        let (mut job, model) = setup();
        let op = &mut job.operations[0];
        op.strategy = "5-Axis Drilling".into();
        op.feed_rate = 350.;
        op.plunge_rate = 75.;
        op.params = serde_json::json!({
            "holes": [{"position": [1., 1., 2.], "axis": [0., 0., 1.], "depth": 1.25}],
            "cycle": "bore", "feed_rate": 100., "dwell": 0.
        });
        let paths = dispatch(op, &model, &job.tools[0], &job.machine).unwrap();
        let moves = paths[0].points.iter().filter(|point| point.move_type.is_cutting())
            .map(|point| (point.move_type, point.feed_rate)).collect::<Vec<_>>();
        assert_eq!(moves, [(openmill_core::MoveType::LeadIn, 75.), (openmill_core::MoveType::LeadOut, 75.)]);
    }

    #[test]
    fn tapping_uses_its_pitch_and_rpm_for_both_motions() {
        let (mut job, model) = setup();
        let op = &mut job.operations[0];
        op.strategy = "Tapping".into();
        op.feed_rate = 350.;
        op.plunge_rate = 75.;
        op.spindle_speed = 960.;
        op.params = serde_json::json!({
            "holes": [
                {"position": [1., 1., 2.], "axis": [0., 0., 1.], "depth": 1.25},
                {"position": [2., 2., 2.], "axis": [0., 0., 1.], "depth": 1.25}
            ],
            "thread_pitch": 1.25, "spindle_rpm": 0.
        });
        for (strategy_rpm, expected_rpm, feed) in [(0., 960, 1200.), (400.4, 400, 500.)] {
            op.params["spindle_rpm"] = serde_json::json!(strategy_rpm);
            let paths = dispatch(op, &model, &job.tools[0], &job.machine).unwrap();
            assert_eq!(paths.len(), 2);
            for path in paths {
                assert_eq!(path.tapping.unwrap().spindle_rpm, expected_rpm);
                assert_eq!(path.process.unwrap().spindle_speed, f64::from(expected_rpm));
                assert_eq!((path.points[1].move_type, path.points[1].feed_rate), (openmill_core::MoveType::LeadIn, feed));
                assert_eq!((path.points[2].move_type, path.points[2].feed_rate), (openmill_core::MoveType::LeadOut, feed));
                assert_eq!(path.points[2].position, path.points[0].position);
            }
        }
        op.params["z_range"] = serde_json::json!({"bottom_mm": 1.});
        assert!(dispatch(op, &model, &job.tools[0], &job.machine).unwrap_err().to_string().contains("dedicated approaches and exits"));
    }

    #[test]
    fn thread_milling_dispatch_respects_operation_feed_and_legacy_feature_axis() {
        let (mut job, model) = setup();
        job.tools[0].shape = ToolShape::ThreadMill {
            diameter: 4., pitch: 1.25, num_teeth: 1, flute_length: 12.,
        };
        let op = &mut job.operations[0];
        op.strategy = "Thread Milling".into();
        op.feed_rate = 270.;
        op.params = serde_json::json!({
            "holes": [{"position": [1., 1., 4.], "axis": [0., 0., -1.], "depth": 3.8}],
            "thread_diameter": 8., "pilot_diameter_mm": 6.8,
            "thread_pitch": 1.25, "thread_depth": 3.2, "feed_rate": 190.
        });
        let paths = dispatch(op, &model, &job.tools[0], &job.machine).unwrap();
        let path = &paths[0];
        assert_eq!(path.operation, openmill_core::OperationType::ThreadMilling);
        assert!(path.points.iter().all(|point| point.orientation == nalgebra::Vector3::z_axis()));
        assert!(path.points.iter().filter(|point| point.move_type == openmill_core::MoveType::Linear).all(|point| point.feed_rate == 270.));
        op.params.as_object_mut().unwrap().remove("pilot_diameter_mm");
        assert!(dispatch(op, &model, &job.tools[0], &job.machine).unwrap_err().to_string().contains("pilot diameter"));
    }

    #[test]
    fn blank_stock_worker_accepts_profile_and_pocket_and_checks_the_cut_depth() {
        let (mut job, _) = setup();
        job.stock = openmill_core::StockDef::FixedBox {
            width: 40.,
            depth: 40.,
            height: 4.,
        };
        job.tools[0] = Tool::flat_end(1, "2 mm end mill", 2., 10.);
        let id = job.vectors.add(
            "Drawing",
            vec![openmill_core::geometry2d::Path2::rectangle(-6., -6., 12., 12.).unwrap()],
        );
        let profile = &mut job.operations[0];
        profile.strategy = "2D Profile".into();
        profile.params = serde_json::json!({"vector_ids":[&id], "cut_depth_mm":2.});
        let mut pocket = profile.clone();
        pocket.id = openmill_core::job::new_entity_id();
        pocket.strategy = "2D Pocket".into();
        pocket.params = serde_json::json!({"vector_ids":[&id], "cut_depth_mm":1.});
        let mut too_deep = profile.clone();
        too_deep.id = openmill_core::job::new_entity_id();
        too_deep.params["cut_depth_mm"] = serde_json::json!(4.5);
        job.operations.extend([pocket, too_deep]);
        let task = GenerationTask::spawn_for(&job, None, None);
        let mut completed = Vec::new();
        let mut failed = Vec::new();
        loop {
            match task.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap() {
                GenMsg::Finished { op_idx, paths } => {
                    let bottom = paths.iter().flat_map(|path| &path.points)
                        .map(|point| point.position.z).fold(f64::INFINITY, f64::min);
                    completed.push((op_idx, bottom));
                }
                GenMsg::Failed { op_idx, error, .. } => failed.push((op_idx, error)),
                GenMsg::Done { cancelled: false } => break,
                GenMsg::Started { .. } => {}
                other => panic!("Unexpected worker response {other:?}"),
            }
        }
        task.join();
        assert_eq!(completed, [(0, -2.), (1, -1.)], "{failed:?}");
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, 2);
        assert!(failed[0].1.to_string().contains("below the bottom"));
    }

    #[test]
    fn dispatches_2d_profile_and_2d_pocket_with_stock_to_leave_and_rejects_common_leads() {
        let (mut job, model) = setup();
        let flat = Tool::flat_end(9, "3mm flat", 3.0, 12.0);
        job.tools.push(flat.clone());
        let closed_id = job.vectors.add(
            "pocket",
            vec![
                openmill_core::geometry2d::Path2::rectangle(0.0, 0.0, 20.0, 20.0).unwrap(),
                openmill_core::geometry2d::Path2::rectangle(8.0, 8.0, 4.0, 4.0).unwrap(),
            ],
        );
        let open_id = job.vectors.add(
            "slot",
            vec![openmill_core::geometry2d::Path2::polyline(vec![[0.0, 0.0], [10.0, 0.0]], false).unwrap()],
        );

        // 2D Profile Outside with op-level stock_to_leave
        job.operations[0].tool_id = 9;
        job.operations[0].strategy = "2D Profile".into();
        job.operations[0].stock_to_leave = 0.25;
        job.operations[0].params = serde_json::to_value(openmill_core::Profile2DParams {
            vector_ids: vec![closed_id.clone()],
            side: openmill_core::ProfileSide::Outside,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 1.0,
            ..Default::default()
        })
        .unwrap();
        let prof_paths = dispatch_with_document(
            &job.operations[0],
            &model,
            &flat,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
        )
        .unwrap();
        assert!(!prof_paths.is_empty());

        // 2D Profile On-Line with open path
        job.operations[0].params = serde_json::to_value(openmill_core::Profile2DParams {
            vector_ids: vec![open_id],
            side: openmill_core::ProfileSide::OnLine,
            start_z: 5.0,
            cut_depth_mm: 1.0,
            step_down_mm: 1.0,
            ..Default::default()
        })
        .unwrap();
        let open_paths = dispatch_with_document(
            &job.operations[0],
            &model,
            &flat,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
        )
        .unwrap();
        assert_eq!(open_paths.len(), 1);

        // 2D Pocket with island
        job.operations[0].strategy = "2D Pocket".into();
        job.operations[0].params = serde_json::to_value(openmill_core::Pocket2DParams {
            vector_ids: vec![closed_id],
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 1.0,
            ..Default::default()
        })
        .unwrap();
        let pocket_paths = dispatch_with_document(
            &job.operations[0],
            &model,
            &flat,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
        )
        .unwrap();
        assert!(!pocket_paths.is_empty());

        // Common leads must be rejected explicitly
        job.operations[0].leads.kind = openmill_core::LeadKind::Arc;
        assert!(dispatch_with_document(
            &job.operations[0],
            &model,
            &flat,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
        )
        .is_err());
    }

    #[test]
    fn dispatches_relief_fluting_and_vcarve_inlay_strategies() {
        let (mut job, model) = setup();
        let flat = Tool::flat_end(10, "4mm flat", 4.0, 15.0);
        let tbn = Tool::tapered_ball_nose(11, "R1 TBN", 1.0, 5.0, 20.0);
        let mut vbit = Tool::flat_end(12, "60deg V", 12.0, 20.0);
        vbit.shape = openmill_core::ToolShape::ChamferMill {
            diameter: 12.0,
            tip_diameter: 0.0,
            taper_angle: 60.0,
            flute_length: 20.0,
        };
        job.tools.extend([flat.clone(), tbn.clone(), vbit.clone()]);

        let dome_id = job.vectors.add(
            "dome_rect",
            vec![openmill_core::geometry2d::Path2::rectangle(2.0, 2.0, 8.0, 8.0).unwrap()],
        );
        let line_id = job.vectors.add(
            "flute_line",
            vec![openmill_core::geometry2d::Path2::polyline(vec![[1.0, 1.0], [9.0, 1.0]], false).unwrap()],
        );
        job.relief = openmill_core::ReliefDocument {
            width_mm: 12.0,
            height_mm: 12.0,
            origin: [0.0, 0.0],
            pixel_size_mm: 0.5,
            components: vec![openmill_core::ReliefComponent {
                id: "d1".into(),
                name: "Dome".into(),
                enabled: true,
                combine: openmill_core::CombineMode::Add,
                source: openmill_core::ReliefSource::VectorShape {
                    vector_ids: vec![dome_id.clone()],
                    profile: openmill_core::ReliefProfile::Dome { angle_deg: 60.0 },
                    height_mm: 3.0,
                    base_height_mm: 0.0,
                    smooth_radius_mm: 0.0,
                },
                tilt_fade: Default::default(),
                z_scale: 1.0,
            }],
        };

        job.operations[0].strategy = "Relief Roughing".into();
        job.operations[0].tool_id = 10;
        job.operations[0].params = serde_json::to_value(openmill_core::ReliefRoughingParams {
            step_over: 2.0,
            step_down: 1.5,
            stock_to_leave: 0.3,
            ..Default::default()
        })
        .unwrap();
        let rough = dispatch_with_relief(
            &job.operations[0],
            &model,
            &flat,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!rough.is_empty());

        job.operations[0].strategy = "Relief Finishing".into();
        job.operations[0].tool_id = 11;
        job.operations[0].params = serde_json::to_value(openmill_core::ReliefFinishingParams {
            step_over: 1.0,
            cross_hatch: false,
            sample_step_mm: 0.5,
            ..Default::default()
        })
        .unwrap();
        let finish = dispatch_with_relief(
            &job.operations[0],
            &model,
            &tbn,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!finish.is_empty());

        job.operations[0].strategy = "Fluting".into();
        job.operations[0].tool_id = 10;
        job.operations[0].params = serde_json::to_value(openmill_core::FlutingParams {
            vector_ids: vec![line_id],
            start_z: 10.0,
            flute_depth_mm: 2.0,
            step_down_mm: 1.0,
            ..Default::default()
        })
        .unwrap();
        let flute = dispatch_with_relief(
            &job.operations[0],
            &model,
            &flat,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!flute.is_empty());

        job.operations[0].strategy = "V-Carve Inlay".into();
        job.operations[0].tool_id = 12;
        job.operations[0].params = serde_json::to_value(openmill_core::VCarveInlayParams {
            vector_ids: vec![dome_id],
            part: openmill_core::InlayPart::FemaleSocket,
            start_z: 10.0,
            inlay_depth_mm: 2.0,
            glue_gap_mm: 0.5,
            ..Default::default()
        })
        .unwrap();
        let inlay = dispatch_with_relief(
            &job.operations[0],
            &model,
            &vbit,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!inlay.is_empty());
    }

    #[test]
    fn dispatches_laser_cut_score_and_hatch_fill() {
        let (mut job, model) = setup();
        let laser_tool = Tool::flat_end(15, "Diode Laser", 0.2, 10.0);
        job.tools.push(laser_tool.clone());
        let rect_id = job.vectors.add(
            "part",
            vec![openmill_core::geometry2d::Path2::rectangle(2.0, 2.0, 12.0, 8.0).unwrap()],
        );

        job.operations[0].strategy = "Laser Cut / Engrave".into();
        job.operations[0].tool_id = 15;
        job.operations[0].params = serde_json::to_value(openmill_core::LaserProcessParams {
            vector_ids: vec![rect_id],
            mode: openmill_core::LaserMode::FillHatch {
                line_spacing_mm: 1.0,
                angle_deg: 0.0,
            },
            power_percent: 65.0,
            max_s_value: 1000.0,
            overscan_mm: 2.0,
            ..Default::default()
        })
        .unwrap();

        let paths = dispatch_with_relief(
            &job.operations[0],
            &model,
            &laser_tool,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert_eq!(paths[0].operation, openmill_core::OperationType::Laser);
        assert_eq!(paths[0].laser.unwrap().s_value, 650.0);
    }

    #[test]
    fn dispatches_prism_moulding_and_photo_vcarve_strategies() {
        let (mut job, model) = setup();
        let mut vbit = Tool::flat_end(20, "90deg V", 12.0, 20.0);
        vbit.shape = openmill_core::ToolShape::ChamferMill {
            diameter: 12.0,
            tip_diameter: 0.0,
            taper_angle: 90.0,
            flute_length: 20.0,
        };
        let ball = Tool::ball_end(21, "4mm Ball", 4.0, 15.0);
        job.tools.extend([vbit.clone(), ball.clone()]);

        let rect_id = job.vectors.add(
            "prism_rect",
            vec![openmill_core::geometry2d::Path2::rectangle(10.0, 10.0, 10.0, 10.0).unwrap()],
        );
        let rail_id = job.vectors.add(
            "rail",
            vec![openmill_core::geometry2d::Path2::polyline(vec![[5.0, 5.0], [5.0, 25.0]], false).unwrap()],
        );
        let img_id = job
            .assets
            .insert(openmill_core::RasterImage {
                width: 4,
                height: 4,
                pixels: vec![128; 16],
            })
            .unwrap();

        job.operations[0].strategy = "Prism Carving".into();
        job.operations[0].tool_id = 20;
        job.operations[0].params = serde_json::to_value(openmill_core::PrismCarvingParams {
            vector_ids: vec![rect_id],
            start_z: 10.0,
            prism_depth_mm: 2.0,
            step_down_mm: 1.0,
            ..Default::default()
        })
        .unwrap();
        let p_paths = dispatch_with_relief(
            &job.operations[0],
            &model,
            &vbit,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!p_paths.is_empty());

        job.operations[0].strategy = "Moulding".into();
        job.operations[0].tool_id = 21;
        job.operations[0].params = serde_json::to_value(openmill_core::MouldingParams {
            vector_ids: vec![rail_id.clone()],
            ..Default::default()
        })
        .unwrap();
        let m_paths = dispatch_with_relief(
            &job.operations[0],
            &model,
            &ball,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!m_paths.is_empty());

        job.operations[0].strategy = "Photo V-Carve".into();
        job.operations[0].tool_id = 20;
        job.operations[0].params = serde_json::to_value(openmill_core::PhotoVCarveParams {
            image_asset_id: Some(img_id),
            width_mm: 20.0,
            height_mm: 20.0,
            line_spacing_mm: 2.0,
            sample_step_mm: 2.0,
            ..Default::default()
        })
        .unwrap();
        let ph_paths = dispatch_with_relief(
            &job.operations[0],
            &model,
            &vbit,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!ph_paths.is_empty());

        let drag_tool = Tool::diamond_drag(25, "Diamond Drag 120", 120.0, 0.1, 1.0);
        job.tools.push(drag_tool.clone());
        job.operations[0].strategy = "Diamond Drag".into();
        job.operations[0].tool_id = 25;
        job.operations[0].params = serde_json::to_value(openmill_core::DiamondDragParams {
            vector_ids: vec![rail_id],
            ..Default::default()
        })
        .unwrap();
        let drag_paths = dispatch_with_relief(
            &job.operations[0],
            &model,
            &drag_tool,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert_eq!(drag_paths[0].process.unwrap().spindle_speed, 0.0);

        let mut sc_pixels = vec![240u8; 16 * 16];
        for y in 4..12 {
            for x in 4..12 {
                sc_pixels[y * 16 + x] = 20;
            }
        }
        let sc_img_id = job
            .assets
            .insert(openmill_core::RasterImage {
                width: 16,
                height: 16,
                pixels: sc_pixels,
            })
            .unwrap();
        job.operations[0].strategy = "Sketch Carve".into();
        job.operations[0].tool_id = 20;
        job.operations[0].params = serde_json::to_value(openmill_core::SketchCarveParams {
            image_asset_id: Some(sc_img_id),
            width_mm: 30.0,
            ..Default::default()
        })
        .unwrap();
        let sc_paths = dispatch_with_relief(
            &job.operations[0],
            &model,
            &vbit,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!sc_paths.is_empty());
    }

    #[test]
    fn quick_engrave_selection_requires_closed_fill_and_hatch() {
        use openmill_core::{geometry2d::Path2, QuickEngravePattern::*};
        let (mut job, _) = setup();
        let line = [job.vectors.add("line", vec![
            Path2::polyline(vec![[0., 0.], [10., 0.]], false).unwrap(),
        ])];
        let plate = [job.vectors.add("plate", vec![Path2::rectangle(0., 0., 10., 10.).unwrap()])];
        assert!(quick_engrave_source(&job.vectors, &line, Outline).is_ok());
        for pattern in [Fill, CrossHatch] {
            assert!(quick_engrave_source(&job.vectors, &line, pattern).is_err());
            assert!(quick_engrave_source(&job.vectors, &plate, pattern).is_ok());
        }
    }

    #[test]
    fn dispatches_chamfer_quick_engrave_and_profile_inlay_strategies() {
        let (mut job, model) = setup();
        let rect_id = job.vectors.add(
            "plate",
            vec![openmill_core::geometry2d::Path2::rectangle(0.0, 0.0, 20.0, 20.0).unwrap()],
        );
        let mut vbit = Tool::flat_end(30, "V60", 12.0, 20.0);
        vbit.shape = openmill_core::ToolShape::ChamferMill {
            diameter: 12.0,
            tip_diameter: 0.0,
            taper_angle: 60.0,
            flute_length: 20.0,
        };
        let drag = Tool::diamond_drag(31, "Drag 90", 90.0, 0.1, 1.0);
        let flat = Tool::flat_end(32, "4mm Flat", 4.0, 12.0);
        job.tools.extend([vbit.clone(), drag.clone(), flat.clone()]);

        // Chamfer 2D
        job.operations[0].strategy = "Chamfer 2D".into();
        job.operations[0].tool_id = 30;
        job.operations[0].leads = openmill_core::LeadConfig::default();
        job.operations[0].params = serde_json::to_value(openmill_core::Chamfer2DParams {
            vector_ids: vec![rect_id.clone()],
            start_z: 10.0,
            chamfer_width_mm: 1.0,
            tip_clearance_mm: 0.5,
            ..Default::default()
        })
        .unwrap();
        let ch = dispatch_with_relief(
            &job.operations[0],
            &model,
            &vbit,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!ch.is_empty());

        // Reject active common leads on Chamfer 2D
        job.operations[0].leads.kind = openmill_core::LeadKind::Arc;
        assert!(dispatch_with_relief(
            &job.operations[0],
            &model,
            &vbit,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .is_err());
        job.operations[0].leads = openmill_core::LeadConfig::default();

        // Quick Engrave with DiamondDrag (spindle OFF)
        job.operations[0].strategy = "Quick Engrave".into();
        job.operations[0].tool_id = 31;
        job.operations[0].params = serde_json::to_value(openmill_core::QuickEngraveParams {
            vector_ids: vec![rect_id.clone()],
            pattern: openmill_core::QuickEngravePattern::CrossHatch,
            start_z: 10.0,
            depth_mm: 0.3,
            stepover_mm: 4.0,
            ..Default::default()
        })
        .unwrap();
        let qe = dispatch_with_relief(
            &job.operations[0],
            &model,
            &drag,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert_eq!(qe[0].process.unwrap().spindle_speed, 0.0);

        // Profile Inlay (Female + Male)
        job.operations[0].strategy = "Profile Inlay".into();
        job.operations[0].tool_id = 32;
        job.operations[0].params = serde_json::to_value(openmill_core::ProfileInlayParams {
            vector_ids: vec![rect_id],
            part: openmill_core::InlayPart::MalePlug,
            start_z: 10.0,
            cut_depth_mm: 2.0,
            step_down_mm: 2.0,
            clearance_mm: 0.2,
            ..Default::default()
        })
        .unwrap();
        let inlay = dispatch_with_relief(
            &job.operations[0],
            &model,
            &flat,
            &job.machine,
            &job.assets,
            &job.vectors,
            &job.tools,
            &job.relief,
        )
        .unwrap();
        assert!(!inlay.is_empty());
    }

    #[test]
    fn blank_stock_dispatches_texture_relief_rest_and_3d_tabs_and_rejects_3d_only() {
        let (mut job, _) = setup();
        job.stock = openmill_core::StockDef::FixedBox {
            width: 100.0,
            depth: 100.0,
            height: 20.0,
        };
        let flat6 = openmill_core::Tool::flat_end(10, "Flat 6mm", 6.0, 22.0);
        let ball4 = openmill_core::Tool::ball_end(11, "Ball 4mm", 4.0, 18.0);
        let tbn = openmill_core::Tool::tapered_ball_nose(12, "TBN R0.25", 0.25, 5.0, 22.0);
        let rect = openmill_core::geometry2d::Path2::rectangle(-25.0, -25.0, 50.0, 50.0).unwrap();
        let rect_id = job.vectors.add("rect", vec![rect]);
        job.tools = vec![flat6, ball4, tbn];
        let base_op = job.operations[0].clone();

        // 1. Procedural Texture toolpath works without an imported 3D mesh
        let mut tex_op = base_op.clone();
        tex_op.id = openmill_core::job::new_entity_id();
        tex_op.name = "Texture Op".into();
        tex_op.strategy = "Texture".into();
        tex_op.tool_id = 11;
        tex_op.params = serde_json::to_value(openmill_core::TextureParams {
            vector_ids: vec![rect_id.clone()],
            surface_z: 0.0,
            max_cut_depth_mm: 1.5,
            step_over_mm: 4.0,
            max_cut_length_mm: 14.0,
            seed: 42,
            ..Default::default()
        })
        .unwrap();

        // 2. 2D Profile with 3D ramped tabs works on blank stock
        let mut tab_op = base_op.clone();
        tab_op.id = openmill_core::job::new_entity_id();
        tab_op.name = "3D Tabs Profile".into();
        tab_op.strategy = "2D Profile".into();
        tab_op.tool_id = 10;
        tab_op.params = serde_json::to_value(openmill_core::Profile2DParams {
            vector_ids: vec![rect_id],
            side: openmill_core::ProfileSide::Outside,
            start_z: 0.0,
            cut_depth_mm: 5.0,
            step_down_mm: 5.0,
            tabs: Some(openmill_core::TabConfig {
                count: 2,
                width_mm: 5.0,
                height_mm: 2.0,
                three_d_tabs: true,
            }),
            ..Default::default()
        })
        .unwrap();

        // 3. Relief Roughing with empty ReliefDocument must fail cleanly on blank stock
        let mut rough_op = base_op.clone();
        rough_op.id = openmill_core::job::new_entity_id();
        rough_op.name = "Relief Rough".into();
        rough_op.strategy = "Relief Roughing".into();
        rough_op.tool_id = 10;
        rough_op.params = serde_json::to_value(openmill_core::ReliefRoughingParams {
            pattern: openmill_core::ReliefRoughingPattern::ThreeDRaster,
            boundary_mode: openmill_core::ReliefBoundaryMode::ModelBoundary,
            step_over: 3.0,
            step_down: 2.5,
            sample_step_mm: 1.5,
            safe_z: 15.0,
            ..Default::default()
        })
        .unwrap();

        // 4. 3D-only strategy must fail cleanly on blank stock
        let mut adaptive_op = base_op.clone();
        adaptive_op.id = openmill_core::job::new_entity_id();
        adaptive_op.name = "Adaptive 3D".into();
        adaptive_op.strategy = "Adaptive Clearing".into();
        adaptive_op.tool_id = 10;
        adaptive_op.params = serde_json::to_value(openmill_core::AdaptiveClearingParams::default()).unwrap();

        job.operations = vec![tex_op, tab_op, rough_op.clone(), adaptive_op];
        let mut task = GenerationTask::spawn_for(&job, None, None);
        let mut results: std::collections::HashMap<usize, Result<usize, String>> = Default::default();
        'poll1: loop {
            for msg in task.poll() {
                match msg {
                    GenMsg::Finished { op_idx, paths } => {
                        results.insert(op_idx, Ok(paths.iter().map(|p| p.points.len()).sum()));
                    }
                    GenMsg::Failed { op_idx, error, .. } => {
                        results.insert(op_idx, Err(format!("{error:#}")));
                    }
                    GenMsg::Skipped { op_idx, reason, .. } => {
                        results.insert(op_idx, Err(reason));
                    }
                    GenMsg::Done { .. } => {
                        break 'poll1;
                    }
                    GenMsg::Started { .. } => {}
                }
            }
            if results.len() == 4 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        task.join();
        let tex_pts = results.get(&0).unwrap().as_ref().unwrap();
        let tab_pts = results.get(&1).unwrap().as_ref().unwrap();
        assert!(*tex_pts > 20, "Texture should emit cutting points, got {tex_pts}");
        assert!(*tab_pts > 8, "3D tabs profile should emit points, got {tab_pts}");
        let empty_relief_err = results.get(&2).unwrap().as_ref().unwrap_err();
        assert!(
            empty_relief_err.to_lowercase().contains("requires"),
            "Expected 'requires' error for empty relief, got: {empty_relief_err}"
        );
        let adaptive_err = results.get(&3).unwrap().as_ref().unwrap_err();
        assert!(
            adaptive_err.to_lowercase().contains("requires"),
            "Expected 'requires' error for 3D-only strategy, got: {adaptive_err}"
        );

        // Now populate a procedural ReliefDocument (dome + ZeroPlane + sharp cross groove for rest machining)
        let cols = 41usize;
        let rows = 41usize;
        let mut z = vec![0.0_f64; cols * rows];
        for r in 0..rows {
            let y = r as f64 * 2.0 - 40.0;
            for c in 0..cols {
                let x = c as f64 * 2.0 - 40.0;
                let rad = x.hypot(y);
                if rad <= 26.0 {
                    let dome = 6.0 * (1.0 - (rad / 26.0).powi(2)).sqrt();
                    let groove = if x.abs() < 2.2 && y.abs() < 16.0 { 3.0 } else { 0.0 };
                    z[r * cols + c] = (dome - groove).max(0.0);
                }
            }
        }
        let hf = openmill_core::Heightfield {
            cols,
            rows,
            origin: [-40.0, -40.0],
            pixel_size_mm: 2.0,
            z,
        };
        let mut relief = openmill_core::ReliefDocument {
            width_mm: 80.0,
            height_mm: 80.0,
            origin: [-40.0, -40.0],
            pixel_size_mm: 2.0,
            components: vec![openmill_core::ReliefComponent {
                id: "dome_comp".into(),
                name: "Dome".into(),
                enabled: true,
                combine: openmill_core::CombineMode::Add,
                source: openmill_core::ReliefSource::BakedGrid {
                    heightfield: hf,
                    base_height_mm: 0.0,
                },
                tilt_fade: openmill_core::TiltFade::default(),
                z_scale: 1.0,
            }],
        };
        relief.add_zero_plane(-1.0).unwrap();
        job.relief = relief;

        let mut rest_op = base_op;
        rest_op.id = openmill_core::job::new_entity_id();
        rest_op.name = "Relief Rest Finish".into();
        rest_op.strategy = "Relief Finishing".into();
        rest_op.tool_id = 12;
        rest_op.params = serde_json::to_value(openmill_core::ReliefFinishingParams {
            strategy: openmill_core::ReliefFinishStrategy::OffsetClimb,
            boundary_mode: openmill_core::ReliefBoundaryMode::ModelBoundary,
            rest_previous_tool_id: Some(11),
            rest_threshold_mm: 0.15,
            rest_margin_mm: 1.0,
            step_over: 1.2,
            sample_step_mm: 1.0,
            safe_z: 15.0,
            ..Default::default()
        })
        .unwrap();
        job.operations = vec![rough_op, rest_op];

        let mut task = GenerationTask::spawn_for(&job, None, None);
        let mut rel_res: std::collections::HashMap<usize, Result<usize, String>> = Default::default();
        'poll2: loop {
            for msg in task.poll() {
                match msg {
                    GenMsg::Finished { op_idx, paths } => {
                        rel_res.insert(op_idx, Ok(paths.iter().map(|p| p.points.len()).sum()));
                    }
                    GenMsg::Failed { op_idx, error, .. } => {
                        rel_res.insert(op_idx, Err(format!("{error:#}")));
                    }
                    GenMsg::Skipped { op_idx, reason, .. } => {
                        rel_res.insert(op_idx, Err(reason));
                    }
                    GenMsg::Done { .. } => {
                        break 'poll2;
                    }
                    GenMsg::Started { .. } => {}
                }
            }
            if rel_res.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        task.join();
        assert!(rel_res.get(&0).unwrap().as_ref().unwrap() > &20, "ThreeDRaster relief roughing failed: {:?}", rel_res.get(&0));
        assert!(rel_res.get(&1).unwrap().as_ref().unwrap() > &20, "Rest OffsetClimb finishing failed: {:?}", rel_res.get(&1));
    }
}
