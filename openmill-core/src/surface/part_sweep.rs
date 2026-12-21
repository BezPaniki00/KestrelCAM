//! Continuous checks of the non-cutting tool assembly against the target mesh.
use super::{
    assembly::{AssemblyPart, AssemblySettings, AxialAssembly, ClearanceCheck, MotionEnvelope},
    rigid_sweep::{tip, Motion, SweepVolume, TipFrame},
};
use crate::{stock_grid::ValidatedSolid, TableTable, WorkpieceModel};
use anyhow::{bail, Context, Result};
use nalgebra::{Point3, Vector3};
use parry3d::{bounding_volume::Aabb, query::PointQuery};
use std::{cell::OnceCell, fmt};

/// A confirmed encounter with the target model in the original project frame.
#[derive(Debug, Clone, Copy)]
pub struct PartContact {
    pub part: AssemblyPart,
    pub triangle: Option<usize>,
    /// A point on the affected triangle, or a point inside a closed solid.
    pub location: Point3<f64>,
    pub rapid: bool,
}

impl fmt::Display for PartContact {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Target part: {}", self.part)?;
        match self.triangle {
            None => write!(out, " is inside the solid model"),
            Some(face) if self.rapid => write!(out, " may hit triangle {} during rapid", face + 1),
            Some(face) => write!(out, " intersects triangle {}", face + 1),
        }
    }
}

impl std::error::Error for PartContact {}

pub struct PartSweep<'a> {
    model: &'a WorkpieceModel,
    origin: Vector3<f64>,
    solid: OnceCell<Option<ValidatedSolid>>,
}

impl<'a> PartSweep<'a> {
    /// Retain the existing mesh BVH in its original frame and translate each
    /// candidate by the same work zero used for the posted motion.
    pub fn new(model: &'a WorkpieceModel, origin: Vector3<f64>) -> Self {
        Self {
            model,
            origin,
            solid: OnceCell::new(),
        }
    }

    pub fn check_motion(
        &self,
        table: &TableTable,
        assembly: &AxialAssembly,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        envelope: MotionEnvelope,
    ) -> Result<()> {
        let motion = Motion::new(table, from, to, frame, envelope)?;
        let pivot = table.config().pivot_offset + self.origin;
        let bounds = self.model.mesh.local_aabb();
        let min = bounds.mins.cast::<f64>();
        let max = bounds.maxs.cast::<f64>();
        let extents = (min.coords - pivot).abs().sup(&(max.coords - pivot).abs());
        let radius = extents.norm();
        let mut intervals = 32_768;
        let mut pairs = 2_000_000_usize;
        let hit = motion
            .check(table, radius, &mut intervals, |volume| {
                self.check_surface(assembly, volume, &mut pairs)
            })
            .context("Cannot verify target-part clearance")?;
        if let Some(hit) = hit {
            bail!(hit);
        }

        // A connected assembly can start fully embedded without its surface
        // crossing any triangle. One interior probe per convex segment
        // detects this case on validated closed solids. Open target surfaces
        // still participate in the boundary check above.
        let transform = table.workpiece_to_machine(from[3], from[4]);
        let tip = match frame {
            TipFrame::Machine => tip(from),
            TipFrame::WorkpieceTcp => transform * tip(from),
        };
        for segment in assembly
            .parts
            .iter()
            .filter(|part| part.part != AssemblyPart::Cutter)
        {
            let middle = tip + Vector3::z() * ((segment.bottom_z + segment.top_z) * 0.5);
            let point = transform.inverse_transform_point(&middle) + self.origin;
            if (0..3).any(|axis| point[axis] < min[axis] || point[axis] > max[axis]) {
                continue;
            }
            if let Some(solid) = self
                .solid
                .get_or_init(|| ValidatedSolid::from_mesh(&self.model.mesh).ok())
            {
                if solid.contains(point.into())? {
                    bail!(PartContact {
                        part: segment.part,
                        triangle: None,
                        location: point,
                        rapid: false
                    });
                }
            }
        }
        Ok(())
    }

    fn check_surface(
        &self,
        assembly: &AxialAssembly,
        volume: &SweepVolume,
        pairs: &mut usize,
    ) -> Result<Option<PartContact>> {
        let settings = AssemblySettings {
            clearance_mm: volume.margin,
            ..Default::default()
        };
        let mut candidates = Vec::new();
        for segment in assembly
            .parts
            .iter()
            .filter(|part| part.part != AssemblyPart::Cutter)
        {
            let (low, high) = segment.bounds(volume.from, volume.to);
            let low = Point3::from(low);
            let high = Point3::from(high);
            let inverse = volume.transform.inverse();
            let center = inverse * (low + (high - low) * 0.5) + self.origin;
            let half = (high - low) * 0.5 + Vector3::repeat(volume.margin);
            let extents = inverse.rotation.to_rotation_matrix().matrix().abs() * half;
            let scale = center
                .coords
                .amax()
                .max(extents.amax())
                .max(volume.from.coords.amax())
                .max(volume.to.coords.amax())
                .max(self.origin.amax())
                .max(volume.transform.translation.vector.amax());
            let padded = extents + Vector3::repeat(scale * 4096. * f64::EPSILON + 1e-9);
            let query = Aabb::new((center - padded).cast(), (center + padded).cast());
            candidates.clear();
            self.model
                .mesh
                .qbvh()
                .intersect_aabb(&query, &mut candidates);
            *pairs = pairs
                .checked_sub(candidates.len())
                .context("Target mesh sweep exceeds its triangle-pair budget")?;
            for &index in &candidates {
                let triangle = self.model.mesh.triangle(index);
                let vertices = [triangle.a, triangle.b, triangle.c]
                    .map(|point| volume.transform * (point.cast::<f64>() - self.origin));
                let check = segment
                    .check_triangle_motion(
                        volume.from,
                        volume.to,
                        &vertices,
                        settings,
                        volume.envelope,
                    )
                    .with_context(|| {
                        format!("{} vs. target triangle {}", segment.part, index + 1)
                    })?;
                if matches!(check, ClearanceCheck::Collision { .. }) {
                    let anchor = volume.from
                        + (volume.to - volume.from) * 0.5
                        + Vector3::z() * ((segment.bottom_z + segment.top_z) * 0.5);
                    let original = inverse * anchor + self.origin;
                    let location = triangle
                        .project_local_point(&original.cast(), false)
                        .point
                        .cast();
                    return Ok(Some(PartContact {
                        part: segment.part,
                        triangle: Some(index as usize),
                        location,
                        rapid: volume.envelope == MotionEnvelope::AxisAlignedBox,
                    }));
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        kinematics::default_trunnion_config, model::StockShape, HolderOrigin, Tool, ToolHolder,
    };
    use parry3d::shape::TriMesh;

    fn face(vertices: [[f32; 3]; 3]) -> WorkpieceModel {
        WorkpieceModel::new(
            TriMesh::new(vertices.map(Point3::from).to_vec(), vec![[0, 1, 2]]),
            StockShape::ImportedModel,
        )
    }

    fn table(pivot: Vector3<f64>) -> TableTable {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = pivot;
        TableTable::new(machine).unwrap()
    }

    #[test]
    fn shank_crosses_triangle_interior_between_two_clear_positions() {
        let model = face([[0., -9., 7.], [0., 9., 7.], [0., 0., 20.]]);
        let sweep = PartSweep::new(&model, Vector3::zeros());
        let tool = AxialAssembly::for_part(&Tool::flat_end(1, "Bare tool", 2., 4.)).unwrap();
        let table = table(Vector3::zeros());
        let from = [-8., 0., 0., 0., 0.];
        let to = [8., 0., 0., 0., 0.];
        for envelope in [MotionEnvelope::Linear, MotionEnvelope::AxisAlignedBox] {
            let check = |start, end| {
                sweep.check_motion(&table, &tool, start, end, TipFrame::Machine, envelope)
            };
            check(from, from).unwrap();
            check(to, to).unwrap();
            let error = check(from, to).unwrap_err();
            let hit = error
                .downcast_ref::<PartContact>()
                .expect("interior contact");
            assert_eq!(hit.part, AssemblyPart::Shank);
            assert_eq!(hit.triangle, Some(0));
            assert_eq!(hit.rapid, envelope == MotionEnvelope::AxisAlignedBox);
        }
    }

    #[test]
    fn part_rotation_hits_between_clear_index_positions_with_shifted_zero() {
        let origin = Vector3::new(23., 48., 5.);
        let model = face([[22.8, 62., 11.], [23.2, 62., 11.], [23., 62.2, 13.]]);
        let sweep = PartSweep::new(&model, origin);
        let tool = AxialAssembly::for_part(&Tool::flat_end(1, "Bare tool", 1., 4.)).unwrap();
        let table = table(Vector3::zeros());
        let from = [0., 14.1, 0., -50., 0.];
        let to = [0., 14.1, 0., 50., 0.];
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
        check(from, from).unwrap();
        check(to, to).unwrap();
        let error = check(from, to).unwrap_err();
        let contact = error
            .downcast_ref::<PartContact>()
            .expect("rotating surface contact");
        assert_eq!(contact.part, AssemblyPart::Shank);
        assert!((contact.location.x - origin.x).abs() <= 0.2);
    }

    #[test]
    fn cutter_contact_is_allowed_but_configured_holder_contact_blocks_motion() {
        let cutter_only = face([[0.5, -0.5, 2.], [0.9, 0.5, 2.], [0.5, 0.5, 3.]]);
        let holder_only = face([[2.5, -0.5, 7.], [2.9, 0.5, 8.], [2.5, 0.5, 9.]]);
        let table = table(Vector3::zeros());
        let mut tool = Tool::flat_end(1, "T1", 2., 4.);
        tool.holder = Some(ToolHolder {
            name: "Wide holder".into(),
            profile: vec![(0., 4.), (10., 4.)],
            origin: HolderOrigin::LegacyHolderAtFluteEnd,
        });
        let check = |model: &WorkpieceModel, tool: &Tool| {
            PartSweep::new(model, Vector3::zeros()).check_motion(
                &table,
                &AxialAssembly::for_part(tool).unwrap(),
                [0.; 5],
                [0.; 5],
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
        };
        check(&cutter_only, &tool).unwrap();
        let error = check(&holder_only, &tool).unwrap_err();
        assert_eq!(
            error.downcast_ref::<PartContact>().unwrap().part,
            AssemblyPart::HolderSegment(0)
        );
        tool.holder.as_mut().unwrap().origin = HolderOrigin::HolderFaceAtOverallLength;
        check(&holder_only, &tool).unwrap();
    }

    #[test]
    fn first_known_pose_can_be_entirely_inside_a_closed_part() {
        let model = crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        let mut tool = Tool::flat_end(1, "Small cutter", 0.1, 0.1);
        tool.overall_length = 0.2;
        let tool = AxialAssembly::for_part(&tool).unwrap();
        let center = model.aabb.center();
        let pose = [
            f64::from(center.x),
            f64::from(center.y),
            f64::from(center.z),
            0.,
            0.,
        ];
        let error = PartSweep::new(&model, Vector3::zeros())
            .check_motion(
                &table(Vector3::zeros()),
                &tool,
                pose,
                pose,
                TipFrame::Machine,
                MotionEnvelope::Linear,
            )
            .unwrap_err();
        let contact = error.downcast_ref::<PartContact>().expect("embedded shank");
        assert_eq!(contact.part, AssemblyPart::Shank);
        assert_eq!(contact.triangle, None);
    }
}
