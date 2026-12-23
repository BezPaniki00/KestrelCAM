//! 3D Relief roughing and finishing toolpath strategies with full-cutter
//! contact against [`Heightfield`] models (Etap E9).

use crate::geometry2d::Region2;
use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::relief::Heightfield;
use crate::strategies::traits::ToolpathStrategy;
use crate::surface::contact::BottomProfile;
use crate::tool::Tool;
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};
use anyhow::{bail, ensure, Result};
use nalgebra::{Point3, Unit, Vector3};
use serde::{Deserialize, Serialize};

fn z_up() -> Unit<Vector3<f64>> {
    Unit::new_normalize(Vector3::new(0.0, 0.0, 1.0))
}

fn push_point(
    points: &mut Vec<ToolpathPoint>,
    x: f64,
    y: f64,
    z: f64,
    feed_rate: f64,
    move_type: MoveType,
) {
    points.push(ToolpathPoint {
        position: Point3::new(x, y, z),
        orientation: z_up(),
        feed_rate,
        move_type,
    });
}

/// Minimum non-gouging tool-tip Z at `(x, y)` above `hf` for a cutter whose
/// axial bottom envelope is `profile`, keeping at least `stock_to_leave` [mm].
pub fn tool_tip_z_on_heightfield(
    hf: &Heightfield,
    profile: BottomProfile,
    x: f64,
    y: f64,
    stock_to_leave: f64,
) -> Option<f64> {
    let center_h = hf.sample_bilinear(x, y)?;
    let r_max = profile.radius;
    let mut best_z = center_h + stock_to_leave - profile.bottom(0.0);

    // Sample all grid cells within cutter footprint
    let c0 = (((x - r_max - hf.origin[0]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, hf.cols as isize - 1) as usize;
    let c1 = (((x + r_max - hf.origin[0]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, hf.cols as isize - 1) as usize;
    let r0 = (((y - r_max - hf.origin[1]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, hf.rows as isize - 1) as usize;
    let r1 = (((y + r_max - hf.origin[1]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, hf.rows as isize - 1) as usize;

    for row in r0..=r1 {
        let gy = hf.origin[1] + row as f64 * hf.pixel_size_mm;
        for col in c0..=c1 {
            let gx = hf.origin[0] + col as f64 * hf.pixel_size_mm;
            let rad = (gx - x).hypot(gy - y);
            if rad <= r_max + 1e-9 {
                let h = hf.z[row * hf.cols + col];
                let candidate = h + stock_to_leave - profile.bottom(rad.min(r_max));
                if candidate > best_z {
                    best_z = candidate;
                }
            }
        }
    }

    // Sub-cell sampling when cutter radius is comparable to or smaller than pixel spacing
    if hf.pixel_size_mm > 0.35 * r_max {
        let sub_n = 3_isize;
        let step = r_max / sub_n as f64;
        for ix in -sub_n..=sub_n {
            for iy in -sub_n..=sub_n {
                let dx = ix as f64 * step;
                let dy = iy as f64 * step;
                let rad = dx.hypot(dy);
                if rad > 1e-9 && rad <= r_max {
                    if let Some(h) = hf.sample_bilinear(x + dx, y + dy) {
                        let candidate = h + stock_to_leave - profile.bottom(rad);
                        if candidate > best_z {
                            best_z = candidate;
                        }
                    }
                }
            }
        }
    }

    Some(best_z)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReliefRoughingParams {
    #[serde(default)]
    pub boundary_vector_ids: Vec<String>,
    pub step_over: f64,
    pub step_down: f64,
    pub stock_to_leave: f64,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub raster_angle_deg: f64,
    pub sample_step_mm: f64,
}

impl Default for ReliefRoughingParams {
    fn default() -> Self {
        Self {
            boundary_vector_ids: Vec::new(),
            step_over: 2.5,
            step_down: 2.0,
            stock_to_leave: 0.4,
            safe_z: 25.0,
            feed_rate: 1000.0,
            plunge_rate: 300.0,
            raster_angle_deg: 0.0,
            sample_step_mm: 0.5,
        }
    }
}

pub struct ReliefRoughing {
    pub heightfield: Heightfield,
    pub boundary: Option<Region2>,
}

impl ToolpathStrategy for ReliefRoughing {
    type Params = ReliefRoughingParams;

    fn name(&self) -> &'static str {
        "Relief Roughing"
    }

    fn generate(
        &self,
        _model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        self.heightfield.validate()?;
        ensure!(
            params.step_over.is_finite() && params.step_over > 0.0,
            "Relief roughing step_over must be positive"
        );
        ensure!(
            params.step_down.is_finite() && params.step_down > 0.0,
            "Relief roughing step_down must be positive"
        );
        ensure!(
            params.stock_to_leave.is_finite() && params.stock_to_leave >= 0.0,
            "Relief roughing stock_to_leave must be non-negative"
        );
        ensure!(
            params.sample_step_mm.is_finite() && params.sample_step_mm >= 0.05,
            "Relief roughing sample_step_mm must be at least 0.05 mm"
        );
        ensure!(
            params.feed_rate.is_finite() && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Relief roughing feed_rate and plunge_rate must be positive"
        );

        ensure!(
            params.safe_z.is_finite(),
            "Relief roughing safe_z must be finite"
        );
        let profile = BottomProfile::from_tool(tool)?;
        let ((bmin_x, bmin_y), (bmax_x, bmax_y)) = effective_bounds(&self.heightfield, self.boundary.as_ref());
        let (z_min, z_max) = self.heightfield.z_range();
        let top_start = z_max + params.stock_to_leave;
        let bot_end = z_min + params.stock_to_leave;
        // Never clamp workpiece-space safe_z down to machine-frame travel_limits.z.1
        // (which is typically 0.0 on routers and would crash rapids through the relief).
        let safe_z = params.safe_z.max(top_start + 3.0);

        let mut slices = Vec::new();
        let mut cur_z = top_start - params.step_down;
        while cur_z > bot_end + 1e-6 {
            slices.push(cur_z);
            cur_z -= params.step_down;
        }
        slices.push(bot_end);

        let (sin_a, cos_a) = params.raster_angle_deg.to_radians().sin_cos();
        let corners = [
            [bmin_x, bmin_y],
            [bmax_x, bmin_y],
            [bmax_x, bmax_y],
            [bmin_x, bmax_y],
        ];
        let (u_min, u_max, v_min, v_max) = rotated_extents(&corners, cos_a, sin_a);

        let mut tp = Toolpath::new(tool.id, OperationType::Roughing, self.name());
        let mut prev_slice_z = top_start + params.step_down;

        for slice_z in slices {
            let n_lines = (((v_max - v_min) / params.step_over).ceil() as usize).max(1);
            for line_i in 0..=n_lines {
                crate::toolpath::cancellation::checkpoint()?;
                let v = (v_min + line_i as f64 * params.step_over).min(v_max);
                let forward = line_i % 2 == 0;
                let n_steps = (((u_max - u_min) / params.sample_step_mm).ceil() as usize).max(1);

                let mut active = false;
                let mut pass_start = 0usize;
                for s in 0..=n_steps {
                    let frac = s as f64 / n_steps as f64;
                    let u = if forward {
                        u_min + frac * (u_max - u_min)
                    } else {
                        u_max - frac * (u_max - u_min)
                    };
                    let x = u * cos_a - v * sin_a;
                    let y = u * sin_a + v * cos_a;

                    let inside_boundary = self
                        .boundary
                        .as_ref()
                        .is_none_or(|reg| reg.contains([x, y]));
                    let cut_z = inside_boundary
                        .then(|| {
                            tool_tip_z_on_heightfield(
                                &self.heightfield,
                                profile,
                                x,
                                y,
                                params.stock_to_leave,
                            )
                        })
                        .flatten();

                    match cut_z {
                        Some(target_z) if target_z <= prev_slice_z + 1e-5 => {
                            let z = slice_z.max(target_z);
                            if !active {
                                push_point(&mut tp.points, x, y, safe_z, params.feed_rate, MoveType::Rapid);
                                pass_start = tp.points.len();
                                push_point(&mut tp.points, x, y, z, params.plunge_rate, MoveType::Linear);
                                active = true;
                            } else {
                                push_point(&mut tp.points, x, y, z, params.feed_rate, MoveType::Linear);
                            }
                        }
                        _ => {
                            if active {
                                tp.finish_pass(pass_start);
                                if let Some(last) = tp.points.last().cloned() {
                                    push_point(
                                        &mut tp.points,
                                        last.position.x,
                                        last.position.y,
                                        safe_z,
                                        params.feed_rate,
                                        MoveType::Rapid,
                                    );
                                }
                                active = false;
                            }
                        }
                    }
                }
                if active {
                    tp.finish_pass(pass_start);
                    if let Some(last) = tp.points.last().cloned() {
                        push_point(
                            &mut tp.points,
                            last.position.x,
                            last.position.y,
                            safe_z,
                            params.feed_rate,
                            MoveType::Rapid,
                        );
                    }
                }
            }
            prev_slice_z = slice_z;
        }

        if tp.points.is_empty() {
            bail!("Relief roughing produced no cutting moves inside target domain");
        }
        Ok(vec![tp])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReliefFinishingParams {
    #[serde(default)]
    pub boundary_vector_ids: Vec<String>,
    pub step_over: f64,
    pub stock_to_leave: f64,
    pub raster_angle_deg: f64,
    #[serde(default)]
    pub cross_hatch: bool,
    pub sample_step_mm: f64,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
}

impl Default for ReliefFinishingParams {
    fn default() -> Self {
        Self {
            boundary_vector_ids: Vec::new(),
            step_over: 0.8,
            stock_to_leave: 0.0,
            raster_angle_deg: 0.0,
            cross_hatch: false,
            sample_step_mm: 0.35,
            safe_z: 25.0,
            feed_rate: 1200.0,
            plunge_rate: 400.0,
            }
    }
}

pub struct ReliefFinishing {
    pub heightfield: Heightfield,
    pub boundary: Option<Region2>,
}

impl ToolpathStrategy for ReliefFinishing {
    type Params = ReliefFinishingParams;

    fn name(&self) -> &'static str {
        "Relief Finishing"
    }

    fn generate(
        &self,
        _model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        self.heightfield.validate()?;
        ensure!(
            params.step_over.is_finite() && params.step_over > 0.0,
            "Relief finishing step_over must be positive"
        );
        ensure!(
            params.stock_to_leave.is_finite() && params.stock_to_leave >= 0.0,
            "Relief finishing stock_to_leave must be non-negative"
        );
        ensure!(
            params.sample_step_mm.is_finite() && params.sample_step_mm >= 0.02,
            "Relief finishing sample_step_mm must be at least 0.02 mm"
        );
        ensure!(
            params.feed_rate.is_finite() && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Relief finishing feed_rate and plunge_rate must be positive"
        );

        ensure!(
            params.safe_z.is_finite(),
            "Relief finishing safe_z must be finite"
        );
        let profile = BottomProfile::from_tool(tool)?;
        let ((bmin_x, bmin_y), (bmax_x, bmax_y)) = effective_bounds(&self.heightfield, self.boundary.as_ref());
        let (_, z_max) = self.heightfield.z_range();
        // Never clamp workpiece-space safe_z down to machine-frame travel_limits.z.1.
        let safe_z = params.safe_z.max(z_max + params.stock_to_leave + 3.0);

        let angles: Vec<f64> = if params.cross_hatch {
            vec![params.raster_angle_deg, params.raster_angle_deg + 90.0]
        } else {
            vec![params.raster_angle_deg]
        };

        let corners = [
            [bmin_x, bmin_y],
            [bmax_x, bmin_y],
            [bmax_x, bmax_y],
            [bmin_x, bmax_y],
        ];
        let mut tp = Toolpath::new(tool.id, OperationType::Finishing, self.name());

        for angle_deg in angles {
            let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();
            let (u_min, u_max, v_min, v_max) = rotated_extents(&corners, cos_a, sin_a);
            let n_lines = (((v_max - v_min) / params.step_over).ceil() as usize).max(1);
            let n_steps = (((u_max - u_min) / params.sample_step_mm).ceil() as usize).max(1);

            for line_i in 0..=n_lines {
                crate::toolpath::cancellation::checkpoint()?;
                let v = (v_min + line_i as f64 * params.step_over).min(v_max);
                let forward = line_i % 2 == 0;
                let mut active = false;
                let mut pass_start = 0usize;

                for s in 0..=n_steps {
                    let frac = s as f64 / n_steps as f64;
                    let u = if forward {
                        u_min + frac * (u_max - u_min)
                    } else {
                        u_max - frac * (u_max - u_min)
                    };
                    let x = u * cos_a - v * sin_a;
                    let y = u * sin_a + v * cos_a;

                    let inside_boundary = self
                        .boundary
                        .as_ref()
                        .is_none_or(|reg| reg.contains([x, y]));
                    let z_opt = inside_boundary
                        .then(|| {
                            tool_tip_z_on_heightfield(
                                &self.heightfield,
                                profile,
                                x,
                                y,
                                params.stock_to_leave,
                            )
                        })
                        .flatten();

                    match z_opt {
                        Some(z) => {
                            if !active {
                                push_point(&mut tp.points, x, y, safe_z, params.feed_rate, MoveType::Rapid);
                                pass_start = tp.points.len();
                                push_point(&mut tp.points, x, y, z, params.plunge_rate, MoveType::Linear);
                                active = true;
                            } else {
                                push_point(&mut tp.points, x, y, z, params.feed_rate, MoveType::Linear);
                            }
                        }
                        None => {
                            if active {
                                tp.finish_pass(pass_start);
                                if let Some(last) = tp.points.last().cloned() {
                                    push_point(
                                        &mut tp.points,
                                        last.position.x,
                                        last.position.y,
                                        safe_z,
                                        params.feed_rate,
                                        MoveType::Rapid,
                                    );
                                }
                                active = false;
                            }
                        }
                    }
                }
                if active {
                    tp.finish_pass(pass_start);
                    if let Some(last) = tp.points.last().cloned() {
                        push_point(
                            &mut tp.points,
                            last.position.x,
                            last.position.y,
                            safe_z,
                            params.feed_rate,
                            MoveType::Rapid,
                        );
                    }
                }
            }
        }

        if tp.points.is_empty() {
            bail!("Relief finishing produced no cutting moves inside target domain");
        }
        Ok(vec![tp])
    }
}

fn effective_bounds(hf: &Heightfield, boundary: Option<&Region2>) -> ((f64, f64), (f64, f64)) {
    let (hmin, hmax) = hf.bounds_xy();
    if let Some((bmin, bmax)) = boundary.and_then(|r| r.bounds()) {
        (
            (bmin[0].max(hmin[0]), bmin[1].max(hmin[1])),
            (bmax[0].min(hmax[0]), bmax[1].min(hmax[1])),
        )
    } else {
        ((hmin[0], hmin[1]), (hmax[0], hmax[1]))
    }
}

fn rotated_extents(corners: &[[f64; 2]; 4], cos_a: f64, sin_a: f64) -> (f64, f64, f64, f64) {
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for &[x, y] in corners {
        let u = x * cos_a + y * sin_a;
        let v = -x * sin_a + y * cos_a;
        u_min = u_min.min(u);
        u_max = u_max.max(u);
        v_min = v_min.min(v);
        v_max = v_max.max(v);
    }
    (u_min, u_max, v_min, v_max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AssetStore;
    use crate::geometry2d::{Path2, VectorDocument};
    use crate::kinematics::default_machines::default_trunnion_config;
    use crate::relief::{
        CombineMode, ReliefComponent, ReliefDocument, ReliefProfile, ReliefSource, TiltFade,
    };

    fn dome_relief() -> Heightfield {
        let mut vectors = VectorDocument::default();
        let id = vectors.add("dome", vec![Path2::rectangle(5.0, 5.0, 20.0, 20.0).unwrap()]);
        let doc = ReliefDocument {
            width_mm: 30.0,
            height_mm: 30.0,
            origin: [0.0, 0.0],
            pixel_size_mm: 0.5,
            components: vec![ReliefComponent {
                id: "d".into(),
                name: "Dome".into(),
                enabled: true,
                combine: CombineMode::Add,
                source: ReliefSource::VectorShape {
                    vector_ids: vec![id],
                    profile: ReliefProfile::Dome { angle_deg: 90.0 },
                    height_mm: 6.0,
                    base_height_mm: 0.0,
                    smooth_radius_mm: 0.0,
                },
                tilt_fade: TiltFade::default(),
                z_scale: 1.0,
            }],
        };
        doc.bake(&vectors, &AssetStore::default()).unwrap()
    }

    #[test]
    fn relief_roughing_maintains_stock_to_leave_above_dome() {
        let hf = dome_relief();
        let mesh = hf.to_tri_mesh(-2.0).unwrap();
        let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
        let tool = Tool::flat_end(1, "6mm", 6.0, 20.0);
        let machine = default_trunnion_config();
        let params = ReliefRoughingParams {
            step_over: 2.0,
            step_down: 1.5,
            stock_to_leave: 0.5,
            ..Default::default()
        };

        let paths = ReliefRoughing {
            heightfield: hf.clone(),
            boundary: None,
        }
        .generate(&model, &tool, &machine, &params)
        .unwrap();

        let profile = BottomProfile::from_tool(&tool).unwrap();
        let mut cut_count = 0usize;
        for pt in &paths[0].points {
            if pt.move_type == MoveType::Rapid {
                assert!(
                    pt.position.z >= 6.5 + 3.0 - 1e-6,
                    "roughing rapid crashed below relief clearance: z={}",
                    pt.position.z
                );
            }
            if pt.move_type == MoveType::Linear {
                cut_count += 1;
                let min_tip = tool_tip_z_on_heightfield(&hf, profile, pt.position.x, pt.position.y, 0.5)
                    .unwrap();
                assert!(
                    pt.position.z >= min_tip - 1e-6,
                    "roughing gouged stock_to_leave at ({}, {}): z={} < {}",
                    pt.position.x,
                    pt.position.y,
                    pt.position.z,
                    min_tip
                );
            }
        }
        assert!(cut_count > 50);
    }

    #[test]
    fn relief_finishing_with_ball_and_tapered_ball_nose_never_gouges_dome() {
        let hf = dome_relief();
        let mesh = hf.to_tri_mesh(-2.0).unwrap();
        let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
        let machine = default_trunnion_config();

        for tool in [
            Tool::ball_end(2, "4mm Ball", 4.0, 15.0),
            Tool::tapered_ball_nose(3, "R1 Tapered", 1.0, 5.0, 20.0),
        ] {
            let params = ReliefFinishingParams {
                step_over: 1.0,
                cross_hatch: true,
                sample_step_mm: 0.5,
                ..Default::default()
            };
            let paths = ReliefFinishing {
                heightfield: hf.clone(),
                boundary: None,
            }
            .generate(&model, &tool, &machine, &params)
            .unwrap();

            let profile = BottomProfile::from_tool(&tool).unwrap();
            let mut max_center_height = 0.0_f64;
            for pt in &paths[0].points {
                if pt.move_type == MoveType::Rapid {
                    assert!(
                        pt.position.z >= 6.0 + 3.0 - 1e-6,
                        "finishing rapid crashed below relief clearance for {}: z={}",
                        tool.name,
                        pt.position.z
                    );
                }
                if pt.move_type == MoveType::Linear {
                    let tip_min =
                        tool_tip_z_on_heightfield(&hf, profile, pt.position.x, pt.position.y, 0.0)
                            .unwrap();
                    assert!(
                        pt.position.z >= tip_min - 1e-6,
                        "finishing gouge with {}: z={} < {tip_min}",
                        tool.name,
                        pt.position.z
                    );
                    if let Some(h) = hf.sample_bilinear(pt.position.x, pt.position.y) {
                        max_center_height = max_center_height.max(h);
                    }
                }
            }
            assert!(max_center_height > 5.5, "finishing did not trace dome crown");
        }
    }
}
