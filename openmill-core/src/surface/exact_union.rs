//! Exact positive-area polygon subtraction for proving a triangle is covered
//! by a union of closed triangles. Inputs are finite f64 dyadics, represented
//! exactly as big rationals. Limits return None, never a false coverage proof.
use super::SurfaceTriangle;
use num_rational::BigRational;
use num_traits::{Signed, Zero};

type R = BigRational;
#[derive(Clone, PartialEq, Eq)]
struct Point {
    x: R,
    y: R,
}
type Polygon = Vec<Point>;
const MAX_COVERS: usize = 16;
const MAX_PIECES: usize = 256;
const MAX_VERTICES: usize = 40;
const MAX_WORK: usize = 120_000;
fn p(x: f64, y: f64) -> Point {
    Point {
        x: R::from_float(x).expect("finite coordinate"),
        y: R::from_float(y).expect("finite coordinate"),
    }
}
fn side(a: &Point, b: &Point, p: &Point) -> R {
    (&b.x - &a.x) * (&p.y - &a.y) - (&b.y - &a.y) * (&p.x - &a.x)
}
fn positive_area(poly: &[Point]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut twice = R::zero();
    for i in 0..poly.len() {
        let a = &poly[i];
        let b = &poly[(i + 1) % poly.len()];
        twice += &a.x * &b.y - &a.y * &b.x;
    }
    !twice.is_zero()
}
fn crossing(a: &Point, b: &Point, fa: &R, fb: &R) -> Point {
    let t = fa / (fa - fb);
    Point {
        x: &a.x + (&b.x - &a.x) * &t,
        y: &a.y + (&b.y - &a.y) * &t,
    }
}
/// Clip to one closed half-plane. Boundaries may be in both results; since
/// the union of the finite covering triangles is closed, any uncovered point
/// of a nondegenerate source triangle implies an uncovered positive-area set.
fn clip(
    poly: &[Point],
    a: &Point,
    b: &Point,
    winding: i8,
    inside: bool,
    work: &mut usize,
) -> Option<Polygon> {
    *work = work.checked_add(poly.len())?;
    if *work > MAX_WORK || poly.len() > MAX_VERTICES {
        return None;
    }
    if poly.is_empty() {
        return Some(Vec::new());
    }
    let orient = |point: &Point| {
        let value = side(a, b, point);
        if (winding > 0) == inside {
            value
        } else {
            -value
        }
    };
    let mut out = Vec::with_capacity(poly.len() + 1);
    let mut previous = poly.last().unwrap();
    let mut fprev = orient(previous);
    for current in poly {
        let fcur = orient(current);
        let prev_in = !fprev.is_negative();
        let cur_in = !fcur.is_negative();
        if prev_in != cur_in {
            out.push(crossing(previous, current, &fprev, &fcur));
        }
        if cur_in {
            out.push(current.clone());
        }
        previous = current;
        fprev = fcur;
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    if out.len() > MAX_VERTICES {
        None
    } else {
        Some(out)
    }
}
/// Returns indices of a subset of covers only when the *entire* source XY
/// triangle is covered. All supplied covers must already be proved higher (or
/// equal with a strictly preferred identity) everywhere on the source patch.
pub(super) fn covered_by_union(
    source: &SurfaceTriangle,
    covers: &[SurfaceTriangle],
) -> Option<Vec<usize>> {
    if covers.len() > MAX_COVERS {
        return None;
    }
    covered_footprint(source, covers)
}

/// A footprint can span many tessellated faces. Keep the smaller limit
/// above for recursive visibility checks, and retain the same exact clipping
/// and work limits here. Each source fan is checked independently.
pub(super) fn covered_footprint(
    source: &SurfaceTriangle,
    covers: &[SurfaceTriangle],
) -> Option<Vec<usize>> {
    if covers.is_empty() || covers.len() > 512 {
        return None;
    }
    let mut pieces = vec![source
        .vertices
        .iter()
        .map(|v| p(v.x, v.y))
        .collect::<Polygon>()];
    if !positive_area(&pieces[0]) {
        return None;
    }
    let mut used = Vec::new();
    let mut work = 0;
    for triangle in covers {
        let q: Polygon = triangle.vertices.iter().map(|v| p(v.x, v.y)).collect();
        if !positive_area(&q) {
            continue;
        }
        let winding = if side(&q[0], &q[1], &q[2]).is_positive() {
            1
        } else {
            -1
        };
        let mut next = Vec::new();
        for piece in pieces {
            let mut inner = piece;
            for edge in 0..3 {
                let a = &q[edge];
                let b = &q[(edge + 1) % 3];
                let outside = clip(&inner, a, b, winding, false, &mut work)?;
                if positive_area(&outside) {
                    next.push(outside);
                }
                if next.len() > MAX_PIECES {
                    return None;
                }
                inner = clip(&inner, a, b, winding, true, &mut work)?;
                if !positive_area(&inner) {
                    break;
                }
            }
        }
        used.push(triangle.triangle_index);
        if next.is_empty() {
            return Some(used);
        }
        pieces = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::Point3;
    fn tri(index: usize, xy: [[f64; 2]; 3]) -> SurfaceTriangle {
        SurfaceTriangle {
            vertices: xy.map(|p| Point3::new(p[0], p[1], 0.)),
            triangle_index: index,
        }
    }
    #[test]
    fn union_closes_shared_boundaries_without_ignoring_a_tiny_gap() {
        let source = tri(0, [[0., 0.], [2., 0.], [0., 2.]]);
        let first = tri(1, [[0., 0.], [2., 0.], [0., 1.]]);
        let second = tri(2, [[2., 0.], [0., 2.], [0., 1.]]);
        assert_eq!(
            covered_by_union(&source, &[first.clone(), second]),
            Some(vec![1, 2])
        );
        let gap = tri(2, [[2., 0.], [0., 2.], [0., 1.000_000_000_001]]);
        assert_eq!(covered_by_union(&source, &[first, gap]), None);
    }
    #[test]
    fn covering_every_vertex_does_not_hide_an_interior_hole() {
        let source = tri(0, [[0., 0.], [4., 0.], [0., 4.]]);
        let corners = [
            tri(1, [[0., 0.], [1., 0.], [0., 1.]]),
            tri(2, [[4., 0.], [3., 0.], [3., 1.]]),
            tri(3, [[0., 4.], [0., 3.], [1., 3.]]),
        ];
        assert_eq!(covered_by_union(&source, &corners), None);
    }
    #[test]
    fn caps_never_claim_coverage() {
        let source = tri(0, [[0., 0.], [2., 0.], [0., 2.]]);
        let covers = vec![source.clone(); MAX_COVERS + 1];
        assert_eq!(covered_by_union(&source, &covers), None);
    }
}
