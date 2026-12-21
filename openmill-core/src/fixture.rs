use anyhow::{ensure, Result};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};

/// A fixture or clamp that the tool must avoid during machining.
///
/// Fixtures are modelled as simple geometric primitives positioned in
/// workpiece coordinates. The collision checker uses these to flag moves
/// that would crash the tool/holder into a clamp or vice jaw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    /// Human-readable name shown in the UI and warnings.
    pub name: String,
    /// Geometric shape of the fixture.
    pub shape: FixtureShape,
    /// Pose of the fixture in workpiece coordinates.
    pub position: [f64; 3],
    /// Rotation of the fixture as [roll, pitch, yaw] in degrees.
    pub rotation_deg: [f64; 3],
}

/// Simple primitive shapes for fixture definitions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum FixtureShape {
    /// Rectangular block centred on the fixture origin.
    Box {
        /// Half-extents in X, Y, Z [mm].
        half_extents: [f64; 3],
    },
    /// Upright cylinder centred on the fixture origin.
    Cylinder {
        /// Cylinder radius [mm].
        radius: f64,
        /// Cylinder height [mm].
        height: f64,
    },
}

impl Fixture {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.position
                .iter()
                .chain(&self.rotation_deg)
                .all(|v| v.is_finite() && v.abs() <= 1e12),
            "Invalid fixture pose"
        );
        let valid_length = |value: f64| value.is_finite() && value > 0. && value <= 1e9;
        match self.shape {
            FixtureShape::Box { half_extents } => ensure!(
                half_extents.into_iter().all(valid_length),
                "Invalid fixture box dimensions"
            ),
            FixtureShape::Cylinder { radius, height } => ensure!(
                [radius, height].into_iter().all(valid_length),
                "Invalid fixture cylinder dimensions"
            ),
        }
        Ok(())
    }

    /// Orientation and translation shared by rendering and collision detection.
    pub fn transform(&self) -> Isometry3<f64> {
        let [roll, pitch, yaw] = self.rotation_deg.map(f64::to_radians);
        Isometry3::from_parts(
            Translation3::from(Vector3::from(self.position)),
            UnitQuaternion::from_euler_angles(roll, pitch, yaw),
        )
    }

    /// Full-size bounding box in project coordinates, including rotation.
    pub fn bounds(&self) -> Result<([f64; 3], [f64; 3])> {
        self.validate()?;
        let rotation = self.transform().rotation;
        let extent = match self.shape {
            FixtureShape::Box { half_extents } => {
                rotation.to_rotation_matrix().matrix().abs() * Vector3::from(half_extents)
            }
            FixtureShape::Cylinder { radius, height } => {
                let axis = rotation * Vector3::z();
                axis.map(|component| {
                    component.abs() * height * 0.5
                        + (1. - component * component).max(0.).sqrt() * radius
                })
            }
        };
        let center = Vector3::from(self.position);
        Ok(((center - extent).into(), (center + extent).into()))
    }

    /// Create a box-shaped fixture at a given position.
    pub fn new_box(name: impl Into<String>, half_extents: [f64; 3], position: [f64; 3]) -> Self {
        Fixture {
            name: name.into(),
            shape: FixtureShape::Box { half_extents },
            position,
            rotation_deg: [0.0; 3],
        }
    }

    /// Create a cylindrical fixture at a given position.
    pub fn new_cylinder(
        name: impl Into<String>,
        radius: f64,
        height: f64,
        position: [f64; 3],
    ) -> Self {
        Fixture {
            name: name.into(),
            shape: FixtureShape::Cylinder { radius, height },
            position,
            rotation_deg: [0.0; 3],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_bounds_use_the_rotated_shape_around_its_center() {
        let mut block = Fixture::new_box("Block", [2., 4., 1.], [8., 10., 12.]);
        block.rotation_deg[2] = 90.;
        let mut cylinder = Fixture::new_cylinder("Cylinder", 2., 10., [8., 10., 12.]);
        cylinder.rotation_deg[0] = 90.;
        for (fixture, expected) in [
            (block, ([4., 8., 11.], [12., 12., 13.])),
            (cylinder, ([6., 5., 10.], [10., 15., 14.])),
        ] {
            let (min, max) = fixture.bounds().unwrap();
            for (actual, expected) in min
                .into_iter()
                .chain(max)
                .zip(expected.0.into_iter().chain(expected.1))
            {
                assert!((actual - expected).abs() < 1e-10);
            }
        }
    }
}
