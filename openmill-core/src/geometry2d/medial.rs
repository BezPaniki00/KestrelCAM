//! Segment-site Voronoi medial axis for outline V-carving. Curved edges are
//! reconstructed as parabolas, not replaced by endpoint chords. Quantization
//! and interpolation each receive a fraction of the requested tolerance.
use super::{distance, lerp, sub, Point2, Region2};
use anyhow::{ensure, Context, Result};
use boostvoronoi::prelude::{Builder, Cell};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum VCarveError {
    #[error("The V-bit leaves {area:.6} mm² of floor unreachable within tolerance. Use a sharper or smaller engraving bit.")]
    UnreachableFloor { area: f64 },
    #[error("The outline needs {required:.6} mm of depth, beyond the operation limit of {limit:.6} mm. Choose a wider V angle or enable a flat bottom within the limit.")]
    OperationDepth { required: f64, limit: f64 },
    #[error("The outline needs {required:.6} mm of depth but the cutting length is {limit:.6} mm. Choose a longer cutting edge or a shallower flat bottom.")]
    FluteDepth { required: f64, limit: f64 },
    #[error("The outline needs {required:.6} mm of depth but this V-bit reaches its full diameter at {limit:.6} mm. Choose a larger diameter or a shallower flat bottom.")]
    DiameterDepth { required: f64, limit: f64 },
    #[error("The V-bit flat tip (Ø{tip:.4} mm) cannot reach the full outline. It does not fit anywhere inside it. Use a smaller tip or widen the design.")]
    NoTipFit { tip: f64 },
    #[error("The V-bit flat tip (Ø{tip:.4} mm) cannot reach the full outline within {tolerance:.6} mm. Use a sharper tip or round the narrow corners.")]
    IncompleteOutline { tip: f64, tolerance: f64 },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct VBit {
    pub included_angle_deg: f64,
    pub tip_diameter: f64,
    pub diameter: f64,
    pub flute_length: f64,
}
impl VBit {
    pub fn from_tool(tool: &crate::Tool) -> Result<Self> {
        let crate::ToolShape::ChamferMill {
            tip_diameter,
            diameter,
            taper_angle,
            flute_length,
        } = tool.shape
        else {
            anyhow::bail!("Outline V-Carve requires a Chamfer / V engraving bit")
        };
        let bit = Self {
            included_angle_deg: taper_angle,
            tip_diameter,
            diameter,
            flute_length,
        };
        bit.validate()?;
        Ok(bit)
    }
    pub fn validate(self) -> Result<()> {
        ensure!(
            [
                self.included_angle_deg,
                self.tip_diameter,
                self.diameter,
                self.flute_length
            ]
            .into_iter()
            .all(f64::is_finite),
            "V-bit geometry must be finite"
        );
        ensure!(
            self.included_angle_deg > 0. && self.included_angle_deg < 180.,
            "V-bit included angle must be in (0, 180) degrees"
        );
        ensure!(
            self.tip_diameter >= 0. && self.diameter > self.tip_diameter && self.flute_length > 0.,
            "Invalid V-bit diameters or flute length"
        );
        Ok(())
    }
    pub fn tangent(self) -> f64 {
        (self.included_angle_deg.to_radians() * 0.5).tan()
    }
    pub fn depth_for_radius(self, radius: f64) -> f64 {
        ((radius - self.tip_diameter * 0.5) / self.tangent()).max(0.)
    }
    pub fn radius_at_depth(self, depth: f64) -> f64 {
        self.tip_diameter * 0.5 + depth * self.tangent()
    }
    pub fn depth_limit(self) -> f64 {
        self.flute_length
            .min(self.depth_for_radius(self.diameter * 0.5))
    }

    /// Full-depth engraving cannot silently turn into a flat-bottom cut.
    /// Only allow roundoff in the trigonometric calculation (e.g. tan 45°).
    fn check_full_depth(self, required: f64, max_depth: f64) -> Result<()> {
        let exceeds = |limit: f64| required > limit + 32. * f64::EPSILON * limit;
        if exceeds(max_depth) {
            return Err(VCarveError::OperationDepth {
                required,
                limit: max_depth,
            }
            .into());
        }
        let limit = self.depth_limit();
        if exceeds(limit) {
            return Err(if limit == self.flute_length {
                VCarveError::FluteDepth { required, limit }
            } else {
                VCarveError::DiameterDepth { required, limit }
            }
            .into());
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct MedialSettings {
    pub tolerance_mm: f64,
    pub sample_step_mm: f64,
    pub max_depth_mm: f64,
    pub flat_depth_mm: Option<f64>,
}
impl Default for MedialSettings {
    fn default() -> Self {
        Self {
            tolerance_mm: 0.01,
            sample_step_mm: 0.5,
            max_depth_mm: 5.,
            flat_depth_mm: None,
        }
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DepthPoint {
    pub xy: Point2,
    pub depth: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DepthPolyline {
    pub points: Vec<DepthPoint>,
}
#[derive(Debug, Clone)]
pub struct MedialSolution {
    pub paths: Vec<DepthPolyline>,
    pub required_depth_mm: f64,
    pub clipped_tip_branches: usize,
    pub grid_mm: f64,
}

#[derive(Clone, Copy)]
enum EdgeCurve {
    Line(Point2, Point2),
    Parabola {
        endpoints: [Point2; 2],
        origin: Point2,
        u: Point2,
        n: Point2,
        focus_x: f64,
        focus_y: f64,
        x0: f64,
        x1: f64,
    },
}
impl EdgeCurve {
    fn point(self, t: f64) -> Point2 {
        match self {
            Self::Line(a, _) if t == 0. => a,
            Self::Line(_, b) if t == 1. => b,
            Self::Line(a, b) => lerp(a, b, t),
            Self::Parabola { endpoints, .. } if t == 0. => endpoints[0],
            Self::Parabola { endpoints, .. } if t == 1. => endpoints[1],
            Self::Parabola {
                origin,
                u,
                n,
                focus_x,
                focus_y,
                x0,
                x1,
                ..
            } => {
                let x = x0 + (x1 - x0) * t;
                let y = ((x - focus_x).powi(2) + focus_y * focus_y) / (2. * focus_y);
                [
                    origin[0] + x * u[0] + y * n[0],
                    origin[1] + x * u[1] + y * n[1],
                ]
            }
        }
    }
}

pub fn vcarve_medial(
    region: &Region2,
    bit: VBit,
    settings: MedialSettings,
) -> Result<MedialSolution> {
    bit.validate()?;
    ensure!(
        settings.tolerance_mm.is_finite()
            && settings.tolerance_mm >= 1e-6
            && settings.sample_step_mm.is_finite()
            && settings.sample_step_mm > 0.,
        "Invalid V-carve tolerance or sample spacing"
    );
    ensure!(
        settings.max_depth_mm.is_finite() && settings.max_depth_mm > 0.,
        "V-carve depth limit must be positive"
    );
    if let Some(flat) = settings.flat_depth_mm {
        ensure!(
            flat.is_finite()
                && flat > 0.
                && flat <= settings.max_depth_mm
                && flat <= bit.depth_limit(),
            "Flat depth exceeds V-bit geometry or operation depth limit"
        );
    }
    let (low, high) = region.bounds().context("V-carve region is empty")?;
    let origin = lerp(low, high, 0.5);
    let grid = settings.tolerance_mm * 0.025 * bit.tangent().min(1.);
    ensure!(
        low.into_iter()
            .chain(high)
            .all(|coordinate| coordinate.abs() * f64::EPSILON * 16. <= settings.tolerance_mm * 0.1),
        "Coordinate origin exceeds the f64 precision budget; move vectors closer to zero"
    );
    let quantize = |point: Point2| -> Result<[i64; 2]> {
        let q = [
            ((point[0] - origin[0]) / grid).round(),
            ((point[1] - origin[1]) / grid).round(),
        ];
        ensure!(
            q.iter().all(|v| v.abs() <= 1_000_000_000.),
            "V-carve extent is too large for this tolerance"
        );
        Ok([q[0] as i64, q[1] as i64])
    };
    let decode = |p: [i64; 2]| {
        [
            p[0] as f64 * grid + origin[0],
            p[1] as f64 * grid + origin[1],
        ]
    };
    let mut segments = Vec::new();
    let mut quantized_rings = Vec::new();
    for ring in &region.rings {
        let q = ring
            .iter()
            .copied()
            .map(quantize)
            .collect::<Result<Vec<_>>>()?;
        for (a, b) in q.iter().zip(q.iter().cycle().skip(1)).take(q.len()) {
            ensure!(
                a != b,
                "A vector feature collapses at the V-carve quantization grid"
            );
            segments.push([a[0], a[1], b[0], b[1]]);
        }
        quantized_rings.push(q.into_iter().map(decode).collect());
    }
    // A collapsed gap/intersection must fail before invoking the Voronoi
    // library, whose input contract excludes intersecting segments.
    Region2::new(quantized_rings, settings.tolerance_mm)?;
    let diagram = Builder::<i64>::default()
        .with_segments(segments.iter())?
        .build()
        .context("Construct outline medial axis")?;
    let site_point = |cell: &Cell| -> Result<Point2> {
        let segment = segments
            .get(cell.source_index().usize())
            .context("Invalid Voronoi source")?;
        Ok(if cell.contains_segment_endpoint() {
            decode([segment[2], segment[3]])
        } else {
            decode([segment[0], segment[1]])
        })
    };
    let mut paths = Vec::new();
    let mut required_depth: f64 = 0.;
    let depth_cap = settings
        .flat_depth_mm
        .unwrap_or_else(|| settings.max_depth_mm.min(bit.depth_limit()));
    let mut clipped = 0;
    let mut total_points = 0;
    for edge in diagram.edges() {
        crate::toolpath::cancellation::checkpoint()?;
        if !edge.is_primary() || edge.id().usize() > edge.twin()?.usize() {
            continue;
        }
        let Some(v0) = edge.vertex0() else { continue };
        let Some(v1) = diagram.edge_get_vertex1(edge.id())? else {
            continue;
        };
        let a = diagram.vertex(v0)?;
        let b = diagram.vertex(v1)?;
        let a = [a.x() * grid + origin[0], a.y() * grid + origin[1]];
        let b = [b.x() * grid + origin[0], b.y() * grid + origin[1]];
        if distance(a, b) < grid * 0.1 {
            continue;
        }
        let curve = if edge.is_curved() {
            let c0 = diagram.cell(edge.cell()?)?;
            let c1 = diagram.cell(diagram.edge(edge.twin()?)?.cell()?)?;
            let (focus_cell, line_cell) = if c0.contains_point() {
                (c0, c1)
            } else {
                (c1, c0)
            };
            ensure!(
                focus_cell.contains_point() && line_cell.contains_segment(),
                "Unexpected curved Voronoi edge"
            );
            let focus = site_point(focus_cell)?;
            let source = segments[line_cell.source_index().usize()];
            let start = decode([source[0], source[1]]);
            let end = decode([source[2], source[3]]);
            let d = sub(end, start);
            let length = distance(start, end);
            let u = [d[0] / length, d[1] / length];
            let n = [-u[1], u[0]];
            let dot = |p: Point2, axis: Point2| {
                let d = sub(p, start);
                d[0] * axis[0] + d[1] * axis[1]
            };
            let fy = dot(focus, n);
            ensure!(fy.abs() > grid * 0.1, "Degenerate parabolic medial edge");
            EdgeCurve::Parabola {
                endpoints: [a, b],
                origin: start,
                u,
                n,
                focus_x: dot(focus, u),
                focus_y: fy,
                x0: dot(a, u),
                x1: dot(b, u),
            }
        } else {
            EdgeCurve::Line(a, b)
        };
        if !region.contains(curve.point(0.5)) {
            continue;
        }
        let mut samples = vec![(
            0.,
            curve.point(0.),
            region.boundary_distance(curve.point(0.)),
        )];
        sample_edge(
            curve,
            region,
            settings,
            bit.tangent().min(1.),
            0.,
            1.,
            0,
            &mut samples,
        )?;
        let tip = bit.tip_diameter * 0.5;
        let mut piece = Vec::new();
        for pair in samples.windows(2) {
            let (mut t0, _, r0) = pair[0];
            let (mut t1, _, r1) = pair[1];
            required_depth = required_depth
                .max(bit.depth_for_radius(r0))
                .max(bit.depth_for_radius(r1));
            if r0 < tip && r1 < tip {
                clipped += 1;
                if piece.len() > 1 {
                    paths.push(DepthPolyline {
                        points: std::mem::take(&mut piece),
                    });
                } else {
                    piece.clear();
                }
                continue;
            }
            if (r0 < tip) != (r1 < tip) {
                let mut lo = t0;
                let mut hi = t1;
                for _ in 0..48 {
                    let mid = (lo + hi) * 0.5;
                    let fits = region.boundary_distance(curve.point(mid)) >= tip;
                    if fits == (r0 >= tip) {
                        lo = mid
                    } else {
                        hi = mid
                    }
                }
                if r0 < tip {
                    t0 = (lo + hi) * 0.5
                } else {
                    t1 = (lo + hi) * 0.5
                }
                clipped += 1;
            }
            let point = |t: f64| {
                let xy = curve.point(t);
                let required = bit.depth_for_radius(region.boundary_distance(xy));
                DepthPoint {
                    xy,
                    depth: required.min(depth_cap),
                }
            };
            let first = point(t0);
            let last = point(t1);
            if piece.is_empty() {
                piece.push(first);
            } else if distance(piece.last().unwrap().xy, first.xy) > grid {
                if piece.len() > 1 {
                    paths.push(DepthPolyline {
                        points: std::mem::take(&mut piece),
                    });
                } else {
                    piece.clear();
                }
                piece.push(first);
            }
            append_safe_segment(region, bit, settings, first, last, 0, &mut piece)?;
            total_points += 1;
            ensure!(
                total_points <= 500_000,
                "Medial axis exceeds V-carve point budget"
            );
        }
        if piece.len() > 1 {
            paths.push(DepthPolyline { points: piece });
        }
    }
    ensure!(
        !paths.is_empty(),
        "No region is reachable with this V-bit tip diameter"
    );
    if settings.flat_depth_mm.is_none() {
        bit.check_full_depth(required_depth, settings.max_depth_mm)?;
    }
    ensure!(
        paths.iter().map(|p| p.points.len()).sum::<usize>() <= 500_000,
        "V-carve point budget exceeded"
    );
    Ok(MedialSolution {
        paths,
        required_depth_mm: required_depth,
        clipped_tip_branches: clipped,
        grid_mm: grid,
    })
}

fn sample_edge(
    curve: EdgeCurve,
    region: &Region2,
    settings: MedialSettings,
    angle_factor: f64,
    t0: f64,
    t1: f64,
    depth: usize,
    output: &mut Vec<(f64, Point2, f64)>,
) -> Result<()> {
    let a = curve.point(t0);
    let b = curve.point(t1);
    let mid = (t0 + t1) * 0.5;
    let p = curve.point(mid);
    let ra = region.boundary_distance(a);
    let rb = region.boundary_distance(b);
    let rm = region.boundary_distance(p);
    let error = distance(p, lerp(a, b, 0.5)).max((rm - (ra + rb) * 0.5).abs());
    if error <= settings.tolerance_mm * 0.1 * angle_factor
        && distance(a, b) <= settings.sample_step_mm
    {
        output.push((t1, b, rb));
        return Ok(());
    }
    ensure!(
        depth < 28 && output.len() < 500_000,
        "Medial edge exceeds subdivision budget"
    );
    sample_edge(
        curve,
        region,
        settings,
        angle_factor,
        t0,
        mid,
        depth + 1,
        output,
    )?;
    sample_edge(
        curve,
        region,
        settings,
        angle_factor,
        mid,
        t1,
        depth + 1,
        output,
    )
}

fn append_safe_segment(
    region: &Region2,
    bit: VBit,
    settings: MedialSettings,
    a: DepthPoint,
    b: DepthPoint,
    level: usize,
    output: &mut Vec<DepthPoint>,
) -> Result<()> {
    ensure!(
        output.len() < 500_000,
        "V-carve branch exceeds point budget"
    );
    if swept_disk_fits(
        region,
        a.xy,
        b.xy,
        bit.radius_at_depth(a.depth),
        bit.radius_at_depth(b.depth),
        settings.tolerance_mm * 0.5,
    ) {
        output.push(b);
        return Ok(());
    }
    ensure!(
        level < 20,
        "Cannot approximate V-carve without crossing an outline"
    );
    let xy = lerp(a.xy, b.xy, 0.5);
    let available = region.signed_distance(xy);
    ensure!(
        available + settings.tolerance_mm >= bit.tip_diameter * 0.5,
        "V-bit tip crosses an outline"
    );
    let depth = bit
        .depth_for_radius(available.max(0.))
        .min((a.depth + b.depth) * 0.5);
    let middle = DepthPoint { xy, depth };
    append_safe_segment(region, bit, settings, a, middle, level + 1, output)?;
    append_safe_segment(region, bit, settings, middle, b, level + 1, output)
}

/// Exact test for a linearly varying disk radius swept along a straight
/// segment. For each boundary edge, distance²-radius² is piecewise quadratic;
/// check interval endpoints and every interior quadratic minimum.
pub fn swept_disk_fits(
    region: &Region2,
    a: Point2,
    b: Point2,
    r0: f64,
    r1: f64,
    tolerance: f64,
) -> bool {
    if [a, b]
        .iter()
        .flatten()
        .chain([&r0, &r1, &tolerance])
        .any(|v| !v.is_finite())
        || r0 < 0.
        || r1 < 0.
        || tolerance < 0.
    {
        return false;
    }
    if region.signed_distance(lerp(a, b, 0.5)) < -tolerance {
        return false;
    }
    let travel = sub(b, a);
    let dr = r1 - r0;
    for (c, d) in region.segments() {
        let edge = sub(d, c);
        let len = edge[0] * edge[0] + edge[1] * edge[1];
        let ac = sub(a, c);
        let u0 = (ac[0] * edge[0] + ac[1] * edge[1]) / len;
        let du = (travel[0] * edge[0] + travel[1] * edge[1]) / len;
        let mut breaks = vec![0., 1.];
        if du.abs() > 1e-15 {
            for target in [0., 1.] {
                let t = (target - u0) / du;
                if t > 0. && t < 1. {
                    breaks.push(t);
                }
            }
        }
        if dr.abs() > 1e-15 {
            let t = (tolerance - r0) / dr;
            if t > 0. && t < 1. {
                breaks.push(t);
            }
        }
        breaks.sort_by(f64::total_cmp);
        for interval in breaks.windows(2) {
            let t = (interval[0] + interval[1]) * 0.5;
            let radius = r0 + dr * t - tolerance;
            if radius <= 0. {
                continue;
            }
            let projection = u0 + du * t;
            let (base, delta) = if projection <= 0. {
                (ac, travel)
            } else if projection >= 1. {
                (sub(a, d), travel)
            } else {
                (
                    [ac[0] - edge[0] * u0, ac[1] - edge[1] * u0],
                    [travel[0] - edge[0] * du, travel[1] - edge[1] * du],
                )
            };
            let radius0 = r0 - tolerance;
            let qa = delta[0] * delta[0] + delta[1] * delta[1] - dr * dr;
            let qb = 2. * (base[0] * delta[0] + base[1] * delta[1] - radius0 * dr);
            let qc = base[0] * base[0] + base[1] * base[1] - radius0 * radius0;
            let eval = |t: f64| qa * t * t + qb * t + qc;
            let mut minimum = eval(interval[0]).min(eval(interval[1]));
            if qa > 0. {
                let t = (-qb / (2. * qa)).clamp(interval[0], interval[1]);
                minimum = minimum.min(eval(t));
            }
            if minimum < -1e-10 {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bit(angle: f64, tip: f64) -> VBit {
        VBit {
            included_angle_deg: angle,
            tip_diameter: tip,
            diameter: 20.,
            flute_length: 20.,
        }
    }
    fn region(points: Vec<Point2>) -> Region2 {
        Region2::new(vec![points], 0.002).unwrap()
    }
    #[test]
    fn rectangle_depth_matches_width_for_three_angles_and_flat_tip() {
        let region = region(vec![[0., 0.], [12., 0.], [12., 4.], [0., 4.]]);
        for angle in [60., 90., 120.] {
            for tip in [0., 0.4] {
                let bit = bit(angle, tip);
                let result = vcarve_medial(
                    &region,
                    bit,
                    MedialSettings {
                        tolerance_mm: 0.002,
                        max_depth_mm: 10.,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert!((result.required_depth_mm - bit.depth_for_radius(2.)).abs() < 0.003);
                for path in result.paths {
                    for p in &path.points {
                        assert!(
                            region.signed_distance(p.xy) + 0.003 >= bit.radius_at_depth(p.depth)
                        );
                    }
                    for pair in path.points.windows(2) {
                        assert!(swept_disk_fits(
                            &region,
                            pair[0].xy,
                            pair[1].xy,
                            bit.radius_at_depth(pair[0].depth),
                            bit.radius_at_depth(pair[1].depth),
                            0.002
                        ));
                    }
                }
            }
        }
    }
    #[test]
    fn outline_tolerance_never_relaxes_operation_diameter_or_flute_limits() {
        let slot = region(vec![[0., 0.], [2., 0.], [2., 12.], [0., 12.]]);
        let settings = MedialSettings {
            tolerance_mm: 0.005,
            max_depth_mm: 1.,
            ..Default::default()
        };
        let mut cutter = bit(90., 0.);
        cutter.diameter = 2.;
        let ok = vcarve_medial(&slot, cutter, settings).unwrap();
        let deepest = ok
            .paths
            .iter()
            .flat_map(|p| &p.points)
            .map(|p| p.depth)
            .fold(0., f64::max);
        assert_eq!(deepest, 1.);
        let err = |tool, params| {
            vcarve_medial(&slot, tool, params)
                .unwrap_err()
                .downcast::<VCarveError>()
                .unwrap()
        };
        assert!(matches!(
            err(
                cutter,
                MedialSettings {
                    max_depth_mm: 0.998,
                    ..settings
                }
            ),
            VCarveError::OperationDepth { .. }
        ));
        assert!(matches!(
            err(
                VBit {
                    diameter: 1.996,
                    ..cutter
                },
                settings
            ),
            VCarveError::DiameterDepth { .. }
        ));
        assert!(matches!(
            err(
                VBit {
                    flute_length: 0.998,
                    ..cutter
                },
                settings
            ),
            VCarveError::FluteDepth { .. }
        ));
        let flat = vcarve_medial(
            &slot,
            cutter,
            MedialSettings {
                max_depth_mm: 0.998,
                flat_depth_mm: Some(0.998),
                ..settings
            },
        )
        .unwrap();
        assert!(flat
            .paths
            .iter()
            .flat_map(|p| &p.points)
            .all(|p| p.depth <= 0.998));
    }

    #[test]
    fn shallow_bit_refines_curves_without_changing_the_vector_document() {
        use crate::geometry2d::{Path2, VectorDocument};
        let mut doc = VectorDocument::default();
        let ids = [doc.add(
            "ring",
            vec![
                Path2::ellipse([5., 10.], [3.25; 2]),
                Path2::ellipse([5., 10.], [1.25; 2]),
            ],
        )];
        let original = doc.region(&ids).unwrap();
        for angle in [30., 60., 90., 120.] {
            let bit = bit(angle, 0.2);
            let refined = doc.vcarve_region(&ids, bit, 0.005).unwrap();
            assert!(refined.tolerance_mm < original.tolerance_mm);
            for (p, q) in refined.segments() {
                let r = distance(lerp(p, q, 0.5), [5., 10.]);
                let error = (r - 3.25).abs().min((r - 1.25).abs());
                assert!(error <= 0.005 && error / bit.tangent() <= 0.005);
            }
        }
        assert_eq!(doc.region(&ids).unwrap().rings, original.rings);
    }

    #[test]
    fn wedge_tapers_to_corner_and_respects_depth_limit() {
        let region = region(vec![[0., 0.], [10., 0.], [0., 10.]]);
        let bit = bit(90., 0.);
        let result = vcarve_medial(&region, bit, MedialSettings::default()).unwrap();
        assert!((result.required_depth_mm - (10. - (200_f64).sqrt() / 2.)).abs() < 0.01);
        assert!(result
            .paths
            .iter()
            .flat_map(|p| &p.points)
            .any(|p| p.depth < 0.001));
        assert!(vcarve_medial(
            &region,
            bit,
            MedialSettings {
                max_depth_mm: 1.,
                ..Default::default()
            }
        )
        .is_err());
        let capped = vcarve_medial(
            &region,
            bit,
            MedialSettings {
                max_depth_mm: 1.,
                flat_depth_mm: Some(1.),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(capped
            .paths
            .iter()
            .flat_map(|p| &p.points)
            .all(|p| p.depth <= 1.));
    }
    #[test]
    fn square_hole_produces_safe_curved_branches_without_entering_island() {
        let region = Region2::new(
            vec![
                vec![[0., 0.], [20., 0.], [20., 20.], [0., 20.]],
                vec![[7., 7.], [13., 7.], [13., 13.], [7., 13.]],
            ],
            0.002,
        )
        .unwrap();
        let bit = bit(90., 0.);
        let result = vcarve_medial(
            &region,
            bit,
            MedialSettings {
                tolerance_mm: 0.002,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!result.paths.is_empty());
        for path in result.paths {
            for point in path.points {
                assert!(region.signed_distance(point.xy) >= -0.003);
                assert!((point.depth - region.boundary_distance(point.xy)).abs() < 0.003);
            }
        }
    }
    #[test]
    fn swept_disks_detect_an_island_between_valid_endpoints() {
        let region = Region2::new(
            vec![
                vec![[0., 0.], [20., 0.], [20., 20.], [0., 20.]],
                vec![[9., 3.], [11., 3.], [11., 5.], [9., 5.]],
            ],
            0.001,
        )
        .unwrap();
        assert!(!swept_disk_fits(
            &region,
            [2., 4.],
            [18., 4.],
            0.2,
            0.2,
            0.001
        ));
        assert!(!swept_disk_fits(
            &region,
            [2., 2.],
            [18., 2.],
            1.5,
            1.5,
            0.001
        ));
        assert!(swept_disk_fits(
            &region,
            [2., 1.],
            [18., 1.],
            0.5,
            0.5,
            0.001
        ));
    }
}
