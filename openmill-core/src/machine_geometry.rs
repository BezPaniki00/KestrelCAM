use crate::{Fixture, TableTable};
use anyhow::{ensure, Context, Result};
use nalgebra::{Isometry3, Point3, Translation3};
use serde::{Deserialize, Serialize};

/// Relative motion of a rigid machine component on an A/C trunnion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineMount {
    #[default]
    Fixed,
    Tilt,
    RotaryTable,
    /// Rigid body attached to the spindle carrier, translating with machine XYZ.
    /// `solid.position` is relative to the tool tip in machine coordinates.
    SpindleHead,
}

impl MachineMount {
    pub fn to_machine(self, table: &TableTable, angles_deg: [f64; 2]) -> Isometry3<f64> {
        let [a, c] = angles_deg;
        match self {
            Self::Fixed | Self::SpindleHead => Isometry3::identity(),
            Self::Tilt => table.workpiece_to_machine(a, 0.),
            Self::RotaryTable => table.workpiece_to_machine(a, c),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineBody {
    pub mount: MachineMount,
    /// Orientation and center at A=C=0. Relative to the pivot for Fixed/Tilt/RotaryTable,
    /// or relative to the tool tip for SpindleHead.
    pub solid: Fixture,
    pub check_tool: bool,
    /// When enabled, check collisions against the workpiece stock and fixtures.
    #[serde(default)]
    pub check_workpiece: bool,
}

impl MachineBody {
    /// The workpiece-frame pose used to draw the body during verification.
    pub fn project_pose(&self, table: &TableTable, angles_deg: [f64; 2]) -> Isometry3<f64> {
        self.project_pose_with_tip(table, angles_deg, None)
    }

    /// Workpiece-frame pose with an optional machine-frame tool tip for `SpindleHead` bodies.
    pub fn project_pose_with_tip(
        &self,
        table: &TableTable,
        angles_deg: [f64; 2],
        machine_tip: Option<Point3<f64>>,
    ) -> Isometry3<f64> {
        let to_workpiece = table
            .workpiece_to_machine(angles_deg[0], angles_deg[1])
            .inverse();
        if self.mount == MachineMount::SpindleHead {
            return match machine_tip {
                Some(tip) => to_workpiece * Translation3::from(tip.coords) * self.solid.transform(),
                None => Translation3::from(table.config().pivot_offset) * self.solid.transform(),
            };
        }
        to_workpiece
            * self.mount.to_machine(table, angles_deg)
            * Translation3::from(table.config().pivot_offset)
            * self.solid.transform()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineGeometry {
    pub bodies: Vec<MachineBody>,
    /// Configured collision pairs. Bodies that mate by design can be left out.
    #[serde(default)]
    pub pairs: Vec<[usize; 2]>,
}

impl MachineGeometry {
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty() && self.pairs.is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        for body in &self.bodies {
            body.solid
                .validate()
                .with_context(|| format!("Invalid machine body '{}'", body.solid.name))?;
        }
        let mut seen = std::collections::BTreeSet::new();
        for &[a, b] in &self.pairs {
            ensure!(
                a != b && a < self.bodies.len() && b < self.bodies.len(),
                "Invalid machine collision pair"
            );
            ensure!(
                seen.insert([a.min(b), a.max(b)]),
                "Duplicate machine collision pair"
            );
        }
        Ok(())
    }

    pub fn remove(&mut self, index: usize) {
        if index >= self.bodies.len() {
            return;
        }
        self.bodies.remove(index);
        self.pairs.retain(|pair| !pair.contains(&index));
        for member in self.pairs.iter_mut().flatten() {
            if *member > index {
                *member -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletion_keeps_collision_pairs_attached_to_the_correct_bodies() {
        let bodies = ["Base", "Guard", "Table", "Cradle"]
            .map(|name| MachineBody {
                mount: MachineMount::Fixed,
                solid: Fixture::new_box(name, [1.; 3], [0.; 3]),
                check_tool: true,
                check_workpiece: false,
            })
            .into();
        let mut geometry = MachineGeometry {
            bodies,
            pairs: vec![[1, 2], [0, 3], [2, 3]],
        };
        geometry.remove(1);
        assert_eq!(geometry.pairs, vec![[0, 2], [1, 2]]);
        assert_eq!(geometry.bodies[1].solid.name, "Table");
        geometry.validate().unwrap();
    }

    #[test]
    fn rotary_table_and_cradle_use_different_c_transforms() {
        let mut machine = crate::kinematics::default_trunnion_config();
        machine.pivot_offset = nalgebra::Vector3::new(4., 7., -18.);
        let table = TableTable::new(machine).unwrap();
        let solid = Fixture::new_box("Test body", [1.; 3], [10., 0., 0.]);
        let mut body = MachineBody {
            mount: MachineMount::RotaryTable,
            solid,
            check_tool: true,
            check_workpiece: false,
        };
        let table_pose = body.project_pose(&table, [35., 90.]).translation.vector;
        assert!((table_pose - nalgebra::Vector3::new(14., 7., -18.)).norm() < 1e-10);
        body.mount = MachineMount::Tilt;
        let cradle_pose = body.project_pose(&table, [35., 90.]).translation.vector;
        assert!((cradle_pose - nalgebra::Vector3::new(4., -3., -18.)).norm() < 1e-10);
    }
}
