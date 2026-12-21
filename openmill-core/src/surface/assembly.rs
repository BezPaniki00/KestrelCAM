//! Continuous, fixed-+Z checks of the non-cutting tool assembly.
//!
//! A shank/holder segment is a finite convex axial frustum. Its sweep over a
//! linear tip move is the Minkowski sum with that move. Support-plane bounds
//! therefore check the complete motion and complete triangle interiors, rather
//! than sampling mesh vertices or animation poses. Inconclusive numerical
//! contact is an error, never a clear result.
//!
//! `Tool::overall_length` is documented tip-to-holder-face, whereas the legacy
//! `tool::holder_collision` places the holder at the flute end. The caller must
//! choose the convention explicitly; loading old data must not silently change
//! its assembly origin. The bare shank is checked under either convention.
use super::envelope::SurfaceTriangle;
use crate::{Fixture, FixtureShape, Tool};
use anyhow::{bail, ensure, Context, Result};
use nalgebra::{Isometry3, Matrix3, Point3, UnitQuaternion, Vector3};

pub use crate::tool::HolderOrigin;

/// Spatial envelope of a move. G0 may be non-coordinated on a controller,
/// so an axis-aligned box is a conservative alternative to a line segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionEnvelope {
    Linear,
    AxisAlignedBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssemblyPart {
    Cutter,
    Shank,
    HolderSegment(usize),
}

impl std::fmt::Display for AssemblyPart {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cutter => out.write_str("cutter"),
            Self::Shank => out.write_str("shank"),
            Self::HolderSegment(i) => write!(out, "holder segment {}", i + 1),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AxialFrustum {
    /// Heights in millimetres above the tool tip, not in holder-local space.
    pub bottom_z: f64,
    pub top_z: f64,
    pub bottom_radius: f64,
    pub top_radius: f64,
    pub part: AssemblyPart,
}

#[derive(Debug, Clone)]
pub struct AxialAssembly {
    pub holder_origin: HolderOrigin,
    pub parts: Vec<AxialFrustum>,
}

#[derive(Debug, Clone, Copy)]
pub struct AssemblySettings {
    /// Required separation; contact inside this margin counts as a collision.
    pub clearance_mm: f64,
    /// A remaining interval straddling the clearance is inconclusive below
    /// this width. It is returned as an error, without guessing its sign.
    pub tolerance_mm: f64,
    pub max_iterations: usize,
}
impl Default for AssemblySettings {
    fn default() -> Self {
        Self {
            clearance_mm: 0.,
            tolerance_mm: 1e-5,
            max_iterations: 96,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClearanceCheck {
    Clear {
        separation_lower_bound_mm: f64,
    },
    Collision {
        separation_upper_bound_mm: f64,
        /// A point in the obstacle at the overlap or clearance witness.
        obstacle_point: Point3<f64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssemblyObstacle {
    MeshTriangle(usize),
    Fixture(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssemblyCollision {
    pub part: AssemblyPart,
    pub obstacle: AssemblyObstacle,
    pub separation_upper_bound_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AssemblySweepCheck {
    Clear,
    Collision(AssemblyCollision),
}

impl AxialAssembly {
    /// Check target material against only the bare shank and configured holder.
    pub fn for_part(tool: &Tool) -> Result<Self> {
        let origin = tool
            .holder
            .as_ref()
            .map_or_else(HolderOrigin::default, |holder| holder.origin);
        Self::from_tool(tool, origin)
    }

    /// Conservative enclosure of the cutting body, bare shank and configured holder.
    pub fn for_fixtures(tool: &Tool) -> Result<Self> {
        let mut assembly = Self::for_part(tool)?;
        let length = tool.shape.flute_length();
        let nominal = tool.shape.diameter() * 0.5;
        ensure!(
            nominal.is_finite() && nominal > 0.,
            "Invalid cutter diameter for fixture check"
        );
        let radius = match tool.shape {
            crate::ToolShape::Lollipop { .. }
            | crate::ToolShape::Dovetail { .. }
            | crate::ToolShape::DiamondDrag { .. } => {
                nominal.max(tool.shape.cutter_radius_at(length))
            }
            _ => nominal,
        };
        assembly.parts.insert(
            0,
            AxialFrustum {
                bottom_z: 0.,
                top_z: length,
                bottom_radius: radius,
                top_radius: radius,
                part: AssemblyPart::Cutter,
            },
        );
        assembly.parts[0].validate()?;
        Ok(assembly)
    }

    pub fn from_tool(tool: &Tool, holder_origin: HolderOrigin) -> Result<Self> {
        let flute = tool.shape.flute_length();
        ensure!(
            [flute, tool.overall_length, tool.shank_diameter]
                .into_iter()
                .all(f64::is_finite)
                && flute > 0.
                && tool.overall_length >= flute
                && tool.shank_diameter > 0.,
            "Invalid flute, overall length or bare-shank diameter for assembly check"
        );
        let mut parts = Vec::new();
        if tool.overall_length > flute {
            parts.push(AxialFrustum {
                bottom_z: flute,
                top_z: tool.overall_length,
                bottom_radius: tool.shank_diameter * 0.5,
                top_radius: tool.shank_diameter * 0.5,
                part: AssemblyPart::Shank,
            });
        }
        if let Some(holder) = &tool.holder {
            holder.validate_profile()?;
            let origin = tool.holder_base_z(holder_origin);
            for (index, pair) in holder.profile.windows(2).enumerate() {
                if pair[0].1 == 0. && pair[1].1 == 0. {
                    continue;
                }
                parts.push(AxialFrustum {
                    bottom_z: origin + pair[0].0,
                    top_z: origin + pair[1].0,
                    bottom_radius: pair[0].1,
                    top_radius: pair[1].1,
                    part: AssemblyPart::HolderSegment(index),
                });
            }
        }
        for part in &parts {
            part.validate()?;
        }
        Ok(Self {
            holder_origin,
            parts,
        })
    }

    /// Bounds cover the complete non-cutting assembly over the complete move.
    /// They can be passed to the envelope's triangle BVH (using XY bounds).
    pub fn sweep_bounds(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
    ) -> Result<Option<([f64; 3], [f64; 3])>> {
        validate_move(start, end)?;
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for part in &self.parts {
            part.validate()?;
            let (a, b) = part.bounds(start, end);
            for axis in 0..3 {
                low[axis] = low[axis].min(a[axis]);
                high[axis] = high[axis].max(b[axis]);
            }
        }
        Ok((!self.parts.is_empty()).then_some((low, high)))
    }

    pub fn check_mesh_sweep(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        triangles: &[SurfaceTriangle],
        settings: AssemblySettings,
    ) -> Result<AssemblySweepCheck> {
        self.check_mesh_motion(start, end, triangles, settings, MotionEnvelope::Linear)
    }

    pub fn check_mesh_motion(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        triangles: &[SurfaceTriangle],
        settings: AssemblySettings,
        motion: MotionEnvelope,
    ) -> Result<AssemblySweepCheck> {
        validate_move(start, end)?;
        settings.validate()?;
        ensure!(
            triangles.len().saturating_mul(self.parts.len()) <= 10_000_000,
            "Assembly triangle query exceeds its work budget"
        );
        for part in &self.parts {
            for triangle in triangles {
                match part
                    .check_triangle_motion(start, end, &triangle.vertices, settings, motion)
                    .with_context(|| {
                        format!(
                            "Cannot certify {:?} against mesh triangle {}",
                            part.part, triangle.triangle_index
                        )
                    })? {
                    ClearanceCheck::Clear { .. } => {}
                    ClearanceCheck::Collision {
                        separation_upper_bound_mm,
                        ..
                    } => {
                        return Ok(AssemblySweepCheck::Collision(AssemblyCollision {
                            part: part.part,
                            obstacle: AssemblyObstacle::MeshTriangle(triangle.triangle_index),
                            separation_upper_bound_mm,
                        }));
                    }
                }
            }
        }
        Ok(AssemblySweepCheck::Clear)
    }

    pub fn check_fixtures_sweep(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        fixtures: &[Fixture],
        settings: AssemblySettings,
    ) -> Result<AssemblySweepCheck> {
        self.check_fixtures_motion(start, end, fixtures, settings, MotionEnvelope::Linear)
    }

    pub fn check_fixtures_motion(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        fixtures: &[Fixture],
        settings: AssemblySettings,
        motion: MotionEnvelope,
    ) -> Result<AssemblySweepCheck> {
        validate_move(start, end)?;
        settings.validate()?;
        ensure!(
            fixtures.len().saturating_mul(self.parts.len()) <= 100_000,
            "Assembly fixture query exceeds its work budget"
        );
        for (index, fixture) in fixtures.iter().enumerate() {
            let obstacle = FixtureSupport::from_fixture(fixture)?;
            for part in &self.parts {
                let check = part.check_fixture(start, end, &obstacle, settings, motion)?;
                if let ClearanceCheck::Collision {
                    separation_upper_bound_mm,
                    ..
                } = check
                {
                    return Ok(AssemblySweepCheck::Collision(AssemblyCollision {
                        part: part.part,
                        obstacle: AssemblyObstacle::Fixture(index),
                        separation_upper_bound_mm,
                    }));
                }
            }
        }
        Ok(AssemblySweepCheck::Clear)
    }
}

impl AssemblySettings {
    fn validate(self) -> Result<()> {
        ensure!(
            self.clearance_mm.is_finite()
                && self.clearance_mm >= 0.
                && self.tolerance_mm.is_finite()
                && self.tolerance_mm > 0.
                && self.max_iterations > 0
                && self.max_iterations <= 4096,
            "Invalid assembly clearance, tolerance or iteration budget"
        );
        Ok(())
    }
}

fn validate_move(start: Point3<f64>, end: Point3<f64>) -> Result<()> {
    ensure!(
        start
            .iter()
            .chain(end.iter())
            .all(|v| v.is_finite() && v.abs() <= 1e12),
        "Assembly move must be finite and within its coordinate budget"
    );
    Ok(())
}

impl AxialFrustum {
    pub(super) fn check_fixture(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        obstacle: &FixtureSupport,
        settings: AssemblySettings,
        motion: MotionEnvelope,
    ) -> Result<ClearanceCheck> {
        let (low, high) = self.bounds(start, end);
        let gap: [f64; 3] = std::array::from_fn(|i| {
            let mut axis = Vector3::zeros();
            axis[i] = 1.;
            (low[i] - obstacle.support(axis)[i])
                .max(obstacle.support(-axis)[i] - high[i])
                .max(0.)
        });
        let margin = numerical_margin(
            obstacle
                .scale()
                .max(start.coords.amax())
                .max(end.coords.amax())
                .max(self.top_z)
                .max(self.bottom_radius)
                .max(self.top_radius),
        );
        let lower = gap[0].hypot(gap[1]).hypot(gap[2]) - margin;
        if lower > settings.clearance_mm {
            return Ok(ClearanceCheck::Clear {
                separation_lower_bound_mm: lower,
            });
        }
        self.check_support_sweep(
            start,
            end,
            |direction| obstacle.support(direction),
            obstacle.scale(),
            settings,
            motion,
        )
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            [
                self.bottom_z,
                self.top_z,
                self.bottom_radius,
                self.top_radius
            ]
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 1e9)
                && self.bottom_z >= 0.
                && self.top_z >= self.bottom_z
                && self.bottom_radius >= 0.
                && self.top_radius >= 0.,
            "Invalid finite axial assembly frustum"
        );
        Ok(())
    }

    /// Exact support of the finite swept frustum. No faceting of its circular
    /// sections, end caps or conical side is introduced.
    pub fn support(
        &self,
        direction: Vector3<f64>,
        start: Point3<f64>,
        end: Point3<f64>,
    ) -> Point3<f64> {
        let radial = direction.x.hypot(direction.y);
        let bottom = direction.z * self.bottom_z + radial * self.bottom_radius;
        let top = direction.z * self.top_z + radial * self.top_radius;
        let (height, radius) = if bottom > top {
            (self.bottom_z, self.bottom_radius)
        } else {
            (self.top_z, self.top_radius)
        };
        let tip = if start.coords.dot(&direction) > end.coords.dot(&direction) {
            start
        } else {
            end
        };
        let xy = if radial > 0. {
            Vector3::new(
                radius * direction.x / radial,
                radius * direction.y / radial,
                height,
            )
        } else {
            Vector3::new(0., 0., height)
        };
        tip + xy
    }

    pub(super) fn bounds(&self, start: Point3<f64>, end: Point3<f64>) -> ([f64; 3], [f64; 3]) {
        let radius = self.bottom_radius.max(self.top_radius);
        (
            [
                start.x.min(end.x) - radius,
                start.y.min(end.y) - radius,
                start.z.min(end.z) + self.bottom_z,
            ],
            [
                start.x.max(end.x) + radius,
                start.y.max(end.y) + radius,
                start.z.max(end.z) + self.top_z,
            ],
        )
    }

    pub fn check_triangle_sweep(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        triangle: &[Point3<f64>; 3],
        settings: AssemblySettings,
    ) -> Result<ClearanceCheck> {
        self.check_triangle_motion(start, end, triangle, settings, MotionEnvelope::Linear)
    }

    pub fn check_triangle_motion(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        triangle: &[Point3<f64>; 3],
        settings: AssemblySettings,
        motion: MotionEnvelope,
    ) -> Result<ClearanceCheck> {
        validate_move(start, end)?;
        settings.validate()?;
        self.validate()?;
        ensure!(
            triangle
                .iter()
                .flat_map(|p| p.iter())
                .all(|v| v.is_finite() && v.abs() <= 1e12),
            "Non-finite assembly obstacle triangle"
        );
        let scale = triangle
            .iter()
            .flat_map(|p| p.iter())
            .fold(1_f64, |s, v| s.max(v.abs()));
        let (low, high) = self.bounds(start, end);
        let mut gaps = Vector3::zeros();
        for axis in 0..3 {
            let t_low = triangle
                .iter()
                .map(|p| p[axis])
                .fold(f64::INFINITY, f64::min);
            let t_high = triangle
                .iter()
                .map(|p| p[axis])
                .fold(f64::NEG_INFINITY, f64::max);
            gaps[axis] = (low[axis] - t_high).max(t_low - high[axis]).max(0.);
        }
        let numerical = numerical_margin(
            scale
                .max(start.coords.amax())
                .max(end.coords.amax())
                .max(self.top_z)
                .max(self.bottom_radius)
                .max(self.top_radius),
        );
        let lower = gaps.norm() - numerical;
        if lower > settings.clearance_mm {
            return Ok(ClearanceCheck::Clear {
                separation_lower_bound_mm: lower,
            });
        }
        self.check_support_sweep(
            start,
            end,
            |direction| {
                triangle
                    .iter()
                    .copied()
                    .max_by(|a, b| {
                        a.coords
                            .dot(&direction)
                            .total_cmp(&b.coords.dot(&direction))
                    })
                    .unwrap()
            },
            scale,
            settings,
            motion,
        )
    }

    fn check_support_sweep(
        &self,
        start: Point3<f64>,
        end: Point3<f64>,
        obstacle: impl Fn(Vector3<f64>) -> Point3<f64>,
        obstacle_scale: f64,
        settings: AssemblySettings,
        motion: MotionEnvelope,
    ) -> Result<ClearanceCheck> {
        self.validate()?;
        let scale = start
            .coords
            .amax()
            .max(end.coords.amax())
            .max(self.top_z)
            .max(self.bottom_radius)
            .max(self.top_radius)
            .max(obstacle_scale)
            .max(1.);
        let numerical = numerical_margin(scale);
        ensure!(
            settings.tolerance_mm > 8.*numerical,
            "Assembly coordinates exceed the numerical tolerance budget; move the job closer to zero"
        );
        let support = |direction: Vector3<f64>| {
            let tool = match motion {
                MotionEnvelope::Linear => self.support(direction, start, end),
                MotionEnvelope::AxisAlignedBox => {
                    let corner = Point3::new(
                        if direction.x >= 0. {
                            start.x.max(end.x)
                        } else {
                            start.x.min(end.x)
                        },
                        if direction.y >= 0. {
                            start.y.max(end.y)
                        } else {
                            start.y.min(end.y)
                        },
                        if direction.z >= 0. {
                            start.z.max(end.z)
                        } else {
                            start.z.min(end.z)
                        },
                    );
                    self.support(direction, corner, corner)
                }
            };
            let obstacle_point = obstacle(-direction);
            SupportWitness {
                delta: tool - obstacle_point,
                obstacle_point,
            }
        };
        certify_clearance(support, settings, numerical)
    }
}

fn numerical_margin(scale: f64) -> f64 {
    (scale * 2048. * f64::EPSILON).max(1e-12)
}

#[derive(Clone, Copy)]
struct SupportWitness {
    delta: Vector3<f64>,
    obstacle_point: Point3<f64>,
}

pub(super) struct FixtureSupport {
    centre: Point3<f64>,
    rotation: UnitQuaternion<f64>,
    shape: FixtureShape,
}
impl FixtureSupport {
    pub(super) fn from_fixture(fixture: &Fixture) -> Result<Self> {
        fixture.validate()?;
        let pose = fixture.transform();
        Ok(Self {
            centre: Point3::from(pose.translation.vector),
            rotation: pose.rotation,
            shape: fixture.shape.clone(),
        })
    }

    pub(super) fn transformed(&self, transform: &Isometry3<f64>) -> Self {
        Self {
            centre: transform * self.centre,
            rotation: transform.rotation * self.rotation,
            shape: self.shape.clone(),
        }
    }

    pub(super) fn radius_about(&self, pivot: Vector3<f64>) -> f64 {
        let extent = match self.shape {
            FixtureShape::Box { half_extents } => Vector3::from(half_extents).norm(),
            FixtureShape::Cylinder { radius, height } => radius.hypot(height * 0.5),
        };
        (self.centre.coords - pivot).norm() + extent
    }

    pub(super) fn check_overlap(&self, obstacle: &Self, settings: AssemblySettings) -> Result<ClearanceCheck> {
        settings.validate()?;
        let numerical = numerical_margin(self.scale().max(obstacle.scale()));
        ensure!(settings.tolerance_mm > 8. * numerical,
            "Machine body coordinates exceed the numerical tolerance budget");
        certify_clearance(|direction| {
            let obstacle_point = obstacle.support(-direction);
            SupportWitness { delta: self.support(direction) - obstacle_point, obstacle_point }
        }, settings, numerical)
    }

    pub(super) fn check_swept_overlap(
        &self,
        from: Point3<f64>,
        to: Point3<f64>,
        obstacle: &Self,
        settings: AssemblySettings,
        envelope: MotionEnvelope,
    ) -> Result<ClearanceCheck> {
        settings.validate()?;
        let scale = self
            .scale()
            .max(obstacle.scale())
            .max(from.coords.amax())
            .max(to.coords.amax())
            .max(1.);
        let numerical = numerical_margin(scale);
        ensure!(
            settings.tolerance_mm > 8. * numerical,
            "Machine body coordinates exceed the numerical tolerance budget"
        );
        certify_clearance(
            |direction| {
                let shift = match envelope {
                    MotionEnvelope::Linear => {
                        if direction.dot(&(to - from)) >= 0. {
                            to.coords
                        } else {
                            from.coords
                        }
                    }
                    MotionEnvelope::AxisAlignedBox => {
                        let low = from.inf(&to);
                        let high = from.sup(&to);
                        Vector3::new(
                            if direction.x >= 0. { high.x } else { low.x },
                            if direction.y >= 0. { high.y } else { low.y },
                            if direction.z >= 0. { high.z } else { low.z },
                        )
                    }
                };
                let obstacle_point = obstacle.support(-direction);
                SupportWitness {
                    delta: (self.support(direction) + shift) - obstacle_point,
                    obstacle_point,
                }
            },
            settings,
            numerical,
        )
    }
    fn support(&self, direction: Vector3<f64>) -> Point3<f64> {
        let local = self.rotation.inverse() * direction;
        let point = match self.shape {
            FixtureShape::Box { half_extents } => Vector3::new(
                if local.x >= 0. {
                    half_extents[0]
                } else {
                    -half_extents[0]
                },
                if local.y >= 0. {
                    half_extents[1]
                } else {
                    -half_extents[1]
                },
                if local.z >= 0. {
                    half_extents[2]
                } else {
                    -half_extents[2]
                },
            ),
            FixtureShape::Cylinder { radius, height } => {
                let radial = local.x.hypot(local.y);
                Vector3::new(
                    if radial > 0. {
                        radius * local.x / radial
                    } else {
                        0.
                    },
                    if radial > 0. {
                        radius * local.y / radial
                    } else {
                        0.
                    },
                    if local.z >= 0. {
                        height * 0.5
                    } else {
                        -height * 0.5
                    },
                )
            }
        };
        self.centre + self.rotation * point
    }
    fn scale(&self) -> f64 {
        let extent = match self.shape {
            FixtureShape::Box { half_extents } => half_extents.into_iter().fold(0_f64, f64::max),
            FixtureShape::Cylinder { radius, height } => radius.max(height),
        };
        self.centre.coords.amax().max(extent).max(1.)
    }
}

/// GJK distance with a support-plane separation certificate. A simplex gives
/// an upper distance bound; support in its negative closest direction gives
/// a lower bound. Neither stalled progress nor an iteration limit means clear.
fn certify_clearance(
    support: impl Fn(Vector3<f64>) -> SupportWitness,
    settings: AssemblySettings,
    numerical: f64,
) -> Result<ClearanceCheck> {
    let mut simplex = vec![support(Vector3::new(1., 0.317, 0.713))];
    ensure!(
        simplex[0].delta.iter().all(|v| v.is_finite()),
        "Non-finite assembly support point"
    );
    let mut lower = 0_f64;
    for _ in 0..settings.max_iterations {
        let (closest, active, obstacle_point) = closest_simplex(&simplex)?;
        simplex = active;
        let upper = closest.norm() + numerical;
        if upper < settings.clearance_mm {
            return Ok(ClearanceCheck::Collision {
                separation_upper_bound_mm: upper,
                obstacle_point,
            });
        }
        if closest.norm() <= numerical * 4. {
            let deltas: Vec<_> = simplex.iter().map(|witness| witness.delta).collect();
            if interior_certificate(&|direction| support(direction).delta, &deltas, numerical) {
                return Ok(ClearanceCheck::Collision {
                    separation_upper_bound_mm: 0.,
                    obstacle_point,
                });
            }
            bail!("Assembly contact is within numerical tolerance and cannot be certified clear");
        }
        let normal = closest / closest.norm();
        let point = support(-normal);
        ensure!(
            point.delta.iter().all(|v| v.is_finite()),
            "Non-finite assembly support point"
        );
        lower = lower.max(normal.dot(&point.delta) - numerical).max(0.);
        if lower > settings.clearance_mm {
            return Ok(ClearanceCheck::Clear {
                separation_lower_bound_mm: lower,
            });
        }
        if upper - lower <= settings.tolerance_mm {
            bail!("Assembly separation interval [{lower:.9},{upper:.9}] mm straddles the required clearance");
        }
        if simplex
            .iter()
            .any(|p| (p.delta - point.delta).norm() <= numerical)
        {
            bail!("Assembly support iteration stalled without a separation certificate");
        }
        simplex.push(point);
        ensure!(simplex.len() <= 4, "Invalid assembly support simplex");
    }
    bail!("Assembly support iteration budget exhausted without a separation certificate")
}

// Enumerate simplex faces rather than relying on a fragile case split. All
// accepted barycentric weights are nonnegative; their convex combination is
// a valid distance upper-bound witness, including degenerate line/point faces.
fn closest_simplex(
    vertices: &[SupportWitness],
) -> Result<(Vector3<f64>, Vec<SupportWitness>, Point3<f64>)> {
    let coordinates: [Vector3<f64>; 4] = std::array::from_fn(|i| {
        vertices
            .get(i)
            .map_or_else(Vector3::zeros, |vertex| vertex.delta)
    });
    let points = &coordinates[..vertices.len()];
    let mut best = points[0];
    let mut active = vec![vertices[0]];
    let mut obstacle = vertices[0].obstacle_point;
    let mut update = |point: Vector3<f64>, face: &[(usize, f64)]| {
        if point.norm_squared() < best.norm_squared() {
            best = point;
            active = face.iter().map(|&(i, _)| vertices[i]).collect();
            obstacle = Point3::from(face.iter().fold(Vector3::zeros(), |sum, &(i, weight)| {
                sum + vertices[i].obstacle_point.coords * weight
            }));
        }
    };
    for (i, &point) in points.iter().enumerate() {
        update(point, &[(i, 1.)]);
    }
    for a in 0..points.len() {
        for b in a + 1..points.len() {
            let edge = points[b] - points[a];
            let length = edge.norm_squared();
            if length > 0. {
                let t = (-points[a].dot(&edge) / length).clamp(0., 1.);
                if t > 0. && t < 1. {
                    update(points[a] * (1. - t) + points[b] * t, &[(a, 1. - t), (b, t)]);
                }
            }
        }
    }
    for a in 0..points.len() {
        for b in a + 1..points.len() {
            for c in b + 1..points.len() {
                let u = points[b] - points[a];
                let v = points[c] - points[a];
                let normal = u.cross(&v);
                let denom = normal.norm_squared();
                if denom <= f64::EPSILON * f64::EPSILON * u.norm_squared() * v.norm_squared() {
                    continue;
                }
                let projected = normal * (normal.dot(&points[a]) / denom);
                let local = projected - points[a];
                let w_b = local.cross(&v).dot(&normal) / denom;
                let w_c = u.cross(&local).dot(&normal) / denom;
                let w_a = 1. - w_b - w_c;
                if w_a >= 0. && w_b >= 0. && w_c >= 0. {
                    update(
                        points[a] * w_a + points[b] * w_b + points[c] * w_c,
                        &[(a, w_a), (b, w_b), (c, w_c)],
                    );
                }
            }
        }
    }
    if points.len() == 4 {
        let matrix = Matrix3::from_columns(&[
            points[1] - points[0],
            points[2] - points[0],
            points[3] - points[0],
        ]);
        if let Some(weights) = matrix.lu().solve(&-points[0]) {
            let w0 = 1. - weights.sum();
            if w0 >= 0. && weights.iter().all(|w| *w >= 0.) {
                let point = points[0] * w0
                    + points[1] * weights.x
                    + points[2] * weights.y
                    + points[3] * weights.z;
                update(
                    point,
                    &[(0, w0), (1, weights.x), (2, weights.y), (3, weights.z)],
                );
            }
        }
    }
    ensure!(
        best.iter().all(|v| v.is_finite()),
        "Invalid assembly simplex projection"
    );
    // A four-point face is only retained if the origin is already contained.
    // It is handled by the interior test before another support is appended.
    Ok((best, active, obstacle))
}

// GJK may reach the origin on a line or triangle even in deep overlap.
// A tetrahedron of support witnesses certifies interior overlap only when
// every face puts the origin strictly on the interior side by more than the
// arithmetic/support uncertainty. Additional convex combinations break the
// symmetric octahedron case, whose original vertices alone need not contain
// a tetrahedron with the origin strictly inside.
fn interior_certificate(
    support: &impl Fn(Vector3<f64>) -> Vector3<f64>,
    simplex: &[Vector3<f64>],
    numerical: f64,
) -> bool {
    let mut points = simplex.to_vec();
    let axes = [Vector3::x(), Vector3::y(), Vector3::z()];
    let positives = axes.map(support);
    let negatives = axes.map(|direction| support(-direction));
    points.extend(positives);
    points.extend(negatives);
    for x in [-1., 1.] {
        for y in [-1., 1.] {
            for z in [-1., 1.] {
                points.push(support(Vector3::new(x, y, z)));
            }
        }
    }
    for indices in [[0, 0, 0], [0, 1, 1], [1, 0, 1], [1, 1, 0]] {
        let witness = (if indices[0] == 0 {
            positives[0]
        } else {
            negatives[0]
        }) + (if indices[1] == 0 {
            positives[1]
        } else {
            negatives[1]
        }) + (if indices[2] == 0 {
            positives[2]
        } else {
            negatives[2]
        });
        points.push(witness / 3.);
    }
    if points.iter().any(|p| p.iter().any(|v| !v.is_finite())) {
        return false;
    }
    let extent = points.iter().map(Vector3::norm).fold(1_f64, f64::max);
    let error = numerical * extent * extent * 128.;
    for a in 0..points.len() {
        for b in a + 1..points.len() {
            for c in b + 1..points.len() {
                for d in c + 1..points.len() {
                    let mut inside = true;
                    for [i, j, k, opposite] in
                        [[a, b, c, d], [a, b, d, c], [a, c, d, b], [b, c, d, a]]
                    {
                        let normal = (points[j] - points[i]).cross(&(points[k] - points[i]));
                        let reference_side = normal.dot(&(points[opposite] - points[i]));
                        let origin_side = -normal.dot(&points[i]);
                        if reference_side.abs() <= error
                            || origin_side.abs() <= error
                            || reference_side.is_sign_positive() != origin_side.is_sign_positive()
                        {
                            inside = false;
                            break;
                        }
                    }
                    if inside {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolHolder;
    fn shank() -> AxialFrustum {
        AxialFrustum {
            bottom_z: 2.,
            top_z: 8.,
            bottom_radius: 1.,
            top_radius: 1.,
            part: AssemblyPart::Shank,
        }
    }
    fn triangle(vertices: [[f64; 3]; 3]) -> [Point3<f64>; 3] {
        vertices.map(Point3::from)
    }
    fn collides(check: ClearanceCheck) -> bool {
        matches!(check, ClearanceCheck::Collision { .. })
    }
    #[test]
    fn detects_triangle_interior_even_when_every_mesh_vertex_is_outside() {
        let face = triangle([[-10., -10., 5.], [10., -10., 5.], [0., 10., 5.]]);
        assert!(face.iter().all(|p| p.x.hypot(p.y) > 1.));
        assert!(collides(
            shank()
                .check_triangle_sweep(
                    Point3::origin(),
                    Point3::origin(),
                    &face,
                    AssemblySettings::default()
                )
                .unwrap()
        ));
    }
    #[test]
    fn continuous_sweep_detects_a_thin_wall_between_clear_end_poses() {
        let wall = triangle([[0., -10., 3.], [0., 10., 3.], [0., 0., 7.]]);
        let (start, end) = (Point3::new(-5., 0., 0.), Point3::new(5., 0., 0.));
        assert!(matches!(
            shank()
                .check_triangle_sweep(start, start, &wall, AssemblySettings::default())
                .unwrap(),
            ClearanceCheck::Clear { .. }
        ));
        assert!(matches!(
            shank()
                .check_triangle_sweep(end, end, &wall, AssemblySettings::default())
                .unwrap(),
            ClearanceCheck::Clear { .. }
        ));
        assert!(collides(
            shank()
                .check_triangle_sweep(start, end, &wall, AssemblySettings::default())
                .unwrap()
        ));
    }
    #[test]
    fn bare_shank_is_checked_and_holder_origin_is_an_explicit_convention() {
        let mut tool = Tool::flat_end(1, "bare", 2., 2.);
        tool.overall_length = 10.;
        let bare =
            AxialAssembly::from_tool(&tool, HolderOrigin::HolderFaceAtOverallLength).unwrap();
        assert_eq!(bare.parts.len(), 1);
        let triangles = [SurfaceTriangle {
            triangle_index: 42,
            vertices: triangle([[-10., -10., 5.], [10., -10., 5.], [0., 10., 5.]]),
        }];
        let check = bare
            .check_mesh_sweep(
                Point3::origin(),
                Point3::origin(),
                &triangles,
                AssemblySettings::default(),
            )
            .unwrap();
        assert!(matches!(
            check,
            AssemblySweepCheck::Collision(AssemblyCollision {
                part: AssemblyPart::Shank,
                obstacle: AssemblyObstacle::MeshTriangle(42),
                ..
            })
        ));
        tool.holder = Some(ToolHolder {
            name: "holder".into(),
            profile: vec![(0., 3.), (4., 4.)],
            origin: HolderOrigin::default(),
        });
        let modern =
            AxialAssembly::from_tool(&tool, HolderOrigin::HolderFaceAtOverallLength).unwrap();
        let legacy = AxialAssembly::from_tool(&tool, HolderOrigin::LegacyHolderAtFluteEnd).unwrap();
        assert_eq!(modern.parts[1].bottom_z, 10.);
        assert_eq!(legacy.parts[1].bottom_z, 2.);
    }
    #[test]
    fn finite_end_caps_and_clearance_are_not_infinite_cylinder_tests() {
        let outside = triangle([[1.2, -0.1, 3.], [1.2, 0.1, 3.], [1.2, 0., 7.]]);
        assert!(matches!(
            shank()
                .check_triangle_sweep(
                    Point3::origin(),
                    Point3::origin(),
                    &outside,
                    AssemblySettings::default()
                )
                .unwrap(),
            ClearanceCheck::Clear { .. }
        ));
        let settings = AssemblySettings {
            clearance_mm: 0.3,
            ..Default::default()
        };
        assert!(collides(
            shank()
                .check_triangle_sweep(Point3::origin(), Point3::origin(), &outside, settings)
                .unwrap()
        ));
        let above = triangle([[-10., -10., 9.], [10., -10., 9.], [0., 10., 9.]]);
        assert!(matches!(
            shank()
                .check_triangle_sweep(
                    Point3::origin(),
                    Point3::origin(),
                    &above,
                    AssemblySettings::default()
                )
                .unwrap(),
            ClearanceCheck::Clear { .. }
        ));
    }

    #[test]
    fn frustum_side_is_not_replaced_by_its_maximum_radius_cylinder() {
        let holder = AxialFrustum {
            bottom_z: 2.,
            top_z: 8.,
            bottom_radius: 0.5,
            top_radius: 2.,
            part: AssemblyPart::HolderSegment(0),
        };
        let near_narrow_base = triangle([[1.2, -0.1, 3.], [1.2, 0.1, 3.], [1.2, 0., 3.2]]);
        assert!(matches!(
            holder
                .check_triangle_sweep(
                    Point3::origin(),
                    Point3::origin(),
                    &near_narrow_base,
                    AssemblySettings::default()
                )
                .unwrap(),
            ClearanceCheck::Clear { .. }
        ));
        let near_wide_top = triangle([[1.2, -0.1, 7.], [1.2, 0.1, 7.], [1.2, 0., 7.2]]);
        assert!(collides(
            holder
                .check_triangle_sweep(
                    Point3::origin(),
                    Point3::origin(),
                    &near_wide_top,
                    AssemblySettings::default()
                )
                .unwrap()
        ));
    }
    #[test]
    fn rotated_box_and_cylinder_fixtures_are_checked_over_the_whole_sweep() {
        let mut tool = Tool::flat_end(1, "bare", 2., 2.);
        tool.overall_length = 8.;
        let assembly =
            AxialAssembly::from_tool(&tool, HolderOrigin::HolderFaceAtOverallLength).unwrap();
        let mut box_fixture = Fixture::new_box("rotated", [0.1, 3., 2.], [0., 0., 5.]);
        box_fixture.rotation_deg = [15., 10., 35.];
        let mut cylinder = Fixture::new_cylinder("tilted", 0.2, 3., [0., 0., 5.]);
        cylinder.rotation_deg = [50., 25., 30.];
        for fixture in [box_fixture, cylinder] {
            let hit = assembly
                .check_fixtures_sweep(
                    Point3::new(-5., 0., 0.),
                    Point3::new(5., 0., 0.),
                    &[fixture.clone()],
                    AssemblySettings::default(),
                )
                .unwrap();
            assert!(
                matches!(hit, AssemblySweepCheck::Collision(_)),
                "{}",
                fixture.name
            );
            let clear = assembly
                .check_fixtures_sweep(
                    Point3::new(-5., 20., 0.),
                    Point3::new(5., 20., 0.),
                    &[fixture],
                    AssemblySettings::default(),
                )
                .unwrap();
            assert_eq!(clear, AssemblySweepCheck::Clear);
        }
    }
    #[test]
    fn uncoordinated_rapid_box_detects_obstacles_missed_by_the_diagonal() {
        let mut tool = Tool::flat_end(1, "bare", 2., 2.);
        tool.overall_length = 8.;
        let assembly =
            AxialAssembly::from_tool(&tool, HolderOrigin::HolderFaceAtOverallLength).unwrap();
        let fixture = Fixture::new_box("corner", [0.2, 0.2, 0.2], [-5., 5., 5.]);
        let (a, b) = (Point3::new(-5., -5., 0.), Point3::new(5., 5., 0.));
        assert_eq!(
            assembly
                .check_fixtures_motion(
                    a,
                    b,
                    &[fixture.clone()],
                    AssemblySettings::default(),
                    MotionEnvelope::Linear
                )
                .unwrap(),
            AssemblySweepCheck::Clear
        );
        assert!(matches!(
            assembly
                .check_fixtures_motion(
                    a,
                    b,
                    &[fixture],
                    AssemblySettings::default(),
                    MotionEnvelope::AxisAlignedBox
                )
                .unwrap(),
            AssemblySweepCheck::Collision(_)
        ));
        let obstacle = SurfaceTriangle {
            vertices: triangle([[-5.2, 5., 4.8], [-4.8, 5., 4.8], [-5., 5., 5.2]]),
            triangle_index: 0,
        };
        assert_eq!(
            assembly
                .check_mesh_motion(
                    a,
                    b,
                    &[obstacle.clone()],
                    AssemblySettings::default(),
                    MotionEnvelope::Linear
                )
                .unwrap(),
            AssemblySweepCheck::Clear
        );
        assert!(matches!(
            assembly
                .check_mesh_motion(
                    a,
                    b,
                    &[obstacle],
                    AssemblySettings::default(),
                    MotionEnvelope::AxisAlignedBox
                )
                .unwrap(),
            AssemblySweepCheck::Collision(_)
        ));
    }
    #[test]
    fn tangency_and_exhausted_iteration_budget_are_never_reported_clear() {
        let tangent = triangle([[1., -10., 3.], [1., 10., 3.], [1., 0., 7.]]);
        assert!(!matches!(
            shank().check_triangle_sweep(
                Point3::origin(),
                Point3::origin(),
                &tangent,
                AssemblySettings::default()
            ),
            Ok(ClearanceCheck::Clear { .. })
        ));
        let overlap = triangle([[-10., -10., 5.], [10., -10., 5.], [0., 10., 5.]]);
        let limited = AssemblySettings {
            max_iterations: 1,
            ..Default::default()
        };
        assert!(shank()
            .check_triangle_sweep(Point3::origin(), Point3::origin(), &overlap, limited)
            .is_err());
    }
}
