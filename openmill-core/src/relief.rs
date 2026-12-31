//! Parametric 2.5D/3D heightfield relief modeling (Etap E9).
//!
//! Separates non-destructive relief component definitions ([`ReliefDocument`],
//! [`ReliefComponent`]) from their sampled heightfield representation
//! ([`Heightfield`]) and links grid resolution explicitly to geometric chord
//! error bounds and watertight [`TriMesh`] export.

use crate::geometry2d::VectorDocument;
use crate::{AssetStore, WorkpieceModel};
use anyhow::{ensure, Result};
use nalgebra::Point3;
use parry3d::math::Real;
use parry3d::shape::TriMesh;
use serde::{Deserialize, Serialize};

/// Maximum pixels (`cols * rows`) allowed in a single baked [`Heightfield`]
/// (~32 MiB of `f64` heights) to prevent accidental out-of-memory stalls.
pub const MAX_HEIGHTFIELD_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineMode {
    #[default]
    Add,
    Subtract,
    MergeHigh,
    MergeLow,
    Multiply,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReliefProfile {
    Flat,
    /// Circular/elliptical dome profile (`angle_deg` in `(0, 90]`).
    Dome { angle_deg: f64 },
    /// Linearly bevelled pyramid profile rising from boundary (`angle_deg` in `(0, 89]`).
    Pyramid { angle_deg: f64 },
    /// Concave scoop (`angle_deg` in `(0, 90]`).
    Concave { angle_deg: f64 },
}

impl Default for ReliefProfile {
    fn default() -> Self {
        Self::Dome { angle_deg: 45.0 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TiltFade {
    pub tilt_x_deg: f64,
    pub tilt_y_deg: f64,
    /// Normalized linear attenuation (`0.0` = no fade, `1.0` = full fade across component).
    pub fade_strength: f64,
    /// Direction in degrees along which `fade_strength` decreases height from `1.0` to `1.0 - fade_strength`.
    pub fade_angle_deg: f64,
}

impl TiltFade {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.tilt_x_deg.is_finite()
                && self.tilt_x_deg.abs() <= 45.0
                && self.tilt_y_deg.is_finite()
                && self.tilt_y_deg.abs() <= 45.0,
            "Relief tilt angles must be within [-45, 45] deg"
        );
        ensure!(
            self.fade_strength.is_finite() && (0.0..=1.0).contains(&self.fade_strength),
            "Relief fade_strength must be within [0.0, 1.0]"
        );
        ensure!(self.fade_angle_deg.is_finite(), "Relief fade_angle_deg must be finite");
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReliefSource {
    VectorShape {
        vector_ids: Vec<String>,
        profile: ReliefProfile,
        height_mm: f64,
        #[serde(default)]
        base_height_mm: f64,
        #[serde(default)]
        smooth_radius_mm: f64,
    },
    BitmapHeight {
        image_asset_id: String,
        origin: [f64; 2],
        width_mm: f64,
        height_mm: f64,
        z_height_mm: f64,
        #[serde(default)]
        base_height_mm: f64,
        #[serde(default)]
        invert: bool,
    },
    /// Non-destructive composition of an already sampled 3D mesh, swept, or sculpted heightfield.
    BakedGrid {
        heightfield: Heightfield,
        #[serde(default)]
        base_height_mm: f64,
    },
    /// Constant-height zero/reference plane (Aspire Zero Plane) covering the entire relief domain.
    ZeroPlane {
        #[serde(default)]
        z_mm: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReliefComponent {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub combine: CombineMode,
    pub source: ReliefSource,
    #[serde(default)]
    pub tilt_fade: TiltFade,
    #[serde(default = "default_one")]
    pub z_scale: f64,
}

fn default_one() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReliefDocument {
    pub width_mm: f64,
    pub height_mm: f64,
    pub origin: [f64; 2],
    pub pixel_size_mm: f64,
    #[serde(default)]
    pub components: Vec<ReliefComponent>,
}

impl Default for ReliefDocument {
    fn default() -> Self {
        Self {
            width_mm: 100.0,
            height_mm: 100.0,
            origin: [0.0, 0.0],
            pixel_size_mm: 0.5,
            components: Vec::new(),
        }
    }
}

impl ReliefDocument {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.width_mm.is_finite() && self.width_mm > 0.0 && self.width_mm <= 10_000.0,
            "Relief width_mm must be finite and positive"
        );
        ensure!(
            self.height_mm.is_finite() && self.height_mm > 0.0 && self.height_mm <= 10_000.0,
            "Relief height_mm must be finite and positive"
        );
        ensure!(
            self.origin.iter().all(|v| v.is_finite() && v.abs() <= 1e6),
            "Relief origin must be finite"
        );
        ensure!(
            self.pixel_size_mm.is_finite() && self.pixel_size_mm >= 0.02,
            "Relief pixel_size_mm must be finite and at least 0.02 mm"
        );
        let cols = (self.width_mm / self.pixel_size_mm).ceil() as usize + 1;
        let rows = (self.height_mm / self.pixel_size_mm).ceil() as usize + 1;
        let cells = cols
            .checked_mul(rows)
            .ok_or_else(|| anyhow::anyhow!("Relief grid size overflow"))?;
        ensure!(
            cells <= MAX_HEIGHTFIELD_CELLS,
            "Relief grid ({cols}x{rows} = {cells} cells) exceeds {MAX_HEIGHTFIELD_CELLS} limit"
        );

        for c in &self.components {
            ensure!(!c.id.is_empty(), "Relief component id cannot be empty");
            ensure!(
                c.z_scale.is_finite() && c.z_scale.abs() <= 100.0,
                "Relief component z_scale must be finite"
            );
            c.tilt_fade.validate()?;
            match &c.source {
                ReliefSource::VectorShape {
                    vector_ids,
                    profile,
                    height_mm,
                    base_height_mm,
                    smooth_radius_mm,
                } => {
                    ensure!(!vector_ids.is_empty(), "Relief vector_ids cannot be empty");
                    ensure!(
                        height_mm.is_finite()
                            && base_height_mm.is_finite()
                            && smooth_radius_mm.is_finite()
                            && *smooth_radius_mm >= 0.0,
                        "Invalid vector relief dimensions"
                    );
                    match profile {
                        ReliefProfile::Flat => {}
                        ReliefProfile::Dome { angle_deg }
                        | ReliefProfile::Concave { angle_deg } => {
                            ensure!(
                                angle_deg.is_finite() && *angle_deg > 0.0 && *angle_deg <= 90.0,
                                "Dome/Concave angle must be within (0, 90] deg"
                            );
                        }
                        ReliefProfile::Pyramid { angle_deg } => {
                            ensure!(
                                angle_deg.is_finite() && *angle_deg > 0.0 && *angle_deg < 89.5,
                                "Pyramid angle must be within (0, 89.5) deg"
                            );
                        }
                    }
                }
                ReliefSource::BitmapHeight {
                    width_mm,
                    height_mm,
                    z_height_mm,
                    base_height_mm,
                    ..
                } => {
                    ensure!(
                        width_mm.is_finite()
                            && *width_mm > 0.0
                            && height_mm.is_finite()
                            && *height_mm > 0.0
                            && z_height_mm.is_finite()
                            && base_height_mm.is_finite(),
                        "Invalid bitmap relief bounds"
                    );
                }
                ReliefSource::BakedGrid {
                    heightfield,
                    base_height_mm,
                } => {
                    heightfield.validate()?;
                    ensure!(
                        base_height_mm.is_finite(),
                        "Invalid baked grid base height"
                    );
                }
                ReliefSource::ZeroPlane { z_mm } => {
                    ensure!(z_mm.is_finite(), "ZeroPlane z_mm must be finite");
                }
            }
        }
        Ok(())
    }

    /// Sample and composite all enabled components into a regular [`Heightfield`].
    pub fn bake(&self, vectors: &VectorDocument, assets: &AssetStore) -> Result<Heightfield> {
        self.validate()?;
        let cols = (self.width_mm / self.pixel_size_mm).ceil() as usize + 1;
        let rows = (self.height_mm / self.pixel_size_mm).ceil() as usize + 1;
        let mut grid = vec![0.0_f64; cols * rows];

        for comp in &self.components {
            if !comp.enabled {
                continue;
            }
            let comp_vals = sample_component(
                comp,
                cols,
                rows,
                self.origin,
                self.pixel_size_mm,
                vectors,
                assets,
            )?;
            for (acc, v) in grid.iter_mut().zip(comp_vals) {
                let Some(val) = v else { continue };
                let scaled = val * comp.z_scale;
                *acc = match comp.combine {
                    CombineMode::Add => *acc + scaled,
                    CombineMode::Subtract => *acc - scaled,
                    CombineMode::MergeHigh => (*acc).max(scaled),
                    CombineMode::MergeLow => (*acc).min(scaled),
                    CombineMode::Multiply => *acc * scaled,
                };
            }
        }

        Ok(Heightfield {
            cols,
            rows,
            origin: self.origin,
            pixel_size_mm: self.pixel_size_mm,
            z: grid,
        })
    }

    /// Add an Aspire-style Zero Plane component at `z_mm` covering the relief canvas.
    pub fn add_zero_plane(&mut self, z_mm: f64) -> Result<()> {
        ensure!(z_mm.is_finite(), "ZeroPlane z_mm must be finite");
        self.components.push(ReliefComponent {
            id: crate::job::new_entity_id(),
            name: format!("Zero Plane (Z={z_mm:.2} mm)"),
            enabled: true,
            combine: CombineMode::MergeHigh,
            source: ReliefSource::ZeroPlane { z_mm },
            tilt_fade: TiltFade::default(),
            z_scale: 1.0,
        });
        Ok(())
    }
}

fn eval_profile(profile: ReliefProfile, dist: f64, max_dist: f64, height_mm: f64) -> f64 {
    if max_dist <= 1e-12 || dist <= 0.0 {
        return 0.0;
    }
    let u = (dist / max_dist).clamp(0.0, 1.0);
    match profile {
        ReliefProfile::Flat => height_mm,
        ReliefProfile::Dome { angle_deg } => {
            let k = (angle_deg.to_radians()).sin().max(0.1);
            let h = (2.0 * u - u * u).max(0.0).sqrt();
            height_mm * h * k + height_mm * (1.0 - k) * u
        }
        ReliefProfile::Pyramid { angle_deg } => {
            let slope = angle_deg.to_radians().tan();
            let raw = dist * slope;
            raw.min(height_mm.abs()).copysign(height_mm)
        }
        ReliefProfile::Concave { angle_deg } => {
            let k = (angle_deg.to_radians()).sin().max(0.1);
            let scoop = 1.0 - (1.0 - u * u).max(0.0).sqrt();
            height_mm * (scoop * k + u * (1.0 - k))
        }
    }
}

fn apply_tilt_fade(
    val: f64,
    x: f64,
    y: f64,
    anchor: [f64; 2],
    bounds: ([f64; 2], [f64; 2]),
    tf: &TiltFade,
) -> f64 {
    let dx = x - anchor[0];
    let dy = y - anchor[1];
    let tilted = val + dx * tf.tilt_x_deg.to_radians().tan() + dy * tf.tilt_y_deg.to_radians().tan();
    if tf.fade_strength <= 0.0 {
        return tilted;
    }
    let theta = tf.fade_angle_deg.to_radians();
    let dir = [theta.cos(), theta.sin()];
    let mut t_min = f64::INFINITY;
    let mut t_max = f64::NEG_INFINITY;
    for cx in [bounds.0[0], bounds.1[0]] {
        for cy in [bounds.0[1], bounds.1[1]] {
            let proj = (cx - anchor[0]) * dir[0] + (cy - anchor[1]) * dir[1];
            t_min = t_min.min(proj);
            t_max = t_max.max(proj);
        }
    }
    let span = (t_max - t_min).max(1e-9);
    let proj = dx * dir[0] + dy * dir[1];
    let t = ((proj - t_min) / span).clamp(0.0, 1.0);
    let factor = 1.0 - tf.fade_strength * t;
    tilted * factor
}

fn sample_component(
    comp: &ReliefComponent,
    cols: usize,
    rows: usize,
    origin: [f64; 2],
    pixel_size: f64,
    vectors: &VectorDocument,
    assets: &AssetStore,
) -> Result<Vec<Option<f64>>> {
    let mut out = vec![None; cols * rows];
    match &comp.source {
        ReliefSource::VectorShape {
            vector_ids,
            profile,
            height_mm,
            base_height_mm,
            smooth_radius_mm,
        } => {
            let region = vectors.region(vector_ids)?;
            let Some((bmin, bmax)) = region.bounds() else {
                return Ok(out);
            };
            let pad = *smooth_radius_mm;
            let c0 = (((bmin[0] - pad - origin[0]) / pixel_size).floor() as isize)
                .clamp(0, cols as isize - 1) as usize;
            let c1 = (((bmax[0] + pad - origin[0]) / pixel_size).ceil() as isize)
                .clamp(0, cols as isize - 1) as usize;
            let r0 = (((bmin[1] - pad - origin[1]) / pixel_size).floor() as isize)
                .clamp(0, rows as isize - 1) as usize;
            let r1 = (((bmax[1] + pad - origin[1]) / pixel_size).ceil() as isize)
                .clamp(0, rows as isize - 1) as usize;

            let mut max_dist = 0.0_f64;
            let mut distances = vec![0.0_f64; cols * rows];
            for row in r0..=r1 {
                crate::toolpath::cancellation::checkpoint()?;
                let y = origin[1] + row as f64 * pixel_size;
                for col in c0..=c1 {
                    let x = origin[0] + col as f64 * pixel_size;
                    let sd = region.signed_distance([x, y]);
                    if sd >= 0.0 {
                        distances[row * cols + col] = sd;
                        if sd > max_dist {
                            max_dist = sd;
                        }
                    } else {
                        distances[row * cols + col] = -1.0;
                    }
                }
            }
            for row in r0..=r1 {
                crate::toolpath::cancellation::checkpoint()?;
                let y = origin[1] + row as f64 * pixel_size;
                for col in c0..=c1 {
                    let d = distances[row * cols + col];
                    if d < 0.0 {
                        continue;
                    }
                    let x = origin[0] + col as f64 * pixel_size;
                    let raw = *base_height_mm + eval_profile(*profile, d, max_dist, *height_mm);
                    out[row * cols + col] =
                        Some(apply_tilt_fade(raw, x, y, bmin, (bmin, bmax), &comp.tilt_fade));
                }
            }
        }
        ReliefSource::BitmapHeight {
            image_asset_id,
            origin: img_origin,
            width_mm,
            height_mm,
            z_height_mm,
            base_height_mm,
            invert,
        } => {
            let img = assets.get(image_asset_id)?;
            ensure!(
                img.width > 0 && img.height > 0 && img.pixels.len() >= img.width * img.height,
                "Invalid heightmap image dimensions"
            );
            let bmin = *img_origin;
            let bmax = [img_origin[0] + width_mm, img_origin[1] + height_mm];
            let c0 = (((bmin[0] - origin[0]) / pixel_size).floor() as isize)
                .clamp(0, cols as isize - 1) as usize;
            let c1 = (((bmax[0] - origin[0]) / pixel_size).ceil() as isize)
                .clamp(0, cols as isize - 1) as usize;
            let r0 = (((bmin[1] - origin[1]) / pixel_size).floor() as isize)
                .clamp(0, rows as isize - 1) as usize;
            let r1 = (((bmax[1] - origin[1]) / pixel_size).ceil() as isize)
                .clamp(0, rows as isize - 1) as usize;

            for row in r0..=r1 {
                crate::toolpath::cancellation::checkpoint()?;
                let y = origin[1] + row as f64 * pixel_size;
                if y < bmin[1] || y > bmax[1] {
                    continue;
                }
                let v_norm = ((y - bmin[1]) / height_mm).clamp(0.0, 1.0);
                let py = (((1.0 - v_norm) * (img.height - 1) as f64).round() as usize)
                    .min(img.height - 1);
                for col in c0..=c1 {
                    let x = origin[0] + col as f64 * pixel_size;
                    if x < bmin[0] || x > bmax[0] {
                        continue;
                    }
                    let u_norm = ((x - bmin[0]) / width_mm).clamp(0.0, 1.0);
                    let px = ((u_norm * (img.width - 1) as f64).round() as usize)
                        .min(img.width - 1);
                    let gray = img.pixels[py * img.width + px] as f64 / 255.0;
                    let norm = if *invert { 1.0 - gray } else { gray };
                    let raw = *base_height_mm + norm * *z_height_mm;
                    out[row * cols + col] =
                        Some(apply_tilt_fade(raw, x, y, bmin, (bmin, bmax), &comp.tilt_fade));
                }
            }
        }
        ReliefSource::BakedGrid {
            heightfield,
            base_height_mm,
        } => {
            heightfield.validate()?;
            let (bmin, bmax) = heightfield.bounds_xy();
            let c0 = (((bmin[0] - origin[0]) / pixel_size).floor() as isize)
                .clamp(0, cols as isize - 1) as usize;
            let c1 = (((bmax[0] - origin[0]) / pixel_size).ceil() as isize)
                .clamp(0, cols as isize - 1) as usize;
            let r0 = (((bmin[1] - origin[1]) / pixel_size).floor() as isize)
                .clamp(0, rows as isize - 1) as usize;
            let r1 = (((bmax[1] - origin[1]) / pixel_size).ceil() as isize)
                .clamp(0, rows as isize - 1) as usize;

            for row in r0..=r1 {
                crate::toolpath::cancellation::checkpoint()?;
                let y = origin[1] + row as f64 * pixel_size;
                for col in c0..=c1 {
                    let x = origin[0] + col as f64 * pixel_size;
                    if let Some(sampled) = heightfield.sample_bilinear(x, y) {
                        let raw = *base_height_mm + sampled;
                        out[row * cols + col] =
                            Some(apply_tilt_fade(raw, x, y, bmin, (bmin, bmax), &comp.tilt_fade));
                    }
                }
            }
        }
        ReliefSource::ZeroPlane { z_mm } => {
            let bmin = origin;
            let bmax = [
                origin[0] + cols.saturating_sub(1) as f64 * pixel_size,
                origin[1] + rows.saturating_sub(1) as f64 * pixel_size,
            ];
            for row in 0..rows {
                let y = origin[1] + row as f64 * pixel_size;
                for col in 0..cols {
                    let x = origin[0] + col as f64 * pixel_size;
                    out[row * cols + col] = Some(apply_tilt_fade(
                        *z_mm,
                        x,
                        y,
                        bmin,
                        (bmin, bmax),
                        &comp.tilt_fade,
                    ));
                }
            }
        }
    }
    Ok(out)
}

/// Regular XY heightfield representing baked relief geometry or sampled top surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heightfield {
    pub cols: usize,
    pub rows: usize,
    pub origin: [f64; 2],
    pub pixel_size_mm: f64,
    pub z: Vec<f64>,
}

impl Heightfield {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.cols >= 2 && self.rows >= 2,
            "Heightfield needs at least 2x2 samples"
        );
        ensure!(
            self.pixel_size_mm.is_finite() && self.pixel_size_mm > 0.0,
            "Heightfield pixel_size_mm must be finite and positive"
        );
        ensure!(
            self.origin.iter().all(|v| v.is_finite()),
            "Heightfield origin must be finite"
        );
        ensure!(
            self.z.len() == self.cols * self.rows && self.z.iter().all(|v| v.is_finite()),
            "Heightfield z buffer length/value mismatch"
        );
        Ok(())
    }

    pub fn bounds_xy(&self) -> ([f64; 2], [f64; 2]) {
        (
            self.origin,
            [
                self.origin[0] + (self.cols - 1) as f64 * self.pixel_size_mm,
                self.origin[1] + (self.rows - 1) as f64 * self.pixel_size_mm,
            ],
        )
    }

    pub fn z_range(&self) -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &v in &self.z {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        (lo, hi)
    }

    /// Bilinear interpolation inside the heightfield domain; returns `None` outside XY bounds.
    pub fn sample_bilinear(&self, x: f64, y: f64) -> Option<f64> {
        let fx = (x - self.origin[0]) / self.pixel_size_mm;
        let fy = (y - self.origin[1]) / self.pixel_size_mm;
        if fx < -1e-9
            || fy < -1e-9
            || fx > (self.cols - 1) as f64 + 1e-9
            || fy > (self.rows - 1) as f64 + 1e-9
        {
            return None;
        }
        let fx = fx.clamp(0.0, (self.cols - 1) as f64);
        let fy = fy.clamp(0.0, (self.rows - 1) as f64);
        let c0 = (fx.floor() as usize).min(self.cols - 2);
        let r0 = (fy.floor() as usize).min(self.rows - 2);
        let tx = (fx - c0 as f64).clamp(0.0, 1.0);
        let ty = (fy - r0 as f64).clamp(0.0, 1.0);

        let z00 = self.z[r0 * self.cols + c0];
        let z10 = self.z[r0 * self.cols + (c0 + 1)];
        let z01 = self.z[(r0 + 1) * self.cols + c0];
        let z11 = self.z[(r0 + 1) * self.cols + (c0 + 1)];
        let a = z00 + (z10 - z00) * tx;
        let b = z01 + (z11 - z01) * tx;
        Some(a + (b - a) * ty)
    }

    /// Conservative upper bound on vertical chord approximation error over a cell diagonal
    /// for surface principal curvature bounded by `max_curvature_inv_mm` [1/mm].
    pub fn max_chord_error_bound(&self, max_curvature_inv_mm: f64) -> Result<f64> {
        ensure!(
            max_curvature_inv_mm.is_finite() && max_curvature_inv_mm >= 0.0,
            "Curvature bound must be finite and non-negative"
        );
        let diag = std::f64::consts::SQRT_2 * self.pixel_size_mm;
        Ok(0.125 * diag * diag * max_curvature_inv_mm)
    }

    /// Sample the top surface of an existing [`WorkpieceModel`] by exact
    /// barycentric triangle rasterization (max-Z buffer; O(triangles + covered cells)).
    pub fn from_model_top(model: &WorkpieceModel, pixel_size_mm: f64) -> Result<Self> {
        ensure!(
            pixel_size_mm.is_finite() && pixel_size_mm >= 0.02,
            "pixel_size_mm must be finite and at least 0.02 mm"
        );
        let x0 = model.aabb.mins.x as f64;
        let x1 = model.aabb.maxs.x as f64;
        let y0 = model.aabb.mins.y as f64;
        let y1 = model.aabb.maxs.y as f64;
        let z_min = model.aabb.mins.z as f64;

        let span_x = (x1 - x0).max(pixel_size_mm);
        let span_y = (y1 - y0).max(pixel_size_mm);
        let cols = ((span_x / pixel_size_mm).ceil() as usize + 1).max(2);
        let rows = ((span_y / pixel_size_mm).ceil() as usize + 1).max(2);
        ensure!(
            cols.saturating_mul(rows) <= MAX_HEIGHTFIELD_CELLS,
            "Model top heightfield exceeds {MAX_HEIGHTFIELD_CELLS} cells; increase pixel_size_mm"
        );

        let inv_step = 1.0 / pixel_size_mm;
        let mut z = vec![f64::NEG_INFINITY; cols * rows];
        let verts = model.mesh.vertices();
        let max_c = (cols - 1) as isize;
        let max_r = (rows - 1) as isize;

        for tri in model.mesh.indices() {
            let a = verts[tri[0] as usize];
            let b = verts[tri[1] as usize];
            let c = verts[tri[2] as usize];
            let (ax, ay, az) = (a.x as f64, a.y as f64, a.z as f64);
            let (bx, by, bz) = (b.x as f64, b.y as f64, b.z as f64);
            let (cx, cy, cz) = (c.x as f64, c.y as f64, c.z as f64);

            let det = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
            if det.abs() < 1e-12 {
                for (px, py, pz) in [(ax, ay, az), (bx, by, bz), (cx, cy, cz)] {
                    let col = ((px - x0) * inv_step).round() as isize;
                    let row = ((py - y0) * inv_step).round() as isize;
                    if col >= 0 && col <= max_c && row >= 0 && row <= max_r {
                        let slot = &mut z[row as usize * cols + col as usize];
                        if pz > *slot {
                            *slot = pz;
                        }
                    }
                }
                continue;
            }
            let inv_det = 1.0 / det;
            let c0 = (((ax.min(bx).min(cx) - x0) * inv_step).floor() as isize).max(0);
            let c1 = (((ax.max(bx).max(cx) - x0) * inv_step).ceil() as isize).min(max_c);
            let r0 = (((ay.min(by).min(cy) - y0) * inv_step).floor() as isize).max(0);
            let r1 = (((ay.max(by).max(cy) - y0) * inv_step).ceil() as isize).min(max_r);
            if c0 > c1 || r0 > r1 {
                continue;
            }
            let dw0_dx = (by - cy) * inv_det * pixel_size_mm;
            let dw1_dx = (cy - ay) * inv_det * pixel_size_mm;
            for row in r0..=r1 {
                let gy = y0 + row as f64 * pixel_size_mm;
                let gx0 = x0 + c0 as f64 * pixel_size_mm;
                let mut w0 = ((by - cy) * (gx0 - cx) + (cx - bx) * (gy - cy)) * inv_det;
                let mut w1 = ((cy - ay) * (gx0 - cx) + (ax - cx) * (gy - cy)) * inv_det;
                let row_off = row as usize * cols;
                for col in c0..=c1 {
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= -1e-6 && w1 >= -1e-6 && w2 >= -1e-6 {
                        let pz = w0 * az + w1 * bz + w2 * cz;
                        let slot = &mut z[row_off + col as usize];
                        if pz > *slot {
                            *slot = pz;
                        }
                    }
                    w0 += dw0_dx;
                    w1 += dw1_dx;
                }
            }
        }
        for h in &mut z {
            if !h.is_finite() {
                *h = z_min;
            }
        }
        Ok(Self {
            cols,
            rows,
            origin: [x0, y0],
            pixel_size_mm,
            z,
        })
    }

    /// Export a watertight closed [`TriMesh`] bounded below by `base_z`.
    pub fn to_tri_mesh(&self, base_z: f64) -> Result<TriMesh> {
        self.validate()?;
        let (min_z, _) = self.z_range();
        ensure!(
            base_z.is_finite() && base_z < min_z - 1e-4,
            "Relief solid base_z ({base_z}) must sit below minimum relief height ({min_z})"
        );

        let cols = self.cols;
        let rows = self.rows;
        let top_count = cols * rows;
        let mut verts = Vec::with_capacity(top_count * 2);

        for row in 0..rows {
            let y = (self.origin[1] + row as f64 * self.pixel_size_mm) as Real;
            for col in 0..cols {
                let x = (self.origin[0] + col as f64 * self.pixel_size_mm) as Real;
                let z = self.z[row * cols + col] as Real;
                verts.push(Point3::new(x, y, z));
            }
        }
        let bz = base_z as Real;
        for row in 0..rows {
            let y = (self.origin[1] + row as f64 * self.pixel_size_mm) as Real;
            for col in 0..cols {
                let x = (self.origin[0] + col as f64 * self.pixel_size_mm) as Real;
                verts.push(Point3::new(x, y, bz));
            }
        }

        let top_idx = |r: usize, c: usize| -> u32 { (r * cols + c) as u32 };
        let bot_idx = |r: usize, c: usize| -> u32 { (top_count + r * cols + c) as u32 };

        let mut tris = Vec::with_capacity((cols - 1) * (rows - 1) * 4 + (cols + rows - 2) * 4);
        // Top (+Z normal) and bottom (-Z normal) surfaces
        for r in 0..(rows - 1) {
            for c in 0..(cols - 1) {
                let t00 = top_idx(r, c);
                let t10 = top_idx(r, c + 1);
                let t01 = top_idx(r + 1, c);
                let t11 = top_idx(r + 1, c + 1);
                tris.push([t00, t10, t11]);
                tris.push([t00, t11, t01]);

                let b00 = bot_idx(r, c);
                let b10 = bot_idx(r, c + 1);
                let b01 = bot_idx(r + 1, c);
                let b11 = bot_idx(r + 1, c + 1);
                tris.push([b00, b11, b10]);
                tris.push([b00, b01, b11]);
            }
        }

        // Front edge (r = 0, normal -Y) & Back edge (r = rows - 1, normal +Y)
        for c in 0..(cols - 1) {
            let t0 = top_idx(0, c);
            let t1 = top_idx(0, c + 1);
            let b0 = bot_idx(0, c);
            let b1 = bot_idx(0, c + 1);
            tris.push([t0, b1, t1]);
            tris.push([t0, b0, b1]);

            let r = rows - 1;
            let bt0 = top_idx(r, c);
            let bt1 = top_idx(r, c + 1);
            let bb0 = bot_idx(r, c);
            let bb1 = bot_idx(r, c + 1);
            tris.push([bt0, bt1, bb1]);
            tris.push([bt0, bb1, bb0]);
        }

        // Left edge (c = 0, normal -X) & Right edge (c = cols - 1, normal +X)
        for r in 0..(rows - 1) {
            let t0 = top_idx(r, 0);
            let t1 = top_idx(r + 1, 0);
            let b0 = bot_idx(r, 0);
            let b1 = bot_idx(r + 1, 0);
            tris.push([t0, t1, b1]);
            tris.push([t0, b1, b0]);

            let c = cols - 1;
            let rt0 = top_idx(r, c);
            let rt1 = top_idx(r + 1, c);
            let rb0 = bot_idx(r, c);
            let rb1 = bot_idx(r + 1, c);
            tris.push([rt0, rb1, rt1]);
            tris.push([rt0, rb0, rb1]);
        }

        Ok(TriMesh::new(verts, tris))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RasterImage;
    use crate::geometry2d::Path2;
    use crate::stock_grid::ValidatedSolid;

    #[test]
    fn vector_dome_and_combine_modes_bake_accurately() {
        let mut vectors = VectorDocument::default();
        let outer = vectors.add("outer", vec![Path2::rectangle(10.0, 10.0, 40.0, 40.0).unwrap()]);
        let pocket = vectors.add("sub", vec![Path2::rectangle(25.0, 25.0, 10.0, 10.0).unwrap()]);

        let doc = ReliefDocument {
            width_mm: 60.0,
            height_mm: 60.0,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            components: vec![
                ReliefComponent {
                    id: "c1".into(),
                    name: "Base Dome".into(),
                    enabled: true,
                    combine: CombineMode::Add,
                    source: ReliefSource::VectorShape {
                        vector_ids: vec![outer],
                        profile: ReliefProfile::Dome { angle_deg: 90.0 },
                        height_mm: 10.0,
                        base_height_mm: 2.0,
                        smooth_radius_mm: 0.0,
                    },
                    tilt_fade: TiltFade::default(),
                    z_scale: 1.0,
                },
                ReliefComponent {
                    id: "c2".into(),
                    name: "Pocket Cutout".into(),
                    enabled: true,
                    combine: CombineMode::Subtract,
                    source: ReliefSource::VectorShape {
                        vector_ids: vec![pocket],
                        profile: ReliefProfile::Flat,
                        height_mm: 4.0,
                        base_height_mm: 0.0,
                        smooth_radius_mm: 0.0,
                    },
                    tilt_fade: TiltFade::default(),
                    z_scale: 1.0,
                },
            ],
        };

        let hf = doc.bake(&vectors, &AssetStore::default()).unwrap();
        // Outside rectangle -> 0.0
        assert!((hf.sample_bilinear(2.0, 2.0).unwrap() - 0.0).abs() < 1e-9);
        // Inside outer rim (dist=1) -> higher than 2.0; center (30, 30) subtracted by 4.0 -> 12 - 4 = 8.0
        let center = hf.sample_bilinear(30.0, 30.0).unwrap();
        assert!((center - 8.0).abs() < 1e-4, "center={center}");
        let rim = hf.sample_bilinear(15.0, 30.0).unwrap();
        assert!(rim > 6.0 && rim < 11.9, "rim={rim}");
    }

    #[test]
    fn bitmap_height_and_tilt_fade_bake_to_expected_ramp() {
        let mut assets = AssetStore::default();
        let img_id = assets
            .insert(RasterImage {
                width: 4,
                height: 4,
                pixels: vec![
                    255, 255, 255, 255, // top row -> 10 mm
                    255, 255, 255, 255, //
                    0, 0, 0, 0, //
                    0, 0, 0, 0, // bottom row -> 0 mm
                ],
            })
            .unwrap();

        let doc = ReliefDocument {
            width_mm: 40.0,
            height_mm: 40.0,
            origin: [0.0, 0.0],
            pixel_size_mm: 2.0,
            components: vec![ReliefComponent {
                id: "bmp".into(),
                name: "Ramp".into(),
                enabled: true,
                combine: CombineMode::MergeHigh,
                source: ReliefSource::BitmapHeight {
                    image_asset_id: img_id,
                    origin: [0.0, 0.0],
                    width_mm: 40.0,
                    height_mm: 40.0,
                    z_height_mm: 10.0,
                    base_height_mm: 1.0,
                    invert: false,
                },
                tilt_fade: TiltFade::default(),
                z_scale: 1.0,
            }],
        };
        let hf = doc.bake(&VectorDocument::default(), &assets).unwrap();
        let low = hf.sample_bilinear(20.0, 2.0).unwrap();
        let high = hf.sample_bilinear(20.0, 38.0).unwrap();
        assert!((low - 1.0).abs() < 1e-6);
        assert!((high - 11.0).abs() < 1e-6);
    }

    #[test]
    fn heightfield_exports_watertight_manifold_tri_mesh() {
        let mut vectors = VectorDocument::default();
        let id = vectors.add("dome", vec![Path2::rectangle(4.0, 4.0, 12.0, 12.0).unwrap()]);
        let doc = ReliefDocument {
            width_mm: 20.0,
            height_mm: 20.0,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            components: vec![ReliefComponent {
                id: "d".into(),
                name: "Dome".into(),
                enabled: true,
                combine: CombineMode::Add,
                source: ReliefSource::VectorShape {
                    vector_ids: vec![id],
                    profile: ReliefProfile::Dome { angle_deg: 90.0 },
                    height_mm: 5.0,
                    base_height_mm: 0.0,
                    smooth_radius_mm: 0.0,
                },
                tilt_fade: TiltFade::default(),
                z_scale: 1.0,
            }],
        };
        let hf = doc.bake(&vectors, &AssetStore::default()).unwrap();
        let mesh = hf.to_tri_mesh(-2.0).unwrap();
        ValidatedSolid::from_mesh(&mesh).expect("relief solid must be watertight and manifold");
        assert!(hf.max_chord_error_bound(0.1).unwrap() > 0.0);
    }

    #[test]
    fn baked_grid_component_composites_with_vector_and_roundtrips_json() {
        let mut vectors = VectorDocument::default();
        let rect_id = vectors.add("base", vec![Path2::rectangle(0.0, 0.0, 20.0, 20.0).unwrap()]);

        let grid = Heightfield {
            cols: 3,
            rows: 3,
            origin: [4.0, 4.0],
            pixel_size_mm: 6.0, // covers [4..16] x [4..16]
            z: vec![
                0.0, 1.0, 0.0, //
                1.0, 5.0, 1.0, // center peak = 5.0 at (10, 10)
                0.0, 1.0, 0.0, //
            ],
        };
        let doc = ReliefDocument {
            width_mm: 20.0,
            height_mm: 20.0,
            origin: [0.0, 0.0],
            pixel_size_mm: 2.0,
            components: vec![
                ReliefComponent {
                    id: "flat".into(),
                    name: "Plate".into(),
                    enabled: true,
                    combine: CombineMode::Add,
                    source: ReliefSource::VectorShape {
                        vector_ids: vec![rect_id],
                        profile: ReliefProfile::Flat,
                        height_mm: 2.0,
                        base_height_mm: 0.0,
                        smooth_radius_mm: 0.0,
                    },
                    tilt_fade: TiltFade::default(),
                    z_scale: 1.0,
                },
                ReliefComponent {
                    id: "grid".into(),
                    name: "Sculpted Peak".into(),
                    enabled: true,
                    combine: CombineMode::MergeHigh,
                    source: ReliefSource::BakedGrid {
                        heightfield: grid,
                        base_height_mm: 1.0,
                    },
                    tilt_fade: TiltFade {
                        tilt_x_deg: 0.0,
                        tilt_y_deg: 0.0,
                        fade_strength: 0.5,
                        fade_angle_deg: 0.0, // fade left->right across [4..16]
                    },
                    z_scale: 1.0,
                },
            ],
        };
        let hf1 = doc.bake(&vectors, &AssetStore::default()).unwrap();
        let json = serde_json::to_string(&doc).unwrap();
        let restored: ReliefDocument = serde_json::from_str(&json).unwrap();
        let hf2 = restored.bake(&vectors, &AssetStore::default()).unwrap();
        assert_eq!(hf1.z, hf2.z, "JSON round-trip must produce bit-identical heightfield");
        // Outside BakedGrid [4..16] at interior grid point (2, 2) -> base plate height 2.0
        assert!((hf1.sample_bilinear(2.0, 2.0).unwrap() - 2.0).abs() < 1e-9);
        // At center (10, 10): raw = 1.0 + 5.0 = 6.0, mid fade factor = 1 - 0.5*0.5 = 0.75 => 4.5 > 2.0
        assert!((hf1.sample_bilinear(10.0, 10.0).unwrap() - 4.5).abs() < 1e-6);
    }

    #[test]
    fn from_model_top_triangle_raster_matches_analytical_dome() {
        let n = 24usize;
        let mut verts = Vec::new();
        for iy in 0..=n {
            for ix in 0..=n {
                let x = -20.0 + (ix as f64 / n as f64) * 40.0;
                let y = -15.0 + (iy as f64 / n as f64) * 30.0;
                let z = (10.0 - (x * x + y * y) * 0.015).max(0.0);
                verts.push(Point3::new(x as Real, y as Real, z as Real));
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
        let model = crate::WorkpieceModel::with_uniform_stock(TriMesh::new(verts, tris), 1.0);
        let hf = Heightfield::from_model_top(&model, 0.5).unwrap();
        let center_z = hf.sample_bilinear(0.0, 0.0).unwrap();
        assert!((center_z - 10.0).abs() < 0.05, "center_z={center_z}");
        let off_z = hf.sample_bilinear(10.0, 0.0).unwrap();
        assert!((off_z - 8.5).abs() < 0.05, "off_z={off_z}");
    }
}
