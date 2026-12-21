//! Certified vertical cutter contact against a relief on a triangle mesh.
//! This computes a no-gouge height bound, not a proof of complete machining.
//! Unreachable remaining stock must be assessed separately by the planner.
use super::SurfaceEnvelope;
use crate::{geometry2d::Region2, Tool, ToolShape};
use anyhow::{ensure, Result};
use nalgebra::Point3;
use std::{cmp::Ordering, collections::BinaryHeap};

/// Implementations must enclose every depth in the supplied XY rectangle.
/// Depth is positive material removal, measured vertically from the mesh.
pub trait DepthField {
    fn depth(&self, point: [f64; 2]) -> f64;
    fn bounds(&self, low: [f64; 2], high: [f64; 2]) -> (f64, f64);
    fn point_bounds(&self, point: [f64; 2]) -> (f64, f64) {
        self.bounds(point, point)
    }
    /// Optional search hint for rejection witnesses only. Never restricts
    /// the area that has to be proved covered.
    fn witness_bounds(&self) -> Option<([f64; 2], [f64; 2])> {
        None
    }
    /// Optional values whose barycentric interpolation is an upper bound
    /// over the whole triangle. Three unrelated point bounds are insufficient.
    fn affine_upper(&self, _vertices: [Point3<f64>; 3]) -> Option<[f64; 3]> {
        None
    }
}

/// Ideal sharp-V design field. The actual cutter can have a different angle
/// or a flat tip; its inaccessible residual is not erased from the target.
pub struct VCarveDepthField<'a> {
    pub region: &'a Region2,
    region_bounds: Option<([f64; 2], [f64; 2])>,
    tangent: f64,
    flat_depth: Option<f64>,
    coordinate_scale: f64,
}
impl<'a> VCarveDepthField<'a> {
    pub fn new(
        region: &'a Region2,
        included_angle_deg: f64,
        flat_depth: Option<f64>,
    ) -> Result<Self> {
        ensure!(
            included_angle_deg.is_finite() && included_angle_deg > 0. && included_angle_deg < 180.,
            "Invalid reference V angle"
        );
        if let Some(depth) = flat_depth {
            ensure!(
                depth.is_finite() && depth > 0.,
                "Invalid reference flat depth"
            );
        }
        let tangent = (included_angle_deg.to_radians() * 0.5).tan();
        ensure!(
            tangent.is_finite() && tangent > 0.,
            "Reference V angle is below numerical resolution"
        );
        let coordinate_scale = region
            .rings
            .iter()
            .flatten()
            .flatten()
            .map(|v| v.abs())
            .fold(1., f64::max);
        Ok(Self {
            region,
            region_bounds: region.bounds(),
            tangent,
            flat_depth,
            coordinate_scale,
        })
    }
    fn cap(&self, value: f64) -> f64 {
        value.max(0.).min(self.flat_depth.unwrap_or(f64::INFINITY))
    }
}
impl DepthField for VCarveDepthField<'_> {
    fn witness_bounds(&self) -> Option<([f64; 2], [f64; 2])> {
        self.region_bounds
    }

    fn affine_upper(&self, vertices: [Point3<f64>; 3]) -> Option<[f64; 3]> {
        // Use the SAME boundary segment for all three vertices. Distance
        // to that convex segment dominates interior clearance everywhere
        // and is convex. Clamping individual distances to a flat depth
        // would invalidate the interpolated bound near a floor transition.
        let centre = (vertices[0].coords + vertices[1].coords + vertices[2].coords) / 3.;
        let mut nearest = f64::INFINITY;
        let mut edge = None;
        for ring in &self.region.rings {
            for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                let d = [b[0] - a[0], b[1] - a[1]];
                let norm = d[0] * d[0] + d[1] * d[1];
                if norm <= 0. {
                    continue;
                }
                let t =
                    (((centre.x - a[0]) * d[0] + (centre.y - a[1]) * d[1]) / norm).clamp(0., 1.);
                let dist = (centre.x - a[0] - t * d[0]).hypot(centre.y - a[1] - t * d[1]);
                if dist < nearest {
                    nearest = dist;
                    edge = Some((a, d, norm));
                }
            }
        }
        let (a, d, norm) = edge?;
        Some(vertices.map(|v| {
            let x = v.x - a[0];
            let y = v.y - a[1];
            let t = ((x * d[0] + y * d[1]) / norm).clamp(0., 1.);
            let scale = self.coordinate_scale.max(v.x.abs()).max(v.y.abs());
            ((x - t * d[0]).hypot(y - t * d[1]) + scale * f64::EPSILON * 512.) / self.tangent
        }))
    }

    fn depth(&self, point: [f64; 2]) -> f64 {
        self.cap(self.region.signed_distance(point) / self.tangent)
    }
    fn bounds(&self, low: [f64; 2], high: [f64; 2]) -> (f64, f64) {
        let Some((rlow, rhigh)) = self.region_bounds else {
            return (0., 0.);
        };
        // Every strictly interior point of `region` lies inside the open box
        // (rlow, rhigh). If the query box does not intersect that open box,
        // depth is identically 0 everywhere in [low, high].
        if high[0] <= rlow[0] || low[0] >= rhigh[0] || high[1] <= rlow[1] || low[1] >= rhigh[1] {
            return (0., 0.);
        }
        // Outside `region_bounds`, depth is 0. Clamping the query box to
        // `region_bounds` preserves the exact supremum over [low, high] while
        // preventing long skinny triangles outside the pattern from inflating
        // the circumcircle radius.
        let extends_outside =
            low[0] < rlow[0] || high[0] > rhigh[0] || low[1] < rlow[1] || high[1] > rhigh[1];
        let qlow = [low[0].max(rlow[0]), low[1].max(rlow[1])];
        let qhigh = [high[0].min(rhigh[0]), high[1].min(rhigh[1])];

        let centre = [(qlow[0] + qhigh[0]) * 0.5, (qlow[1] + qhigh[1]) * 0.5];
        let radius = ((qhigh[0] - qlow[0]).hypot(qhigh[1] - qlow[1])) * 0.5 / self.tangent;
        let value = self.region.signed_distance(centre) / self.tangent;
        let scale = qlow
            .iter()
            .chain(&qhigh)
            .map(|v| v.abs())
            .fold(self.coordinate_scale, f64::max);
        let arithmetic =
            scale * f64::EPSILON * 256. / self.tangent + value.abs() * f64::EPSILON * 64.;
        let dlo = if extends_outside {
            0.
        } else {
            self.cap(value - radius - arithmetic)
        };
        // Since `region ⊆ [rlow, rhigh]`, no interior point can be farther from
        // the region boundary than from the outer walls of its own AABB.
        let aabb_clearance = (qhigh[0] - rlow[0])
            .min(rhigh[0] - qlow[0])
            .min(qhigh[1] - rlow[1])
            .min(rhigh[1] - qlow[1])
            .max(0.);
        let aabb_upper = self.cap(aabb_clearance / self.tangent + arithmetic);
        let dhi = self.cap(value + radius + arithmetic).min(aabb_upper);
        (dlo, dhi)
    }
}

#[derive(Debug, Clone, Copy)]
enum ProfileKind {
    Flat,
    Cone {
        tip: f64,
        tangent: f64,
    },
    Ball {
        radius: f64,
    },
    Bull {
        radius: f64,
        corner: f64,
    },
    TaperedBall {
        tip_radius: f64,
        side_tan: f64,
        h_tan: f64,
        r_tan: f64,
    },
}
#[derive(Debug, Clone, Copy)]
pub struct BottomProfile {
    pub radius: f64,
    pub flute_length: f64,
    kind: ProfileKind,
}
impl BottomProfile {
    pub fn from_tool(tool: &Tool) -> Result<Self> {
        let length = tool.shape.flute_length();
        ensure!(
            length.is_finite() && length > 0.,
            "Invalid cutter flute length"
        );
        let nominal = tool.shape.diameter() * 0.5;
        ensure!(
            nominal.is_finite() && nominal > 0.,
            "Invalid cutter diameter"
        );
        let kind = match tool.shape {
            ToolShape::FlatEnd { .. } => ProfileKind::Flat,
            ToolShape::ChamferMill {
                tip_diameter,
                taper_angle,
                ..
            } => {
                ensure!(
                    tip_diameter.is_finite()
                        && tip_diameter >= 0.
                        && tip_diameter < 2. * nominal
                        && taper_angle.is_finite()
                        && taper_angle > 0.
                        && taper_angle < 180.,
                    "Invalid V cutter profile"
                );
                ProfileKind::Cone {
                    tip: tip_diameter * 0.5,
                    tangent: (taper_angle.to_radians() * 0.5).tan(),
                }
            }
            ToolShape::TaperedMill {
                tip_diameter,
                taper_angle,
                ..
            } => {
                ensure!(
                    tip_diameter.is_finite()
                        && tip_diameter >= 0.
                        && taper_angle.is_finite()
                        && taper_angle > 0.
                        && taper_angle < 90.,
                    "Invalid tapered cutter profile"
                );
                ProfileKind::Cone {
                    tip: tip_diameter * 0.5,
                    tangent: taper_angle.to_radians().tan(),
                }
            }
            ToolShape::BallEnd { .. } => ProfileKind::Ball { radius: nominal },
            ToolShape::BullNose { corner_radius, .. } => {
                ensure!(
                    corner_radius.is_finite() && corner_radius > 0. && corner_radius <= nominal,
                    "Invalid bull-nose corner radius"
                );
                ProfileKind::Bull {
                    radius: nominal,
                    corner: corner_radius,
                }
            }
            ToolShape::TaperedBallNose {
                tip_radius,
                side_angle_deg,
                flute_length,
            } => {
                ensure!(
                    tip_radius.is_finite()
                        && tip_radius > 0.
                        && side_angle_deg.is_finite()
                        && side_angle_deg > 0.
                        && side_angle_deg < 85.,
                    "Invalid tapered ball-nose cutter profile"
                );
                let alpha = side_angle_deg.to_radians();
                let h_tan = tip_radius * (1. - alpha.sin());
                let r_tan = tip_radius * alpha.cos();
                ensure!(
                    flute_length > h_tan,
                    "Tapered ball-nose flute length must exceed tangent cap height"
                );
                ProfileKind::TaperedBall {
                    tip_radius,
                    side_tan: alpha.tan(),
                    h_tan,
                    r_tan,
                }
            }
            _ => anyhow::bail!("This cutter has no validated vertical contact profile"),
        };
        if let ProfileKind::Cone { tangent, .. } = kind {
            ensure!(
                tangent.is_finite() && tangent > 0.,
                "Cutter angle is below numerical resolution"
            );
        }
        let radius = tool.shape.cutter_radius_at(length);
        ensure!(
            radius.is_finite() && radius > 0.,
            "Cutter has no finite footprint"
        );
        Ok(Self {
            radius,
            flute_length: length,
            kind,
        })
    }
    /// Lowest cutter material above its tip at radial distance r. The domain
    /// ends at the actual flute radius, which can be less than nominal size.
    pub fn bottom(self, r: f64) -> f64 {
        let r = r.max(0.);
        match self.kind {
            ProfileKind::Flat => 0.,
            ProfileKind::Cone { tip, tangent } => ((r - tip) / tangent).max(0.),
            ProfileKind::Ball { radius } => {
                let r = r.min(radius);
                radius - ((radius - r) * (radius + r)).max(0.).sqrt()
            }
            ProfileKind::Bull { radius, corner } => {
                let d = (r - (radius - corner)).max(0.).min(corner);
                corner - ((corner - d) * (corner + d)).max(0.).sqrt()
            }
            ProfileKind::TaperedBall {
                tip_radius,
                side_tan,
                h_tan,
                r_tan,
            } => {
                if r <= r_tan {
                    let s = r.min(tip_radius);
                    tip_radius - ((tip_radius - s) * (tip_radius + s)).max(0.).sqrt()
                } else {
                    h_tan + (r - r_tan) / side_tan
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ContactSettings {
    pub tolerance_mm: f64,
    pub max_cells: usize,
    pub max_triangles: usize,
}
impl Default for ContactSettings {
    fn default() -> Self {
        Self {
            tolerance_mm: 0.001,
            max_cells: 200_000,
            max_triangles: 100_000,
        }
    }
}
#[derive(Debug, Clone)]
pub struct ContactWitness {
    pub surface_point: Point3<f64>,
    pub target_z: f64,
    pub tip_z: f64,
    pub certified_lower_z: f64,
}
#[derive(Debug, Clone)]
pub struct ContactBounds {
    pub lower_z: f64,
    pub upper_z: f64,
    pub witness: ContactWitness,
    pub examined_cells: usize,
}

pub struct CutterContact<'a> {
    surface: &'a SurfaceEnvelope,
    field: &'a dyn DepthField,
    pub profile: BottomProfile,
    settings: ContactSettings,
}
impl<'a> CutterContact<'a> {
    pub fn new(
        surface: &'a SurfaceEnvelope,
        field: &'a dyn DepthField,
        tool: &Tool,
        settings: ContactSettings,
    ) -> Result<Self> {
        ensure!(
            settings.tolerance_mm.is_finite()
                && settings.tolerance_mm >= 1e-7
                && settings.max_cells > 0
                && settings.max_triangles > 0,
            "Invalid contact accuracy or work budget"
        );
        Ok(Self {
            surface,
            field,
            profile: BottomProfile::from_tool(tool)?,
            settings,
        })
    }
    /// Enclose sup_p [surface_z(p)-design_depth(p)-cutter_bottom(|p-q|)].
    /// The upper result is safe; its conservatism is bounded by tolerance.
    pub fn minimum_tip_height(&self, q: [f64; 2]) -> Result<Option<ContactBounds>> {
        ensure!(
            q.iter().all(|v| v.is_finite() && v.abs() <= 1e8),
            "Invalid cutter centre"
        );
        let numeric = (q[0]
            .abs()
            .max(q[1].abs())
            .max(self.profile.radius)
            .max(self.profile.flute_length)
            .max(self.surface.coordinate_scale())
            .max(1.))
            * f64::EPSILON
            * 256.;
        ensure!(
            numeric < self.settings.tolerance_mm * 0.05,
            "Coordinate precision exceeds contact tolerance"
        );
        let r = self.profile.radius + numeric;
        let triangles = self
            .surface
            .triangles_in_box([q[0] - r, q[1] - r], [q[0] + r, q[1] + r])?;
        ensure!(
            triangles.len() <= self.settings.max_triangles,
            "Contact query exceeds triangle budget"
        );
        let mut heap = BinaryHeap::new();
        let mut serial = 0;
        let mut best: Option<ContactWitness> = None;
        for triangle in triangles {
            if let Some(upper) = self.assess(triangle.vertices, q, numeric, &mut best)? {
                heap.push(Cell {
                    vertices: triangle.vertices,
                    upper,
                    serial,
                });
                serial += 1;
            }
        }
        let Some(mut witness) = best else {
            ensure!(
                heap.is_empty(),
                "Contact footprint lies on a numerically unresolved boundary"
            );
            return Ok(None);
        };
        let mut examined = 0;
        loop {
            let upper = heap
                .peek()
                .map(|c| c.upper)
                .unwrap_or(witness.tip_z)
                .max(witness.tip_z);
            if upper - witness.certified_lower_z <= self.settings.tolerance_mm {
                return Ok(Some(ContactBounds {
                    lower_z: witness.certified_lower_z,
                    upper_z: upper,
                    witness,
                    examined_cells: examined,
                }));
            }
            ensure!(
                examined < self.settings.max_cells,
                "Cutter contact exceeds subdivision budget before proving tolerance"
            );
            let cell = heap.pop().unwrap();
            examined += 1;
            if cell.upper <= witness.certified_lower_z {
                continue;
            }
            let mut edge = 0;
            let mut longest = 0.;
            for i in 0..3 {
                let length = (cell.vertices[(i + 1) % 3] - cell.vertices[i]).norm_squared();
                if length > longest {
                    longest = length;
                    edge = i;
                }
            }
            ensure!(
                longest > numeric * numeric,
                "Cutter contact cannot resolve the requested accuracy"
            );
            let a = cell.vertices[edge];
            let b = cell.vertices[(edge + 1) % 3];
            let c = cell.vertices[(edge + 2) % 3];
            let midpoint = a + (b - a) * 0.5;
            let mut candidate = Some(witness);
            for vertices in [[a, midpoint, c], [midpoint, b, c]] {
                if let Some(upper) = self.assess(vertices, q, numeric, &mut candidate)? {
                    heap.push(Cell {
                        vertices,
                        upper,
                        serial,
                    });
                    serial += 1;
                }
            }
            witness = candidate.unwrap();
        }
    }
    fn assess(
        &self,
        vertices: [Point3<f64>; 3],
        q: [f64; 2],
        numeric: f64,
        best: &mut Option<ContactWitness>,
    ) -> Result<Option<f64>> {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for p in vertices {
            for i in 0..2 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let mut samples = vertices.to_vec();
        samples.push(Point3::from(
            (vertices[0].coords + vertices[1].coords + vertices[2].coords) / 3.,
        ));
        let mut minimum = f64::INFINITY;
        for i in 0..3 {
            let a = vertices[i];
            let b = vertices[(i + 1) % 3];
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let len = dx * dx + dy * dy;
            let t = if len > 0. {
                (((q[0] - a.x) * dx + (q[1] - a.y) * dy) / len).clamp(0., 1.)
            } else {
                0.
            };
            let point = a + (b - a) * t;
            minimum = minimum.min((point.x - q[0]).hypot(point.y - q[1]));
            samples.push(point);
        }
        let a = vertices[0];
        let b = vertices[1];
        let c = vertices[2];
        let determinant = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if determinant != 0. {
            let u = ((q[0] - a.x) * (c.y - a.y) - (q[1] - a.y) * (c.x - a.x)) / determinant;
            let v = ((b.x - a.x) * (q[1] - a.y) - (b.y - a.y) * (q[0] - a.x)) / determinant;
            if u >= 0. && v >= 0. && u + v <= 1. {
                minimum = 0.;
                samples.push(a + (b - a) * u + (c - a) * v);
            }
        }
        if minimum > self.profile.radius + numeric {
            return Ok(None);
        }
        let (depth_low, depth_high) = self.field.bounds(low, high);
        ensure!(
            depth_low.is_finite()
                && depth_high.is_finite()
                && depth_low >= 0.
                && depth_high >= depth_low,
            "Depth field returned invalid bounds"
        );
        for point in samples {
            let radius = (point.x - q[0]).hypot(point.y - q[1]);
            if radius + numeric > self.profile.radius {
                continue;
            }
            let depth = self.field.depth([point.x, point.y]);
            let (point_low, point_high) = self.field.point_bounds([point.x, point.y]);
            ensure!(
                depth.is_finite()
                    && depth >= 0.
                    && point_low.is_finite()
                    && point_high.is_finite()
                    && point_low >= 0.
                    && point_high >= point_low,
                "Depth field returned invalid removal"
            );
            ensure!(
                point_high - point_low < self.settings.tolerance_mm * 0.1,
                "Depth field precision exceeds the contact tolerance budget"
            );
            let target_z = point.z - depth;
            let tip_z = target_z - self.profile.bottom(radius);
            let bottom_upper = self.profile.bottom(radius + numeric);
            let arithmetic = numeric
                + (point.z.abs() + point_high.abs() + bottom_upper.abs()) * f64::EPSILON * 256.;
            ensure!(
                arithmetic < self.settings.tolerance_mm * 0.05,
                "Cutter profile precision exceeds contact tolerance"
            );
            let certified_lower_z = point.z - point_high - bottom_upper - arithmetic;
            if best
                .as_ref()
                .is_none_or(|old| certified_lower_z > old.certified_lower_z)
            {
                *best = Some(ContactWitness {
                    surface_point: point,
                    target_z,
                    tip_z,
                    certified_lower_z,
                });
            }
        }
        let zmax = vertices
            .iter()
            .map(|p| p.z)
            .fold(f64::NEG_INFINITY, f64::max);
        let bottom_lower = self.profile.bottom((minimum - numeric).max(0.));
        let arithmetic =
            numeric + (zmax.abs() + depth_low.abs() + bottom_lower.abs()) * f64::EPSILON * 256.;
        ensure!(
            arithmetic < self.settings.tolerance_mm * 0.05,
            "Contact height precision exceeds tolerance"
        );
        Ok(Some(zmax - depth_low - bottom_lower + arithmetic))
    }
}

#[derive(Debug)]
struct Cell {
    vertices: [Point3<f64>; 3],
    upper: f64,
    serial: usize,
}
impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
    }
}
impl Eq for Cell {}
impl PartialOrd for Cell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Cell {
    fn cmp(&self, other: &Self) -> Ordering {
        self.upper
            .total_cmp(&other.upper)
            .then(self.serial.cmp(&other.serial))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry2d::{Affine2, Path2},
        WorkpieceModel,
    };
    use parry3d::shape::TriMesh;
    struct Constant(f64);
    impl DepthField for Constant {
        fn depth(&self, _: [f64; 2]) -> f64 {
            self.0
        }
        fn bounds(&self, _: [f64; 2], _: [f64; 2]) -> (f64, f64) {
            (self.0, self.0)
        }
    }
    fn plane(slope: f32) -> WorkpieceModel {
        WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    Point3::new(-20., -60., 10. - 20. * slope),
                    Point3::new(30., -60., 10. + 30. * slope),
                    Point3::new(30., 60., 10. + 30. * slope),
                    Point3::new(-20., 60., 10. - 20. * slope),
                ],
                vec![[0, 1, 2], [0, 2, 3]],
            ),
            0.,
        )
    }
    fn vbit() -> Tool {
        let mut tool = Tool::flat_end(1, "V90", 40., 30.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 40.,
            taper_angle: 90.,
            flute_length: 30.,
        };
        tool
    }
    fn check(bounds: ContactBounds, expected: f64, tolerance: f64) {
        assert!(
            bounds.lower_z <= expected + 1e-6 && bounds.upper_z >= expected - 1e-6,
            "{bounds:?}, expected={expected}"
        );
        assert!(bounds.upper_z - bounds.lower_z <= tolerance * 1.00001);
    }
    #[test]
    fn full_tool_contact_on_a_ramp_differs_for_flat_and_sharp_v_tools() {
        let surface = SurfaceEnvelope::from_model(&plane(0.3)).unwrap();
        let field = Constant(0.);
        let settings = ContactSettings {
            tolerance_mm: 0.002,
            ..Default::default()
        };
        check(
            CutterContact::new(
                &surface,
                &field,
                &Tool::flat_end(2, "flat", 4., 10.),
                settings,
            )
            .unwrap()
            .minimum_tip_height([5., 0.])
            .unwrap()
            .unwrap(),
            12.1,
            0.002,
        );
        check(
            CutterContact::new(&surface, &field, &vbit(), settings)
                .unwrap()
                .minimum_tip_height([5., 0.])
                .unwrap()
                .unwrap(),
            11.5,
            0.002,
        );
    }

    #[test]
    fn spherical_toroidal_and_truncated_profiles_match_analytic_plane_contacts() {
        let surface = SurfaceEnvelope::from_model(&plane(0.3)).unwrap();
        let field = Constant(0.);
        let mut ball = Tool::ball_end(1, "ball", 6., 10.);
        let expected_ball = 11.5 + 3. * ((1_f64 + 0.3_f64.powi(2)).sqrt() - 1.);
        check(
            CutterContact::new(
                &surface,
                &field,
                &ball,
                ContactSettings {
                    tolerance_mm: 0.002,
                    ..Default::default()
                },
            )
            .unwrap()
            .minimum_tip_height([5., 0.])
            .unwrap()
            .unwrap(),
            expected_ball,
            0.002,
        );
        ball.shape = ToolShape::BullNose {
            diameter: 6.,
            corner_radius: 1.,
            flute_length: 10.,
        };
        let expected_bull = 11.5 + 0.3 * 2. + ((1_f64 + 0.3_f64.powi(2)).sqrt() - 1.);
        check(
            CutterContact::new(
                &surface,
                &field,
                &ball,
                ContactSettings {
                    tolerance_mm: 0.002,
                    ..Default::default()
                },
            )
            .unwrap()
            .minimum_tip_height([5., 0.])
            .unwrap()
            .unwrap(),
            expected_bull,
            0.002,
        );
        ball.shape = ToolShape::ChamferMill {
            tip_diameter: 0.4,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        check(
            CutterContact::new(
                &surface,
                &field,
                &ball,
                ContactSettings {
                    tolerance_mm: 0.002,
                    ..Default::default()
                },
            )
            .unwrap()
            .minimum_tip_height([5., 0.])
            .unwrap()
            .unwrap(),
            11.5 + 0.3 * 0.2,
            0.002,
        );
    }
    #[test]
    fn vertical_triangle_interior_constrains_the_cone_even_when_vertices_are_far_away() {
        let mut model = plane(0.);
        let mut vertices = model.mesh.vertices().to_vec();
        let mut faces = model.mesh.indices().to_vec();
        let n = vertices.len() as u32;
        vertices.extend([
            Point3::new(1., -100., 20.),
            Point3::new(1., 100., 20.),
            Point3::new(1., 0., -20.),
        ]);
        faces.push([n, n + 1, n + 2]);
        model = WorkpieceModel::with_uniform_stock(TriMesh::new(vertices, faces), 0.);
        let surface = SurfaceEnvelope::from_model(&model).unwrap();
        let field = Constant(0.);
        let settings = ContactSettings {
            tolerance_mm: 0.002,
            ..Default::default()
        };
        check(
            CutterContact::new(&surface, &field, &vbit(), settings)
                .unwrap()
                .minimum_tip_height([0., 0.])
                .unwrap()
                .unwrap(),
            19.,
            0.002,
        );
    }
    #[test]
    fn mapped_v_target_on_slope_needs_lift_and_does_not_claim_complete_cutting() {
        let surface = SurfaceEnvelope::from_model(&plane(0.3)).unwrap();
        let ring = Path2::rectangle(0., -50., 10., 100.)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.001).unwrap();
        let field = VCarveDepthField::new(&region, 90., None).unwrap();
        let result = CutterContact::new(
            &surface,
            &field,
            &vbit(),
            ContactSettings {
                tolerance_mm: 0.003,
                ..Default::default()
            },
        )
        .unwrap()
        .minimum_tip_height([5., 0.])
        .unwrap()
        .unwrap();
        // The naive shifted centre tip would be 6.5 and would gouge uphill.
        check(result.clone(), 8., 0.003);
        // Staying above the compensated contact avoids a gouge, but the
        // single centre pose alone leaves approximately 1.5 mm of material.
        // This does not rule out removal by additional moves or another tool.
        use crate::surface::residual_witness::{
            prove_residual_at_point, ResidualSweep, ResidualWitnessCheck, ResidualWitnessSettings,
        };
        let tip = Point3::new(5., 0., result.upper_z);
        let witness = prove_residual_at_point(
            [5., 0.],
            11.5,
            6.5,
            &[ResidualSweep {
                start: tip,
                end: tip,
                profile: BottomProfile::from_tool(&vbit()).unwrap(),
            }],
            ResidualWitnessSettings {
                allowed_residual_mm: 0.1,
                max_cells: 100,
            },
        )
        .unwrap();
        match witness {
            ResidualWitnessCheck::Proven {
                residual_lower_mm, ..
            } => {
                assert!(residual_lower_mm > 1.49 && residual_lower_mm < 1.51);
            }
            other => panic!("Expected remaining stock after compensated pose: {other:?}"),
        }
    }
    #[test]
    fn flat_clearing_uses_its_complete_footprint_and_depth_cap() {
        let surface = SurfaceEnvelope::from_model(&plane(0.)).unwrap();
        let ring = Path2::rectangle(-15., -15., 30., 30.)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.001).unwrap();
        let field = VCarveDepthField::new(&region, 90., Some(0.5)).unwrap();
        check(
            CutterContact::new(
                &surface,
                &field,
                &Tool::flat_end(2, "flat", 4., 10.),
                Default::default(),
            )
            .unwrap()
            .minimum_tip_height([0., 0.])
            .unwrap()
            .unwrap(),
            9.5,
            0.001,
        );
    }
    #[test]
    fn actual_flute_radius_and_work_budget_are_enforced() {
        let mut tool = vbit();
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 40.,
            taper_angle: 90.,
            flute_length: 0.5,
        };
        assert!((BottomProfile::from_tool(&tool).unwrap().radius - 0.5).abs() < 1e-12);
        let surface = SurfaceEnvelope::from_model(&plane(0.3)).unwrap();
        let field = Constant(0.);
        let result = CutterContact::new(
            &surface,
            &field,
            &Tool::flat_end(2, "flat", 4., 10.),
            ContactSettings {
                tolerance_mm: 1e-7,
                max_cells: 1,
                ..Default::default()
            },
        )
        .unwrap()
        .minimum_tip_height([5., 0.]);
        assert!(result.unwrap_err().to_string().contains("budget"));
    }

    #[test]
    fn acute_angle_and_large_vector_coordinates_cannot_hide_field_uncertainty() {
        let ring = Path2::rectangle(-1e8, -1e8, 2e8, 2e8)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.001).unwrap();
        assert!(VCarveDepthField::new(&region, f64::from_bits(1), None).is_err());
        let field = VCarveDepthField::new(&region, 1e-8, None).unwrap();
        let (low, high) = field.point_bounds([0., 0.]);
        assert!(high - low > 0.001);
        let surface = SurfaceEnvelope::from_model(&plane(0.)).unwrap();
        let error = CutterContact::new(&surface, &field, &vbit(), ContactSettings::default())
            .unwrap()
            .minimum_tip_height([0., 0.])
            .unwrap_err();
        assert!(error.to_string().contains("precision"), "{error:#}");
    }

    #[test]
    fn region_aabb_clamping_zeroes_disjoint_skinny_boxes_and_keeps_bounds_sound() {
        let ring = Path2::rectangle(19., 10., 2., 2.)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.001).unwrap();
        let field = VCarveDepthField::new(&region, 90., Some(1.)).unwrap();

        // Skinny boxes outside or touching only the region boundary have 0 depth everywhere,
        // even though their circumcircle extends past the boundary.
        assert_eq!(field.bounds([19., 0.], [21., 10.]), (0., 0.));
        assert_eq!(field.bounds([19., 12.1], [21., 20.]), (0., 0.));
        assert_eq!(field.bounds([19., 20.], [21., 40.]), (0., 0.));

        // Partially overlapping box stays sound for every point in the box and stays tighter
        // near the boundary than a full-box circumcircle would.
        let (dlo, dhi) = field.bounds([19., 0.], [21., 10.05]);
        assert_eq!(dlo, 0.);
        assert!(dhi < 0.9, "clamped upper bound should be tight, got {dhi}");
        for ix in 0..=20 {
            for iy in 0..=20 {
                let p = [19. + 2. * ix as f64 / 20., 10.05 * iy as f64 / 20.];
                let d = field.depth(p);
                assert!(
                    d >= dlo - 1e-12 && d <= dhi + 1e-12,
                    "point {p:?} depth {d} outside [{dlo}, {dhi}]"
                );
            }
        }
    }

    #[test]
    fn tapered_ball_nose_bottom_profile_inverts_cutter_radius_and_contacts_slope() {
        let tool = Tool::tapered_ball_nose(7, "TBN R1 10deg", 1.0, 10.0, 20.0);
        let profile = BottomProfile::from_tool(&tool).unwrap();
        for i in 0..=40 {
            let h = i as f64 * 0.25;
            let r = tool.shape.cutter_radius_at(h);
            let inv_h = profile.bottom(r);
            assert!(
                (inv_h - h).abs() < 1e-9,
                "at h={h}, r={r}, got bottom(r)={inv_h}"
            );
        }
        let surface = SurfaceEnvelope::from_model(&plane(0.5)).unwrap();
        let tip = CutterContact::new(&surface, &Constant(0.0), &tool, ContactSettings::default())
            .unwrap()
            .minimum_tip_height([0.0, 0.0])
            .unwrap()
            .expect("contact bounds on slope")
            .upper_z;
        let expected = 10.0 + (1.25_f64.sqrt() - 1.0);
        assert!(
            (tip - expected).abs() <= 0.002 && tip >= expected - 1e-6,
            "expected tip height near {expected}, got {tip}"
        );
    }
}
