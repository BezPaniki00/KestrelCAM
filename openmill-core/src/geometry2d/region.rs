use super::{cross, distance, segment_distance, sub, Point2};
use anyhow::{ensure, Result};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
    mesh::float::{
        outline::offset::OutlineOffset,
        style::{LineJoin, OutlineStyle},
    },
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Region2 {
    pub rings: Vec<Vec<Point2>>,
    pub tolerance_mm: f64,
}
#[derive(Debug, Clone, Copy)]
pub enum BooleanOp {
    Union,
    Intersection,
    Difference,
    Xor,
}
impl Region2 {
    pub(crate) fn nesting_signature(&self) -> Vec<Vec<bool>> {
        self.rings
            .iter()
            .enumerate()
            .map(|(i, ring)| {
                self.rings
                    .iter()
                    .enumerate()
                    .map(|(j, other)| {
                        if i == j {
                            return false;
                        }
                        let sample = ring
                            .iter()
                            .copied()
                            .find(|point| boundary_distance(other, *point) > 1e-10)
                            .unwrap_or(ring[0]);
                        contains_ring(other, sample)
                    })
                    .collect()
            })
            .collect()
    }
    pub fn new(mut rings: Vec<Vec<Point2>>, tolerance_mm: f64) -> Result<Self> {
        ensure!(
            tolerance_mm.is_finite() && tolerance_mm >= 1e-7,
            "Region tolerance must be at least 0.0000001 mm"
        );
        ensure!(
            rings.iter().map(Vec::len).sum::<usize>() <= 100_000,
            "Region exceeds 100000 vertices"
        );
        for ring in &mut rings {
            ensure!(
                ring.iter()
                    .flatten()
                    .all(|v| v.is_finite() && v.abs() <= 1e8),
                "Region coordinates must be finite and within 100000000 mm"
            );
            ring.dedup_by(|a, b| distance(*a, *b) < 1e-12);
            if ring.len() > 1 && distance(ring[0], *ring.last().unwrap()) < tolerance_mm * 1e-4 {
                ring.pop();
            }
            remove_collinear(ring);
            ensure!(
                ring.len() >= 3 && signed_area(ring).abs() > 1e-16,
                "Degenerate closed contour"
            );
        }
        validate_intersections(&rings, tolerance_mm * 1e-6)?;
        // Even/odd nesting is independent of the imported winding. Normalize
        // orientation for the offset backend: CCW material, CW holes.
        let holes: Vec<bool> = rings
            .iter()
            .enumerate()
            .map(|(i, ring)| {
                let depth = rings
                    .iter()
                    .enumerate()
                    .filter(|(j, other)| {
                        if *j == i {
                            return false;
                        }
                        let sample = ring
                            .iter()
                            .copied()
                            .find(|point| boundary_distance(other, *point) > 1e-10)
                            .unwrap_or(ring[0]);
                        contains_ring(other, sample)
                    })
                    .count();
                depth % 2 == 1
            })
            .collect();
        for (ring, hole) in rings.iter_mut().zip(holes) {
            if (signed_area(ring) < 0.) != hole {
                ring.reverse();
            }
        }
        Ok(Self {
            rings,
            tolerance_mm,
        })
    }
    pub fn contains(&self, point: Point2) -> bool {
        self.rings
            .iter()
            .filter(|ring| contains_ring(ring, point))
            .count()
            % 2
            == 1
    }
    pub fn boundary_distance(&self, point: Point2) -> f64 {
        self.rings
            .iter()
            .map(|ring| boundary_distance(ring, point))
            .fold(f64::INFINITY, f64::min)
    }
    pub fn signed_distance(&self, point: Point2) -> f64 {
        let d = self.boundary_distance(point);
        if self.contains(point) {
            d
        } else {
            -d
        }
    }
    pub fn area(&self) -> f64 {
        self.rings.iter().map(|ring| signed_area(ring)).sum()
    }
    pub fn bounds(&self) -> Option<(Point2, Point2)> {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for point in self.rings.iter().flatten() {
            for axis in 0..2 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        (!self.rings.is_empty()).then_some((low, high))
    }
    pub fn segments(&self) -> impl Iterator<Item = (Point2, Point2)> + '_ {
        self.rings.iter().flat_map(|ring| {
            ring.iter()
                .copied()
                .zip(ring.iter().copied().cycle().skip(1))
                .take(ring.len())
        })
    }
    pub fn boolean(&self, other: &Self, op: BooleanOp) -> Result<Self> {
        let rule = match op {
            BooleanOp::Union => OverlayRule::Union,
            BooleanOp::Intersection => OverlayRule::Intersect,
            BooleanOp::Difference => OverlayRule::Difference,
            BooleanOp::Xor => OverlayRule::Xor,
        };
        let shapes = self
            .rings
            .overlay_as::<i64>(&other.rings, rule, FillRule::EvenOdd);
        Self::new(
            shapes.into_iter().flatten().collect(),
            self.tolerance_mm.min(other.tolerance_mm),
        )
    }
    /// Positive distance expands material; negative distance erodes it. Hole
    /// offsets are opposite to outer offsets because winding is normalized.
    pub fn offset(&self, distance: f64) -> Result<Self> {
        self.drawing_offset(distance, false)
    }

    /// Sharp mitres in the editor have a minimum angle to bound spikes.
    /// CAM callers of offset() retain the round join.
    pub fn drawing_offset(&self, distance: f64, sharp: bool) -> Result<Self> {
        ensure!(
            distance.is_finite() && distance.abs() <= 1e7,
            "Invalid region offset"
        );
        if distance.abs() < 1e-12 {
            return Ok(self.clone());
        }
        let angle = (2. * self.tolerance_mm / distance.abs()).sqrt().min(0.1);
        ensure!(angle >= 0.0001, "Offset exceeds resolution budget");
        let join = if sharp {
            LineJoin::Miter(10_f64.to_radians())
        } else {
            LineJoin::Round(angle)
        };
        let style = OutlineStyle::new(distance).line_join(join);
        let shapes = self.rings.outline_as::<i64>(&style);
        Self::new(shapes.into_iter().flatten().collect(), self.tolerance_mm)
    }
}
pub(crate) fn signed_area(ring: &[Point2]) -> f64 {
    // Translate before multiplying: preserve small areas at large origins.
    let origin = ring[0];
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
        .take(ring.len())
        .map(|(a, b)| cross(sub(a, origin), sub(b, origin)))
        .sum::<f64>()
        * 0.5
}
pub(super) fn contains_ring(ring: &[Point2], point: Point2) -> bool {
    let mut inside = false;
    for (a, b) in ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .take(ring.len())
    {
        if (a[1] > point[1]) != (b[1] > point[1])
            && point[0] < (b[0] - a[0]) * (point[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}
fn boundary_distance(ring: &[Point2], point: Point2) -> f64 {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
        .take(ring.len())
        .map(|(a, b)| segment_distance(point, a, b))
        .fold(f64::INFINITY, f64::min)
}
fn remove_collinear(ring: &mut Vec<Point2>) {
    if ring.len() < 3 {
        return;
    }
    let original = ring.clone();
    let n = original.len();
    *ring = (0..n)
        .filter(|&i| {
            segment_distance(
                original[i],
                original[(i + n - 1) % n],
                original[(i + 1) % n],
            ) > 1e-12
        })
        .map(|i| original[i])
        .collect();
}
fn validate_intersections(rings: &[Vec<Point2>], eps: f64) -> Result<()> {
    if let Some(issue) = first_conflict(rings.iter().map(|r| (r.as_slice(), true)), eps) {
        anyhow::bail!("{}", issue.reason);
    }
    Ok(())
}

/// Indices in the unmerged, flattened input. Coordinates are in world mm.
#[derive(Debug, Clone, Copy)]
pub struct ContourIssue {
    pub paths: [usize; 2],
    pub position: Point2,
    pub reason: &'static str,
}

/// Inspect source contours before fill rules can resolve an intersection.
/// Open paths have no implicit edge from their end to their start.
pub fn inspect_contours(
    paths: &[(Vec<Point2>, bool)],
    tolerance: f64,
) -> Result<Option<ContourIssue>> {
    ensure!(
        tolerance.is_finite() && tolerance >= 1e-7,
        "Invalid contour tolerance"
    );
    ensure!(
        paths.iter().map(|(p, _)| p.len()).sum::<usize>() <= 100_000,
        "Inspection exceeds 100000 vertices"
    );
    for (p, closed) in paths {
        ensure!(
            p.len() >= if *closed { 3 } else { 2 }
                && p.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1e8),
            "Invalid contour"
        );
    }
    if let Some(issue) = first_conflict(
        paths.iter().map(|(p, c)| (p.as_slice(), *c)),
        tolerance * 1e-6,
    ) {
        return Ok(Some(issue));
    }
    for (i, (p, closed)) in paths.iter().enumerate() {
        if *closed && signed_area(p).abs() <= 1e-16 {
            return Ok(Some(ContourIssue {
                paths: [i, i],
                position: p[0],
                reason: "Degenerate closed contour",
            }));
        }
    }
    Ok(None)
}

fn first_conflict<'a>(
    paths: impl Iterator<Item = (&'a [Point2], bool)>,
    eps: f64,
) -> Option<ContourIssue> {
    #[derive(Clone, Copy)]
    struct Edge {
        a: Point2,
        b: Point2,
        ring: usize,
        index: usize,
        n: usize,
        low: Point2,
        high: Point2,
    }
    let mut edges = Vec::new();
    for (r, (ring, closed)) in paths.enumerate() {
        for i in 0..ring.len() - usize::from(!closed) {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            edges.push(Edge {
                a,
                b,
                ring: r,
                index: i,
                n: ring.len(),
                low: [a[0].min(b[0]), a[1].min(b[1])],
                high: [a[0].max(b[0]), a[1].max(b[1])],
            });
        }
    }
    edges.sort_by(|a, b| a.low[0].total_cmp(&b.low[0]));
    for i in 0..edges.len() {
        let a = edges[i];
        for b in &edges[i + 1..] {
            if b.low[0] > a.high[0] + eps {
                break;
            }
            if b.low[1] > a.high[1] + eps || a.low[1] > b.high[1] + eps {
                continue;
            }
            let adjacent = a.ring == b.ring
                && ((a.index + 1) % a.n == b.index || (b.index + 1) % a.n == a.index);
            let ab = sub(a.b, a.a);
            let cd = sub(b.b, b.a);
            let c1 = cross(ab, sub(b.a, a.a));
            let c2 = cross(ab, sub(b.b, a.a));
            let d1 = cross(cd, sub(a.a, b.a));
            let d2 = cross(cd, sub(a.b, b.a));
            let issue = |reason, position| {
                Some(ContourIssue {
                    paths: [a.ring, b.ring],
                    position,
                    reason,
                })
            };
            if c1 * c2 < 0. && d1 * d2 < 0. {
                return issue(
                    "Contours cross or self-intersect",
                    super::lerp(a.a, a.b, d1 / (d1 - d2)),
                );
            }
            // Adjacent or separate rings may share vertices, but cannot overlap
            // collinearly or touch the interior of another edge.
            for (point, start, end) in [
                (a.a, b.a, b.b),
                (a.b, b.a, b.b),
                (b.a, a.a, a.b),
                (b.b, a.a, a.b),
            ] {
                if segment_distance(point, start, end) <= eps
                    && distance(point, start) > eps
                    && distance(point, end) > eps
                {
                    return issue("Contours overlap or touch an edge interior", point);
                }
            }
            if !adjacent && a.ring == b.ring {
                for p in [a.a, a.b] {
                    if distance(p, b.a) <= eps || distance(p, b.b) <= eps {
                        return issue("Self-touching contour", p);
                    }
                }
            }
            if !adjacent
                && ((distance(a.a, b.a) <= eps && distance(a.b, b.b) <= eps)
                    || (distance(a.a, b.b) <= eps && distance(a.b, b.a) <= eps))
            {
                return issue("Duplicate contour edge", a.a);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sharp_drawing_offset_does_not_change_default_cam_join() {
        let r = Region2::new(vec![square(0., 10.)], 0.01).unwrap();
        let sharp = r.drawing_offset(1., true).unwrap();
        assert_eq!(sharp.rings[0].len(), 4);
        assert!((sharp.area() - 144.).abs() < 1e-6);
        let round = r.offset(1.).unwrap();
        assert!(round.rings[0].len() > 4 && round.area() < sharp.area());
    }

    #[test]
    fn inspect_open_contours_without_imaginary_return_edges() {
        let u = (vec![[0., 0.], [0., 4.], [4., 4.], [4., 0.]], false);
        let v = (vec![[2., -1.], [2., 1.]], false);
        assert!(inspect_contours(&[u.clone(), v.clone()], 0.01)
            .unwrap()
            .is_none());
        let issue = inspect_contours(&[(u.0, true), v], 0.01).unwrap().unwrap();
        assert_eq!(issue.position, [2., 0.]);
        assert_ne!(issue.paths[0], issue.paths[1]);
        let bow = (vec![[0., 0.], [4., 4.], [0., 4.], [4., 0.]], true);
        assert_eq!(
            inspect_contours(&[bow], 0.01).unwrap().unwrap().position,
            [2., 2.]
        );
    }
    fn square(a: f64, b: f64) -> Vec<Point2> {
        vec![[a, a], [b, a], [b, b], [a, b]]
    }
    #[test]
    fn nesting_and_islands_use_even_odd_independent_of_winding() {
        let region =
            Region2::new(vec![square(0., 10.), square(2., 8.), square(4., 6.)], 0.001).unwrap();
        assert!((region.area() - 68.).abs() < 1e-9);
        assert!(region.contains([1., 1.]));
        assert!(!region.contains([3., 3.]));
        assert!(region.contains([5., 5.]));
        assert_eq!(region.signed_distance([3., 3.]), -1.);
    }
    #[test]
    fn booleans_preserve_holes_and_analytic_areas() {
        let a = Region2::new(vec![square(0., 10.)], 0.001).unwrap();
        let b = Region2::new(vec![square(5., 15.)], 0.001).unwrap();
        for (op, area) in [
            (BooleanOp::Union, 175.),
            (BooleanOp::Intersection, 25.),
            (BooleanOp::Difference, 75.),
            (BooleanOp::Xor, 150.),
        ] {
            assert!((a.boolean(&b, op).unwrap().area() - area).abs() < 1e-6);
        }
        let hole = Region2::new(vec![square(2., 8.)], 0.001).unwrap();
        let result = a.boolean(&hole, BooleanOp::Difference).unwrap();
        assert!(!result.contains([5., 5.]));
        assert_eq!(result.rings.len(), 2);
    }
    #[test]
    fn inward_offset_shrinks_outer_and_grows_hole_without_crossing_island() {
        let a = Region2::new(vec![square(0., 10.)], 0.001).unwrap();
        let inset = a.offset(-1.).unwrap();
        assert!((inset.area() - 64.).abs() < 0.01);
        let ring = Region2::new(vec![square(0., 10.), square(3., 7.)], 0.001).unwrap();
        let inset = ring.offset(-0.5).unwrap();
        assert!(!inset.contains([0.2, 5.]));
        assert!(!inset.contains([2.7, 5.]));
        assert!(inset.contains([1., 5.]));
        assert!(a.offset(-6.).unwrap().rings.is_empty());
    }
    #[test]
    fn crossing_duplicate_and_degenerate_boundaries_are_rejected() {
        assert!(Region2::new(vec![vec![[0., 0.], [3., 3.], [0., 3.], [3., 0.]]], 0.01).is_err());
        assert!(Region2::new(vec![square(0., 10.), square(0., 10.)], 0.01).is_err());
        assert!(Region2::new(vec![vec![[0., 0.], [1., 0.], [2., 0.]]], 0.01).is_err());
        let narrow = Region2::new(
            vec![vec![[0., 0.], [10., 0.], [10., 0.00001], [0., 0.00001]]],
            0.001,
        )
        .unwrap();
        assert!(narrow.area() > 0.);
    }
}
