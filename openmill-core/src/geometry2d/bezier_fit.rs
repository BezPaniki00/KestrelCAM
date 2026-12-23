//! Automatic cubic Bézier curve fitting for dense polylines (Etap E6.2 / E8.2).
//!
//! Splits input polylines at sharp corners (`>= corner_angle_deg`) and fits
//! smooth chord-length-parameterized cubic Bézier segments using least-squares
//! tangents (Schneider's algorithm) with recursive splitting at max error until
//! every point stays within `max_error_mm`.

use super::{distance, Affine2, Curve2, Path2, Point2, VectorEntity};
use anyhow::{ensure, Result};

const MAX_FIT_DEPTH: usize = 16;

fn sub(a: Point2, b: Point2) -> Point2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: Point2, b: Point2) -> Point2 {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale(v: Point2, s: f64) -> Point2 {
    [v[0] * s, v[1] * s]
}

fn dot(a: Point2, b: Point2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn norm(v: Point2) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn normalize(v: Point2) -> Point2 {
    let n = norm(v);
    if n > 1e-12 {
        [v[0] / n, v[1] / n]
    } else {
        [0.0, 0.0]
    }
}

fn eval_cubic(p0: Point2, c1: Point2, c2: Point2, p3: Point2, t: f64) -> Point2 {
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    [
        b0 * p0[0] + b1 * c1[0] + b2 * c2[0] + b3 * p3[0],
        b0 * p0[1] + b1 * c1[1] + b2 * c2[1] + b3 * p3[1],
    ]
}

fn chord_lengths(points: &[Point2]) -> Vec<f64> {
    let mut u = Vec::with_capacity(points.len());
    u.push(0.0);
    for pair in points.windows(2) {
        u.push(u.last().unwrap() + distance(pair[0], pair[1]));
    }
    let total = *u.last().unwrap();
    if total > 1e-12 {
        for val in &mut u {
            *val /= total;
        }
    }
    u
}

fn generate_cubic(points: &[Point2], u: &[f64], t_left: Point2, t_right: Point2) -> (Point2, Point2) {
    let n = points.len();
    let p0 = points[0];
    let p3 = points[n - 1];

    let mut c = [[0.0_f64; 2]; 2];
    let mut x = [0.0_f64; 2];

    for (i, &ui) in u.iter().enumerate() {
        let a1 = scale(t_left, 3.0 * ui * (1.0 - ui).powi(2));
        let a2 = scale(t_right, 3.0 * ui * ui * (1.0 - ui));

        c[0][0] += dot(a1, a1);
        c[0][1] += dot(a1, a2);
        c[1][0] += dot(a1, a2);
        c[1][1] += dot(a2, a2);

        let b0 = (1.0 - ui).powi(3);
        let b1 = 3.0 * ui * (1.0 - ui).powi(2);
        let b2 = 3.0 * ui * ui * (1.0 - ui);
        let b3 = ui.powi(3);
        let tmp = sub(
            points[i],
            add(scale(p0, b0 + b1), scale(p3, b2 + b3)),
        );
        x[0] += dot(a1, tmp);
        x[1] += dot(a2, tmp);
    }

    let det_c0_c1 = c[0][0] * c[1][1] - c[1][0] * c[0][1];
    let chord = distance(p0, p3);
    let fallback = chord / 3.0;

    let (alpha_l, alpha_r) = if det_c0_c1.abs() > 1e-12 {
        let a_l = (x[0] * c[1][1] - x[1] * c[0][1]) / det_c0_c1;
        let a_r = (c[0][0] * x[1] - c[1][0] * x[0]) / det_c0_c1;
        if a_l.is_finite() && a_r.is_finite() && a_l > 1e-6 * chord && a_r > 1e-6 * chord {
            (a_l, a_r)
        } else {
            (fallback, fallback)
        }
    } else {
        (fallback, fallback)
    };

    (add(p0, scale(t_left, alpha_l)), add(p3, scale(t_right, alpha_r)))
}

fn max_fit_error(points: &[Point2], u: &[f64], c1: Point2, c2: Point2) -> (f64, usize) {
    let p0 = points[0];
    let p3 = *points.last().unwrap();
    let mut max_err = 0.0;
    let mut split_idx = points.len() / 2;
    for i in 1..points.len().saturating_sub(1) {
        let q = eval_cubic(p0, c1, c2, p3, u[i]);
        let err = distance(points[i], q);
        if err > max_err {
            max_err = err;
            split_idx = i;
        }
    }
    (max_err, split_idx)
}

fn fit_chain_recursive(
    points: &[Point2],
    t_left: Point2,
    t_right: Point2,
    max_error_mm: f64,
    depth: usize,
    out: &mut Vec<Curve2>,
) {
    if points.len() <= 2 {
        if let Some(&end) = points.last() {
            out.push(Curve2::Line { end });
        }
        return;
    }

    let u = chord_lengths(points);
    let (c1, c2) = generate_cubic(points, &u, t_left, t_right);
    let (err, split_idx) = max_fit_error(points, &u, c1, c2);
    let finite = [c1[0], c1[1], c2[0], c2[1]].into_iter().all(f64::is_finite);

    if finite && err <= max_error_mm {
        out.push(Curve2::Cubic {
            control1: c1,
            control2: c2,
            end: *points.last().unwrap(),
        });
        return;
    }

    if depth >= MAX_FIT_DEPTH || split_idx == 0 || split_idx + 1 >= points.len() {
        for &end in &points[1..] {
            out.push(Curve2::Line { end });
        }
        return;
    }

    let t_center = normalize(sub(points[split_idx + 1], points[split_idx - 1]));
    let t_split = if norm(t_center) > 0.5 {
        t_center
    } else {
        normalize(sub(points[split_idx], points[split_idx - 1]))
    };

    fit_chain_recursive(
        &points[..=split_idx],
        t_left,
        scale(t_split, -1.0),
        max_error_mm,
        depth + 1,
        out,
    );
    fit_chain_recursive(
        &points[split_idx..],
        t_split,
        t_right,
        max_error_mm,
        depth + 1,
        out,
    );
}

fn is_corner(prev: Point2, curr: Point2, next: Point2, cos_threshold: f64) -> bool {
    let v1 = normalize(sub(curr, prev));
    let v2 = normalize(sub(next, curr));
    if norm(v1) < 0.5 || norm(v2) < 0.5 {
        return false;
    }
    dot(v1, v2) <= cos_threshold
}

/// Fit compact cubic Bézier segments to a polyline while preserving sharp
/// corners (`>= corner_angle_deg`) and keeping deviation within `max_error_mm`.
pub fn fit_cubic_beziers(
    points: &[Point2],
    closed: bool,
    max_error_mm: f64,
    corner_angle_deg: f64,
) -> Result<Path2> {
    ensure!(
        max_error_mm.is_finite() && max_error_mm > 0.0,
        "Bezier fit tolerance must be finite and positive"
    );
    ensure!(
        corner_angle_deg.is_finite() && (1.0..=179.0).contains(&corner_angle_deg),
        "Corner angle must be in [1, 179] degrees"
    );
    ensure!(
        points.iter().flatten().all(|v| v.is_finite()),
        "Polyline points must be finite"
    );

    let mut clean: Vec<Point2> = Vec::with_capacity(points.len());
    for &p in points {
        if clean.last().is_none_or(|&prev| distance(prev, p) > 1e-9) {
            clean.push(p);
        }
    }
    if closed && clean.len() > 1 && distance(clean[0], *clean.last().unwrap()) <= 1e-9 {
        clean.pop();
    }
    ensure!(
        clean.len() >= 2,
        "Need at least 2 distinct points to fit Bézier curves"
    );

    let cos_threshold = corner_angle_deg.to_radians().cos();
    let mut segments = Vec::new();

    if closed && clean.len() >= 3 {
        let n = clean.len();
        let corners: Vec<usize> = (0..n)
            .filter(|&i| is_corner(clean[(i + n - 1) % n], clean[i], clean[(i + 1) % n], cos_threshold))
            .collect();

        let anchor = corners.first().copied().unwrap_or(0);
        let mut rotated = Vec::with_capacity(n + 1);
        for k in 0..n {
            rotated.push(clean[(anchor + k) % n]);
        }
        rotated.push(clean[anchor]);

        let start = rotated[0];
        let mut breaks: Vec<usize> = corners
            .iter()
            .map(|&c| (c + n - anchor) % n)
            .filter(|&b| b > 0)
            .collect();
        breaks.sort_unstable();
        breaks.push(n);

        let mut chain_start = 0usize;
        for chain_end in breaks {
            let slice = &rotated[chain_start..=chain_end];
            if slice.len() == 2 {
                segments.push(Curve2::Line { end: slice[1] });
            } else if slice.len() > 2 {
                let (t_left, t_right) = if corners.is_empty() {
                    let t = normalize(sub(rotated[1], rotated[n - 1]));
                    (t, scale(t, -1.0))
                } else {
                    (
                        normalize(sub(slice[1], slice[0])),
                        normalize(sub(slice[slice.len() - 2], slice[slice.len() - 1])),
                    )
                };
                fit_chain_recursive(slice, t_left, t_right, max_error_mm, 0, &mut segments);
            }
            chain_start = chain_end;
        }
        return Ok(Path2 {
            start,
            segments,
            closed: true,
        });
    }

    let start = clean[0];
    let mut breaks = Vec::new();
    for i in 1..clean.len().saturating_sub(1) {
        if is_corner(clean[i - 1], clean[i], clean[i + 1], cos_threshold) {
            breaks.push(i);
        }
    }
    breaks.push(clean.len() - 1);

    let mut chain_start = 0usize;
    for chain_end in breaks {
        let slice = &clean[chain_start..=chain_end];
        if slice.len() == 2 {
            segments.push(Curve2::Line { end: slice[1] });
        } else if slice.len() > 2 {
            let t_left = normalize(sub(slice[1], slice[0]));
            let t_right = normalize(sub(slice[slice.len() - 2], slice[slice.len() - 1]));
            fit_chain_recursive(slice, t_left, t_right, max_error_mm, 0, &mut segments);
        }
        chain_start = chain_end;
    }

    Ok(Path2 {
        start,
        segments,
        closed,
    })
}

/// Fit cubic Bézier curves across every path of a [`VectorEntity`], returning
/// a new entity copy preserving `layer_id` and `transform`.
pub fn fit_entity_beziers(
    entity: &VectorEntity,
    max_error_mm: f64,
    corner_angle_deg: f64,
) -> Result<VectorEntity> {
    let flatten_tol = (max_error_mm * 0.25).clamp(1e-5, 0.25);
    let mut fitted_paths = Vec::with_capacity(entity.paths.len());
    for path in &entity.paths {
        let pts = path.flatten(flatten_tol, Affine2::default())?;
        fitted_paths.push(fit_cubic_beziers(&pts, path.closed, max_error_mm, corner_angle_deg)?);
    }
    Ok(VectorEntity {
        id: crate::job::new_entity_id(),
        name: format!("{} (Bezier)", entity.name),
        layer_id: entity.layer_id.clone(),
        paths: fitted_paths,
        transform: entity.transform,
        revision: 0,
        fill_rule: entity.fill_rule,
        source_image_id: None,
        source_trace: None,
        source_text: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_polyline_fits_into_compact_cubics_within_tolerance() {
        let n = 128usize;
        let r = 20.0_f64;
        let pts: Vec<Point2> = (0..n)
            .map(|i| {
                let a = (i as f64 / n as f64) * std::f64::consts::TAU;
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        let path = fit_cubic_beziers(&pts, true, 0.02, 45.0).unwrap();
        assert!(path.closed);
        assert!(
            path.segments.len() <= 16,
            "expected compact cubic fit (128 -> <=16), got {} segments",
            path.segments.len()
        );
        assert!(path
            .segments
            .iter()
            .all(|seg| matches!(seg, Curve2::Cubic { .. })));

        // Verify fitted curve stays within 0.02 mm of ideal R=20 circle everywhere.
        let mut p0 = path.start;
        let mut max_rad_err = 0.0_f64;
        for seg in &path.segments {
            if let Curve2::Cubic {
                control1,
                control2,
                end,
            } = *seg
            {
                for k in 0..=24 {
                    let q = eval_cubic(p0, control1, control2, end, k as f64 / 24.0);
                    let err = (norm(q) - r).abs();
                    max_rad_err = max_rad_err.max(err);
                }
                p0 = end;
            }
        }
        assert!(
            max_rad_err <= 0.025,
            "radial deviation too large: {max_rad_err}"
        );
    }

    #[test]
    fn sharp_square_corners_are_preserved_without_rounding() {
        let pts = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let path = fit_cubic_beziers(&pts, true, 0.05, 45.0).unwrap();
        assert_eq!(path.segments.len(), 4);
        assert!(path
            .segments
            .iter()
            .all(|seg| matches!(seg, Curve2::Line { .. })));
    }

    #[test]
    fn rejects_invalid_tolerance_and_nonfinite_points() {
        let pts = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
        assert!(fit_cubic_beziers(&pts, false, 0.0, 45.0).is_err());
        assert!(fit_cubic_beziers(&pts, false, 0.01, 0.0).is_err());
        assert!(fit_cubic_beziers(&[[0.0, f64::NAN], [1.0, 0.0]], false, 0.01, 45.0).is_err());
    }
}
