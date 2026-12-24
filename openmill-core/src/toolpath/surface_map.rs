//! 5-axis surface-normal projection and cylindrical rotary wrap (Etap E14).

use super::{MoveType, Toolpath, ToolpathPoint};
use crate::model::WorkpieceModel;
use crate::surface::SurfaceEnvelope;
use anyhow::{bail, ensure, Context, Result};
use nalgebra::{Point3, Unit, Vector3};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NormalProjectionParams {
    pub reference_z: f64,
    pub safe_clearance_mm: f64,
    pub max_segment_mm: f64,
    pub max_tilt_deg: f64,
}

impl Default for NormalProjectionParams {
    fn default() -> Self {
        Self {
            reference_z: 0.0,
            safe_clearance_mm: 5.0,
            max_segment_mm: 0.5,
            max_tilt_deg: 65.0,
        }
    }
}

/// Project a planar [`Toolpath`] along the 3D surface normal with constant depth
/// `reference_z - pt.position.z` along each hit normal, setting 5-axis `orientation`.
pub fn project_toolpath_normal(
    tp: &Toolpath,
    model: &WorkpieceModel,
    params: &NormalProjectionParams,
) -> Result<Toolpath> {
    ensure!(
        params.reference_z.is_finite()
            && params.safe_clearance_mm.is_finite()
            && params.safe_clearance_mm >= 0.5
            && params.max_segment_mm.is_finite()
            && params.max_segment_mm >= 0.05
            && params.max_tilt_deg.is_finite()
            && (0.0..=89.0).contains(&params.max_tilt_deg),
        "Invalid surface-normal projection parameters"
    );

    let envelope = SurfaceEnvelope::from_model(model)?;
    let mut out = Toolpath::new(tp.tool_id, tp.operation, format!("{} (normal 5ax)", tp.name));
    out.process = tp.process;
    out.laser = tp.laser;

    let mut blocks: Vec<Vec<&ToolpathPoint>> = Vec::new();
    let mut cur = Vec::new();
    for pt in &tp.points {
        if matches!(pt.move_type, MoveType::Rapid | MoveType::Retract) {
            if !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
        } else {
            ensure!(
                pt.position.coords.iter().all(|v| v.is_finite())
                    && pt.feed_rate.is_finite()
                    && pt.feed_rate > 0.0,
                "Surface-normal projection requires finite positions and positive feeds"
            );
            cur.push(pt);
        }
    }
    if !cur.is_empty() {
        blocks.push(cur);
    }
    if blocks.is_empty() {
        bail!("Surface-normal projection requires at least one cutting block");
    }

    let min_nz = params.max_tilt_deg.to_radians().cos();
    const MAX_PROJECT_POINTS: usize = 2_000_000;

    for block in blocks {
        let mut dense_cuts: Vec<(Point3<f64>, Point3<f64>, Unit<Vector3<f64>>, f64, MoveType)> =
            Vec::new();

        for (seg_idx, win) in block.windows(2).enumerate() {
            crate::toolpath::cancellation::checkpoint()?;
            let a = win[0];
            let b = win[1];
            let planar_dist = (b.position.x - a.position.x).hypot(b.position.y - a.position.y);
            let steps = (planar_dist / params.max_segment_mm).ceil().max(1.0) as usize;
            ensure!(
                out.points.len().saturating_add(dense_cuts.len()).saturating_add(steps + 3)
                    <= MAX_PROJECT_POINTS,
                "Projected toolpath exceeds {MAX_PROJECT_POINTS} point limit"
            );
            let k_start = if seg_idx == 0 { 0 } else { 1 };
            for k in k_start..=steps {
                let t = k as f64 / steps as f64;
                let xy = [
                    a.position.x + (b.position.x - a.position.x) * t,
                    a.position.y + (b.position.y - a.position.y) * t,
                ];
                let z_src = a.position.z + (b.position.z - a.position.z) * t;
                let depth = (params.reference_z - z_src).max(0.0);
                let hit = envelope.height(xy).with_context(|| {
                    format!("No model surface under point X{:.4} Y{:.4}", xy[0], xy[1])
                })?;
                ensure!(
                    hit.normal.z + 1e-12 >= min_nz,
                    "Surface tilt exceeds max_tilt_deg ({:.1}°) at X{:.4} Y{:.4}",
                    params.max_tilt_deg,
                    xy[0],
                    xy[1]
                );
                let n = Unit::new_normalize(hit.normal);
                let surf_pt = Point3::new(xy[0], xy[1], hit.z);
                let tip_pt = surf_pt - n.as_ref() * depth;
                let mv = if k == 0 { a.move_type } else { b.move_type };
                let feed = if k == 0 { a.feed_rate } else { b.feed_rate };
                dense_cuts.push((surf_pt, tip_pt, n, feed, mv));
            }
        }

        if let (Some(first), Some(last)) = (dense_cuts.first().cloned(), dense_cuts.last().cloned()) {
            out.points.push(ToolpathPoint {
                position: first.0 + first.2.as_ref() * params.safe_clearance_mm,
                orientation: first.2,
                feed_rate: 0.0,
                move_type: MoveType::Rapid,
            });
            let pass_start = out.points.len();
            for (i, &(_, tip, n, feed, mv)) in dense_cuts.iter().enumerate() {
                out.points.push(ToolpathPoint {
                    position: tip,
                    orientation: n,
                    feed_rate: feed,
                    move_type: if i == 0 { MoveType::LeadIn } else { mv },
                });
            }
            out.finish_pass(pass_start);
            out.points.push(ToolpathPoint {
                position: last.0 + last.2.as_ref() * params.safe_clearance_mm,
                orientation: last.2,
                feed_rate: 0.0,
                move_type: MoveType::Retract,
            });
        }
    }

    Ok(out)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WrapAxis {
    /// Wrap Y coordinate around cylinder centered on X axis (Y=0 sits at top +Z).
    #[default]
    AroundX,
    /// Wrap X coordinate around cylinder centered on Y axis (X=0 sits at top +Z).
    AroundY,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RotaryWrapParams {
    pub axis: WrapAxis,
    pub cylinder_radius_mm: f64,
    pub reference_z: f64,
    pub safe_radial_clearance_mm: f64,
    pub max_arc_step_mm: f64,
    pub reject_seam_overlap: bool,
}

impl Default for RotaryWrapParams {
    fn default() -> Self {
        Self {
            axis: WrapAxis::AroundX,
            cylinder_radius_mm: 25.0,
            reference_z: 0.0,
            safe_radial_clearance_mm: 5.0,
            max_arc_step_mm: 0.5,
            reject_seam_overlap: true,
        }
    }
}

fn wrap_point(p: Point3<f64>, axis: WrapAxis, r_surf: f64, ref_z: f64) -> Result<(Point3<f64>, Unit<Vector3<f64>>)> {
    let r = r_surf - (ref_z - p.z);
    ensure!(
        r.is_finite() && r > 0.1,
        "Wrapped cut radius ({r:.3} mm) dives too close to or past cylinder axis"
    );
    match axis {
        WrapAxis::AroundX => {
            let theta = p.y / r_surf;
            let (s, c) = theta.sin_cos();
            Ok((
                Point3::new(p.x, r * s, r * c),
                Unit::new_normalize(Vector3::new(0.0, s, c)),
            ))
        }
        WrapAxis::AroundY => {
            let theta = p.x / r_surf;
            let (s, c) = theta.sin_cos();
            Ok((
                Point3::new(r * s, p.y, r * c),
                Unit::new_normalize(Vector3::new(s, 0.0, c)),
            ))
        }
    }
}

/// Map a planar [`Toolpath`] onto a cylindrical workpiece of radius `cylinder_radius_mm`,
/// updating 3D coordinates and outward radial tool-axis orientations.
pub fn wrap_toolpath_cylinder(tp: &Toolpath, params: &RotaryWrapParams) -> Result<Toolpath> {
    ensure!(
        params.cylinder_radius_mm.is_finite() && params.cylinder_radius_mm > 0.5,
        "cylinder_radius_mm must be > 0.5 mm"
    );
    ensure!(
        params.max_arc_step_mm.is_finite() && params.max_arc_step_mm >= 0.05,
        "max_arc_step_mm must be >= 0.05 mm"
    );
    ensure!(
        params.reference_z.is_finite() && params.safe_radial_clearance_mm.is_finite(),
        "Wrap reference_z and clearance must be finite"
    );
    ensure!(!tp.points.is_empty(), "Cannot wrap an empty toolpath");

    if params.reject_seam_overlap {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for pt in &tp.points {
            let coord = match params.axis {
                WrapAxis::AroundX => pt.position.y,
                WrapAxis::AroundY => pt.position.x,
            };
            lo = lo.min(coord);
            hi = hi.max(coord);
        }
        let circumference = 2.0 * PI * params.cylinder_radius_mm;
        ensure!(
            hi - lo <= circumference + 1e-4,
            "Wrapped span ({:.3} mm) exceeds cylinder circumference ({circumference:.3} mm) and would overlap the seam",
            hi - lo
        );
    }

    let mut out = Toolpath::new(tp.tool_id, tp.operation, format!("{} (wrapped)", tp.name));
    out.process = tp.process;
    out.laser = tp.laser;
    const MAX_WRAP_POINTS: usize = 2_000_000;
    let mut orig_pos = Vec::with_capacity(tp.points.len());

    for (idx, pt) in tp.points.iter().enumerate() {
        crate::toolpath::cancellation::checkpoint()?;
        let is_cut = matches!(
            pt.move_type,
            MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut
        );
        if is_cut && idx > 0 {
            let prev = &tp.points[idx - 1];
            let prev_is_cut = matches!(
                prev.move_type,
                MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut
            );
            if prev_is_cut {
                let arc_span = match params.axis {
                    WrapAxis::AroundX => (pt.position.y - prev.position.y).abs(),
                    WrapAxis::AroundY => (pt.position.x - prev.position.x).abs(),
                };
                let steps = (arc_span / params.max_arc_step_mm).ceil().max(1.0) as usize;
                ensure!(
                    out.points.len().saturating_add(steps) <= MAX_WRAP_POINTS,
                    "Wrapped toolpath exceeds {MAX_WRAP_POINTS} point limit"
                );
                for s in 1..steps {
                    let t = s as f64 / steps as f64;
                    let interp = Point3::from(prev.position.coords * (1.0 - t) + pt.position.coords * t);
                    let (pos, orient) =
                        wrap_point(interp, params.axis, params.cylinder_radius_mm, params.reference_z)?;
                    out.points.push(ToolpathPoint {
                        position: pos,
                        orientation: orient,
                        feed_rate: pt.feed_rate,
                        move_type: pt.move_type,
                    });
                }
            }
        }
        ensure!(
            out.points.len().saturating_add(1) <= MAX_WRAP_POINTS,
            "Wrapped toolpath exceeds {MAX_WRAP_POINTS} point limit"
        );
        let target_p = if !is_cut {
            Point3::new(
                pt.position.x,
                pt.position.y,
                params.reference_z + params.safe_radial_clearance_mm.max(pt.position.z - params.reference_z),
            )
        } else {
            pt.position
        };
        let (pos, orient) = wrap_point(
            target_p,
            params.axis,
            params.cylinder_radius_mm,
            params.reference_z,
        )?;
        orig_pos.push(out.points.len());
        out.points.push(ToolpathPoint {
            position: pos,
            orientation: orient,
            feed_rate: pt.feed_rate,
            move_type: pt.move_type,
        });
    }

    let n = tp.points.len();
    out.machining_passes = tp.machining_passes.clone().map(|mut spans| {
        for span in spans.iter_mut() {
            if span.moves.start < span.moves.end && span.moves.end <= n {
                span.moves = orig_pos[span.moves.start]..(orig_pos[span.moves.end - 1] + 1);
            }
        }
        spans
    });

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OperationType;
    use parry3d::shape::TriMesh;

    fn tilted_ramp_solid() -> WorkpieceModel {
        // Solid wedge: bottom Z=0, top rises along X: Z(x) = 10.0 + 0.5 * x for x in [0, 20], y in [0, 20]
        let verts = vec![
            Point3::new(0.0_f32, 0.0, 0.0),
            Point3::new(20.0, 0.0, 0.0),
            Point3::new(20.0, 20.0, 0.0),
            Point3::new(0.0, 20.0, 0.0),
            Point3::new(0.0, 0.0, 10.0),
            Point3::new(20.0, 0.0, 20.0),
            Point3::new(20.0, 20.0, 20.0),
            Point3::new(0.0, 20.0, 10.0),
        ];
        let tris = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        WorkpieceModel::with_uniform_stock(TriMesh::new(verts, tris), 5.0)
    }

    #[test]
    fn normal_projection_aligns_tool_axis_to_sloped_mesh_and_preserves_normal_depth() {
        let model = tilted_ramp_solid();
        let mut tp = Toolpath::new(1, OperationType::Contour, "planar");
        tp.points.push(ToolpathPoint::rapid(Point3::new(4.0, 10.0, 5.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(4.0, 10.0, -2.0),
            orientation: Vector3::z_axis(),
            feed_rate: 400.0,
            move_type: MoveType::LeadIn,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(16.0, 10.0, -2.0),
            orientation: Vector3::z_axis(),
            feed_rate: 400.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint::retract(Point3::new(16.0, 10.0, 5.0)));

        let proj = project_toolpath_normal(&tp, &model, &NormalProjectionParams::default()).unwrap();
        // Surface slope dx/dz = 0.5 => normal proportional to (-0.5, 0, 1) / sqrt(1.25)
        let expected_n = Vector3::new(-0.5, 0.0, 1.0).normalize();
        let cut_pts: Vec<_> = proj
            .points
            .iter()
            .filter(|p| matches!(p.move_type, MoveType::Linear | MoveType::LeadIn))
            .collect();
        assert!(cut_pts.len() > 20);
        for pt in cut_pts {
            assert!((pt.orientation.as_ref() - expected_n).norm() < 1e-3);
        }
    }

    #[test]
    fn cylindrical_wrap_maps_radius_and_radial_orientation_accurately() {
        let mut tp = Toolpath::new(1, OperationType::Contour, "band");
        let r = 30.0;
        let q_circ = 0.5 * PI * r;
        tp.points.push(ToolpathPoint::rapid(Point3::new(5.0, 0.0, 5.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(5.0, 0.0, -2.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::LeadIn,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(5.0, q_circ, -2.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });

        let wrapped = wrap_toolpath_cylinder(
            &tp,
            &RotaryWrapParams {
                axis: WrapAxis::AroundX,
                cylinder_radius_mm: r,
                reference_z: 0.0,
                safe_radial_clearance_mm: 5.0,
                max_arc_step_mm: 1.0,
                reject_seam_overlap: true,
            },
        )
        .unwrap();

        // Cut depth = 2mm => radial radius = 28mm everywhere on cutting points
        for pt in wrapped
            .points
            .iter()
            .filter(|p| matches!(p.move_type, MoveType::Linear | MoveType::LeadIn))
        {
            let rad = pt.position.y.hypot(pt.position.z);
            assert!((rad - 28.0).abs() < 1e-6, "rad={rad}");
            assert!((pt.orientation.as_ref().norm() - 1.0).abs() < 1e-6);
        }
        // Final cut at theta = pi/2 sits at Y = 28, Z = 0 with orientation +Y
        let end = wrapped.points.last().unwrap();
        assert!((end.position.y - 28.0).abs() < 1e-6 && end.position.z.abs() < 1e-6);
        assert!((end.orientation.y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cylindrical_wrap_rejects_patterns_exceeding_full_circumference_seam() {
        let mut tp = Toolpath::new(1, OperationType::Contour, "too_wide");
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 0.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 200.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        assert!(wrap_toolpath_cylinder(
            &tp,
            &RotaryWrapParams {
                cylinder_radius_mm: 20.0,
                ..Default::default()
            },
        )
        .is_err());
    }

    #[test]
    fn cylinder_wrap_preserves_machining_passes_and_rejects_seam_overlap() {
        let mut tp = Toolpath::new(1, OperationType::Contour, "arc_wrap");
        tp.points.push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 10.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 0.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::LeadIn,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 30.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        tp.finish_pass(1);
        tp.points.push(ToolpathPoint::retract(Point3::new(0.0, 30.0, 10.0)));

        let wrapped = wrap_toolpath_cylinder(
            &tp,
            &RotaryWrapParams {
                axis: WrapAxis::AroundX,
                cylinder_radius_mm: 20.0,
                max_arc_step_mm: 5.0,
                ..Default::default()
            },
        )
        .unwrap();
        let spans = wrapped.machining_passes().expect("passes preserved after wrap");
        assert_eq!(spans.len(), 1);
        assert!(wrapped.points[spans[0].moves.clone()].iter().all(|p| p.move_type.is_cutting()));
        assert!(spans[0].moves.len() > 2);
    }

    #[test]
    fn normal_projection_records_machining_passes_and_honors_tilt_limit() {
        let model = tilted_ramp_solid(); // slope ~26.57°
        let mut tp = Toolpath::new(1, OperationType::Contour, "flat");
        tp.points.push(ToolpathPoint::rapid(Point3::new(4.0, 10.0, 5.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(4.0, 10.0, -1.0),
            orientation: Vector3::z_axis(),
            feed_rate: 400.0,
            move_type: MoveType::LeadIn,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(16.0, 10.0, -1.0),
            orientation: Vector3::z_axis(),
            feed_rate: 400.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint::retract(Point3::new(16.0, 10.0, 5.0)));
        let projected = project_toolpath_normal(
            &tp,
            &model,
            &NormalProjectionParams {
                reference_z: 0.0,
                max_tilt_deg: 45.0,
                ..Default::default()
            },
        )
        .unwrap();
        let spans = projected.machining_passes().expect("expected machining pass");
        assert_eq!(spans.len(), 1);
        assert!(project_toolpath_normal(
            &tp,
            &model,
            &NormalProjectionParams {
                reference_z: 0.0,
                max_tilt_deg: 10.0,
                ..Default::default()
            },
        )
        .is_err());
    }

    #[test]
    fn cylinder_wrap_preserves_exact_radial_depth_and_rejects_seam_overlap() {
        let r = 20.0;
        let depth = 2.0;
        let mut tp = Toolpath::new(1, OperationType::Contour, "depth");
        tp.points.push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 5.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 0.0, -depth),
            orientation: Vector3::z_axis(),
            feed_rate: 300.0,
            move_type: MoveType::LeadIn,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 15.0, -depth),
            orientation: Vector3::z_axis(),
            feed_rate: 300.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint::retract(Point3::new(0.0, 15.0, 5.0)));
        let wrapped = wrap_toolpath_cylinder(
            &tp,
            &RotaryWrapParams {
                axis: WrapAxis::AroundX,
                cylinder_radius_mm: r,
                reference_z: 0.0,
                max_arc_step_mm: 2.0,
                reject_seam_overlap: true,
                ..Default::default()
            },
        )
        .unwrap();
        for pt in wrapped.points.iter().filter(|p| p.move_type.is_cutting()) {
            let rad = pt.position.y.hypot(pt.position.z);
            assert!((rad - (r - depth)).abs() < 1e-9, "radial {rad} != {}", r - depth);
        }
        // Exceed full circumference -> seam overlap rejected.
        let mut too_wide = tp.clone();
        too_wide.points[2].position.y = 2.0 * PI * r + 5.0;
        assert!(wrap_toolpath_cylinder(
            &too_wide,
            &RotaryWrapParams {
                axis: WrapAxis::AroundX,
                cylinder_radius_mm: r,
                reject_seam_overlap: true,
                ..Default::default()
            },
        )
        .is_err());
    }
}
