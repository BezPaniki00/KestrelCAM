//! Independent top-footprint reachability for a truncated V-bit.
//!
//! A flat tip cannot cut a requested top region outside its disk opening.
//! Branch counts and sampled medial points do not establish that the complete
//! outline is reachable. This audit constructs a conservative disk opening and
//! certifies the whole source region against it with 1-Lipschitz distance
//! bounds. Its tolerance is relative to the input polygon, not the source CAD
//! curve or a subsequently mapped 3D surface.
use super::{
    cross, distance, lerp,
    medial::{swept_disk_fits, VBit},
    sub, Point2, Region2,
};
use anyhow::{ensure, Context, Result};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{
        overlay::{FloatOverlay, OverlayOptions},
        simplify::SimplifyShape,
    },
    mesh::float::{
        outline::offset::OutlineOffset,
        style::{LineJoin, OutlineStyle},
    },
};
use std::{cmp::Ordering, collections::BinaryHeap};

const MAX_CELLS: usize = 100_000;
const MAX_EDGE_QUERIES: usize = 100_000_000;
const MAX_OFFSET_VERTICES: usize = 100_000;
// i_overlay normalizes LineJoin::Round to at least 0.01 pi when converting
// the floating join to IntLineJoin. Smaller requested angles have no effect.
const MIN_JOIN_ANGLE: f64 = std::f64::consts::PI * 0.01;

#[derive(Debug, Clone)]
pub struct ReachabilityReport {
    pub tip_radius_mm: f64,
    pub tolerance_mm: f64,
    pub offset_error_budget_mm: f64,
    /// Conservative set of tip centres whose complete tip disks fit.
    pub centre_region: Region2,
    /// Conservative accessible top footprint. No material is declared cut
    /// merely because a source branch was clipped by the medial solver.
    pub accessible_region: Region2,
    pub unreachable_region: Region2,
    pub unreachable_area_mm2: f64,
    /// Bounds on the maximum distance from the requested top region to the
    /// conservative accessible footprint. Infinity means no centre fits.
    pub maximum_deviation_lower_mm: f64,
    pub maximum_deviation_upper_mm: f64,
    pub within_tolerance: bool,
    pub certificate_cells: usize,
}

pub fn audit_vbit_reachability(
    region: &Region2,
    bit: VBit,
    tolerance_mm: f64,
) -> Result<ReachabilityReport> {
    bit.validate()?;
    ensure!(
        tolerance_mm.is_finite() && tolerance_mm >= 1e-6,
        "Reachability tolerance must be at least 0.000001 mm"
    );
    let radius = bit.tip_diameter * 0.5;
    let empty = Region2::new(vec![], region.tolerance_mm)?;
    if radius == 0. || region.rings.is_empty() {
        return Ok(ReachabilityReport {
            tip_radius_mm: radius,
            tolerance_mm,
            offset_error_budget_mm: 0.,
            centre_region: region.clone(),
            accessible_region: region.clone(),
            unreachable_region: empty,
            unreachable_area_mm2: 0.,
            maximum_deviation_lower_mm: 0.,
            maximum_deviation_upper_mm: 0.,
            within_tolerance: true,
            certificate_cells: 0,
        });
    }
    // Leave room for offset chord error and f64 arithmetic. The margins make
    // the opening conservative, so a successful distance certificate is not
    // based on a slightly enlarged, physically unreachable footprint.
    let coordinate_scale = region
        .rings
        .iter()
        .flatten()
        .flatten()
        .copied()
        .map(f64::abs)
        .fold(1., f64::max);
    let geometric = (tolerance_mm.min(radius) * 0.001)
        .max(1e-7)
        .max(coordinate_scale * f64::EPSILON * 64.);
    ensure!(
        geometric * 32. < radius && geometric * 32. < tolerance_mm,
        "Tip reachability exceeds the coordinate/offset resolution budget"
    );
    let precise = Region2::new(region.rings.clone(), geometric)?;
    // At a reentrant corner the middle of a chord is closer to the source
    // vertex than either endpoint. Reserve that sagitta before checking the
    // complete sweep, even for large tips and small drawing tolerances.
    let inset =
        (radius + geometric * 8.).max((radius + geometric * 2.) / (MIN_JOIN_ANGLE * 0.5).cos());
    let centres = rounded_offset(&precise, -inset)?;
    let outside = boolean(&centres, &precise, OverlayRule::Difference)?;
    ensure!(
        outside.rings.is_empty(),
        "Computed tip centres leave the source region"
    );
    let mut queries = 0usize;
    let source_edges = precise.segments().count();
    for (a, b) in centres.segments() {
        charge(&mut queries, source_edges)?;
        ensure!(
            swept_disk_fits(&precise, a, b, radius, radius, 0.),
            "Cannot certify a tip-centre sweep against the source outline"
        );
    }
    let accessible = if centres.rings.is_empty() {
        Region2::new(vec![], geometric)?
    } else {
        rounded_offset(&centres, radius - geometric * 4.)?
    };
    let accessible_outside = boolean(&accessible, &precise, OverlayRule::Difference)?;
    ensure!(
        accessible_outside.rings.is_empty(),
        "Computed tip footprint leaves the source region"
    );
    let residual = boolean(&precise, &accessible, OverlayRule::Difference)?;
    let area = residual.area();
    let (lower, upper, cells) = if accessible.rings.is_empty() {
        (f64::INFINITY, f64::INFINITY, 0)
    } else {
        certify_distance(&precise, &accessible, tolerance_mm, &mut queries)?
    };
    Ok(ReachabilityReport {
        tip_radius_mm: radius,
        tolerance_mm,
        offset_error_budget_mm: geometric,
        centre_region: centres,
        accessible_region: accessible,
        unreachable_region: residual,
        unreachable_area_mm2: area,
        maximum_deviation_lower_mm: lower,
        maximum_deviation_upper_mm: upper,
        within_tolerance: upper <= tolerance_mm,
        certificate_cells: cells,
    })
}

fn charge(queries: &mut usize, extra: usize) -> Result<()> {
    *queries = queries.saturating_add(extra);
    ensure!(
        *queries <= MAX_EDGE_QUERIES,
        "Tip reachability exceeds its edge-query budget"
    );
    Ok(())
}
fn boolean(a: &Region2, b: &Region2, rule: OverlayRule) -> Result<Region2> {
    let shapes = FloatOverlay::<Point2, i64>::from_subj_and_clip_custom(
        &a.rings,
        &b.rings,
        OverlayOptions::ogc(),
        Default::default(),
    )
    .overlay(rule, FillRule::EvenOdd);
    Region2::new(
        shapes.into_iter().flatten().collect(),
        a.tolerance_mm.min(b.tolerance_mm),
    )
}
fn rounded_offset(region: &Region2, amount: f64) -> Result<Region2> {
    let angle = (8. * region.tolerance_mm / amount.abs())
        .sqrt()
        .clamp(MIN_JOIN_ANGLE, 0.2);
    // Bound allocation before invoking the offset backend. Each source corner
    // can contribute at most ceil(abs(turn)/angle)+1 rounded vertices.
    let mut predicted = 0usize;
    for ring in &region.rings {
        for i in 0..ring.len() {
            let incoming = sub(ring[i], ring[(i + ring.len() - 1) % ring.len()]);
            let outgoing = sub(ring[(i + 1) % ring.len()], ring[i]);
            let turn = cross(incoming, outgoing)
                .atan2(incoming[0] * outgoing[0] + incoming[1] * outgoing[1])
                .abs();
            predicted = predicted.saturating_add((turn / angle).ceil() as usize + 2);
        }
    }
    ensure!(
        predicted <= MAX_OFFSET_VERTICES,
        "Tip reachability exceeds offset vertex budget"
    );
    let style = OutlineStyle::new(amount).line_join(LineJoin::Round(angle));
    let shapes = region.rings.outline_as::<i64>(&style);
    let rings: Vec<Vec<Point2>> = shapes.into_iter().flatten().collect();
    let simple = rings.simplify_shape_custom_as::<i64>(
        FillRule::NonZero,
        OverlayOptions::ogc(),
        Default::default(),
    );
    Region2::new(simple.into_iter().flatten().collect(), region.tolerance_mm)
        .context("Cannot represent the tip footprint as simple region boundaries")
}

#[derive(Clone, Debug)]
struct Cell {
    low: Point2,
    high: Point2,
    upper: f64,
}
impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        self.upper.total_cmp(&other.upper) == Ordering::Equal
    }
}
impl Eq for Cell {}
impl Ord for Cell {
    fn cmp(&self, other: &Self) -> Ordering {
        self.upper.total_cmp(&other.upper)
    }
}
impl PartialOrd for Cell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Copy)]
struct IndexedEdge {
    a: Point2,
    b: Point2,
    low: Point2,
    high: Point2,
}
struct EdgeNode {
    low: Point2,
    high: Point2,
    start: usize,
    end: usize,
    children: Option<(usize, usize)>,
}
struct RegionQuery {
    edges: Vec<IndexedEdge>,
    nodes: Vec<EdgeNode>,
    tolerance_mm: f64,
}
impl RegionQuery {
    fn new(region: &Region2) -> Self {
        let mut edges: Vec<_> = region
            .segments()
            .map(|(a, b)| IndexedEdge {
                a,
                b,
                low: [a[0].min(b[0]), a[1].min(b[1])],
                high: [a[0].max(b[0]), a[1].max(b[1])],
            })
            .collect();
        let mut nodes = Vec::new();
        let count = edges.len();
        if count > 0 {
            Self::build(&mut edges, &mut nodes, 0, count);
        }
        Self {
            edges,
            nodes,
            tolerance_mm: region.tolerance_mm,
        }
    }
    fn build(
        edges: &mut [IndexedEdge],
        nodes: &mut Vec<EdgeNode>,
        start: usize,
        end: usize,
    ) -> usize {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for edge in &edges[start..end] {
            for axis in 0..2 {
                low[axis] = low[axis].min(edge.low[axis]);
                high[axis] = high[axis].max(edge.high[axis]);
            }
        }
        let index = nodes.len();
        nodes.push(EdgeNode {
            low,
            high,
            start,
            end,
            children: None,
        });
        if end - start > 12 {
            let axis = usize::from(high[1] - low[1] > high[0] - low[0]);
            edges[start..end].sort_unstable_by(|a, b| {
                (a.low[axis] + a.high[axis]).total_cmp(&(b.low[axis] + b.high[axis]))
            });
            let middle = (start + end) / 2;
            let left = Self::build(edges, nodes, start, middle);
            let right = Self::build(edges, nodes, middle, end);
            nodes[index].children = Some((left, right));
        }
        index
    }
    fn box_distance(node: &EdgeNode, point: Point2) -> f64 {
        let dx = (node.low[0] - point[0])
            .max(point[0] - node.high[0])
            .max(0.);
        let dy = (node.low[1] - point[1])
            .max(point[1] - node.high[1])
            .max(0.);
        dx.hypot(dy)
    }
    fn nearest(&self, point: Point2, queries: &mut usize) -> Result<(Point2, f64)> {
        let mut nearest = point;
        let mut best = f64::INFINITY;
        let mut stack = vec![0usize];
        while let Some(index) = stack.pop() {
            charge(queries, 1)?;
            let node = &self.nodes[index];
            if Self::box_distance(node, point) > best + self.tolerance_mm {
                continue;
            }
            if let Some((left, right)) = node.children {
                let dl = Self::box_distance(&self.nodes[left], point);
                let dr = Self::box_distance(&self.nodes[right], point);
                if dl < dr {
                    stack.push(right);
                    stack.push(left);
                } else {
                    stack.push(left);
                    stack.push(right);
                }
            } else {
                for edge in &self.edges[node.start..node.end] {
                    charge(queries, 1)?;
                    let delta = sub(edge.b, edge.a);
                    let length = delta[0] * delta[0] + delta[1] * delta[1];
                    let offset = sub(point, edge.a);
                    let t = ((offset[0] * delta[0] + offset[1] * delta[1]) / length).clamp(0., 1.);
                    let q = lerp(edge.a, edge.b, t);
                    let d = distance(q, point);
                    if d < best {
                        best = d;
                        nearest = q;
                    }
                }
            }
        }
        Ok((nearest, best))
    }
    fn contains(&self, point: Point2, queries: &mut usize) -> Result<bool> {
        let mut inside = false;
        let mut stack = vec![0usize];
        while let Some(index) = stack.pop() {
            charge(queries, 1)?;
            let node = &self.nodes[index];
            if point[1] < node.low[1] || point[1] > node.high[1] || point[0] >= node.high[0] {
                continue;
            }
            if let Some((left, right)) = node.children {
                stack.push(left);
                stack.push(right);
            } else {
                for edge in &self.edges[node.start..node.end] {
                    charge(queries, 1)?;
                    let (a, b) = (edge.a, edge.b);
                    if (a[1] > point[1]) != (b[1] > point[1])
                        && point[0] < (b[0] - a[0]) * (point[1] - a[1]) / (b[1] - a[1]) + a[0]
                    {
                        inside = !inside;
                    }
                }
            }
        }
        Ok(inside)
    }
    fn signed(&self, point: Point2, queries: &mut usize) -> Result<f64> {
        let (_, distance) = self.nearest(point, queries)?;
        Ok(if self.contains(point, queries)? {
            distance
        } else {
            -distance
        })
    }
}
fn target_signed(target: &RegionQuery, point: Point2, queries: &mut usize) -> Result<f64> {
    target.signed(point, queries)
}
fn assess_cell(
    source: &RegionQuery,
    target: &RegionQuery,
    low: Point2,
    high: Point2,
    lower: &mut f64,
    queries: &mut usize,
) -> Result<Option<Cell>> {
    let middle = lerp(low, high, 0.5);
    let radius = distance(low, high) * 0.5;
    let (boundary, source_distance) = source.nearest(middle, queries)?;
    let inside = source.contains(middle, queries)?;
    if !inside && source_distance > radius + source.tolerance_mm {
        return Ok(None);
    }
    let signed = target_signed(target, middle, queries)?;
    // Signed distance is 1-Lipschitz. A complete cell lying inside the target
    // needs no subdivision, even if it is large or contains source holes.
    let upper = (radius - signed).max(0.) + target.tolerance_mm;
    if inside {
        *lower = lower.max((-signed - target.tolerance_mm).max(0.));
    } else if (0..2).all(|axis| boundary[axis] >= low[axis] && boundary[axis] <= high[axis]) {
        *lower =
            lower.max((-target_signed(target, boundary, queries)? - target.tolerance_mm).max(0.));
    }
    Ok(Some(Cell { low, high, upper }))
}
fn certify_distance(
    source: &Region2,
    target: &Region2,
    tolerance: f64,
    queries: &mut usize,
) -> Result<(f64, f64, usize)> {
    let source_query = RegionQuery::new(source);
    let target_query = RegionQuery::new(target);
    let mut lower = 0_f64;
    for point in source.rings.iter().flatten() {
        lower = lower
            .max((-target_signed(&target_query, *point, queries)? - target.tolerance_mm).max(0.));
    }
    let Some((low, high)) = source.bounds() else {
        return Ok((0., 0., 0));
    };
    let mut queue = BinaryHeap::new();
    if let Some(cell) = assess_cell(&source_query, &target_query, low, high, &mut lower, queries)? {
        queue.push(cell);
    }
    let mut certified_upper = 0_f64;
    let mut cells = 0usize;
    while let Some(cell) = queue.pop() {
        cells += 1;
        ensure!(
            cells <= MAX_CELLS,
            "Tip reachability exceeds its adaptive-cell budget"
        );
        if lower > tolerance {
            return Ok((
                lower,
                certified_upper
                    .max(cell.upper)
                    .max(queue.peek().map(|c| c.upper).unwrap_or(0.))
                    .max(lower),
                cells,
            ));
        }
        if cell.upper <= tolerance {
            certified_upper = certified_upper.max(cell.upper);
            continue;
        }
        let middle = lerp(cell.low, cell.high, 0.5);
        ensure!(
            middle != cell.low && middle != cell.high,
            "Tip reachability cannot resolve the tolerance at this coordinate scale"
        );
        for (low, high) in [
            (cell.low, middle),
            ([middle[0], cell.low[1]], [cell.high[0], middle[1]]),
            (middle, cell.high),
            ([cell.low[0], middle[1]], [middle[0], cell.high[1]]),
        ] {
            if let Some(child) =
                assess_cell(&source_query, &target_query, low, high, &mut lower, queries)?
            {
                queue.push(child);
            }
        }
    }
    Ok((lower, certified_upper.max(lower), cells))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{Affine2, Path2};
    fn bit(tip: f64) -> VBit {
        VBit {
            included_angle_deg: 90.,
            tip_diameter: tip,
            diameter: 6.,
            flute_length: 10.,
        }
    }
    fn polygon(paths: Vec<Path2>) -> Region2 {
        Region2::new(
            paths
                .iter()
                .map(|p| p.flatten(0.0005, Affine2::default()).unwrap())
                .collect(),
            0.0005,
        )
        .unwrap()
    }
    #[test]
    fn sharp_tip_does_not_report_a_phantom_residual() {
        let region = polygon(vec![Path2::rectangle(0., 0., 10., 4.).unwrap()]);
        let report = audit_vbit_reachability(&region, bit(0.), 0.01).unwrap();
        assert!(report.within_tolerance);
        assert_eq!(report.unreachable_area_mm2, 0.);
        assert_eq!(report.maximum_deviation_upper_mm, 0.);
    }
    #[test]
    fn segment_index_matches_direct_distance_and_fill_for_translated_nested_rings() {
        let mut region = polygon(vec![
            Path2::ellipse([0., 0.], [8., 6.]),
            Path2::ellipse([0., 0.], [4., 3.]),
            Path2::ellipse([0., 0.], [1., 1.]),
        ]);
        for ring in &mut region.rings {
            for point in ring {
                point[0] += 1_000_000.;
                point[1] -= 2_000_000.;
            }
        }
        let index = RegionQuery::new(&region);
        let mut queries = 0;
        for x in -18..=18 {
            for y in -14..=14 {
                let point = [1_000_000. + x as f64 * 0.47, -2_000_000. + y as f64 * 0.47];
                let direct = region.signed_distance(point);
                let indexed = index.signed(point, &mut queries).unwrap();
                assert!(
                    (direct - indexed).abs() < 1e-9,
                    "{point:?}: {direct} != {indexed}"
                );
            }
        }
        assert!(
            queries < 2_000_000,
            "Unexpected unbounded region query work: {queries}"
        );
    }
    #[test]
    fn a_circle_is_reachable_with_a_flat_tip_and_whole_region_certificate() {
        let region = polygon(vec![Path2::ellipse([0., 0.], [5., 5.])]);
        let report = audit_vbit_reachability(&region, bit(1.), 0.01).unwrap();
        assert!(report.within_tolerance, "{report:?}");
        assert!(report.maximum_deviation_upper_mm <= 0.01);
        assert!(report.certificate_cells > 0);
        assert!((report.accessible_region.area() - region.area()).abs() < 0.04);
    }
    #[test]
    fn rounded_outer_corners_are_reported_by_deviation_not_branch_count() {
        let region = polygon(vec![Path2::rectangle(0., 0., 10., 4.).unwrap()]);
        let report = audit_vbit_reachability(&region, bit(2.), 0.02).unwrap();
        assert!(!report.within_tolerance);
        assert!(report.maximum_deviation_lower_mm > 0.414);
        assert!(report.unreachable_area_mm2 > 0.85 && report.unreachable_area_mm2 < 0.87);
        // The same physical corner deficit is legitimate at a coarser
        // explicitly requested tolerance; no count-based blanket rejection.
        let coarse = audit_vbit_reachability(&region, bit(0.1), 0.03).unwrap();
        assert!(coarse.within_tolerance);
    }
    #[test]
    fn an_entire_narrow_slot_is_not_silently_skipped() {
        let region = polygon(vec![Path2::rectangle(0., 0., 10., 0.3).unwrap()]);
        let report = audit_vbit_reachability(&region, bit(0.5), 0.01).unwrap();
        assert!(!report.within_tolerance);
        assert!(report.centre_region.rings.is_empty());
        assert_eq!(report.unreachable_area_mm2, 3.);
        assert!(report.maximum_deviation_lower_mm.is_infinite());
    }
    #[test]
    fn holes_and_nested_islands_remain_protected_in_the_accessible_footprint() {
        let region = polygon(vec![
            Path2::ellipse([0., 0.], [8., 8.]),
            Path2::ellipse([0., 0.], [4., 4.]),
            Path2::ellipse([0., 0.], [2., 2.]),
        ]);
        let report = audit_vbit_reachability(&region, bit(0.6), 0.02).unwrap();
        assert!(report.within_tolerance);
        assert!(report.accessible_region.contains([0., 0.]));
        assert!(!report.accessible_region.contains([3., 0.]));
        assert!(report.accessible_region.contains([6., 0.]));
        assert!(report.accessible_region.area() <= region.area() + 1e-9);
    }
}
