//! General freeform surface UV toolpath mapping with metric-tensor distortion checks (Etap E14).

use crate::{Toolpath, ToolpathPoint};
use anyhow::{bail, ensure, Result};
use nalgebra::{Point3, Unit, Vector3};
use serde::{Deserialize, Serialize};

/// Triangulated 3D surface equipped with continuous per-vertex `(u, v)` chart coordinates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UvSurfacePatch {
    pub vertices: Vec<Point3<f64>>,
    pub uvs: Vec<[f64; 2]>,
    pub normals: Option<Vec<Vector3<f64>>>,
    pub triangles: Vec<[usize; 3]>,
}

impl UvSurfacePatch {
    /// Sample any parametric surface `eval(u, v) -> Point3<f64>` into a smooth UV mesh.
    pub fn from_parametric_grid(
        nu: usize,
        nv: usize,
        u_range: [f64; 2],
        v_range: [f64; 2],
        mut eval: impl FnMut(f64, f64) -> Point3<f64>,
    ) -> Result<Self> {
        ensure!(nu >= 1 && nv >= 1, "Grid resolution must be >= 1x1");
        let cols = nu + 1;
        let rows = nv + 1;
        let mut vertices = Vec::with_capacity(cols * rows);
        let mut uvs = Vec::with_capacity(cols * rows);
        let mut accum_normals = vec![Vector3::zeros(); cols * rows];

        for iy in 0..rows {
            let tv = iy as f64 / nv as f64;
            let v = v_range[0] + tv * (v_range[1] - v_range[0]);
            for ix in 0..cols {
                let tu = ix as f64 / nu as f64;
                let u = u_range[0] + tu * (u_range[1] - u_range[0]);
                vertices.push(eval(u, v));
                uvs.push([u, v]);
            }
        }

        let mut triangles = Vec::with_capacity(2 * nu * nv);
        for iy in 0..nv {
            for ix in 0..nu {
                let i00 = iy * cols + ix;
                let i10 = i00 + 1;
                let i01 = (iy + 1) * cols + ix;
                let i11 = i01 + 1;
                triangles.push([i00, i10, i11]);
                triangles.push([i00, i11, i01]);
            }
        }

        for &[a, b, c] in &triangles {
            let e1 = vertices[b] - vertices[a];
            let e2 = vertices[c] - vertices[a];
            let fnrm = e1.cross(&e2);
            accum_normals[a] += fnrm;
            accum_normals[b] += fnrm;
            accum_normals[c] += fnrm;
        }
        let normals = accum_normals
            .into_iter()
            .map(|n| {
                let len = n.norm();
                if len > 1e-12 {
                    n / len
                } else {
                    Vector3::z()
                }
            })
            .collect();

        Ok(Self {
            vertices,
            uvs,
            normals: Some(normals),
            triangles,
        })
    }

    /// Build a continuous top-projected UV patch from the upper-facing skin (`normal.z > 0.15`)
    /// of any `parry3d::shape::TriMesh`, mapping mesh XY bounds onto `[0, 1] x [0, 1]`.
    pub fn from_mesh_top_projection(mesh: &parry3d::shape::TriMesh) -> Result<Self> {
        let aabb = mesh.local_aabb();
        let dx = (aabb.maxs.x - aabb.mins.x) as f64;
        let dy = (aabb.maxs.y - aabb.mins.y) as f64;
        ensure!(
            dx.is_finite() && dy.is_finite() && dx > 1e-4 && dy > 1e-4,
            "Model XY footprint is too small for UV projection"
        );
        let min_x = aabb.mins.x as f64;
        let min_y = aabb.mins.y as f64;

        let verts = mesh.vertices();
        let mut remap = vec![usize::MAX; verts.len()];
        let mut vertices = Vec::new();
        let mut uvs = Vec::new();
        let mut accum_normals = Vec::new();
        let mut triangles = Vec::new();

        for &[i0, i1, i2] in mesh.indices() {
            let p0 = Point3::new(
                verts[i0 as usize].x as f64,
                verts[i0 as usize].y as f64,
                verts[i0 as usize].z as f64,
            );
            let p1 = Point3::new(
                verts[i1 as usize].x as f64,
                verts[i1 as usize].y as f64,
                verts[i1 as usize].z as f64,
            );
            let p2 = Point3::new(
                verts[i2 as usize].x as f64,
                verts[i2 as usize].y as f64,
                verts[i2 as usize].z as f64,
            );
            let fnrm = (p1 - p0).cross(&(p2 - p0));
            let area2 = fnrm.norm();
            if area2 < 1e-10 {
                continue;
            }
            let unit_n = fnrm / area2;
            if unit_n.z <= 0.15 {
                continue;
            }
            let mut local_tri = [0usize; 3];
            for (k, (&orig_i, p)) in [i0, i1, i2].iter().zip([p0, p1, p2]).enumerate() {
                let slot = orig_i as usize;
                let dst = if remap[slot] == usize::MAX {
                    let id = vertices.len();
                    remap[slot] = id;
                    vertices.push(p);
                    uvs.push([
                        ((p.x - min_x) / dx).clamp(0.0, 1.0),
                        ((p.y - min_y) / dy).clamp(0.0, 1.0),
                    ]);
                    accum_normals.push(Vector3::zeros());
                    id
                } else {
                    remap[slot]
                };
                accum_normals[dst] += fnrm;
                local_tri[k] = dst;
            }
            triangles.push(local_tri);
        }

        ensure!(
            !triangles.is_empty(),
            "Model contains no upper-facing triangles (normal.z > 0.15) for UV projection"
        );
        let normals = accum_normals
            .into_iter()
            .map(|n| {
                let len = n.norm();
                if len > 1e-12 {
                    let u = n / len;
                    if u.z >= 0.0 { u } else { -u }
                } else {
                    Vector3::z()
                }
            })
            .collect();

        let patch = Self {
            vertices,
            uvs,
            normals: Some(normals),
            triangles,
        };
        patch.validate()?;
        Ok(patch)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(!self.vertices.is_empty(), "UvSurfacePatch has zero vertices");
        ensure!(
            self.uvs.len() == self.vertices.len(),
            "UvSurfacePatch uvs.len() must equal vertices.len()"
        );
        if let Some(norms) = &self.normals {
            ensure!(
                norms.len() == self.vertices.len(),
                "UvSurfacePatch normals.len() must equal vertices.len()"
            );
        }
        ensure!(!self.triangles.is_empty(), "UvSurfacePatch has zero triangles");
        for &[a, b, c] in &self.triangles {
            ensure!(
                a < self.vertices.len() && b < self.vertices.len() && c < self.vertices.len(),
                "UvSurfacePatch triangle index out of bounds"
            );
        }
        Ok(())
    }
}

/// Parameters controlling XY -> `(u, v)` chart mapping onto a freeform surface.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct UvMapParams {
    pub xy_origin: [f64; 2],
    pub xy_size: [f64; 2],
    pub u_range: [f64; 2],
    pub v_range: [f64; 2],
    /// Signed offset along the interpolated surface normal [mm].
    pub surface_offset_mm: f64,
    /// When `true`, sets 5-axis `ToolpathPoint::orientation` to the local surface normal.
    pub align_to_normal: bool,
    /// Maximum tolerated relative singular stretch vs mean patch scale.
    pub max_stretch_ratio: f64,
    /// Maximum tolerated local anisotropy ratio `sigma_max / sigma_min`.
    pub max_anisotropy: f64,
    /// Return an error when `out_of_chart_points > 0` or distortion exceeds limits.
    pub reject_excessive_distortion: bool,
    /// Optional maximum XY segment length [mm] before UV mapping; longer cutting
    /// moves are subdivided so the mapped path follows curved surfaces accurately.
    #[serde(default)]
    pub max_segment_mm: Option<f64>,
}

const MAX_UV_POINTS: usize = 2_000_000;

impl Default for UvMapParams {
    fn default() -> Self {
        Self {
            xy_origin: [0.0, 0.0],
            xy_size: [100.0, 100.0],
            u_range: [0.0, 1.0],
            v_range: [0.0, 1.0],
            surface_offset_mm: 0.0,
            align_to_normal: true,
            max_stretch_ratio: 4.0,
            max_anisotropy: 4.0,
            reject_excessive_distortion: true,
            max_segment_mm: None,
        }
    }
}

/// Metric-tensor UV parameterization quality report across visited triangles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UvDistortionReport {
    /// Max singular scale factor `sqrt(lambda_max)` relative to average across hit triangles.
    pub max_stretch: f64,
    /// Min singular scale factor relative to average across hit triangles.
    pub min_stretch: f64,
    /// Worst local triangle anisotropy (`sigma_max / sigma_min`).
    pub max_anisotropy: f64,
    /// Points whose `(u, v)` fell outside all chart triangles.
    pub out_of_chart_points: usize,
    /// True if distortion or out-of-chart count exceeded budgets.
    pub exceeds_threshold: bool,
}

fn uv_barycentric(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<[f64; 3]> {
    let v0 = [b[0] - a[0], b[1] - a[1]];
    let v1 = [c[0] - a[0], c[1] - a[1]];
    let v2 = [p[0] - a[0], p[1] - a[1]];
    let det = v0[0] * v1[1] - v1[0] * v0[1];
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let w1 = (v2[0] * v1[1] - v1[0] * v2[1]) * inv;
    let w2 = (v0[0] * v2[1] - v2[0] * v0[1]) * inv;
    let w0 = 1.0 - w1 - w2;
    let tol = -1e-5;
    if w0 >= tol && w1 >= tol && w2 >= tol {
        Some([w0.max(0.0), w1.max(0.0), w2.max(0.0)])
    } else {
        None
    }
}

/// Singular values `(sigma_max, sigma_min)` of triangle surface Jacobian `J = [dP/du, dP/dv]`.
fn triangle_jacobian_singular_values(
    p0: Point3<f64>,
    p1: Point3<f64>,
    p2: Point3<f64>,
    uv0: [f64; 2],
    uv1: [f64; 2],
    uv2: [f64; 2],
) -> Option<(f64, f64)> {
    let du1 = uv1[0] - uv0[0];
    let dv1 = uv1[1] - uv0[1];
    let du2 = uv2[0] - uv0[0];
    let dv2 = uv2[1] - uv0[1];
    let det = du1 * dv2 - du2 * dv1;
    if det.abs() < 1e-12 {
        return None;
    }
    let dp1 = p1 - p0;
    let dp2 = p2 - p0;
    let inv = 1.0 / det;
    let dp_du = (dp1 * dv2 - dp2 * dv1) * inv;
    let dp_dv = (dp2 * du1 - dp1 * du2) * inv;

    // First fundamental form G = [E F; F H]
    let e = dp_du.dot(&dp_du);
    let f = dp_du.dot(&dp_dv);
    let h = dp_dv.dot(&dp_dv);
    let tr = e + h;
    let disc = ((e - h) * (e - h) + 4.0 * f * f).max(0.0).sqrt();
    let lam_max = 0.5 * (tr + disc);
    let lam_min = 0.5 * (tr - disc);
    Some((lam_max.max(0.0).sqrt(), lam_min.max(0.0).sqrt()))
}

/// Map a planar toolpath onto `patch` via continuous `(u, v)` chart parameterization,
/// preserving Z height along interpolated surface normals and verifying Jacobian distortion.
pub fn map_toolpath_uv(
    tp: &Toolpath,
    patch: &UvSurfacePatch,
    params: &UvMapParams,
) -> Result<(Toolpath, UvDistortionReport)> {
    patch.validate()?;
    ensure!(!tp.points.is_empty(), "Toolpath has zero points to UV-map");
    ensure!(
        params.xy_origin.iter().chain(params.xy_size.iter()).chain(params.u_range.iter()).chain(params.v_range.iter()).all(|v| v.is_finite())
            && params.surface_offset_mm.is_finite()
            && params.max_stretch_ratio.is_finite()
            && params.max_stretch_ratio > 0.0
            && params.max_anisotropy.is_finite()
            && params.max_anisotropy >= 1.0,
        "Invalid UV mapping parameters"
    );
    ensure!(
        params.xy_size[0] > 0.0 && params.xy_size[1] > 0.0,
        "xy_size must be positive"
    );
    if let Some(step) = params.max_segment_mm {
        ensure!(
            step.is_finite() && step >= 0.05,
            "UV max_segment_mm must be finite and >= 0.05 mm"
        );
    }

    // Subdivide long cutting segments before chart lookup so curved patches stay accurate.
    let (src_points, mapped_passes) = if let Some(max_seg) = params.max_segment_mm {
        let mut pts = Vec::with_capacity(tp.points.len());
        let mut orig_pos = Vec::with_capacity(tp.points.len());
        for (idx, p) in tp.points.iter().enumerate() {
            crate::toolpath::cancellation::checkpoint()?;
            if idx > 0 && p.move_type.is_cutting() && tp.points[idx - 1].move_type.is_cutting() {
                let prev = &tp.points[idx - 1];
                let xy_len = (p.position.x - prev.position.x).hypot(p.position.y - prev.position.y);
                let steps = (xy_len / max_seg).ceil().max(1.0) as usize;
                ensure!(
                    pts.len().saturating_add(steps) <= MAX_UV_POINTS,
                    "UV-mapped toolpath exceeds {MAX_UV_POINTS} point limit"
                );
                for s in 1..steps {
                    let t = s as f64 / steps as f64;
                    pts.push(ToolpathPoint {
                        position: Point3::from(prev.position.coords * (1.0 - t) + p.position.coords * t),
                        orientation: p.orientation,
                        feed_rate: p.feed_rate,
                        move_type: p.move_type,
                    });
                }
            }
            ensure!(
                pts.len().saturating_add(1) <= MAX_UV_POINTS,
                "UV-mapped toolpath exceeds {MAX_UV_POINTS} point limit"
            );
            orig_pos.push(pts.len());
            pts.push(p.clone());
        }
        let n = tp.points.len();
        let remapped = tp.machining_passes.clone().map(|mut spans| {
            for span in spans.iter_mut() {
                if span.moves.start < span.moves.end && span.moves.end <= n {
                    span.moves = orig_pos[span.moves.start]..(orig_pos[span.moves.end - 1] + 1);
                }
            }
            spans
        });
        (pts, remapped)
    } else {
        (tp.points.clone(), tp.machining_passes.clone())
    };

    let mut mapped = tp.clone();
    mapped.name = format!("{} (UV)", tp.name);
    mapped.points = src_points.clone();
    mapped.machining_passes = mapped_passes;
    let mut out_of_chart_points = 0usize;
    let mut sigmas: Vec<(f64, f64)> = Vec::new();

    for (pt_idx, pt) in mapped.points.iter_mut().enumerate() {
        crate::toolpath::cancellation::checkpoint()?;
        let src = &src_points[pt_idx];
        let nx = (src.position.x - params.xy_origin[0]) / params.xy_size[0];
        let ny = (src.position.y - params.xy_origin[1]) / params.xy_size[1];
        let u = params.u_range[0] + nx * (params.u_range[1] - params.u_range[0]);
        let v = params.v_range[0] + ny * (params.v_range[1] - params.v_range[0]);

        let mut hit = None;
        for (tri_idx, &[a, b, c]) in patch.triangles.iter().enumerate() {
            if let Some(w) = uv_barycentric([u, v], patch.uvs[a], patch.uvs[b], patch.uvs[c]) {
                hit = Some((tri_idx, [a, b, c], w));
                break;
            }
        }

        let Some((_, [a, b, c], w)) = hit else {
            out_of_chart_points += 1;
            continue;
        };

        let va = patch.vertices[a].coords;
        let vb = patch.vertices[b].coords;
        let vc = patch.vertices[c].coords;
        let surf_pos = Point3::from(va * w[0] + vb * w[1] + vc * w[2]);

        let surf_nrm = if let Some(normals) = &patch.normals {
            let n = normals[a] * w[0] + normals[b] * w[1] + normals[c] * w[2];
            if n.norm() > 1e-12 {
                Unit::new_normalize(n)
            } else {
                Vector3::z_axis()
            }
        } else {
            let face_n = (patch.vertices[b] - patch.vertices[a])
                .cross(&(patch.vertices[c] - patch.vertices[a]));
            if face_n.norm() > 1e-12 {
                Unit::new_normalize(face_n)
            } else {
                Vector3::z_axis()
            }
        };

        // Preserve toolpath Z cut/rapid height along the local surface normal
        let displacement = src.position.z + params.surface_offset_mm;
        let new_pos = surf_pos + surf_nrm.into_inner() * displacement;
        let new_dir = if params.align_to_normal {
            surf_nrm
        } else {
            src.orientation
        };
        *pt = ToolpathPoint {
            position: new_pos,
            orientation: new_dir,
            feed_rate: src.feed_rate,
            move_type: src.move_type,
        };

        if let Some((s_max, s_min)) = triangle_jacobian_singular_values(
            patch.vertices[a],
            patch.vertices[b],
            patch.vertices[c],
            patch.uvs[a],
            patch.uvs[b],
            patch.uvs[c],
        ) {
            sigmas.push((s_max, s_min));
        }
    }

    let report = if sigmas.is_empty() {
        UvDistortionReport {
            max_stretch: f64::INFINITY,
            min_stretch: 0.0,
            max_anisotropy: f64::INFINITY,
            out_of_chart_points,
            exceeds_threshold: true,
        }
    } else {
        let mean_s: f64 =
            sigmas.iter().map(|&(a, b)| 0.5 * (a + b)).sum::<f64>() / sigmas.len() as f64;
        let denom = mean_s.max(1e-9);
        let mut max_stretch = 0.0f64;
        let mut min_stretch = f64::INFINITY;
        let mut max_aniso = 0.0f64;
        for &(s_max, s_min) in &sigmas {
            max_stretch = max_stretch.max(s_max / denom);
            min_stretch = min_stretch.min((s_min / denom).max(0.0));
            let aniso = if s_min > 1e-9 {
                s_max / s_min
            } else {
                f64::INFINITY
            };
            max_aniso = max_aniso.max(aniso);
        }
        let exceeds = out_of_chart_points > 0
            || max_stretch > params.max_stretch_ratio
            || max_aniso > params.max_anisotropy
            || !max_aniso.is_finite();
        UvDistortionReport {
            max_stretch,
            min_stretch,
            max_anisotropy: max_aniso,
            out_of_chart_points,
            exceeds_threshold: exceeds,
        }
    };

    if params.reject_excessive_distortion && report.exceeds_threshold {
        bail!(
            "UV mapping rejected: out_of_chart={}, max_stretch={:.3}, max_anisotropy={:.3}",
            report.out_of_chart_points,
            report.max_stretch,
            report.max_anisotropy
        );
    }

    Ok((mapped, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MoveType, OperationType};

    #[test]
    fn uv_maps_planar_toolpath_onto_curved_saddle_with_normal_tilts() {
        // Gentle hyperbolic paraboloid saddle Z(u,v) = 15 + 10*(u-0.5)^2 - 10*(v-0.5)^2
        let patch = UvSurfacePatch::from_parametric_grid(12, 12, [0.0, 1.0], [0.0, 1.0], |u, v| {
            let x = u * 100.0;
            let y = v * 100.0;
            let z = 15.0 + 18.0 * (u - 0.5).powi(2) - 18.0 * (v - 0.5).powi(2);
            Point3::new(x, y, z)
        })
        .expect("saddle patch");

        let mut tp = Toolpath::new(1, OperationType::Contour, "Logo UV");
        for i in 0..=8 {
            let t = 15.0 + i as f64 * 8.0;
            tp.points.push(ToolpathPoint {
                position: Point3::new(t, 25.0 + i as f64 * 5.0, -0.5),
                orientation: Vector3::z_axis(),
                feed_rate: 900.0,
                move_type: if i == 0 {
                    MoveType::LeadIn
                } else {
                    MoveType::Linear
                },
            });
        }

        let (mapped, report) =
            map_toolpath_uv(&tp, &patch, &UvMapParams::default()).expect("UV mapping succeeds");
        assert!(!report.exceeds_threshold);
        assert_eq!(report.out_of_chart_points, 0);
        assert!(report.max_anisotropy < 2.0);
        // Orientation vectors must tilt away from vertical Z across curved saddle
        assert!(mapped
            .points
            .iter()
            .any(|p| (p.orientation.z - 1.0).abs() > 0.005));
    }

    #[test]
    fn uv_map_detects_severe_metric_anisotropy_on_warped_chart() {
        // Heavily sheared/stretched chart where U is 12x compressed vs V
        let patch = UvSurfacePatch::from_parametric_grid(4, 4, [0.0, 1.0], [0.0, 1.0], |u, v| {
            Point3::new(u * 120.0, v * 10.0, 0.0)
        })
        .unwrap();

        let mut tp = Toolpath::new(1, OperationType::Contour, "Warp Check");
        tp.points
            .push(ToolpathPoint::rapid(Point3::new(50.0, 50.0, 2.0)));

        let err = map_toolpath_uv(
            &tp,
            &patch,
            &UvMapParams {
                max_anisotropy: 3.0,
                reject_excessive_distortion: true,
                ..Default::default()
            },
        )
        .expect_err("12x anisotropic chart must be flagged");
        assert!(err.to_string().contains("anisotropy=12.0"));
    }

    #[test]
    fn uv_map_subdivides_long_segments_preserves_passes_and_rejects_out_of_chart() {
        let patch = UvSurfacePatch::from_parametric_grid(6, 6, [0.0, 1.0], [0.0, 1.0], |u, v| {
            Point3::new(u * 40.0, v * 40.0, (u * std::f64::consts::PI).sin() * 4.0)
        })
        .unwrap();

        let mut tp = Toolpath::new(1, OperationType::Contour, "Long UV");
        tp.points.push(ToolpathPoint::rapid(Point3::new(2.0, 20.0, 5.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(2.0, 20.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::LeadIn,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(38.0, 20.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        tp.finish_pass(1);
        tp.points.push(ToolpathPoint::retract(Point3::new(38.0, 20.0, 5.0)));

        let (mapped, report) = map_toolpath_uv(
            &tp,
            &patch,
            &UvMapParams {
                xy_origin: [0.0, 0.0],
                xy_size: [40.0, 40.0],
                max_segment_mm: Some(6.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!report.exceeds_threshold);
        assert!(mapped.points.len() > tp.points.len(), "expected subdivision");
        let spans = mapped.machining_passes().expect("passes preserved after UV subdivision");
        assert_eq!(spans.len(), 1);
        assert!(mapped.points[spans[0].moves.clone()].iter().all(|p| p.move_type.is_cutting()));
        // Middle cutting point must ride on the arch near Z ≈ 4 mm
        let mid_z = mapped.points[mapped.points.len() / 2].position.z;
        assert!(mid_z > 3.5, "expected curved arch height > 3.5, got {mid_z}");

        // Out-of-chart point must be rejected
        let mut oob = tp.clone();
        oob.points[2].position.x = 60.0;
        let err = map_toolpath_uv(
            &oob,
            &patch,
            &UvMapParams {
                xy_origin: [0.0, 0.0],
                xy_size: [40.0, 40.0],
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("out_of_chart="));
    }

    #[test]
    fn from_mesh_top_projection_maps_toolpath_onto_curved_dome_trimesh() {
        use parry3d::math::Point as PPoint;
        use parry3d::shape::TriMesh;

        let n = 10usize;
        let mut verts = Vec::new();
        for iy in 0..=n {
            for ix in 0..=n {
                let x = -20.0 + (ix as f64 / n as f64) * 40.0;
                let y = -20.0 + (iy as f64 / n as f64) * 40.0;
                let z = (10.0 - (x * x + y * y) * 0.012).max(0.0);
                verts.push(PPoint::new(x as f32, y as f32, z as f32));
            }
        }
        let mut tris = Vec::new();
        let stride = (n + 1) as u32;
        for iy in 0..n as u32 {
            for ix in 0..n as u32 {
                let i00 = iy * stride + ix;
                let i10 = i00 + 1;
                let i01 = (iy + 1) * stride + ix;
                let i11 = i01 + 1;
                tris.push([i00, i10, i11]);
                tris.push([i00, i11, i01]);
            }
        }
        let mesh = TriMesh::new(verts, tris);
        let patch = UvSurfacePatch::from_mesh_top_projection(&mesh).unwrap();

        let mut tp = Toolpath::new(1, OperationType::Contour, "Dome UV");
        for [x, y] in [[-10.0, -10.0], [0.0, 0.0], [10.0, 10.0]] {
            tp.points.push(ToolpathPoint {
                position: Point3::new(x, y, 0.0),
                orientation: Vector3::z_axis(),
                feed_rate: 400.0,
                move_type: MoveType::Linear,
            });
        }
        let (mapped, report) = map_toolpath_uv(
            &tp,
            &patch,
            &UvMapParams {
                xy_origin: [-20.0, -20.0],
                xy_size: [40.0, 40.0],
                align_to_normal: true,
                max_segment_mm: Some(2.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.out_of_chart_points, 0);
        let center_pt = mapped
            .points
            .iter()
            .min_by(|a, b| a.position.x.hypot(a.position.y).total_cmp(&b.position.x.hypot(b.position.y)))
            .unwrap();
        let corner_pt = &mapped.points[0];
        assert!(
            center_pt.position.z > corner_pt.position.z + 1.5,
            "center z={} should exceed corner z={}",
            center_pt.position.z,
            corner_pt.position.z
        );
        assert!(corner_pt.orientation.into_inner().z < 0.99, "corner normal should tilt outward");
    }
}
