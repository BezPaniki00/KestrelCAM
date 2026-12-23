//! Closed-boundary simplification with an explicit Hausdorff error bound.
//! Shared contact vertices are protected; nesting and intersections are
//! checked before accepting the result. Invalid topology reduces tolerance.
use super::{distance, segment_distance, Point2, Region2};
use anyhow::{ensure, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct SimplifiedRegion {
    pub region: Region2,
    pub requested_tolerance_mm: f64,
    pub used_tolerance_mm: f64,
    pub removed_vertices: usize,
}
pub fn simplify_region(source: &Region2, tolerance_mm: f64) -> Result<SimplifiedRegion> {
    ensure!(
        tolerance_mm.is_finite() && tolerance_mm > 0.,
        "Simplification tolerance must be positive"
    );
    if source.rings.is_empty() {
        return Ok(SimplifiedRegion {
            region: source.clone(),
            requested_tolerance_mm: tolerance_mm,
            used_tolerance_mm: tolerance_mm,
            removed_vertices: 0,
        });
    }
    let protected = contact_vertices(source);
    let signature = source.nesting_signature();
    let original_count = source.rings.iter().map(Vec::len).sum::<usize>();
    let mut tolerance = tolerance_mm;
    for _ in 0..16 {
        let mut rings = Vec::new();
        let mut work = 0;
        for (ring, protected) in source.rings.iter().zip(&protected) {
            rings.push(simplify_ring(ring, protected, tolerance, &mut work)?);
        }
        if let Ok(candidate) = Region2::new(rings, source.tolerance_mm) {
            if candidate.rings.len() == source.rings.len()
                && candidate.nesting_signature() == signature
            {
                let count = candidate.rings.iter().map(Vec::len).sum::<usize>();
                return Ok(SimplifiedRegion {
                    region: candidate,
                    requested_tolerance_mm: tolerance_mm,
                    used_tolerance_mm: tolerance,
                    removed_vertices: original_count.saturating_sub(count),
                });
            }
        }
        tolerance *= 0.5;
    }
    Ok(SimplifiedRegion {
        region: source.clone(),
        requested_tolerance_mm: tolerance_mm,
        used_tolerance_mm: 0.,
        removed_vertices: 0,
    })
}
pub(super) fn contact_vertices(region: &Region2) -> Vec<BTreeSet<usize>> {
    let max = region
        .rings
        .iter()
        .flatten()
        .flatten()
        .map(|v| v.abs())
        .fold(1., f64::max);
    let epsilon = (region.tolerance_mm * 1e-6).max(max * f64::EPSILON * 8.);
    let origin = region.rings[0][0];
    let mut buckets: BTreeMap<(i64, i64), Vec<(usize, usize, Point2)>> = BTreeMap::new();
    let mut protected = vec![BTreeSet::new(); region.rings.len()];
    for (r, ring) in region.rings.iter().enumerate() {
        for (index, point) in ring.iter().copied().enumerate() {
            let cell = (
                ((point[0] - origin[0]) / epsilon).floor() as i64,
                ((point[1] - origin[1]) / epsilon).floor() as i64,
            );
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(bucket) = buckets.get(&(cell.0 + dx, cell.1 + dy)) {
                        for (other, j, p) in bucket {
                            if *other != r && distance(*p, point) <= epsilon {
                                protected[r].insert(index);
                                protected[*other].insert(*j);
                            }
                        }
                    }
                }
            }
            buckets.entry(cell).or_default().push((r, index, point));
        }
    }
    protected
}
fn simplify_ring(
    ring: &[Point2],
    protected: &BTreeSet<usize>,
    tolerance: f64,
    work: &mut usize,
) -> Result<Vec<Point2>> {
    if ring.len() <= 3 {
        return Ok(ring.to_vec());
    }
    let mut anchors = protected.clone();
    anchors.insert(0);
    let farthest = (1..ring.len())
        .max_by(|a, b| distance(ring[0], ring[*a]).total_cmp(&distance(ring[0], ring[*b])))
        .unwrap();
    anchors.insert(farthest);
    let anchors = anchors.into_iter().collect::<Vec<_>>();
    let mut output = Vec::new();
    for (start, end) in anchors
        .iter()
        .copied()
        .zip(anchors.iter().copied().cycle().skip(1))
        .take(anchors.len())
    {
        let count = if end > start {
            end - start
        } else {
            ring.len() - start + end
        };
        let points = (0..=count)
            .map(|i| ring[(start + i) % ring.len()])
            .collect::<Vec<_>>();
        let mut keep = vec![false; points.len()];
        keep[0] = true;
        keep[points.len() - 1] = true;
        let mut intervals = vec![(0, points.len() - 1)];
        while let Some((a, b)) = intervals.pop() {
            let mut far = None;
            let mut deviation = tolerance;
            for i in a + 1..b {
                *work += 1;
                ensure!(
                    *work <= 10_000_000,
                    "Simplification exceeds distance-query budget"
                );
                let d = segment_distance(points[i], points[a], points[b]);
                if d > deviation {
                    deviation = d;
                    far = Some(i);
                }
            }
            if let Some(i) = far {
                keep[i] = true;
                intervals.push((a, i));
                intervals.push((i, b));
            }
        }
        output.extend(
            points[..points.len() - 1]
                .iter()
                .copied()
                .zip(keep)
                .filter(|(_, keep)| *keep)
                .map(|(p, _)| p),
        );
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{Affine2, Path2};
    #[test]
    fn dense_circle_is_reduced_with_bounded_boundary_error() {
        let points = Path2::ellipse([0., 0.], [10., 10.])
            .flatten(0.0005, Affine2::default())
            .unwrap();
        let original = Region2::new(vec![points.clone()], 0.0005).unwrap();
        let result = simplify_region(&original, 0.05).unwrap();
        assert!(result.removed_vertices > 100);
        for (a, b) in original.segments() {
            for k in 0..=10 {
                let t = k as f64 / 10.;
                assert!(
                    result
                        .region
                        .boundary_distance([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
                        <= 0.050001
                );
            }
        }
    }
    #[test]
    fn nested_island_and_small_hole_are_never_erased_by_large_tolerance() {
        let circle = |r| {
            Path2::ellipse([0., 0.], [r, r])
                .flatten(0.001, Affine2::default())
                .unwrap()
        };
        let source = Region2::new(vec![circle(10.), circle(9.9), circle(0.02)], 0.001).unwrap();
        let result = simplify_region(&source, 2.).unwrap();
        assert_eq!(result.region.rings.len(), 3);
        assert_eq!(
            result.region.nesting_signature(),
            source.nesting_signature()
        );
        assert!(result.region.contains([0., 0.]));
        assert!(!result.region.contains([5., 0.]));
    }
    #[test]
    fn point_contacts_remain_shared_after_simplification() {
        let source = Region2::new(
            vec![
                vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
                vec![[1., 1.], [2., 1.], [2., 2.], [1., 2.]],
            ],
            0.001,
        )
        .unwrap();
        let result = simplify_region(&source, 0.2).unwrap();
        assert!(result
            .region
            .rings
            .iter()
            .all(|ring| ring.contains(&[1., 1.])));
        assert_eq!(result.region.rings.len(), 2);
    }
}
