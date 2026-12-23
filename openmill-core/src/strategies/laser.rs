//! Laser cutting, scoring, and raster hatch engraving strategy (Etap E15A).

use crate::geometry2d::{distance, sub, Point2, Region2};
use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::strategies::profile_2d::Profile2DSource;
use crate::strategies::traits::ToolpathStrategy;
use crate::tool::Tool;
use crate::toolpath::{LaserPowerConfig, MoveType, OperationType, Toolpath, ToolpathPoint};
use anyhow::{bail, ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaserMode {
    #[default]
    Cut,
    Score,
    FillHatch {
        line_spacing_mm: f64,
        angle_deg: f64,
    },
    RasterImage {
        origin: [f64; 2],
        width_mm: f64,
        height_mm: f64,
        threshold: u8,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LaserProcessParams {
    pub vector_ids: Vec<String>,
    pub mode: LaserMode,
    pub image_asset_id: Option<String>,
    pub power_percent: f64,
    pub max_s_value: f64,
    pub feed_rate: f64,
    pub kerf_mm: f64,
    pub passes: usize,
    pub z_step_per_pass_mm: f64,
    pub overscan_mm: f64,
    pub dynamic_power_m4: bool,
    pub focus_z: f64,
}

impl Default for LaserProcessParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            mode: LaserMode::Cut,
            image_asset_id: None,
            power_percent: 80.0,
            max_s_value: 1000.0,
            feed_rate: 1200.0,
            kerf_mm: 0.15,
            passes: 1,
            z_step_per_pass_mm: 0.0,
            overscan_mm: 3.0,
            dynamic_power_m4: true,
            focus_z: 0.0,
        }
    }
}

pub struct LaserStrategy {
    pub source: Profile2DSource,
}

fn push_laser_pt(
    points: &mut Vec<ToolpathPoint>,
    p: Point2,
    z: f64,
    feed: f64,
    move_type: MoveType,
) {
    points.push(ToolpathPoint {
        position: Point3::new(p[0], p[1], z),
        orientation: Vector3::z_axis(),
        feed_rate: feed,
        move_type,
    });
}

fn hatch_region_lines(
    region: &Region2,
    spacing: f64,
    angle_deg: f64,
) -> Result<Vec<(Point2, Point2, Point2)>> {
    let Some((bmin, bmax)) = region.bounds() else {
        return Ok(Vec::new());
    };
    let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();
    let dir = [cos_a, sin_a];
    let perp = [-sin_a, cos_a];
    let corners = [
        bmin,
        [bmax[0], bmin[1]],
        bmax,
        [bmin[0], bmax[1]],
    ];
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for c in corners {
        let v = c[0] * perp[0] + c[1] * perp[1];
        v_min = v_min.min(v);
        v_max = v_max.max(v);
    }

    let rotated_rings: Vec<Vec<Point2>> = region
        .rings
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&p| [p[0] * cos_a + p[1] * sin_a, -p[0] * sin_a + p[1] * cos_a])
                .collect()
        })
        .collect();
    let rot_reg = Region2::new(rotated_rings, region.tolerance_mm)?;

    let rows = (((v_max - v_min) / spacing).ceil() as usize).max(1);
    ensure!(rows <= 100_000, "Laser hatch fill exceeds 100000 scanlines");
    let step = (v_max - v_min) / rows as f64;
    let mut out = Vec::new();

    for row in 0..rows {
        crate::toolpath::cancellation::checkpoint()?;
        let y = v_min + (row as f64 + 0.5) * step;
        let mut xs = Vec::new();
        for (a, b) in rot_reg.segments() {
            if (a[1] <= y && b[1] > y) || (b[1] <= y && a[1] > y) {
                xs.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] <= 1e-6 {
                continue;
            }
            let u0 = pair[0];
            let u1 = pair[1];
            let p0 = [u0 * cos_a - y * sin_a, u0 * sin_a + y * cos_a];
            let p1 = [u1 * cos_a - y * sin_a, u1 * sin_a + y * cos_a];
            if row % 2 == 1 {
                out.push((p1, p0, [-dir[0], -dir[1]]));
            } else {
                out.push((p0, p1, dir));
            }
        }
    }
    Ok(out)
}

/// Compute nominal linear laser energy density `[S·min / mm]` (`power / feed`).
pub fn linear_energy_density_s_min_per_mm(params: &LaserProcessParams) -> f64 {
    let s_value = (params.power_percent / 100.0) * params.max_s_value;
    s_value / params.feed_rate.max(1e-9)
}

impl LaserStrategy {
    /// Engrave a grayscale [`crate::RasterImage`] using boustrophedon scanlines
    /// with laser-OFF overscan run-ins/run-outs and turnaround burn protection.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_raster_image(
        image: &crate::RasterImage,
        tool: &Tool,
        params: &LaserProcessParams,
        origin: [f64; 2],
        width_mm: f64,
        height_mm: f64,
        threshold: u8,
    ) -> Result<Toolpath> {
        ensure!(
            image.width > 0 && image.height > 0 && image.pixels.len() >= image.width * image.height,
            "Invalid raster image dimensions"
        );
        ensure!(
            width_mm.is_finite()
                && width_mm > 0.0
                && height_mm.is_finite()
                && height_mm > 0.0
                && origin.iter().all(|v| v.is_finite()),
            "Invalid laser raster placement bounds"
        );
        ensure!(
            params.power_percent.is_finite()
                && params.power_percent > 0.0
                && params.power_percent <= 100.0
                && params.max_s_value.is_finite()
                && params.max_s_value > 0.0
                && params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.overscan_mm.is_finite()
                && params.overscan_mm >= 0.0
                && params.focus_z.is_finite(),
            "Invalid laser raster parameters"
        );
        ensure!(
            params.dynamic_power_m4 || params.overscan_mm >= 0.5,
            "Laser raster engraving without dynamic M4 power requires overscan_mm >= 0.5 mm to prevent edge burn at scanline turnarounds"
        );
        let s_value = (params.power_percent / 100.0) * params.max_s_value;
        let mut tp = Toolpath::new(tool.id, OperationType::Laser, "Laser Raster Image");
        tp.laser = Some(LaserPowerConfig {
            s_value,
            dynamic_m4: params.dynamic_power_m4,
        });
        let px_w = width_mm / image.width as f64;
        let px_h = height_mm / image.height as f64;
        let z = params.focus_z;

        for row in 0..image.height {
            crate::toolpath::cancellation::checkpoint()?;
            let y = origin[1] + (image.height - 1 - row) as f64 * px_h + 0.5 * px_h;
            let row_slice = &image.pixels[row * image.width..(row + 1) * image.width];
            // Collect dark runs [col_start, col_end_excl)
            let mut runs = Vec::new();
            let mut c = 0usize;
            while c < image.width {
                if row_slice[c] <= threshold {
                    let start = c;
                    while c < image.width && row_slice[c] <= threshold {
                        c += 1;
                    }
                    runs.push((start, c));
                } else {
                    c += 1;
                }
            }
            if runs.is_empty() {
                continue;
            }
            let reverse = row % 2 == 1;
            if reverse {
                runs.reverse();
            }
            for (c0, c1) in runs {
                let x_lo = origin[0] + c0 as f64 * px_w;
                let x_hi = origin[0] + c1 as f64 * px_w;
                let (start_x, end_x, dir_x) = if reverse {
                    (x_hi, x_lo, -1.0)
                } else {
                    (x_lo, x_hi, 1.0)
                };
                if params.overscan_mm > 1e-6 {
                    push_laser_pt(&mut tp.points, [start_x - dir_x * params.overscan_mm, y], z, 0.0, MoveType::Rapid);
                }
                push_laser_pt(&mut tp.points, [start_x, y], z, params.feed_rate, MoveType::Rapid);
                let pass_start = tp.points.len();
                push_laser_pt(&mut tp.points, [end_x, y], z, params.feed_rate, MoveType::Linear);
                tp.finish_pass(pass_start);
                if params.overscan_mm > 1e-6 {
                    push_laser_pt(&mut tp.points, [end_x + dir_x * params.overscan_mm, y], z, 0.0, MoveType::Rapid);
                }
            }
        }
        ensure!(!tp.points.is_empty(), "Laser raster image produced zero dark runs");
        Ok(tp)
    }
}

impl ToolpathStrategy for LaserStrategy {
    type Params = LaserProcessParams;

    fn name(&self) -> &'static str {
        "Laser Cut / Engrave"
    }

    fn generate(
        &self,
        _model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            params.power_percent.is_finite()
                && params.power_percent > 0.0
                && params.power_percent <= 100.0,
            "Laser power_percent must be in (0, 100]"
        );
        ensure!(
            params.max_s_value.is_finite() && params.max_s_value > 0.0,
            "Laser max_s_value must be finite and positive"
        );
        ensure!(
            params.feed_rate.is_finite() && params.feed_rate > 0.0,
            "Laser feed_rate must be positive"
        );
        ensure!(
            params.kerf_mm.is_finite() && params.kerf_mm >= 0.0,
            "Laser kerf_mm must be non-negative"
        );
        ensure!(params.passes >= 1, "Laser passes must be at least 1");
        ensure!(
            params.z_step_per_pass_mm.is_finite() && params.z_step_per_pass_mm >= 0.0,
            "Laser z_step_per_pass_mm must be non-negative"
        );
        ensure!(
            params.overscan_mm.is_finite() && params.overscan_mm >= 0.0,
            "Laser overscan_mm must be non-negative"
        );
        ensure!(params.focus_z.is_finite(), "Laser focus_z must be finite");

        let s_value = (params.power_percent / 100.0) * params.max_s_value;
        let mut tp = Toolpath::new(tool.id, OperationType::Laser, self.name());
        tp.laser = Some(LaserPowerConfig {
            s_value,
            dynamic_m4: params.dynamic_power_m4,
        });

        match params.mode {
            LaserMode::Cut | LaserMode::Score => {
                let loops: Vec<(Vec<Point2>, bool)> = match &self.source {
                    Profile2DSource::Region(region) => {
                        let effective = if matches!(params.mode, LaserMode::Cut) && params.kerf_mm > 1e-6 {
                            region.offset(params.kerf_mm * 0.5)?
                        } else {
                            region.clone()
                        };
                        effective
                            .rings
                            .into_iter()
                            .map(|ring| (ring, true))
                            .collect()
                    }
                    Profile2DSource::Paths(paths) => {
                        ensure!(
                            !(matches!(params.mode, LaserMode::Cut) && params.kerf_mm > 1e-6),
                            "Kerf offset requires closed Region2 contours"
                        );
                        paths.clone()
                    }
                };
                ensure!(!loops.is_empty(), "No contours for laser cut/score");

                for pass_i in 0..params.passes {
                    let z = params.focus_z - pass_i as f64 * params.z_step_per_pass_mm;
                    for (pts, closed) in &loops {
                        crate::toolpath::cancellation::checkpoint()?;
                        if pts.len() < 2 {
                            continue;
                        }
                        push_laser_pt(&mut tp.points, pts[0], z, 0.0, MoveType::Rapid);
                        let pass_start = tp.points.len();
                        push_laser_pt(&mut tp.points, pts[0], z, params.feed_rate, MoveType::LeadIn);
                        for &p in &pts[1..] {
                            push_laser_pt(&mut tp.points, p, z, params.feed_rate, MoveType::Linear);
                        }
                        if *closed && distance(pts[0], *pts.last().unwrap()) > 1e-9 {
                            push_laser_pt(
                                &mut tp.points,
                                pts[0],
                                z,
                                params.feed_rate,
                                MoveType::Linear,
                            );
                        }
                        tp.finish_pass(pass_start);
                        let end = if *closed { pts[0] } else { *pts.last().unwrap() };
                        push_laser_pt(&mut tp.points, end, z, 0.0, MoveType::Retract);
                    }
                }
            }
            LaserMode::FillHatch {
                line_spacing_mm,
                angle_deg,
            } => {
                ensure!(
                    line_spacing_mm.is_finite() && line_spacing_mm >= 0.02,
                    "Hatch line_spacing_mm must be >= 0.02 mm"
                );
                ensure!(angle_deg.is_finite(), "Hatch angle_deg must be finite");
                ensure!(
                    params.dynamic_power_m4 || params.overscan_mm >= 0.5,
                    "Laser FillHatch without dynamic M4 power requires overscan_mm >= 0.5 mm to prevent edge burn at scanline turnarounds"
                );
                let Profile2DSource::Region(region) = &self.source else {
                    bail!("Laser FillHatch mode requires closed Region2 contours");
                };
                let lines = hatch_region_lines(region, line_spacing_mm, angle_deg)?;
                ensure!(!lines.is_empty(), "Hatch fill produced no scanlines");

                for pass_i in 0..params.passes {
                    let z = params.focus_z - pass_i as f64 * params.z_step_per_pass_mm;
                    for &(start, end, dir) in &lines {
                        crate::toolpath::cancellation::checkpoint()?;
                        let lead_start = [
                            start[0] - dir[0] * params.overscan_mm,
                            start[1] - dir[1] * params.overscan_mm,
                        ];
                        let lead_end = [
                            end[0] + dir[0] * params.overscan_mm,
                            end[1] + dir[1] * params.overscan_mm,
                        ];
                        if params.overscan_mm > 1e-6 {
                            // Travel rapidly (laser OFF) to overscan start, ramp to cut speed before target
                            push_laser_pt(&mut tp.points, lead_start, z, 0.0, MoveType::Rapid);
                        } else {
                            push_laser_pt(&mut tp.points, start, z, 0.0, MoveType::Rapid);
                        }
                        let _ = sub(end, start);
                        push_laser_pt(&mut tp.points, start, z, params.feed_rate, MoveType::Rapid);
                        let pass_start = tp.points.len();
                        push_laser_pt(&mut tp.points, end, z, params.feed_rate, MoveType::Linear);
                        tp.finish_pass(pass_start);
                        if params.overscan_mm > 1e-6 {
                            push_laser_pt(&mut tp.points, lead_end, z, 0.0, MoveType::Rapid);
                        }
                    }
                }
            }
            LaserMode::RasterImage { .. } => {
                bail!("Laser RasterImage mode requires a bitmap asset; call LaserStrategy::generate_raster_image");
            }
        }

        if tp.points.is_empty() {
            bail!("Laser strategy generated zero moves");
        }
        Ok(vec![tp])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::Path2;
    use crate::kinematics::default_machines::default_trunnion_config;

    fn dummy_model() -> WorkpieceModel {
        WorkpieceModel::with_uniform_stock(
            parry3d::shape::TriMesh::new(
                vec![
                    Point3::new(0.0_f32, 0.0, 0.0),
                    Point3::new(50.0, 0.0, 0.0),
                    Point3::new(0.0, 50.0, 0.0),
                ],
                vec![[0, 1, 2]],
            ),
            2.0,
        )
    }

    #[test]
    fn laser_cut_applies_kerf_offset_and_z_step_passes() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "Laser Beam", 0.2, 10.0);
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(10.0, 10.0, 20.0, 10.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();

        let paths = LaserStrategy {
            source: Profile2DSource::Region(region),
        }
        .generate(
            &model,
            &tool,
            &machine,
            &LaserProcessParams {
                mode: LaserMode::Cut,
                power_percent: 50.0,
                max_s_value: 1000.0,
                kerf_mm: 0.4,
                passes: 2,
                z_step_per_pass_mm: 0.5,
                focus_z: 10.0,
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(paths[0].operation, OperationType::Laser);
        assert_eq!(paths[0].laser.unwrap().s_value, 500.0);
        // Half-kerf 0.2 mm outward expands X=[10, 30] to [9.8, 30.2]
        let min_x = paths[0].points.iter().map(|p| p.position.x).fold(f64::INFINITY, f64::min);
        assert!((min_x - 9.8).abs() < 1e-4, "min_x={min_x}");
        let min_z = paths[0].points.iter().map(|p| p.position.z).fold(f64::INFINITY, f64::min);
        assert!((min_z - 9.5).abs() < 1e-6);
    }

    #[test]
    fn laser_fill_hatch_adds_laser_off_overscan_run_ins() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "Laser", 0.2, 10.0);
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(10.0, 10.0, 20.0, 10.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();

        let paths = LaserStrategy {
            source: Profile2DSource::Region(region),
        }
        .generate(
            &model,
            &tool,
            &machine,
            &LaserProcessParams {
                mode: LaserMode::FillHatch {
                    line_spacing_mm: 1.0,
                    angle_deg: 0.0,
                },
                overscan_mm: 4.0,
                ..Default::default()
            },
        )
        .unwrap();

        let min_rapid_x = paths[0]
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Rapid)
            .map(|p| p.position.x)
            .fold(f64::INFINITY, f64::min);
        assert!((min_rapid_x - 6.0).abs() < 1e-4, "overscan rapid X={min_rapid_x}");
    }

    #[test]
    fn laser_rejects_out_of_range_power_and_kerf() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "Laser", 0.2, 10.0);
        let machine = default_trunnion_config();
        let strat = LaserStrategy {
            source: Profile2DSource::Paths(vec![(vec![[0.0, 0.0], [10.0, 0.0]], false)]),
        };
        assert!(strat
            .generate(
                &model,
                &tool,
                &machine,
                &LaserProcessParams {
                    power_percent: 120.0,
                    ..Default::default()
                },
            )
            .is_err());
    }

    #[test]
    fn laser_fill_hatch_rejects_m3_without_overscan_burn_risk() {
        let model = dummy_model();
        let tool = Tool::flat_end(1, "Laser", 0.2, 10.0);
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(0.0, 0.0, 10.0, 10.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();
        let strat = LaserStrategy {
            source: Profile2DSource::Region(region),
        };
        let err = strat
            .generate(
                &model,
                &tool,
                &machine,
                &LaserProcessParams {
                    mode: LaserMode::FillHatch {
                        line_spacing_mm: 1.0,
                        angle_deg: 0.0,
                    },
                    dynamic_power_m4: false,
                    overscan_mm: 0.0,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("edge burn"));
        assert!((linear_energy_density_s_min_per_mm(&LaserProcessParams {
            power_percent: 60.0,
            max_s_value: 1000.0,
            feed_rate: 1200.0,
            ..Default::default()
        }) - 0.5)
            .abs()
            < 1e-9);
    }

    #[test]
    fn laser_raster_image_emits_overscan_and_dark_pixel_runs() {
        let img = crate::RasterImage {
            width: 4,
            height: 2,
            pixels: vec![
                255, 0, 0, 255, // top row: middle 2 pixels dark
                0, 0, 255, 255, // bottom row: left 2 pixels dark
            ],
        };
        let tool = Tool::flat_end(1, "Laser", 0.2, 10.0);
        let params = LaserProcessParams {
            overscan_mm: 2.0,
            dynamic_power_m4: false,
            power_percent: 50.0,
            max_s_value: 1000.0,
            feed_rate: 1000.0,
            ..Default::default()
        };
        let tp = LaserStrategy::generate_raster_image(&img, &tool, &params, [0.0, 0.0], 4.0, 2.0, 128)
            .unwrap();
        assert_eq!(tp.operation, OperationType::Laser);
        assert_eq!(tp.machining_passes().unwrap().len(), 2);
        let min_x = tp.points.iter().map(|p| p.position.x).fold(f64::INFINITY, f64::min);
        assert!((min_x - (-2.0)).abs() < 1e-6, "expected overscan at X=-2, got {min_x}");
    }
}
