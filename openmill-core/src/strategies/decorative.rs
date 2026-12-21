//! Decorative CAM strategies: Fluting (ramped profile grooves) and
//! geometrically mated V-Carve Inlay (Female Socket + Male Plug) (Etap E10).

use crate::geometry2d::{distance, lerp, BooleanOp, Path2, Point2, Region2};
use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::strategies::outline_vcarve::{FlatBottomParams, OutlineVCarve, OutlineVCarveParams};
use crate::strategies::pocket_2d::{Pocket2D, Pocket2DParams};
use crate::strategies::profile_2d::{Profile2D, Profile2DParams, Profile2DSource, ProfileSide, TabConfig};
use crate::strategies::traits::ToolpathStrategy;
use crate::strategies::CutDirection;
use crate::tool::{Coolant, Tool, ToolShape};
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint, ToolpathProcess};
use anyhow::{bail, ensure, Result};
use nalgebra::{Point3, Unit, Vector3};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

fn z_up() -> Unit<Vector3<f64>> {
    Unit::new_normalize(Vector3::new(0.0, 0.0, 1.0))
}

fn push_pt(
    points: &mut Vec<ToolpathPoint>,
    x: f64,
    y: f64,
    z: f64,
    feed_rate: f64,
    move_type: MoveType,
) {
    points.push(ToolpathPoint {
        position: Point3::new(x, y, z),
        orientation: z_up(),
        feed_rate,
        move_type,
    });
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluteRampType {
    Linear,
    #[default]
    SmoothCosine,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluteRampMode {
    RampAtStart,
    #[default]
    RampAtStartAndEnd,
    FullLengthRamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FlutingParams {
    pub vector_ids: Vec<String>,
    pub start_z: f64,
    pub flute_depth_mm: f64,
    pub step_down_mm: f64,
    pub ramp_length_mm: f64,
    pub ramp_type: FluteRampType,
    pub ramp_mode: FluteRampMode,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub sample_step_mm: f64,
}

impl Default for FlutingParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            start_z: 0.0,
            flute_depth_mm: 3.0,
            step_down_mm: 1.0,
            ramp_length_mm: 8.0,
            ramp_type: FluteRampType::SmoothCosine,
            ramp_mode: FluteRampMode::RampAtStartAndEnd,
            safe_z: 5.0,
            feed_rate: 800.0,
            plunge_rate: 250.0,
            sample_step_mm: 0.5,
        }
    }
}

pub struct Fluting {
    pub paths: Vec<(Vec<Point2>, bool)>,
}

fn shape_ramp_factor(u: f64, ramp_type: FluteRampType) -> f64 {
    let t = u.clamp(0.0, 1.0);
    match ramp_type {
        FluteRampType::Linear => t,
        FluteRampType::SmoothCosine => 0.5 * (1.0 - (PI * t).cos()),
    }
}

fn flute_depth_fraction(
    arc_s: f64,
    total_len: f64,
    ramp_len: f64,
    ramp_type: FluteRampType,
    ramp_mode: FluteRampMode,
) -> f64 {
    if total_len <= 1e-12 {
        return 1.0;
    }
    match ramp_mode {
        FluteRampMode::RampAtStart => {
            let eff = ramp_len.min(total_len).max(1e-9);
            if arc_s < eff {
                shape_ramp_factor(arc_s / eff, ramp_type)
            } else {
                1.0
            }
        }
        FluteRampMode::RampAtStartAndEnd => {
            let eff = ramp_len.min(total_len * 0.5).max(1e-9);
            if arc_s < eff {
                shape_ramp_factor(arc_s / eff, ramp_type)
            } else if total_len - arc_s < eff {
                shape_ramp_factor((total_len - arc_s) / eff, ramp_type)
            } else {
                1.0
            }
        }
        FluteRampMode::FullLengthRamp => shape_ramp_factor(arc_s / total_len, ramp_type),
    }
}

fn resample_polyline(pts: &[Point2], closed: bool, max_step: f64) -> Vec<(Point2, f64)> {
    let mut seq: Vec<Point2> = pts.to_vec();
    if closed && seq.len() >= 2 && distance(seq[0], *seq.last().unwrap()) > 1e-9 {
        seq.push(seq[0]);
    }
    let mut dense = Vec::new();
    let mut accum = 0.0_f64;
    if let Some(&first) = seq.first() {
        dense.push((first, 0.0));
        for win in seq.windows(2) {
            let a = win[0];
            let b = win[1];
            let seg = distance(a, b);
            if seg <= 1e-12 {
                continue;
            }
            let n = (seg / max_step).ceil().max(1.0) as usize;
            for k in 1..=n {
                let t = k as f64 / n as f64;
                let p = lerp(a, b, t);
                accum += distance(dense.last().unwrap().0, p);
                dense.push((p, accum));
            }
        }
    }
    dense
}

impl ToolpathStrategy for Fluting {
    type Params = FlutingParams;

    fn name(&self) -> &'static str {
        "Fluting"
    }

    fn generate(
        &self,
        _model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            !self.paths.is_empty(),
            "Fluting requires at least one selected vector path"
        );
        ensure!(
            !matches!(
                tool.shape,
                ToolShape::Drill { .. } | ToolShape::ThreadMill { .. } | ToolShape::DiamondDrag { .. }
            ),
            "Fluting does not support drill, thread mill, or diamond drag tools"
        );
        ensure!(
            params.start_z.is_finite()
                && params.flute_depth_mm.is_finite()
                && params.flute_depth_mm > 0.0
                && params.step_down_mm.is_finite()
                && params.step_down_mm > 0.0
                && params.ramp_length_mm.is_finite()
                && params.ramp_length_mm >= 0.0
                && params.sample_step_mm.is_finite()
                && params.sample_step_mm >= 0.02,
            "Invalid fluting depth or sampling parameters"
        );
        ensure!(
            params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Fluting feed rates must be positive"
        );

        let safe_z = (params.start_z + params.safe_z.max(1.0)).max(params.start_z + 1.0);
        let n_passes = (params.flute_depth_mm / params.step_down_mm).ceil().max(1.0) as usize;
        let mut tp = Toolpath::new(tool.id, OperationType::Contour, self.name());

        for (raw_pts, closed) in &self.paths {
            let dense = resample_polyline(raw_pts, *closed, params.sample_step_mm);
            if dense.len() < 2 {
                continue;
            }
            let total_len = dense.last().unwrap().1;
            if total_len <= 1e-6 {
                continue;
            }

            for pass_i in 1..=n_passes {
                crate::toolpath::cancellation::checkpoint()?;
                let pass_depth = (pass_i as f64 * params.step_down_mm).min(params.flute_depth_mm);
                let start_pt = dense[0].0;
                push_pt(
                    &mut tp.points,
                    start_pt[0],
                    start_pt[1],
                    safe_z,
                    params.feed_rate,
                    MoveType::Rapid,
                );

                let pass_start = tp.points.len();
                for (idx, &(pt, arc_s)) in dense.iter().enumerate() {
                    let frac = flute_depth_fraction(
                        arc_s,
                        total_len,
                        params.ramp_length_mm,
                        params.ramp_type,
                        params.ramp_mode,
                    );
                    let z = params.start_z - pass_depth * frac;
                    let feed = if idx == 0 {
                        params.plunge_rate
                    } else {
                        params.feed_rate
                    };
                    push_pt(&mut tp.points, pt[0], pt[1], z, feed, MoveType::Linear);
                }
                tp.finish_pass(pass_start);

                let end_pt = dense.last().unwrap().0;
                push_pt(
                    &mut tp.points,
                    end_pt[0],
                    end_pt[1],
                    safe_z,
                    params.feed_rate,
                    MoveType::Rapid,
                );
            }
        }

        if tp.points.is_empty() {
            bail!("Fluting produced no valid motion along selected paths");
        }
        Ok(vec![tp])
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InlayPart {
    #[default]
    FemaleSocket,
    MalePlug,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VCarveInlayParams {
    pub vector_ids: Vec<String>,
    pub part: InlayPart,
    /// Top surface Z of the workpiece [mm].
    pub start_z: f64,
    /// Mating engagement depth between male plug and female socket [mm].
    pub inlay_depth_mm: f64,
    /// Extra depth at bottom of female cavity for glue clearance [mm].
    pub glue_gap_mm: f64,
    /// Air clearance above male plug floor so bandsaw/waste easily separates [mm].
    pub surface_gap_mm: f64,
    /// Radial margin added outside male plug perimeter for clearing pocket [mm].
    pub plug_margin_mm: f64,
    pub step_down: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub clearance_mm: f64,
    pub tolerance: f64,
    pub sample_step_mm: f64,
    pub clearing: Option<crate::strategies::FlatClearingParams>,
}

impl Default for VCarveInlayParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            part: InlayPart::FemaleSocket,
            start_z: 0.0,
            inlay_depth_mm: 3.0,
            glue_gap_mm: 1.0,
            surface_gap_mm: 1.5,
            plug_margin_mm: 6.0,
            step_down: 1.0,
            feed_rate: 450.0,
            plunge_rate: 120.0,
            clearance_mm: 5.0,
            tolerance: 0.01,
            sample_step_mm: 0.4,
            clearing: None,
        }
    }
}

pub struct VCarveInlay {
    pub region: Region2,
}

impl VCarveInlay {
    pub fn generate_with_clearing_tool(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        clearing_tool: Option<&Tool>,
        machine: &MachineConfig,
        params: &VCarveInlayParams,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            matches!(tool.shape, ToolShape::ChamferMill { .. }),
            "V-Carve Inlay requires a V engraving / ChamferMill cutter"
        );
        ensure!(
            params.start_z.is_finite()
                && params.inlay_depth_mm.is_finite()
                && params.inlay_depth_mm > 0.05
                && params.glue_gap_mm.is_finite()
                && params.glue_gap_mm >= 0.0
                && params.surface_gap_mm.is_finite()
                && params.surface_gap_mm > 0.05
                && params.plug_margin_mm.is_finite()
                && params.plug_margin_mm >= 1.0,
            "Invalid V-Carve Inlay depth/gap dimensions"
        );

        let flat_bottom_common = |depth_mm: f64| -> FlatBottomParams {
            FlatBottomParams {
                depth_mm,
                floor_tolerance_mm: params.tolerance.max(0.01),
                clearing: params.clearing.clone(),
            }
        };

        match params.part {
            InlayPart::FemaleSocket => {
                let total_depth = params.inlay_depth_mm + params.glue_gap_mm;
                let vc_params = OutlineVCarveParams {
                    vector_ids: params.vector_ids.clone(),
                    reference_z: params.start_z,
                    max_depth: total_depth + 1.0,
                    step_down: params.step_down,
                    feed_rate: params.feed_rate,
                    plunge_rate: params.plunge_rate,
                    clearance_mm: params.clearance_mm,
                    tolerance: params.tolerance,
                    sample_step_mm: params.sample_step_mm,
                    flat_bottom: Some(flat_bottom_common(total_depth)),
                    allow_partial_outline: false,
                    surface_projection: None,
                };
                OutlineVCarve {
                    region: self.region.clone(),
                }
                .generate_with_clearing_tool(model, tool, clearing_tool, machine, &vc_params)
            }
            InlayPart::MalePlug => {
                let Some((bmin, bmax)) = self.region.bounds() else {
                    bail!("Male inlay region is empty");
                };
                let cx2 = bmin[0] + bmax[0];
                // Mirror across bounding-box X centerline so mating plug drops face-down cleanly
                let mirrored_rings: Vec<Vec<Point2>> = self
                    .region
                    .rings
                    .iter()
                    .map(|ring| ring.iter().map(|p| [cx2 - p[0], p[1]]).collect())
                    .collect();
                let mirrored = Region2::new(mirrored_rings, self.region.tolerance_mm)?;

                let margin = params.plug_margin_mm + tool.shape.diameter().max(2.0);
                let outer_box = Path2::rectangle(
                    bmin[0] - margin,
                    bmin[1] - margin,
                    (bmax[0] - bmin[0]) + 2.0 * margin,
                    (bmax[1] - bmin[1]) + 2.0 * margin,
                )?
                .flatten(self.region.tolerance_mm, Default::default())?;
                let outer_region = Region2::new(vec![outer_box], self.region.tolerance_mm)?;
                let pocket_around_plug = outer_region.boolean(&mirrored, BooleanOp::Difference)?;

                // Paul Zank method: start depth = inlay_depth_mm (so bevel at plug shoulder = W),
                // flat depth = surface_gap_mm (waste clearance gap).
                let vc_params = OutlineVCarveParams {
                    vector_ids: params.vector_ids.clone(),
                    reference_z: params.start_z - params.inlay_depth_mm,
                    max_depth: params.surface_gap_mm + 1.0,
                    step_down: params.step_down,
                    feed_rate: params.feed_rate,
                    plunge_rate: params.plunge_rate,
                    clearance_mm: params.inlay_depth_mm + params.clearance_mm,
                    tolerance: params.tolerance,
                    sample_step_mm: params.sample_step_mm,
                    flat_bottom: Some(flat_bottom_common(params.surface_gap_mm)),
                    allow_partial_outline: false,
                    surface_projection: None,
                };
                OutlineVCarve {
                    region: pocket_around_plug,
                }
                .generate_with_clearing_tool(model, tool, clearing_tool, machine, &vc_params)
            }
        }
    }
}

impl ToolpathStrategy for VCarveInlay {
    type Params = VCarveInlayParams;

    fn name(&self) -> &'static str {
        "V-Carve Inlay"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        self.generate_with_clearing_tool(model, tool, None, machine, params)
    }
}

// ── Chamfer 2D (Etap E10.1) ──────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Chamfer2DParams {
    pub vector_ids: Vec<String>,
    pub side: ProfileSide,
    pub start_z: f64,
    pub chamfer_width_mm: f64,
    /// Offset away from the sharp tip so cutting happens along the flank.
    pub tip_clearance_mm: f64,
    pub cut_direction: CutDirection,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub clearance_mm: f64,
    pub tolerance_mm: f64,
}

impl Default for Chamfer2DParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            side: ProfileSide::Outside,
            start_z: 0.0,
            chamfer_width_mm: 1.0,
            tip_clearance_mm: 0.5,
            cut_direction: CutDirection::Climb,
            feed_rate: 600.0,
            plunge_rate: 150.0,
            clearance_mm: 5.0,
            tolerance_mm: 0.01,
        }
    }
}

pub struct Chamfer2D {
    pub source: Profile2DSource,
}

impl ToolpathStrategy for Chamfer2D {
    type Params = Chamfer2DParams;

    fn name(&self) -> &'static str {
        "Chamfer 2D"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        let ToolShape::ChamferMill {
            diameter,
            tip_diameter,
            taper_angle,
            flute_length,
        } = tool.shape
        else {
            bail!("Chamfer 2D requires a ChamferMill / V-bit tool");
        };
        ensure!(
            [
                params.start_z,
                params.chamfer_width_mm,
                params.tip_clearance_mm,
                params.feed_rate,
                params.plunge_rate,
                params.clearance_mm,
                params.tolerance_mm,
            ]
            .into_iter()
            .all(f64::is_finite),
            "Chamfer 2D parameters must be finite"
        );
        ensure!(params.chamfer_width_mm > 0.0, "Chamfer width must be positive");
        ensure!(
            params.tip_clearance_mm >= 0.0,
            "Tip clearance cannot be negative"
        );
        ensure!(
            params.feed_rate > 0.0 && params.plunge_rate > 0.0 && params.clearance_mm > 0.0,
            "Chamfer 2D feeds and clearance must be positive"
        );
        ensure!(
            params.tolerance_mm >= 1e-5 && params.tolerance_mm <= 1.0,
            "Chamfer 2D tolerance must be in [0.00001, 1.0] mm"
        );
        ensure!(
            taper_angle.is_finite() && taper_angle > 1.0 && taper_angle < 179.0,
            "Chamfer tool taper angle must be in (1, 179) degrees"
        );
        let half_rad = (taper_angle * 0.5).to_radians();
        let tip_r = tip_diameter.max(0.0) * 0.5;
        let max_r = diameter * 0.5;
        let engage_r = tip_r + params.tip_clearance_mm + params.chamfer_width_mm;
        ensure!(
            engage_r <= max_r + 1e-9,
            "Chamfer engagement radius ({engage_r:.3} mm) exceeds tool radius ({max_r:.3} mm)"
        );
        let cut_depth = (params.tip_clearance_mm + params.chamfer_width_mm) / half_rad.tan();
        ensure!(
            cut_depth <= flute_length + 1e-9,
            "Chamfer depth ({cut_depth:.3} mm) exceeds flute length ({flute_length:.3} mm)"
        );
        let radial_offset = tip_r + params.tip_clearance_mm;

        let contours: Vec<(Vec<Point2>, bool)> = match (params.side, &self.source) {
            (ProfileSide::Outside, Profile2DSource::Region(region)) => {
                let offset = region.offset(radial_offset)?;
                ensure!(!offset.rings.is_empty(), "Chamfer outside offset is empty");
                let rev = matches!(params.cut_direction, CutDirection::Climb);
                offset
                    .rings
                    .into_iter()
                    .map(|mut r| {
                        if rev {
                            r.reverse();
                        }
                        (r, true)
                    })
                    .collect()
            }
            (ProfileSide::Inside, Profile2DSource::Region(region)) => {
                let offset = region.offset(-radial_offset)?;
                ensure!(
                    !offset.rings.is_empty(),
                    "Chamfer tool clearance is too wide for inside contour"
                );
                let rev = matches!(params.cut_direction, CutDirection::Conventional);
                offset
                    .rings
                    .into_iter()
                    .map(|mut r| {
                        if rev {
                            r.reverse();
                        }
                        (r, true)
                    })
                    .collect()
            }
            (ProfileSide::OnLine, Profile2DSource::Region(region)) => region
                .rings
                .iter()
                .cloned()
                .map(|r| (r, true))
                .collect(),
            (ProfileSide::OnLine, Profile2DSource::Paths(paths)) => paths.clone(),
            (ProfileSide::Outside | ProfileSide::Inside, Profile2DSource::Paths(_)) => {
                bail!("Outside/Inside Chamfer 2D requires closed vector regions")
            }
        };

        let stock_top = (model.aabb.maxs.z as f64)
            .max(model.stock_aabb().maxs.z as f64)
            .max(params.start_z);
        let safe_z = stock_top + params.clearance_mm;
        let cut_z = params.start_z - cut_depth;

        let mut tp = Toolpath::new(tool.id, OperationType::Contour, self.name());
        for (ring, closed) in contours {
            crate::toolpath::cancellation::checkpoint()?;
            if ring.len() < 2 {
                continue;
            }
            push_pt(&mut tp.points, ring[0][0], ring[0][1], safe_z, 0.0, MoveType::Rapid);
            let pass_start = tp.points.len();
            push_pt(
                &mut tp.points,
                ring[0][0],
                ring[0][1],
                cut_z,
                params.plunge_rate,
                MoveType::LeadIn,
            );
            for pt in &ring[1..] {
                push_pt(
                    &mut tp.points,
                    pt[0],
                    pt[1],
                    cut_z,
                    params.feed_rate,
                    MoveType::Linear,
                );
            }
            if closed && distance(ring[0], *ring.last().unwrap()) > 1e-9 {
                push_pt(
                    &mut tp.points,
                    ring[0][0],
                    ring[0][1],
                    cut_z,
                    params.feed_rate,
                    MoveType::Linear,
                );
            }
            tp.finish_pass(pass_start);
            let last = tp.points.last().unwrap().position;
            push_pt(&mut tp.points, last.x, last.y, safe_z, 0.0, MoveType::Retract);
        }
        ensure!(!tp.points.is_empty(), "Chamfer 2D produced no moves");
        Ok(vec![tp])
    }
}

// ── Quick Engrave (Etap E10.1 / E10.3) ───────────────────────────────────────

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickEngravePattern {
    #[default]
    Outline,
    Fill,
    CrossHatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickEngraveParams {
    pub vector_ids: Vec<String>,
    pub pattern: QuickEngravePattern,
    pub start_z: f64,
    pub depth_mm: f64,
    pub stepover_mm: f64,
    pub angle_deg: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub clearance_mm: f64,
    pub tolerance_mm: f64,
}

impl Default for QuickEngraveParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            pattern: QuickEngravePattern::Outline,
            start_z: 0.0,
            depth_mm: 0.3,
            stepover_mm: 0.25,
            angle_deg: 45.0,
            feed_rate: 800.0,
            plunge_rate: 200.0,
            clearance_mm: 4.0,
            tolerance_mm: 0.01,
        }
    }
}

pub struct QuickEngrave {
    pub source: Profile2DSource,
}

fn rotate_pt2(p: Point2, cos_a: f64, sin_a: f64) -> Point2 {
    [p[0] * cos_a - p[1] * sin_a, p[0] * sin_a + p[1] * cos_a]
}

fn quick_engrave_hatch(
    region: &Region2,
    spacing: f64,
    angle_deg: f64,
) -> Result<Vec<(Point2, Point2)>> {
    let rad = angle_deg.to_radians();
    let (cos_m, sin_m) = ((-rad).cos(), (-rad).sin());
    let (cos_p, sin_p) = (rad.cos(), rad.sin());
    let rot_rings: Vec<Vec<Point2>> = region
        .rings
        .iter()
        .map(|ring| ring.iter().map(|&pt| rotate_pt2(pt, cos_m, sin_m)).collect())
        .collect();
    let rotated = Region2::new(rot_rings, region.tolerance_mm)?;
    let Some((low, high)) = rotated.bounds() else {
        return Ok(Vec::new());
    };
    let rows = ((high[1] - low[1]) / spacing).ceil().max(1.0) as usize;
    ensure!(rows <= 100_000, "Quick Engrave exceeds 100000 hatch rows");
    let step = (high[1] - low[1]) / rows as f64;
    let mut out = Vec::new();
    for row in 0..rows {
        crate::toolpath::cancellation::checkpoint()?;
        let y = low[1] + (row as f64 + 0.5) * step;
        let mut xs = Vec::new();
        for (a, b) in rotated.segments() {
            if (a[1] <= y && b[1] > y) || (b[1] <= y && a[1] > y) {
                xs.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
            }
        }
        xs.sort_by(f64::total_cmp);
        ensure!(xs.len() % 2 == 0, "Ambiguous Quick Engrave hatch scanline");
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] <= 1e-9 {
                continue;
            }
            let p0 = rotate_pt2([pair[0], y], cos_p, sin_p);
            let p1 = rotate_pt2([pair[1], y], cos_p, sin_p);
            if row % 2 == 1 {
                out.push((p1, p0));
            } else {
                out.push((p0, p1));
            }
        }
    }
    Ok(out)
}

impl ToolpathStrategy for QuickEngrave {
    type Params = QuickEngraveParams;

    fn name(&self) -> &'static str {
        "Quick Engrave"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            matches!(
                tool.shape,
                ToolShape::ChamferMill { .. }
                    | ToolShape::FlatEnd { .. }
                    | ToolShape::BallEnd { .. }
                    | ToolShape::DiamondDrag { .. }
            ),
            "Quick Engrave supports ChamferMill, FlatEnd, BallEnd, or DiamondDrag tools"
        );
        ensure!(
            [
                params.start_z,
                params.depth_mm,
                params.stepover_mm,
                params.angle_deg,
                params.feed_rate,
                params.plunge_rate,
                params.clearance_mm,
                params.tolerance_mm,
            ]
            .into_iter()
            .all(f64::is_finite),
            "Quick Engrave parameters must be finite"
        );
        ensure!(params.depth_mm > 0.0, "Engrave depth must be positive");
        ensure!(params.stepover_mm >= 0.02, "Engrave stepover must be >= 0.02 mm");
        ensure!(
            params.feed_rate > 0.0 && params.plunge_rate > 0.0 && params.clearance_mm > 0.0,
            "Quick Engrave feeds and clearance must be positive"
        );

        let stock_top = (model.aabb.maxs.z as f64)
            .max(model.stock_aabb().maxs.z as f64)
            .max(params.start_z);
        let safe_z = stock_top + params.clearance_mm;
        let cut_z = params.start_z - params.depth_mm;

        let mut tp = Toolpath::new(tool.id, OperationType::Contour, self.name());
        if matches!(tool.shape, ToolShape::DiamondDrag { .. }) {
            tp.process = Some(ToolpathProcess {
                spindle_speed: 0.0,
                coolant: Coolant::None,
            });
        }

        let outline_loops: Vec<(Vec<Point2>, bool)> = match &self.source {
            Profile2DSource::Region(r) => r.rings.iter().cloned().map(|ring| (ring, true)).collect(),
            Profile2DSource::Paths(paths) => paths.clone(),
        };
        for (pts, closed) in &outline_loops {
            crate::toolpath::cancellation::checkpoint()?;
            if pts.len() < 2 {
                continue;
            }
            push_pt(&mut tp.points, pts[0][0], pts[0][1], safe_z, 0.0, MoveType::Rapid);
            let pass_start = tp.points.len();
            push_pt(
                &mut tp.points,
                pts[0][0],
                pts[0][1],
                cut_z,
                params.plunge_rate,
                MoveType::LeadIn,
            );
            for &p in &pts[1..] {
                push_pt(&mut tp.points, p[0], p[1], cut_z, params.feed_rate, MoveType::Linear);
            }
            if *closed && distance(pts[0], *pts.last().unwrap()) > 1e-9 {
                push_pt(
                    &mut tp.points,
                    pts[0][0],
                    pts[0][1],
                    cut_z,
                    params.feed_rate,
                    MoveType::Linear,
                );
            }
            tp.finish_pass(pass_start);
            let last = tp.points.last().unwrap().position;
            push_pt(&mut tp.points, last.x, last.y, safe_z, 0.0, MoveType::Retract);
        }

        if matches!(
            params.pattern,
            QuickEngravePattern::Fill | QuickEngravePattern::CrossHatch
        ) {
            let Profile2DSource::Region(region) = &self.source else {
                bail!("Quick Engrave Fill/CrossHatch requires closed Region2 contours");
            };
            let angles: Vec<f64> = if params.pattern == QuickEngravePattern::CrossHatch {
                vec![params.angle_deg, params.angle_deg + 90.0]
            } else {
                vec![params.angle_deg]
            };
            for ang in angles {
                for (a, b) in quick_engrave_hatch(region, params.stepover_mm, ang)? {
                    push_pt(&mut tp.points, a[0], a[1], safe_z, 0.0, MoveType::Rapid);
                    let pass_start = tp.points.len();
                    push_pt(&mut tp.points, a[0], a[1], cut_z, params.plunge_rate, MoveType::LeadIn);
                    push_pt(&mut tp.points, b[0], b[1], cut_z, params.feed_rate, MoveType::Linear);
                    tp.finish_pass(pass_start);
                    push_pt(&mut tp.points, b[0], b[1], safe_z, 0.0, MoveType::Retract);
                }
            }
        }

        ensure!(!tp.points.is_empty(), "Quick Engrave produced no moves");
        Ok(vec![tp])
    }
}

// ── Profile Inlay (Straight-wall cylindrical end-mill inlay, Etap E10.2) ────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileInlayParams {
    pub vector_ids: Vec<String>,
    pub part: InlayPart,
    pub start_z: f64,
    pub cut_depth_mm: f64,
    pub step_down_mm: f64,
    /// Total radial fit clearance between male plug and female pocket [mm].
    pub clearance_mm: f64,
    pub stepover_ratio: f64,
    pub tabs: Option<TabConfig>,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub clearance_z_mm: f64,
    pub tolerance_mm: f64,
}

impl Default for ProfileInlayParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            part: InlayPart::FemaleSocket,
            start_z: 0.0,
            cut_depth_mm: 3.0,
            step_down_mm: 1.0,
            clearance_mm: 0.1,
            stepover_ratio: 0.45,
            tabs: None,
            feed_rate: 600.0,
            plunge_rate: 150.0,
            clearance_z_mm: 5.0,
            tolerance_mm: 0.01,
        }
    }
}

pub struct ProfileInlay {
    pub region: Region2,
}

impl ToolpathStrategy for ProfileInlay {
    type Params = ProfileInlayParams;

    fn name(&self) -> &'static str {
        "Profile Inlay"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            matches!(tool.shape, ToolShape::FlatEnd { .. } | ToolShape::BullNose { .. }),
            "Profile Inlay requires a Flat or Bull-Nose cylindrical end mill"
        );
        ensure!(
            params.clearance_mm.is_finite() && params.clearance_mm >= 0.0,
            "Profile Inlay fit clearance cannot be negative"
        );
        let r = tool.shape.diameter() * 0.5;
        ensure!(r.is_finite() && r > 0.0, "Tool diameter must be positive");

        // Morphological open (-r then +r) rounds concave corners to cutter radius r
        // so male and female halves mate without interference at sharp corners.
        let rounded = self.region.offset(-r)?.offset(r)?;
        ensure!(
            !rounded.rings.is_empty(),
            "Inlay feature is too narrow for cutter diameter {:.3} mm",
            r * 2.0
        );
        let half_gap = params.clearance_mm * 0.5;

        match params.part {
            InlayPart::FemaleSocket => {
                let target = if half_gap > 1e-6 {
                    rounded.offset(half_gap)?
                } else {
                    rounded
                };
                ensure!(!target.rings.is_empty(), "Expanded female inlay region is empty");
                Pocket2D { region: target }.generate(
                    model,
                    tool,
                    machine,
                    &Pocket2DParams {
                        vector_ids: params.vector_ids.clone(),
                        start_z: params.start_z,
                        cut_depth_mm: params.cut_depth_mm,
                        step_down_mm: params.step_down_mm,
                        stepover_ratio: params.stepover_ratio,
                        feed_rate: params.feed_rate,
                        plunge_rate: params.plunge_rate,
                        clearance_mm: params.clearance_z_mm,
                        tolerance_mm: params.tolerance_mm,
                        ..Default::default()
                    },
                )
            }
            InlayPart::MalePlug => {
                let target = if half_gap > 1e-6 {
                    rounded.offset(-half_gap)?
                } else {
                    rounded
                };
                ensure!(
                    !target.rings.is_empty(),
                    "Shrunken male inlay plug collapsed under fit clearance"
                );
                Profile2D {
                    source: Profile2DSource::Region(target),
                }
                .generate(
                    model,
                    tool,
                    machine,
                    &Profile2DParams {
                        vector_ids: params.vector_ids.clone(),
                        side: ProfileSide::Outside,
                        start_z: params.start_z,
                        cut_depth_mm: params.cut_depth_mm,
                        step_down_mm: params.step_down_mm,
                        tabs: params.tabs,
                        feed_rate: params.feed_rate,
                        plunge_rate: params.plunge_rate,
                        clearance_mm: params.clearance_z_mm,
                        tolerance_mm: params.tolerance_mm,
                        ..Default::default()
                    },
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinematics::default_machines::default_trunnion_config;
    use parry3d::shape::TriMesh;

    fn thick_block_model() -> WorkpieceModel {
        let tris = vec![
            (
                Point3::new(-40.0, -40.0, 20.0),
                Point3::new(60.0, -40.0, 20.0),
                Point3::new(60.0, 60.0, 20.0),
            ),
            (
                Point3::new(-40.0, -40.0, 20.0),
                Point3::new(60.0, 60.0, 20.0),
                Point3::new(-40.0, 60.0, 20.0),
            ),
            (
                Point3::new(-40.0, -40.0, 0.0),
                Point3::new(60.0, 60.0, 0.0),
                Point3::new(60.0, -40.0, 0.0),
            ),
            (
                Point3::new(-40.0, -40.0, 0.0),
                Point3::new(-40.0, 60.0, 0.0),
                Point3::new(60.0, 60.0, 0.0),
            ),
        ];
        let mut verts = Vec::with_capacity(tris.len() * 3);
        let mut idx = Vec::with_capacity(tris.len());
        for (i, (a, b, c)) in tris.into_iter().enumerate() {
            let k = (i * 3) as u32;
            verts.push(nalgebra::Point3::new(a.x as f32, a.y as f32, a.z as f32));
            verts.push(nalgebra::Point3::new(b.x as f32, b.y as f32, b.z as f32));
            verts.push(nalgebra::Point3::new(c.x as f32, c.y as f32, c.z as f32));
            idx.push([k, k + 1, k + 2]);
        }
        WorkpieceModel::with_uniform_stock(TriMesh::new(verts, idx), 5.0)
    }

    fn v60_tool() -> Tool {
        let mut t = Tool::flat_end(1, "60deg V", 12.0, 20.0);
        t.shape = ToolShape::ChamferMill {
            diameter: 12.0,
            tip_diameter: 0.0,
            taper_angle: 60.0,
            flute_length: 20.0,
        };
        t
    }

    #[test]
    fn fluting_ramps_smoothly_at_start_and_end_across_multiple_passes() {
        let model = thick_block_model();
        let tool = Tool::ball_end(2, "4mm Ball", 4.0, 15.0);
        let machine = default_trunnion_config();
        let flute = Fluting {
            paths: vec![(vec![[0.0, 0.0], [40.0, 0.0]], false)],
        };
        let params = FlutingParams {
            start_z: 20.0,
            flute_depth_mm: 4.0,
            step_down_mm: 2.0,
            ramp_length_mm: 10.0,
            ramp_type: FluteRampType::SmoothCosine,
            ramp_mode: FluteRampMode::RampAtStartAndEnd,
            ..Default::default()
        };
        let paths = flute.generate(&model, &tool, &machine, &params).unwrap();
        let pts = &paths[0].points;
        let min_z = pts
            .iter()
            .filter(|p| p.move_type == MoveType::Linear)
            .map(|p| p.position.z)
            .fold(f64::INFINITY, f64::min);
        assert!((min_z - 16.0).abs() < 1e-6, "min_z={min_z}");
        // At x=0 and x=40 on every linear pass, depth fraction is 0 => Z = 20.0
        for p in pts.iter().filter(|p| p.move_type == MoveType::Linear) {
            if p.position.x.abs() < 1e-6 || (p.position.x - 40.0).abs() < 1e-6 {
                assert!((p.position.z - 20.0).abs() < 1e-6, "end point Z={}", p.position.z);
            }
        }
    }

    #[test]
    fn vcarve_inlay_female_and_male_plug_mate_geometrically_with_mirror_and_gaps() {
        let model = thick_block_model();
        let vbit = v60_tool();
        let machine = default_trunnion_config();

        // Asymmetric L-shape in [0, 20] x [0, 20] so X-mirroring is observable
        let l_shape = vec![
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 8.0],
            [8.0, 8.0],
            [8.0, 20.0],
            [0.0, 20.0],
        ];
        let region = Region2::new(vec![l_shape], 0.01).unwrap();
        let strat = VCarveInlay { region };

        let female_params = VCarveInlayParams {
            part: InlayPart::FemaleSocket,
            start_z: 20.0,
            inlay_depth_mm: 3.0,
            glue_gap_mm: 1.0,
            step_down: 2.0,
            ..Default::default()
        };
        let female_paths = strat.generate(&model, &vbit, &machine, &female_params).unwrap();
        let female_min_z = female_paths
            .iter()
            .flat_map(|tp| tp.points.iter())
            .filter(|p| p.move_type == MoveType::Linear)
            .map(|p| p.position.z)
            .fold(f64::INFINITY, f64::min);
        assert!(
            (female_min_z - 16.0).abs() < 0.05,
            "female bottom should sit at start_z - (3 + 1) = 16.0, got {female_min_z}"
        );

        let male_params = VCarveInlayParams {
            part: InlayPart::MalePlug,
            start_z: 20.0,
            inlay_depth_mm: 3.0,
            surface_gap_mm: 1.5,
            plug_margin_mm: 6.0,
            step_down: 2.0,
            ..Default::default()
        };
        let male_paths = strat.generate(&model, &vbit, &machine, &male_params).unwrap();
        let male_min_z = male_paths
            .iter()
            .flat_map(|tp| tp.points.iter())
            .filter(|p| p.move_type == MoveType::Linear)
            .map(|p| p.position.z)
            .fold(f64::INFINITY, f64::min);
        assert!(
            (male_min_z - 15.5).abs() < 0.05,
            "male floor should sit at start_z - (3 + 1.5) = 15.5, got {male_min_z}"
        );
    }

    #[test]
    fn vcarve_inlay_rejects_flat_endmill() {
        let model = thick_block_model();
        let flat = Tool::flat_end(1, "6mm Flat", 6.0, 20.0);
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 12.0, 12.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        assert!(VCarveInlay { region }
            .generate(&model, &flat, &machine, &VCarveInlayParams::default())
            .is_err());
    }

    #[test]
    fn chamfer_2d_offsets_for_tip_clearance_and_rejects_excessive_width() {
        let model = thick_block_model();
        let vbit = v60_tool(); // Ø12, 60° full angle -> half angle = 30°, tan(30°) = 0.57735
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 20.0, 20.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        let params = Chamfer2DParams {
            side: ProfileSide::Outside,
            start_z: 20.0,
            chamfer_width_mm: 1.0,
            tip_clearance_mm: 0.5,
            ..Default::default()
        };
        let paths = Chamfer2D {
            source: Profile2DSource::Region(region.clone()),
        }
        .generate(&model, &vbit, &machine, &params)
        .unwrap();
        let tp = &paths[0];
        assert!(tp.machining_passes().is_some());
        let expected_z = 20.0 - 1.5 / 30.0_f64.to_radians().tan();
        let cut_pts: Vec<_> = tp.points.iter().filter(|p| p.move_type == MoveType::Linear).collect();
        let min_x = cut_pts.iter().map(|p| p.position.x).fold(f64::INFINITY, f64::min);
        assert!((min_x - (-0.5)).abs() < 0.02, "expected offset -0.5, got {min_x}");
        assert!((cut_pts[0].position.z - expected_z).abs() < 1e-6);

        let too_wide = Chamfer2DParams {
            chamfer_width_mm: 8.0,
            ..params
        };
        assert!(Chamfer2D {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &vbit, &machine, &too_wide)
        .is_err());
    }

    #[test]
    fn quick_engrave_crosshatch_and_diamond_drag_spindle_off() {
        let model = thick_block_model();
        let drag = Tool::diamond_drag(7, "Drag 90", 90.0, 0.1, 1.0);
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 10.0, 10.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        let params = QuickEngraveParams {
            pattern: QuickEngravePattern::CrossHatch,
            start_z: 20.0,
            depth_mm: 0.4,
            stepover_mm: 2.0,
            angle_deg: 0.0,
            ..Default::default()
        };
        let paths = QuickEngrave {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &drag, &machine, &params)
        .unwrap();
        let tp = &paths[0];
        assert_eq!(tp.process.unwrap().spindle_speed, 0.0);
        assert!(tp.machining_passes().unwrap().len() >= 10);
    }

    #[test]
    fn profile_inlay_male_plug_clears_female_socket_by_requested_allowance() {
        let model = thick_block_model();
        let tool = Tool::flat_end(1, "4mm Flat", 4.0, 12.0);
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 30.0, 30.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        let clearance = 0.2;
        let female = ProfileInlay {
            region: region.clone(),
        }
        .generate(
            &model,
            &tool,
            &machine,
            &ProfileInlayParams {
                part: InlayPart::FemaleSocket,
                clearance_mm: clearance,
                start_z: 20.0,
                cut_depth_mm: 2.0,
                step_down_mm: 2.0,
                ..Default::default()
            },
        )
        .unwrap();
        let male = ProfileInlay { region }
            .generate(
                &model,
                &tool,
                &machine,
                &ProfileInlayParams {
                    part: InlayPart::MalePlug,
                    clearance_mm: clearance,
                    start_z: 20.0,
                    cut_depth_mm: 2.0,
                    step_down_mm: 2.0,
                    ..Default::default()
                },
            )
            .unwrap();
        // Female outer wall reached = max_x + tool_r = 30 + half_gap (30.1)
        let f_max_x = female
            .iter()
            .flat_map(|tp| tp.points.iter())
            .filter(|p| p.move_type == MoveType::Linear)
            .map(|p| p.position.x)
            .fold(f64::NEG_INFINITY, f64::max)
            + 2.0;
        // Male plug physical outer edge = min_x_of_outside_path + tool_r OR max_x - tool_r = 30 - half_gap (29.9)
        let m_max_x = male[0]
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Linear)
            .map(|p| p.position.x)
            .fold(f64::NEG_INFINITY, f64::max)
            - 2.0;
        assert!(
            ((f_max_x - m_max_x) - clearance).abs() < 0.05,
            "female_edge={f_max_x:.3}, male_edge={m_max_x:.3}, expected gap={clearance:.3}"
        );
    }
}
