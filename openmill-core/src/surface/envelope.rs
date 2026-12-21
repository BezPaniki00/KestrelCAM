//! Upper mesh envelope along complete XY segments.
//!
//! Triangle domains are clipped in XY before the affine height functions are
//! intersected. No sampling step or geometric tolerance fills an unsupported
//! interval. The source mesh is f32; all query arithmetic after conversion is
//! f64. An XY BVH limits work to triangles actually crossed by the query.
use crate::WorkpieceModel;
use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};

type Point2 = [f64; 2];
const MAX_TRIANGLES: usize = 2_000_000;
const MAX_CANDIDATES: usize = 100_000;
const MAX_PAIR_QUERIES: usize = 2_000_000;
const MAX_ACTIVE_QUERIES: usize = 20_000_000;

#[derive(Debug, Clone)]
pub struct SurfaceHit {
    pub z: f64,
    pub triangle_index: usize,
    /// Unit normal oriented towards +Z, independent of mesh winding.
    pub normal: Vector3<f64>,
}

/// Raw mesh face returned by a conservative XY broad-phase query. Vertical
/// and degenerate faces are retained for full cutter/holder contact queries.
#[derive(Debug, Clone)]
pub struct SurfaceTriangle {
    pub vertices: [Point3<f64>; 3],
    pub triangle_index: usize,
}

#[derive(Debug, Clone)]
pub struct SurfaceSpan {
    pub t0: f64,
    pub t1: f64,
    pub z0: f64,
    pub z1: f64,
    pub triangle_index: usize,
    pub normal: Vector3<f64>,
}

/// Immutable acceleration structure for the current positioned workpiece.
/// Rebuild it when the model or its position changes.
#[derive(Debug, Clone)]
pub struct SurfaceEnvelope {
    triangles: Vec<Triangle>,
    order: Vec<usize>,
    nodes: Vec<Node>,
    coordinate_scale: f64,
    identity: std::sync::Arc<()>,
}

#[derive(Debug, Clone, Copy)]
struct Bounds {
    low: Point2,
    high: Point2,
}
impl Bounds {
    fn of(points: &[Point2]) -> Self {
        let mut bounds = Self {
            low: [f64::INFINITY; 2],
            high: [f64::NEG_INFINITY; 2],
        };
        for point in points {
            for axis in 0..2 {
                bounds.low[axis] = bounds.low[axis].min(point[axis]);
                bounds.high[axis] = bounds.high[axis].max(point[axis]);
            }
        }
        bounds
    }
    fn union(self, other: Self) -> Self {
        Self {
            low: [self.low[0].min(other.low[0]), self.low[1].min(other.low[1])],
            high: [
                self.high[0].max(other.high[0]),
                self.high[1].max(other.high[1]),
            ],
        }
    }
    fn contains(self, point: Point2) -> bool {
        (0..2).all(|axis| point[axis] >= self.low[axis] && point[axis] <= self.high[axis])
    }
    fn overlaps(self, other: Self) -> bool {
        (0..2).all(|axis| self.low[axis] <= other.high[axis] && self.high[axis] >= other.low[axis])
    }
    fn intersects_segment(self, a: Point2, b: Point2) -> bool {
        let mut interval = [0., 1.];
        for axis in 0..2 {
            let velocity = b[axis] - a[axis];
            if velocity == 0. {
                if a[axis] < self.low[axis] || a[axis] > self.high[axis] {
                    return false;
                }
            } else {
                let low = (self.low[axis] - a[axis]) / velocity;
                let high = (self.high[axis] - a[axis]) / velocity;
                interval[0] = f64::max(interval[0], low.min(high));
                interval[1] = f64::min(interval[1], low.max(high));
                if interval[0] > interval[1] {
                    return false;
                }
            }
        }
        true
    }
}

#[derive(Debug, Clone)]
struct Triangle {
    vertices: [Point3<f64>; 3],
    supports_height: bool,
    xy: [Point2; 3],
    origin_z: f64,
    slope: Point2,
    normal: Vector3<f64>,
    bounds: Bounds,
    source_index: usize,
}
impl Triangle {
    fn height(&self, point: Point2) -> f64 {
        self.origin_z
            + self.slope[0] * (point[0] - self.xy[0][0])
            + self.slope[1] * (point[1] - self.xy[0][1])
    }
    fn contains(&self, point: Point2) -> bool {
        (0..3).all(|i| edge_equation(self.xy[i], self.xy[(i + 1) % 3], point, [0.; 2])[0] >= 0.)
    }
    fn segment_interval(&self, a: Point2, b: Point2) -> Option<[f64; 2]> {
        let direction = sub(b, a);
        let mut interval = [0_f64, 1_f64];
        for i in 0..3 {
            let [value, velocity] = edge_equation(self.xy[i], self.xy[(i + 1) % 3], a, direction);
            if velocity == 0. {
                if value < 0. {
                    return None;
                }
            } else {
                let crossing = -value / velocity;
                if velocity > 0. {
                    interval[0] = interval[0].max(crossing);
                } else {
                    interval[1] = interval[1].min(crossing);
                }
                if interval[0] > interval[1] {
                    return None;
                }
            }
        }
        Some(interval)
    }
}

#[derive(Debug, Clone)]
struct Node {
    bounds: Bounds,
    range: std::ops::Range<usize>,
    children: Option<[usize; 2]>,
}

#[derive(Clone)]
struct Candidate {
    triangle: usize,
    low: f64,
    high: f64,
    low_z: f64,
    slope: f64,
}
impl Candidate {
    fn height(&self, time: f64) -> f64 {
        self.low_z + self.slope * (time - self.low)
    }
}

impl SurfaceEnvelope {
    pub fn from_model(model: &WorkpieceModel) -> Result<Self> {
        ensure!(
            model.mesh.indices().len() <= MAX_TRIANGLES,
            "Surface envelope exceeds two million triangles"
        );
        let mut coordinate_scale = 1_f64;
        for coordinate in model.mesh.vertices().iter().flat_map(|v| v.coords.iter()) {
            ensure!(
                coordinate.is_finite() && coordinate.abs() <= 1e8,
                "Surface coordinates must be finite and within 100000000 mm"
            );
            coordinate_scale = coordinate_scale.max((*coordinate as f64).abs());
        }
        let mut triangles = Vec::new();
        for (source_index, ids) in model.mesh.indices().iter().enumerate() {
            let [a, mut b, mut c] = ids.map(|i| model.mesh.vertices()[i as usize].cast::<f64>());
            let mut normal = (b - a).cross(&(c - a));
            // Vertical and degenerate faces remain in the broad phase for
            // cutter contact, but never provide height-field support.
            let supports_height = normal.z != 0.;
            if normal.z < 0. {
                std::mem::swap(&mut b, &mut c);
                normal = -normal;
            }
            let xy = [[a.x, a.y], [b.x, b.y], [c.x, c.y]];
            let slope = if supports_height {
                [-normal.x / normal.z, -normal.y / normal.z]
            } else {
                [0.; 2]
            };
            ensure!(
                slope.iter().all(|v| v.is_finite()),
                "Surface plane cannot be represented in f64"
            );
            triangles.push(Triangle {
                vertices: [a, b, c],
                supports_height,
                xy,
                origin_z: a.z,
                slope,
                normal: if normal.norm_squared() > 0. {
                    normal.normalize()
                } else {
                    Vector3::zeros()
                },
                bounds: Bounds::of(&xy),
                source_index,
            });
        }
        let mut order: Vec<_> = (0..triangles.len()).collect();
        let mut nodes = Vec::new();
        if !order.is_empty() {
            build_bvh(&triangles, &mut order, 0, &mut nodes);
        }
        Ok(Self {
            triangles,
            order,
            nodes,
            coordinate_scale,
            identity: std::sync::Arc::new(()),
        })
    }

    pub(super) fn identity(&self) -> std::sync::Arc<()> {
        self.identity.clone()
    }
    pub(super) fn owns_identity(&self, token: &std::sync::Arc<()>) -> bool {
        std::sync::Arc::ptr_eq(&self.identity, token)
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }
    /// Return the actual positioned source face, not a caller-supplied copy.
    pub fn triangle(&self, index: usize) -> Option<SurfaceTriangle> {
        self.triangles.get(index).map(|triangle| SurfaceTriangle {
            vertices: triangle.vertices,
            triangle_index: triangle.source_index,
        })
    }

    /// Maximum absolute raw XYZ coordinate (at least one), cached for numeric
    /// guards before broad-phase queries. This is not an import-error bound.
    pub fn coordinate_scale(&self) -> f64 {
        self.coordinate_scale
    }

    /// Conservative broad-phase query: results overlap the XY rectangle;
    /// callers perform their own exact cutter/triangle intersection test.
    pub fn triangles_in_box(&self, low: Point2, high: Point2) -> Result<Vec<SurfaceTriangle>> {
        ensure!(
            low.iter().chain(&high).all(|v| v.is_finite())
                && (0..2).all(|axis| low[axis] <= high[axis]),
            "Invalid surface query rectangle"
        );
        let mut output = Vec::new();
        if self.nodes.is_empty() {
            return Ok(output);
        }
        let query = Bounds { low, high };
        let mut stack = vec![0];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index];
            if !node.bounds.overlaps(query) {
                continue;
            }
            if let Some(children) = node.children {
                stack.extend(children);
            } else {
                for &index in &self.order[node.range.clone()] {
                    let triangle = &self.triangles[index];
                    if !triangle.bounds.overlaps(query) {
                        continue;
                    }
                    ensure!(
                        output.len() < MAX_CANDIDATES,
                        "Surface box query exceeds 100000 triangle candidates"
                    );
                    output.push(SurfaceTriangle {
                        vertices: triangle.vertices,
                        triangle_index: triangle.source_index,
                    });
                }
            }
        }
        output.sort_unstable_by_key(|triangle| triangle.triangle_index);
        Ok(output)
    }

    pub fn height(&self, point: Point2) -> Option<SurfaceHit> {
        if !point.iter().all(|v| v.is_finite() && v.abs() <= 1e8) || self.nodes.is_empty() {
            return None;
        }
        let mut stack = vec![0];
        let mut best: Option<SurfaceHit> = None;
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index];
            if !node.bounds.contains(point) {
                continue;
            }
            if let Some(children) = node.children {
                stack.extend(children);
            } else {
                for &index in &self.order[node.range.clone()] {
                    let triangle = &self.triangles[index];
                    if triangle.supports_height
                        && triangle.bounds.contains(point)
                        && triangle.contains(point)
                    {
                        let z = triangle.height(point);
                        if best.as_ref().is_none_or(|hit| {
                            z > hit.z || (z == hit.z && triangle.source_index < hit.triangle_index)
                        }) {
                            best = Some(SurfaceHit {
                                z,
                                triangle_index: triangle.source_index,
                                normal: triangle.normal,
                            });
                        }
                    }
                }
            }
        }
        best
    }

    /// Trace the complete upper envelope over `a + t*(b-a)`, t in [0,1].
    /// Gaps are absent from the result, not interpolated across. A height
    /// discontinuity is represented by adjoining spans with different endpoint
    /// heights. An isolated upper triangle vertex is a zero-length span.
    /// Only selected upper faces are subject to the slope limit.
    pub fn trace_segment(
        &self,
        a: Point2,
        b: Point2,
        max_slope_deg: f64,
    ) -> Result<Vec<SurfaceSpan>> {
        ensure!(
            a.iter().chain(&b).all(|v| v.is_finite() && v.abs() <= 1e8),
            "Surface segment coordinates must be finite and within 100000000 mm"
        );
        ensure!(
            max_slope_deg.is_finite() && (0.0..90.0).contains(&max_slope_deg),
            "Surface slope limit must be in [0,90) degrees"
        );
        if self.nodes.is_empty() {
            return Ok(Vec::new());
        }
        let direction = sub(b, a);
        let mut candidates = Vec::new();
        let mut stack = vec![0];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index];
            if !node.bounds.intersects_segment(a, b) {
                continue;
            }
            if let Some(children) = node.children {
                stack.extend(children);
            } else {
                for &triangle in &self.order[node.range.clone()] {
                    let face = &self.triangles[triangle];
                    if !face.supports_height || !face.bounds.intersects_segment(a, b) {
                        continue;
                    }
                    if let Some([low, high]) = face.segment_interval(a, b) {
                        ensure!(
                            candidates.len() < MAX_CANDIDATES,
                            "Surface segment crosses more than 100000 triangles"
                        );
                        candidates.push(Candidate {
                            triangle,
                            low,
                            high,
                            low_z: face.height(lerp(a, b, low)),
                            slope: face.slope[0] * direction[0] + face.slope[1] * direction[1],
                        });
                    }
                }
            }
        }
        candidates.sort_unstable_by(|a, b| {
            a.low
                .total_cmp(&b.low)
                .then(a.high.total_cmp(&b.high))
                .then(a.triangle.cmp(&b.triangle))
        });
        let mut times = Vec::with_capacity(candidates.len() * 2);
        for candidate in &candidates {
            times.extend([candidate.low, candidate.high]);
        }
        let mut pair_queries = 0;
        for (index, first) in candidates.iter().enumerate() {
            for second in candidates
                .iter()
                .skip(index + 1)
                .take_while(|second| second.low < first.high)
            {
                pair_queries += 1;
                ensure!(
                    pair_queries <= MAX_PAIR_QUERIES,
                    "Surface envelope exceeds its overlapping-sheet intersection budget"
                );
                let low = first.low.max(second.low);
                let high = first.high.min(second.high);
                if low >= high {
                    continue;
                }
                let delta = first.slope - second.slope;
                if delta != 0. {
                    let crossing = low + (second.height(low) - first.height(low)) / delta;
                    if crossing > low && crossing < high {
                        times.push(crossing);
                    }
                }
            }
        }
        times.sort_unstable_by(f64::total_cmp);
        times.dedup();
        let mut next = 0;
        let mut active = Vec::new();
        let mut active_queries = 0;
        let mut spans = Vec::new();
        for interval in times.windows(2) {
            let [low, high] = [interval[0], interval[1]];
            if low == high {
                continue;
            }
            while next < candidates.len() && candidates[next].low <= low {
                active.push(next);
                next += 1;
            }
            active.retain(|&index| candidates[index].high >= high);
            active_queries += active.len();
            ensure!(
                active_queries <= MAX_ACTIVE_QUERIES,
                "Surface envelope exceeds its active-face budget"
            );
            let midpoint = low + (high - low) * 0.5;
            let selected = active.iter().copied().max_by(|&i, &j| {
                candidates[i]
                    .height(midpoint)
                    .total_cmp(&candidates[j].height(midpoint))
                    .then(
                        candidates[i]
                            .height(low)
                            .total_cmp(&candidates[j].height(low)),
                    )
                    .then(
                        candidates[i]
                            .height(high)
                            .total_cmp(&candidates[j].height(high)),
                    )
                    .then(
                        self.triangles[candidates[j].triangle]
                            .source_index
                            .cmp(&self.triangles[candidates[i].triangle].source_index),
                    )
            });
            if let Some(selected) = selected {
                let candidate = &candidates[selected];
                let triangle = &self.triangles[candidate.triangle];
                check_slope(triangle, max_slope_deg, a, direction, midpoint)?;
                spans.push(SurfaceSpan {
                    t0: low,
                    t1: high,
                    z0: candidate.height(low),
                    z1: candidate.height(high),
                    triangle_index: triangle.source_index,
                    normal: triangle.normal,
                });
            }
        }
        // A triangle may touch the query only at one vertex. Such a protrusion
        // cannot be discarded merely because its projected interval is zero.
        let mut isolated: Vec<_> = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.low == c.high)
            .map(|(i, _)| i)
            .collect();
        isolated.sort_unstable_by(|&a, &b| candidates[a].low.total_cmp(&candidates[b].low));
        let mut point_index = 0;
        while point_index < isolated.len() {
            let time = candidates[isolated[point_index]].low;
            let first = point_index;
            while point_index < isolated.len() && candidates[isolated[point_index]].low == time {
                point_index += 1;
            }
            active_queries += spans.len() + point_index - first;
            ensure!(
                active_queries <= MAX_ACTIVE_QUERIES,
                "Surface envelope exceeds its point-event budget"
            );
            // Reuse the clipped interval rather than testing the rounded XY
            // interpolation again: at a vertex, re-evaluation can land one
            // ULP outside the triangle and conceal a real point protrusion.
            let selected = isolated[first..point_index]
                .iter()
                .copied()
                .max_by(|&a, &b| {
                    candidates[a]
                        .height(time)
                        .total_cmp(&candidates[b].height(time))
                        .then(
                            self.triangles[candidates[b].triangle]
                                .source_index
                                .cmp(&self.triangles[candidates[a].triangle].source_index),
                        )
                })
                .unwrap();
            let candidate = &candidates[selected];
            let triangle = &self.triangles[candidate.triangle];
            let hit = SurfaceHit {
                z: candidate.height(time),
                triangle_index: triangle.source_index,
                normal: triangle.normal,
            };
            let adjacent = spans
                .iter()
                .filter(|s| s.t0 <= time && s.t1 >= time)
                .map(|s| {
                    if s.t0 == s.t1 {
                        s.z0
                    } else {
                        s.z0 + (s.z1 - s.z0) * (time - s.t0) / (s.t1 - s.t0)
                    }
                })
                .reduce(f64::max);
            if adjacent.is_none_or(|z| hit.z > z) {
                check_slope(triangle, max_slope_deg, a, direction, time)?;
                spans.push(SurfaceSpan {
                    t0: time,
                    t1: time,
                    z0: hit.z,
                    z1: hit.z,
                    triangle_index: hit.triangle_index,
                    normal: hit.normal,
                });
            }
        }
        spans.sort_unstable_by(|a, b| a.t0.total_cmp(&b.t0).then(a.t1.total_cmp(&b.t1)));
        Ok(spans)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Surface is too steep at X{x:.6} Y{y:.6} ({actual:.6}° exceeds {limit:.6}°)")]
pub struct ExcessSlope {
    pub x: f64,
    pub y: f64,
    pub actual: f64,
    pub limit: f64,
}

fn check_slope(
    triangle: &Triangle,
    limit: f64,
    a: Point2,
    direction: Point2,
    t: f64,
) -> Result<()> {
    ensure!(
        triangle.normal.z + 1e-14 >= limit.to_radians().cos(),
        ExcessSlope {
            x: a[0] + t * direction[0],
            y: a[1] + t * direction[1],
            actual: triangle.normal.z.clamp(-1., 1.).acos().to_degrees(),
            limit,
        }
    );
    Ok(())
}

fn build_bvh(
    triangles: &[Triangle],
    order: &mut [usize],
    base: usize,
    nodes: &mut Vec<Node>,
) -> usize {
    let bounds = order
        .iter()
        .map(|&i| triangles[i].bounds)
        .reduce(Bounds::union)
        .unwrap();
    let index = nodes.len();
    nodes.push(Node {
        bounds,
        range: base..base + order.len(),
        children: None,
    });
    if order.len() > 8 {
        let axis = usize::from(bounds.high[1] - bounds.low[1] > bounds.high[0] - bounds.low[0]);
        let middle = order.len() / 2;
        order.select_nth_unstable_by(middle, |&a, &b| {
            let centre = |i: usize| triangles[i].bounds.low[axis] + triangles[i].bounds.high[axis];
            centre(a).total_cmp(&centre(b)).then(a.cmp(&b))
        });
        let (left, right) = order.split_at_mut(middle);
        let children = [
            build_bvh(triangles, left, base, nodes),
            build_bvh(triangles, right, base + middle, nodes),
        ];
        nodes[index].children = Some(children);
    }
    index
}
fn sub(a: Point2, b: Point2) -> Point2 {
    [a[0] - b[0], a[1] - b[1]]
}
// Shared mesh edges must use exactly the same arithmetic in both adjacent
// faces. Computing from opposite endpoints can round their intersection times
// differently and create a false sub-ULP crack. Canonical coordinates also
// cover STL faces whose equal vertices have different source indices.
fn edge_equation(start: Point2, end: Point2, point: Point2, direction: Point2) -> Point2 {
    let forward = start[0] < end[0] || (start[0] == end[0] && start[1] <= end[1]);
    let (origin, edge, sign) = if forward {
        (start, sub(end, start), 1.)
    } else {
        (end, sub(start, end), -1.)
    };
    [
        cross(edge, sub(point, origin)) * sign,
        cross(edge, direction) * sign,
    ]
}
fn cross(a: Point2, b: Point2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::Point3;
    use parry3d::shape::TriMesh;
    fn model(vertices: Vec<[f32; 3]>, indices: Vec<[u32; 3]>) -> WorkpieceModel {
        WorkpieceModel::with_uniform_stock(
            TriMesh::new(vertices.into_iter().map(Point3::from).collect(), indices),
            0.,
        )
    }
    fn add_rectangle(
        vertices: &mut Vec<[f32; 3]>,
        indices: &mut Vec<[u32; 3]>,
        x0: f32,
        x1: f32,
        z0: f32,
        z1: f32,
    ) {
        let base = vertices.len() as u32;
        vertices.extend([[x0, 0., z0], [x1, 0., z1], [x1, 10., z1], [x0, 10., z0]]);
        indices.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
    }
    #[test]
    fn represented_gap_far_narrower_than_sampling_step_remains_open() {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        add_rectangle(&mut vertices, &mut indices, 0., 4.971, 10., 10.);
        add_rectangle(&mut vertices, &mut indices, 4.972, 10., 10., 10.);
        let envelope = SurfaceEnvelope::from_model(&model(vertices, indices)).unwrap();
        let spans = envelope.trace_segment([1., 5.], [9., 5.], 70.).unwrap();
        assert!(envelope.height([4.9715, 5.]).is_none());
        let covered: f64 = spans.iter().map(|s| s.t1 - s.t0).sum();
        assert!((covered - (1. - (4.972_f32 as f64 - 4.971_f32 as f64) / 8.)).abs() < 1e-13);
        assert!(spans.windows(2).any(|p| p[1].t0 > p[0].t1));
    }
    #[test]
    fn overlap_switches_to_the_upper_sheet_at_the_analytic_crossing() {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        add_rectangle(&mut vertices, &mut indices, 0., 10., 0., 10.);
        add_rectangle(&mut vertices, &mut indices, 0., 10., 10., 0.);
        let envelope = SurfaceEnvelope::from_model(&model(vertices, indices)).unwrap();
        let spans = envelope.trace_segment([1., 3.], [9., 3.], 60.).unwrap();
        assert!((spans.iter().map(|s| s.t1 - s.t0).sum::<f64>() - 1.).abs() < 1e-14);
        assert!(spans.iter().any(|s| s.t0 == 0.5 || s.t1 == 0.5));
        for span in spans {
            let t = (span.t0 + span.t1) * 0.5;
            let expected = (1. + 8. * t).max(9. - 8. * t);
            assert!(((span.z0 + span.z1) * 0.5 - expected).abs() < 1e-12);
        }
        assert_eq!(envelope.height([2., 3.]).unwrap().z, 8.);
    }
    #[test]
    fn triangle_boundary_and_reversed_winding_do_not_make_cracks() {
        let envelope = SurfaceEnvelope::from_model(&model(
            vec![[0., 0., 2.], [10., 0., 2.], [10., 10., 2.], [0., 10., 2.]],
            vec![[0, 2, 1], [0, 2, 3]],
        ))
        .unwrap();
        assert_eq!(envelope.coordinate_scale(), 10.);
        let spans = envelope.trace_segment([0., 0.], [10., 10.], 0.).unwrap();
        assert!((spans.iter().map(|s| s.t1 - s.t0).sum::<f64>() - 1.).abs() < 1e-14);
        assert!(spans
            .iter()
            .all(|s| s.z0 == 2. && s.z1 == 2. && s.normal.z == 1.));
        assert_eq!(envelope.height([5., 5.]).unwrap().triangle_index, 0);
    }
    #[test]
    fn height_jump_is_preserved_and_only_visible_upper_faces_obey_slope_limit() {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        add_rectangle(&mut vertices, &mut indices, 0., 5., 2., 2.);
        add_rectangle(&mut vertices, &mut indices, 5., 10., 4., 4.);
        let envelope = SurfaceEnvelope::from_model(&model(vertices, indices)).unwrap();
        let spans = envelope.trace_segment([1., 3.], [9., 3.], 0.).unwrap();
        assert!(spans
            .windows(2)
            .any(|p| p[0].t1 == p[1].t0 && (p[0].z1 - p[1].z0).abs() == 2.));
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        add_rectangle(&mut vertices, &mut indices, 0., 10., 0., 100.);
        let steep = SurfaceEnvelope::from_model(&model(vertices.clone(), indices.clone())).unwrap();
        assert!(steep.trace_segment([1., 3.], [9., 3.], 70.).is_err());
        add_rectangle(&mut vertices, &mut indices, 0., 10., 200., 200.);
        let hidden = SurfaceEnvelope::from_model(&model(vertices, indices)).unwrap();
        assert!(hidden.trace_segment([1., 3.], [9., 3.], 0.).is_ok());
    }
    #[test]
    fn vertical_faces_do_not_invent_support_and_vertex_protrusions_are_recorded() {
        let vertical = SurfaceEnvelope::from_model(&model(
            vec![[0., 0., 0.], [0., 0., 10.], [0., 10., 10.]],
            vec![[0, 1, 2]],
        ))
        .unwrap();
        assert_eq!(vertical.triangle_count(), 1);
        let contacts = vertical.triangles_in_box([-0.1, 4.], [0.1, 6.]).unwrap();
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].triangle_index, 0);
        assert_eq!(
            vertical
                .triangles_in_box([-2e8, -2e8], [2e8, 2e8])
                .unwrap()
                .len(),
            1
        );
        assert!(vertical.height([0., 5.]).is_none());
        assert!(vertical
            .trace_segment([-1., 5.], [1., 5.], 70.)
            .unwrap()
            .is_empty());
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        add_rectangle(&mut vertices, &mut indices, 0., 10., 0., 0.);
        vertices.extend([[5., 5., 3.], [4., 6., 3.], [6., 6., 3.]]);
        indices.push([4, 5, 6]);
        let envelope = SurfaceEnvelope::from_model(&model(vertices, indices)).unwrap();
        let spans = envelope.trace_segment([1., 5.], [9., 5.], 0.).unwrap();
        assert!(spans
            .iter()
            .any(|s| s.t0 == 0.5 && s.t1 == 0.5 && s.z0 == 3.));
    }
    #[test]
    fn spatial_queries_cross_dense_mesh_without_a_quadratic_all_faces_scan() {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for y in 0..80 {
            for x in 0..80 {
                let base = vertices.len() as u32;
                vertices.extend([
                    [x as f32, y as f32, 1.],
                    [x as f32 + 1., y as f32, 1.],
                    [x as f32 + 1., y as f32 + 1., 1.],
                    [x as f32, y as f32 + 1., 1.],
                ]);
                indices.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
            }
        }
        let envelope = SurfaceEnvelope::from_model(&model(vertices, indices)).unwrap();
        let spans = envelope
            .trace_segment([0.1, 0.3], [79.7, 79.1], 0.)
            .unwrap();
        assert!((spans.iter().map(|s| s.t1 - s.t0).sum::<f64>() - 1.).abs() < 1e-13);
        assert!(spans.iter().all(|s| s.z0 == 1. && s.z1 == 1.));
    }
    #[test]
    fn shared_edges_with_arbitrary_queries_and_large_translation_have_identical_roots() {
        let (x, y, z) = (1_000_000_f32, -2_000_000_f32, 1_000_000_f32);
        let envelope = SurfaceEnvelope::from_model(&model(
            vec![
                [x, y, z],
                [x + 16., y, z],
                [x + 16., y + 8., z],
                [x, y + 8., z],
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        ))
        .unwrap();
        assert_eq!(envelope.coordinate_scale(), 2_000_000.);
        for i in 0..100 {
            let a = [
                x as f64 + 0.013714159 * i as f64 + 0.012345,
                y as f64 + 0.3718281 + (i % 17) as f64 * 0.017134,
            ];
            let b = [
                x as f64 + 14.987654,
                y as f64 + 6.7182818 + (i % 13) as f64 * 0.0314159,
            ];
            let spans = envelope.trace_segment(a, b, 0.).unwrap();
            assert_eq!(spans.first().unwrap().t0, 0.);
            assert_eq!(spans.last().unwrap().t1, 1.);
            for pair in spans.windows(2) {
                assert_eq!(
                    pair[0].t1, pair[1].t0,
                    "false shared-edge crack for {a:?} -> {b:?}"
                );
            }
            assert!((spans.iter().map(|s| s.t1 - s.t0).sum::<f64>() - 1.).abs() < 1e-14);
        }
    }
    #[test]
    fn smallest_representable_source_gap_at_large_translation_is_not_bridged() {
        let (x, y) = (1_000_000_f32, -2_000_000_f32);
        let vertices = vec![
            [x, y, 1.],
            [x + 4., y, 1.],
            [x + 4., y + 8., 1.],
            [x, y + 8., 1.],
            [x + 4.0625, y, 1.],
            [x + 8., y, 1.],
            [x + 8., y + 8., 1.],
            [x + 4.0625, y + 8., 1.],
        ];
        let envelope = SurfaceEnvelope::from_model(&model(
            vertices,
            vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
        ))
        .unwrap();
        let scan_y = y as f64 + std::f64::consts::PI;
        let a = [x as f64 + 0.012345, scan_y];
        let b = [x as f64 + 7.987654, scan_y];
        let spans = envelope.trace_segment(a, b, 0.).unwrap();
        let gap = spans
            .windows(2)
            .map(|p| (p[1].t0 - p[0].t1).max(0.))
            .sum::<f64>();
        assert!((gap * (b[0] - a[0]) - 0.0625).abs() < 1e-12);
        assert!(envelope.height([x as f64 + 4.03125, scan_y]).is_none());
    }
}
