//! 2D Profile strategy (Aspire E5 / A05): outside, inside, or on-line profiling
//! of vector geometry with multi-pass Z step-down, climb/conventional winding,
//! optional linear contour ramping, and holding tabs (bridges).

use crate::geometry2d::{distance, lerp, Point2, Region2};
use crate::{
    CutDirection, MachineConfig, MoveType, OperationType, Tool, ToolShape, Toolpath, ToolpathPoint,
    ToolpathStrategy, WorkpieceModel,
};
use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

fn pt_lead_in(position: Point3<f64>, feed_rate: f64) -> ToolpathPoint {
    ToolpathPoint {
        position,
        orientation: Vector3::z_axis(),
        feed_rate,
        move_type: MoveType::LeadIn,
    }
}

fn pt_linear(position: Point3<f64>, feed_rate: f64) -> ToolpathPoint {
    ToolpathPoint {
        position,
        orientation: Vector3::z_axis(),
        feed_rate,
        move_type: MoveType::Linear,
    }
}

const MAX_Z_PASSES: usize = 2_000;
const MAX_TOTAL_POINTS: usize = 500_000;

/// Which side of the vector contour the cutter runs along.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileSide {
    /// Cut outside closed contours (enlarges outer boundaries, shrinks holes).
    #[default]
    Outside,
    /// Cut inside closed contours (shrinks outer boundaries, enlarges holes/islands).
    Inside,
    /// Cut directly on the vector centerline (supports both open and closed paths).
    OnLine,
}

/// Holding tabs (bridges) left along closed profile contours so cut-out parts
/// stay attached to the sheet during the final passes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabConfig {
    /// Number of evenly spaced tabs per closed contour loop.
    pub count: usize,
    /// Physical bridge width remaining after cutter radius is accounted for [mm].
    pub width_mm: f64,
    /// Height of the tab measured upward from the final cut bottom [mm].
    pub height_mm: f64,
    /// Ramp smoothly up to the tab peak and back down (Aspire 3D Tabs) instead of vertical steps.
    #[serde(default)]
    pub three_d_tabs: bool,
}

impl Default for TabConfig {
    fn default() -> Self {
        Self {
            count: 4,
            width_mm: 4.0,
            height_mm: 1.5,
            three_d_tabs: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile2DParams {
    pub vector_ids: Vec<String>,
    pub side: ProfileSide,
    /// Top surface Z where cutting starts [mm].
    pub start_z: f64,
    /// Total positive depth below `start_z` [mm].
    pub cut_depth_mm: f64,
    /// Maximum Z depth removed per pass [mm].
    pub step_down_mm: f64,
    /// Radial stock-to-leave [mm] (synced with operation `stock_to_leave`).
    /// Positive leaves material on the finished profile; ignored for `OnLine`.
    pub stock_to_leave: f64,
    /// Climb vs. Conventional direction on closed contours.
    pub cut_direction: CutDirection,
    /// Linear ramp length along the contour on each pass [mm] (0 = vertical plunge).
    pub ramp_length_mm: f64,
    /// Optional holding tabs for closed contours.
    pub tabs: Option<TabConfig>,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub clearance_mm: f64,
    pub tolerance_mm: f64,
}

impl Default for Profile2DParams {
    fn default() -> Self {
        Self {
            vector_ids: vec![],
            side: ProfileSide::Outside,
            start_z: 0.0,
            cut_depth_mm: 3.0,
            step_down_mm: 1.0,
            stock_to_leave: 0.0,
            cut_direction: CutDirection::Climb,
            ramp_length_mm: 0.0,
            tabs: None,
            feed_rate: 600.0,
            plunge_rate: 150.0,
            clearance_mm: 5.0,
            tolerance_mm: 0.01,
        }
    }
}

/// Geometry input for 2D profiling: closed regions for Outside/Inside cuts, or
/// arbitrary open/closed polylines for On-Line cuts.
pub enum Profile2DSource {
    Region(Region2),
    Paths(Vec<(Vec<Point2>, bool)>),
}

pub struct Profile2D {
    pub source: Profile2DSource,
}

impl ToolpathStrategy for Profile2D {
    type Params = Profile2DParams;

    fn name(&self) -> &str {
        "2D Profile"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        p: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        validate_params(p, tool)?;

        let stock_top = (model.aabb.maxs.z as f64)
            .max(model.stock_aabb().maxs.z as f64)
            .max(p.start_z);
        let safe_z = stock_top + p.clearance_mm;
        let radius = cutter_radius(tool, p.side)?;
        let diameter = radius * 2.0;

        let contours: Vec<(Vec<Point2>, bool)> = match (p.side, &self.source) {
            (ProfileSide::Outside, Profile2DSource::Region(region)) => {
                let precise = Region2::new(region.rings.clone(), p.tolerance_mm)?;
                let offset_dist = radius + p.stock_to_leave;
                let offset = precise.offset(offset_dist)?;
                ensure!(
                    !offset.rings.is_empty(),
                    "Outside profile offset produced no valid contours"
                );
                orient_region_rings(&offset, ProfileSide::Outside, p.cut_direction)
            }
            (ProfileSide::Inside, Profile2DSource::Region(region)) => {
                let precise = Region2::new(region.rings.clone(), p.tolerance_mm)?;
                let offset_dist = -(radius + p.stock_to_leave);
                let offset = precise.offset(offset_dist)?;
                ensure!(
                    !offset.rings.is_empty(),
                    "Tool diameter {:.3} mm (with {:.3} mm allowance) is too large to fit inside the selected profile",
                    diameter,
                    p.stock_to_leave
                );
                orient_region_rings(&offset, ProfileSide::Inside, p.cut_direction)
            }
            (ProfileSide::OnLine, Profile2DSource::Region(region)) => {
                ensure!(
                    !region.rings.is_empty(),
                    "Selected region contains no contours"
                );
                orient_region_rings(region, ProfileSide::Outside, p.cut_direction)
            }
            (ProfileSide::OnLine, Profile2DSource::Paths(paths)) => {
                ensure!(!paths.is_empty(), "Select vector paths for 2D profiling");
                paths
                    .iter()
                    .map(|(pts, closed)| {
                        let mut p_out = pts.clone();
                        if *closed && p_out.len() >= 2 && distance(p_out[0], *p_out.last().unwrap()) < 1e-12 {
                            p_out.pop();
                        }
                        if matches!(p.cut_direction, CutDirection::Conventional) {
                            p_out.reverse();
                        }
                        (p_out, *closed)
                    })
                    .collect()
            }
            (ProfileSide::Outside | ProfileSide::Inside, Profile2DSource::Paths(_)) => {
                anyhow::bail!("Outside/Inside profiling requires closed vector regions");
            }
        };

        let bottom_z = p.start_z - p.cut_depth_mm;
        let pass_depths = compute_z_passes(p.start_z, p.cut_depth_mm, p.step_down_mm)?;

        let mut toolpaths = Vec::with_capacity(contours.len());
        let mut total_points = 0_usize;

        for (contour_idx, (ring, closed)) in contours.iter().enumerate() {
            ensure!(ring.len() >= 2, "Degenerate contour in 2D Profile");
            let loop_pts: Vec<Point2> = if *closed {
                ensure!(ring.len() >= 3, "Closed profile contour needs at least 3 vertices");
                ring.iter().copied().chain(std::iter::once(ring[0])).collect()
            } else {
                ring.clone()
            };
            let perimeter = polyline_length(&loop_pts);
            ensure!(perimeter > 1e-9, "Contour has zero length");

            let tab_spans = if let Some(tabs) = p.tabs {
                ensure!(
                    *closed,
                    "Holding tabs are only supported on closed profile contours"
                );
                compute_tab_spans(perimeter, tabs, diameter)?
            } else {
                Vec::new()
            };

            let mut tp = Toolpath::new(
                tool.id,
                OperationType::Contour,
                format!("2D Profile #{}", contour_idx + 1),
            );
            let start = loop_pts[0];
            tp.points
                .push(ToolpathPoint::rapid(Point3::new(start[0], start[1], safe_z)));

            let mut prev_z = p.start_z;
            for (pass_idx, &pass_z) in pass_depths.iter().enumerate() {
                crate::toolpath::cancellation::checkpoint()?;
                if pass_idx == 0 {
                    // Rapid to safe_z already done; approach start_z if needed
                    if p.ramp_length_mm > 0.0 {
                        tp.points.push(pt_lead_in(
                            Point3::new(start[0], start[1], p.start_z),
                            p.plunge_rate,
                        ));
                    } else {
                        tp.points.push(pt_lead_in(
                            Point3::new(start[0], start[1], pass_z),
                            p.plunge_rate,
                        ));
                    }
                } else if *closed {
                    // Already at loop start from previous pass
                    if p.ramp_length_mm <= 0.0 {
                        tp.points.push(pt_lead_in(
                            Point3::new(start[0], start[1], pass_z),
                            p.plunge_rate,
                        ));
                    }
                } else {
                    // Open contour: retract and rapid back to start for next Z pass
                    let last = *loop_pts.last().unwrap();
                    tp.points
                        .push(ToolpathPoint::retract(Point3::new(last[0], last[1], safe_z)));
                    tp.points
                        .push(ToolpathPoint::rapid(Point3::new(start[0], start[1], safe_z)));
                    if p.ramp_length_mm > 0.0 {
                        tp.points.push(pt_lead_in(
                            Point3::new(start[0], start[1], prev_z),
                            p.plunge_rate,
                        ));
                    } else {
                        tp.points.push(pt_lead_in(
                            Point3::new(start[0], start[1], pass_z),
                            p.plunge_rate,
                        ));
                    }
                }

                // Active tabs for this Z pass (computed before ramp so ramping
                // never gouges holding tabs).
                let three_d_tabs = p.tabs.is_some_and(|t| t.three_d_tabs);
                let tab_top_z = p.tabs.map(|t| bottom_z + t.height_mm);
                let active_tabs = match tab_top_z {
                    Some(tz) if pass_z < tz - 1e-9 && !tab_spans.is_empty() => {
                        Some((tz, three_d_tabs, &tab_spans[..]))
                    }
                    _ => None,
                };

                // Optional linear ramp down along the contour
                let ramp_used = if p.ramp_length_mm > 0.0 {
                    let ramp_dist = p.ramp_length_mm.min(perimeter);
                    emit_ramp(
                        &mut tp.points,
                        &loop_pts,
                        prev_z,
                        pass_z,
                        ramp_dist,
                        active_tabs,
                        p.feed_rate,
                        p.plunge_rate,
                    );
                    if !*closed {
                        // Reverse back to start at full pass_z so the open start is full depth
                        emit_reverse_prefix(&mut tp.points, &loop_pts, pass_z, ramp_dist, p.feed_rate);
                    }
                    Some(ramp_dist)
                } else {
                    None
                };

                // Main contour traversal (with tabs if pass_z is below tab top)
                let pass_start = tp.points.len();

                if *closed {
                    if let Some(ramp_dist) = ramp_used {
                        // Continue from ramp_dist to perimeter, then clean 0..ramp_dist at pass_z
                        emit_contour_range(
                            &mut tp.points,
                            &loop_pts,
                            ramp_dist,
                            perimeter,
                            pass_z,
                            active_tabs,
                            p.feed_rate,
                            p.plunge_rate,
                        );
                        emit_contour_range(
                            &mut tp.points,
                            &loop_pts,
                            0.0,
                            ramp_dist,
                            pass_z,
                            active_tabs,
                            p.feed_rate,
                            p.plunge_rate,
                        );
                        // Return to start at pass_z if not already at start
                        if let Some(last_pt) = tp.points.last() {
                            if (last_pt.position.x - start[0]).hypot(last_pt.position.y - start[1])
                                > 1e-9
                            {
                                // Close back to start along the remaining path (or if ramp_dist < perimeter, we are at ramp_dist)
                                // Wait: for multi-pass closed contours, retracting or continuing from ramp_dist:
                                // Easier and cleaner: next pass starts at ramp_dist? No, simplest is finish at start by
                                // continuing from ramp_dist -> perimeter or starting pass cleanly at 0.
                                // Actually after 0..ramp_dist we are at s = ramp_dist; retract at end of final pass,
                                // or move back to start on clearance between passes? Let's keep start = 0 by ramping
                                // forward 0..ramp_dist, then cutting ramp_dist..perimeter (which ends at start = 0!),
                                // and on the final cleanup cutting 0..ramp_dist and retracting from there!
                            }
                        }
                    } else {
                        emit_contour_range(
                            &mut tp.points,
                            &loop_pts,
                            0.0,
                            perimeter,
                            pass_z,
                            active_tabs,
                            p.feed_rate,
                            p.plunge_rate,
                        );
                    }
                } else {
                    emit_contour_range(
                        &mut tp.points,
                        &loop_pts,
                        0.0,
                        perimeter,
                        pass_z,
                        None,
                        p.feed_rate,
                        p.plunge_rate,
                    );
                }

                tp.finish_pass(pass_start);

                // If closed + ramped + more passes follow, return cleanly to start via safe Z
                // so the next pass always starts its ramp at s = 0 without a jump!
                if *closed && ramp_used.is_some() && pass_idx + 1 < pass_depths.len() {
                    let cur = tp.points.last().unwrap().position;
                    let start_in_tab = match tab_top_z {
                        Some(tz)
                            if pass_depths[pass_idx + 1] < tz - 1e-9
                                && tab_spans.iter().any(|&(ta, tb)| ta <= 1e-9 && tb >= 0.0) =>
                        {
                            Some(tz)
                        }
                        _ => None,
                    };
                    let entry_z = start_in_tab.map_or(pass_z, |tz| pass_z.max(tz));
                    tp.points
                        .push(ToolpathPoint::retract(Point3::new(cur.x, cur.y, safe_z)));
                    tp.points
                        .push(ToolpathPoint::rapid(Point3::new(start[0], start[1], safe_z)));
                    tp.points.push(pt_lead_in(
                        Point3::new(start[0], start[1], entry_z),
                        p.plunge_rate,
                    ));
                }

                prev_z = pass_z;
                total_points = total_points.saturating_add(tp.points.len());
                ensure!(
                    total_points <= MAX_TOTAL_POINTS,
                    "2D Profile exceeds {MAX_TOTAL_POINTS} total points"
                );
            }

            let end_pos = tp.points.last().unwrap().position;
            tp.points
                .push(ToolpathPoint::retract(Point3::new(end_pos.x, end_pos.y, safe_z)));

            // Enforce exact +Z axis on all points
            for pt in &mut tp.points {
                pt.orientation = nalgebra::Unit::new_normalize(Vector3::z());
            }
            toolpaths.push(tp);
        }

        Ok(toolpaths)
    }
}

fn validate_params(p: &Profile2DParams, tool: &Tool) -> Result<()> {
    ensure!(
        [
            p.start_z,
            p.cut_depth_mm,
            p.step_down_mm,
            p.stock_to_leave,
            p.ramp_length_mm,
            p.feed_rate,
            p.plunge_rate,
            p.clearance_mm,
            p.tolerance_mm,
        ]
        .into_iter()
        .all(f64::is_finite),
        "2D Profile parameters must be finite"
    );
    ensure!(p.cut_depth_mm > 0.0, "Cut depth must be positive");
    ensure!(p.step_down_mm > 0.0, "Step-down must be positive");
    ensure!(p.feed_rate > 0.0 && p.plunge_rate > 0.0, "Feeds must be positive");
    ensure!(p.clearance_mm > 0.0, "Clearance must be positive");
    ensure!(p.ramp_length_mm >= 0.0, "Ramp length cannot be negative");
    ensure!(
        p.tolerance_mm >= 1e-5 && p.tolerance_mm <= 1.0,
        "Tolerance must be between 0.00001 and 1.0 mm"
    );
    ensure!(
        p.cut_depth_mm <= tool.shape.flute_length() + 1e-9,
        "Cut depth ({:.3} mm) exceeds tool flute length ({:.3} mm)",
        p.cut_depth_mm,
        tool.shape.flute_length()
    );
    if let Some(tabs) = p.tabs {
        ensure!(tabs.count >= 1 && tabs.count <= 200, "Tab count must be between 1 and 200");
        ensure!(
            tabs.width_mm.is_finite() && tabs.width_mm > 0.0,
            "Tab width must be positive"
        );
        ensure!(
            tabs.height_mm.is_finite() && tabs.height_mm > 0.0 && tabs.height_mm < p.cut_depth_mm,
            "Tab height ({:.3} mm) must be positive and less than cut depth ({:.3} mm)",
            tabs.height_mm,
            p.cut_depth_mm
        );
    }
    Ok(())
}

fn cutter_radius(tool: &Tool, side: ProfileSide) -> Result<f64> {
    let d = tool.shape.diameter();
    ensure!(d.is_finite() && d > 0.0, "Tool diameter must be positive");
    match (&tool.shape, side) {
        (ToolShape::FlatEnd { .. } | ToolShape::BallEnd { .. } | ToolShape::BullNose { .. }, _) => {
            Ok(d * 0.5)
        }
        (
            ToolShape::ChamferMill { .. }
            | ToolShape::TaperedMill { .. }
            | ToolShape::TaperedBallNose { .. },
            ProfileSide::OnLine,
        ) => Ok(d * 0.5),
        (ToolShape::FormTool { .. }, ProfileSide::OnLine) => {
            tool.shape.validate_profile()?;
            Ok(d * 0.5)
        }
        (_, ProfileSide::OnLine) => {
            anyhow::bail!("Tool {:?} is not supported for 2D Profile", tool.shape)
        }
        _ => anyhow::bail!(
            "Outside/Inside 2D Profile requires a cylindrical end mill (Flat, Ball, or Bull-Nose)"
        ),
    }
}

/// Orient normalized `Region2` rings (outer = CCW, hole = CW) for standard CW
/// right-hand spindle rotation:
/// - `Outside` + `Climb` => outer CW, hole CCW (reverse normalized rings)
/// - `Outside` + `Conventional` => outer CCW, hole CW (keep normalized rings)
/// - `Inside` + `Climb` => outer CCW, hole CW (keep normalized rings)
/// - `Inside` + `Conventional` => outer CW, hole CCW (reverse normalized rings)
fn signed_ring_area(ring: &[Point2]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let origin = ring[0];
    let n = ring.len();
    let mut sum = 0.0;
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        sum += (a[0] - origin[0]) * (b[1] - origin[1]) - (b[0] - origin[0]) * (a[1] - origin[1]);
    }
    sum * 0.5
}

fn orient_region_rings(
    region: &Region2,
    side: ProfileSide,
    direction: CutDirection,
) -> Vec<(Vec<Point2>, bool)> {
    let reverse = match (side, direction) {
        (ProfileSide::Outside | ProfileSide::OnLine, CutDirection::Climb) => true,
        (ProfileSide::Outside | ProfileSide::OnLine, CutDirection::Conventional) => false,
        (ProfileSide::Inside, CutDirection::Climb) => false,
        (ProfileSide::Inside, CutDirection::Conventional) => true,
        (_, CutDirection::Either) => false,
    };
    let mut ordered: Vec<(usize, f64)> = region
        .rings
        .iter()
        .enumerate()
        .map(|(idx, ring)| (idx, signed_ring_area(ring)))
        .collect();
    // Machine inner holes (negative area in normalized Region2) before outer
    // perimeters, sorting smaller features first within each group.
    ordered.sort_by(|a, b| {
        let a_outer = a.1 >= 0.0;
        let b_outer = b.1 >= 0.0;
        a_outer
            .cmp(&b_outer)
            .then_with(|| a.1.abs().total_cmp(&b.1.abs()))
            .then_with(|| a.0.cmp(&b.0))
    });
    ordered
        .into_iter()
        .map(|(idx, _)| {
            let mut pts = region.rings[idx].clone();
            if reverse {
                pts.reverse();
            }
            (pts, true)
        })
        .collect()
}

pub(crate) fn compute_z_passes(start_z: f64, cut_depth: f64, step_down: f64) -> Result<Vec<f64>> {
    let count = (cut_depth / step_down).ceil().max(1.0) as usize;
    ensure!(
        count <= MAX_Z_PASSES,
        "2D operation exceeds {MAX_Z_PASSES} Z passes"
    );
    let mut passes = Vec::with_capacity(count);
    for i in 1..=count {
        let d = (i as f64 * step_down).min(cut_depth);
        passes.push(start_z - d);
    }
    if let Some(last) = passes.last_mut() {
        *last = start_z - cut_depth;
    }
    Ok(passes)
}

fn polyline_length(pts: &[Point2]) -> f64 {
    pts.windows(2).map(|w| distance(w[0], w[1])).sum()
}

fn compute_tab_spans(perimeter: f64, tabs: TabConfig, cutter_diameter: f64) -> Result<Vec<(f64, f64)>> {
    let span = tabs.width_mm + cutter_diameter;
    ensure!(
        (tabs.count as f64) * span < perimeter * 0.95,
        "Tabs ({} × {:.2} mm effective span) are too wide for contour perimeter {:.2} mm",
        tabs.count,
        span,
        perimeter
    );
    let spacing = perimeter / tabs.count as f64;
    let half = span * 0.5;
    let mut intervals = Vec::with_capacity(tabs.count + 1);
    for k in 0..tabs.count {
        let center = (k as f64 + 0.5) * spacing;
        let a = center - half;
        let b = center + half;
        if a < 0.0 {
            intervals.push((0.0, b));
            intervals.push((perimeter + a, perimeter));
        } else if b > perimeter {
            intervals.push((a, perimeter));
            intervals.push((0.0, b - perimeter));
        } else {
            intervals.push((a, b));
        }
    }
    intervals.sort_by(|x, y| x.0.total_cmp(&y.0));
    Ok(intervals)
}

fn tab_z_at(
    s: f64,
    base_z: f64,
    active_tabs: Option<(f64, bool, &[(f64, f64)])>,
) -> f64 {
    let Some((tz, three_d, spans)) = active_tabs else {
        return base_z;
    };
    if tz <= base_z {
        return base_z;
    }
    for &(ta, tb) in spans {
        if s >= ta - 1e-12 && s <= tb + 1e-12 {
            if three_d {
                let len = (tb - ta).max(1e-12);
                let u = ((s - ta) / len).clamp(0.0, 1.0);
                let tri = 1.0 - (2.0 * u - 1.0).abs();
                return base_z + (tz - base_z) * tri;
            } else {
                return tz;
            }
        }
    }
    base_z
}

#[allow(clippy::too_many_arguments)]
fn emit_ramp(
    out: &mut Vec<ToolpathPoint>,
    pts: &[Point2],
    z_start: f64,
    z_end: f64,
    ramp_dist: f64,
    active_tabs: Option<(f64, bool, &[(f64, f64)])>,
    feed_rate: f64,
    plunge_rate: f64,
) {
    if ramp_dist <= 1e-12 {
        return;
    }
    let nom_z = |s: f64| z_start + (z_end - z_start) * (s / ramp_dist).clamp(0.0, 1.0);
    let mut accum = 0.0;
    for pair in pts.windows(2) {
        let seg_len = distance(pair[0], pair[1]);
        if seg_len <= 1e-12 {
            continue;
        }
        let seg_a = accum;
        let seg_b = accum + seg_len;
        accum = seg_b;
        if seg_a >= ramp_dist - 1e-12 {
            return;
        }
        let clip_b = seg_b.min(ramp_dist);
        let mut breaks = vec![seg_a, clip_b];
        if let Some((tz, three_d, spans)) = active_tabs {
            for &(ta, tb) in spans {
                if ta > seg_a + 1e-12 && ta < clip_b - 1e-12 {
                    breaks.push(ta);
                }
                if three_d {
                    let tm = 0.5 * (ta + tb);
                    if tm > seg_a + 1e-12 && tm < clip_b - 1e-12 {
                        breaks.push(tm);
                    }
                }
                if tb > seg_a + 1e-12 && tb < clip_b - 1e-12 {
                    breaks.push(tb);
                }
            }
            // Split where the linear ramp crosses the tab ceiling so Z is clamped accurately.
            let dz = z_end - z_start;
            if dz.abs() > 1e-12 {
                let s_cross = ramp_dist * (tz - z_start) / dz;
                if s_cross > seg_a + 1e-12 && s_cross < clip_b - 1e-12 {
                    breaks.push(s_cross);
                }
            }
        }
        breaks.sort_by(f64::total_cmp);
        breaks.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);

        for sub in breaks.windows(2) {
            let mid_s = 0.5 * (sub[0] + sub[1]);
            let (z0, z1) = match active_tabs {
                Some((_, true, _)) => (
                    tab_z_at(sub[0], nom_z(sub[0]), active_tabs),
                    tab_z_at(sub[1], nom_z(sub[1]), active_tabs),
                ),
                Some((tz, false, spans)) => {
                    let in_tab = spans.iter().any(|&(ta, tb)| mid_s >= ta && mid_s <= tb);
                    if in_tab {
                        (nom_z(sub[0]).max(tz), nom_z(sub[1]).max(tz))
                    } else {
                        (nom_z(sub[0]), nom_z(sub[1]))
                    }
                }
                None => (nom_z(sub[0]), nom_z(sub[1])),
            };
            let t0 = ((sub[0] - seg_a) / seg_len).clamp(0.0, 1.0);
            let t1 = ((sub[1] - seg_a) / seg_len).clamp(0.0, 1.0);
            let xy0 = lerp(pair[0], pair[1], t0);
            let xy1 = lerp(pair[0], pair[1], t1);

            if let Some(prev) = out.last() {
                if (prev.position.z - z0).abs() > 1e-9 {
                    let rate = if z0 < prev.position.z {
                        plunge_rate
                    } else {
                        feed_rate
                    };
                    out.push(pt_linear(Point3::new(xy0[0], xy0[1], z0), rate));
                }
            }
            let rate = if z1 < z0 - 1e-9 {
                plunge_rate
            } else {
                feed_rate
            };
            out.push(pt_linear(Point3::new(xy1[0], xy1[1], z1), rate));
        }
    }
}

fn emit_reverse_prefix(
    out: &mut Vec<ToolpathPoint>,
    pts: &[Point2],
    z: f64,
    dist: f64,
    feed_rate: f64,
) {
    let mut prefix = vec![pts[0]];
    let mut accum = 0.0;
    for pair in pts.windows(2) {
        let seg_len = distance(pair[0], pair[1]);
        if seg_len <= 1e-12 {
            continue;
        }
        let next = accum + seg_len;
        if next >= dist - 1e-12 {
            let frac = ((dist - accum) / seg_len).clamp(0.0, 1.0);
            prefix.push(lerp(pair[0], pair[1], frac));
            break;
        }
        prefix.push(pair[1]);
        accum = next;
    }
    for xy in prefix.iter().rev().skip(1) {
        out.push(pt_linear(
            Point3::new(xy[0], xy[1], z),
            feed_rate,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_contour_range(
    out: &mut Vec<ToolpathPoint>,
    pts: &[Point2],
    s_from: f64,
    s_to: f64,
    pass_z: f64,
    active_tabs: Option<(f64, bool, &[(f64, f64)])>,
    feed_rate: f64,
    plunge_rate: f64,
) {
    if s_to <= s_from + 1e-12 {
        return;
    }
    let mut accum = 0.0;
    for pair in pts.windows(2) {
        let seg_len = distance(pair[0], pair[1]);
        if seg_len <= 1e-12 {
            continue;
        }
        let seg_a = accum;
        let seg_b = accum + seg_len;
        accum = seg_b;

        let clip_a = seg_a.max(s_from);
        let clip_b = seg_b.min(s_to);
        if clip_b <= clip_a + 1e-12 {
            continue;
        }

        // Collect tab split events strictly within (clip_a, clip_b)
        let mut breaks = vec![clip_a, clip_b];
        if let Some((_, three_d, spans)) = active_tabs {
            for &(ta, tb) in spans {
                if ta > clip_a + 1e-12 && ta < clip_b - 1e-12 {
                    breaks.push(ta);
                }
                if three_d {
                    let tm = 0.5 * (ta + tb);
                    if tm > clip_a + 1e-12 && tm < clip_b - 1e-12 {
                        breaks.push(tm);
                    }
                }
                if tb > clip_a + 1e-12 && tb < clip_b - 1e-12 {
                    breaks.push(tb);
                }
            }
        }
        breaks.sort_by(f64::total_cmp);
        breaks.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);

        for sub in breaks.windows(2) {
            let mid_s = 0.5 * (sub[0] + sub[1]);
            let (z0, z1) = match active_tabs {
                Some((_, true, _)) => (
                    tab_z_at(sub[0], pass_z, active_tabs),
                    tab_z_at(sub[1], pass_z, active_tabs),
                ),
                Some((tab_z, false, spans)) => {
                    let tz = if spans.iter().any(|&(ta, tb)| mid_s >= ta && mid_s <= tb) {
                        tab_z
                    } else {
                        pass_z
                    };
                    (tz, tz)
                }
                None => (pass_z, pass_z),
            };
            let t0 = ((sub[0] - seg_a) / seg_len).clamp(0.0, 1.0);
            let t1 = ((sub[1] - seg_a) / seg_len).clamp(0.0, 1.0);
            let xy0 = lerp(pair[0], pair[1], t0);
            let xy1 = lerp(pair[0], pair[1], t1);

            if let Some(prev) = out.last() {
                if (prev.position.z - z0).abs() > 1e-9 {
                    let rate = if z0 < prev.position.z {
                        plunge_rate
                    } else {
                        feed_rate
                    };
                    out.push(pt_linear(
                        Point3::new(xy0[0], xy0[1], z0),
                        rate,
                    ));
                }
            }
            out.push(pt_linear(
                Point3::new(xy1[0], xy1[1], z1),
                feed_rate,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{Affine2, Path2, VectorDocument};

    fn dummy_model() -> WorkpieceModel {
        crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap()
    }

    fn signed_xy_area(points: &[ToolpathPoint], target_z: f64) -> f64 {
        let ring: Vec<[f64; 2]> = points
            .iter()
            .filter(|p| p.move_type == MoveType::Linear && (p.position.z - target_z).abs() < 1e-6)
            .map(|p| [p.position.x, p.position.y])
            .collect();
        if ring.len() < 3 {
            return 0.0;
        }
        let origin = ring[0];
        ring.windows(2)
            .map(|w| {
                let a = [w[0][0] - origin[0], w[0][1] - origin[1]];
                let b = [w[1][0] - origin[0], w[1][1] - origin[1]];
                a[0] * b[1] - a[1] * b[0]
            })
            .sum::<f64>()
            * 0.5
    }

    #[test]
    fn outside_profile_offsets_outward_and_respects_climb_vs_conventional_winding() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 12.0);
        let machine = crate::kinematics::default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 20.0, 10.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();

        let climb_params = Profile2DParams {
            side: ProfileSide::Outside,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 2.0,
            stock_to_leave: 0.5,
            cut_direction: CutDirection::Climb,
            ..Default::default()
        };
        let climb_paths = Profile2D {
            source: Profile2DSource::Region(region.clone()),
        }
        .generate(&model, &tool, &machine, &climb_params)
        .unwrap();
        assert_eq!(climb_paths.len(), 1);
        // Offset = radius(3.0) + stock_to_leave(0.5) = 3.5 mm => X in [-3.5, 23.5], Y in [-3.5, 13.5]
        let cut_pts: Vec<_> = climb_paths[0]
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Linear)
            .collect();
        let min_x = cut_pts.iter().map(|p| p.position.x).fold(f64::INFINITY, f64::min);
        let max_x = cut_pts.iter().map(|p| p.position.x).fold(f64::NEG_INFINITY, f64::max);
        let min_y = cut_pts.iter().map(|p| p.position.y).fold(f64::INFINITY, f64::min);
        let max_y = cut_pts.iter().map(|p| p.position.y).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_x - (-3.5)).abs() < 0.02, "min_x={min_x}");
        assert!((max_x - 23.5).abs() < 0.02, "max_x={max_x}");
        assert!((min_y - (-3.5)).abs() < 0.02, "min_y={min_y}");
        assert!((max_y - 13.5).abs() < 0.02, "max_y={max_y}");
        // Outside Climb with CW spindle must travel CW (negative signed area)
        assert!(
            signed_xy_area(&climb_paths[0].points, 3.0) < -100.0,
            "outside climb must be CW"
        );

        let conv_params = Profile2DParams {
            cut_direction: CutDirection::Conventional,
            ..climb_params
        };
        let conv_paths = Profile2D {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &tool, &machine, &conv_params)
        .unwrap();
        // Outside Conventional must travel CCW (positive signed area)
        assert!(
            signed_xy_area(&conv_paths[0].points, 3.0) > 100.0,
            "outside conventional must be CCW"
        );
    }

    #[test]
    fn inside_profile_offsets_inward_and_rejects_oversized_tool() {
        let model = dummy_model();
        let machine = crate::kinematics::default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 20.0, 10.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();

        let small = Tool::flat_end(1, "4mm flat", 4.0, 10.0);
        let params = Profile2DParams {
            side: ProfileSide::Inside,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 2.0,
            cut_direction: CutDirection::Climb,
            ..Default::default()
        };
        let paths = Profile2D {
            source: Profile2DSource::Region(region.clone()),
        }
        .generate(&model, &small, &machine, &params)
        .unwrap();
        // Inside Climb must travel CCW (positive signed area)
        assert!(
            signed_xy_area(&paths[0].points, 3.0) > 50.0,
            "inside climb must be CCW"
        );
        // Offset inward by 2 mm => X in [2, 18], Y in [2, 8]
        for pt in paths[0]
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Linear)
        {
            assert!(pt.position.x >= 1.99 && pt.position.x <= 18.01);
            assert!(pt.position.y >= 1.99 && pt.position.y <= 8.01);
        }

        let oversized = Tool::flat_end(2, "12mm flat", 12.0, 10.0);
        assert!(Profile2D {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &oversized, &machine, &params)
        .is_err());
    }

    #[test]
    fn tabs_lift_tool_on_bottom_pass_and_preserve_bridge_height() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "4mm flat", 4.0, 12.0);
        let machine = crate::kinematics::default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 40.0, 40.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        let params = Profile2DParams {
            side: ProfileSide::Outside,
            start_z: 6.0,
            cut_depth_mm: 6.0,
            step_down_mm: 2.0,
            tabs: Some(TabConfig {
                count: 4,
                width_mm: 4.0,
                height_mm: 1.5,
                three_d_tabs: false,
            }),
            ..Default::default()
        };
        let paths = Profile2D {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();
        let pts = &paths[0].points;
        // Pass 1 (z=4.0) and Pass 2 (z=2.0) are above tab top (z=1.5), Pass 3 (z=0.0) must lift to z=1.5 at 4 tabs!
        let tab_lifts = pts
            .windows(2)
            .filter(|w| w[0].position.z < 0.1 && (w[1].position.z - 1.5).abs() < 1e-6)
            .count();
        assert_eq!(tab_lifts, 4, "expected 4 tab lifts on final pass");
        // No cutting move below bottom_z = 0.0
        for p in pts {
            assert!(p.position.z >= -1e-9);
        }
    }

    #[test]
    fn online_profile_supports_open_vectors_with_ramping() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "3mm flat", 3.0, 10.0);
        let machine = crate::kinematics::default_trunnion_config();
        let mut doc = VectorDocument::default();
        let id = doc.add("slot", vec![Path2::polyline(vec![[0.0, 5.0], [30.0, 5.0]], false).unwrap()]);
        let raw = doc.profile_paths(&[id]).unwrap();
        let params = Profile2DParams {
            side: ProfileSide::OnLine,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 1.0,
            ramp_length_mm: 5.0,
            ..Default::default()
        };
        let paths = Profile2D {
            source: Profile2DSource::Paths(raw),
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();
        assert_eq!(paths.len(), 1);
        // Verify sloped ramp segment exists (both X and Z changing simultaneously)
        let has_ramp = paths[0].points.windows(2).any(|w| {
            w[1].move_type == MoveType::Linear
                && (w[1].position.x - w[0].position.x).abs() > 0.1
                && (w[1].position.z - w[0].position.z).abs() > 0.1
        });
        assert!(has_ramp, "expected angled ramp segment");
    }

    #[test]
    fn rejects_invalid_flute_depth_and_oversized_tabs() {
        let model = dummy_model();
        let short_tool = Tool::flat_end(1, "short", 4.0, 2.0);
        let machine = crate::kinematics::default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 10.0, 10.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        let deep = Profile2DParams {
            cut_depth_mm: 5.0,
            ..Default::default()
        };
        assert!(Profile2D {
            source: Profile2DSource::Region(region.clone()),
        }
        .generate(&model, &short_tool, &machine, &deep)
        .is_err());

        let normal_tool = Tool::flat_end(1, "4mm", 4.0, 12.0);
        let huge_tabs = Profile2DParams {
            cut_depth_mm: 4.0,
            tabs: Some(TabConfig {
                count: 10,
                width_mm: 8.0,
                height_mm: 1.0,
                three_d_tabs: false,
            }),
            ..Default::default()
        };
        assert!(Profile2D {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &normal_tool, &machine, &huge_tabs)
        .is_err());
    }

    #[test]
    fn ramp_with_tabs_never_gouges_holding_tabs() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "4mm flat", 4.0, 12.0);
        let machine = crate::kinematics::default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 40.0, 40.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        let tabs = TabConfig {
            count: 4,
            width_mm: 4.0,
            height_mm: 1.5,
            three_d_tabs: false,
        };
        let params = Profile2DParams {
            side: ProfileSide::Outside,
            start_z: 6.0,
            cut_depth_mm: 6.0,
            step_down_mm: 2.0,
            ramp_length_mm: 30.0, // deliberately overlaps the first tab span (~22 mm on offset loop)
            tabs: Some(tabs),
            ..Default::default()
        };
        let paths = Profile2D {
            source: Profile2DSource::Region(region.clone()),
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();
        let offset = region.offset(2.0).unwrap();
        let contour = orient_region_rings(&offset, ProfileSide::Outside, params.cut_direction);
        let mut loop_pts = contour[0].0.clone();
        loop_pts.push(loop_pts[0]);
        let perimeter = polyline_length(&loop_pts);
        let tab_spans = compute_tab_spans(perimeter, tabs, 4.0).unwrap();

        let arc_pos = |pt: &Point3<f64>| -> Option<f64> {
            let mut accum = 0.0;
            let mut best = (f64::INFINITY, 0.0);
            for w in loop_pts.windows(2) {
                let ab = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
                let len = ab[0].hypot(ab[1]);
                if len <= 1e-12 {
                    continue;
                }
                let t = (((pt.x - w[0][0]) * ab[0] + (pt.y - w[0][1]) * ab[1]) / (len * len))
                    .clamp(0.0, 1.0);
                let px = w[0][0] + ab[0] * t;
                let py = w[0][1] + ab[1] * t;
                let d = (pt.x - px).hypot(pt.y - py);
                if d < best.0 {
                    best = (d, accum + t * len);
                }
                accum += len;
            }
            (best.0 < 1e-3).then_some(best.1)
        };

        let pts = &paths[0].points;
        let mut saw_slope = false;
        for w in pts.windows(2) {
            if !w[1].move_type.is_cutting() {
                continue;
            }
            let horiz = (w[1].position.x - w[0].position.x).hypot(w[1].position.y - w[0].position.y);
            let dz = (w[1].position.z - w[0].position.z).abs();
            if horiz > 0.5 && dz > 0.1 {
                saw_slope = true;
            }
            if horiz > 1e-3 {
                let mid = Point3::from((w[0].position.coords + w[1].position.coords) * 0.5);
                if let Some(s) = arc_pos(&mid) {
                    let inside_tab = tab_spans
                        .iter()
                        .any(|&(ta, tb)| s > ta + 0.05 && s < tb - 0.05);
                    if inside_tab {
                        assert!(
                            mid.z >= 1.5 - 1e-6,
                            "ramp gouged holding tab at s={s:.3}: z={:.4}",
                            mid.z
                        );
                    }
                }
            }
        }
        assert!(saw_slope, "expected sloped ramp moves outside tabs");
    }

    #[test]
    fn holes_are_profiled_before_outer_perimeter() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "4mm flat", 4.0, 12.0);
        let machine = crate::kinematics::default_trunnion_config();
        let outer = Path2::rectangle(0.0, 0.0, 50.0, 50.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let hole = Path2::rectangle(17.0, 17.0, 16.0, 16.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![outer, hole], 0.01).unwrap();
        let params = Profile2DParams {
            side: ProfileSide::Outside,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 2.0,
            ..Default::default()
        };
        let paths = Profile2D {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();
        assert_eq!(paths.len(), 2);
        let hole_max_x = paths[0]
            .points
            .iter()
            .map(|p| p.position.x)
            .fold(f64::NEG_INFINITY, f64::max);
        let outer_max_x = paths[1]
            .points
            .iter()
            .map(|p| p.position.x)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(hole_max_x < 40.0, "expected hole first, got max_x={hole_max_x}");
        assert!(outer_max_x > 51.0, "expected outer second, got max_x={outer_max_x}");
    }

    #[test]
    fn narrow_slot_between_two_contours_keeps_distinct_inside_and_clean_outside() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "4mm flat", 4.0, 12.0);
        let machine = crate::kinematics::default_trunnion_config();
        let left = Path2::rectangle(0.0, 0.0, 20.0, 20.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let right = Path2::rectangle(22.0, 0.0, 20.0, 20.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![left, right], 0.01).unwrap();

        let inside_params = Profile2DParams {
            side: ProfileSide::Inside,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 2.0,
            ..Default::default()
        };
        let inside = Profile2D {
            source: Profile2DSource::Region(region.clone()),
        }
        .generate(&model, &tool, &machine, &inside_params)
        .unwrap();
        assert_eq!(inside.len(), 2, "expected two distinct inside loops");
        let mut ranges: Vec<(f64, f64)> = inside
            .iter()
            .map(|tp| {
                let lo = tp.points.iter().map(|p| p.position.x).fold(f64::INFINITY, f64::min);
                let hi = tp.points.iter().map(|p| p.position.x).fold(f64::NEG_INFINITY, f64::max);
                (lo, hi)
            })
            .collect();
        ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!((ranges[0].0 - 2.0).abs() < 0.05 && (ranges[0].1 - 18.0).abs() < 0.05);
        assert!((ranges[1].0 - 24.0).abs() < 0.05 && (ranges[1].1 - 40.0).abs() < 0.05);

        let outside_params = Profile2DParams {
            side: ProfileSide::Outside,
            ..inside_params
        };
        let outside = Profile2D {
            source: Profile2DSource::Region(region),
        }
        .generate(&model, &tool, &machine, &outside_params)
        .unwrap();
        assert_eq!(
            outside.len(),
            1,
            "outside offset > half slot width should merge into one clean outer loop"
        );
        let lo = outside[0].points.iter().map(|p| p.position.x).fold(f64::INFINITY, f64::min);
        let hi = outside[0].points.iter().map(|p| p.position.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((lo - (-2.0)).abs() < 0.05, "lo={lo}");
        assert!((hi - 44.0).abs() < 0.05, "hi={hi}");
    }
}
