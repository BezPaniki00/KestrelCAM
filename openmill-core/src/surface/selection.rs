//! A projection target is a connected, smooth patch of the imported mesh.
//! Never remove other triangles from the contact or collision model.
use super::{
    upper_patch::{partition_upper_patch, upper_in_box, UpperPartitionSettings},
    SurfaceEnvelope,
};
use crate::{geometry2d::Region2, WorkpieceModel};
use anyhow::{ensure, Result};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
};
use nalgebra::{Point3, Vector3};
use parry3d::{
    query::{Ray, RayCast},
    shape::{FeatureId, TriMesh},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectionFace {
    pub seed: u32,
    /// Source coordinates, independent of placement. Never reuse an index
    /// after a model replacement or a change to STEP tessellation.
    pub mesh_stamp: u64,
    pub join_deg: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum SelectionError {
    #[error("Click a surface on the model.")]
    Miss,
    #[error("The source mesh changed. Select the projection face again.")]
    Stale,
    #[error("The selected surface is vertical or degenerate. Pick a face visible from above.")]
    Vertical,
    #[error("The selected surface is hidden or intersects another sheet. Select a face accessible from above.")]
    Hidden,
    #[error("The outline extends outside the selected surface near X{x:.6} Y{y:.6}. Move the design or choose a different face.")]
    Outside { x: f64, y: f64 },
    #[error("The face joining angle must be between 0 and 45 degrees.")]
    Angle,
    #[error(
        "The projection surface is too complex. Reduce mesh resolution or split the operation."
    )]
    Complex,
}

fn mesh_stamp(mesh: &TriMesh) -> u64 {
    // Stable change detector for ordered source triangles. Ignore differences
    // in vertex indexing between a welded import and a triangle soup.
    let mut stamp = 0xcbf29ce484222325u64;
    for &tri in mesh.indices() {
        for id in tri {
            for &value in mesh.vertices()[id as usize].iter() {
                let bits = if value == 0. { 0 } else { value.to_bits() };
                stamp = (stamp ^ u64::from(bits)).wrapping_mul(0x100000001b3);
            }
        }
    }
    stamp
}

impl ProjectionFace {
    pub fn pick(
        model: &WorkpieceModel,
        origin: Point3<f32>,
        direction: Vector3<f32>,
        join_deg: f64,
    ) -> Result<Self> {
        let ray = Ray::new(origin, direction);
        let hit = model
            .mesh
            .cast_local_ray_and_get_normal(&ray, f32::MAX, true)
            .ok_or(SelectionError::Miss)?;
        let FeatureId::Face(id) = hit.feature else {
            return Err(SelectionError::Miss.into());
        };
        // Parry adds the number of triangles to back-facing hits.
        let seed = id % model.mesh.indices().len() as u32;
        let [a, b, c] = model.mesh.indices()[seed as usize]
            .map(|i| model.mesh.vertices()[i as usize].cast::<f64>());
        ensure!((b - a).cross(&(c - a)).z != 0., SelectionError::Vertical);
        let p = ray.point_at(hit.time_of_impact).cast::<f64>();
        let surface = SurfaceEnvelope::from_model(model)?;
        let top = surface.height([p.x, p.y]).ok_or(SelectionError::Miss)?;
        let eps = 32. * f32::EPSILON as f64 * surface.coordinate_scale().max(1.);
        ensure!((top.z - p.z).abs() <= eps, SelectionError::Hidden);
        ensure!((0.0..=45.0).contains(&join_deg), SelectionError::Angle);
        Ok(Self {
            seed,
            mesh_stamp: mesh_stamp(&model.mesh_orig),
            join_deg,
        })
    }

    /// Weld by exact coordinates, not by a distance tolerance. In particular,
    /// a narrow real opening must never become an adjacency.
    pub fn resolve(&self, model: &WorkpieceModel) -> Result<Vec<bool>> {
        ensure!((0.0..=45.0).contains(&self.join_deg), SelectionError::Angle);
        let mesh = &model.mesh;
        let n = mesh.indices().len();
        ensure!(n <= 2_000_000, SelectionError::Complex);
        ensure!(
            (self.seed as usize) < n && mesh_stamp(&model.mesh_orig) == self.mesh_stamp,
            SelectionError::Stale
        );
        let mut ids = HashMap::new();
        let welded: Vec<_> = model
            .mesh_orig
            .vertices()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let key = [p.x, p.y, p.z].map(|v| if v == 0. { 0 } else { v.to_bits() });
                *ids.entry(key).or_insert(i as u32)
            })
            .collect();
        drop(ids);
        let mut normals = Vec::with_capacity(n);
        let mut edges = Vec::with_capacity(3 * n);
        for (index, &tri) in mesh.indices().iter().enumerate() {
            let [a, b, c] = tri.map(|id| mesh.vertices()[id as usize].cast::<f64>());
            let raw = (b - a).cross(&(c - a));
            let normal = if raw.z == 0. {
                Vector3::zeros()
            } else {
                raw.normalize() * raw.z.signum()
            };
            normals.push(normal);
            let v = tri.map(|id| welded[id as usize]);
            for i in 0..3 {
                let (u, w) = (v[i], v[(i + 1) % 3]);
                // Adjacent XY triangles have opposite directed common edges
                // after winding normalization. Reject folded-back neighbours.
                edges.push((u.min(w), u.max(w), index as u32, (u < w) == (raw.z > 0.)));
            }
        }
        let seed = self.seed as usize;
        ensure!(normals[seed].z > 0., SelectionError::Vertical);
        edges.sort_unstable();
        let mut links = vec![[u32::MAX; 3]; n];
        let cos = self.join_deg.to_radians().cos();
        for group in edges.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
            let [a, b] = group else { continue };
            let (i, j) = (a.2 as usize, b.2 as usize);
            if i != j && a.3 != b.3 && normals[i].dot(&normals[j]) + 1e-14 >= cos {
                for (from, to) in [(i, j), (j, i)] {
                    if let Some(slot) = links[from].iter_mut().find(|x| **x == u32::MAX) {
                        *slot = to as u32;
                    }
                }
            }
        }
        let mut selected = vec![false; n];
        let mut stack = vec![seed];
        selected[seed] = true;
        while let Some(i) = stack.pop() {
            for j in links[i] {
                if j != u32::MAX && !selected[j as usize] {
                    selected[j as usize] = true;
                    stack.push(j as usize);
                }
            }
        }
        Ok(selected)
    }
}

/// Check the entire filled region, including holes between tool passes. Use
/// only triangles proven upper on the original mesh. The projector also checks
/// every continuous upper span, independently of polygon quantization.
pub(crate) fn check_region(
    surface: &SurfaceEnvelope,
    mask: &[bool],
    region: &Region2,
    max_slope: f64,
) -> Result<()> {
    let Some((low, high)) = region.bounds() else {
        return Ok(());
    };
    let mut cover = Vec::new();
    let mut hidden = false;
    let mut budget = 250_000usize;
    for tri in surface.triangles_in_box(low, high)? {
        if !mask[tri.triangle_index] {
            continue;
        }
        let [a, b, c] = tri.vertices;
        let normal = (b - a).cross(&(c - a));
        if normal.normalize().z.abs() + 1e-12 < max_slope.to_radians().cos() {
            continue;
        }
        // A small overhang outside the drawing must not invalidate an
        // entire large triangle. Only certified upper pieces add coverage.
        if upper_in_box(surface, tri.clone(), low, high)? {
            let mut face = tri.vertices.map(|p| [p.x, p.y]);
            if normal.z < 0. {
                face.swap(1, 2);
            }
            cover.push(face.to_vec());
            continue;
        }
        ensure!(budget > 0, SelectionError::Complex);
        let parts = partition_upper_patch(
            surface,
            tri.triangle_index,
            UpperPartitionSettings {
                max_cells: budget.min(2048),
                max_depth: 20,
            },
        )?;
        budget -= parts.examined_cells;
        hidden |= !parts.hidden.is_empty() || !parts.unresolved.is_empty();
        for patch in parts.upper {
            let [a, b, c] = patch.triangle().vertices;
            let mut face = [a, b, c].map(|p| [p.x, p.y]);
            if (b - a).cross(&(c - a)).z < 0. {
                face.swap(1, 2);
            }
            cover.push(face.to_vec());
        }
    }
    let missing =
        region
            .rings
            .overlay_as::<i64>(&cover, OverlayRule::Difference, FillRule::NonZero);
    if let Some(&[x, y]) = missing.iter().flatten().flatten().next() {
        if let Some(hit) = surface
            .height([x, y])
            .filter(|hit| mask[hit.triangle_index])
        {
            let actual = hit.normal.z.clamp(-1., 1.).acos().to_degrees();
            if actual > max_slope + 1e-10 {
                return Err(super::envelope::ExcessSlope {
                    x,
                    y,
                    actual,
                    limit: max_slope,
                }
                .into());
            }
        }
        ensure!(!hidden, SelectionError::Hidden);
        return Err(SelectionError::Outside { x, y }.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(rects: &[[f32; 5]]) -> WorkpieceModel {
        let mut points = Vec::new();
        let mut faces = Vec::new();
        for &[x, y, w, h, z] in rects {
            // Separate vertices on the diagonal, with reversed winding.
            for triangle in [
                [[x, y], [x + w, y], [x + w, y + h]],
                [[x, y], [x, y + h], [x + w, y + h]],
            ] {
                let i = points.len() as u32;
                points.extend(triangle.map(|[a, b]| Point3::new(a, b, z)));
                faces.push([i, i + 1, i + 2]);
            }
        }
        WorkpieceModel::with_uniform_stock(TriMesh::new(points, faces), 1.)
    }

    fn rect(x: f64, y: f64, side: f64) -> Region2 {
        Region2::new(
            vec![vec![
                [x, y],
                [x + side, y],
                [x + side, y + side],
                [x, y + side],
            ]],
            0.001,
        )
        .unwrap()
    }

    #[test]
    fn disconnected_plates_cannot_share_a_projection_target() {
        let model = panel(&[[0., 0., 5., 5., 2.], [5.01, 0., 5., 5., 2.]]);
        let target =
            ProjectionFace::pick(&model, Point3::new(1., 3., 5.), -Vector3::z(), 10.).unwrap();
        let mask = target.resolve(&model).unwrap();
        assert_eq!(mask, [true, true, false, false]);
        let surface = SurfaceEnvelope::from_model(&model).unwrap();
        check_region(&surface, &mask, &rect(1., 1., 3.), 60.).unwrap();
        assert!(check_region(&surface, &mask, &rect(6., 1., 3.), 60.).is_err());
        assert!(check_region(&surface, &mask, &rect(3., 1., 2.01), 60.).is_err());
        let mut moved = model.clone();
        moved.set_position(Vector3::new(20., 0., 1.));
        let saved: ProjectionFace =
            serde_json::from_str(&serde_json::to_string(&target).unwrap()).unwrap();
        assert_eq!(saved.resolve(&moved).unwrap(), mask);
        assert!(saved
            .resolve(&panel(&[[0., 0., 5., 5., 2.1], [5.01, 0., 5., 5., 2.]]))
            .is_err());
    }

    #[test]
    fn hidden_or_pierced_sheet_is_not_a_valid_target() {
        let model = panel(&[[0., 0., 6., 6., 2.], [2., 2., 0.02, 0.02, 3.]]);
        assert!(
            ProjectionFace::pick(&model, Point3::new(2.01, 2.01, 0.), Vector3::z(), 10.).is_err()
        );
        let target =
            ProjectionFace::pick(&model, Point3::new(1., 3., 5.), -Vector3::z(), 10.).unwrap();
        let surface = SurfaceEnvelope::from_model(&model).unwrap();
        check_region(
            &surface,
            &target.resolve(&model).unwrap(),
            &rect(3., 3., 1.),
            60.,
        )
        .unwrap();
        assert!(check_region(
            &surface,
            &target.resolve(&model).unwrap(),
            &rect(1., 1., 4.),
            60.
        )
        .is_err());
    }
}
