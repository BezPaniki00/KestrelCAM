//! Bitmap V-engraving using a conservative Euclidean distance field and raster
//! passes. Not an outline/medial-axis V-carve solver. Depth is measured in Z.
use super::ToolpathStrategy;
use crate::{
    MachineConfig, MoveType, OperationType, ProjectionParams, Tool, ToolShape, Toolpath,
    ToolpathPoint, WorkpieceModel,
};
use anyhow::{ensure, Context, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum BitmapError {
    #[error("3D projection requires a model. Select the planar bitmap raster instead.")]
    MissingModel,
    #[error("Set the bitmap surface to Z = 0 for engraving directly on the blank.")]
    Surface,
    #[error("The bitmap cut extends beyond the blank. Center the image or reduce its width.")]
    Outside,
    #[error("The toolpath goes below the bottom of the blank. Reduce depth or use thicker stock.")]
    Below,
    #[error("The requested depth exceeds the tool depth limit of {limit:.6} mm.")]
    Depth { limit: f64 },
    #[error("Photo V-Carve produced no cutting scanlines. Check the brightness and minimum depth.")]
    EmptyPhoto,
    #[error("Sketch Carve found no edges or shading. Adjust the edge and shadow thresholds.")]
    EmptySketch,
    #[error("Image has no engraving pixels at the chosen threshold.")]
    EmptyRaster,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterImage {
    pub width: usize,
    pub height: usize,
    /// Row-major luminance, top-left origin. White=255, black=0.
    pub pixels: Vec<u8>,
}
impl RasterImage {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.width > 0 && self.height > 0 && self.width <= 1024 && self.height <= 1024,
            "Image dimensions must be between 1 and 1024 pixels"
        );
        ensure!(
            self.pixels.len() == self.width * self.height,
            "Image pixel count does not match dimensions"
        );
        Ok(())
    }
    /// Import and embed a bounded grayscale image. Transparent areas are white.
    pub fn from_path(path: &std::path::Path) -> Result<Self> {
        Self::read_scaled(path, 512)
    }

    /// Vector tracing can use the full asset resolution without changing
    /// row counts or toolpaths in raster machining strategies.
    pub fn from_trace_path(path: &std::path::Path) -> Result<Self> {
        Self::read_scaled(path, 1024)
    }

    fn read_scaled(path: &std::path::Path, side: u32) -> Result<Self> {
        let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(256 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader
            .decode()
            .context("Decode artwork (PNG, JPEG or BMP)")?;
        ensure!(
            decoded.width() > 0 && decoded.height() > 0,
            "Image dimensions must be positive"
        );
        let rgba = if decoded.width() > side || decoded.height() > side {
            decoded.thumbnail(side, side).to_rgba8()
        } else {
            decoded.to_rgba8()
        };
        ensure!(
            rgba.width() > 0 && rgba.height() > 0,
            "Scaled image dimensions must be positive"
        );
        let pixels = rgba
            .pixels()
            .map(|p| {
                let gray = (299 * p[0] as u32 + 587 * p[1] as u32 + 114 * p[2] as u32 + 500) / 1000;
                ((gray * p[3] as u32 + 255 * (255 - p[3] as u32) + 127) / 255) as u8
            })
            .collect();
        Ok(Self {
            width: rgba.width() as usize,
            height: rgba.height() as usize,
            pixels,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectedVCarveParams {
    pub image: Option<RasterImage>,
    pub width_mm: f64,
    pub origin_x: f64,
    pub origin_y: f64,
    pub rotation_deg: f64,
    pub threshold: u8,
    pub invert: bool,
    pub row_step: usize,
    pub max_depth: f64,
    pub step_down: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    /// Clearance added above max(stock top, model top, reference plane).
    pub clearance_mm: f64,
    pub project_on_model: bool,
    pub reference_z: f64,
    pub sample_step_mm: f64,
    pub max_slope_deg: f64,
}
impl Default for ProjectedVCarveParams {
    fn default() -> Self {
        Self {
            image: None,
            width_mm: 20.,
            origin_x: 0.,
            origin_y: 0.,
            rotation_deg: 0.,
            threshold: 128,
            invert: false,
            row_step: 1,
            max_depth: 1.,
            step_down: 0.5,
            feed_rate: 400.,
            plunge_rate: 100.,
            clearance_mm: 5.,
            project_on_model: true,
            reference_z: 0.,
            sample_step_mm: 0.25,
            max_slope_deg: 60.,
        }
    }
}

pub struct ProjectedVCarve;
impl ToolpathStrategy for ProjectedVCarve {
    type Params = ProjectedVCarveParams;
    fn name(&self) -> &str {
        "Projected V-Carve"
    }
    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        p: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        let image = p
            .image
            .as_ref()
            .context("Import an engraving image first")?;
        image.validate()?;
        for (name, value) in [
            ("image width", p.width_mm),
            ("depth", p.max_depth),
            ("step down", p.step_down),
            ("feed", p.feed_rate),
            ("plunge feed", p.plunge_rate),
            ("clearance", p.clearance_mm),
            ("sample step", p.sample_step_mm),
        ] {
            ensure!(
                value.is_finite() && value > 0.,
                "V-Carve {name} must be finite and positive"
            );
        }
        ensure!(
            [
                p.origin_x,
                p.origin_y,
                p.rotation_deg,
                p.reference_z,
                p.max_slope_deg
            ]
            .iter()
            .all(|v| v.is_finite()),
            "V-Carve placement and slope must be finite"
        );
        ensure!(
            p.row_step > 0 && p.row_step <= image.height,
            "Row step must be between 1 and image height"
        );
        ensure!(
            p.sample_step_mm >= 0.001 && (0.0..89.0).contains(&p.max_slope_deg),
            "Invalid projection sampling or slope limit"
        );
        ensure!(
            (p.max_depth / p.step_down).ceil() <= 1000.,
            "Too many depth passes (maximum 1000)"
        );
        let (tip, diameter, angle, flute) = match tool.shape {
            ToolShape::ChamferMill {
                tip_diameter,
                diameter,
                taper_angle,
                flute_length,
            } => (tip_diameter, diameter, taper_angle, flute_length),
            _ => anyhow::bail!(
                "V-Carve requires a Chamfer / Engraving tool with an included tip angle"
            ),
        };
        ensure!(
            [tip, diameter, angle, flute].iter().all(|v| v.is_finite())
                && tip >= 0.
                && diameter > tip
                && flute > 0.
                && (1.0..179.0).contains(&angle),
            "Invalid V-tool geometry"
        );
        let tangent = (angle.to_radians() * 0.5).tan();
        let tool_depth = ((diameter - tip) * 0.5 / tangent).min(flute);
        ensure!(
            p.max_depth <= tool_depth,
            BitmapError::Depth { limit: tool_depth }
        );
        let pitch = p.width_mm / image.width as f64;
        let black: Vec<bool> = image
            .pixels
            .iter()
            .map(|v| {
                if p.invert {
                    *v > p.threshold
                } else {
                    *v <= p.threshold
                }
            })
            .collect();
        ensure!(
            black.iter().any(|v| *v),
            BitmapError::EmptyRaster
        );
        let distances = distance_field(&black, image.width, image.height);
        let safe_z = (model.stock_aabb().maxs.z as f64)
            .max(model.aabb.maxs.z as f64)
            .max(p.reference_z)
            + p.clearance_mm;
        let projector = if p.project_on_model {
            Some(crate::toolpath::projection::SurfaceProjector::new(model)?)
        } else {
            None
        };

        let mut paths = Vec::new();
        let mut total_points = 0usize;
        let mut projected_points = 0usize;
        let (sin, cos) = p.rotation_deg.to_radians().sin_cos();
        for row in (0..image.height).step_by(p.row_step) {
            crate::toolpath::cancellation::checkpoint()?;
            let mut column = 0;
            while column < image.width {
                if !black[row * image.width + column] {
                    column += 1;
                    continue;
                }
                let start = column;
                while column < image.width && black[row * image.width + column] {
                    column += 1;
                }
                let mut samples = Vec::new();
                for x in start..column {
                    // Subtract the white pixel's half diagonal: the resulting
                    // circle is conservatively inside the thresholded mask.
                    let radius = (distances[row * image.width + x].sqrt()
                        - std::f64::consts::FRAC_1_SQRT_2)
                        .max(0.)
                        * pitch;
                    ensure!(radius > tip*0.5, "Image detail is narrower than the tool tip; use a sharper V-bit or enlarge artwork");
                    let depth = ((radius - tip * 0.5) / tangent).min(p.max_depth);
                    let px = (x as f64 + 0.5) * pitch;
                    let py = (image.height as f64 - row as f64 - 0.5) * pitch;
                    samples.push((
                        p.origin_x + cos * px - sin * py,
                        p.origin_y + sin * px + cos * py,
                        depth,
                    ));
                }
                if (row / p.row_step) % 2 == 1 {
                    samples.reverse();
                }
                let depth = samples.iter().map(|s| s.2).fold(0_f64, f64::max);
                let passes = (depth / p.step_down).ceil() as usize;
                for pass in 1..=passes {
                    total_points += samples.len() + 2;
                    ensure!(
                        total_points <= 2_000_000,
                        "V-Carve exceeds point limit; reduce image size or depth passes"
                    );
                    let mut path = Toolpath::new(
                        tool.id,
                        OperationType::Finishing,
                        format!("V-Carve row {} pass {}", row + 1, pass),
                    );
                    let first = samples[0];
                    path.points
                        .push(ToolpathPoint::rapid(Point3::new(first.0, first.1, safe_z)));
                    for (i, (x, y, d)) in samples.iter().enumerate() {
                        path.points.push(ToolpathPoint {
                            position: Point3::new(
                                *x,
                                *y,
                                p.reference_z - d.min(pass as f64 * p.step_down),
                            ),
                            orientation: Vector3::z_axis(),
                            feed_rate: if i == 0 { p.plunge_rate } else { p.feed_rate },
                            move_type: if i == 0 {
                                MoveType::LeadIn
                            } else {
                                MoveType::Linear
                            },
                        });
                    }
                    let last = path.points.last().unwrap().position;
                    path.points
                        .push(ToolpathPoint::retract(Point3::new(last.x, last.y, safe_z)));
                    if p.project_on_model {
                        path = projector.as_ref().unwrap().project_path(
                            &path,
                            &ProjectionParams {
                                reference_z: p.reference_z,
                                safe_z,
                                max_segment_mm: p.sample_step_mm,
                                max_slope_deg: p.max_slope_deg,
                            },
                        )?;
                    }
                    path.finish_pass(1);
                    projected_points += path.points.len();
                    ensure!(
                        projected_points <= 2_000_000,
                        "Projected V-Carve exceeds point limit; increase sampling step"
                    );
                    paths.push(path);
                }
            }
        }
        ensure!(
            !paths.is_empty(),
            "Selected raster rows contain no engraving pixels; reduce row step"
        );
        ensure!(
            paths.iter().map(|p| p.points.len()).sum::<usize>() <= 2_000_000,
            "Projected V-Carve exceeds point limit"
        );
        Ok(paths)
    }
}

/// Exact squared distance to white pixel centres, including a white border.
fn distance_field(black: &[bool], width: usize, height: usize) -> Vec<f64> {
    let w = width + 2;
    let h = height + 2;
    let mut field = vec![0.; w * h];
    for y in 0..height {
        for x in 0..width {
            if black[y * width + x] {
                field[(y + 1) * w + x + 1] = 1e12;
            }
        }
    }
    for y in 0..h {
        let line = edt(&field[y * w..(y + 1) * w]);
        field[y * w..(y + 1) * w].copy_from_slice(&line);
    }
    for x in 0..w {
        let line: Vec<f64> = (0..h).map(|y| field[y * w + x]).collect();
        let line = edt(&line);
        for y in 0..h {
            field[y * w + x] = line[y];
        }
    }
    (0..height)
        .flat_map(|y| field[(y + 1) * w + 1..(y + 1) * w + width + 1].to_vec())
        .collect()
}
// Lower envelope of parabolas; O(n), finite sentinel avoids infinity - infinity.
fn edt(f: &[f64]) -> Vec<f64> {
    let n = f.len();
    let mut v = vec![0usize; n];
    let mut z = vec![0.; n + 1];
    let mut k = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let mut s = ((f[q] + (q * q) as f64) - (f[v[k]] + (v[k] * v[k]) as f64))
            / (2. * (q as f64 - v[k] as f64));
        while s <= z[k] {
            k -= 1;
            s = ((f[q] + (q * q) as f64) - (f[v[k]] + (v[k] * v[k]) as f64))
                / (2. * (q as f64 - v[k] as f64));
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    (0..n)
        .map(|q| {
            while z[k + 1] < (q as f64) {
                k += 1;
            }
            (q as f64 - v[k] as f64).powi(2) + f[v[k]]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use parry3d::shape::TriMesh;
    fn setup() -> (WorkpieceModel, Tool, MachineConfig, ProjectedVCarveParams) {
        let model = WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    Point3::new(-5., -5., 10.),
                    Point3::new(20., -5., 10.),
                    Point3::new(20., 20., 10.),
                    Point3::new(-5., 20., 10.),
                    Point3::new(-5., -5., 0.),
                    Point3::new(20., -5., 0.),
                    Point3::new(20., 20., 0.),
                ],
                vec![[0, 1, 2], [0, 2, 3], [4, 6, 5]],
            ),
            1.,
        );
        let mut tool = Tool::flat_end(7, "90 degree V", 6., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        let p = ProjectedVCarveParams {
            image: Some(RasterImage {
                width: 5,
                height: 5,
                pixels: vec![0; 25],
            }),
            width_mm: 5.,
            max_depth: 2.,
            step_down: 0.5,
            ..Default::default()
        };
        (
            model,
            tool,
            crate::kinematics::default_machines::default_trunnion_config(),
            p,
        )
    }
    #[test]
    fn distance_transform_matches_brute_force() {
        for pattern in 0..512u32 {
            let black: Vec<bool> = (0..9).map(|i| pattern & (1 << i) != 0).collect();
            let field = distance_field(&black, 3, 3);
            for y in 0..3 {
                for x in 0..3 {
                    let mut expected = 1e10_f64;
                    for by in -1i32..=3 {
                        for bx in -1i32..=3 {
                            if !(0..3).contains(&bx)
                                || !(0..3).contains(&by)
                                || !black[by as usize * 3 + bx as usize]
                            {
                                expected = expected
                                    .min(((x as i32 - bx).pow(2) + (y as i32 - by).pow(2)) as f64);
                            }
                        }
                    }
                    assert_eq!(field[y * 3 + x], expected);
                }
            }
        }
    }
    #[test]
    fn cancelled_raster_does_not_publish_partial_paths_or_poison_next_job() {
        use crate::toolpath::cancellation::with_cancel_flag;
        use std::sync::{Arc, atomic::AtomicBool};
        let (m, t, c, p) = setup();
        let run = || ProjectedVCarve.generate(&m, &t, &c, &p);
        let err = with_cancel_flag(Arc::new(AtomicBool::new(true)), run).unwrap_err();
        assert!(err.to_string().contains("cancelled"));
        assert!(!run().unwrap().is_empty());
    }

    #[test]
    fn variable_depth_multipass_and_retracts() {
        let (m, t, c, p) = setup();
        let paths = ProjectedVCarve.generate(&m, &t, &c, &p).unwrap();
        assert!(paths.len() > 5);
        let mut deepest = 10_f64;
        for path in paths {
            assert_eq!(path.points[0].move_type, MoveType::Rapid);
            assert!(path.points[0].position.z > m.stock_aabb().maxs.z as f64);
            assert_eq!(path.points.last().unwrap().move_type, MoveType::Retract);
            assert_eq!(path.points[1].feed_rate, p.plunge_rate);
            for q in path
                .points
                .iter()
                .filter(|q| matches!(q.move_type, MoveType::Linear | MoveType::LeadIn))
            {
                deepest = deepest.min(q.position.z);
                assert!(q.position.z >= 8.);
            }
        }
        assert!((deepest - 8.).abs() < 1e-4);
    }
    #[test]
    fn v_angle_and_boundary_distance_define_depth() {
        let (m, t, c, mut p) = setup();
        p.project_on_model = false;
        let paths = ProjectedVCarve.generate(&m, &t, &c, &p).unwrap();
        let d = -paths[0].points[1].position.z;
        assert!((d - (1. - std::f64::consts::FRAC_1_SQRT_2)).abs() < 1e-8);
        let mut t = t;
        if let ToolShape::ChamferMill { taper_angle, .. } = &mut t.shape {
            *taper_angle = 60.;
        }
        let paths = ProjectedVCarve.generate(&m, &t, &c, &p).unwrap();
        // First pass is limited to 0.5 mm for the sharper tool.
        assert!((-paths[0].points[1].position.z - 0.5).abs() < 1e-8);
    }
    #[test]
    fn rejects_bad_tool_mask_feeds_and_empty_image() {
        let (m, t, c, mut p) = setup();
        assert!(ProjectedVCarve
            .generate(&m, &Tool::flat_end(1, "flat", 6., 10.), &c, &p)
            .is_err());
        p.image.as_mut().unwrap().pixels.pop();
        assert!(ProjectedVCarve.generate(&m, &t, &c, &p).is_err());
        let (_, _, _, mut p) = setup();
        p.feed_rate = f64::NAN;
        assert!(ProjectedVCarve.generate(&m, &t, &c, &p).is_err());
        let (_, _, _, mut p) = setup();
        p.image.as_mut().unwrap().pixels.fill(255);
        assert!(ProjectedVCarve.generate(&m, &t, &c, &p).is_err());
    }
    #[test]
    fn image_and_placement_roundtrip() {
        let (m, t, c, mut p) = setup();
        p.project_on_model = false;
        p.rotation_deg = 90.;
        p.origin_x = 7.;
        p.origin_y = 2.;
        let decoded: ProjectedVCarveParams =
            serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        let path = ProjectedVCarve.generate(&m, &t, &c, &decoded).unwrap();
        assert!((path[0].points[1].position.x - 2.5).abs() < 1e-8);
        assert!((path[0].points[1].position.y - 2.5).abs() < 1e-8);
    }

    #[test]
    fn transparent_png_import_composites_on_white() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("graphic.png");
        let pixels = image::RgbaImage::from_raw(2, 1, vec![0, 0, 0, 0, 0, 0, 0, 255]).unwrap();
        pixels.save(&file).unwrap();
        let raster = RasterImage::from_path(&file).unwrap();
        assert_eq!(raster.pixels, vec![255, 0]);
    }

    #[test]
    fn white_gap_splits_paths_and_invert_changes_foreground() {
        let (m, t, c, mut p) = setup();
        p.image = Some(RasterImage {
            width: 3,
            height: 1,
            pixels: vec![0, 255, 0],
        });
        p.width_mm = 3.;
        let paths = ProjectedVCarve.generate(&m, &t, &c, &p).unwrap();
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0].points.last().unwrap().move_type, MoveType::Retract);
        p.invert = true;
        let paths = ProjectedVCarve.generate(&m, &t, &c, &p).unwrap();
        assert_eq!(paths.len(), 1);
        assert!((paths[0].points[1].position.x - 1.5).abs() < 1e-8);
    }
}
