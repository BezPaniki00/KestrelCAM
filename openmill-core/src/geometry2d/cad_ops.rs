//! 2D CAD corner reliefs (fillet, dog-bone, T-bone) and pattern arrays (Etap E8).

use super::{distance, Affine2, Path2, Point2, VectorEntity};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerReliefKind {
    #[default]
    Fillet,
    DogBone,
    TBone,
}

fn norm_vec(v: Point2) -> Option<(Point2, f64)> {
    let len = v[0].hypot(v[1]);
    if len <= 1e-12 || !len.is_finite() {
        return None;
    }
    Some(([v[0] / len, v[1] / len], len))
}

fn choose_sweep_by_midpoint<F>(c: Point2, r: f64, p_start: Point2, p_end: Point2, score: F) -> f64
where
    F: Fn(Point2) -> f64,
{
    let a0 = (p_start[1] - c[1]).atan2(p_start[0] - c[0]);
    let a1 = (p_end[1] - c[1]).atan2(p_end[0] - c[0]);
    let sweep_ccw = (a1 - a0).rem_euclid(TAU);
    let sweep_cw = sweep_ccw - TAU;
    let mid_ccw = [
        c[0] + r * (a0 + sweep_ccw * 0.5).cos(),
        c[1] + r * (a0 + sweep_ccw * 0.5).sin(),
    ];
    let mid_cw = [
        c[0] + r * (a0 + sweep_cw * 0.5).cos(),
        c[1] + r * (a0 + sweep_cw * 0.5).sin(),
    ];
    if score(mid_ccw) >= score(mid_cw) {
        sweep_ccw
    } else {
        sweep_cw
    }
}

/// Apply circular fillets, dog-bone corner reliefs, or T-bone corner reliefs
/// to a closed polygon ring.
///
/// When `corner_indices` is `None`, all non-collinear corners of `ring` are
/// relieved; otherwise only the specified vertex indices are modified.
pub fn apply_polygon_corner_relief(
    ring: &[Point2],
    radius_mm: f64,
    kind: CornerReliefKind,
    corner_indices: Option<&[usize]>,
) -> Result<Path2> {
    ensure!(
        ring.len() >= 3,
        "Corner relief requires at least 3 vertices"
    );
    ensure!(
        radius_mm.is_finite() && radius_mm > 0.0,
        "Relief radius must be finite and positive"
    );
    ensure!(
        ring.iter()
            .flatten()
            .all(|v| v.is_finite() && v.abs() <= 1e8),
        "Ring coordinates must be finite"
    );

    let mut clean: Vec<Point2> = ring.to_vec();
    if clean.len() > 1 && distance(clean[0], *clean.last().unwrap()) < 1e-12 {
        clean.pop();
    }
    let n = clean.len();
    ensure!(
        n >= 3,
        "Corner relief requires at least 3 distinct vertices"
    );

    if let Some(indices) = corner_indices {
        ensure!(indices.iter().all(|&i| i < n), "Invalid corner index");
    }

    let mut trim_start = vec![0.0_f64; n];
    let mut trim_end = vec![0.0_f64; n];
    let mut relief_arc: Vec<Option<(Point2, f64, f64, Point2, Point2)>> = vec![None; n];

    for i in 0..n {
        if let Some(filter) = corner_indices {
            if !filter.contains(&i) {
                continue;
            }
        }
        let u = clean[(i + n - 1) % n];
        let v = clean[i];
        let w = clean[(i + 1) % n];
        let (d_in, len_in) = norm_vec([u[0] - v[0], u[1] - v[1]])
            .ok_or_else(|| anyhow::anyhow!("Degenerate zero-length edge in ring"))?;
        let (d_out, len_out) = norm_vec([w[0] - v[0], w[1] - v[1]])
            .ok_or_else(|| anyhow::anyhow!("Degenerate zero-length edge in ring"))?;
        let dot = (d_in[0] * d_out[0] + d_in[1] * d_out[1]).clamp(-1.0, 1.0);
        let theta = dot.acos();
        if theta > PI - 1e-4 || theta < 1e-4 {
            continue;
        }
        let (bisector, _) = norm_vec([d_in[0] + d_out[0], d_in[1] + d_out[1]])
            .ok_or_else(|| anyhow::anyhow!("Collinear corner"))?;

        match kind {
            CornerReliefKind::Fillet => {
                let t = radius_mm / (theta * 0.5).tan();
                ensure!(
                    t <= len_in.min(len_out) + 1e-10,
                    "Fillet radius {radius_mm:.3} mm is too large for edge at vertex {i}"
                );
                let dist_center = radius_mm / (theta * 0.5).sin();
                let center = [
                    v[0] + bisector[0] * dist_center,
                    v[1] + bisector[1] * dist_center,
                ];
                let p_start = [v[0] + d_in[0] * t, v[1] + d_in[1] * t];
                let p_end = [v[0] + d_out[0] * t, v[1] + d_out[1] * t];
                let sweep = choose_sweep_by_midpoint(center, radius_mm, p_start, p_end, |mid| {
                    // Fillet bulges toward corner vertex v
                    let vm = [mid[0] - center[0], mid[1] - center[1]];
                    let vv = [v[0] - center[0], v[1] - center[1]];
                    vm[0] * vv[0] + vm[1] * vv[1]
                });
                let a0 = (p_start[1] - center[1]).atan2(p_start[0] - center[0]);
                trim_start[i] = t;
                trim_end[i] = t;
                relief_arc[i] = Some((center, a0, sweep, p_start, p_end));
            }
            CornerReliefKind::DogBone => {
                let t = 2.0 * radius_mm * (theta * 0.5).cos();
                ensure!(
                    t <= len_in.min(len_out) + 1e-10,
                    "Dog-bone radius {radius_mm:.3} mm is too large for edge at vertex {i}"
                );
                let center = [
                    v[0] + bisector[0] * radius_mm,
                    v[1] + bisector[1] * radius_mm,
                ];
                let p_start = [v[0] + d_in[0] * t, v[1] + d_in[1] * t];
                let p_end = [v[0] + d_out[0] * t, v[1] + d_out[1] * t];
                let sweep = choose_sweep_by_midpoint(center, radius_mm, p_start, p_end, |mid| {
                    // Relief arc passes directly through sharp corner vertex v
                    -distance(mid, v)
                });
                let a0 = (p_start[1] - center[1]).atan2(p_start[0] - center[0]);
                trim_start[i] = t;
                trim_end[i] = t;
                relief_arc[i] = Some((center, a0, sweep, p_start, p_end));
            }
            CornerReliefKind::TBone => {
                // Relieve along the longer adjacent edge so the perpendicular edge stays flush
                let along_in = len_in >= len_out;
                let (d_edge, len_edge, d_other) = if along_in {
                    (d_in, len_in, d_out)
                } else {
                    (d_out, len_out, d_in)
                };
                let t = 2.0 * radius_mm;
                ensure!(
                    t <= len_edge + 1e-10,
                    "T-bone radius {radius_mm:.3} mm is too large for edge at vertex {i}"
                );
                let center = [v[0] + d_edge[0] * radius_mm, v[1] + d_edge[1] * radius_mm];
                let (p_start, p_end, ts, te) = if along_in {
                    ([v[0] + d_edge[0] * t, v[1] + d_edge[1] * t], v, t, 0.0)
                } else {
                    (v, [v[0] + d_edge[0] * t, v[1] + d_edge[1] * t], 0.0, t)
                };
                let sweep = choose_sweep_by_midpoint(center, radius_mm, p_start, p_end, |mid| {
                    // Bulge outward away from the perpendicular edge
                    let vm = [mid[0] - center[0], mid[1] - center[1]];
                    -(vm[0] * d_other[0] + vm[1] * d_other[1])
                });
                let a0 = (p_start[1] - center[1]).atan2(p_start[0] - center[0]);
                trim_start[i] = ts;
                trim_end[i] = te;
                relief_arc[i] = Some((center, a0, sweep, p_start, p_end));
            }
        }
    }

    // Ensure adjacent trims along each edge never overlap
    for i in 0..n {
        let j = (i + 1) % n;
        let len = distance(clean[i], clean[j]);
        ensure!(
            len > 1e-12 && trim_end[i] + trim_start[j] <= len + 1e-10,
            "Adjacent corner reliefs overlap on edge {i}"
        );
    }

    let mut path = Path2 {
        start: [0.0, 0.0],
        segments: Vec::new(),
        closed: true,
    };
    let mut started = false;
    let mut first_pt = [0.0, 0.0];

    for i in 0..n {
        if let Some((center, a0, sweep, p_start, p_end)) = relief_arc[i] {
            if !started {
                first_pt = p_start;
                path.start = first_pt;
                started = true;
            } else if distance(path.end(), p_start) > 1e-10 {
                path.segments.push(super::Curve2::Line { end: p_start });
            }
            path.segments.push(super::Curve2::Arc {
                center,
                radii: [radius_mm, radius_mm],
                rotation: 0.0,
                start: a0,
                sweep,
            });
            let _ = p_end;
        } else {
            let v = clean[i];
            if !started {
                first_pt = v;
                path.start = first_pt;
                started = true;
            } else if distance(path.end(), v) > 1e-10 {
                path.segments.push(super::Curve2::Line { end: v });
            }
        }
    }
    if started && distance(path.end(), first_pt) > 1e-9 {
        path.segments.push(super::Curve2::Line { end: first_pt });
    }
    // Non-adjacent reliefs can still cross on a narrow or concave shape.
    super::Region2::new(vec![path.flatten(0.01, Affine2::default())?], 0.01)?;
    Ok(path)
}

/// Create `cols * rows - 1` translated copies of `entity` in a rectangular grid.
pub fn array_rectangular(
    entity: &VectorEntity,
    cols: usize,
    rows: usize,
    dx_mm: f64,
    dy_mm: f64,
) -> Result<Vec<VectorEntity>> {
    ensure!(
        cols >= 1 && rows >= 1,
        "Array needs at least 1 row and 1 column"
    );
    let total = cols
        .checked_mul(rows)
        .ok_or_else(|| anyhow::anyhow!("Array count overflow"))?;
    ensure!(total <= 2_000, "Array cannot exceed 2000 copies");
    ensure!(
        dx_mm.is_finite() && dy_mm.is_finite() && dx_mm.abs() <= 1e7 && dy_mm.abs() <= 1e7,
        "Array spacing must be finite"
    );

    ensure!(
        (cols == 1 || dx_mm != 0.) && (rows == 1 || dy_mm != 0.),
        "Zero spacing would duplicate the same geometry"
    );
    let mut copies = Vec::with_capacity(total.saturating_sub(1));
    for r in 0..rows {
        for c in 0..cols {
            if r == 0 && c == 0 {
                continue;
            }
            let shift = Affine2::translate(c as f64 * dx_mm, r as f64 * dy_mm);
            let mut copy = entity.clone();
            copy.id = crate::job::new_entity_id();
            copy.name = format!("{} [{c},{r}]", entity.name);
            copy.transform = entity.transform.then(shift);
            copy.revision = 0;
            copies.push(copy);
        }
    }
    Ok(copies)
}

/// Create `count - 1` copies of `entity` arranged in a circular pattern around
/// `center` spanning `total_angle_deg`.
pub fn array_circular(
    entity: &VectorEntity,
    count: usize,
    center: Point2,
    total_angle_deg: f64,
    rotate_copies: bool,
) -> Result<Vec<VectorEntity>> {
    array_circular_group(&[entity], count, center, total_angle_deg, rotate_copies)
}

/// Keep the selection together. Without rotation, move all members by the
/// same vector so extra control nodes cannot shift the center of the pattern.
pub fn array_circular_group(
    entities: &[&VectorEntity],
    count: usize,
    center: Point2,
    total_angle_deg: f64,
    rotate_copies: bool,
) -> Result<Vec<VectorEntity>> {
    ensure!(!entities.is_empty(), "Cannot array an empty selection");
    ensure!(
        count >= 2 && count <= 2_000,
        "Circular array count must be in 2..=2000"
    );
    ensure!(
        center.iter().all(|v| v.is_finite() && v.abs() <= 1e7)
            && total_angle_deg.is_finite()
            && total_angle_deg.abs() > 0.
            && total_angle_deg.abs() <= 360.0,
        "Circular array center and angle must be valid"
    );

    let step_deg = if (total_angle_deg.abs() - 360.0).abs() < 1e-9 {
        total_angle_deg / count as f64
    } else {
        total_angle_deg / (count - 1) as f64
    };

    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for entity in entities {
        let (lo, hi) = entity_bounds(entity, 0.001)?;
        for k in 0..2 {
            low[k] = low[k].min(lo[k]);
            high[k] = high[k].max(hi[k]);
        }
    }
    let centroid = [(low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5];
    let rel = [centroid[0] - center[0], centroid[1] - center[1]];

    ensure!(
        rotate_copies || rel[0].hypot(rel[1]) > 1e-12,
        "Array center coincides with selection center"
    );
    let mut copies = Vec::with_capacity((count - 1) * entities.len());
    for idx in 1..count {
        let angle = idx as f64 * step_deg;
        let xform = if rotate_copies {
            Affine2::translate(-center[0], -center[1])
                .then(Affine2::rotate(angle))
                .then(Affine2::translate(center[0], center[1]))
        } else {
            let (s, c) = angle.to_radians().sin_cos();
            let target = [
                center[0] + rel[0] * c - rel[1] * s,
                center[1] + rel[0] * s + rel[1] * c,
            ];
            Affine2::translate(target[0] - centroid[0], target[1] - centroid[1])
        };
        for &entity in entities {
            let mut copy = entity.clone();
            copy.id = crate::job::new_entity_id();
            copy.name = format!("{} (#{})", entity.name, idx + 1);
            copy.transform = entity.transform.then(xform);
            copy.revision = 0;
            copies.push(copy);
        }
    }
    Ok(copies)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignMode {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistributeAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorAxis {
    HorizontalX,
    VerticalY,
}

/// Axis-aligned bounding box of a transformed [`VectorEntity`].
pub fn entity_bounds(entity: &VectorEntity, tolerance_mm: f64) -> Result<(Point2, Point2)> {
    ensure!(!entity.paths.is_empty(), "Entity has no paths");
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for path in &entity.paths {
        for pt in path.flatten(tolerance_mm, entity.transform)? {
            low[0] = low[0].min(pt[0]);
            low[1] = low[1].min(pt[1]);
            high[0] = high[0].max(pt[0]);
            high[1] = high[1].max(pt[1]);
        }
    }
    ensure!(
        low.iter().all(|v| v.is_finite()) && high.iter().all(|v| v.is_finite()),
        "Entity bounding box is empty or non-finite"
    );
    Ok((low, high))
}

/// Align two or more entities against their combined bounding box.
pub fn align_entities(
    entities: &mut [&mut VectorEntity],
    mode: AlignMode,
    tolerance_mm: f64,
) -> Result<()> {
    ensure!(
        entities.len() >= 2,
        "Align requires at least 2 selected entities"
    );
    let mut boxes = Vec::with_capacity(entities.len());
    let mut g_low = [f64::INFINITY; 2];
    let mut g_high = [f64::NEG_INFINITY; 2];
    for e in entities.iter() {
        let (lo, hi) = entity_bounds(e, tolerance_mm)?;
        g_low[0] = g_low[0].min(lo[0]);
        g_low[1] = g_low[1].min(lo[1]);
        g_high[0] = g_high[0].max(hi[0]);
        g_high[1] = g_high[1].max(hi[1]);
        boxes.push((lo, hi));
    }

    for (e, (lo, hi)) in entities.iter_mut().zip(boxes) {
        let (dx, dy) = match mode {
            AlignMode::Left => (g_low[0] - lo[0], 0.0),
            AlignMode::CenterX => (0.5 * (g_low[0] + g_high[0]) - 0.5 * (lo[0] + hi[0]), 0.0),
            AlignMode::Right => (g_high[0] - hi[0], 0.0),
            AlignMode::Bottom => (0.0, g_low[1] - lo[1]),
            AlignMode::CenterY => (0.0, 0.5 * (g_low[1] + g_high[1]) - 0.5 * (lo[1] + hi[1])),
            AlignMode::Top => (0.0, g_high[1] - hi[1]),
        };
        if dx.abs() > 1e-12 || dy.abs() > 1e-12 {
            e.transform = e.transform.then(Affine2::translate(dx, dy));
            e.revision = e.revision.wrapping_add(1);
        }
    }
    Ok(())
}

/// Evenly space three or more entities by center along the requested axis,
/// preserving outer endpoints.
pub fn distribute_entities(
    entities: &mut [&mut VectorEntity],
    axis: DistributeAxis,
    tolerance_mm: f64,
) -> Result<()> {
    ensure!(
        entities.len() >= 3,
        "Distribute requires at least 3 selected entities"
    );
    let mut indexed: Vec<(usize, f64)> = Vec::with_capacity(entities.len());
    for (idx, e) in entities.iter().enumerate() {
        let (lo, hi) = entity_bounds(e, tolerance_mm)?;
        let c = match axis {
            DistributeAxis::Horizontal => 0.5 * (lo[0] + hi[0]),
            DistributeAxis::Vertical => 0.5 * (lo[1] + hi[1]),
        };
        indexed.push((idx, c));
    }
    indexed.sort_by(|a, b| a.1.total_cmp(&b.1));
    let first = indexed.first().unwrap().1;
    let last = indexed.last().unwrap().1;
    let span = last - first;
    let count = indexed.len() - 1;
    for (slot, &(idx, cur)) in indexed.iter().enumerate() {
        let target = first + span * (slot as f64 / count as f64);
        let delta = target - cur;
        if delta.abs() > 1e-12 {
            let xform = match axis {
                DistributeAxis::Horizontal => Affine2::translate(delta, 0.0),
                DistributeAxis::Vertical => Affine2::translate(0.0, delta),
            };
            entities[idx].transform = entities[idx].transform.then(xform);
            entities[idx].revision = entities[idx].revision.wrapping_add(1);
        }
    }
    Ok(())
}

/// Mirror a [`VectorEntity`] across a vertical line `X = pivot` (`HorizontalX`)
/// or horizontal line `Y = pivot` (`VerticalY`). When `pivot` is `None`, mirrors
/// across the entity's own bounding-box center.
pub fn mirror_entity(
    entity: &mut VectorEntity,
    axis: MirrorAxis,
    pivot: Option<f64>,
    tolerance_mm: f64,
) -> Result<()> {
    let (lo, hi) = entity_bounds(entity, tolerance_mm)?;
    let xform = match axis {
        MirrorAxis::HorizontalX => {
            let p = pivot.unwrap_or_else(|| 0.5 * (lo[0] + hi[0]));
            ensure!(p.is_finite(), "Mirror pivot must be finite");
            Affine2::translate(-p, 0.0)
                .then(Affine2::scale(-1.0, 1.0))
                .then(Affine2::translate(p, 0.0))
        }
        MirrorAxis::VerticalY => {
            let p = pivot.unwrap_or_else(|| 0.5 * (lo[1] + hi[1]));
            ensure!(p.is_finite(), "Mirror pivot must be finite");
            Affine2::translate(0.0, -p)
                .then(Affine2::scale(1.0, -1.0))
                .then(Affine2::translate(0.0, p))
        }
    };
    entity.transform = entity.transform.then(xform);
    entity.revision = entity.revision.wrapping_add(1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{Curve2, VectorDocument};

    #[test]
    fn fillet_replaces_square_corners_with_tangent_arcs() {
        let rect = Path2::rectangle(0.0, 0.0, 20.0, 10.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let filleted =
            apply_polygon_corner_relief(&rect, 2.0, CornerReliefKind::Fillet, None).unwrap();
        let arcs: Vec<_> = filleted
            .segments
            .iter()
            .filter_map(|s| match s {
                Curve2::Arc { radii, sweep, .. } => Some((*radii, *sweep)),
                _ => None,
            })
            .collect();
        assert_eq!(arcs.len(), 4);
        for (radii, sweep) in arcs {
            assert_eq!(radii, [2.0, 2.0]);
            assert!((sweep.abs() - PI * 0.5).abs() < 1e-6);
        }
        let pts = filleted.flatten(0.005, Affine2::default()).unwrap();
        // Sharp outer corner (0,0) was trimmed inward; points stay inside [0, 20] x [0, 10]
        for p in &pts {
            assert!(p[0] >= -1e-6 && p[0] <= 20.0 + 1e-6);
            assert!(p[1] >= -1e-6 && p[1] <= 10.0 + 1e-6);
        }
    }

    #[test]
    fn dogbone_and_tbone_arcs_pass_through_sharp_corners_with_exact_radius() {
        let rect = Path2::rectangle(0.0, 0.0, 30.0, 20.0)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();

        let dog = apply_polygon_corner_relief(&rect, 1.5, CornerReliefKind::DogBone, None).unwrap();
        let dog_pts = dog.flatten(0.002, Affine2::default()).unwrap();
        for corner in &rect {
            let min_d = dog_pts
                .iter()
                .zip(dog_pts.iter().cycle().skip(1))
                .take(dog_pts.len())
                .map(|(a, b)| super::super::segment_distance(*corner, *a, *b))
                .fold(f64::INFINITY, f64::min);
            assert!(
                min_d < 0.003,
                "dog-bone arc missed corner {corner:?}: min_d={min_d}"
            );
        }
        // Outward relief around (0,0) extends past both X=0 and Y=0 walls
        assert!(dog_pts.iter().any(|p| p[0] < -0.4));
        assert!(dog_pts.iter().any(|p| p[1] < -0.4));

        // T-bone on corner 0 = (0, 0) relieves along the longer edge (X=30 vs Y=20)
        // so X=0 edge remains flush while Y<0 receives the semicircular relief
        let tbone =
            apply_polygon_corner_relief(&rect, 1.5, CornerReliefKind::TBone, Some(&[0])).unwrap();
        let t_pts = tbone.flatten(0.002, Affine2::default()).unwrap();
        assert!(t_pts.iter().any(|p| p[1] < -1.4 && p[1] > -1.55));
        assert!(t_pts.iter().all(|p| p[0] >= -1e-6));
    }

    #[test]
    fn trims_can_meet_exactly_but_may_not_overlap() {
        let square = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
        let round =
            |r, corners| apply_polygon_corner_relief(&square, r, CornerReliefKind::Fillet, corners);
        let circle = round(5., None).unwrap();
        assert_eq!(circle.segments.len(), 4);
        for p in circle.flatten(0.001, Affine2::default()).unwrap() {
            assert!((distance(p, [5., 5.]) - 5.).abs() < 1e-10);
        }
        assert!(round(5.001, None).is_err());
        assert!(round(8., Some(&[2])).is_ok());
        assert!(round(8., Some(&[2, 3])).is_err());
        assert!(round(2., Some(&[4])).is_err());
    }

    #[test]
    fn circular_pattern_preserves_group_spacing_without_rotating_copies() {
        let mut doc = VectorDocument::default();
        doc.add(
            "left",
            vec![Path2::polyline(
                vec![[7., -1.], [7.25, -1.], [9., -1.], [9., 1.], [7., 1.]],
                true,
            )
            .unwrap()],
        );
        doc.add("right", vec![Path2::rectangle(11., -1., 2., 2.).unwrap()]);
        let pair = [&doc.entities[0], &doc.entities[1]];
        let copies = array_circular_group(&pair, 3, [0., 0.], -180., false).unwrap();
        assert_eq!(copies.len(), 4);
        for (c, expected) in copies
            .iter()
            .zip([[-3., -11.], [1., -11.], [-13., -1.], [-9., -1.]])
        {
            assert!(distance(entity_bounds(c, 0.001).unwrap().0, expected) < 1e-10);
        }
        assert!(array_circular_group(&pair, 2, [10., 0.], 90., false).is_err());
        assert!(array_circular_group(&pair, 2, [0., 0.], 0., true).is_err());
        assert!(array_rectangular(pair[0], 2, 1, 0., 2.).is_err());
    }

    #[test]
    fn rectangular_and_circular_arrays_produce_exact_copies() {
        let mut doc = VectorDocument::default();
        let id = doc.add("hole", vec![Path2::rectangle(9.0, -1.0, 2.0, 2.0).unwrap()]);
        let entity = &doc.entities[0];

        let rect_copies = array_rectangular(entity, 3, 2, 10.0, 5.0).unwrap();
        assert_eq!(rect_copies.len(), 5);
        let p_last = rect_copies.last().unwrap().paths[0]
            .flatten(0.01, rect_copies.last().unwrap().transform)
            .unwrap();
        // Last copy is col=2 (+20), row=1 (+5) => x in [29,31], y in [4,6]
        assert!((p_last[0][0] - 29.0).abs() < 1e-6 && (p_last[0][1] - 4.0).abs() < 1e-6);

        let circ_copies = array_circular(entity, 4, [0.0, 0.0], 360.0, true).unwrap();
        assert_eq!(circ_copies.len(), 3);
        let p_90 = circ_copies[0].paths[0]
            .flatten(0.01, circ_copies[0].transform)
            .unwrap();
        // Original centroid (10, 0) rotated 90 deg around (0,0) lands at (0, 10)
        let cx: f64 = p_90.iter().map(|p| p[0]).sum::<f64>() / p_90.len() as f64;
        let cy: f64 = p_90.iter().map(|p| p[1]).sum::<f64>() / p_90.len() as f64;
        assert!(cx.abs() < 1e-4 && (cy - 10.0).abs() < 1e-4, "({cx}, {cy})");
        let _ = id;
    }

    #[test]
    fn align_distribute_and_mirror_update_entity_bounds_accurately() {
        let mut doc = VectorDocument::default();
        doc.add("a", vec![Path2::rectangle(0.0, 0.0, 4.0, 4.0).unwrap()]);
        doc.add("b", vec![Path2::rectangle(2.0, 10.0, 4.0, 4.0).unwrap()]);
        doc.add("c", vec![Path2::rectangle(20.0, 4.0, 4.0, 4.0).unwrap()]);

        let (r0, rest) = doc.entities.split_at_mut(1);
        let (r1, r2) = rest.split_at_mut(1);
        align_entities(
            &mut [&mut r0[0], &mut r1[0], &mut r2[0]],
            AlignMode::Bottom,
            0.01,
        )
        .unwrap();
        for e in &doc.entities {
            let (lo, _) = entity_bounds(e, 0.01).unwrap();
            assert!(lo[1].abs() < 1e-6);
        }

        let (r0, rest) = doc.entities.split_at_mut(1);
        let (r1, r2) = rest.split_at_mut(1);
        distribute_entities(
            &mut [&mut r0[0], &mut r1[0], &mut r2[0]],
            DistributeAxis::Horizontal,
            0.01,
        )
        .unwrap();
        let (lo_b, hi_b) = entity_bounds(&doc.entities[1], 0.01).unwrap();
        // Outer centers are at 2 and 22, so middle center moves to 12 ([10, 14])
        assert!((0.5 * (lo_b[0] + hi_b[0]) - 12.0).abs() < 1e-6);

        mirror_entity(
            &mut doc.entities[0],
            MirrorAxis::HorizontalX,
            Some(10.0),
            0.01,
        )
        .unwrap();
        let (lo_a, hi_a) = entity_bounds(&doc.entities[0], 0.01).unwrap();
        // Original [0, 4] mirrored across X=10 lands at [16, 20]
        assert!((lo_a[0] - 16.0).abs() < 1e-6 && (hi_a[0] - 20.0).abs() < 1e-6);
    }
}
