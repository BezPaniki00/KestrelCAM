//! Outline V-carve. Unlike bitmap raster engraving, XY and depth follow the
//! medial axis of a closed vector region, including curved island branches.
use crate::geometry2d::{
    medial::{vcarve_medial, DepthPoint, DepthPolyline, MedialSettings, VBit, VCarveError},
    Region2,
};
use crate::{
    MachineConfig, MoveType, OperationType, Tool, Toolpath, ToolpathPoint, ToolpathStrategy,
    WorkpieceModel,
};
use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineVCarveParams {
    pub vector_ids: Vec<String>,
    pub reference_z: f64,
    pub max_depth: f64,
    pub step_down: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub clearance_mm: f64,
    pub tolerance: f64,
    pub sample_step_mm: f64,
    pub flat_bottom: Option<FlatBottomParams>,
    /// Explicitly accept a partial top outline when the flat tip cannot
    /// enter narrow features. Defaults to requiring the entire outline.
    pub allow_partial_outline: bool,
    #[serde(default)]
    pub surface_projection: Option<OutlineSurfaceProjection>,
}

/// Optional 3D surface projection and full-cutter compensation for
/// `Outline V-Carve` on curved meshes/STEP models (Etap E7).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineSurfaceProjection {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::surface::selection::ProjectionFace>,
    pub max_slope_deg: f64,
    pub allowed_gouge_mm: f64,
    pub contact_tolerance_mm: f64,
    pub lift_margin_mm: f64,
    /// Advisory threshold for a point witness on the original workpiece.
    pub residual_warning_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish: Option<crate::surface::outline_finish::FinishParams>,
}

impl Default for OutlineSurfaceProjection {
    fn default() -> Self {
        Self {
            enabled: false,
            face: None,
            max_slope_deg: 70.0,
            allowed_gouge_mm: 0.03,
            contact_tolerance_mm: 0.01,
            lift_margin_mm: 0.05,
            residual_warning_mm: 0.1,
            finish: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FlatBottomParams {
    pub depth_mm: f64,
    pub floor_tolerance_mm: f64,
    pub clearing: Option<FlatClearingParams>,
}
impl Default for FlatBottomParams {
    fn default() -> Self {
        Self {
            depth_mm: 1.,
            floor_tolerance_mm: 0.02,
            clearing: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FlatClearingParams {
    pub tool_id: u32,
    pub step_down_mm: f64,
    pub stepover_ratio: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub spindle_speed: f64,
    pub coolant: crate::Coolant,
}
impl Default for FlatClearingParams {
    fn default() -> Self {
        Self {
            tool_id: 1,
            step_down_mm: 0.5,
            stepover_ratio: 0.45,
            feed_rate: 600.,
            plunge_rate: 150.,
            spindle_speed: 10000.,
            coolant: crate::Coolant::None,
        }
    }
}
impl Default for OutlineVCarveParams {
    fn default() -> Self {
        Self {
            vector_ids: vec![],
            reference_z: 0.,
            max_depth: 5.,
            step_down: 0.5,
            feed_rate: 400.,
            plunge_rate: 100.,
            clearance_mm: 5.,
            tolerance: 0.01,
            sample_step_mm: 0.5,
            flat_bottom: None,
            allow_partial_outline: false,
            surface_projection: None,
        }
    }
}
pub struct OutlineVCarve {
    pub region: Region2,
}
impl ToolpathStrategy for OutlineVCarve {
    type Params = OutlineVCarveParams;
    fn name(&self) -> &str {
        "Outline V-Carve"
    }
    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        p: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        self.generate_with_clearing_tool(model, tool, None, _machine, p)
    }
}
impl OutlineVCarve {
    /// The secondary tool is resolved from the document's tool library by its
    /// stable T identity. A missing tool is an error, never a diameter guess.
    pub fn generate_with_clearing_tool(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        clearing_tool: Option<&Tool>,
        _machine: &MachineConfig,
        p: &OutlineVCarveParams,
    ) -> Result<Vec<Toolpath>> {
        self.generate_with_history(model, tool, clearing_tool, _machine, p, &[], &[])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn generate_with_history(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        clearing_tool: Option<&Tool>,
        _machine: &MachineConfig,
        p: &OutlineVCarveParams,
        prior: &[Toolpath],
        tools: &[Tool],
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            [
                p.reference_z,
                p.max_depth,
                p.step_down,
                p.feed_rate,
                p.plunge_rate,
                p.clearance_mm,
                p.tolerance,
                p.sample_step_mm
            ]
            .into_iter()
            .all(f64::is_finite),
            "Outline V-carve parameters must be finite"
        );
        ensure!(
            p.step_down > 0. && p.feed_rate > 0. && p.plunge_rate > 0. && p.clearance_mm > 0.,
            "Step-down, feeds and clearance must be positive"
        );
        if let Some(sp) = p.surface_projection.as_ref().filter(|sp| sp.enabled) {
            ensure!(
                !p.allow_partial_outline,
                "Partial Outline V-Carve is only available on a plane"
            );
            ensure!(
                [
                    sp.max_slope_deg,
                    sp.allowed_gouge_mm,
                    sp.contact_tolerance_mm,
                    sp.lift_margin_mm,
                    sp.residual_warning_mm,
                ]
                .into_iter()
                .all(f64::is_finite),
                "Outline surface projection parameters must be finite"
            );
            ensure!(
                sp.max_slope_deg > 0. && sp.max_slope_deg < 89.,
                "Surface projection max slope must be in (0, 89) degrees"
            );
            ensure!(
                sp.allowed_gouge_mm > 0.
                    && sp.residual_warning_mm > 0.
                    && sp.contact_tolerance_mm >= 1e-5
                    && sp.lift_margin_mm >= sp.contact_tolerance_mm
                    && sp.lift_margin_mm >= 2e-4,
                "Invalid surface projection gouge/contact/lift or residual tolerances"
            );
            let safe_z = (model.stock_aabb().maxs.z as f64)
                .max(model.aabb.maxs.z as f64)
                .max(p.reference_z)
                + p.clearance_mm;
            let projection = crate::toolpath::projection::ProjectionParams {
                reference_z: p.reference_z,
                safe_z,
                max_segment_mm: p.sample_step_mm.clamp(0.05, 2.0),
                max_slope_deg: sp.max_slope_deg,
            };
            let sweep_tol = (sp.contact_tolerance_mm * 0.4)
                .max(1e-4)
                .min(sp.lift_margin_mm * 0.45);
            let settings = crate::surface::compensated_path::CompensationSettings {
                contact: crate::surface::contact::ContactSettings {
                    tolerance_mm: sp.contact_tolerance_mm,
                    max_cells: 200_000,
                    max_triangles: 100_000,
                },
                sweep: crate::surface::sweep_contact::SweepContactSettings {
                    allowed_gouge_mm: sp.allowed_gouge_mm,
                    tolerance_mm: sweep_tol,
                    max_cells: 200_000,
                    max_triangles: 100_000,
                },
                lift_margin_mm: sp.lift_margin_mm,
                safe_z,
                max_split_depth: 16,
                max_points: 500_000,
                max_contact_queries: 200_000,
                max_sweep_queries: 200_000,
                max_total_cells: 5_000_000,
            };
            let candidate = crate::surface::compensated_path::generate_outline_candidates(
                model,
                &self.region,
                tool,
                clearing_tool,
                _machine,
                p,
                &projection,
                settings,
            )?;
            if let Some(finish) = sp.finish {
                return crate::surface::outline_finish::finish_outline(
                    model,
                    &self.region,
                    tool,
                    p,
                    &projection,
                    settings,
                    finish,
                    tools,
                    prior,
                    candidate.paths,
                );
            }
            return Ok(candidate.paths);
        }
        let bit = VBit::from_tool(tool)?;
        let mut partial_area = None;
        if bit.tip_diameter > 0. {
            let reach = crate::geometry2d::reachability::audit_vbit_reachability(
                &self.region,
                bit,
                p.tolerance,
            )?;
            let tip = bit.tip_diameter;
            if reach.centre_region.rings.is_empty() {
                return Err(VCarveError::NoTipFit { tip }.into());
            }
            if !reach.within_tolerance {
                if !p.allow_partial_outline {
                    return Err(VCarveError::IncompleteOutline {
                        tip,
                        tolerance: p.tolerance,
                    }
                    .into());
                }
                // Keep the original boundaries for depth. The medial solver
                // splits branches at the tip radius and verifies each sweep.
                partial_area = Some(reach.unreachable_area_mm2);
            }
        }
        let mut clearing_radius = None;
        if let Some(flat) = &p.flat_bottom {
            ensure!(
                flat.depth_mm <= p.max_depth,
                "Flat bottom exceeds the operation's maximum depth"
            );
            if let Some(clearing) = &flat.clearing {
                let secondary = clearing_tool.ok_or_else(|| {
                    anyhow::anyhow!("Clearing tool T{} is missing", clearing.tool_id)
                })?;
                ensure!(
                    secondary.id == clearing.tool_id && secondary.id != tool.id,
                    "Flat-bottom clearing requires its own tool identity"
                );
                let crate::ToolShape::FlatEnd {
                    diameter,
                    flute_length,
                } = secondary.shape
                else {
                    anyhow::bail!("Flat-bottom clearing requires a flat end mill");
                };
                ensure!(
                    diameter.is_finite()
                        && diameter > 0.
                        && flute_length.is_finite()
                        && flute_length >= flat.depth_mm,
                    "Clearing cutter cannot reach the floor"
                );
                ensure!(
                    [
                        clearing.step_down_mm,
                        clearing.stepover_ratio,
                        clearing.feed_rate,
                        clearing.plunge_rate,
                        clearing.spindle_speed
                    ]
                    .into_iter()
                    .all(|v| v.is_finite() && v > 0.),
                    "Clearing cutting data must be finite and positive"
                );
                clearing_radius = Some(diameter * 0.5);
            }
        }
        let floor_plan = p
            .flat_bottom
            .as_ref()
            .map(|flat| {
                crate::geometry2d::floor::plan_floor_with_policy(
                    &self.region,
                    bit,
                    flat.depth_mm,
                    flat.floor_tolerance_mm,
                    clearing_radius,
                    flat.clearing
                        .as_ref()
                        .map(|c| c.stepover_ratio)
                        .unwrap_or(0.45),
                    p.allow_partial_outline,
                )
            })
            .transpose()?;
        let solution = vcarve_medial(
            &self.region,
            bit,
            MedialSettings {
                tolerance_mm: p.tolerance,
                sample_step_mm: p.sample_step_mm,
                max_depth_mm: p.max_depth,
                flat_depth_mm: p.flat_bottom.as_ref().map(|f| f.depth_mm),
            },
        )?;
        let safe_z = (model.stock_aabb().maxs.z as f64)
            .max(model.aabb.maxs.z as f64)
            .max(p.reference_z)
            + p.clearance_mm;
        let actual_depth = solution
            .paths
            .iter()
            .flat_map(|p| &p.points)
            .map(|p| p.depth)
            .fold(0., f64::max);
        let passes = depth_pass_count(actual_depth, p.step_down);
        ensure!(passes <= 1000, "V-carve exceeds 1000 depth passes");
        let mut paths = Vec::new();
        let mut total = 0;
        if let (Some(plan), Some(flat)) = (&floor_plan, &p.flat_bottom) {
            if let (Some(clearing), Some(secondary)) = (&flat.clearing, clearing_tool) {
                let process = crate::ToolpathProcess {
                    spindle_speed: clearing.spindle_speed,
                    coolant: clearing.coolant,
                };
                append_floor_passes(
                    &mut paths,
                    &mut total,
                    &plan.clearing_paths,
                    secondary.id,
                    p.reference_z,
                    flat.depth_mm,
                    clearing.step_down_mm,
                    clearing.feed_rate,
                    clearing.plunge_rate,
                    safe_z,
                    Some(process),
                    "Flat-bottom clearing",
                )?;
            }
        }
        // A feature as wide as the tip can yield a zero-depth branch.
        // Such a traverse along the stock surface removes no material.
        let branches = solution
            .paths
            .into_iter()
            .filter(|branch| {
                bit.tip_diameter == 0. || branch.points.iter().any(|point| point.depth > 0.)
            })
            .collect();
        for (index, (branch, branch_passes)) in join_medial_branches(branches, p.step_down)?
            .into_iter()
            .enumerate()
        {
            for pass in 1..=branch_passes {
                crate::toolpath::cancellation::checkpoint()?;
                let limit = pass as f64 * p.step_down;
                let mut path = Toolpath::new(
                    tool.id,
                    OperationType::Contour,
                    format!("Outline V-carve branch {} pass {pass}", index + 1),
                );
                let first = branch.front().unwrap();
                let last = branch.back().unwrap();
                path.points.push(ToolpathPoint::rapid(Point3::new(
                    first.xy[0],
                    first.xy[1],
                    safe_z,
                )));
                for (i, point) in branch.iter().enumerate() {
                    path.points.push(ToolpathPoint {
                        position: Point3::new(
                            point.xy[0],
                            point.xy[1],
                            p.reference_z - point.depth.min(limit),
                        ),
                        orientation: Vector3::z_axis(),
                        feed_rate: if i == 0 { p.plunge_rate } else { p.feed_rate },
                        move_type: if i == 0 {
                            MoveType::LeadIn
                        } else {
                            MoveType::Linear
                        },
                    });
                }
                path.finish_pass(2);
                path.points.push(ToolpathPoint::retract(Point3::new(
                    last.xy[0], last.xy[1], safe_z,
                )));
                total += path.points.len();
                ensure!(
                    total <= 2_000_000,
                    "Outline V-carve exceeds two million toolpath points"
                );
                paths.push(path);
            }
        }
        if let (Some(plan), Some(flat)) = (&floor_plan, &p.flat_bottom) {
            append_floor_passes(
                &mut paths,
                &mut total,
                &plan.vbit_paths,
                tool.id,
                p.reference_z,
                flat.depth_mm,
                p.step_down,
                p.feed_rate,
                p.plunge_rate,
                safe_z,
                None,
                "V-bit floor rest",
            )?;
        }
        let first = paths.first_mut().ok_or(VCarveError::NoTipFit {
            tip: bit.tip_diameter,
        })?;
        let floor_mm2 = floor_plan
            .as_ref()
            .map_or(0., |plan| plan.omitted_floor_mm2);
        if partial_area.is_some() || floor_mm2 > 0. {
            first.partial_outline = Some(crate::toolpath::PartialOutline {
                top_mm2: partial_area.unwrap_or(0.),
                floor_mm2,
            });
        }
        Ok(paths)
    }
}

// tan(45°) can turn a nominal 1 mm cut into 1.0000000000000002 mm.
// Remove only arithmetic roundoff, never a geometric tolerance or a real layer.
fn depth_pass_count(depth: f64, step: f64) -> usize {
    let ratio = depth / step;
    if !ratio.is_finite() {
        return usize::MAX;
    }
    (ratio - 8. * f64::EPSILON * ratio).ceil().max(1.) as usize
}

// Matching endpoints at the same depth and pass count can share a chain.
// Every cutting segment stays on a validated medial segment, even when reversed.
fn join_medial_branches(
    branches: Vec<DepthPolyline>,
    step_down: f64,
) -> anyhow::Result<Vec<(VecDeque<DepthPoint>, usize)>> {
    let node = |point: &DepthPoint, passes| {
        let bits = |value: f64| if value == 0. { 0 } else { value.to_bits() };
        (
            passes,
            bits(point.xy[0]),
            bits(point.xy[1]),
            bits(point.depth),
        )
    };
    let mut endpoints = BTreeMap::<_, VecDeque<(usize, bool)>>::new();
    let mut unused = Vec::with_capacity(branches.len());
    for (index, branch) in branches.into_iter().enumerate() {
        crate::toolpath::cancellation::checkpoint()?;
        let depth = branch.points.iter().map(|p| p.depth).fold(0., f64::max);
        let passes = depth_pass_count(depth, step_down);
        for (at_start, point) in [
            (true, &branch.points[0]),
            (false, branch.points.last().unwrap()),
        ] {
            endpoints
                .entry(node(point, passes))
                .or_default()
                .push_back((index, at_start));
        }
        unused.push(Some((branch.points, passes)));
    }
    let mut chains = Vec::new();
    for index in 0..unused.len() {
        let Some((points, passes)) = unused[index].take() else {
            continue;
        };
        let mut chain = VecDeque::from(points);
        for from_back in [true, false] {
            loop {
                let end = if from_back {
                    chain.back()
                } else {
                    chain.front()
                }
                .unwrap();
                let Some(neighbors) = endpoints.get_mut(&node(end, passes)) else {
                    break;
                };
                let Some((mut points, starts_at_join)) =
                    std::iter::from_fn(|| neighbors.pop_front()).find_map(|(idx, at_start)| {
                        unused[idx].take().map(|(points, _)| (points, at_start))
                    })
                else {
                    break;
                };
                if !starts_at_join {
                    points.reverse();
                }
                for point in points.into_iter().skip(1) {
                    if from_back {
                        chain.push_back(point);
                    } else {
                        chain.push_front(point);
                    }
                }
            }
        }
        chains.push((chain, passes));
    }
    order_medial_chains_nearest_neighbor(chains)
}

/// Reorder chained medial branches by nearest-neighbor continuity within each
/// pass-count group (shallowest pass counts first) so machining and playback
/// follow nearby features instead of raw Voronoi sweep-line order. The initial
/// chain keeps its original orientation and every branch keeps its exact
/// validated medial segments and depths.
fn order_medial_chains_nearest_neighbor(
    chains: Vec<(VecDeque<DepthPoint>, usize)>,
) -> anyhow::Result<Vec<(VecDeque<DepthPoint>, usize)>> {
    crate::toolpath::cancellation::checkpoint()?;
    if chains.len() <= 1 {
        return Ok(chains);
    }
    let dist_sq = |a: [f64; 2], b: [f64; 2]| {
        let dx = a[0] - b[0];
        let dy = a[1] - b[1];
        dx * dx + dy * dy
    };

    let mut groups: BTreeMap<usize, Vec<(VecDeque<DepthPoint>, usize)>> = BTreeMap::new();
    for item in chains {
        groups.entry(item.1).or_default().push(item);
    }

    let mut ordered = Vec::new();
    let mut prev_tail: Option<[f64; 2]> = None;

    for (_, group) in groups {
        let mut remaining: Vec<Option<(VecDeque<DepthPoint>, usize)>> =
            group.into_iter().map(Some).collect();
        let mut used = vec![false; remaining.len()];

        let (start_idx, start_reverse) = if let Some(tail) = prev_tail {
            let mut best_idx = 0usize;
            let mut best_rev = false;
            let mut best_dist = f64::INFINITY;
            for (idx, slot) in remaining.iter().enumerate() {
                let (chain, _) = slot.as_ref().unwrap();
                let front_d = dist_sq(tail, chain.front().unwrap().xy);
                let back_d = dist_sq(tail, chain.back().unwrap().xy);
                let (d, rev) = if back_d < front_d {
                    (back_d, true)
                } else {
                    (front_d, false)
                };
                if d < best_dist {
                    best_dist = d;
                    best_idx = idx;
                    best_rev = rev;
                }
            }
            (best_idx, best_rev)
        } else {
            (0, false)
        };

        let mut first = remaining[start_idx].take().unwrap();
        used[start_idx] = true;
        if start_reverse {
            first.0.make_contiguous().reverse();
        }
        prev_tail = Some(first.0.back().unwrap().xy);
        ordered.push(first);

        for _ in 1..remaining.len() {
            crate::toolpath::cancellation::checkpoint()?;
            let current_tail = prev_tail.unwrap();
            let mut best_idx = 0usize;
            let mut best_reverse = false;
            let mut best_dist = f64::INFINITY;
            for (idx, slot) in remaining.iter().enumerate() {
                if used[idx] {
                    continue;
                }
                let (chain, _) = slot.as_ref().unwrap();
                let front_d = dist_sq(current_tail, chain.front().unwrap().xy);
                let back_d = dist_sq(current_tail, chain.back().unwrap().xy);
                let (d, rev) = if back_d < front_d {
                    (back_d, true)
                } else {
                    (front_d, false)
                };
                if d < best_dist {
                    best_dist = d;
                    best_idx = idx;
                    best_reverse = rev;
                }
            }
            let mut next = remaining[best_idx].take().unwrap();
            used[best_idx] = true;
            if best_reverse {
                next.0.make_contiguous().reverse();
            }
            prev_tail = Some(next.0.back().unwrap().xy);
            ordered.push(next);
        }
    }
    Ok(ordered)
}

#[allow(clippy::too_many_arguments)]
fn append_floor_passes(
    paths: &mut Vec<Toolpath>,
    total: &mut usize,
    contours: &[Vec<crate::geometry2d::Point2>],
    tool_id: u32,
    reference_z: f64,
    depth: f64,
    step_down: f64,
    feed: f64,
    plunge: f64,
    safe_z: f64,
    process: Option<crate::ToolpathProcess>,
    name: &str,
) -> Result<()> {
    if contours.is_empty() {
        return Ok(());
    }
    let passes = depth_pass_count(depth, step_down);
    ensure!(passes <= 1000, "Flat floor exceeds 1000 depth passes");
    for pass in 1..=passes {
        let z = reference_z - (step_down * pass as f64).min(depth);
        for (index, contour) in contours.iter().enumerate() {
            let first = contour
                .first()
                .ok_or_else(|| anyhow::anyhow!("Empty floor contour"))?;
            let last = contour.last().unwrap();
            let mut path = Toolpath::new(
                tool_id,
                OperationType::Contour,
                format!("{name} contour {} pass {pass}", index + 1),
            );
            path.process = process;
            path.points.push(ToolpathPoint::rapid(Point3::new(
                first[0], first[1], safe_z,
            )));
            for (i, point) in contour.iter().enumerate() {
                path.points.push(ToolpathPoint {
                    position: Point3::new(point[0], point[1], z),
                    orientation: Vector3::z_axis(),
                    feed_rate: if i == 0 { plunge } else { feed },
                    move_type: if i == 0 {
                        MoveType::LeadIn
                    } else {
                        MoveType::Linear
                    },
                });
            }
            path.finish_pass(2);
            path.points.push(ToolpathPoint::retract(Point3::new(
                last[0], last[1], safe_z,
            )));
            *total += path.points.len();
            ensure!(
                *total <= 2_000_000,
                "Outline V-carve exceeds two million toolpath points"
            );
            paths.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_past_a_step_does_not_repeat_the_final_pass() {
        assert_eq!(depth_pass_count(1. / 45_f64.to_radians().tan(), 1.), 1);
        assert_eq!(depth_pass_count(0.1 + 0.2, 0.1), 3);
        assert_eq!(depth_pass_count(1.000000001, 0.5), 3);
        assert_eq!(depth_pass_count(1., 1e-320), usize::MAX);
    }

    #[test]
    fn adjacent_medial_branches_join_without_bridging_a_gap_or_changing_pass_count() {
        let branch = |from, to, end_depth| DepthPolyline {
            points: vec![
                DepthPoint {
                    xy: [from, 0.],
                    depth: 0.4,
                },
                DepthPoint {
                    xy: [to, 0.],
                    depth: end_depth,
                },
            ],
        };
        let chains = join_medial_branches(
            vec![
                branch(1., 2., 0.4),
                branch(0., 1., 0.4),
                branch(3., 2., 0.4),
                branch(3.00001, 4., 0.4),
                branch(3., 5., 0.9),
            ],
            0.5,
        ).unwrap();
        assert_eq!(chains.len(), 3);
        let (points, passes) = &chains[0];
        assert_eq!(*passes, 1);
        assert_eq!(
            points.iter().map(|p| p.xy[0]).collect::<Vec<_>>(),
            [0., 1., 2., 3.]
        );
        assert_eq!(chains[1].0[0].xy[0], 3.00001);
        assert_eq!(chains[2].1, 2);
    }
    use crate::ToolShape;
    fn model() -> WorkpieceModel {
        crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap()
    }
    #[test]
    fn multipass_paths_have_axial_links_and_exact_final_rectangle_depth() {
        let region =
            Region2::new(vec![vec![[0., 0.], [8., 0.], [8., 2.], [0., 2.]]], 0.01).unwrap();
        let mut tool = Tool::flat_end(3, "V90", 6., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        let p = OutlineVCarveParams {
            step_down: 0.3,
            reference_z: 5.,
            ..Default::default()
        };
        let paths = OutlineVCarve { region }
            .generate(
                &model(),
                &tool,
                &crate::kinematics::default_trunnion_config(),
                &p,
            )
            .unwrap();
        assert!(paths.len() > 4);
        let bottom = paths
            .iter()
            .flat_map(|p| &p.points)
            .filter(|p| p.move_type == MoveType::Linear)
            .map(|p| p.position.z)
            .fold(f64::INFINITY, f64::min);
        assert!((bottom - 4.).abs() < 0.01);
        for path in paths {
            assert_eq!(path.points[0].position.xy(), path.points[1].position.xy());
            let last = path.points.len() - 1;
            assert_eq!(
                path.points[last].position.xy(),
                path.points[last - 1].position.xy()
            );
            assert!(path.points[0].position.z > model().stock_aabb().maxs.z as f64);
        }
    }

    #[test]
    fn truncated_tip_cannot_silently_omit_corners_or_a_whole_narrow_feature() {
        let mut tool = Tool::flat_end(3, "flat-tip V90", 6., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.4,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        for width in [2., 0.1] {
            let region = Region2::new(
                vec![vec![[0., 0.], [8., 0.], [8., width], [0., width]]],
                0.01,
            )
            .unwrap();
            let error = OutlineVCarve { region }
                .generate(
                    &model(),
                    &tool,
                    &crate::kinematics::default_trunnion_config(),
                    &OutlineVCarveParams {
                        reference_z: 5.,
                        ..Default::default()
                    },
                )
                .unwrap_err();
            assert!(
                error.to_string().contains("cannot reach the full outline"),
                "{error:#}"
            );
        }
    }

    #[test]
    fn partial_outline_requires_opt_in_and_retracts_across_a_narrow_neck() {
        let region = Region2::new(
            vec![
                vec![
                    [1., 5.],
                    [4., 5.],
                    [4., 7.94],
                    [6., 7.94],
                    [6., 5.],
                    [9., 5.],
                    [9., 11.],
                    [6., 11.],
                    [6., 8.06],
                    [4., 8.06],
                    [4., 11.],
                    [1., 11.],
                ],
                vec![[2., 14.], [8., 14.], [8., 14.12], [2., 14.12]],
            ],
            0.002,
        )
        .unwrap();
        let strategy = OutlineVCarve { region };
        let mut tool = Tool::flat_end(3, "flat-tip V90", 6., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.4,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        let bit = VBit::from_tool(&tool).unwrap();
        let mut params: OutlineVCarveParams =
            serde_json::from_str(r#"{"reference_z":5.0,"tolerance":0.005,"step_down":0.4}"#)
                .unwrap();
        let run = |p: &OutlineVCarveParams| {
            strategy.generate(
                &model(),
                &tool,
                &crate::kinematics::default_trunnion_config(),
                p,
            )
        };
        assert!(matches!(
            run(&params).unwrap_err().downcast_ref::<VCarveError>(),
            Some(VCarveError::IncompleteOutline { .. })
        ));
        params.allow_partial_outline = true;
        let paths = run(&params).unwrap();
        let areas: Vec<_> = paths
            .iter()
            .filter_map(|path| path.partial_outline.map(|area| area.top_mm2))
            .collect();
        assert_eq!(areas.len(), 1);
        assert!((0.95..1.1).contains(&areas[0]));
        let mut deepest = [0.0_f64; 2];
        for path in paths {
            assert!(path.points.first().unwrap().position.z >= 10.);
            assert!(path.points.last().unwrap().position.z >= 10.);
            let cut = &path.points[1..path.points.len() - 1];
            let side = usize::from(cut[0].position.x > 5.);
            for point in cut {
                assert_eq!(side, usize::from(point.position.x > 5.));
                assert!(point.position.y < 11.);
                deepest[side] = deepest[side].max(5. - point.position.z);
            }
            for pair in cut.windows(2) {
                let a = pair[0].position;
                let b = pair[1].position;
                assert!(crate::geometry2d::medial::swept_disk_fits(
                    &strategy.region,
                    [a.x, a.y],
                    [b.x, b.y],
                    bit.radius_at_depth(5. - a.z),
                    bit.radius_at_depth(5. - b.z),
                    0.0025
                ));
            }
        }
        assert!(deepest.iter().all(|d| (d - 1.3).abs() < 0.005));
        // A 0.8 mm tip needs more clearance than the nominal offset chord
        // budget at the two concave entrances of this 0.12 mm neck.
        let wide = VBit {
            tip_diameter: 0.8,
            included_angle_deg: 120.,
            ..bit
        };
        let reach = crate::geometry2d::reachability::audit_vbit_reachability(
            &strategy.region,
            wide,
            params.tolerance,
        )
        .unwrap();
        assert!(!reach.within_tolerance);
        assert!((1.21..1.26).contains(&reach.unreachable_area_mm2));
        assert!(reach.centre_region.contains([2.5, 8.]));
        assert!(!reach.centre_region.contains([5., 8.]));
        for (a, b) in reach.centre_region.segments() {
            assert!(crate::geometry2d::medial::swept_disk_fits(
                &strategy.region,
                a,
                b,
                0.4,
                0.4,
                0.
            ));
        }
        params.max_depth = 1.;
        assert!(matches!(
            run(&params).unwrap_err().downcast_ref::<VCarveError>(),
            Some(VCarveError::OperationDepth { .. })
        ));
        params.surface_projection = Some(OutlineSurfaceProjection {
            enabled: true,
            ..Default::default()
        });
        assert!(run(&params)
            .unwrap_err()
            .to_string()
            .contains("only available on a plane"));
    }

    #[test]
    fn compatible_rounded_outline_accepts_a_flat_tip_and_preserves_its_depth() {
        let path = crate::geometry2d::Path2::ellipse([3., 3.], [1., 1.]);
        let ring = path
            .flatten(0.005, crate::geometry2d::Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.01).unwrap();
        let mut tool = Tool::flat_end(3, "flat-tip V90", 6., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.2,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        let paths = OutlineVCarve { region }
            .generate(
                &model(),
                &tool,
                &crate::kinematics::default_trunnion_config(),
                &OutlineVCarveParams {
                    reference_z: 5.,
                    ..Default::default()
                },
            )
            .unwrap();
        let depth = paths
            .iter()
            .flat_map(|p| &p.points)
            .filter(|p| matches!(p.move_type, MoveType::Linear | MoveType::LeadIn))
            .map(|p| 5. - p.position.z)
            .fold(0., f64::max);
        assert!((depth - 0.9).abs() < 0.01);
    }

    #[test]
    fn surface_projected_compensated_outline_tracks_slope_and_rejects_gaps() {
        use nalgebra::Point3 as P3;
        use parry3d::shape::TriMesh;
        // Sloped solid block: top face z = 10 + 0.3 * x, base at z = 0
        let sloped = WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    P3::new(0., 0., 10.),
                    P3::new(20., 0., 16.),
                    P3::new(20., 20., 16.),
                    P3::new(0., 20., 10.),
                    P3::new(0., 0., 0.),
                    P3::new(20., 0., 0.),
                    P3::new(20., 20., 0.),
                    P3::new(0., 20., 0.),
                ],
                vec![[0, 1, 2], [0, 2, 3], [4, 6, 5], [4, 7, 6]],
            ),
            1.0,
        );
        let region =
            Region2::new(vec![vec![[4., 4.], [16., 4.], [16., 8.], [4., 8.]]], 0.01).unwrap();
        let mut tool = Tool::flat_end(3, "V90", 8., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 8.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        let params = OutlineVCarveParams {
            reference_z: 16.,
            max_depth: 2.0,
            step_down: 2.0,
            sample_step_mm: 1.5,
            tolerance: 0.02,
            surface_projection: Some(OutlineSurfaceProjection {
                enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let paths = OutlineVCarve {
            region: region.clone(),
        }
        .generate(
            &sloped,
            &tool,
            &crate::kinematics::default_trunnion_config(),
            &params,
        )
        .unwrap();
        assert!(!paths.is_empty());
        for path in &paths {
            let spans = path.machining_passes().unwrap();
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].moves, 2..path.points.len() - 1);
            assert!(path.name.contains("pass 1 "));
        }
        // Check tip Z increases with X along the slope and stays above gouge target
        let mut cut_pts: Vec<_> = paths
            .iter()
            .flat_map(|p| &p.points)
            .filter(|pt| matches!(pt.move_type, MoveType::Linear | MoveType::LeadIn))
            .collect();
        cut_pts.sort_by(|a, b| a.position.x.total_cmp(&b.position.x));
        assert!(cut_pts.last().unwrap().position.z > cut_pts.first().unwrap().position.z + 1.0);
        for pt in cut_pts {
            let surf_z = 10.0 + 0.3 * pt.position.x;
            let target_z = surf_z
                - region
                    .signed_distance([pt.position.x, pt.position.y])
                    .clamp(0., 2.0);
            assert!(
                pt.position.z >= target_z - 0.035,
                "tip gouged slope at {:?}: tip_z={} < target_z={}",
                pt.position,
                pt.position.z,
                target_z
            );
        }

        // Gapped mesh (hole across X in [9, 11]) must be rejected explicitly
        let gapped = WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    P3::new(0., 0., 10.),
                    P3::new(9., 0., 10.),
                    P3::new(9., 20., 10.),
                    P3::new(0., 20., 10.),
                    P3::new(11., 0., 10.),
                    P3::new(20., 0., 10.),
                    P3::new(20., 20., 10.),
                    P3::new(11., 20., 10.),
                ],
                vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
            ),
            1.0,
        );
        assert!(OutlineVCarve { region }
            .generate(
                &gapped,
                &tool,
                &crate::kinematics::default_trunnion_config(),
                &params,
            )
            .is_err());
    }

    #[test]
    fn join_medial_branches_orders_chains_by_spatial_proximity_instead_of_sweep_order() {
        let make_branch = |x0: f64, y0: f64, x1: f64, y1: f64| DepthPolyline {
            points: vec![
                DepthPoint {
                    xy: [x0, y0],
                    depth: 0.5,
                },
                DepthPoint {
                    xy: [x1, y1],
                    depth: 0.5,
                },
            ],
        };
        // Interleave two widely separated clusters (x around 0 and x around 100)
        // like a raw Voronoi sweep-line would emit them.
        let branches = vec![
            make_branch(0.0, 0.0, 1.0, 0.0),
            make_branch(100.0, 0.0, 101.0, 0.0),
            make_branch(0.0, 2.0, 1.0, 2.0),
            make_branch(100.0, 2.0, 101.0, 2.0),
            make_branch(0.0, 4.0, 1.0, 4.0),
            make_branch(100.0, 4.0, 101.0, 4.0),
        ];
        let raw_rapid: f64 = branches
            .windows(2)
            .map(|pair| {
                let a = pair[0].points.last().unwrap().xy;
                let b = pair[1].points.first().unwrap().xy;
                ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
            })
            .sum();

        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let cancelled = crate::toolpath::cancellation::with_cancel_flag(flag, ||
            order_medial_chains_nearest_neighbor(Vec::new()));
        assert!(cancelled.is_err());
        let ordered = join_medial_branches(branches, 1.0).unwrap();
        assert_eq!(ordered.len(), 6);
        let ordered_rapid: f64 = ordered
            .windows(2)
            .map(|pair| {
                let a = pair[0].0.back().unwrap().xy;
                let b = pair[1].0.front().unwrap().xy;
                ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
            })
            .sum();

        // Cluster membership (false = x<50, true = x>=50) must change only once.
        let clusters: Vec<bool> = ordered
            .iter()
            .map(|(chain, _)| chain.front().unwrap().xy[0] >= 50.0)
            .collect();
        let transitions = clusters.windows(2).filter(|w| w[0] != w[1]).count();
        assert_eq!(transitions, 1, "expected one jump between clusters, got {clusters:?}");
        assert!(
            ordered_rapid < raw_rapid * 0.3,
            "expected substantial rapid reduction: ordered={ordered_rapid}, raw={raw_rapid}"
        );
    }
}
