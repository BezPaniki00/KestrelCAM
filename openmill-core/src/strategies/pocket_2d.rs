//! 2D Pocket strategy (Aspire E5 / A05): offset and raster pocketing of closed
//! 2D vector regions with arbitrary islands/holes, radial stock-to-leave,
//! optional finishing profile pass, multi-pass Z step-down, and swept-disk
//! boundary/island collision verification.

use crate::geometry2d::{distance, lerp, medial::swept_disk_fits, Point2, Region2};
use crate::strategies::profile_2d::compute_z_passes;
use crate::{
    CutDirection, MachineConfig, MoveType, OperationType, Tool, ToolShape, Toolpath, ToolpathPoint,
    ToolpathStrategy, WorkpieceModel,
};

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
use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

const MAX_OFFSET_LEVELS: usize = 5_000;
const MAX_RASTER_ROWS: usize = 100_000;
const MAX_SCAN_EDGES: usize = 20_000_000;
const MAX_TOTAL_POINTS: usize = 500_000;

/// Clearing pattern inside the 2D pocket.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pocket2DPattern {
    /// Concentric inward offsets cut inside-out around outer walls and islands.
    #[default]
    Offset,
    /// Parallel scanlines clipped to the pocket and islands at `raster_angle_deg`.
    Raster,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Pocket2DParams {
    pub vector_ids: Vec<String>,
    pub pattern: Pocket2DPattern,
    /// Top surface Z where cutting starts [mm].
    pub start_z: f64,
    /// Total positive depth below `start_z` [mm].
    pub cut_depth_mm: f64,
    /// Maximum Z depth removed per pass [mm].
    pub step_down_mm: f64,
    /// Stepover as a fraction of cutter diameter, in `(0, 0.9]`.
    pub stepover_ratio: f64,
    /// Radial wall stock-to-leave [mm] (synced with operation `stock_to_leave`).
    pub stock_to_leave: f64,
    /// Raster angle in degrees (used when `pattern == Raster`).
    pub raster_angle_deg: f64,
    /// Emit a clean perimeter/island profile pass at the outer clearance boundary.
    pub final_profile_pass: bool,
    /// Climb vs. Conventional direction on closed loops.
    pub cut_direction: CutDirection,
    /// Linear ramp length along the toolpath per Z pass [mm] (0 = vertical plunge).
    pub ramp_length_mm: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub clearance_mm: f64,
    pub tolerance_mm: f64,
}

impl Default for Pocket2DParams {
    fn default() -> Self {
        Self {
            vector_ids: vec![],
            pattern: Pocket2DPattern::Offset,
            start_z: 0.0,
            cut_depth_mm: 3.0,
            step_down_mm: 1.0,
            stepover_ratio: 0.45,
            stock_to_leave: 0.0,
            raster_angle_deg: 0.0,
            final_profile_pass: true,
            cut_direction: CutDirection::Climb,
            ramp_length_mm: 0.0,
            feed_rate: 600.0,
            plunge_rate: 150.0,
            clearance_mm: 5.0,
            tolerance_mm: 0.01,
        }
    }
}

pub struct Pocket2D {
    pub region: Region2,
}

impl ToolpathStrategy for Pocket2D {
    type Params = Pocket2DParams;

    fn name(&self) -> &str {
        "2D Pocket"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        p: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        validate_params(p, tool)?;

        let radius = pocket_cutter_radius(tool)?;
        let stepover = (2.0 * radius) * p.stepover_ratio;
        // Offset rounding around island corners has chord sagitta up to
        // `geo_tol`, so keep `geo_tol` smaller than the radial safety margin.
        let geo_tol = (p.tolerance_mm * 0.05).max(1e-6);
        let margin = geo_tol * 4.0;
        let precise = Region2::new(self.region.rings.clone(), geo_tol)?;
        let allowed = precise.offset(-(radius + p.stock_to_leave + margin))?;
        ensure!(
            !allowed.rings.is_empty(),
            "Tool diameter {:.3} mm (with {:.3} mm allowance) is too large to clear the selected 2D pocket",
            radius * 2.0,
            p.stock_to_leave
        );

        let reverse_loops = matches!(p.cut_direction, CutDirection::Conventional);
        let mut xy_paths: Vec<Vec<Point2>> = match p.pattern {
            Pocket2DPattern::Offset => build_offset_paths(&allowed, stepover, reverse_loops)?,
            Pocket2DPattern::Raster => {
                let mut paths = build_raster_paths(&allowed, stepover, p.raster_angle_deg)?;
                if p.final_profile_pass {
                    paths.extend(closed_loops(&allowed, reverse_loops));
                }
                paths
            }
        };

        // Ensure final profile pass is present when requested in Offset mode (it's already the last ring)
        if matches!(p.pattern, Pocket2DPattern::Offset) && !p.final_profile_pass && xy_paths.len() > allowed.rings.len() {
            // Keep all clearing rings; when final_profile_pass is false, omit the extra duplicate pass
            // (in Offset mode, `allowed` itself IS the outermost boundary ring — do not remove it, or walls wouldn't be cleared).
        }
        xy_paths.retain(|path| path.len() >= 2);
        ensure!(!xy_paths.is_empty(), "2D Pocket generated no valid cutting segments");

        // Swept-disk safety verification against original boundary + islands
        verify_pocket_sweeps(&precise, &xy_paths, radius + p.stock_to_leave)?;

        let stock_top = (model.aabb.maxs.z as f64)
            .max(model.stock_aabb().maxs.z as f64)
            .max(p.start_z);
        let safe_z = stock_top + p.clearance_mm;
        let pass_depths = compute_z_passes(p.start_z, p.cut_depth_mm, p.step_down_mm)?;

        let mut toolpaths = Vec::new();
        let mut total_points = 0_usize;
        let mut prev_z = p.start_z;

        for (pass_idx, &pass_z) in pass_depths.iter().enumerate() {
            crate::toolpath::cancellation::checkpoint()?;
            for (seg_idx, xy_path) in xy_paths.iter().enumerate() {
                let mut tp = Toolpath::new(
                    tool.id,
                    OperationType::Roughing,
                    format!("2D Pocket Z{} #{}", pass_idx + 1, seg_idx + 1),
                );
                let first = xy_path[0];
                let last = *xy_path.last().unwrap();
                tp.points
                    .push(ToolpathPoint::rapid(Point3::new(first[0], first[1], safe_z)));
                let path_len = polyline_length(xy_path);
                if p.ramp_length_mm > 0.0 && path_len > 1e-9 {
                    let ramp_dist = p.ramp_length_mm.min(path_len);
                    let closed = distance(first, last) < 1e-6;
                    tp.points.push(pt_lead_in(
                        Point3::new(first[0], first[1], prev_z),
                        p.plunge_rate,
                    ));
                    let pass_start = tp.points.len();
                    emit_pocket_ramp(&mut tp.points, xy_path, prev_z, pass_z, ramp_dist, p.plunge_rate);
                    if closed {
                        emit_pocket_range(&mut tp.points, xy_path, ramp_dist, path_len, pass_z, p.feed_rate);
                        emit_pocket_range(&mut tp.points, xy_path, 0.0, ramp_dist, pass_z, p.feed_rate);
                    } else {
                        emit_pocket_reverse_prefix(&mut tp.points, xy_path, pass_z, ramp_dist, p.feed_rate);
                        emit_pocket_range(&mut tp.points, xy_path, 0.0, path_len, pass_z, p.feed_rate);
                    }
                    tp.finish_pass(pass_start);
                } else {
                    tp.points.push(pt_lead_in(
                        Point3::new(first[0], first[1], pass_z),
                        p.plunge_rate,
                    ));
                    for pt in &xy_path[1..] {
                        tp.points.push(pt_linear(
                            Point3::new(pt[0], pt[1], pass_z),
                            p.feed_rate,
                        ));
                    }
                    tp.finish_pass(2);
                }
                let end_pos = tp.points.last().unwrap().position;
                tp.points
                    .push(ToolpathPoint::retract(Point3::new(end_pos.x, end_pos.y, safe_z)));
                for pt in &mut tp.points {
                    pt.orientation = nalgebra::Unit::new_normalize(Vector3::z());
                }
                total_points = total_points.saturating_add(tp.points.len());
                ensure!(
                    total_points <= MAX_TOTAL_POINTS,
                    "2D Pocket exceeds {MAX_TOTAL_POINTS} total points"
                );
                toolpaths.push(tp);
            }
            prev_z = pass_z;
        }

        Ok(toolpaths)
    }
}

fn validate_params(p: &Pocket2DParams, tool: &Tool) -> Result<()> {
    ensure!(
        [
            p.start_z,
            p.cut_depth_mm,
            p.step_down_mm,
            p.stepover_ratio,
            p.stock_to_leave,
            p.raster_angle_deg,
            p.ramp_length_mm,
            p.feed_rate,
            p.plunge_rate,
            p.clearance_mm,
            p.tolerance_mm,
        ]
        .into_iter()
        .all(f64::is_finite),
        "2D Pocket parameters must be finite"
    );
    ensure!(p.cut_depth_mm > 0.0, "Cut depth must be positive");
    ensure!(p.step_down_mm > 0.0, "Step-down must be positive");
    ensure!(
        p.stepover_ratio > 0.0 && p.stepover_ratio <= 0.9,
        "Stepover ratio must be in (0, 0.9]"
    );
    ensure!(
        p.stock_to_leave >= 0.0,
        "Pocket radial stock-to-leave cannot be negative"
    );
    ensure!(
        p.ramp_length_mm >= 0.0,
        "Pocket ramp length cannot be negative"
    );
    ensure!(p.feed_rate > 0.0 && p.plunge_rate > 0.0, "Feeds must be positive");
    ensure!(p.clearance_mm > 0.0, "Clearance must be positive");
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
    Ok(())
}

fn pocket_cutter_radius(tool: &Tool) -> Result<f64> {
    let d = tool.shape.diameter();
    ensure!(d.is_finite() && d > 0.0, "Tool diameter must be positive");
    match tool.shape {
        ToolShape::FlatEnd { .. } | ToolShape::BallEnd { .. } | ToolShape::BullNose { .. } => {
            Ok(d * 0.5)
        }
        _ => anyhow::bail!("2D Pocket requires a Flat, Ball, or Bull-Nose end mill"),
    }
}

fn closed_loops(region: &Region2, reverse: bool) -> Vec<Vec<Point2>> {
    region
        .rings
        .iter()
        .map(|ring| {
            let mut pts = ring.clone();
            if reverse {
                pts.reverse();
            }
            if let Some(&first) = pts.first() {
                pts.push(first);
            }
            pts
        })
        .collect()
}

fn build_offset_paths(
    allowed: &Region2,
    stepover: f64,
    reverse: bool,
) -> Result<Vec<Vec<Point2>>> {
    let mut levels = vec![allowed.clone()];
    for level in 1..=MAX_OFFSET_LEVELS {
        crate::toolpath::cancellation::checkpoint()?;
        let next = allowed.offset(-(level as f64 * stepover))?;
        if next.rings.is_empty() {
            break;
        }
        levels.push(next);
        ensure!(
            level < MAX_OFFSET_LEVELS,
            "2D Pocket offset clearing exceeds {MAX_OFFSET_LEVELS} levels"
        );
    }
    // Cut inside-out so the final pass cleans the pocket walls and islands cleanly
    let mut paths = Vec::new();
    for region in levels.iter().rev() {
        paths.extend(closed_loops(region, reverse));
    }
    Ok(paths)
}

fn rotate_point(p: Point2, cos_a: f64, sin_a: f64) -> Point2 {
    [p[0] * cos_a - p[1] * sin_a, p[0] * sin_a + p[1] * cos_a]
}

fn build_raster_paths(
    allowed: &Region2,
    spacing: f64,
    angle_deg: f64,
) -> Result<Vec<Vec<Point2>>> {
    let rad = angle_deg.to_radians();
    let (cos_m, sin_m) = ((-rad).cos(), (-rad).sin());
    let (cos_p, sin_p) = (rad.cos(), rad.sin());

    let rot_rings: Vec<Vec<Point2>> = allowed
        .rings
        .iter()
        .map(|ring| ring.iter().map(|&pt| rotate_point(pt, cos_m, sin_m)).collect())
        .collect();
    let rotated = Region2::new(rot_rings, allowed.tolerance_mm)?;
    let Some((low, high)) = rotated.bounds() else {
        return Ok(vec![]);
    };
    let rows = ((high[1] - low[1]) / spacing).ceil().max(1.0) as usize;
    ensure!(rows <= MAX_RASTER_ROWS, "2D Pocket exceeds {MAX_RASTER_ROWS} raster rows");
    let step = (high[1] - low[1]) / rows as f64;

    let mut paths = Vec::new();
    let mut edges_tested = 0_usize;
    for row in 0..rows {
        crate::toolpath::cancellation::checkpoint()?;
        let y = low[1] + (row as f64 + 0.5) * step;
        let mut xs = Vec::new();
        for (a, b) in rotated.segments() {
            edges_tested += 1;
            ensure!(
                edges_tested <= MAX_SCAN_EDGES,
                "2D Pocket exceeds scanline intersection budget"
            );
            if (a[1] <= y && b[1] > y) || (b[1] <= y && a[1] > y) {
                xs.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
            }
        }
        xs.sort_by(f64::total_cmp);
        ensure!(xs.len() % 2 == 0, "Ambiguous 2D pocket scanline");
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] <= 1e-9 {
                continue;
            }
            let p0 = rotate_point([pair[0], y], cos_p, sin_p);
            let p1 = rotate_point([pair[1], y], cos_p, sin_p);
            if distance(p0, p1) <= 1e-9 {
                continue;
            }
            if row % 2 == 1 {
                paths.push(vec![p1, p0]);
            } else {
                paths.push(vec![p0, p1]);
            }
        }
    }
    Ok(paths)
}

fn polyline_length(pts: &[Point2]) -> f64 {
    pts.windows(2).map(|w| distance(w[0], w[1])).sum()
}

fn emit_pocket_ramp(
    out: &mut Vec<ToolpathPoint>,
    pts: &[Point2],
    z_start: f64,
    z_end: f64,
    ramp_dist: f64,
    plunge_rate: f64,
) {
    let mut accum = 0.0;
    for pair in pts.windows(2) {
        let seg_len = distance(pair[0], pair[1]);
        if seg_len <= 1e-12 {
            continue;
        }
        let next = accum + seg_len;
        if next >= ramp_dist - 1e-12 {
            let frac = ((ramp_dist - accum) / seg_len).clamp(0.0, 1.0);
            let xy = lerp(pair[0], pair[1], frac);
            out.push(pt_linear(Point3::new(xy[0], xy[1], z_end), plunge_rate));
            return;
        }
        let z = z_start + (z_end - z_start) * (next / ramp_dist);
        out.push(pt_linear(Point3::new(pair[1][0], pair[1][1], z), plunge_rate));
        accum = next;
    }
}

fn emit_pocket_reverse_prefix(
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
        out.push(pt_linear(Point3::new(xy[0], xy[1], z), feed_rate));
    }
}

fn emit_pocket_range(
    out: &mut Vec<ToolpathPoint>,
    pts: &[Point2],
    s_from: f64,
    s_to: f64,
    z: f64,
    feed_rate: f64,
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
        let t1 = ((clip_b - seg_a) / seg_len).clamp(0.0, 1.0);
        let xy1 = lerp(pair[0], pair[1], t1);
        out.push(pt_linear(Point3::new(xy1[0], xy1[1], z), feed_rate));
    }
}

fn verify_pocket_sweeps(region: &Region2, paths: &[Vec<Point2>], radius: f64) -> Result<()> {
    let mut queries = 0_usize;
    let edges = region.segments().count();
    for path in paths {
        crate::toolpath::cancellation::checkpoint()?;
        for pair in path.windows(2) {
            queries += edges;
            ensure!(
                queries <= MAX_SCAN_EDGES,
                "2D Pocket exceeds swept-volume validation budget"
            );
            ensure!(
                swept_disk_fits(
                    region,
                    pair[0],
                    pair[1],
                    radius,
                    radius,
                    region.tolerance_mm * 0.25
                ),
                "2D Pocket cutter sweep violates outer wall or island boundary"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{segment_distance, Affine2, Path2};
    use crate::MoveType;

    fn dummy_model() -> WorkpieceModel {
        crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap()
    }

    fn rect_ring(x: f64, y: f64, w: f64, h: f64) -> Vec<Point2> {
        Path2::rectangle(x, y, w, h)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap()
    }

    #[test]
    fn offset_pocket_with_island_clears_interior_and_never_violates_island() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "4mm flat", 4.0, 12.0);
        let machine = crate::kinematics::default_trunnion_config();
        // 30x30 outer pocket with 8x8 central island at [11,19] x [11,19]
        let region = Region2::new(
            vec![rect_ring(0.0, 0.0, 30.0, 30.0), rect_ring(11.0, 11.0, 8.0, 8.0)],
            0.01,
        )
        .unwrap();
        let params = Pocket2DParams {
            pattern: Pocket2DPattern::Offset,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 1.0,
            stepover_ratio: 0.45,
            stock_to_leave: 0.2,
            ..Default::default()
        };
        let paths = Pocket2D {
            region: region.clone(),
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();
        assert!(paths.len() >= 4, "expected multiple offset rings across 2 Z passes");

        // Independent dense sampling: every cutting point must stay >= radius + allowance from all walls/islands
        let required_clearance = 2.0 + 0.2 - 1e-3;
        for tp in &paths {
            for pair in tp.points.windows(2) {
                if pair[1].move_type != MoveType::Linear {
                    continue;
                }
                for s in 0..=10 {
                    let t = s as f64 / 10.0;
                    let p = [
                        pair[0].position.x + (pair[1].position.x - pair[0].position.x) * t,
                        pair[0].position.y + (pair[1].position.y - pair[0].position.y) * t,
                    ];
                    assert!(
                        region.contains(p),
                        "cutting point {p:?} entered island or left pocket"
                    );
                    let dist = region.boundary_distance(p);
                    assert!(
                        dist >= required_clearance,
                        "cutting point {p:?} too close to wall/island: {dist:.4} < {required_clearance:.4}"
                    );
                }
            }
        }

        // Verify area coverage: sample interior points of the final Z pass (z=3.0)
        let final_segs: Vec<(Point2, Point2)> = paths
            .iter()
            .flat_map(|tp| tp.points.windows(2))
            .filter(|w| w[1].move_type == MoveType::Linear && (w[1].position.z - 3.0).abs() < 1e-6)
            .map(|w| ([w[0].position.x, w[0].position.y], [w[1].position.x, w[1].position.y]))
            .collect();
        for ix in 3..=27 {
            for iy in 3..=27 {
                let p = [ix as f64, iy as f64];
                if !region.contains(p) || region.boundary_distance(p) < 2.25 {
                    continue;
                }
                let nearest = final_segs
                    .iter()
                    .map(|&(a, b)| segment_distance(p, a, b))
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    nearest <= 2.05,
                    "uncut material left at {p:?}: nearest cutter center {nearest:.4}"
                );
            }
        }
    }

    #[test]
    fn raster_pocket_at_angle_splits_around_island_with_safe_retracts() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "3mm flat", 3.0, 10.0);
        let machine = crate::kinematics::default_trunnion_config();
        let region = Region2::new(
            vec![rect_ring(0.0, 0.0, 24.0, 24.0), rect_ring(9.0, 9.0, 6.0, 6.0)],
            0.01,
        )
        .unwrap();
        let params = Pocket2DParams {
            pattern: Pocket2DPattern::Raster,
            start_z: 5.0,
            cut_depth_mm: 1.5,
            step_down_mm: 1.5,
            stepover_ratio: 0.5,
            raster_angle_deg: 45.0,
            final_profile_pass: true,
            ..Default::default()
        };
        let paths = Pocket2D {
            region: region.clone(),
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();
        assert!(paths.len() > 10, "expected split raster segments + boundary passes");
        for tp in &paths {
            assert_eq!(tp.points.first().unwrap().move_type, MoveType::Rapid);
            assert_eq!(tp.points.last().unwrap().move_type, MoveType::Retract);
            for pair in tp.points.windows(2) {
                if pair[1].move_type == MoveType::Linear {
                    let mid = [
                        0.5 * (pair[0].position.x + pair[1].position.x),
                        0.5 * (pair[0].position.y + pair[1].position.y),
                    ];
                    assert!(
                        region.contains(mid) && region.boundary_distance(mid) >= 1.49,
                        "raster segment crossed island at {mid:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn rejects_oversized_tool_and_invalid_tool_shapes() {
        let model = dummy_model();
        let machine = crate::kinematics::default_trunnion_config();
        let region = Region2::new(vec![rect_ring(0.0, 0.0, 10.0, 10.0)], 0.01).unwrap();
        let huge = Tool::flat_end(1, "12mm", 12.0, 12.0);
        assert!(Pocket2D {
            region: region.clone(),
        }
        .generate(&model, &huge, &machine, &Pocket2DParams::default())
        .is_err());

        let mut vbit = Tool::flat_end(2, "V90", 6.0, 6.0);
        vbit.shape = ToolShape::ChamferMill {
            tip_diameter: 0.0,
            diameter: 6.0,
            taper_angle: 90.0,
            flute_length: 6.0,
        };
        assert!(Pocket2D { region }
            .generate(&model, &vbit, &machine, &Pocket2DParams::default())
            .is_err());
    }

    #[test]
    fn pocket_ramping_descends_gradually_inside_allowed_region() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "4mm flat", 4.0, 12.0);
        let machine = crate::kinematics::default_trunnion_config();
        let region = Region2::new(
            vec![rect_ring(0.0, 0.0, 30.0, 30.0), rect_ring(11.0, 11.0, 8.0, 8.0)],
            0.01,
        )
        .unwrap();
        let params = Pocket2DParams {
            pattern: Pocket2DPattern::Offset,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 1.0,
            stepover_ratio: 0.45,
            ramp_length_mm: 8.0,
            ..Default::default()
        };
        let paths = Pocket2D {
            region: region.clone(),
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();
        assert!(!paths.is_empty());
        let mut saw_ramp = false;
        for tp in &paths {
            let lead_in = &tp.points[1];
            assert_eq!(lead_in.move_type, MoveType::LeadIn);
            // First Z level must descend to start_z=5.0, second to prev_z=4.0 (never straight plunge).
            assert!(
                (lead_in.position.z - 5.0).abs() < 1e-6 || (lead_in.position.z - 4.0).abs() < 1e-6,
                "unexpected lead_in z={}",
                lead_in.position.z
            );
            assert!(tp.machining_passes().is_some());
            for w in tp.points.windows(2) {
                if !w[1].move_type.is_cutting() {
                    continue;
                }
                let h = (w[1].position.x - w[0].position.x).hypot(w[1].position.y - w[0].position.y);
                let dz = (w[1].position.z - w[0].position.z).abs();
                if h > 0.1 && dz > 0.05 {
                    saw_ramp = true;
                }
                let mid = [
                    0.5 * (w[0].position.x + w[1].position.x),
                    0.5 * (w[0].position.y + w[1].position.y),
                ];
                assert!(
                    region.contains(mid) && region.boundary_distance(mid) >= 1.99,
                    "ramping move left allowed pocket at {mid:?}"
                );
            }
        }
        assert!(saw_ramp, "expected sloped ramping segments inside pocket");
    }
}
