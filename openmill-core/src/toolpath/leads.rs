//! Lead-in / lead-out post-pass.
//!
//! Strategies emit toolpaths with simple vertical plunges at cut entries —
//! the tool descends straight down through the stock from clearance Z to
//! the cut surface. That's mechanically fine on rigid machines but causes
//! tool deflection, dwell marks, and shortened tool life on softer
//! setups. This module rewrites those entries (and the matching exits)
//! into ramped or arc'd approaches.
//!
//! Scope (intentionally narrow for v1):
//! - Only modifies paths with a vertical +Z tool axis. Unsupported tilted
//!   paths return an error without partially changing the original path.
//! - Targets the `LeadIn`/`LeadOut` move types if the strategy emitted
//!   them, otherwise the first/last `Linear` segment of each contiguous
//!   cutting block.
//! - User opts in per operation via [`LeadConfig::kind`]; the default
//!   `LeadKind::None` is a no-op so existing behaviour is preserved.

use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

use crate::toolpath::{MoveType, Toolpath, ToolpathPoint};

/// Shape of the lead motion. See [`LeadConfig`] for the per-op container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadKind {
    /// No lead — strategies' default vertical plunge is kept.
    None,
    /// Diagonal ramp into the cut at `angle_deg` over `length_mm`.
    Ramp,
    /// Quarter-circle arc tangent to the cut direction with radius `length_mm`.
    Arc,
}

impl Default for LeadKind {
    fn default() -> Self {
        LeadKind::None
    }
}

const MAX_LEAD_POINTS: usize = 2_000_000;

/// Per-operation lead-in / lead-out configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LeadConfig {
    pub kind: LeadKind,
    /// Lead length [mm]. For `Arc` this is the radius; for `Ramp` it's
    /// the horizontal run of the approach.
    pub length_mm: f64,
    /// Ramp angle measured from horizontal [degrees]. Ignored for `Arc`.
    /// Typical values: 3–15° for soft materials, 1–5° for steel.
    pub angle_deg: f64,
    /// Number of interpolated points along the arc. Ignored for `Ramp`.
    /// Higher values produce smoother arcs at the cost of more G-code.
    pub arc_steps: usize,
    /// Optional upper bound on quarter-circle arc chord error [mm]. When set,
    /// the effective step count is raised as needed to stay within tolerance.
    #[serde(default)]
    pub max_chord_error_mm: Option<f64>,
    /// Limit the lead centreline to the stock's XY bounding rectangle.
    #[serde(default)]
    pub limit_to_stock_xy: bool,
    /// When constraining leads to stock/region bounds, shrink allowed XY by the
    /// cutter radius so the full tool disk stays inside the safe area.
    #[serde(default)]
    pub check_cutter_radius: bool,
}

impl Default for LeadConfig {
    fn default() -> Self {
        LeadConfig {
            kind: LeadKind::None,
            length_mm: 2.0,
            angle_deg: 5.0,
            arc_steps: 8,
            max_chord_error_mm: None,
            limit_to_stock_xy: false,
            check_cutter_radius: false,
        }
    }
}

impl LeadConfig {
    pub fn is_active(&self) -> bool {
        self.kind != LeadKind::None
    }

    /// Maximum chord deviation (sagitta) of the quarter-circle arc lead [mm].
    pub fn arc_chord_error_mm(&self) -> f64 {
        if self.length_mm <= 0.0 || !self.length_mm.is_finite() {
            return 0.0;
        }
        let steps = self.arc_steps.max(2);
        let dtheta = std::f64::consts::FRAC_PI_2 / (steps - 1) as f64;
        self.length_mm * (1.0 - (0.5 * dtheta).cos())
    }

    /// Minimum number of interpolated points along a quarter-circle arc of
    /// `radius_mm` so that chord deviation stays at or below `max_chord_error_mm`.
    pub fn min_arc_steps_for_tolerance(radius_mm: f64, max_chord_error_mm: f64) -> Result<usize> {
        ensure!(
            radius_mm.is_finite() && radius_mm > 0.0,
            "Arc radius must be positive"
        );
        ensure!(
            max_chord_error_mm.is_finite() && max_chord_error_mm > 0.0,
            "Arc chord error tolerance must be positive"
        );
        if max_chord_error_mm >= radius_mm {
            return Ok(2);
        }
        let ratio = (1.0 - max_chord_error_mm / radius_mm).clamp(-1.0, 1.0);
        let half_dtheta = ratio.acos();
        ensure!(
            half_dtheta > 0.0,
            "Arc chord error tolerance is too small for the given radius"
        );
        let segs = (std::f64::consts::FRAC_PI_2 / (2.0 * half_dtheta))
            .ceil()
            .max(1.0);
        ensure!(
            segs + 1.0 <= 4096.0,
            "Arc chord error tolerance requires more than 4096 steps"
        );
        Ok(segs as usize + 1)
    }

    /// Vertical rise of a ramp lead [mm]. Returns `0.0` for non-ramp leads.
    pub fn ramp_height_mm(&self) -> f64 {
        if self.kind == LeadKind::Ramp
            && self.length_mm.is_finite()
            && self.length_mm > 0.0
            && self.angle_deg.is_finite()
            && self.angle_deg > 0.0
            && self.angle_deg < 90.0
        {
            self.length_mm * self.angle_deg.to_radians().tan()
        } else {
            0.0
        }
    }
}

/// `axis.z` must be at least this for a tool axis to count as "essentially
/// vertical". `cos(5°) ≈ 0.9962`, so tilts beyond ~5° from +Z opt out of
/// the lead post-pass (preserves whatever entry the strategy designed).
const VERTICAL_Z_MIN: f64 = 0.9962;

fn is_vertical(axis: &Vector3<f64>) -> bool {
    axis.z >= VERTICAL_Z_MIN
}

/// Apply leads to one toolpath in place. Walks the points and looks for
/// rapid → cut and cut → rapid boundaries; inserts intermediate points for
/// each lead and rebuilds clearance links. Unsupported tool axes and invalid
/// settings return an error without changing the original path.
pub fn apply_leads(tp: &mut Toolpath, lead: &LeadConfig) -> Result<()> {
    apply_leads_within_bounds(tp, lead, None)
}

/// Optional geometric bounds enforced on inserted lead-in / lead-out moves.
#[derive(Debug, Clone, Copy, Default)]
pub struct LeadContactBounds<'a> {
    /// Optional stock XY bounding rectangle `(min_xy, max_xy)`.
    pub stock_xy: Option<([f64; 2], [f64; 2])>,
    /// Cutter radius `[mm]`; shrinks allowed stock bounds and requires at least
    /// this clearance to `allowed_region` boundaries and holes.
    pub cutter_radius_mm: f64,
    /// Optional closed machining region (outer contours + holes/islands).
    pub allowed_region: Option<&'a crate::geometry2d::Region2>,
}

/// Apply leads transactionally while enforcing clearance height, total point
/// budget, optional arc chord error tolerance, and an optional allowed XY
/// contact bounding box `(min_xy, max_xy)`.
pub fn apply_leads_within_bounds(
    tp: &mut Toolpath,
    lead: &LeadConfig,
    allowed_xy: Option<([f64; 2], [f64; 2])>,
) -> Result<()> {
    apply_leads_with_contact_bounds(
        tp,
        lead,
        &LeadContactBounds {
            stock_xy: allowed_xy,
            cutter_radius_mm: 0.0,
            allowed_region: None,
        },
    )
}

/// Apply leads transactionally while enforcing clearance height, point budget,
/// cutter-radius clearance against stock bounds, and optional hole/island checks
/// against a closed [`crate::geometry2d::Region2`].
pub fn apply_leads_with_contact_bounds(
    tp: &mut Toolpath,
    lead: &LeadConfig,
    bounds: &LeadContactBounds<'_>,
) -> Result<()> {
    if lead.kind == LeadKind::None {
        return Ok(());
    }
    super::cancellation::checkpoint()?;
    ensure!(
        bounds.cutter_radius_mm.is_finite() && bounds.cutter_radius_mm >= 0.0,
        "Lead cutter radius must be finite and non-negative"
    );
    ensure!(
        !lead.limit_to_stock_xy || bounds.stock_xy.is_some(),
        "Missing stock bounds for constrained lead"
    );
    ensure!(tp.points.len() <= MAX_LEAD_POINTS, "Input exceeds lead point limit");
    ensure!(
        lead.length_mm.is_finite() && lead.length_mm > 0.,
        "Lead length must be positive"
    );
    if lead.kind == LeadKind::Ramp {
        ensure!(
            lead.angle_deg.is_finite() && lead.angle_deg > 0. && lead.angle_deg < 90.,
            "Ramp angle must be in (0, 90) degrees"
        );
    }
    let mut effective_arc_steps = lead.arc_steps;
    if lead.kind == LeadKind::Arc {
        ensure!(
            (2..=4096).contains(&lead.arc_steps),
            "Arc steps must be between 2 and 4096"
        );
        if let Some(tol) = lead.max_chord_error_mm {
            let required = LeadConfig::min_arc_steps_for_tolerance(lead.length_mm, tol)?;
            effective_arc_steps = effective_arc_steps.max(required);
            ensure!(
                effective_arc_steps <= 4096,
                "Effective arc steps ({effective_arc_steps}) exceeds 4096"
            );
        }
    }
    let r = bounds.cutter_radius_mm;
    let effective_xy = if let Some((min_xy, max_xy)) = bounds.stock_xy {
        ensure!(
            min_xy.into_iter().chain(max_xy).all(f64::is_finite)
                && min_xy[0] <= max_xy[0]
                && min_xy[1] <= max_xy[1],
            "Invalid allowed XY contact bounds"
        );
        let shrunk = ([min_xy[0] + r, min_xy[1] + r], [max_xy[0] - r, max_xy[1] - r]);
        ensure!(
            shrunk.0[0] <= shrunk.1[0] && shrunk.0[1] <= shrunk.1[1],
            "Allowed XY contact bounds are too small for cutter radius {r:.3} mm"
        );
        Some(shrunk)
    } else {
        None
    };
    ensure!(
        tp.points
            .iter()
            .all(|p| (p.orientation.as_ref() - Vector3::z()).norm() < 1e-8),
        "Common leads require a vertical tool axis"
    );
    let clearance_z = tp
        .points
        .iter()
        .filter(|p| !super::blocks::is_cut(p.move_type))
        .map(|p| p.position.z)
        .fold(None::<f64>, |acc, z| Some(acc.map_or(z, |m| m.max(z))));
    let mut result = build_with_leads(
        tp,
        lead,
        effective_arc_steps,
        clearance_z,
        effective_xy,
        bounds.allowed_region,
        r,
    )?;
    super::blocks::relink_fixed(&mut result)?;
    super::cancellation::checkpoint()?;
    *tp = result;
    Ok(())
}

fn validate_lead_segment_region(
    from: [f64; 2],
    to: [f64; 2],
    region: &crate::geometry2d::Region2,
    cutter_radius_mm: f64,
) -> Result<()> {
    let dist = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
    let samples = ((dist / 0.25).ceil() as usize).clamp(4, 512);
    for s in 0..=samples {
        let t = s as f64 / samples as f64;
        let pt = [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t];
        ensure!(
            region.contains(pt),
            "Lead move ({:.3}, {:.3}) enters hole/island or leaves allowed region",
            pt[0],
            pt[1]
        );
        if cutter_radius_mm > 0.0 {
            let clearance = region.boundary_distance(pt);
            ensure!(
                clearance >= cutter_radius_mm - 1e-6,
                "Lead move ({:.3}, {:.3}) violates cutter-radius clearance ({:.3} mm < {:.3} mm)",
                pt[0],
                pt[1],
                clearance,
                cutter_radius_mm
            );
        }
    }
    Ok(())
}

fn validate_lead_point(
    pt: &ToolpathPoint,
    clearance_z: Option<f64>,
    allowed_xy: Option<([f64; 2], [f64; 2])>,
) -> Result<()> {
    if let Some(cz) = clearance_z {
        ensure!(
            pt.position.z <= cz + 1e-6,
            "Lead height (Z={:.3} mm) exceeds clearance plane (Z={:.3} mm); reduce lead length/angle or raise clearance",
            pt.position.z,
            cz
        );
    }
    if let Some((min_xy, max_xy)) = allowed_xy {
        ensure!(
            pt.position.x >= min_xy[0] - 1e-6
                && pt.position.x <= max_xy[0] + 1e-6
                && pt.position.y >= min_xy[1] - 1e-6
                && pt.position.y <= max_xy[1] + 1e-6,
            "Lead move ({:.3}, {:.3}) leaves allowed XY contact area",
            pt.position.x,
            pt.position.y
        );
    }
    Ok(())
}

fn build_with_leads(
    tp: &Toolpath,
    lead: &LeadConfig,
    effective_arc_steps: usize,
    clearance_z: Option<f64>,
    allowed_xy: Option<([f64; 2], [f64; 2])>,
    allowed_region: Option<&crate::geometry2d::Region2>,
    cutter_radius_mm: f64,
) -> Result<Toolpath> {
    let mut effective_lead = *lead;
    effective_lead.arc_steps = effective_arc_steps;
    let mut result = tp.clone();
    if !effective_lead.is_active() || tp.points.len() < 2 {
        return Ok(result);
    }

    let n = tp.points.len();
    let mut out = Vec::with_capacity(n);
    let mut orig_pos = Vec::with_capacity(n);

    for i in 0..n {
        if i % 256 == 0 {
            super::cancellation::checkpoint()?;
        }
        let p = &tp.points[i];
        let cur_axis = p.orientation.into_inner();
        let cur_is_cut = matches!(
            p.move_type,
            MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut
        );

        // ── Lead-in (rapid → cut) at the leading edge ──────────────────
        if cur_is_cut && i > 0 {
            let prev = &tp.points[i - 1];
            let prev_is_rapid = matches!(prev.move_type, MoveType::Rapid | MoveType::Retract);
            if prev_is_rapid && is_vertical(&cur_axis) && is_vertical(&prev.orientation.into_inner())
            {
                if let Some(next_cut) = following_cut(&tp.points, i) {
                    validate_lead_point(p, clearance_z, allowed_xy)?;
                    let dir = cut_direction(&p.position, &tp.points[next_cut].position)?;
                    let leads = build_lead_in(&p.position, &dir, p.feed_rate, &effective_lead);
                    ensure!(
                        out.len().saturating_add(leads.len()).saturating_add(1) <= MAX_LEAD_POINTS,
                        "Toolpath with leads exceeds {MAX_LEAD_POINTS} point limit"
                    );
                    let mut prev_xy: Option<[f64; 2]> = None;
                    for lp in leads {
                        validate_lead_point(&lp, clearance_z, allowed_xy)?;
                        let cur_xy = [lp.position.x, lp.position.y];
                        if let Some(region) = allowed_region {
                            validate_lead_segment_region(
                                prev_xy.unwrap_or(cur_xy),
                                cur_xy,
                                region,
                                cutter_radius_mm,
                            )?;
                        }
                        prev_xy = Some(cur_xy);
                        out.push(lp);
                    }
                    if let (Some(region), Some(last_xy)) = (allowed_region, prev_xy) {
                        validate_lead_segment_region(
                            last_xy,
                            [p.position.x, p.position.y],
                            region,
                            cutter_radius_mm,
                        )?;
                    }
                }
            }
        }

        ensure!(
            out.len().saturating_add(1) <= MAX_LEAD_POINTS,
            "Toolpath with leads exceeds {MAX_LEAD_POINTS} point limit"
        );
        orig_pos.push(out.len());
        out.push(p.clone());

        // ── Lead-out (cut → rapid) at the trailing edge ────────────────
        if cur_is_cut && i + 1 < n {
            let next = &tp.points[i + 1];
            let next_is_rapid = matches!(next.move_type, MoveType::Rapid | MoveType::Retract);
            if next_is_rapid && is_vertical(&cur_axis) && is_vertical(&next.orientation.into_inner())
            {
                if let Some(prev_cut) = preceding_cut(&tp.points, i) {
                    validate_lead_point(p, clearance_z, allowed_xy)?;
                    let dir = cut_direction(&tp.points[prev_cut].position, &p.position)?;
                    let leads = build_lead_out(&p.position, &dir, p.feed_rate, &effective_lead);
                    ensure!(
                        out.len().saturating_add(leads.len()) <= MAX_LEAD_POINTS,
                        "Toolpath with leads exceeds {MAX_LEAD_POINTS} point limit"
                    );
                    let mut prev_xy = [p.position.x, p.position.y];
                    for lp in leads {
                        validate_lead_point(&lp, clearance_z, allowed_xy)?;
                        let cur_xy = [lp.position.x, lp.position.y];
                        if let Some(region) = allowed_region {
                            validate_lead_segment_region(prev_xy, cur_xy, region, cutter_radius_mm)?;
                        }
                        prev_xy = cur_xy;
                        out.push(lp);
                    }
                }
            }
        }
    }

    if let Some(spans) = result.machining_passes.as_mut() {
        for span in spans.iter_mut() {
            if span.moves.start < span.moves.end && span.moves.end <= n {
                span.moves = orig_pos[span.moves.start]..(orig_pos[span.moves.end - 1] + 1);
            }
        }
    }
    result.points = out;
    Ok(result)
}

fn preceding_cut(points: &[ToolpathPoint], idx: usize) -> Option<usize> {
    idx.checked_sub(1)
        .filter(|&j| super::blocks::is_cut(points[j].move_type))
}

fn following_cut(points: &[ToolpathPoint], idx: usize) -> Option<usize> {
    (idx + 1 < points.len() && super::blocks::is_cut(points[idx + 1].move_type)).then_some(idx + 1)
}

/// A vertical edge has no XY tangent. Never add an arbitrary lateral cut.
fn cut_direction(from: &Point3<f64>, to: &Point3<f64>) -> Result<Vector3<f64>> {
    let mut d = to - from;
    d.z = 0.0;
    let length = d.norm();
    ensure!(length.is_finite() && length > 1e-9,
        "No XY tangent for common lead. Disable the lead or change the entry/exit path");
    Ok(d / length)
}

/// Build the points of an opt-in lead-in ending exactly at `entry`. The
/// returned points should be spliced *before* the original entry so the
/// path becomes `[..rapid, lead_points.., entry, ..cut..]`.
fn build_lead_in(
    entry: &Point3<f64>,
    cut_dir: &Vector3<f64>,
    feed: f64,
    lead: &LeadConfig,
) -> Vec<ToolpathPoint> {
    match lead.kind {
        LeadKind::None => Vec::new(),
        LeadKind::Ramp => {
            let dz = lead.length_mm * lead.angle_deg.to_radians().tan();
            let start = Point3::new(
                entry.x - cut_dir.x * lead.length_mm,
                entry.y - cut_dir.y * lead.length_mm,
                entry.z + dz,
            );
            vec![ToolpathPoint {
                position: start,
                orientation: nalgebra::Vector3::z_axis(),
                feed_rate: feed,
                move_type: MoveType::LeadIn,
            }]
        }
        LeadKind::Arc => arc_quarter(entry, cut_dir, lead.length_mm, lead.arc_steps, feed, true),
    }
}

fn build_lead_out(
    exit: &Point3<f64>,
    cut_dir: &Vector3<f64>,
    feed: f64,
    lead: &LeadConfig,
) -> Vec<ToolpathPoint> {
    match lead.kind {
        LeadKind::None => Vec::new(),
        LeadKind::Ramp => {
            let dz = lead.length_mm * lead.angle_deg.to_radians().tan();
            let end = Point3::new(
                exit.x + cut_dir.x * lead.length_mm,
                exit.y + cut_dir.y * lead.length_mm,
                exit.z + dz,
            );
            vec![ToolpathPoint {
                position: end,
                orientation: nalgebra::Vector3::z_axis(),
                feed_rate: feed,
                move_type: MoveType::LeadOut,
            }]
        }
        LeadKind::Arc => arc_quarter(exit, cut_dir, lead.length_mm, lead.arc_steps, feed, false),
    }
}

/// Quarter-circle arc tangent to the cut at the entry/exit point. The arc
/// lies in the vertical plane containing `cut_dir` and +Z. When `lead_in`
/// is true the arc descends to the entry; when false it ascends from the
/// exit. Returned points include the tangent point at the cut surface
/// when `lead_in` is false, but exclude it when `lead_in` is true (the
/// existing entry point in the path is the tangent).
fn arc_quarter(
    pivot: &Point3<f64>,
    cut_dir: &Vector3<f64>,
    radius: f64,
    steps: usize,
    feed: f64,
    lead_in: bool,
) -> Vec<ToolpathPoint> {
    let steps = steps.max(2);
    // Centre of arc is `radius` directly above the pivot.
    let cx = pivot.x;
    let cy = pivot.y;
    let cz = pivot.z + radius;
    let mut out = Vec::with_capacity(steps);
    // Sweep from 0 (straight back along -cut_dir at altitude cz, level)
    // to 90° (straight down at pivot). For lead-in we want the path to
    // arrive at the pivot tangent to cut_dir, so the start of the arc is
    // back-and-up.
    for s in 0..steps {
        let t = s as f64 / (steps - 1) as f64;
        let theta = if lead_in {
            // 0 → π/2 : back-up to pivot
            t * std::f64::consts::FRAC_PI_2
        } else {
            // π/2 → 0 : reversed
            t * std::f64::consts::FRAC_PI_2 + std::f64::consts::FRAC_PI_2
        };
        let dx = -cut_dir.x * radius * theta.cos();
        let dy = -cut_dir.y * radius * theta.cos();
        let dz = -radius * theta.sin();
        let pt = Point3::new(cx + dx, cy + dy, cz + dz);
        // For lead-in skip the last (tangent) point — it equals `pivot`
        // and is already in the path. For lead-out skip the first.
        let on_pivot = if lead_in { s == steps - 1 } else { s == 0 };
        if on_pivot {
            continue;
        }
        out.push(ToolpathPoint {
            position: pt,
            orientation: nalgebra::Vector3::z_axis(),
            feed_rate: feed,
            move_type: if lead_in {
                MoveType::LeadIn
            } else {
                MoveType::LeadOut
            },
        });
    }
    out
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolpath::{OperationType, Toolpath, ToolpathPoint};
    use nalgebra::Vector3;

    fn rapid(p: [f64; 3]) -> ToolpathPoint {
        ToolpathPoint {
            position: Point3::new(p[0], p[1], p[2]),
            orientation: Vector3::z_axis(),
            feed_rate: 0.0,
            move_type: MoveType::Rapid,
        }
    }
    fn cut(p: [f64; 3], f: f64) -> ToolpathPoint {
        ToolpathPoint {
            position: Point3::new(p[0], p[1], p[2]),
            orientation: Vector3::z_axis(),
            feed_rate: f,
            move_type: MoveType::Linear,
        }
    }

    fn simple_path() -> Toolpath {
        let mut tp = Toolpath::new(1, OperationType::Roughing, "leads-test");
        tp.points.push(rapid([0.0, 0.0, 5.0])); // approach at clearance
        tp.points.push(cut([0.0, 0.0, 0.0], 800.0)); // straight plunge
        tp.points.push(cut([10.0, 0.0, 0.0], 800.0)); // horizontal cut
        tp.points.push(rapid([10.0, 0.0, 5.0])); // retract
        tp
    }

    #[test]
    fn small_feed_is_preserved_at_both_ends() {
        for kind in [LeadKind::Ramp, LeadKind::Arc] {
            let mut tp = simple_path();
            tp.points[1].feed_rate = 0.0123;
            tp.points[2].feed_rate = 0.0254;
            let lead = LeadConfig { kind, angle_deg: 10., ..Default::default() };
            apply_leads(&mut tp, &lead).unwrap();
            let mut seen = [false; 2];
            for p in &tp.points {
                match p.move_type {
                    MoveType::LeadIn => {
                        assert_eq!(p.feed_rate, 0.0123);
                        seen[0] = true;
                    }
                    MoveType::LeadOut => {
                        assert_eq!(p.feed_rate, 0.0254);
                        seen[1] = true;
                    }
                    _ => {}
                }
            }
            assert_eq!(seen, [true; 2]);
        }
    }

    #[test]
    fn lead_none_is_noop() {
        let mut tp = simple_path();
        let before = tp.points.len();
        apply_leads(&mut tp, &LeadConfig::default()).unwrap();
        assert_eq!(tp.points.len(), before);
    }

    #[test]
    fn ramp_lead_in_adds_one_point_back_and_up() {
        let mut tp = simple_path();
        let lead = LeadConfig {
            kind: LeadKind::Ramp,
            length_mm: 2.0,
            angle_deg: 10.0,
            arc_steps: 0,
            max_chord_error_mm: None,
            ..Default::default()
        };
        apply_leads(&mut tp, &lead).unwrap();
        // Lead-in adds one point before the cut entry, lead-out adds one
        // before the retract. So we expect +2 points total.
        assert_eq!(
            tp.points.len(),
            6,
            "expected ramp lead-in + lead-out points"
        );
        // The newly inserted lead-in point sits 2 mm back from the cut
        // entry along the cut direction (+X), and elevated.
        let lead_in_pt = &tp.points[1];
        assert!((lead_in_pt.position.x - (-2.0)).abs() < 1e-6, "x");
        assert!(lead_in_pt.position.z > 0.0, "should be above cut surface");
        assert_eq!(lead_in_pt.move_type, MoveType::LeadIn);
    }

    #[test]
    fn arc_lead_in_inserts_multiple_points() {
        let mut tp = simple_path();
        let lead = LeadConfig {
            kind: LeadKind::Arc,
            length_mm: 2.0,
            angle_deg: 0.0,
            arc_steps: 8,
            max_chord_error_mm: None,
            ..Default::default()
        };
        apply_leads(&mut tp, &lead).unwrap();
        // Arc emits (steps - 1) = 7 lead-in points + 7 lead-out points.
        assert_eq!(tp.points.len(), 4 + 14);
        // All inserted points have feed > 0 and are tagged as leads.
        for p in &tp.points {
            if matches!(p.move_type, MoveType::LeadIn | MoveType::LeadOut) {
                assert!(p.feed_rate > 0.0);
            }
        }
        let first = &tp.points[0];
        let entry = &tp.points[1];
        assert_eq!(first.position.x, entry.position.x);
        let last = tp.points.last().unwrap();
        let exit = &tp.points[tp.points.len() - 2];
        assert_eq!(last.position.x, exit.position.x);
        assert!(exit.position.x > 10. && exit.position.z > 0.);
    }

    #[test]
    fn five_axis_path_is_untouched() {
        let tilted = nalgebra::Unit::new_normalize(Vector3::new(0.2, 0.0, 0.98));
        let mut tp = Toolpath::new(2, OperationType::Finishing, "5ax");
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 0.0, 5.0),
            orientation: tilted,
            feed_rate: 0.0,
            move_type: MoveType::Rapid,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 0.0, 0.0),
            orientation: tilted,
            feed_rate: 600.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(10.0, 0.0, 0.0),
            orientation: tilted,
            feed_rate: 600.0,
            move_type: MoveType::Linear,
        });
        let before = tp.points.len();
        let result = apply_leads(
            &mut tp,
            &LeadConfig {
                kind: LeadKind::Ramp,
                length_mm: 2.0,
                angle_deg: 10.0,
                arc_steps: 0,
                max_chord_error_mm: None,
                ..Default::default()
            },
        );
        assert!(result.is_err());
        assert_eq!(
            tp.points.len(),
            before,
            "Rejected leads must leave the path unchanged"
        );
    }

    #[test]
    fn arc_chord_error_auto_subdivides_and_respects_tolerance() {
        let mut tp = simple_path();
        let radius = 4.0;
        let tol = 0.005;
        let lead = LeadConfig {
            kind: LeadKind::Arc,
            length_mm: radius,
            angle_deg: 0.0,
            arc_steps: 4,
            max_chord_error_mm: Some(tol),
            ..Default::default()
        };
        let min_steps = LeadConfig::min_arc_steps_for_tolerance(radius, tol).unwrap();
        assert!(min_steps > 4, "expected auto-subdivision beyond 4 steps");
        apply_leads(&mut tp, &lead).unwrap();
        // Verify chord deviation from the quarter circle centered at (0, 0, radius)
        let arc_pts: Vec<Point3<f64>> = tp
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::LeadIn)
            .map(|p| p.position)
            .chain(std::iter::once(Point3::new(0.0, 0.0, 0.0)))
            .collect();
        assert_eq!(arc_pts.len(), min_steps);
        let center = Point3::new(0.0, 0.0, radius);
        for w in arc_pts.windows(2) {
            let mid = Point3::from((w[0].coords + w[1].coords) * 0.5);
            let dev = (radius - (mid - center).norm()).abs();
            assert!(
                dev <= tol + 1e-9,
                "chord deviation {dev} exceeds tolerance {tol}"
            );
        }
    }

    #[test]
    fn lead_exceeding_clearance_plane_is_rejected_transactionally() {
        let mut tp = simple_path(); // clearance Z = 5.0, cut Z = 0.0
        let before = tp.points.len();
        let lead = LeadConfig {
            kind: LeadKind::Arc,
            length_mm: 6.0,
            angle_deg: 0.0,
            arc_steps: 8,
            max_chord_error_mm: None,
            ..Default::default()
        };
        let err = apply_leads(&mut tp, &lead).unwrap_err();
        assert!(err.to_string().contains("clearance plane"));
        assert_eq!(tp.points.len(), before);
    }

    #[test]
    fn audit_lead_vertical_segment_never_invents_a_side_cut() {
        let mut tp = simple_path();
        tp.points[2].position = Point3::new(0., 0., -1.);
        let original = serde_json::to_vec(&tp).unwrap();
        for kind in [LeadKind::Ramp, LeadKind::Arc] {
            assert!(apply_leads(&mut tp, &LeadConfig { kind, ..Default::default() }).is_err());
            assert_eq!(serde_json::to_vec(&tp).unwrap(), original);
        }
    }

    #[test]
    fn audit_lead_contact_bounds_include_both_pivots() {
        let mut tp = simple_path();
        tp.points[3].position.x = 0.5;
        let lead = LeadConfig { kind: LeadKind::Ramp, ..Default::default() };
        // Both inserted ends are inside, but the entry pivot is outside.
        tp.points[1].position.x = 0.8;
        tp.points[2].position.x = 0.9;
        tp.points[3].move_type = MoveType::Linear;
        tp.points[3].feed_rate = 800.;
        tp.points[3].position.z = 0.;
        tp.points.push(rapid([0.5, 0., 5.]));
        assert!(apply_leads_within_bounds(&mut tp, &lead, Some(([-2.,-1.],[0.6,1.]))).is_err());
    }

    #[test]
    fn audit_lead_cancellation_is_transactional() {
        let mut tp = simple_path();
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let lead = LeadConfig { kind: LeadKind::Arc, ..Default::default() };
        let result = super::super::cancellation::with_cancel_flag(flag, || apply_leads(&mut tp, &lead));
        assert!(result.is_err());
        assert_eq!(tp.points.len(), 4);
    }

    #[test]
    fn lead_outside_allowed_xy_bounds_is_rejected_transactionally() {
        let mut tp = simple_path();
        let before = tp.points.len();
        let lead = LeadConfig {
            kind: LeadKind::Ramp,
            length_mm: 2.0,
            angle_deg: 10.0,
            arc_steps: 8,
            max_chord_error_mm: None,
            ..Default::default()
        };
        // Lead-in starts at x = -2.0, lead-out ends at x = 12.0
        let err = apply_leads_within_bounds(&mut tp, &lead, Some(([0.0, -5.0], [15.0, 5.0])))
            .unwrap_err();
        assert!(err.to_string().contains("allowed XY contact area"));
        assert_eq!(tp.points.len(), before);

        apply_leads_within_bounds(&mut tp, &lead, Some(([-2.5, -5.0], [12.5, 5.0]))).unwrap();
        assert_eq!(tp.points.len(), 6);
    }

    #[test]
    fn leads_preserve_machining_passes_indices() {
        let mut tp = simple_path();
        tp.finish_pass(1); // cut points [1..3]
        let lead = LeadConfig {
            kind: LeadKind::Ramp,
            length_mm: 2.0,
            angle_deg: 10.0,
            arc_steps: 8,
            max_chord_error_mm: None,
            ..Default::default()
        };
        apply_leads(&mut tp, &lead).unwrap();
        let spans = tp.machining_passes().expect("machining passes preserved");
        assert_eq!(spans.len(), 1);
        let span = &spans[0];
        assert!(span.moves.start > 0 && span.moves.end <= tp.points.len());
        assert!(
            tp.points[span.moves.clone()]
                .iter()
                .all(|p| p.move_type.is_cutting()),
            "all moves inside preserved span must be cutting moves"
        );
    }

    #[test]
    fn lead_contact_bounds_enforces_cutter_radius_against_stock_edges() {
        let mut tp = simple_path();
        let lead = LeadConfig {
            kind: LeadKind::Ramp,
            length_mm: 2.0,
            angle_deg: 10.0,
            check_cutter_radius: true,
            ..Default::default()
        };
        // Centreline fits in [-2.5, 12.5], but with R=2.0 mm cutter disk overflows edges.
        let err = apply_leads_with_contact_bounds(
            &mut tp,
            &lead,
            &LeadContactBounds {
                stock_xy: Some(([-2.5, -5.0], [12.5, 5.0])),
                cutter_radius_mm: 2.0,
                allowed_region: None,
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("allowed XY contact area"));
        assert_eq!(tp.points.len(), 4);

        apply_leads_with_contact_bounds(
            &mut tp,
            &lead,
            &LeadContactBounds {
                stock_xy: Some(([-4.5, -5.0], [14.5, 5.0])),
                cutter_radius_mm: 2.0,
                allowed_region: None,
            },
        )
        .unwrap();
        assert_eq!(tp.points.len(), 6);
    }

    #[test]
    fn lead_contact_bounds_rejects_lead_encroaching_into_island_hole() {
        use crate::geometry2d::Region2;
        // Outer square [-10, 20] x [-10, 10] with an island hole at [-3, -0.5] x [-2, 2]
        // directly behind the ramp lead-in starting at x = -2.0.
        let region = Region2::new(
            vec![
                vec![[-10.0, -10.0], [20.0, -10.0], [20.0, 10.0], [-10.0, 10.0]],
                vec![[-3.0, -2.0], [-0.5, -2.0], [-0.5, 2.0], [-3.0, 2.0]],
            ],
            0.01,
        )
        .unwrap();
        let mut tp = simple_path();
        let lead = LeadConfig {
            kind: LeadKind::Ramp,
            length_mm: 2.0,
            angle_deg: 10.0,
            ..Default::default()
        };
        let err = apply_leads_with_contact_bounds(
            &mut tp,
            &lead,
            &LeadContactBounds {
                stock_xy: None,
                cutter_radius_mm: 0.5,
                allowed_region: Some(&region),
            },
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("hole/island") || err.to_string().contains("clearance"),
            "unexpected error: {err}"
        );
        assert_eq!(tp.points.len(), 4);
    }
}
