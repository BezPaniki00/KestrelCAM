//! Optional rest machining for a compensated +Z outline. The roughing
//! bit defines the design. A second V-bit follows the remaining ridges
//! and inset contours without redefining the reference V angle.
use super::{
    compensated_path::{compensate_projected_path, CompensationSettings},
    contact::{DepthField, VCarveDepthField},
    motion_trace::trace_fixed_axis_paths,
    residual_finish::{check_projected_operation, ProjectionResidual},
    residual_witness::ResidualSweep,
};
use crate::{
    geometry2d::{medial::VBit, Region2},
    toolpath::projection::{ProjectionParams, SurfaceProjector},
    Coolant, MoveType, OperationType, OutlineVCarveParams, Tool, Toolpath, ToolpathPoint,
    ToolpathProcess, WorkpieceModel,
};
use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinishParams {
    pub tool_id: u32,
    pub stepover_mm: f64,
    pub step_down_mm: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub spindle_speed: f64,
    pub coolant: Coolant,
}

impl Default for FinishParams {
    fn default() -> Self {
        Self {
            tool_id: 0,
            stepover_mm: 0.06,
            step_down_mm: 0.5,
            feed_rate: 300.,
            plunge_rate: 100.,
            spindle_speed: 10000.,
            coolant: Coolant::None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FinishError {
    #[error("Choose a different, narrower sharp V-bit for residual finishing")]
    Tool,
    #[error("Invalid rest machining feed, speed, step-down or stepover")]
    Process,
    #[error("Generate earlier operations first and disable custom commands, Z clipping, reversal and repeats")]
    History,
    #[error("Could not verify the entire rest machining area. Check the original solid or simplify the design")]
    Incomplete,
    #[error("Rest machining exceeds the work limit. Split the design into smaller regions")]
    Budget,
    #[error("Residual still exceeds {limit:.6} mm near X{x:.6} Y{y:.6}. Reduce the stepover or choose another V-bit")]
    Residual { limit: f64, x: f64, y: f64 },
}

pub fn require_covered(result: ProjectionResidual) -> Result<()> {
    match result {
        ProjectionResidual::Covered { .. } => Ok(()),
        ProjectionResidual::Witness {
            xy: [x, y],
            threshold_mm: limit,
            ..
        } => Err(FinishError::Residual { limit, x, y }.into()),
        _ => Err(FinishError::Incomplete.into()),
    }
}

type XY = [f64; 2];

// A planning heuristic only. The final coverage audit checks every patch
// and every move independently, including stock left between these probes.
fn needs_cut(xy: XY, target: f64, trace: &[ResidualSweep], limit: f64) -> bool {
    !trace.iter().any(|m| {
        let v = m.end - m.start;
        let length2 = v.x * v.x + v.y * v.y;
        let t = if length2 > 0. {
            (((xy[0] - m.start.x) * v.x + (xy[1] - m.start.y) * v.y) / length2).clamp(0., 1.)
        } else if v.z < 0. {
            1.
        } else {
            0.
        };
        let tip = m.start + v * t;
        let r = (xy[0] - tip.x).hypot(xy[1] - tip.y);
        r < m.profile.radius && tip.z + m.profile.bottom(r) <= target + limit
    })
}

struct Planner<'a> {
    projector: SurfaceProjector<'a>,
    field: VCarveDepthField<'a>,
    trace: Vec<ResidualSweep>,
    finish: &'a Tool,
    process: FinishParams,
    projection: &'a ProjectionParams,
    settings: CompensationSettings,
    limit: f64,
    samples: usize,
    paths: Vec<Toolpath>,
}

impl Planner<'_> {
    fn contour(&mut self, line: &[XY]) -> Result<()> {
        if line.len() < 2 {
            return Ok(());
        }
        let mut points = vec![];
        let step = self.projection.max_segment_mm.min(0.25);
        for pair in line.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let n = (dx.hypot(dy) / step).ceil() as usize;
            ensure!(n <= 50_000 - self.samples, FinishError::Budget);
            self.samples += n;
            ensure!(
                self.samples * self.trace.len() <= 20_000_000,
                FinishError::Budget
            );
            for i in 0..n {
                let t = i as f64 / n as f64;
                points.push([a[0] + t * dx, a[1] + t * dy]);
            }
        }
        points.push(*line.last().unwrap());
        let mut active = Vec::with_capacity(points.len());
        for &xy in &points {
            crate::toolpath::cancellation::checkpoint()?;
            let depth = self.field.depth(xy);
            if depth <= self.limit {
                active.push(false);
                continue;
            }
            let top = self
                .projector
                .envelope()
                .height(xy)
                .ok_or(FinishError::Incomplete)?
                .z;
            active.push(needs_cut(xy, top - depth, &self.trace, self.limit * 0.85));
        }
        let mut i = 0;
        while i + 1 < points.len() {
            if !active[i] && !active[i + 1] {
                i += 1;
                continue;
            }
            let start = i;
            while i + 1 < points.len() && (active[i] || active[i + 1]) {
                i += 1;
            }
            self.emit(&points[start..=i])?;
        }
        Ok(())
    }

    fn emit(&mut self, line: &[XY]) -> Result<()> {
        let depths: Vec<_> = line.iter().map(|&xy| self.field.depth(xy)).collect();
        let deepest = depths.iter().copied().fold(0., f64::max);
        let passes = (deepest / self.process.step_down_mm - 1e-10).ceil().max(1.) as usize;
        ensure!(
            passes <= 128 && self.paths.len() + passes <= 1000,
            FinishError::Budget
        );
        for level in 1..=passes {
            let mut path = Toolpath::new(
                self.finish.id,
                OperationType::Finishing,
                format!("V residual finish {} pass {level}", self.paths.len() + 1),
            );
            path.process = Some(ToolpathProcess {
                spindle_speed: self.process.spindle_speed,
                coolant: self.process.coolant,
            });
            let safe = |xy: XY| Point3::new(xy[0], xy[1], self.projection.safe_z);
            path.points.push(ToolpathPoint::rapid(safe(line[0])));
            for (i, (&xy, &d)) in line.iter().zip(&depths).enumerate() {
                let depth = if level == passes {
                    d
                } else {
                    d.min(level as f64 * self.process.step_down_mm)
                };
                path.points.push(ToolpathPoint {
                    position: Point3::new(xy[0], xy[1], self.projection.reference_z - depth),
                    orientation: Vector3::z_axis(),
                    move_type: if i == 0 {
                        MoveType::LeadIn
                    } else {
                        MoveType::Linear
                    },
                    feed_rate: if i == 0 {
                        self.process.plunge_rate
                    } else {
                        self.process.feed_rate
                    },
                });
            }
            path.points
                .push(ToolpathPoint::retract(safe(*line.last().unwrap())));
            let projected = self.projector.project_path(&path, self.projection)?;
            let candidate = compensate_projected_path(
                self.projector.envelope(),
                &self.field,
                self.finish,
                &projected,
                self.settings,
            )?;
            let mut path = candidate.path;
            self.settings.max_points -= path.points.len();
            self.settings.max_contact_queries -= candidate.contact_queries;
            self.settings.max_sweep_queries -= candidate.sweep_queries;
            self.settings.max_total_cells -= candidate.examined_cells;
            let retract = path.points.pop().ok_or(FinishError::Incomplete)?;
            ensure!(
                retract.move_type == MoveType::Retract,
                FinishError::Incomplete
            );
            let first = path
                .points
                .iter()
                .position(|p| p.move_type == MoveType::Linear)
                .ok_or(FinishError::Incomplete)?;
            path.finish_pass(first);
            path.points.push(retract);
            self.paths.push(path);
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn finish_outline(
    model: &WorkpieceModel,
    region: &Region2,
    primary: &Tool,
    outline: &OutlineVCarveParams,
    projection: &ProjectionParams,
    mut settings: CompensationSettings,
    process: FinishParams,
    tools: &[Tool],
    prior: &[Toolpath],
    mut base: Vec<Toolpath>,
) -> Result<Vec<Toolpath>> {
    let sp = outline.surface_projection.ok_or(FinishError::Incomplete)?;
    let limit = sp.residual_warning_mm;
    let bit = VBit::from_tool(primary)?;
    let finish = tools
        .iter()
        .find(|t| t.id == process.tool_id)
        .ok_or(FinishError::Tool)?;
    let narrow = VBit::from_tool(finish).map_err(|_| FinishError::Tool)?;
    ensure!(
        finish.id != primary.id
            && narrow.tip_diameter == 0.
            && narrow.included_angle_deg < bit.included_angle_deg,
        FinishError::Tool
    );
    ensure!(
        [
            process.stepover_mm,
            process.step_down_mm,
            process.feed_rate,
            process.plunge_rate,
            process.spindle_speed
        ]
        .iter()
        .all(|v| v.is_finite() && *v > 0.)
            && process.stepover_mm <= finish.shape.diameter()
            && process.step_down_mm <= finish.shape.flute_length(),
        FinishError::Process
    );
    let mut projector = SurfaceProjector::new(model)?;
    if let Some(face) = sp.face {
        projector.restrict_to_face(face, region, projection.max_slope_deg)?;
    }
    let depth = outline
        .flat_bottom
        .as_ref()
        .map_or(outline.max_depth, |f| f.depth_mm);
    let field = VCarveDepthField::new(region, bit.included_angle_deg, Some(depth))?;
    let mut paths: Vec<_> = prior.iter().chain(&base).cloned().collect();
    let mut used: Vec<_> = tools
        .iter()
        .filter(|t| paths.iter().any(|p| p.tool_id == t.id))
        .cloned()
        .collect();
    let before = check_projected_operation(model, &field, &paths, &used, limit)
        .map_err(|_| FinishError::Incomplete)?;
    if matches!(before, ProjectionResidual::Covered { .. }) {
        return Ok(base);
    }
    ensure!(
        matches!(before, ProjectionResidual::Witness { .. }),
        FinishError::Incomplete
    );
    let trace = trace_fixed_axis_paths(&paths, &used, model.stock_aabb().maxs.z as f64, 20_000)?;
    settings.max_points = settings.max_points.min(20_000);
    let mut planner = Planner {
        projector,
        field,
        trace,
        finish,
        process,
        projection,
        settings,
        limit,
        samples: 0,
        paths: vec![],
    };
    // Offset from the original geometry each time, so rounding does not
    // accumulate and separate components and islands retain their topology.
    let max_inset = depth * bit.tangent();
    for index in 1..=512 {
        crate::toolpath::cancellation::checkpoint()?;
        let inset = index as f64 * process.stepover_mm;
        if inset >= max_inset {
            break;
        }
        let inner = region.offset(-inset)?;
        if inner.rings.is_empty() {
            break;
        }
        ensure!(index < 512, FinishError::Budget);
        for mut ring in inner.rings {
            ring.push(ring[0]);
            planner.contour(&ring)?;
        }
    }
    // Offset contours collapse at the medial axis. Follow the actual
    // primary ridges as well, including sharp peaks between contours.
    for path in base.iter().filter(|p| p.tool_id == primary.id) {
        let line: Vec<_> = path
            .points
            .iter()
            .filter(|p| p.move_type.is_cutting())
            .map(|p| [p.position.x, p.position.y])
            .collect();
        planner.contour(&line)?;
    }
    if !used.iter().any(|t| t.id == finish.id) {
        used.push(finish.clone());
    }
    paths.extend(planner.paths.iter().cloned());
    let after = check_projected_operation(model, &planner.field, &paths, &used, limit)
        .map_err(|_| FinishError::Incomplete)?;
    require_covered(after)?;
    base.extend(planner.paths);
    Ok(base)
}
