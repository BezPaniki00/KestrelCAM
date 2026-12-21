//! Bilinear deformation of a common drawing-space bounding box.
use super::{cross, distance, lerp, sub, Affine2, Path2, Point2, VectorEntity};
use anyhow::{ensure, Result};

/// Offsets in mm, starting at bottom left and going counter-clockwise.
/// Returns one independent set of paths per object, preserving fill groups.
/// The source is never edited. Affine maps preserve the original curves.
pub fn deform_selection(
    entities: &[&VectorEntity],
    offsets: [Point2; 4],
    tolerance: f64,
) -> Result<Vec<Vec<Path2>>> {
    ensure!(
        tolerance.is_finite() && tolerance >= 1e-7 && !entities.is_empty(),
        "Choose contours and a positive tolerance"
    );
    ensure!(
        offsets
            .iter()
            .flatten()
            .all(|v| v.is_finite() && v.abs() <= 1e7),
        "Invalid corner displacement"
    );
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut count = 0;
    for entity in entities {
        for path in &entity.paths {
            let points = path.flatten(tolerance, entity.transform)?;
            count += points.len();
            ensure!(count <= 100_000, "Envelope exceeds 100000 vertices");
            for p in points {
                for k in 0..2 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
    }
    let [w, h] = sub(hi, lo);
    ensure!(
        w.is_finite() && h.is_finite() && w > tolerance && h > tolerance,
        "The selection needs both width and height"
    );
    let [bl, br, tr, tl] = offsets;
    let mixed = sub(sub(tr, tl), sub(br, bl));
    let norm = distance(mixed, [0.; 2]);
    let dx = |v: f64| {
        std::array::from_fn(|k| (br[k] - bl[k] + v * mixed[k]) / w + if k == 0 { 1. } else { 0. })
    };
    let dy = |u: f64| {
        std::array::from_fn(|k| (tl[k] - bl[k] + u * mixed[k]) / h + if k == 1 { 1. } else { 0. })
    };
    // det J is affine in (u,v). Test its extrema over the box plus the
    // flattening margin, including corners just outside the sampled box.
    let mut gain = 1_f64;
    for u in [-tolerance / w, 1. + tolerance / w] {
        for v in [-tolerance / h, 1. + tolerance / h] {
            let (a, b) = (dx(v), dy(u));
            ensure!(
                cross(a, b) > 1e-12,
                "Envelope folds, reverses or collapses a contour"
            );
            gain = gain.max(distance(a, [0.; 2]).hypot(distance(b, [0.; 2])));
        }
    }
    let warp = |p: Point2| {
        let u = (p[0] - lo[0]) / w;
        let v = (p[1] - lo[1]) / h;
        let d = lerp(lerp(bl, br, u), lerp(tl, tr, u), v);
        [p[0] + d[0], p[1] + d[1]]
    };
    let x = dx(0.);
    let y = dy(0.);
    let [tx, ty] = warp([0.; 2]);
    let affine = Affine2([x[0], x[1], y[0], y[1], tx, ty]);
    let mut remaining = 100_000;
    let mut groups = Vec::new();
    for entity in entities {
        let mut group = Vec::new();
        for path in &entity.paths {
            let result = if norm == 0. {
                path.transformed(entity.transform.then(affine))?
            } else {
                // Half the error allowance goes to curve flattening. A mapped
                // chord is quadratic; its greatest deviation from the linear
                // interpolant is |mixed|*|du*dv|/4 at its midpoint. Splitting
                // into n equal steps divides this error by n².
                let source = path.flatten(tolerance / (2. * gain), entity.transform)?;
                let mut out = vec![];
                for i in 0..source.len() - 1 + usize::from(path.closed) {
                    let a = source[i];
                    let b = source[(i + 1) % source.len()];
                    let error = norm * ((b[0] - a[0]) / w * (b[1] - a[1]) / h).abs() / 4.;
                    let n = (2. * error / tolerance).sqrt().ceil().max(1.) as usize;
                    ensure!(
                        n <= remaining - out.len(),
                        "Envelope exceeds 100000 vertices"
                    );
                    out.extend((0..n).map(|k| warp(lerp(a, b, k as f64 / n as f64))));
                }
                if !path.closed {
                    out.push(warp(entity.transform.apply(path.end())));
                }
                Path2::polyline(out, path.closed)?
            };
            let check = result.flatten(tolerance, Affine2::default())?;
            ensure!(
                check.len() <= remaining && check.iter().flatten().all(|v| v.abs() <= 1e8),
                "Deformed drawing exceeds coordinate or vertex limit"
            );
            remaining -= check.len();
            group.push(result);
        }
        groups.push(group);
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{segment_distance, Curve2, VectorDocument};
    #[test]
    fn curved_diagonal_uses_shared_frame_and_respects_chord_error() {
        let mut doc = VectorDocument::default();
        doc.add("frame", vec![Path2::rectangle(0., 0., 10., 10.).unwrap()]);
        doc.add(
            "diagonal",
            vec![Path2::polyline(vec![[0., 0.], [5., 5.]], false).unwrap()],
        );
        doc.entities[1].transform = Affine2::translate(2., 2.);
        let source = doc.entities[1].paths.clone();
        let selection = doc.entities.iter().collect::<Vec<_>>();
        let tol = 0.005;
        let groups =
            deform_selection(&selection, [[0.; 2], [0.; 2], [6., 0.], [0.; 2]], tol).unwrap();
        assert_eq!(doc.entities[1].paths, source);
        assert!(groups[0][0].closed && !groups[1][0].closed);
        let points = groups[1][0].flatten(tol, Affine2::default()).unwrap();
        assert!(points.len() > 2);
        for i in 0..=1000 {
            let x = 2. + 5. * i as f64 / 1000.;
            let p = [x + 0.06 * x * x, x];
            assert!(points
                .windows(2)
                .any(|s| segment_distance(p, s[0], s[1]) <= tol));
        }
    }
    #[test]
    fn affine_keeps_arcs_and_folded_quad_fails() {
        let mut doc = VectorDocument::default();
        doc.add("oval", vec![Path2::ellipse([3., 2.], [3., 2.])]);
        let selection = [&doc.entities[0]];
        let group =
            deform_selection(&selection, [[0.; 2], [0.; 2], [1., 0.], [1., 0.]], 0.01).unwrap();
        assert!(matches!(group[0][0].segments[0], Curve2::Arc { .. }));
        assert!(
            deform_selection(&selection, [[0.; 2], [0.; 2], [-7., 0.], [0.; 2]], 0.01).is_err()
        );
    }
}
