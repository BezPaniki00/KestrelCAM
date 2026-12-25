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
    /// Arbitrary closed manifold mesh stock.
    Mesh {
        mesh: std::sync::Arc<TriMesh>,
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
        match &self.stock {
            StockShape::ImportedModel => {
                crate::stock_grid::ValidatedSolid::from_mesh(&self.mesh)?;
            }
            StockShape::Mesh { mesh } => {
                crate::stock_grid::ValidatedSolid::from_mesh(mesh)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Convert a cylindrical STEP B-rep face into a [`crate::feature::Feature`] (`FeatureKind::Hole`),
    /// transforming its CAD analytical axis and origin through the current workpiece transform
    /// (`position`, `rotation_deg`, `scale`) around `mesh_orig`'s AABB center.
    ///
    /// Returns `None` if the face is not a cylinder, lacks analytical metadata, or has
    /// non-uniform radial scaling in the plane perpendicular to the cylinder axis.
    pub fn step_face_to_hole_feature(
        &self,
        face_id: u32,
        feature_id: u32,
    ) -> Option<crate::feature::Feature> {
        use parry3d::query::{Ray, RayCast};

        let face = self.step_faces.iter().find(|f| f.id == face_id)?;
        if face.surface != "Cylinder" || face.triangles.is_empty() {
            return None;
        }
        let origin_orig = nalgebra::Point3::from(face.origin_mm?);
        let axis_raw = Vector3::from(face.axis_or_normal?);
        let radius_orig = face.radius_mm?;
        if !radius_orig.is_finite() || radius_orig <= 0.0 || axis_raw.norm() <= 1e-9 {
            return None;
        }
        let axis_orig = axis_raw.normalize();

        let clean_scale = self.scale.map(|s| {
            if s.is_finite() {
                s.clamp(0.001, 1000.0)
            } else {
                1.0
            }
        });
        let [sx, sy, sz] = clean_scale;

        // Orthonormal basis (u, v) in the plane perpendicular to `axis_orig`.
        let ref_vec = if axis_orig.z.abs() < 0.9 {
            Vector3::z()
        } else {
            Vector3::x()
        };
        let u = axis_orig.cross(&ref_vec).normalize();
        let v = axis_orig.cross(&u).normalize();
        let su = Vector3::new(u.x * sx, u.y * sy, u.z * sz);
        let sv = Vector3::new(v.x * sx, v.y * sy, v.z * sz);
        let ru = su.norm();
        let rv = sv.norm();
        if !ru.is_finite()
            || !rv.is_finite()
            || ru <= 1e-6
            || rv <= 1e-6
            || (ru - rv).abs() > 1e-4 * ru.max(rv)
            || su.dot(&sv).abs() > 1e-4 * ru * rv
        {
            return None;
        }
        let radial_scale = (ru + rv) * 0.5;

        let orig_center = self.mesh_orig.local_aabb().center();
        let center64 = Vector3::new(
            orig_center.x as f64,
            orig_center.y as f64,
            orig_center.z as f64,
        );
        let rot = Rotation3::from_euler_angles(
            self.rotation_deg[0].to_radians(),
            self.rotation_deg[1].to_radians(),
            self.rotation_deg[2].to_radians(),
        );

        let local_o = origin_orig.coords - center64;
        let scaled_o = Vector3::new(local_o.x * sx, local_o.y * sy, local_o.z * sz);
        let origin_world = nalgebra::Point3::from(center64 + rot * scaled_o + self.position);

        let scaled_a = Vector3::new(axis_orig.x * sx, axis_orig.y * sy, axis_orig.z * sz);
        if scaled_a.norm() <= 1e-9 {
            return None;
        }
        let axis_dir = (rot * scaled_a).normalize();

        let verts = self.mesh.vertices();
        let tris = self.mesh.indices();
        let mut s_min = f64::INFINITY;
        let mut s_max = f64::NEG_INFINITY;
        for t in face.triangles.clone() {
            let Some(idx) = tris.get(t) else { continue };
            for &vi in idx {
                let Some(pt) = verts.get(vi as usize) else {
                    continue;
                };
                let p = nalgebra::Point3::new(pt.x as f64, pt.y as f64, pt.z as f64);
                let s = (p - origin_world).dot(&axis_dir);
                s_min = s_min.min(s);
                s_max = s_max.max(s);
            }
        }
        if !s_min.is_finite() || !s_max.is_finite() {
            return None;
        }
        let depth = s_max - s_min;
        if depth <= 1e-5 {
            return None;
        }

        let end_plus = origin_world + axis_dir * s_max;
        let end_minus = origin_world + axis_dir * s_min;
        let ray_plus = Ray::new(
            PPoint::new(
                (end_plus.x + axis_dir.x * 0.05) as f32,
                (end_plus.y + axis_dir.y * 0.05) as f32,
                (end_plus.z + axis_dir.z * 0.05) as f32,
            ),
            Vector3::new(axis_dir.x as f32, axis_dir.y as f32, axis_dir.z as f32),
        );
        let ray_minus = Ray::new(
            PPoint::new(
                (end_minus.x - axis_dir.x * 0.05) as f32,
                (end_minus.y - axis_dir.y * 0.05) as f32,
                (end_minus.z - axis_dir.z * 0.05) as f32,
            ),
            Vector3::new(-axis_dir.x as f32, -axis_dir.y as f32, -axis_dir.z as f32),
        );
        let blocked_plus = self.mesh.cast_local_ray(&ray_plus, f32::MAX, true).is_some();
        let blocked_minus = self.mesh.cast_local_ray(&ray_minus, f32::MAX, true).is_some();
        let choose_plus = match (blocked_plus, blocked_minus) {
            (false, true) => true,
            (true, false) => false,
            _ => {
                if axis_dir.z.abs() > 1e-6 {
                    axis_dir.z > 0.0
                } else {
                    let c = self.aabb.center();
                    let c64 = nalgebra::Point3::new(c.x as f64, c.y as f64, c.z as f64);
                    (end_plus - c64).dot(&axis_dir) >= (end_minus - c64).dot(&(-axis_dir))
                }
            }
        };
        let (position, outward_axis) = if choose_plus {
            (end_plus, axis_dir)
        } else {
            (end_minus, -axis_dir)
        };
        let diameter = 2.0 * radius_orig * radial_scale;
        let label = format!(
            "STEP Ø{:.2} × {:.1}mm hole @ ({:.1}, {:.1}, {:.1})",
            diameter, depth, position.x, position.y, position.z
        );
        Some(crate::feature::Feature {
            id: feature_id,
            label,
            kind: crate::feature::FeatureKind::Hole {
                position,
                axis: outward_axis,
                diameter,
                depth,
            },
        })
    }

    /// Detect inward-facing cylindrical holes from STEP B-rep faces in workpiece coordinates.
    pub fn detect_step_holes(&self) -> Vec<crate::feature::Feature> {
        let verts = self.mesh.vertices();
        let tris = self.mesh.indices();
        let mut features: Vec<crate::feature::Feature> = Vec::new();
        let mut next_id = 1u32;

        for face in &*self.step_faces {
            if face.surface != "Cylinder" {
                continue;
            }
            let Some(feat) = self.step_face_to_hole_feature(face.id, next_id) else {
                continue;
            };
            let crate::feature::FeatureKind::Hole {
                position,
                axis,
                diameter,
                depth,
            } = feat.kind
            else {
                continue;
            };

            let mut inward = 0usize;
            let mut total = 0usize;
            for t in face.triangles.clone() {
                let Some(idx) = tris.get(t) else { continue };
                let (Some(a), Some(b), Some(c)) = (
                    verts.get(idx[0] as usize),
                    verts.get(idx[1] as usize),
                    verts.get(idx[2] as usize),
                ) else {
                    continue;
                };
                let p0 = Vector3::new(a.x as f64, a.y as f64, a.z as f64);
                let p1 = Vector3::new(b.x as f64, b.y as f64, b.z as f64);
                let p2 = Vector3::new(c.x as f64, c.y as f64, c.z as f64);
                let n = (p1 - p0).cross(&(p2 - p0));
                if n.norm() <= 1e-10 {
                    continue;
                }
                let tc = (p0 + p1 + p2) / 3.0;
                let offset = tc - position.coords;
                let radial = offset - axis * offset.dot(&axis);
                if radial.norm() <= 1e-8 {
                    continue;
                }
                total += 1;
                if n.dot(&radial) < 0.0 {
                    inward += 1;
                }
            }
            if total == 0 || inward * 2 <= total {
                continue;
            }

            // Merge split coaxial half-cylinder faces representing the same hole.
            let duplicate = features.iter().any(|existing| {
                let crate::feature::FeatureKind::Hole {
                    position: ep,
                    axis: ea,
                    diameter: ed,
                    depth: edep,
                } = existing.kind
                else {
                    return false;
                };
                if (ed - diameter).abs() > 1e-2 || ea.dot(&axis).abs() < 0.999 {
                    return false;
                }
                let delta = position - ep;
                let perp = delta - ea * delta.dot(&ea);
                perp.norm() < 1e-2 && (edep - depth).abs() < 1e-1
            });
            if duplicate {
                continue;
            }

            features.push(feat);
            next_id += 1;
        }
        features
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
            StockShape::Mesh { mesh } => *mesh.local_aabb(),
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
                area_mm2: None,
                axis_or_normal: None,
                origin_mm: None,
                radius_mm: None,
            },
            crate::import::step::StepFace {
                id: 2,
                solid: Some(2),
                surface: "plane",
                triangles: 1..2,
                color_rgb: None,
                area_mm2: None,
                axis_or_normal: None,
                origin_mm: None,
                radius_mm: None,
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

    #[test]
    fn step_face_to_hole_feature_transforms_and_rejects_non_uniform_radial_scale() {
        // Vertical cylinder centred at (5, 5), z=[0..10], r=3, inward-facing normals.
        let seg = 16usize;
        let r = 3.0f32;
        let mut verts = Vec::new();
        for z in [0.0f32, 10.0f32] {
            for i in 0..seg {
                let a = (i as f32) / (seg as f32) * std::f32::consts::TAU;
                verts.push(PPoint::new(5.0 + r * a.cos(), 5.0 + r * a.sin(), z));
            }
        }
        let mut tris = Vec::new();
        for i in 0..seg {
            let next = (i + 1) % seg;
            let b0 = i as u32;
            let b1 = next as u32;
            let t0 = (seg + i) as u32;
            let t1 = (seg + next) as u32;
            tris.push([t0, b1, b0]);
            tris.push([t0, t1, b1]);
        }
        let mut model = WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: Vector3::zeros(),
            },
        );
        model.step_faces = vec![crate::import::step::StepFace {
            id: 7,
            solid: Some(1),
            surface: "Cylinder",
            color_rgb: None,
            triangles: 0..model.mesh.indices().len(),
            area_mm2: Some(2.0 * std::f64::consts::PI * 3.0 * 10.0),
            axis_or_normal: Some([0.0, 0.0, 1.0]),
            origin_mm: Some([5.0, 5.0, 0.0]),
            radius_mm: Some(3.0),
        }]
        .into();

        // Uniform XY scale (2.0, 2.0, 1.5) + translate (10, -5, 4) -> diameter=12, depth=15
        model.set_transform_full(
            Vector3::new(10.0, -5.0, 4.0),
            [0.0, 0.0, 0.0],
            [2.0, 2.0, 1.5],
        );
        let holes = model.detect_step_holes();
        assert_eq!(holes.len(), 1);
        match holes[0].kind {
            crate::feature::FeatureKind::Hole {
                position,
                axis,
                diameter,
                depth,
            } => {
                assert!((diameter - 12.0).abs() < 1e-3, "diameter={diameter}");
                assert!((depth - 15.0).abs() < 1e-3, "depth={depth}");
                assert!((axis.z - 1.0).abs() < 1e-4, "axis={axis:?}");
                assert!((position.x - 15.0).abs() < 1e-3, "pos.x={}", position.x);
                assert!((position.y - 0.0).abs() < 1e-3, "pos.y={}", position.y);
            }
            _ => panic!("expected Hole feature"),
        }

        // Non-uniform XY scale -> elliptical bore -> rejected
        model.set_transform_full(Vector3::zeros(), [0.0, 0.0, 0.0], [2.0, 1.0, 1.0]);
        assert!(model.step_face_to_hole_feature(7, 1).is_none());
    }
}
