use anyhow::Result;
use nalgebra::{Point3, Vector3};
use parry3d::query::{Ray, RayCast};
use serde::{Deserialize, Serialize};

use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::tool::Tool;
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};

use super::traits::ToolpathStrategy;

/// 3-axis adaptive (trochoidal) roughing strategy.
///
/// **Status:** this is a starter implementation — a stock-aware layered raster
/// pocket-clear with the step-over capped by the engagement-angle parameter.
/// True trochoidal medial-axis paths require a 2D voronoi/medial-axis solver
/// and aren't implemented yet; the current output is functionally similar to
/// a 3-axis zigzag rough at zero tilt, but it now respects stock dimensions
/// (so the outer margin actually gets cleared) and produces valid G-code
/// instead of panicking.
pub struct AdaptiveClearing;

/// Tuning parameters for [`AdaptiveClearing`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdaptiveClearingParams {
    /// Maximum tool engagement angle [degrees]. Used to derive the lateral
    /// step-over via `WoC = D · sin(engagement / 2)`.
    pub max_engagement_deg: f64,
    /// Step-down per pass [mm].
    pub step_down: f64,
    /// Cutting feed rate [mm/min].
    pub feed_rate: f64,
    /// Stock to leave on the part surface [mm] — keeps cutting moves this
    /// far above the actual mesh so a finishing op can skim down to size.
    /// Acts as the default for both axial (floor) and radial (wall) skin
    /// unless overridden by `floor_stock_mm` / `wall_stock_mm`.
    #[serde(default)]
    pub stock_to_leave: f64,
    /// Optional override for the axial (floor) skin in millimetres.
    /// `None` falls back to `stock_to_leave`. Use a smaller value than
    /// the wall skin when you want a clean floor but extra material on
    /// vertical walls for the finishing pass.
    #[serde(default)]
    pub floor_stock_mm: Option<f64>,
    /// Optional override for the radial (wall) skin in millimetres.
    /// `None` falls back to `stock_to_leave`. Applied as an XY radial
    /// clearance envelope (`tool_r + wall_stock_mm`) against the part mesh.
    #[serde(default)]
    pub wall_stock_mm: Option<f64>,
    /// Cut past the bottom of the part by this much [mm]. Useful for
    /// through-features: clears the burr at the exit. `0.0` (default)
    /// stops at the part floor exactly.
    #[serde(default)]
    pub break_through_mm: f64,
    /// Cut direction. `Climb` (default) emits the strategy's native
    /// direction; `Conventional` reverses every cutting block as a
    /// post-pass.
    #[serde(default)]
    pub direction: crate::strategies::CutDirection,
    /// Optional top / bottom Z limits. Cutting points outside the range
    /// are dropped at post-pass time.
    #[serde(default)]
    pub z_range: crate::strategies::ZRange,
    #[serde(default)]
    pub spring_pass: crate::strategies::SpringPass,
    /// How the cutter descends into material at the start of each
    /// raster pass. `Plunge` (default) is a vertical drop at the
    /// plunge rate. `Ramp` and `Helical` are gentler on the cutter —
    /// recommended for non-centre-cutting end mills or closed pockets.
    #[serde(default)]
    pub entry_mode: crate::strategies::EntryMode,
}

impl Default for AdaptiveClearingParams {
    fn default() -> Self {
        AdaptiveClearingParams {
            max_engagement_deg: 60.0,
            step_down: 2.0,
            feed_rate: 800.0,
            stock_to_leave: 0.0,
            floor_stock_mm: None,
            wall_stock_mm: None,
            break_through_mm: 0.0,
            direction: crate::strategies::CutDirection::Climb,
            z_range: crate::strategies::ZRange::default(),
            spring_pass: crate::strategies::SpringPass::default(),
            entry_mode: crate::strategies::EntryMode::default(),
        }
    }
}

fn max_mesh_z_within_xy_radius(
    mesh: &parry3d::shape::TriMesh,
    x: f64,
    y: f64,
    radius: f64,
    z_min: f64,
    safe_z: f64,
) -> f64 {
    let ray = Ray::new(
        Point3::new(x as f32, y as f32, safe_z as f32),
        Vector3::new(0.0, 0.0, -1.0_f32),
    );
    let mut max_z = z_min;
    if let Some(toi) = mesh.cast_local_ray(&ray, (safe_z - z_min) as f32, true) {
        max_z = max_z.max(safe_z - toi as f64);
    }
    if radius <= 1e-6 {
        return max_z;
    }

    let r_f32 = radius as f32;
    let query = parry3d::bounding_volume::Aabb::new(
        parry3d::math::Point::new(x as f32 - r_f32, y as f32 - r_f32, z_min as f32 - 0.1),
        parry3d::math::Point::new(x as f32 + r_f32, y as f32 + r_f32, safe_z as f32),
    );
    let mut candidates = Vec::new();
    mesh.qbvh().intersect_aabb(&query, &mut candidates);
    let verts = mesh.vertices();
    let tris = mesh.indices();
    let r2 = radius * radius;

    for tri_idx in candidates {
        let Some(idx) = tris.get(tri_idx as usize) else {
            continue;
        };
        let a = Point3::new(
            verts[idx[0] as usize].x as f64,
            verts[idx[0] as usize].y as f64,
            verts[idx[0] as usize].z as f64,
        );
        let b = Point3::new(
            verts[idx[1] as usize].x as f64,
            verts[idx[1] as usize].y as f64,
            verts[idx[1] as usize].z as f64,
        );
        let c = Point3::new(
            verts[idx[2] as usize].x as f64,
            verts[idx[2] as usize].y as f64,
            verts[idx[2] as usize].z as f64,
        );
        if a.z.max(b.z).max(c.z) <= max_z {
            continue;
        }
        for v in [a, b, c] {
            let dx = v.x - x;
            let dy = v.y - y;
            if dx * dx + dy * dy <= r2 {
                max_z = max_z.max(v.z);
            }
        }
        for (p, q) in [(a, b), (b, c), (c, a)] {
            let dx = q.x - p.x;
            let dy = q.y - p.y;
            let fx = p.x - x;
            let fy = p.y - y;
            let aa = dx * dx + dy * dy;
            if aa <= 1e-12 {
                continue;
            }
            let bb = 2.0 * (fx * dx + fy * dy);
            let cc = fx * fx + fy * fy - r2;
            let disc = bb * bb - 4.0 * aa * cc;
            if disc >= 0.0 {
                let sq = disc.sqrt();
                for t in [(-bb - sq) / (2.0 * aa), (-bb + sq) / (2.0 * aa)] {
                    if (0.0..=1.0).contains(&t) {
                        max_z = max_z.max(p.z + t * (q.z - p.z));
                    }
                }
            }
        }
    }
    max_z
}

impl ToolpathStrategy for AdaptiveClearing {
    type Params = AdaptiveClearingParams;

    fn name(&self) -> &str {
        "Adaptive Clearing"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &AdaptiveClearingParams,
    ) -> Result<Vec<Toolpath>> {
        let stock = model.stock_aabb();
        let part = &model.aabb;

        let tool_d = tool.shape.diameter();
        let tool_r = tool_d / 2.0;
        // WoC ≈ D · sin(θ/2) where θ is the tool engagement angle.
        let engagement_rad = params
            .max_engagement_deg
            .to_radians()
            .clamp(1.0_f64.to_radians(), 180.0_f64.to_radians());
        let step_over_mm = (tool_d * (engagement_rad * 0.5).sin()).max(tool_d * 0.05);
        if !tool_d.is_finite()
            || tool_d <= 1e-4
            || !step_over_mm.is_finite()
            || step_over_mm <= 1e-4
        {
            return Ok(Vec::new());
        }

        // Raster bounds — keep the cutter inside the stock perimeter.
        let x_min = stock.mins.x as f64 + tool_r;
        let x_max = stock.maxs.x as f64 - tool_r;
        let y_min = stock.mins.y as f64 + tool_r;
        let y_max = stock.maxs.y as f64 - tool_r;
        let z_top = stock.maxs.z as f64;
        // `break_through_mm` extends the lower Z so the cutter clears
        // the bottom of a through-feature on its final pass. The skin
        // value clamps below by 0 so we never raise the floor.
        let break_through = params.break_through_mm.max(0.0);
        let z_bot = part.mins.z as f64 - break_through;
        // Axial (floor) and radial (wall) skins default to `stock_to_leave`.
        // `wall_skin` expands the XY radial clearance envelope (`tool_r + wall_skin`)
        // used when sampling mesh heights around steep walls and bosses.
        let floor_skin = params
            .floor_stock_mm
            .unwrap_or(params.stock_to_leave)
            .max(0.0);
        let wall_skin = params
            .wall_stock_mm
            .unwrap_or(params.stock_to_leave)
            .max(0.0);
        let radial_clearance = tool_r + wall_skin;

        if x_min >= x_max || y_min >= y_max || z_top <= z_bot {
            return Ok(vec![Toolpath::new(
                tool.id,
                OperationType::Roughing,
                "Adaptive Clearing (no material to remove)",
            )]);
        }

        let safe_z = z_top + 10.0;
        let mut tp = Toolpath::new(tool.id, OperationType::Roughing, "Adaptive Clearing");

        // Layer-by-layer step-down through the stock down to the part.
        let step_down = params.step_down.max(0.05);
        let mut z = z_top;
        while z > z_bot {
            z = (z - step_down).max(z_bot);

            let mut y = y_min;
            let mut forward = true;
            let mut open_pass_start: Option<usize> = None;
            let mut prev_end: Option<Point3<f64>> = None;

            while y <= y_max {
                crate::toolpath::cancellation::checkpoint()?;
                let (xa, xb) = if forward {
                    (x_min, x_max)
                } else {
                    (x_max, x_min)
                };
                let dist = (xb - xa).abs();
                let steps = (dist / 1.0).ceil().max(1.0) as usize;
                let mut row: Vec<Point3<f64>> = Vec::new();

                for i in 0..=steps {
                    let t = i as f64 / steps as f64;
                    let x = xa + (xb - xa) * t;

                    let part_top = max_mesh_z_within_xy_radius(
                        &model.mesh,
                        x,
                        y,
                        radial_clearance,
                        z_bot,
                        safe_z,
                    );
                    let part_top_with_skin = part_top + floor_skin;
                    let target_z = z.max(part_top_with_skin);
                    row.push(Point3::new(x, y, target_z));
                }

                if !row.is_empty() {
                    let first = *row.first().unwrap();
                    let last = *row.last().unwrap();

                    let can_stay_down = if let Some(prev) = prev_end {
                        let link_len = (first.xy() - prev.xy()).norm();
                        let link_steps = (link_len / 0.5).ceil().max(2.0) as usize;
                        (0..=link_steps).all(|k| {
                            let lt = k as f64 / link_steps as f64;
                            let lp = prev.coords.lerp(&first.coords, lt);
                            let obs_top = max_mesh_z_within_xy_radius(
                                &model.mesh,
                                lp.x,
                                lp.y,
                                radial_clearance,
                                z_bot,
                                safe_z,
                            );
                            lp.z >= obs_top + floor_skin - 1e-4
                        })
                    } else {
                        false
                    };

                    if can_stay_down {
                        for p in row {
                            tp.points.push(ToolpathPoint {
                                position: p,
                                orientation: Vector3::z_axis(),
                                feed_rate: params.feed_rate,
                                move_type: MoveType::Linear,
                            });
                        }
                        prev_end = Some(last);
                    } else {
                        if let (Some(ps), Some(prev)) = (open_pass_start.take(), prev_end.take()) {
                            tp.finish_pass(ps);
                            tp.points.push(ToolpathPoint {
                                position: Point3::new(prev.x, prev.y, safe_z),
                                orientation: Vector3::z_axis(),
                                feed_rate: 0.0,
                                move_type: MoveType::Retract,
                            });
                        }

                        // Rapid to safe Z above the row start.
                        tp.points.push(ToolpathPoint {
                            position: Point3::new(xa, y, safe_z),
                            orientation: Vector3::z_axis(),
                            feed_rate: 0.0,
                            move_type: MoveType::Rapid,
                        });
                        let pass_start = tp.points.len();
                        for (idx, p) in row.into_iter().enumerate() {
                            tp.points.push(ToolpathPoint {
                                position: p,
                                orientation: Vector3::z_axis(),
                                feed_rate: if idx == 0 {
                                    params.feed_rate * 0.5
                                } else {
                                    params.feed_rate
                                },
                                move_type: if idx == 0 {
                                    MoveType::LeadIn
                                } else {
                                    MoveType::Linear
                                },
                            });
                        }
                        open_pass_start = Some(pass_start);
                        prev_end = Some(last);
                    }
                }

                y += step_over_mm;
                forward = !forward;
            }

            if let (Some(ps), Some(prev)) = (open_pass_start.take(), prev_end.take()) {
                tp.finish_pass(ps);
                tp.points.push(ToolpathPoint {
                    position: Point3::new(prev.x, prev.y, safe_z),
                    orientation: Vector3::z_axis(),
                    feed_rate: 0.0,
                    move_type: MoveType::Retract,
                });
            }
        }

        // Entry-mode post-pass: replaces each pass-start LeadIn with
        // a Ramp / Helical descent if the user picked one. `Plunge`
        // (the default) is a no-op and the original LeadIn — already
        // a vertical drop at half feed — remains.
        crate::strategies::apply_entry_mode(&mut tp, &params.entry_mode, 0.5);

        Ok(vec![tp])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StockShape, WorkpieceModel};
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    fn test_model() -> WorkpieceModel {
        let verts = vec![
            PPoint::new(0.0, 0.0, 0.0),
            PPoint::new(40.0, 0.0, 0.0),
            PPoint::new(20.0, 30.0, 10.0),
        ];
        let tris = vec![[0u32, 1, 2]];
        WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(5.0, 5.0, 5.0),
            },
        )
    }

    #[test]
    fn does_not_panic_and_produces_points() {
        let model = test_model();
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = AdaptiveClearing
            .generate(&model, &tool, &machine, &AdaptiveClearingParams::default())
            .expect("AdaptiveClearing should not error on a normal model");
        assert_eq!(paths.len(), 1);
        assert!(!paths[0].points.is_empty(), "should produce raster points");
    }

    #[test]
    fn raster_uses_stock_extent_not_part_extent() {
        // Part AABB is roughly x:0..40, y:0..30. Stock margin = 5 → stock extends to x:-5..45.
        // The raster should put points at X less than 0 (outside the part footprint).
        let model = test_model();
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = AdaptiveClearing
            .generate(&model, &tool, &machine, &AdaptiveClearingParams::default())
            .unwrap();
        let any_outside_part = paths[0].points.iter().any(|p| p.position.x < 0.0);
        assert!(
            any_outside_part,
            "raster should reach into the stock margin (x < part_min_x)"
        );
    }

    fn boss_model() -> WorkpieceModel {
        // Base floor at z=0 [0..40, 0..40], plus a boss at [15..25, 15..25, 0..10]
        let mut verts = vec![
            PPoint::new(0.0, 0.0, 0.0),
            PPoint::new(40.0, 0.0, 0.0),
            PPoint::new(40.0, 40.0, 0.0),
            PPoint::new(0.0, 40.0, 0.0),
        ];
        let mut tris = vec![[0u32, 1, 2], [0, 2, 3]];
        let b = verts.len() as u32;
        verts.extend([
            PPoint::new(15.0, 15.0, 0.0),
            PPoint::new(25.0, 15.0, 0.0),
            PPoint::new(25.0, 25.0, 0.0),
            PPoint::new(15.0, 25.0, 0.0),
            PPoint::new(15.0, 15.0, 10.0),
            PPoint::new(25.0, 15.0, 10.0),
            PPoint::new(25.0, 25.0, 10.0),
            PPoint::new(15.0, 25.0, 10.0),
        ]);
        tris.extend([
            [b + 4, b + 5, b + 6],
            [b + 4, b + 6, b + 7],
            [b, b + 1, b + 5],
            [b, b + 5, b + 4],
            [b + 1, b + 2, b + 6],
            [b + 1, b + 6, b + 5],
            [b + 2, b + 3, b + 7],
            [b + 2, b + 7, b + 6],
            [b + 3, b, b + 4],
            [b + 3, b + 4, b + 7],
        ]);
        WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(0.0, 0.0, 0.0),
            },
        )
    }

    #[test]
    fn honors_wall_stock_mm_and_reduces_retracts_with_stay_down_linking() {
        let model = boss_model();
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0); // tool_r = 3.0
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let wall_skin = 2.0; // required radial clearance = 3.0 + 2.0 = 5.0
        let params = AdaptiveClearingParams {
            max_engagement_deg: 60.0, // step_over = 3.0 mm -> ~12 rows per Z layer
            step_down: 5.0,           // 2 Z layers: z=5 and z=0
            feed_rate: 800.0,
            stock_to_leave: 0.0,
            floor_stock_mm: Some(0.0),
            wall_stock_mm: Some(wall_skin),
            ..Default::default()
        };
        let paths = AdaptiveClearing
            .generate(&model, &tool, &machine, &params)
            .unwrap();
        let tp = &paths[0];

        // Any cutting move below boss top (z < 9.5) must stay >= tool_r + wall_skin away from boss [15..25, 15..25]
        for p in &tp.points {
            if p.move_type.is_cutting() && p.position.z < 9.5 {
                let dx = (15.0 - p.position.x).max(p.position.x - 25.0).max(0.0);
                let dy = (15.0 - p.position.y).max(p.position.y - 25.0).max(0.0);
                let dist = dx.hypot(dy);
                assert!(
                    dist >= 3.0 + wall_skin - 1e-6,
                    "point {:?} violated wall_stock_mm clearance (dist={dist})",
                    p.position
                );
            }
        }

        // Stay-down linking should produce far fewer Retracts than total scanlines (~24 rows across 2 layers)
        let retracts = tp
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Retract)
            .count();
        assert!(
            retracts <= 4,
            "expected stay-down linking to emit at most 1 retract per layer (<= 4), got {retracts}"
        );
    }

    #[test]
    fn zero_diameter_tool_returns_cleanly_without_hanging() {
        let model = test_model();
        let zero_tool = Tool::flat_end(1, "0mm", 0.0, 10.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = AdaptiveClearing
            .generate(&model, &zero_tool, &machine, &AdaptiveClearingParams::default())
            .unwrap();
        assert!(paths.iter().all(|tp| tp.points.is_empty()));
    }
}
