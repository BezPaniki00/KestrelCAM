use anyhow::Result;
use nalgebra::{Point3, Vector3};
use parry3d::query::{Ray, RayCast};
use serde::{Deserialize, Serialize};

use crate::feature::{Feature, FeatureKind};
use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::tool::Tool;
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};

use super::traits::ToolpathStrategy;

/// Pocket clearing strategy.
///
/// Drives a 3-axis raster pocket-clear over each [`FeatureKind::Pocket`]
/// feature. The pocket's open-top Z marks the "stock surface above the
/// pocket" and the floor Z marks the bottom of the cut. Each XY raster
/// position raycasts down to find the nearest mesh surface, clamping the
/// layer Z so the cutter doesn't gouge into walls or the floor's edges.
///
/// Use `Adaptive Clearing` for a full-stock-volume rough; `Pocket Clearing`
/// is for cases where you've identified a specific cavity (or several) on
/// the part and want to clear them as a discrete operation.
pub struct PocketClearing;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PocketClearingParams {
    /// Pocket features to clear. Populate from the Features panel via
    /// "→ Pocket Clearing".
    pub pockets: Vec<PocketRef>,
    /// Step-down per pass [mm].
    pub step_down: f64,
    /// Step-over as a fraction of tool diameter `[0.0..1.0]`.
    pub step_over: f64,
    /// Cutting feed rate [mm/min].
    pub feed_rate: f64,
    /// Margin to leave around the floor and walls [mm] (positive = leave more
    /// stock for a finishing pass). Acts as the default for both axial
    /// (floor) and radial (wall) skin unless overridden by
    /// `floor_stock_mm` / `wall_stock_mm`.
    pub stock_to_leave: f64,
    /// Optional override for the axial (floor) skin [mm]. `None`
    /// falls back to `stock_to_leave`.
    #[serde(default)]
    pub floor_stock_mm: Option<f64>,
    /// Optional override for the radial (wall) skin [mm]. `None`
    /// falls back to `stock_to_leave`.
    #[serde(default)]
    pub wall_stock_mm: Option<f64>,
    /// Cut past the pocket floor by this much [mm]. Useful for
    /// through-pockets in a wasteboard-backed setup.
    #[serde(default)]
    pub break_through_mm: f64,
    #[serde(default)]
    pub direction: crate::strategies::CutDirection,
    #[serde(default)]
    pub z_range: crate::strategies::ZRange,
    #[serde(default)]
    pub spring_pass: crate::strategies::SpringPass,
    /// How the cutter descends into material at the start of each
    /// raster pass. `Plunge` (default) is a vertical drop; pockets
    /// without a side-entry frequently benefit from `Helical`.
    #[serde(default)]
    pub entry_mode: crate::strategies::EntryMode,
}

/// Snapshot of a pocket feature embedded in the op params so the op can be
/// regenerated even after the source feature is edited or deleted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PocketRef {
    pub center: Point3<f64>,
    pub floor_z: f64,
    pub top_z: f64,
    pub radius: f64,
}

impl Default for PocketClearingParams {
    fn default() -> Self {
        Self {
            pockets: Vec::new(),
            step_down: 1.0,
            step_over: 0.5,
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

impl PocketRef {
    pub fn from_feature(f: &Feature) -> Option<Self> {
        match f.kind {
            FeatureKind::Pocket {
                center,
                floor_z,
                top_z,
                radius,
                area: _,
            } => Some(Self {
                center,
                floor_z,
                top_z,
                radius,
            }),
            _ => None,
        }
    }
}

fn surface_z_at(
    model: &WorkpieceModel,
    x: f64,
    y: f64,
    z_floor: f64,
    safe_z: f64,
    floor_skin: f64,
) -> f64 {
    let ray = Ray::new(
        parry3d::math::Point::new(x as f32, y as f32, safe_z as f32),
        Vector3::new(0.0, 0.0, -1.0_f32),
    );
    if let Some(toi) = model
        .mesh
        .cast_local_ray(&ray, (safe_z - z_floor) as f32, true)
    {
        (safe_z - toi as f64).max(z_floor) + floor_skin
    } else {
        z_floor
    }
}

impl ToolpathStrategy for PocketClearing {
    type Params = PocketClearingParams;

    fn name(&self) -> &str {
        "Pocket Clearing"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &PocketClearingParams,
    ) -> Result<Vec<Toolpath>> {
        let mut tp = Toolpath::new(tool.id, OperationType::Roughing, "Pocket Clearing");
        let tool_d = tool.shape.diameter();
        let tool_r = tool_d * 0.5;
        let step_over_mm = (tool_d * params.step_over).max(tool_d * 0.05);
        if !tool_d.is_finite()
            || tool_d <= 1e-4
            || !step_over_mm.is_finite()
            || step_over_mm <= 1e-4
        {
            return Ok(Vec::new());
        }
        let step_down = params.step_down.max(0.05);
        // Axial (floor) and radial (wall) skin default to
        // `stock_to_leave` but can be overridden independently — pros
        // typically want 0 on the floor and a small skin (0.1 mm or so)
        // on the walls for a clean finishing pass.
        let floor_skin = params
            .floor_stock_mm
            .unwrap_or(params.stock_to_leave)
            .max(0.0);
        let wall_skin = params
            .wall_stock_mm
            .unwrap_or(params.stock_to_leave)
            .max(0.0);
        let break_through = params.break_through_mm.max(0.0);

        for pocket in &params.pockets {
            // Raster bounds: a square around the pocket centre, inset
            // by tool_r + wall_skin so the cutter stays clear of the
            // pocket walls by the configured skin amount.
            let r = pocket.radius;
            let inset = tool_r + wall_skin;
            if r <= inset + 0.1 {
                continue;
            } // pocket too small for this tool
            let x_min = pocket.center.x - r + inset;
            let x_max = pocket.center.x + r - inset;
            let y_min = pocket.center.y - r + inset;
            let y_max = pocket.center.y + r - inset;
            let safe_z = pocket.top_z + 10.0;
            // Floor: nominal floor plus axial skin, then drop by the
            // break-through value so through-pockets get cleared.
            let z_floor = pocket.floor_z + floor_skin - break_through;
            if x_min >= x_max || y_min >= y_max || pocket.top_z <= z_floor {
                continue;
            }

            // Layer-by-layer step-down from just under the open top to floor.
            let mut z = pocket.top_z;
            while z > z_floor {
                z = (z - step_down).max(z_floor);
                let layer_entry_z = (z + step_down).min(pocket.top_z) + 0.5;
                let max_r = (r - inset).max(0.0);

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

                        // Reject XY positions outside the pocket's
                        // circular footprint. The inset matches the
                        // raster-bound inset above so the wall skin
                        // is honoured along the curved boundary too.
                        let dx = x - pocket.center.x;
                        let dy = y - pocket.center.y;
                        if dx * dx + dy * dy > max_r * max_r {
                            continue;
                        }

                        // Raycast straight down from above to find the nearest
                        // mesh surface and clamp the layer Z to it (plus the
                        // stock-to-leave margin) — keeps the cutter off the
                        // walls and the pocket floor.
                        let ray = Ray::new(
                            parry3d::math::Point::new(x as f32, y as f32, safe_z as f32),
                            Vector3::new(0.0, 0.0, -1.0_f32),
                        );
                        let mut hit_z = z_floor;
                        if let Some(toi) =
                            model
                                .mesh
                                .cast_local_ray(&ray, (safe_z - z_floor) as f32, true)
                        {
                            hit_z = (safe_z - toi as f64).max(z_floor) + floor_skin;
                        }
                        let target_z = z.max(hit_z);
                        row.push(Point3::new(x, y, target_z));
                    }

                    if !row.is_empty() {
                        let first = *row.first().unwrap();
                        let last = *row.last().unwrap();

                        // Check if we can stay down from the previous row on the same Z layer.
                        let can_stay_down = if let Some(prev) = prev_end {
                            !matches!(params.entry_mode, crate::strategies::EntryMode::Plunge)
                                && {
                                    let link_len = (first.xy() - prev.xy()).norm();
                                    let link_steps = (link_len / 0.5).ceil().max(2.0) as usize;
                                    (0..=link_steps).all(|k| {
                                        let lt = k as f64 / link_steps as f64;
                                        let lp = prev.coords.lerp(&first.coords, lt);
                                        let dx = lp.x - pocket.center.x;
                                        let dy = lp.y - pocket.center.y;
                                        if dx * dx + dy * dy > max_r * max_r + 1e-6 {
                                            return false;
                                        }
                                        let ray = Ray::new(
                                            parry3d::math::Point::new(
                                                lp.x as f32,
                                                lp.y as f32,
                                                safe_z as f32,
                                            ),
                                            Vector3::new(0.0, 0.0, -1.0_f32),
                                        );
                                        let mut obs_z = z_floor;
                                        if let Some(toi) = model.mesh.cast_local_ray(
                                            &ray,
                                            (safe_z - z_floor) as f32,
                                            true,
                                        ) {
                                            obs_z = (safe_z - toi as f64).max(z_floor) + floor_skin;
                                        }
                                        lp.z >= obs_z - 1e-4
                                    })
                                }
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
                            if let (Some(ps), Some(prev)) = (open_pass_start.take(), prev_end.take())
                            {
                                tp.finish_pass(ps);
                                tp.points.push(ToolpathPoint {
                                    position: Point3::new(prev.x, prev.y, safe_z),
                                    orientation: Vector3::z_axis(),
                                    feed_rate: 0.0,
                                    move_type: MoveType::Retract,
                                });
                            }

                            let pass_start = match params.entry_mode {
                                crate::strategies::EntryMode::Plunge => {
                                    tp.points.push(ToolpathPoint {
                                        position: Point3::new(first.x, first.y, safe_z),
                                        orientation: Vector3::z_axis(),
                                        feed_rate: 0.0,
                                        move_type: MoveType::Rapid,
                                    });
                                    let ps = tp.points.len();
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
                                    ps
                                }
                                crate::strategies::EntryMode::Ramp { angle_deg } => {
                                    let second = row.get(1).copied().unwrap_or(first);
                                    let dir_xy_vec = second.xy() - first.xy();
                                    let row_len = (last.xy() - first.xy()).norm();
                                    let angle_rad = angle_deg
                                        .to_radians()
                                        .clamp(1.0_f64.to_radians(), 60.0_f64.to_radians());
                                    let dir_xy = if dir_xy_vec.norm() > 1e-6 {
                                        dir_xy_vec.normalize()
                                    } else {
                                        nalgebra::Vector2::new(1.0, 0.0)
                                    };
                                    let mut entry_top_z = layer_entry_z.max(first.z + 0.5);
                                    let mut horiz_run = 0.0;
                                    for _ in 0..3 {
                                        let dz = (entry_top_z - first.z).max(0.0);
                                        horiz_run = (dz / angle_rad.tan()).min(row_len);
                                        let footprint_steps =
                                            (horiz_run / 0.5).ceil().max(8.0) as usize;
                                        let mut footprint_max_z = first.z;
                                        for k in 0..=footprint_steps {
                                            let dist = horiz_run * (k as f64 / footprint_steps as f64);
                                            let sx = first.x + dir_xy.x * dist;
                                            let sy = first.y + dir_xy.y * dist;
                                            footprint_max_z = footprint_max_z.max(surface_z_at(
                                                model, sx, sy, z_floor, safe_z, floor_skin,
                                            ));
                                        }
                                        let next_entry_z = entry_top_z.max(footprint_max_z + 0.5);
                                        if (next_entry_z - entry_top_z).abs() <= 1e-6 {
                                            entry_top_z = next_entry_z;
                                            break;
                                        }
                                        entry_top_z = next_entry_z;
                                    }
                                    let ramp_start = Point3::new(
                                        first.x + dir_xy.x * horiz_run,
                                        first.y + dir_xy.y * horiz_run,
                                        entry_top_z,
                                    );
                                    let rapid_safe_z = safe_z.max(entry_top_z + 0.5);
                                    tp.points.push(ToolpathPoint::rapid(Point3::new(
                                        ramp_start.x,
                                        ramp_start.y,
                                        rapid_safe_z,
                                    )));
                                    tp.points.push(ToolpathPoint::rapid(ramp_start));
                                    let ps = tp.points.len();
                                    let segments =
                                        (horiz_run / 1.0).ceil().clamp(2.0, 32.0) as usize;
                                    let plunge_feed = params.feed_rate * 0.5;
                                    for k in 0..=segments {
                                        let t = k as f64 / segments as f64;
                                        let mut pos = Point3::from(
                                            ramp_start.coords.lerp(&first.coords, t),
                                        );
                                        pos.z = pos.z.max(surface_z_at(
                                            model, pos.x, pos.y, z_floor, safe_z, floor_skin,
                                        ));
                                        tp.points.push(ToolpathPoint {
                                            position: pos,
                                            orientation: Vector3::z_axis(),
                                            feed_rate: plunge_feed,
                                            move_type: MoveType::LeadIn,
                                        });
                                    }
                                    for p in row.into_iter().skip(1) {
                                        tp.points.push(ToolpathPoint {
                                            position: p,
                                            orientation: Vector3::z_axis(),
                                            feed_rate: params.feed_rate,
                                            move_type: MoveType::Linear,
                                        });
                                    }
                                    ps
                                }
                                crate::strategies::EntryMode::Helical {
                                    radius_mm,
                                    pitch_mm,
                                } => {
                                    let plunge_feed = params.feed_rate * 0.5;
                                    let requested_r = radius_mm.max(0.1);
                                    let helix_r = if max_r > requested_r {
                                        requested_r
                                    } else {
                                        (max_r * 0.7).max(0.05).min(max_r)
                                    };
                                    let cx = pocket.center.x;
                                    let cy = pocket.center.y;
                                    let mut helix_max_z = first.z.max(surface_z_at(
                                        model, cx, cy, z_floor, safe_z, floor_skin,
                                    ));
                                    for k in 0..36 {
                                        let theta = (k as f64 / 36.0) * std::f64::consts::TAU;
                                        let hx = cx + helix_r * theta.cos();
                                        let hy = cy + helix_r * theta.sin();
                                        helix_max_z = helix_max_z.max(surface_z_at(
                                            model, hx, hy, z_floor, safe_z, floor_skin,
                                        ));
                                    }
                                    let entry_top_z = layer_entry_z.max(helix_max_z + 0.5);
                                    let helix_bot_z = z.max(helix_max_z);
                                    let rapid_safe_z = safe_z.max(entry_top_z + 0.5);

                                    if helix_r > 0.05 && entry_top_z > helix_bot_z + 1e-6 {
                                        let pitch = pitch_mm.max(0.1);
                                        let dz = (entry_top_z - helix_bot_z).max(0.0);
                                        let n_revs = (dz / pitch).max(0.5);
                                        let total_steps =
                                            ((n_revs * 36.0).ceil() as usize).max(12);
                                        let total_sweep = n_revs * std::f64::consts::TAU;
                                        let start_pt = Point3::new(
                                            cx + helix_r,
                                            cy,
                                            entry_top_z,
                                        );
                                        tp.points.push(ToolpathPoint::rapid(Point3::new(
                                            start_pt.x,
                                            start_pt.y,
                                            rapid_safe_z,
                                        )));
                                        tp.points.push(ToolpathPoint::rapid(start_pt));
                                        let ps = tp.points.len();
                                        for k in 0..=total_steps {
                                            let t = k as f64 / total_steps as f64;
                                            let theta = total_sweep * t;
                                            let px = cx + helix_r * theta.cos();
                                            let py = cy + helix_r * theta.sin();
                                            let pz = (entry_top_z + (helix_bot_z - entry_top_z) * t)
                                                .max(surface_z_at(
                                                    model, px, py, z_floor, safe_z, floor_skin,
                                                ));
                                            tp.points.push(ToolpathPoint {
                                                position: Point3::new(px, py, pz),
                                                orientation: Vector3::z_axis(),
                                                feed_rate: plunge_feed,
                                                move_type: MoveType::LeadIn,
                                            });
                                        }
                                        let end_theta = total_sweep;
                                        let end_x = cx + helix_r * end_theta.cos();
                                        let end_y = cy + helix_r * end_theta.sin();
                                        if first.z > helix_bot_z + 1e-6 {
                                            tp.points.push(ToolpathPoint {
                                                position: Point3::new(end_x, end_y, first.z),
                                                orientation: Vector3::z_axis(),
                                                feed_rate: params.feed_rate,
                                                move_type: MoveType::Linear,
                                            });
                                        }
                                        for p in row {
                                            tp.points.push(ToolpathPoint {
                                                position: p,
                                                orientation: Vector3::z_axis(),
                                                feed_rate: params.feed_rate,
                                                move_type: MoveType::Linear,
                                            });
                                        }
                                        ps
                                    } else {
                                        let fallback_top_z = layer_entry_z.max(first.z + 0.5);
                                        let fallback_safe_z = safe_z.max(fallback_top_z + 0.5);
                                        tp.points.push(ToolpathPoint::rapid(Point3::new(
                                            first.x,
                                            first.y,
                                            fallback_safe_z,
                                        )));
                                        tp.points.push(ToolpathPoint::rapid(Point3::new(
                                            first.x,
                                            first.y,
                                            fallback_top_z,
                                        )));
                                        let ps = tp.points.len();
                                        for (idx, p) in row.into_iter().enumerate() {
                                            tp.points.push(ToolpathPoint {
                                                position: p,
                                                orientation: Vector3::z_axis(),
                                                feed_rate: if idx == 0 {
                                                    plunge_feed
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
                                        ps
                                    }
                                }
                            };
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
        }

        Ok(vec![tp])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StockShape, WorkpieceModel};
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    fn empty_model() -> WorkpieceModel {
        let verts = vec![
            PPoint::<f32>::new(0.0, 0.0, 0.0),
            PPoint::<f32>::new(10.0, 0.0, 0.0),
            PPoint::<f32>::new(5.0, 10.0, 0.0),
        ];
        let tris = vec![[0u32, 1, 2]];
        WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
            },
        )
    }

    #[test]
    fn produces_raster_for_a_pocket() {
        let params = PocketClearingParams {
            pockets: vec![PocketRef {
                center: Point3::new(0.0, 0.0, 0.0),
                floor_z: -5.0,
                top_z: 0.0,
                radius: 10.0,
            }],
            step_down: 2.0,
            step_over: 0.5,
            feed_rate: 600.0,
            stock_to_leave: 0.0,
            floor_stock_mm: None,
            wall_stock_mm: None,
            break_through_mm: 0.0,
            direction: crate::strategies::CutDirection::Climb,
            z_range: crate::strategies::ZRange::default(),
            spring_pass: crate::strategies::SpringPass::default(),
            entry_mode: crate::strategies::EntryMode::default(),
        };
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = PocketClearing
            .generate(&empty_model(), &tool, &machine, &params)
            .unwrap();
        assert_eq!(paths.len(), 1);
        assert!(!paths[0].points.is_empty(), "expected raster points");
    }

    #[test]
    fn skips_pocket_smaller_than_tool() {
        let params = PocketClearingParams {
            pockets: vec![PocketRef {
                center: Point3::new(0.0, 0.0, 0.0),
                floor_z: -5.0,
                top_z: 0.0,
                radius: 1.0, // 2 mm wide; 6 mm tool can't enter
            }],
            ..Default::default()
        };
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = PocketClearing
            .generate(&empty_model(), &tool, &machine, &params)
            .unwrap();
        assert!(
            paths[0].points.is_empty(),
            "small pocket should produce no points"
        );
    }

    #[test]
    fn helical_entry_stays_inside_pocket_radius_and_starts_near_cut_top() {
        let pocket = PocketRef {
            center: Point3::new(10.0, 10.0, 0.0),
            floor_z: -4.0,
            top_z: 0.0,
            radius: 12.0,
        };
        let wall_skin = 0.5;
        let floor_skin = 0.2;
        let break_through = 0.3;
        let params = PocketClearingParams {
            pockets: vec![pocket.clone()],
            step_down: 2.0,
            step_over: 0.5,
            feed_rate: 600.0,
            stock_to_leave: 0.0,
            floor_stock_mm: Some(floor_skin),
            wall_stock_mm: Some(wall_skin),
            break_through_mm: break_through,
            entry_mode: crate::strategies::EntryMode::Helical {
                radius_mm: 2.5,
                pitch_mm: 1.0,
            },
            ..Default::default()
        };
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = PocketClearing
            .generate(&empty_model(), &tool, &machine, &params)
            .unwrap();
        let tp = &paths[0];

        let max_r = pocket.radius - (3.0 + wall_skin);
        let lead_ins: Vec<_> = tp
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::LeadIn)
            .collect();
        assert!(lead_ins.len() > 10, "expected helical LeadIn points");
        for p in &lead_ins {
            let radial = ((p.position.x - pocket.center.x).powi(2)
                + (p.position.y - pocket.center.y).powi(2))
            .sqrt();
            assert!(
                radial <= max_r + 1e-6,
                "helical entry point outside pocket wall skin: r={radial} > max_r={max_r}"
            );
        }
        // First helix starts near top_z + 0.5 (not safe_z = top_z + 10.0)
        assert!(
            (lead_ins[0].position.z - 0.5).abs() < 1e-6,
            "first helix should start near cut top + 0.5, got {}",
            lead_ins[0].position.z
        );
        // Floor depth honors floor_stock_mm and break_through_mm: -4.0 + 0.2 - 0.3 = -4.1
        let min_z = tp
            .points
            .iter()
            .filter(|p| p.move_type.is_cutting())
            .map(|p| p.position.z)
            .fold(f64::INFINITY, f64::min);
        assert!(
            (min_z - (-4.1)).abs() < 1e-6,
            "expected floor z=-4.1, got {min_z}"
        );
    }

    fn raised_floor_model(floor_z: f32) -> WorkpieceModel {
        let verts = vec![
            PPoint::<f32>::new(-20.0, -20.0, floor_z),
            PPoint::<f32>::new(20.0, -20.0, floor_z),
            PPoint::<f32>::new(20.0, 20.0, floor_z),
            PPoint::<f32>::new(-20.0, 20.0, floor_z),
        ];
        let tris = vec![[0u32, 1, 2], [0, 2, 3]];
        WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
            },
        )
    }

    #[test]
    fn helical_and_ramp_entry_never_rapid_below_raised_floor() {
        let raised_z = -0.8;
        let floor_skin = 0.2;
        let model = raised_floor_model(raised_z as f32);
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let pocket = PocketRef {
            center: Point3::new(0.0, 0.0, 0.0),
            floor_z: -5.0,
            top_z: 0.0,
            radius: 12.0,
        };

        for entry_mode in [
            crate::strategies::EntryMode::Helical {
                radius_mm: 2.5,
                pitch_mm: 1.0,
            },
            crate::strategies::EntryMode::Ramp { angle_deg: 10.0 },
        ] {
            let params = PocketClearingParams {
                pockets: vec![pocket.clone()],
                step_down: 2.0,
                step_over: 0.5,
                feed_rate: 600.0,
                stock_to_leave: 0.0,
                floor_stock_mm: Some(floor_skin),
                wall_stock_mm: Some(0.0),
                break_through_mm: 0.0,
                entry_mode: entry_mode.clone(),
                ..Default::default()
            };
            let paths = PocketClearing
                .generate(&model, &tool, &machine, &params)
                .unwrap();
            let tp = &paths[0];
            assert!(!tp.points.is_empty());

            for p in &tp.points {
                if p.move_type == MoveType::Rapid {
                    assert!(
                        p.position.z >= raised_z + floor_skin + 0.5 - 1e-6,
                        "{entry_mode:?}: Rapid move entered raised floor/skin at z={}",
                        p.position.z
                    );
                } else if p.move_type.is_cutting() {
                    assert!(
                        p.position.z >= raised_z + floor_skin - 1e-6,
                        "{entry_mode:?}: cutting move gouged raised floor+skin at z={}",
                        p.position.z
                    );
                }
            }
        }
    }

    #[test]
    fn zero_diameter_tool_returns_cleanly_without_hanging() {
        let params = PocketClearingParams {
            pockets: vec![PocketRef {
                center: Point3::new(0.0, 0.0, 0.0),
                floor_z: -5.0,
                top_z: 0.0,
                radius: 10.0,
            }],
            ..Default::default()
        };
        let zero_tool = Tool::flat_end(1, "0mm", 0.0, 10.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = PocketClearing
            .generate(&empty_model(), &zero_tool, &machine, &params)
            .unwrap();
        assert!(paths.iter().all(|tp| tp.points.is_empty()));
    }
}
