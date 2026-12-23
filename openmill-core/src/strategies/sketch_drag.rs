//! Spring-loaded Diamond Drag engraving and Sobel/Crosshatch Sketch Carving (Etap E10).

use super::{RasterImage, ToolpathStrategy};
use crate::{
    Coolant, MachineConfig, MoveType, OperationType, Tool, ToolShape, Toolpath, ToolpathPoint,
    ToolpathProcess, WorkpieceModel,
};
use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

/// Parameters for [`DiamondDragEngrave`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DiamondDragParams {
    pub vector_ids: Vec<String>,
    /// Nominal workpiece surface Z height [mm].
    pub surface_z: f64,
    /// Target spring preload compression below `surface_z` [mm].
    pub spring_compression_mm: f64,
    /// Optional sharp-corner lift angle [degrees] (when `Some(a)`, lifts if turn exceeds `a`).
    pub corner_lift_angle_deg: Option<f64>,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
}

impl Default for DiamondDragParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            surface_z: 0.0,
            spring_compression_mm: 0.8,
            corner_lift_angle_deg: None,
            safe_z: 5.0,
            feed_rate: 1200.0,
            plunge_rate: 400.0,
        }
    }
}

/// Spring-loaded diamond-tip scribing along 2D paths with **spindle stopped** (`S0`).
pub struct DiamondDragEngrave {
    pub paths: Vec<(Vec<[f64; 2]>, bool)>,
}

impl ToolpathStrategy for DiamondDragEngrave {
    type Params = DiamondDragParams;

    fn name(&self) -> &str {
        "Diamond Drag"
    }

    fn generate(
        &self,
        _model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            !self.paths.is_empty(),
            "Diamond Drag requires at least one selected 2D vector path"
        );
        let max_preload = match tool.shape {
            ToolShape::DiamondDrag {
                spring_preload_mm, ..
            } => spring_preload_mm.max(0.05),
            _ => anyhow::bail!("Diamond Drag requires a ToolShape::DiamondDrag cutter"),
        };
        ensure!(
            params.surface_z.is_finite()
                && params.spring_compression_mm.is_finite()
                && params.spring_compression_mm > 0.0
                && params.safe_z.is_finite()
                && params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Invalid diamond drag parameters"
        );

        let cut_z = params.surface_z - params.spring_compression_mm.min(max_preload);
        let safe_z = params.safe_z.max(params.surface_z + 1.0);
        let mut tp = Toolpath::new(tool.id, OperationType::Contour, "Diamond Drag");
        tp.process = Some(ToolpathProcess {
            spindle_speed: 0.0,
            coolant: Coolant::None,
        });

        for (raw_pts, closed) in &self.paths {
            crate::toolpath::cancellation::checkpoint()?;
            if raw_pts.len() < 2 {
                continue;
            }
            let mut pts = raw_pts.clone();
            if *closed && pts.first() != pts.last() {
                pts.push(pts[0]);
            }

            tp.points
                .push(ToolpathPoint::rapid(Point3::new(pts[0][0], pts[0][1], safe_z)));
            let mut pass_start = tp.points.len();
            tp.points.push(ToolpathPoint {
                position: Point3::new(pts[0][0], pts[0][1], cut_z),
                orientation: Vector3::z_axis(),
                feed_rate: params.plunge_rate,
                move_type: MoveType::LeadIn,
            });

            for idx in 1..pts.len() {
                if idx % 256 == 0 {
                    crate::toolpath::cancellation::checkpoint()?;
                }
                let p = pts[idx];
                tp.points.push(ToolpathPoint {
                    position: Point3::new(p[0], p[1], cut_z),
                    orientation: Vector3::z_axis(),
                    feed_rate: params.feed_rate,
                    move_type: MoveType::Linear,
                });

                if let Some(lift_deg) = params.corner_lift_angle_deg {
                    if idx + 1 < pts.len() {
                        let a = pts[idx - 1];
                        let b = p;
                        let c = pts[idx + 1];
                        let v1 = [b[0] - a[0], b[1] - a[1]];
                        let v2 = [c[0] - b[0], c[1] - b[1]];
                        let n1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
                        let n2 = (v2[0] * v2[0] + v2[1] * v2[1]).sqrt();
                        if n1 > 1e-6 && n2 > 1e-6 {
                            let dot = ((v1[0] * v2[0] + v1[1] * v2[1]) / (n1 * n2)).clamp(-1.0, 1.0);
                            let turn_deg = dot.acos().to_degrees();
                            if turn_deg > lift_deg {
                                tp.finish_pass(pass_start);
                                tp.points.push(ToolpathPoint::retract(Point3::new(b[0], b[1], safe_z)));
                                pass_start = tp.points.len();
                                tp.points.push(ToolpathPoint {
                                    position: Point3::new(b[0], b[1], cut_z),
                                    orientation: Vector3::z_axis(),
                                    feed_rate: params.plunge_rate,
                                    move_type: MoveType::LeadIn,
                                });
                            }
                        }
                    }
                }
            }

            tp.finish_pass(pass_start);
            let last = *pts.last().unwrap();
            tp.points
                .push(ToolpathPoint::retract(Point3::new(last[0], last[1], safe_z)));
        }

        ensure!(!tp.points.is_empty(), "Diamond Drag produced no moves");
        Ok(vec![tp])
    }
}

/// Parameters for [`SketchCarve`] (Sobel contour edges + tonal crosshatch shading).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SketchCarveParams {
    pub image_asset_id: Option<String>,
    #[serde(skip)]
    pub image: Option<RasterImage>,
    pub origin: [f64; 2],
    pub width_mm: f64,
    /// Optional explicit height; defaults to preserving image aspect ratio.
    pub height_mm: Option<f64>,
    pub surface_z: f64,
    /// Normalized Sobel gradient magnitude threshold `0.05..=0.95`.
    pub edge_threshold: f64,
    /// Cut depth for traced ink/sketch edges [mm].
    pub edge_depth_mm: f64,
    /// Spacing between primary and secondary hatch lines [mm].
    pub hatch_spacing_mm: f64,
    /// Cut depth for tonal cross-hatching [mm].
    pub hatch_depth_mm: f64,
    /// Emit a perpendicular secondary hatch in darker regions.
    pub crosshatch: bool,
    pub crosshatch_angle_deg: f64,
    /// Luminance `0..1` below which hatching activates (`0.55` default).
    pub darkness_threshold: f64,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
}

impl Default for SketchCarveParams {
    fn default() -> Self {
        Self {
            image_asset_id: None,
            image: None,
            origin: [0.0, 0.0],
            width_mm: 100.0,
            height_mm: None,
            surface_z: 0.0,
            edge_threshold: 0.22,
            edge_depth_mm: 0.6,
            hatch_spacing_mm: 2.0,
            hatch_depth_mm: 0.35,
            crosshatch: true,
            crosshatch_angle_deg: 45.0,
            darkness_threshold: 0.55,
            safe_z: 5.0,
            feed_rate: 1000.0,
            plunge_rate: 300.0,
        }
    }
}

/// Sketch-style carving: traces Sobel edge ridges + tonal crosshatch strokes from a raster image.
#[derive(Debug, Default)]
pub struct SketchCarve {
    pub image: Option<RasterImage>,
}

impl ToolpathStrategy for SketchCarve {
    type Params = SketchCarveParams;

    fn name(&self) -> &str {
        "Sketch Carve"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        let image = params
            .image
            .as_ref()
            .or(self.image.as_ref())
            .ok_or_else(|| anyhow::anyhow!("Sketch Carve requires a loaded raster image"))?;
        image.validate()?;
        ensure!(
            !matches!(tool.shape, ToolShape::Drill { .. } | ToolShape::ThreadMill { .. }),
            "Sketch Carve does not support drill or thread mill tools"
        );
        ensure!(
            params.width_mm.is_finite()
                && params.origin.iter().all(|v| v.is_finite())
                && [params.surface_z, params.safe_z, params.crosshatch_angle_deg,
                    params.edge_depth_mm, params.hatch_depth_mm, params.feed_rate, params.plunge_rate]
                    .iter().all(|v| v.is_finite())
                && (0.0..=1.0).contains(&params.darkness_threshold)
                && (0.05..=0.95).contains(&params.edge_threshold)
                && params.width_mm > 1.0
                && params.hatch_spacing_mm.is_finite()
                && params.hatch_spacing_mm >= 0.15
                && params.edge_depth_mm > 0.0
                && params.hatch_depth_mm > 0.0
                && params.feed_rate > 0.0
                && params.plunge_rate > 0.0,
            "Invalid Sketch Carve parameters"
        );
        let limit = if matches!(tool.shape, ToolShape::ChamferMill { .. }) {
            crate::geometry2d::medial::VBit::from_tool(tool)?.depth_limit()
        } else { tool.shape.flute_length() };
        ensure!(params.edge_depth_mm.max(params.hatch_depth_mm) <= limit,
            super::projected_vcarve::BitmapError::Depth { limit });

        let w = image.width;
        let h = image.height;
        let physical_w = params.width_mm;
        let physical_h = params
            .height_mm
            .unwrap_or_else(|| physical_w * (h as f64 / w as f64));
        ensure!(physical_h > 0.5 && physical_h.is_finite(), "Invalid physical height");
        let span = physical_w.hypot(physical_h) * 1.04;
        let sample_step = (params.hatch_spacing_mm * 0.4).clamp(0.25, 1.5);
        let families = if params.crosshatch { 2. } else { 1. };
        ensure!(families * (2.*(span / params.hatch_spacing_mm).ceil()+1.)
            * (2.*(span / sample_step).ceil()+1.) <= 16_000_000.,
            "Sketch Carve exceeds the sampling limit. Increase hatch spacing.");

        let px_to_mm = |px: f64, py: f64| -> [f64; 2] {
            let x = params.origin[0] + (px / (w.saturating_sub(1).max(1) as f64)) * physical_w;
            let y = params.origin[1]
                + (1.0 - py / (h.saturating_sub(1).max(1) as f64)) * physical_h;
            [x, y]
        };

        let lum = |ix: usize, iy: usize| -> f64 {
            f64::from(image.pixels[iy * w + ix]) / 255.0
        };

        // 1. Compute Sobel gradient ridge mask & trace greedy 8-neighbor edge polylines.
        let mut edge_mask = vec![false; w * h];
        if w >= 3 && h >= 3 {
            for y in 1..h - 1 {
                crate::toolpath::cancellation::checkpoint()?;
                for x in 1..w - 1 {
                    let gx = -lum(x - 1, y - 1) - 2.0 * lum(x - 1, y) - lum(x - 1, y + 1)
                        + lum(x + 1, y - 1)
                        + 2.0 * lum(x + 1, y)
                        + lum(x + 1, y + 1);
                    let gy = -lum(x - 1, y - 1) - 2.0 * lum(x, y - 1) - lum(x + 1, y - 1)
                        + lum(x - 1, y + 1)
                        + 2.0 * lum(x, y + 1)
                        + lum(x + 1, y + 1);
                    let mag = (gx * gx + gy * gy).sqrt() / 4.0;
                    if mag >= params.edge_threshold {
                        edge_mask[y * w + x] = true;
                    }
                }
            }
        }

        let mut visited = vec![false; w * h];
        let mut edge_chains: Vec<Vec<[f64; 2]>> = Vec::new();
        let neighbors: [(isize, isize); 8] = [
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
        ];
        for sy in 1..h.saturating_sub(1) {
            crate::toolpath::cancellation::checkpoint()?;
            for sx in 1..w.saturating_sub(1) {
                let s_idx = sy * w + sx;
                if !edge_mask[s_idx] || visited[s_idx] {
                    continue;
                }
                let mut chain = vec![px_to_mm(sx as f64, sy as f64)];
                visited[s_idx] = true;
                let (mut cx, mut cy) = (sx, sy);
                loop {
                    let mut next = None;
                    for (dx, dy) in neighbors {
                        let nx = cx as isize + dx;
                        let ny = cy as isize + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                            let ni = ny as usize * w + nx as usize;
                            if edge_mask[ni] && !visited[ni] {
                                next = Some((nx as usize, ny as usize, ni));
                                break;
                            }
                        }
                    }
                    let Some((nx, ny, ni)) = next else {
                        break;
                    };
                    visited[ni] = true;
                    cx = nx;
                    cy = ny;
                    chain.push(px_to_mm(cx as f64, cy as f64));
                }
                if chain.len() >= 2 {
                    edge_chains.push(chain);
                }
            }
        }

        // 2. Sample rotated tonal hatch passes.
        let mut hatch_segments: Vec<Vec<[f64; 2]>> = Vec::new();
        let sample_lum_mm = |p: [f64; 2]| -> Option<f64> {
            let u = (p[0] - params.origin[0]) / physical_w;
            let v = 1.0 - (p[1] - params.origin[1]) / physical_h;
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                return None;
            }
            let fx = (u * (w.saturating_sub(1)) as f64).clamp(0.0, (w - 1) as f64);
            let fy = (v * (h.saturating_sub(1)) as f64).clamp(0.0, (h - 1) as f64);
            let ix = fx.round() as usize;
            let iy = fy.round() as usize;
            Some(lum(ix.min(w - 1), iy.min(h - 1)))
        };

        let mut trace_hatch_family = |angle_deg: f64, threshold: f64| -> Result<()> {
            let (s, c) = angle_deg.to_radians().sin_cos();
            let dir = [c, s];
            let perp = [-s, c];
            let cx = params.origin[0] + physical_w * 0.5;
            let cy = params.origin[1] + physical_h * 0.5;
            let diag = (physical_w * physical_w + physical_h * physical_h).sqrt() * 0.52;
            let n_lines = ((2.0 * diag) / params.hatch_spacing_mm).ceil() as isize;
            let n_steps = ((2.0 * diag) / sample_step).ceil() as isize;

            for li in -n_lines..=n_lines {
                crate::toolpath::cancellation::checkpoint()?;
                let offset = li as f64 * params.hatch_spacing_mm;
                let base_x = cx + perp[0] * offset;
                let base_y = cy + perp[1] * offset;
                let mut run: Vec<[f64; 2]> = Vec::new();
                for si in -n_steps..=n_steps {
                    let t = si as f64 * sample_step;
                    let p = [base_x + dir[0] * t, base_y + dir[1] * t];
                    let dark = sample_lum_mm(p).is_some_and(|l| l < threshold);
                    if dark {
                        run.push(p);
                    } else if run.len() >= 2 {
                        hatch_segments.push(std::mem::take(&mut run));
                    } else {
                        run.clear();
                    }
                }
                if run.len() >= 2 {
                    hatch_segments.push(run);
                }
            }
            Ok(())
        };

        trace_hatch_family(params.crosshatch_angle_deg, params.darkness_threshold)?;
        if params.crosshatch {
            trace_hatch_family(
                params.crosshatch_angle_deg + 90.0,
                params.darkness_threshold * 0.6,
            )?;
        }

        ensure!(
            !edge_chains.is_empty() || !hatch_segments.is_empty(),
            super::projected_vcarve::BitmapError::EmptySketch
        );

        let safe_z = params.safe_z.max(params.surface_z + 1.0)
            .max(f64::from(model.stock_aabb().maxs.z) + 1.);
        ensure!(edge_chains.iter().chain(&hatch_segments).map(|p| p.len()+2).sum::<usize>() <= 2_000_000,
            "Sketch Carve exceeds the point limit. Reduce image size or increase hatch spacing.");
        let mut tp = Toolpath::new(tool.id, OperationType::Contour, "Sketch Carve");
        if matches!(tool.shape, ToolShape::DiamondDrag { .. }) {
            tp.process = Some(ToolpathProcess {
                spindle_speed: 0.0,
                coolant: Coolant::None,
            });
        }

        let append_strokes = |tp: &mut Toolpath, strokes: &[Vec<[f64; 2]>], z: f64| {
            for poly in strokes {
                if poly.len() < 2 {
                    continue;
                }
                let start = tp.points.len();
                tp.points
                    .push(ToolpathPoint::rapid(Point3::new(poly[0][0], poly[0][1], safe_z)));
                tp.points.push(ToolpathPoint {
                    position: Point3::new(poly[0][0], poly[0][1], z),
                    orientation: Vector3::z_axis(),
                    feed_rate: params.plunge_rate,
                    move_type: MoveType::LeadIn,
                });
                for p in &poly[1..] {
                    tp.points.push(ToolpathPoint {
                        position: Point3::new(p[0], p[1], z),
                        orientation: Vector3::z_axis(),
                        feed_rate: params.feed_rate,
                        move_type: MoveType::Linear,
                    });
                }
                tp.finish_pass(start + 1);
                let last = *poly.last().unwrap();
                tp.points
                    .push(ToolpathPoint::retract(Point3::new(last[0], last[1], safe_z)));
            }
        };

        append_strokes(&mut tp, &hatch_segments, params.surface_z - params.hatch_depth_mm);
        append_strokes(&mut tp, &edge_chains, params.surface_z - params.edge_depth_mm);

        Ok(vec![tp])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_model_and_machine() -> (WorkpieceModel, MachineConfig) {
        let model = WorkpieceModel::with_uniform_stock(
            parry3d::shape::TriMesh::new(
                vec![
                    nalgebra::Point3::new(0.0_f32, 0.0, 0.0),
                    nalgebra::Point3::new(120.0, 0.0, 0.0),
                    nalgebra::Point3::new(0.0, 120.0, 0.0),
                ],
                vec![[0, 1, 2]],
            ),
            2.0,
        );
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        (model, machine)
    }

    #[test]
    fn diamond_drag_enforces_zero_spindle_and_diamond_tool() {
        let (model, machine) = test_model_and_machine();
        let drag_tool = Tool::diamond_drag(7, "120° Diamond Drag", 120.0, 0.1, 1.2);
        let flat_tool = Tool::flat_end(1, "6mm Flat", 6.0, 18.0);
        let strat = DiamondDragEngrave {
            paths: vec![(vec![[10.0, 10.0], [50.0, 10.0], [50.0, 40.0]], false)],
        };
        let params = DiamondDragParams {
            spring_compression_mm: 0.75,
            corner_lift_angle_deg: Some(45.0),
            ..Default::default()
        };

        assert!(strat.generate(&model, &flat_tool, &machine, &params).is_err());

        let tps = strat
            .generate(&model, &drag_tool, &machine, &params)
            .expect("diamond drag succeeds");
        assert_eq!(tps.len(), 1);
        assert_eq!(tps[0].process.unwrap().spindle_speed, 0.0);
        assert!(tps[0]
            .points
            .iter()
            .any(|p| p.move_type == MoveType::Linear && (p.position.z + 0.75).abs() < 1e-6));
        // Sharp 90° corner should trigger a Retract + LeadIn lift sequence
        assert!(tps[0].points.iter().filter(|p| p.move_type == MoveType::Retract).count() >= 2);
    }

    #[test]
    fn sketch_carve_extracts_sobel_edges_and_crosshatches_dark_regions() {
        let (model, machine) = test_model_and_machine();
        let mut pixels = vec![240u8; 32 * 32];
        // Paint a dark solid square in the center so edges + interior hatching trigger cleanly
        for y in 8..24 {
            for x in 8..24 {
                pixels[y * 32 + x] = 20;
            }
        }
        let img = RasterImage {
            width: 32,
            height: 32,
            pixels,
        };
        let tool = Tool::tapered_ball_nose(2, "TBN", 0.25, 5.0, 20.0);
        let strat = SketchCarve { image: Some(img) };
        let params = SketchCarveParams {
            width_mm: 80.0,
            edge_threshold: 0.2,
            hatch_spacing_mm: 2.0,
            edge_depth_mm: 0.8,
            hatch_depth_mm: 0.3,
            ..Default::default()
        };
        let tps = strat
            .generate(&model, &tool, &machine, &params)
            .expect("sketch carve");
        assert_eq!(tps.len(), 1);
        let has_hatch_z = tps[0]
            .points
            .iter()
            .any(|p| p.move_type == MoveType::Linear && (p.position.z + 0.3).abs() < 1e-6);
        let has_edge_z = tps[0]
            .points
            .iter()
            .any(|p| p.move_type == MoveType::Linear && (p.position.z + 0.8).abs() < 1e-6);
        assert!(has_hatch_z && has_edge_z);
    }

    #[test]
    fn form_tool_interpolates_custom_radius_profile() {
        let form = Tool::form_tool(
            9,
            "Roundover R5",
            vec![(0.0, 1.0), (5.0, 6.0), (10.0, 6.0)],
            10.0,
        );
        assert!((form.shape.diameter() - 12.0).abs() < 1e-6);
        assert!((form.shape.cutter_radius_at(0.0) - 1.0).abs() < 1e-6);
        assert!((form.shape.cutter_radius_at(2.5) - 3.5).abs() < 1e-6);
        assert!((form.shape.cutter_radius_at(8.0) - 6.0).abs() < 1e-6);
    }

    #[test]
    fn diamond_drag_records_passes_across_corner_lifts_and_honors_cancellation() {
        let (model, machine) = test_model_and_machine();
        let tool = Tool::diamond_drag(5, "Drag 120", 120.0, 0.1, 1.0);
        let strat = DiamondDragEngrave {
            paths: vec![(vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], false)],
        };
        let params = DiamondDragParams {
            corner_lift_angle_deg: Some(45.0),
            ..Default::default()
        };
        let tps = strat.generate(&model, &tool, &machine, &params).unwrap();
        let passes = tps[0].machining_passes().expect("passes recorded");
        assert_eq!(passes.len(), 2, "expected 2 passes separated by corner lift");

        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let cancelled = crate::toolpath::cancellation::with_cancel_flag(flag, || {
            strat.generate(&model, &tool, &machine, &params)
        });
        assert!(cancelled.is_err());
    }
}
