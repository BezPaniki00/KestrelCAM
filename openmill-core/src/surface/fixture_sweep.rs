//! Continuous checks of posted tool motion against workholding on an A/C table.
use super::assembly::{
    AssemblyPart, AssemblySettings, AxialAssembly, AxialFrustum, ClearanceCheck, FixtureSupport,
    MotionEnvelope,
};
use crate::{Fixture, TableTable};
use anyhow::{bail, ensure, Context, Result};
use nalgebra::{Point3, Vector3};

pub use super::rigid_sweep::TipFrame;
use super::rigid_sweep::{tip, Motion};

pub struct FixtureSweep {
    obstacles: Vec<Obstacle>,
    project_origin: Vector3<f64>,
}

struct Obstacle {
    name: String,
    support: FixtureSupport,
    project_center: Point3<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureContactKind {
    Feed,
    RapidEnvelope,
    Unresolved,
}

#[derive(Debug, Clone)]
pub struct FixtureContact {
    pub fixture_index: usize,
    pub fixture_name: String,
    pub part: AssemblyPart,
    pub kind: FixtureContactKind,
    /// Witness in project coordinates. For unresolved clearance this
    /// identifies the fixture centre.
    pub location: Point3<f64>,
}

impl std::fmt::Display for FixtureContact {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let detail = match self.kind {
            FixtureContactKind::Feed => "intersects the posted motion envelope",
            FixtureContactKind::RapidEnvelope => "intersects the possible rapid envelope",
            FixtureContactKind::Unresolved => "has unresolved clearance from the fixture",
        };
        write!(
            out,
            "Fixture '{}': {} {detail}",
            self.fixture_name, self.part
        )
    }
}

impl std::error::Error for FixtureContact {}

impl FixtureSweep {
    pub fn new(fixtures: &[Fixture]) -> Result<Self> {
        Self::with_project_origin(fixtures, Vector3::zeros())
    }

    /// Convert project fixtures to the programmed work frame. Diagnostic
    /// positions are converted back to the project frame.
    pub fn with_project_origin(fixtures: &[Fixture], project_origin: Vector3<f64>) -> Result<Self> {
        ensure!(
            project_origin.iter().all(|value| value.is_finite()),
            "Invalid fixture work origin"
        );
        let obstacles = fixtures
            .iter()
            .map(|fixture| {
                let mut programmed = fixture.clone();
                programmed.position = (Point3::from(fixture.position) - project_origin).into();
                let support = FixtureSupport::from_fixture(&programmed)
                    .with_context(|| format!("Invalid fixture '{}'", fixture.name))?;
                Ok(Obstacle {
                    support,
                    name: fixture.name.clone(),
                    project_center: Point3::from(fixture.position),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            obstacles,
            project_origin,
        })
    }

    /// XYZ in the supplied frame, A/C in degrees. The tool axis is machine +Z.
    /// An unresolved clearance is returned as an error just like a collision.
    pub fn check_motion(
        &self,
        table: &TableTable,
        assembly: &AxialAssembly,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        envelope: MotionEnvelope,
    ) -> Result<()> {
        ensure!(
            self.obstacles.len().saturating_mul(assembly.parts.len()) <= 100_000,
            "Assembly fixture query exceeds its work budget"
        );
        let motion = Motion::new(table, from, to, frame, envelope)?;
        let fixed_machine = (frame == TipFrame::Machine && from[3..] == to[3..])
            .then(|| table.workpiece_to_machine(from[3], from[4]));
        let mut budget = 32_768;
        for (index, obstacle) in self.obstacles.iter().enumerate() {
            let fixed_obstacle = fixed_machine
                .as_ref()
                .map(|transform| obstacle.support.transformed(transform));
            for part in &assembly.parts {
                let witness =
                    if let (Some(transform), Some(fixed)) = (&fixed_machine, &fixed_obstacle) {
                        part.check_fixture(
                            tip(from),
                            tip(to),
                            fixed,
                            AssemblySettings::default(),
                            envelope,
                        )
                        .map(|check| {
                            obstacle_point(check).map(|p| transform.inverse_transform_point(&p))
                        })
                    } else {
                        obstacle.witness(table, part, motion, &mut budget)
                    };
                let contact = |kind, location| FixtureContact {
                    fixture_index: index,
                    fixture_name: obstacle.name.clone(),
                    part: part.part,
                    kind,
                    location,
                };
                if let Some(point) = witness.with_context(|| {
                    contact(FixtureContactKind::Unresolved, obstacle.project_center)
                })? {
                    let kind = match envelope {
                        MotionEnvelope::Linear => FixtureContactKind::Feed,
                        MotionEnvelope::AxisAlignedBox => FixtureContactKind::RapidEnvelope,
                    };
                    bail!(contact(kind, point + self.project_origin));
                }
            }
        }
        Ok(())
    }
}

impl Obstacle {
    fn witness(
        &self,
        table: &TableTable,
        part: &AxialFrustum,
        motion: Motion,
        budget: &mut usize,
    ) -> Result<Option<Point3<f64>>> {
        let radius = self.support.radius_about(table.config().pivot_offset);
        motion.check(table, radius, budget, |volume| {
            let obstacle = self.support.transformed(&volume.transform);
            let settings = AssemblySettings {
                clearance_mm: volume.margin,
                ..Default::default()
            };
            let check =
                part.check_fixture(volume.from, volume.to, &obstacle, settings, volume.envelope)?;
            Ok(obstacle_point(check).map(|point| volume.transform.inverse_transform_point(&point)))
        })
    }
}

fn obstacle_point(check: ClearanceCheck) -> Option<Point3<f64>> {
    match check {
        ClearanceCheck::Collision { obstacle_point, .. } => Some(obstacle_point),
        ClearanceCheck::Clear { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{kinematics::default_trunnion_config, Tool};

    fn setup() -> (TableTable, AxialAssembly) {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::zeros();
        (
            TableTable::new(machine).unwrap(),
            AxialAssembly::for_fixtures(&Tool::flat_end(1, "Test cutter", 2., 4.)).unwrap(),
        )
    }

    #[test]
    fn marker_is_an_overlap_witness_in_project_coordinates() {
        let (table, tool) = setup();
        let origin = Vector3::new(10., 20., 30.);
        let mut fixture = Fixture::new_box("Tilted clamp", [0.45, 0.65, 0.5], [14., 20.7, 34.]);
        fixture.rotation_deg[2] = 33.;
        let other = Fixture::new_box("Tilted clamp", [0.45, 0.65, 0.5], [14., 29., 34.]);
        let sweep = FixtureSweep::with_project_origin(&[other, fixture.clone()], origin).unwrap();
        let error = sweep
            .check_motion(
                &table,
                &tool,
                [0., 0., 2., 0., 0.],
                [8., 0., 2., 0., 0.],
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
            .unwrap_err();
        let hit = error.downcast_ref::<FixtureContact>().unwrap();
        assert_eq!(hit.fixture_index, 1);
        assert_eq!(hit.part, AssemblyPart::Cutter);
        assert_eq!(hit.kind, FixtureContactKind::Feed);
        let local = fixture.transform().inverse_transform_point(&hit.location);
        assert!(local.x.abs() <= 0.45 && local.y.abs() <= 0.65 && local.z.abs() <= 0.5);
        let programmed = hit.location - origin;
        assert!((0. ..=8.).contains(&programmed.x) && programmed.y.abs() <= 1.);
        assert!((2. ..=6.).contains(&programmed.z));
    }

    #[test]
    fn tangency_reports_unresolved_clearance_at_the_fixture() {
        let (table, tool) = setup();
        let fixture = Fixture::new_box("Tangency", [0.25; 3], [1.25, 0., 1.]);
        let sweep = FixtureSweep::new(&[fixture.clone()]).unwrap();
        let error = sweep
            .check_motion(
                &table,
                &tool,
                [0.; 5],
                [0.; 5],
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
            .unwrap_err();
        let contact = error.downcast_ref::<FixtureContact>().unwrap();
        assert_eq!(contact.kind, FixtureContactKind::Unresolved);
        assert_eq!(contact.location, Point3::from(fixture.position));
    }

    #[test]
    fn rotary_index_detects_contact_between_clear_endpoints() {
        let (table, tool) = setup();
        let fixture = Fixture::new_box("A-axis clamp", [0.2; 3], [0., 14., 2.]);
        let sweep = FixtureSweep::new(&[fixture]).unwrap();
        let start = [0., 14., 0., -50., 0.];
        let end = [0., 14., 0., 50., 0.];
        let check = |start, end| {
            sweep.check_motion(
                &table,
                &tool,
                start,
                end,
                TipFrame::Machine,
                MotionEnvelope::AxisAlignedBox,
            )
        };
        check(start, start).unwrap();
        check(end, end).unwrap();
        let error = check(start, end).unwrap_err().to_string();
        assert!(
            error.contains("A-axis clamp") && error.contains("rapid"),
            "{error}"
        );
        check([5., 14., 0., -50., 0.], [5., 14., 0., 50., 0.]).unwrap();
    }

    #[test]
    fn rotary_rollover_checks_the_short_arc_as_well_as_the_posted_angles() {
        let (table, tool) = setup();
        let fixture = Fixture::new_box("Rollover clamp", [0.2; 3], [20., 0., 2.]);
        let sweep = FixtureSweep::new(&[fixture]).unwrap();
        let start = [-20., 0., 0., 0., 170.];
        let end = [-20., 0., 0., 0., -170.];
        let check = |start, end| {
            sweep.check_motion(
                &table,
                &tool,
                start,
                end,
                TipFrame::Machine,
                MotionEnvelope::AxisAlignedBox,
            )
        };
        check(start, start).unwrap();
        check(end, end).unwrap();
        let error = check(start, end).unwrap_err().to_string();
        assert!(
            error.contains("Rollover clamp") && error.contains("rapid"),
            "{error}"
        );
    }

    #[test]
    fn tcp_feed_uses_programmed_tip_interpolation() {
        let (table, tool) = setup();
        let fixture = Fixture::new_cylinder("TCP clamp", 0.2, 0.4, [10., 0., 1.]);
        let sweep = FixtureSweep::new(&[fixture]).unwrap();
        let start = [10., -5., 0., -30., 0.];
        let end = [10., 5., 0., 30., 0.];
        let joint = |mut pose: [f64; 5]| {
            let xyz = table.linear_axes(&tip(pose), pose[3], pose[4]);
            pose[..3].copy_from_slice(&xyz);
            pose
        };
        sweep
            .check_motion(
                &table,
                &tool,
                joint(start),
                joint(end),
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
            .unwrap();
        let error = sweep
            .check_motion(
                &table,
                &tool,
                start,
                end,
                TipFrame::WorkpieceTcp,
                MotionEnvelope::Linear,
            )
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("TCP clamp") && error.contains("cutter"),
            "{error}"
        );
    }
}
