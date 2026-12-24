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
    /// Scale factors (X, Y, Z) applied around the imported mesh's AABB center before rotation.
    pub scale: [f64; 3],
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

    /// Compute the transformed world-space AABB for a single STEP solid by ID.
    pub fn step_solid_aabb(&self, solid_id: u32) -> Option<Aabb> {
        let verts = self.mesh.vertices();
        let tris = self.mesh.indices();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for face in self.step_faces.iter().filter(|f| f.solid == Some(solid_id)) {
            for t in face.triangles.clone() {
                let Some(idx) = tris.get(t) else { continue };
                for &vi in idx {
                    let Some(v) = verts.get(vi as usize) else { continue };
                    lo[0] = lo[0].min(v.x);
                    lo[1] = lo[1].min(v.y);
                    lo[2] = lo[2].min(v.z);
                    hi[0] = hi[0].max(v.x);
                    hi[1] = hi[1].max(v.y);
                    hi[2] = hi[2].max(v.z);
                }
            }
        }
        (lo[0].is_finite() && lo[1].is_finite() && lo[2].is_finite()).then(|| {
            Aabb::new(
                PPoint::new(lo[0], lo[1], lo[2]),
                PPoint::new(hi[0], hi[1], hi[2]),
            )
        })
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
            scale: [1.0, 1.0, 1.0],
        }
    }

    /// Move the part in the work area while preserving current [`rotation_deg`] and [`scale`].
    pub fn set_position(&mut self, position: Vector3<f64>) {
        self.set_transform_full(position, self.rotation_deg, self.scale);
    }

    /// Apply Euler XYZ orientation [`rotation_deg`] around `mesh_orig`'s local AABB center,
    /// preserving current [`scale`], then translate by `position`.
    pub fn set_transform(&mut self, position: Vector3<f64>, rotation_deg: [f64; 3]) {
        self.set_transform_full(position, rotation_deg, self.scale);
    }

    /// Apply non-uniform [`scale`], then Euler XYZ orientation [`rotation_deg`] around
    /// `mesh_orig`'s local AABB center, then translate by `position`.
    /// Rebuilds `mesh` and `aabb` cleanly without drift.
    pub fn set_transform_full(
        &mut self,
        position: Vector3<f64>,
        rotation_deg: [f64; 3],
        scale: [f64; 3],
    ) {
        let clean_scale = scale.map(|s| {
            if s.is_finite() {
                s.clamp(0.001, 1000.0)
            } else {
                1.0
            }
        });
        let orig_aabb = self.mesh_orig.local_aabb();
        let center = orig_aabb.center();
        let rot = Rotation3::from_euler_angles(
            rotation_deg[0].to_radians() as f32,
            rotation_deg[1].to_radians() as f32,
            rotation_deg[2].to_radians() as f32,
        );
        let sx = clean_scale[0] as f32;
        let sy = clean_scale[1] as f32;
        let sz = clean_scale[2] as f32;
        let dx = position.x as f32;
        let dy = position.y as f32;
        let dz = position.z as f32;
        let transformed_verts: Vec<PPoint<f32>> = self
            .mesh_orig
            .vertices()
            .iter()
            .map(|v| {
                let local = *v - center;
                let scaled = Vector3::new(local.x * sx, local.y * sy, local.z * sz);
                let rotated = rot * scaled;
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
        self.scale = clean_scale;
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

    #[test]
    fn set_transform_full_scales_rotates_translates_without_drift_and_clamps_invalid_scale() {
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
            StockShape::BoundingBox {
                margin: Vector3::zeros(),
            },
        );
        // Scale uniformly 2x -> 80 x 40 x 20
        model.set_transform_full(Vector3::zeros(), [0.0, 0.0, 0.0], [2.0, 2.0, 2.0]);
        let ext = model.aabb.maxs - model.aabb.mins;
        assert!((ext.x - 80.0).abs() < 1e-3, "ext.x={}", ext.x);
        assert!((ext.y - 40.0).abs() < 1e-3, "ext.y={}", ext.y);
        assert!((ext.z - 20.0).abs() < 1e-3, "ext.z={}", ext.z);
        assert_eq!(model.scale, [2.0, 2.0, 2.0]);

        // Non-uniform scale (1.5, 0.5, 3.0) -> (60, 10, 30), then Z+90° -> (10, 60, 30), shifted (+10, -5, +4)
        model.set_transform_full(
            Vector3::new(10.0, -5.0, 4.0),
            [0.0, 0.0, 90.0],
            [1.5, 0.5, 3.0],
        );
        let ext2 = model.aabb.maxs - model.aabb.mins;
        assert!((ext2.x - 10.0).abs() < 1e-3, "ext2.x={}", ext2.x);
        assert!((ext2.y - 60.0).abs() < 1e-3, "ext2.y={}", ext2.y);
        assert!((ext2.z - 30.0).abs() < 1e-3, "ext2.z={}", ext2.z);
        let center2 = model.aabb.center();
        assert!((center2.x - 30.0).abs() < 1e-3, "cx={}", center2.x);
        assert!((center2.y - 5.0).abs() < 1e-3, "cy={}", center2.y);
        assert!((center2.z - 9.0).abs() < 1e-3, "cz={}", center2.z);

        // Calling set_position preserves rotation & scale
        model.set_position(Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(model.scale, [1.5, 0.5, 3.0]);
        assert_eq!(model.rotation_deg, [0.0, 0.0, 90.0]);

        // Clamping non-positive / non-finite scale
        model.set_transform_full(Vector3::zeros(), [0.0; 3], [0.0, -5.0, f64::NAN]);
        assert_eq!(model.scale, [0.001, 0.001, 1.0]);
    }

    #[test]
    fn step_solid_aabb_tracks_distinct_solids_and_transforms() {
        let verts = vec![
            // Solid 1: [0..10, 0..10, 0..5]
            PPoint::new(0.0, 0.0, 0.0),
            PPoint::new(10.0, 0.0, 0.0),
            PPoint::new(10.0, 10.0, 5.0),
            // Solid 2: [20..40, 0..8, 0..4]
            PPoint::new(20.0, 0.0, 0.0),
            PPoint::new(40.0, 8.0, 0.0),
            PPoint::new(40.0, 8.0, 4.0),
        ];
        let tris = vec![[0, 1, 2], [3, 4, 5]];
        let mut model = WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: Vector3::zeros(),
            },
        );
        model.step_faces = vec![
            crate::import::step::StepFace {
                id: 1,
                solid: Some(1),
                surface: "plane",
                triangles: 0..1,
                color_rgb: None,
            },
            crate::import::step::StepFace {
                id: 2,
                solid: Some(2),
                surface: "plane",
                triangles: 1..2,
                color_rgb: None,
            },
        ]
        .into();
        let b1 = model.step_solid_aabb(1).unwrap();
        let b2 = model.step_solid_aabb(2).unwrap();
        assert!((b1.maxs.x - 10.0).abs() < 1e-3);
        assert!((b2.mins.x - 20.0).abs() < 1e-3 && (b2.maxs.x - 40.0).abs() < 1e-3);
        assert!(model.step_solid_aabb(99).is_none());

        model.set_transform_full(Vector3::new(5.0, 0.0, 0.0), [0.0; 3], [1.0; 3]);
        let b1_moved = model.step_solid_aabb(1).unwrap();
        assert!((b1_moved.mins.x - 5.0).abs() < 1e-3 && (b1_moved.maxs.x - 15.0).abs() < 1e-3);
    }
}
