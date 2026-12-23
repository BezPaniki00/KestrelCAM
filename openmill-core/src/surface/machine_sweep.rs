//! Continuous checks of machine components against one another and the tool.
use super::{
    assembly::{
        AssemblyPart, AssemblySettings, AxialAssembly, ClearanceCheck, FixtureSupport,
        MotionEnvelope,
    },
    fixture_sweep::FixtureContactKind,
    rigid_sweep::{Motion, SweepVolume, TipFrame},
};
use crate::{Fixture, MachineMount, TableTable};
use anyhow::{bail, ensure, Context, Result};
use nalgebra::{Point3, Vector3};
use parry3d::bounding_volume::Aabb;

struct Body {
    name: String,
    mount: MachineMount,
    support: FixtureSupport,
    center: Point3<f64>,
    radius: f64,
}

struct WorkpieceObstacle {
    name: String,
    support: FixtureSupport,
    center: Point3<f64>,
    radius: f64,
}

pub struct MachineSweep {
    bodies: Vec<Body>,
    tool_bodies: Vec<usize>,
    workpiece_bodies: Vec<usize>,
    workpiece: Vec<WorkpieceObstacle>,
    pairs: Vec<[usize; 2]>,
    head_pairs: Vec<[usize; 2]>,
    project_origin: Vector3<f64>,
}

#[derive(Debug, Clone)]
pub struct MachineContact {
    pub body_index: usize,
    pub body_name: String,
    pub other_body: Option<(usize, String)>,
    pub tool_part: Option<AssemblyPart>,
    pub workpiece_part: Option<String>,
    pub kind: FixtureContactKind,
    pub location: Point3<f64>,
    pub angles_deg: [f64; 2],
}

impl std::fmt::Display for MachineContact {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Machine body '{}'", self.body_name)?;
        if let Some((_, name)) = &self.other_body {
            write!(out, " / machine body '{name}'")?;
        }
        if let Some(part) = self.tool_part {
            write!(out, " / {part}")?;
        }
        if let Some(wp) = &self.workpiece_part {
            write!(out, " / {wp}")?;
        }
        let detail = match self.kind {
            FixtureContactKind::Feed => "overlap in the posted motion",
            FixtureContactKind::RapidEnvelope => "overlap in the possible rapid envelope",
            FixtureContactKind::Unresolved => "clearance could not be established",
        };
        write!(out, ": {detail}")
    }
}

impl std::error::Error for MachineContact {}

struct Witness {
    point: Point3<f64>,
    angles_deg: [f64; 2],
}

impl Witness {
    fn from_volume(check: ClearanceCheck, volume: &SweepVolume) -> Option<Self> {
        let ClearanceCheck::Collision { obstacle_point, .. } = check else {
            return None;
        };
        Some(Self {
            point: volume.transform.inverse_transform_point(&obstacle_point),
            angles_deg: volume.angles_deg,
        })
    }
}

impl Body {
    fn support_at(&self, table: &TableTable, angles_deg: [f64; 2]) -> FixtureSupport {
        self.support
            .transformed(&self.mount.to_machine(table, angles_deg))
    }

    fn location_at(&self, table: &TableTable, angles_deg: [f64; 2]) -> Point3<f64> {
        let center = self.mount.to_machine(table, angles_deg) * self.center;
        table
            .workpiece_to_machine(angles_deg[0], angles_deg[1])
            .inverse_transform_point(&center)
    }
}

impl MachineSweep {
    pub fn new(table: &TableTable, project_origin: Vector3<f64>) -> Result<Self> {
        let machine = table.config();
        machine.geometry.validate()?;
        let pivot = machine.pivot_offset;
        let mut tool_bodies = Vec::new();
        let mut workpiece_bodies = Vec::new();
        let mut bodies = Vec::with_capacity(machine.geometry.bodies.len());
        for (index, body) in machine.geometry.bodies.iter().enumerate() {
            let mut solid = body.solid.clone();
            let (center, radius) = if body.mount == MachineMount::SpindleHead {
                // SpindleHead positions are relative to the tool tip in machine coordinates.
                (Point3::from(solid.position), 0.)
            } else {
                let center = Point3::from(solid.position) + pivot;
                solid.position = center.into();
                (center, 0.)
            };
            let support = FixtureSupport::from_fixture(&solid)?;
            let radius = if matches!(body.mount, MachineMount::Fixed | MachineMount::SpindleHead) {
                radius
            } else {
                support.radius_about(pivot)
            };
            bodies.push(Body {
                name: solid.name,
                mount: body.mount,
                support,
                center,
                radius,
            });
            if body.check_tool && body.mount != MachineMount::SpindleHead {
                tool_bodies.push(index);
            }
            if body.check_workpiece {
                workpiece_bodies.push(index);
            }
        }
        let mut pairs = Vec::new();
        let mut head_pairs = Vec::new();
        for &pair in &machine.geometry.pairs {
            if bodies[pair[0]].mount == MachineMount::SpindleHead
                || bodies[pair[1]].mount == MachineMount::SpindleHead
            {
                head_pairs.push(pair);
            } else {
                pairs.push(pair);
            }
        }
        Ok(Self {
            bodies,
            tool_bodies,
            workpiece_bodies,
            workpiece: Vec::new(),
            pairs,
            head_pairs,
            project_origin,
        })
    }

    /// Attach workholding fixtures and optional stock bounding box (in project coordinates)
    /// to be checked against machine bodies marked with `check_workpiece`.
    pub fn set_workpiece(
        &mut self,
        table: &TableTable,
        fixtures: &[Fixture],
        stock_aabb: Option<Aabb>,
    ) -> Result<()> {
        let bounds = stock_aabb.map(|aabb| {
            (
                [aabb.mins.x as f64, aabb.mins.y as f64, aabb.mins.z as f64],
                [aabb.maxs.x as f64, aabb.maxs.y as f64, aabb.maxs.z as f64],
            )
        });
        self.set_workpiece_bounds(table, fixtures, bounds)
    }

    /// Same as [`Self::set_workpiece`] using plain f64 bounds `(mins, maxs)` so callers
    /// do not need a direct `parry3d` dependency.
    pub fn set_workpiece_bounds(
        &mut self,
        table: &TableTable,
        fixtures: &[Fixture],
        stock_bounds: Option<([f64; 3], [f64; 3])>,
    ) -> Result<()> {
        let mut obstacles = Vec::with_capacity(fixtures.len() + usize::from(stock_bounds.is_some()));
        let pivot = table.config().pivot_offset;
        for fixture in fixtures {
            let mut programmed = fixture.clone();
            programmed.position = (Point3::from(fixture.position) - self.project_origin).into();
            let support = FixtureSupport::from_fixture(&programmed)
                .with_context(|| format!("Invalid fixture '{}'", fixture.name))?;
            let radius = support.radius_about(pivot);
            obstacles.push(WorkpieceObstacle {
                name: format!("Fixture '{}'", fixture.name),
                support,
                center: Point3::from(programmed.position),
                radius,
            });
        }
        if let Some((mins, maxs)) = stock_bounds {
            let half = [
                (maxs[0] - mins[0]) * 0.5,
                (maxs[1] - mins[1]) * 0.5,
                (maxs[2] - mins[2]) * 0.5,
            ];
            ensure!(
                half.into_iter().all(|h| h.is_finite() && h > 0.),
                "Invalid stock bounds for machine collision checks"
            );
            let center = [
                mins[0] + half[0] - self.project_origin.x,
                mins[1] + half[1] - self.project_origin.y,
                mins[2] + half[2] - self.project_origin.z,
            ];
            let stock = Fixture::new_box("Stock", half, center);
            let support = FixtureSupport::from_fixture(&stock)?;
            let radius = support.radius_about(pivot);
            ensure!(radius.is_finite(), "Invalid stock radius for machine collision checks");
            obstacles.push(WorkpieceObstacle {
                name: "Stock".into(),
                support,
                center: Point3::from(center),
                radius,
            });
        }
        self.workpiece = obstacles;
        Ok(())
    }

    pub fn has_tool_checks(&self) -> bool {
        !self.tool_bodies.is_empty()
    }

    pub fn has_head_checks(&self) -> bool {
        !self.head_pairs.is_empty()
            || (!self.workpiece.is_empty()
                && self
                    .workpiece_bodies
                    .iter()
                    .any(|&i| self.bodies[i].mount == MachineMount::SpindleHead))
    }

    pub fn has_workpiece_rotary_checks(&self) -> bool {
        !self.workpiece.is_empty()
            && self
                .workpiece_bodies
                .iter()
                .any(|&i| matches!(self.bodies[i].mount, MachineMount::Fixed | MachineMount::Tilt))
    }

    pub fn has_rotary_checks(&self) -> bool {
        !self.pairs.is_empty() || self.has_workpiece_rotary_checks()
    }

    pub fn check_tool(
        &self,
        table: &TableTable,
        assembly: &AxialAssembly,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        envelope: MotionEnvelope,
    ) -> Result<()> {
        ensure!(
            self.tool_bodies.len().saturating_mul(assembly.parts.len()) <= 100_000,
            "Machine collision query exceeds its work budget"
        );
        let motion = Motion::new(table, from, to, frame, envelope)?;
        let mut budget = 32_768;
        let to_angles = [to[3], to[4]];
        for &index in &self.tool_bodies {
            let body = &self.bodies[index];
            for part in &assembly.parts {
                let witness = motion.check(table, body.radius, &mut budget, |volume| {
                    let obstacle = body.support_at(table, volume.angles_deg);
                    let settings = AssemblySettings {
                        clearance_mm: volume.margin,
                        ..Default::default()
                    };
                    let check = part.check_fixture(
                        volume.from,
                        volume.to,
                        &obstacle,
                        settings,
                        volume.envelope,
                    )?;
                    Ok(Witness::from_volume(check, volume))
                });
                let contact = |kind, point, angles_deg| MachineContact {
                    body_index: index,
                    body_name: body.name.clone(),
                    other_body: None,
                    tool_part: Some(part.part),
                    workpiece_part: None,
                    kind,
                    location: point + self.project_origin,
                    angles_deg,
                };
                if let Some(witness) = witness.with_context(|| {
                    contact(
                        FixtureContactKind::Unresolved,
                        body.location_at(table, to_angles),
                        to_angles,
                    )
                })? {
                    bail!(contact(
                        contact_kind(envelope),
                        witness.point,
                        witness.angles_deg
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn check_pairs(
        &self,
        table: &TableTable,
        from: [f64; 2],
        to: [f64; 2],
        envelope: MotionEnvelope,
    ) -> Result<()> {
        if !self.has_rotary_checks() {
            return Ok(());
        }
        let rotary_only = |[a, c]: [f64; 2]| [0., 0., 0., a, c];
        let motion = Motion::new(
            table,
            rotary_only(from),
            rotary_only(to),
            TipFrame::Machine,
            envelope,
        )?;
        let stationary = Motion::new(
            table,
            rotary_only(to),
            rotary_only(to),
            TipFrame::Machine,
            MotionEnvelope::Linear,
        )?;
        let mut budget = 32_768;
        for &[a, b] in &self.pairs {
            let (body_a, body_b) = (&self.bodies[a], &self.bodies[b]);
            // Bodies on the same rigid link cannot change their separation.
            let (sweep, radius) = if body_a.mount == body_b.mount {
                (stationary, 0.)
            } else {
                (motion, body_a.radius + body_b.radius)
            };
            let witness = sweep.check(table, radius, &mut budget, |volume| {
                let first = body_a.support_at(table, volume.angles_deg);
                let other = body_b.support_at(table, volume.angles_deg);
                let settings = AssemblySettings {
                    clearance_mm: volume.margin,
                    ..Default::default()
                };
                Ok(Witness::from_volume(
                    first.check_overlap(&other, settings)?,
                    volume,
                ))
            });
            let contact = |kind, point, angles_deg| MachineContact {
                body_index: b,
                body_name: body_b.name.clone(),
                other_body: Some((a, body_a.name.clone())),
                tool_part: None,
                workpiece_part: None,
                kind,
                location: point + self.project_origin,
                angles_deg,
            };
            if let Some(witness) = witness.with_context(|| {
                contact(
                    FixtureContactKind::Unresolved,
                    body_b.location_at(table, to),
                    to,
                )
            })? {
                bail!(contact(
                    contact_kind(envelope),
                    witness.point,
                    witness.angles_deg
                ));
            }
        }
        // Check stationary/tilt machine bodies against workpiece stock & fixtures on the A/C table.
        if !self.workpiece.is_empty() {
            for &body_idx in &self.workpiece_bodies {
                let body = &self.bodies[body_idx];
                if !matches!(body.mount, MachineMount::Fixed | MachineMount::Tilt) {
                    continue;
                }
                for wp in &self.workpiece {
                    let radius = body.radius + wp.radius;
                    let witness = motion.check(table, radius, &mut budget, |volume| {
                        let first = body.support_at(table, volume.angles_deg);
                        let other = wp.support.transformed(&volume.transform);
                        let settings = AssemblySettings {
                            clearance_mm: volume.margin,
                            ..Default::default()
                        };
                        Ok(Witness::from_volume(
                            first.check_overlap(&other, settings)?,
                            volume,
                        ))
                    });
                    let contact = |kind, point, angles_deg| MachineContact {
                        body_index: body_idx,
                        body_name: body.name.clone(),
                        other_body: None,
                        tool_part: None,
                        workpiece_part: Some(wp.name.clone()),
                        kind,
                        location: point + self.project_origin,
                        angles_deg,
                    };
                    if let Some(witness) = witness.with_context(|| {
                        contact(FixtureContactKind::Unresolved, wp.center, to)
                    })? {
                        bail!(contact(
                            contact_kind(envelope),
                            witness.point,
                            witness.angles_deg
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Check `SpindleHead` bodies (translating with machine XYZ) against paired
    /// stationary/rotary machine bodies and workpiece stock/fixtures.
    pub fn check_head(
        &self,
        table: &TableTable,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        envelope: MotionEnvelope,
    ) -> Result<()> {
        if !self.has_head_checks() {
            return Ok(());
        }
        let motion = Motion::new(table, from, to, frame, envelope)?;
        let mut budget = 32_768;
        let to_angles = [to[3], to[4]];

        for &[a, b] in &self.head_pairs {
            let a_head = self.bodies[a].mount == MachineMount::SpindleHead;
            let b_head = self.bodies[b].mount == MachineMount::SpindleHead;
            if a_head && b_head {
                // Two bodies on the same spindle carrier keep constant separation.
                let settings = AssemblySettings::default();
                if let ClearanceCheck::Collision { obstacle_point, .. } =
                    self.bodies[a]
                        .support
                        .check_overlap(&self.bodies[b].support, settings)?
                {
                    let to_wp = table
                        .workpiece_to_machine(to_angles[0], to_angles[1])
                        .inverse();
                    let point = to_wp * (obstacle_point + Vector3::new(to[0], to[1], to[2]));
                    bail!(MachineContact {
                        body_index: b,
                        body_name: self.bodies[b].name.clone(),
                        other_body: Some((a, self.bodies[a].name.clone())),
                        tool_part: None,
                        workpiece_part: None,
                        kind: contact_kind(envelope),
                        location: point + self.project_origin,
                        angles_deg: to_angles,
                    });
                }
                continue;
            }
            let (head_idx, other_idx) = if a_head { (a, b) } else { (b, a) };
            let head = &self.bodies[head_idx];
            let other = &self.bodies[other_idx];
            let witness = motion.check(table, other.radius, &mut budget, |volume| {
                let obstacle = other.support_at(table, volume.angles_deg);
                let settings = AssemblySettings {
                    clearance_mm: volume.margin,
                    ..Default::default()
                };
                Ok(Witness::from_volume(
                    head.support.check_swept_overlap(
                        volume.from,
                        volume.to,
                        &obstacle,
                        settings,
                        volume.envelope,
                    )?,
                    volume,
                ))
            });
            let contact = |kind, point, angles_deg| MachineContact {
                body_index: head_idx,
                body_name: head.name.clone(),
                other_body: Some((other_idx, other.name.clone())),
                tool_part: None,
                workpiece_part: None,
                kind,
                location: point + self.project_origin,
                angles_deg,
            };
            if let Some(witness) = witness.with_context(|| {
                contact(
                    FixtureContactKind::Unresolved,
                    other.location_at(table, to_angles),
                    to_angles,
                )
            })? {
                bail!(contact(
                    contact_kind(envelope),
                    witness.point,
                    witness.angles_deg
                ));
            }
        }

        if !self.workpiece.is_empty() {
            for &head_idx in &self.workpiece_bodies {
                let head = &self.bodies[head_idx];
                if head.mount != MachineMount::SpindleHead {
                    continue;
                }
                for wp in &self.workpiece {
                    let witness = motion.check(table, wp.radius, &mut budget, |volume| {
                        let obstacle = wp.support.transformed(&volume.transform);
                        let settings = AssemblySettings {
                            clearance_mm: volume.margin,
                            ..Default::default()
                        };
                        Ok(Witness::from_volume(
                            head.support.check_swept_overlap(
                                volume.from,
                                volume.to,
                                &obstacle,
                                settings,
                                volume.envelope,
                            )?,
                            volume,
                        ))
                    });
                    let contact = |kind, point, angles_deg| MachineContact {
                        body_index: head_idx,
                        body_name: head.name.clone(),
                        other_body: None,
                        tool_part: None,
                        workpiece_part: Some(wp.name.clone()),
                        kind,
                        location: point + self.project_origin,
                        angles_deg,
                    };
                    if let Some(witness) = witness.with_context(|| {
                        contact(FixtureContactKind::Unresolved, wp.center, to_angles)
                    })? {
                        bail!(contact(
                            contact_kind(envelope),
                            witness.point,
                            witness.angles_deg
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

fn contact_kind(envelope: MotionEnvelope) -> FixtureContactKind {
    match envelope {
        MotionEnvelope::Linear => FixtureContactKind::Feed,
        MotionEnvelope::AxisAlignedBox => FixtureContactKind::RapidEnvelope,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{kinematics::default_trunnion_config, Fixture, MachineBody, Tool};

    #[test]
    fn pair_intersects_only_midway_through_table_tilt() {
        let mut machine = default_trunnion_config();
        let project_origin = Vector3::new(-48., -10., 4.);
        machine.pivot_offset = Vector3::new(4., 7., -18.) - project_origin;
        machine.geometry.bodies = vec![
            MachineBody {
                mount: MachineMount::Fixed,
                solid: Fixture::new_box("Frame", [1.1; 3], [40., 10. * 3_f64.sqrt(), 10.]),
                check_tool: false,
                check_workpiece: false,
            },
            MachineBody {
                mount: MachineMount::Tilt,
                solid: Fixture::new_cylinder("Cradle", 0.9, 2.4, [40., 20., 0.]),
                check_tool: false,
                check_workpiece: false,
            },
        ];
        machine.geometry.pairs = vec![[0, 1]];
        let table = TableTable::new(machine.clone()).unwrap();
        let sweep = MachineSweep::new(&table, project_origin).unwrap();
        for angles in [[0., 0.], [60., 0.]] {
            sweep
                .check_pairs(&table, angles, angles, MotionEnvelope::Linear)
                .unwrap();
        }
        let error = sweep
            .check_pairs(&table, [0., 0.], [60., 0.], MotionEnvelope::AxisAlignedBox)
            .unwrap_err();
        let contact = error.downcast_ref::<MachineContact>().unwrap();
        assert_eq!(contact.kind, FixtureContactKind::RapidEnvelope);
        assert_eq!(contact.other_body, Some((0, "Frame".into())));
        assert_eq!(contact.body_index, 1);
        assert_eq!(contact.angles_deg, [30., 0.]);
        let local = machine.geometry.bodies[1]
            .project_pose(&table, contact.angles_deg)
            .inverse_transform_point(&(contact.location - project_origin));
        assert!(local.x.hypot(local.y) <= 0.900001 && local.z.abs() <= 1.200001);

        machine.geometry.pairs.clear();
        let disabled = TableTable::new(machine).unwrap();
        MachineSweep::new(&disabled, project_origin)
            .unwrap()
            .check_pairs(
                &disabled,
                [0., 0.],
                [60., 0.],
                MotionEnvelope::AxisAlignedBox,
            )
            .unwrap();
    }

    #[test]
    fn fixed_body_intercepts_cut_between_clear_tool_poses() {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::new(0., 0., -50.);
        machine.geometry.bodies.push(MachineBody {
            mount: MachineMount::Fixed,
            solid: Fixture::new_box("Guard", [0.07, 0.25, 0.6], [0., 0., 54.]),
            check_tool: true,
            check_workpiece: false,
        });
        let table = TableTable::new(machine).unwrap();
        let sweep = MachineSweep::new(&table, Vector3::zeros()).unwrap();
        let tool = AxialAssembly::for_fixtures(&Tool::flat_end(1, "T1", 2., 8.)).unwrap();
        let start = [-8., 0., 1., 0., 0.];
        let end = [8., 0., 1., 0., 0.];
        for pose in [start, end] {
            sweep
                .check_tool(
                    &table,
                    &tool,
                    pose,
                    pose,
                    TipFrame::Machine,
                    MotionEnvelope::Linear,
                )
                .unwrap();
        }
        let error = sweep
            .check_tool(
                &table,
                &tool,
                start,
                end,
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
            .unwrap_err();
        let hit = error.downcast_ref::<MachineContact>().unwrap();
        assert_eq!(hit.tool_part, Some(AssemblyPart::Cutter));
        assert_eq!(hit.kind, FixtureContactKind::Feed);
        assert!(hit.location.x.abs() <= 0.070001);
    }

    #[test]
    fn spindle_head_hits_fixed_body_mid_travel() {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::new(0., 0., -50.);
        machine.geometry.bodies = vec![
            MachineBody {
                mount: MachineMount::Fixed,
                solid: Fixture::new_box("Column", [2., 2., 10.], [0., 0., 70.]),
                check_tool: false,
                check_workpiece: false,
            },
            MachineBody {
                mount: MachineMount::SpindleHead,
                // Sits 20 mm above tool tip -> center at Z = tip.z + 20.
                solid: Fixture::new_box("Spindle housing", [5., 5., 8.], [0., 0., 20.]),
                check_tool: false,
                check_workpiece: false,
            },
        ];
        machine.geometry.pairs = vec![[0, 1]];
        let table = TableTable::new(machine).unwrap();
        let sweep = MachineSweep::new(&table, Vector3::zeros()).unwrap();
        let start = [-15., 0., 0., 0., 0.];
        let end = [15., 0., 0., 0., 0.];
        // Both endpoints are clear (|x|=15 > 2+5=7), mid-travel passes straight through column.
        for pose in [start, end] {
            sweep
                .check_head(&table, pose, pose, TipFrame::Machine, MotionEnvelope::Linear)
                .unwrap();
        }
        let err = sweep
            .check_head(&table, start, end, TipFrame::Machine, MotionEnvelope::Linear)
            .unwrap_err();
        let hit = err.downcast_ref::<MachineContact>().unwrap();
        assert_eq!(hit.body_name, "Spindle housing");
        assert_eq!(hit.other_body, Some((0, "Column".into())));
        assert_eq!(hit.kind, FixtureContactKind::Feed);
    }

    #[test]
    fn invalid_stock_cannot_silently_disable_spindle_head_checks() {
        let mut machine = default_trunnion_config();
        machine.geometry.bodies = vec![MachineBody {
            mount: MachineMount::SpindleHead,
            solid: Fixture::new_cylinder("Head", 2., 4., [0., 0., 10.]),
            check_tool: false,
            check_workpiece: true,
        }];
        let table = TableTable::new(machine).unwrap();
        let mut sweep = MachineSweep::new(&table, Vector3::new(10., 0., 0.)).unwrap();
        sweep.set_workpiece_bounds(&table, &[], Some(([9., -1., 9.], [11., 1., 11.]))).unwrap();
        for high in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(sweep.set_workpiece_bounds(&table, &[], Some(([0.; 3], [1., 1., high]))).is_err());
            assert!(sweep.has_head_checks());
        }
        let err = sweep.check_head(&table, [-10.,0.,0.,0.,0.], [10.,0.,0.,0.,0.],
            TipFrame::Machine, MotionEnvelope::Linear).unwrap_err();
        assert_eq!(err.downcast_ref::<MachineContact>().unwrap().workpiece_part.as_deref(), Some("Stock"));
    }

    #[test]
    fn spindle_head_hits_workpiece_stock_or_fixture() {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::new(0., 0., -50.);
        machine.geometry.bodies = vec![MachineBody {
            mount: MachineMount::SpindleHead,
            solid: Fixture::new_cylinder("Collet nut", 6., 10., [0., 0., 15.]),
            check_tool: false,
            check_workpiece: true,
        }];
        let table = TableTable::new(machine).unwrap();
        let mut sweep = MachineSweep::new(&table, Vector3::zeros()).unwrap();
        let clamp = Fixture::new_box("Tall clamp", [4., 4., 10.], [12., 0., 15.]);
        sweep.set_workpiece(&table, &[clamp], None).unwrap();
        assert!(sweep.has_head_checks());

        // Clear when high above clamp
        sweep
            .check_head(
                &table,
                [12., 0., 30., 0., 0.],
                [12., 0., 30., 0., 0.],
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
            .unwrap();
        // Hits clamp when plunging down to Z = 0
        let err = sweep
            .check_head(
                &table,
                [12., 0., 30., 0., 0.],
                [12., 0., 0., 0., 0.],
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
            .unwrap_err();
        let hit = err.downcast_ref::<MachineContact>().unwrap();
        assert_eq!(hit.workpiece_part.as_deref(), Some("Fixture 'Tall clamp'"));
    }

    #[test]
    fn workpiece_fixture_and_stock_hit_fixed_frame_during_table_tilt() {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::zeros();
        machine.geometry.bodies = vec![MachineBody {
            mount: MachineMount::Fixed,
            solid: Fixture::new_box("Frame", [2., 2., 2.], [0., 10. * 3_f64.sqrt(), 10.]),
            check_tool: false,
            check_workpiece: true,
        }];
        let table = TableTable::new(machine).unwrap();
        let mut sweep = MachineSweep::new(&table, Vector3::zeros()).unwrap();
        let stock = Aabb::new(Point3::new(-2., 18., -2.), Point3::new(2., 22., 2.));
        sweep.set_workpiece(&table, &[], Some(stock)).unwrap();
        assert!(sweep.has_workpiece_rotary_checks());

        for angles in [[0., 0.], [60., 0.]] {
            sweep
                .check_pairs(&table, angles, angles, MotionEnvelope::Linear)
                .unwrap();
        }
        let err = sweep
            .check_pairs(&table, [0., 0.], [60., 0.], MotionEnvelope::AxisAlignedBox)
            .unwrap_err();
        let hit = err.downcast_ref::<MachineContact>().unwrap();
        assert_eq!(hit.workpiece_part.as_deref(), Some("Stock"));
        assert_eq!(hit.kind, FixtureContactKind::RapidEnvelope);
    }
}
