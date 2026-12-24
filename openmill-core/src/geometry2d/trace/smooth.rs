//! Smooth stair steps before fitting editable quadratic joins.
//! The displacement budget is shared between filtering, simplification
//! and curve fitting. A rejected candidate never replaces a valid trace.
use super::{simplify_region, Affine2, Path2, Region2};
use crate::geometry2d::{distance, lerp, simplify::contact_vertices, Curve2, Point2};
use anyhow::{ensure, Result};
use std::collections::BTreeSet;

fn compatible(a: &Region2, b: &Region2) -> bool {
    a.rings.len() == b.rings.len()
        && a.nesting_signature() == b.nesting_signature()
        && contact_vertices(a)
            .iter()
            .zip(contact_vertices(b))
            .all(|(x, y)| x.len() == y.len())
}

// Smooth only staircase vertices. Use chord-length weights so a one-pixel
// rise between long runs can settle without shortening either long run.
fn relax(ring: &[Point2], fixed: &BTreeSet<usize>, pitch: f64, budget: f64) -> Vec<Point2> {
    let n = ring.len();
    let mut out = ring.to_vec();
    if n <= 4 {
        return out;
    }
    let mut next = out.clone();
    let limit = budget.min(0.58 * pitch);
    for _ in 0..4 {
        for (i, &p) in ring.iter().enumerate() {
            let prev = (i + n - 1) % n;
            let after = (i + 1) % n;
            if fixed.contains(&i)
                || distance(ring[prev], p).min(distance(ring[after], p)) > pitch * 1.001
            {
                continue;
            }
            let a = out[prev];
            let b = out[after];
            let da = distance(a, out[i]);
            let db = distance(b, out[i]);
            if da + db <= 1e-12 {
                return ring.to_vec();
            }
            let target = lerp(out[i], lerp(a, b, da / (da + db)), 0.5);
            // Bound total displacement from the raw grid, not the last pass.
            let d = distance(p, target);
            next[i] = if d > limit {
                lerp(p, target, limit / d)
            } else {
                target
            };
        }
        std::mem::swap(&mut out, &mut next);
    }
    out
}

fn rounded(ring: &[Point2], fixed: &BTreeSet<usize>, budget: f64) -> Result<Path2> {
    let n = ring.len();
    if n < 6 {
        return Path2::polyline(ring.to_vec(), true);
    }
    let mut joins = Vec::with_capacity(n);
    for (i, &p) in ring.iter().enumerate() {
        let a = ring[(i + n - 1) % n];
        let b = ring[(i + 1) % n];
        let da = distance(a, p);
        let db = distance(p, b);
        let cosine = ((p[0] - a[0]) * (b[0] - p[0]) + (p[1] - a[1]) * (b[1] - p[1])) / (da * db);
        if fixed.contains(&i) || cosine < 0.55 {
            joins.push((p, p));
            continue;
        }
        // At t=1/2 the curve differs from the original corner by
        // |entry + exit - 2p|/4. The same bound holds on either half.
        let mut entry = lerp(p, a, 0.5);
        let mut exit = lerp(p, b, 0.5);
        let error = distance(p, lerp(entry, exit, 0.5)) * 0.5;
        if error > budget {
            entry = lerp(p, entry, budget / error);
            exit = lerp(p, exit, budget / error);
        }
        joins.push((entry, exit));
    }
    let start = joins[n - 1].1;
    let mut segments = Vec::new();
    let mut prev = start;
    for (&control, (entry, end)) in ring.iter().zip(joins) {
        if distance(prev, entry) > 1e-10 {
            segments.push(Curve2::Line { end: entry });
        }
        if entry != end {
            segments.push(Curve2::Quadratic { control, end });
        }
        prev = end;
    }
    if matches!(segments.last(), Some(Curve2::Line {end}) if *end == start) {
        segments.pop();
    }
    Ok(Path2 {
        start,
        segments,
        closed: true,
    })
}

// Bound radial displacement over a whole raster edge, including the middle
// of long horizontal/vertical runs. Subdivide only inconclusive intervals.
fn within_ellipse(a: Point2, b: Point2, radii: Point2, limit: f64) -> bool {
    let bounds = |x: f64, y: f64| {
        let lo = if x * y <= 0. {
            0.
        } else {
            x.abs().min(y.abs())
        };
        (lo, x.abs().max(y.abs()))
    };
    let (xmin, xmax) = bounds(a[0], b[0]);
    let (ymin, ymax) = bounds(a[1], b[1]);
    let lo = (xmin / radii[0]).hypot(ymin / radii[1]);
    let hi = (xmax / radii[0]).hypot(ymax / radii[1]);
    if lo <= 0. {
        return false;
    }
    // The corresponding point on the ellipse is p / norm(p / radii).
    if (1. - lo).max(hi - 1.) * xmax.hypot(ymax) / lo <= limit {
        return true;
    }
    if distance(a, b) <= 0.125 || hi < 0.5 || lo > 1.5 {
        return false;
    }
    let mid = lerp(a, b, 0.5);
    within_ellipse(a, mid, radii, limit) && within_ellipse(mid, b, radii, limit)
}

// The longest edge may be a diameter. Keep it as the implicit closing
// line and require every remaining edge to lie in the same half-annulus.
fn semicircle(points: &[Point2], limit: f64) -> Option<Path2> {
    use crate::geometry2d::{cross, segment_distance, sub};
    let edges = || points.iter().zip(points.iter().cycle().skip(1));
    let (index, (&a, &b)) = edges()
        .enumerate()
        .max_by(|(_, (a, b)), (_, (c, d))| distance(**a, **b).total_cmp(&distance(**c, **d)))?;
    let radius = distance(a, b) * 0.5;
    if radius < 5. {
        return None;
    }
    let center = lerp(a, b, 0.5);
    let direction = sub(b, a);
    let side = cross(direction, sub(points[(index + 2) % points.len()], a)).signum();
    for (i, (&p, &q)) in edges().enumerate() {
        if i != index
            && (side * cross(direction, sub(p, a)) < 0.
                || distance(p, center) > radius + limit
                || segment_distance(center, p, q) < radius - limit)
        {
            return None;
        }
    }
    Some(Path2 {
        start: b,
        segments: vec![Curve2::Arc {
            center,
            radii: [radius; 2],
            rotation: 0.,
            start: direction[1].atan2(direction[0]),
            sweep: side * std::f64::consts::PI,
        }],
        closed: true,
    })
}

// Area moments weight the filled pixel cells uniformly, unlike a fit to
// staircase corners (which are much denser near the diagonals).
fn raster_arc(ring: &[Point2], grid: Affine2, limit: f64) -> Option<Path2> {
    if ring.len() < 16 {
        return None;
    }
    let inverse = grid.inverse().ok()?;
    let points: Vec<_> = ring
        .iter()
        .map(|&p| inverse.apply(p).map(f64::round))
        .collect();
    let limit = limit.min(0.85);
    if let Some(path) = semicircle(&points, limit) {
        return path.transformed(grid).ok();
    }
    let edges = || points.iter().zip(points.iter().cycle().skip(1));
    let mut area2 = 0.;
    let mut first = [0.; 2];
    let mut second = [0.; 2];
    for (a, b) in edges() {
        let w = a[0] * b[1] - a[1] * b[0];
        area2 += w;
        for i in 0..2 {
            first[i] += (a[i] + b[i]) * w;
            second[i] += (a[i] * a[i] + a[i] * b[i] + b[i] * b[i]) * w;
        }
    }
    let center = first.map(|x| x / (3. * area2));
    let radii = [0, 1].map(|i| 2. * (second[i] / (6. * area2) - center[i].powi(2)).sqrt());
    if !radii.iter().all(|r| r.is_finite() && *r >= 4.) {
        return None;
    }
    let local = |p: &Point2| [p[0] - center[0], p[1] - center[1]];
    // A large smoothing setting must not turn a visibly different outline
    // into an ellipse. Keep the centre inside the contour as well.
    if !crate::geometry2d::region::contains_ring(&points, center)
        || !edges().all(|(a, b)| within_ellipse(local(a), local(b), radii, limit))
    {
        return None;
    }
    let path = Path2::ellipse(center, radii).transformed(grid).ok()?;
    Some(if area2 < 0. { path.reversed() } else { path })
}

pub(super) fn fit(
    raw: &Region2,
    grid: Affine2,
    pitch: f64,
    budget: f64,
) -> Result<(Vec<Path2>, Region2)> {
    let mut base = raw.clone();
    let contacts = contact_vertices(raw);
    let filtered = raw
        .rings
        .iter()
        .zip(&contacts)
        .map(|(r, f)| relax(r, f, pitch, budget * 0.55))
        .collect();
    if let Ok(candidate) = Region2::new(filtered, raw.tolerance_mm) {
        if compatible(raw, &candidate) {
            base = candidate;
        }
    }
    let simple = simplify_region(&base, budget * 0.28)?.region;
    let paths = simple
        .rings
        .iter()
        .zip(contact_vertices(&simple))
        .map(|(r, f)| rounded(r, &f, budget * 0.17))
        .collect::<Result<Vec<_>>>()?;
    let mut fitted = None;
    for (i, (ring, fixed)) in raw.rings.iter().zip(contacts).enumerate() {
        if fixed.is_empty() {
            if let Some(arc) = raster_arc(ring, grid, budget / pitch) {
                fitted.get_or_insert_with(|| paths.clone())[i] = arc;
            }
        }
    }
    if let Some(fitted) = fitted {
        if let Ok(region) = validate(raw, &fitted) {
            return Ok((fitted, region));
        }
    }
    let region = validate(raw, &paths)?;
    Ok((paths, region))
}

fn validate(raw: &Region2, paths: &[Path2]) -> Result<Region2> {
    let rings = paths
        .iter()
        .map(|p| p.flatten(raw.tolerance_mm, Affine2::default()))
        .collect::<Result<_>>()?;
    let region = Region2::new(rings, raw.tolerance_mm)?;
    ensure!(
        compatible(raw, &region),
        "Curve fitting changed contour topology"
    );
    Ok(region)
}
