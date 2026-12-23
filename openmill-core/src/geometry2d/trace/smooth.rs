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

// On an alternating horizontal/vertical staircase the two sets of
// vertices meet exactly on its centre line. Keep long, square corners,
// tiny islands and contact points fixed.
fn relax(ring: &[Point2], fixed: &BTreeSet<usize>, pitch: f64, budget: f64) -> Vec<Point2> {
    let n = ring.len();
    let mut out = ring.to_vec();
    if n <= 4 {
        return out;
    }
    for (i, &p) in ring.iter().enumerate() {
        let a = ring[(i + n - 1) % n];
        let b = ring[(i + 1) % n];
        let da = distance(a, p);
        let db = distance(b, p);
        if fixed.contains(&i) || da.min(db) > pitch * 1.001 {
            continue;
        }
        let d = (pitch * 0.25).min(budget / std::f64::consts::SQRT_2);
        let u = lerp(p, a, d / da);
        let v = lerp(p, b, d / db);
        out[i] = [u[0] + v[0] - p[0], u[1] + v[1] - p[1]];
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

pub(super) fn fit(raw: &Region2, pitch: f64, budget: f64) -> Result<(Vec<Path2>, Region2)> {
    let mut base = raw.clone();
    let filtered = raw
        .rings
        .iter()
        .zip(contact_vertices(raw))
        .map(|(r, f)| relax(r, &f, pitch, budget * 0.36))
        .collect();
    if let Ok(candidate) = Region2::new(filtered, raw.tolerance_mm) {
        if compatible(raw, &candidate) {
            base = candidate;
        }
    }
    let simple = simplify_region(&base, budget * 0.40)?.region;
    let paths = simple
        .rings
        .iter()
        .zip(contact_vertices(&simple))
        .map(|(r, f)| rounded(r, &f, budget * 0.24))
        .collect::<Result<Vec<_>>>()?;
    let rings = paths
        .iter()
        .map(|p| p.flatten(raw.tolerance_mm, Affine2::default()))
        .collect::<Result<_>>()?;
    let region = Region2::new(rings, raw.tolerance_mm)?;
    ensure!(
        compatible(raw, &region),
        "Curve fitting changed contour topology"
    );
    Ok((paths, region))
}
