use nalgebra::{Rotation3, Vector3};
use parry3d::bounding_volume::Aabb;
use parry3d::math::Point as PPoint;
use parry3d::shape::TriMesh;

// ── Stock shape ───────────────────────────────────────────────────────────────

/// Shape of the raw stock material before any cutting.
#[derive(Debug, Clone)]
pub enum StockShape {
    ImportedModel,
    /// Fixed rectangular block of explicit dimensions [mm], centred on part XY footprint
    /// with base aligned to part bottom Z (or origin when no model is loaded).
    FixedBox {
        width: f64,
        depth: f64,
        height: f64,
    },
    /// Rectangular block: each axis grown from the mesh AABB by `margin` [mm].
    BoundingBox {
        margin: Vector3<f64>,
    },
    /// Upright cylinder, centred on the mesh AABB footprint.
    Cylinder {
        /// Cylinder diameter [mm].
        diameter: f64,
        /// Cylinder height [mm].
        height: f64,
    },
}

// ── Workpiece model ───────────────────────────────────────────────────────────

/// A loaded part model plus stock definition used by toolpath strategies.
///
/// The `mesh` is the **finished** part shape, in **workpiece coordinates**
/// — that is, the import mesh translated by `position`. Strategies use
/// `mesh` and `aabb` directly without thinking about positioning.
///
/// `stock` describes what material we start from. Stock is always derived
/// from the part AABB (grown by margin or wrapped by a cylinder) so it
/// follows the part automatically when `position` changes.
#[derive(Clone)]
pub struct WorkpieceModel {
    /// Triangulated mesh of the finished part **with `position` baked in**
    /// (parry3d f32 precision).
    pub mesh: TriMesh,
    /// Axis-aligned bounding box of `mesh` in workpiece coordinates.
    pub aabb: Aabb,
    /// Raw-material stock shape.
    pub stock: StockShape,

    /// Original imported mesh (before any position offset). Stored so the
    /// user can move the model around the work area without compounding
    /// translations.
    pub mesh_orig: TriMesh,
    /// Face numbers are local to this import, preserved across rigid transforms.
    pub step_faces: std::sync::Arc<[crate::import::step::StepFace]>,
    /// Solid metadata (name, optional RGB color, counts) extracted from STEP XCAF.
    pub step_solids: std::sync::Arc<[crate::import::step::StepSolid]>,
    /// Translation applied to `mesh_orig` to place the part in the work
    /// area. Defaults to zero. Use [`set_position`] / [`set_transform`] to update —
    /// that rebuilds `mesh` and `aabb` from `mesh_orig`.
    pub position: Vector3<f64>,
    /// Euler XYZ orientation applied around the imported mesh's AABB center [degrees].
    pub rotation_deg: [f64; 3],
}

impl WorkpieceModel {
    /// Query the imported face identity without growing a CAM selection
    /// or discarding obstacles belonging to other solids.
    pub fn pick_step_face(
        &self, origin: PPoint<f32>, direction: Vector3<f32>,
    ) -> Option<&crate::import::step::StepFace> {
        use parry3d::{query::{Ray, RayCast}, shape::FeatureId};
        if self.step_faces.is_empty() { return None; }
        let hit = self.mesh.cast_local_ray_and_get_normal(&Ray::new(origin, direction), f32::MAX, true)?;
        let FeatureId::Face(id) = hit.feature else { return None };
        // Back-facing hits are offset by the triangle count.
        self.step_face_at(id as usize % self.mesh.indices().len())
    }

    pub fn step_face_at(&self, triangle: usize) -> Option<&crate::import::step::StepFace> {
        let index = self.step_faces.partition_point(|face| face.triangles.end <= triangle);
        self.step_faces.get(index).filter(|face| face.triangles.contains(&triangle))
    }

    /// Model stock must be a valid closed solid after its position is applied.
    pub fn validate_stock(&self) -> anyhow::Result<()> {
        if matches!(self.stock, StockShape::ImportedModel) {
            crate::stock_grid::ValidatedSolid::from_mesh(&self.mesh)?;
        }
        Ok(())
    }
    /// Build from a pre-constructed mesh and stock. AABB is computed from
    /// the mesh automatically. The imported mesh is stored both as the
    /// raw original (for re-positioning) and as the active workpiece-coord
    /// mesh (initially identical — `position` defaults to zero).
    pub fn new(mesh: TriMesh, stock: StockShape) -> Self {
        let aabb = *mesh.local_aabb();
        WorkpieceModel {
            mesh: mesh.clone(),
            aabb,
            stock,
            mesh_orig: mesh,
            step_faces: Default::default(),
            step_solids: Default::default(),
            position: Vector3::zeros(),
            rotation_deg: [0.0, 0.0, 0.0],
        }
    }

    /// Move the part in the work area while preserving current [`rotation_deg`].
    pub fn set_position(&mut self, position: Vector3<f64>) {
        self.set_transform(position, self.rotation_deg);
    }

    /// Apply Euler XYZ orientation [`rotation_deg`] around `mesh_orig`'s local AABB center,
    /// then translate by `position`. Rebuilds `mesh` and `aabb` cleanly without drift.
    pub fn set_transform(&mut self, position: Vector3<f64>, rotation_deg: [f64; 3]) {
        let orig_aabb = self.mesh_orig.local_aabb();
        let center = orig_aabb.center();
        let rot = Rotation3::from_euler_angles(
            rotation_deg[0].to_radians() as f32,
            rotation_deg[1].to_radians() as f32,
            rotation_deg[2].to_radians() as f32,
        );
        let dx = position.x as f32;
        let dy = position.y as f32;
        let dz = position.z as f32;
        let transformed_verts: Vec<PPoint<f32>> = self
            .mesh_orig
            .vertices()
            .iter()
            .map(|v| {
                let local = *v - center;
                let rotated = rot * local;
                PPoint::new(
                    center.x + rotated.x + dx,
                    center.y + rotated.y + dy,
                    center.z + rotated.z + dz,
                )
            })
            .collect();
        let tris: Vec<[u32; 3]> = self.mesh_orig.indices().to_vec();
        self.mesh = TriMesh::new(transformed_verts, tris);
        self.aabb = *self.mesh.local_aabb();
        self.position = position;
        self.rotation_deg = rotation_deg;
    }

    /// Convenience: bounding-box stock with a uniform margin on all sides [mm].
    pub fn with_uniform_stock(mesh: TriMesh, margin: f64) -> Self {
        let stock = StockShape::BoundingBox {
            margin: Vector3::new(margin, margin, margin),
        };
        Self::new(mesh, stock)
    }

    /// Axis-aligned bounding box of the **stock**, in workpiece coordinates.
    ///
    /// Roughing strategies should use this (not [`Self::aabb`]) when planning
    /// scan bounds — otherwise they only cover the part envelope and never
    /// clear the outer stock material.
    pub fn stock_aabb(&self) -> Aabb {
        match &self.stock {
            StockShape::ImportedModel => self.aabb,
            StockShape::FixedBox {
                width,
                depth,
                height,
            } => {
                let cx = (self.aabb.mins.x + self.aabb.maxs.x) * 0.5;
                let cy = (self.aabb.mins.y + self.aabb.maxs.y) * 0.5;
                let hx = (*width * 0.5) as f32;
                let hy = (*depth * 0.5) as f32;
                let z_min = self.aabb.mins.z;
                let z_max = z_min + *height as f32;
                Aabb::new(
                    PPoint::new(cx - hx, cy - hy, z_min),
                    PPoint::new(cx + hx, cy + hy, z_max),
                )
            }
            StockShape::BoundingBox { margin } => Aabb::new(
                PPoint::new(
                    self.aabb.mins.x - margin.x as f32,
                    self.aabb.mins.y - margin.y as f32,
                    self.aabb.mins.z - margin.z as f32,
                ),
                PPoint::new(
                    self.aabb.maxs.x + margin.x as f32,
                    self.aabb.maxs.y + margin.y as f32,
                    self.aabb.maxs.z + margin.z as f32,
                ),
            ),
            StockShape::Cylinder { diameter, height } => {
                let cx = (self.aabb.mins.x + self.aabb.maxs.x) * 0.5;
                let cy = (self.aabb.mins.y + self.aabb.maxs.y) * 0.5;
                let r = (*diameter * 0.5) as f32;
                let z_min = self.aabb.mins.z;
                let z_max = z_min + *height as f32;
                Aabb::new(
                    PPoint::new(cx - r, cy - r, z_min),
                    PPoint::new(cx + r, cy + r, z_max),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_transform_rotates_around_center_without_drift_and_computes_fixed_box_stock() {
        // Asymmetric box 40 x 20 x 10
        let verts = vec![
            PPoint::new(0.0, 0.0, 0.0),
            PPoint::new(40.0, 0.0, 0.0),
            PPoint::new(40.0, 20.0, 0.0),
            PPoint::new(0.0, 20.0, 0.0),
            PPoint::new(0.0, 0.0, 10.0),
            PPoint::new(40.0, 0.0, 10.0),
            PPoint::new(40.0, 20.0, 10.0),
            PPoint::new(0.0, 20.0, 10.0),
        ];
        let tris = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        let mut model = WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::FixedBox {
                width: 100.0,
                depth: 60.0,
                height: 25.0,
            },
        );
        // Rotate 90° around Z: width (X=40) and depth (Y=20) should swap -> X=20, Y=40
        model.set_transform(Vector3::new(0.0, 0.0, 0.0), [0.0, 0.0, 90.0]);
        let ext = model.aabb.maxs - model.aabb.mins;
        assert!((ext.x - 20.0).abs() < 1e-3, "ext.x={}", ext.x);
        assert!((ext.y - 40.0).abs() < 1e-3, "ext.y={}", ext.y);
        assert!((ext.z - 10.0).abs() < 1e-3, "ext.z={}", ext.z);

        let sb = model.stock_aabb();
        let s_ext = sb.maxs - sb.mins;
        assert!((s_ext.x - 100.0).abs() < 1e-3);
        assert!((s_ext.y - 60.0).abs() < 1e-3);
        assert!((s_ext.z - 25.0).abs() < 1e-3);
    }
}
