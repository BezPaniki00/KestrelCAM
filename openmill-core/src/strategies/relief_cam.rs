//! 3D Relief roughing and finishing toolpath strategies with full-cutter
//! contact against [`Heightfield`] models (Etap E9).
//!
//! Roughing supports:
//! - [`ReliefRoughingPattern::ZLevelOffset`] (default): exact 2-pass
//!   Felzenszwalb–Huttenlocher Euclidean Distance Transform (EDT) + Marching
//!   Squares concentric offset rings per Z-level, skipping air/islands,
//!   nearest-neighbor ordering, safe stay-down lateral links, and ramp entries.
//! - [`ReliefRoughingPattern::SmartRaster`]: scanline runs trimmed strictly to
//!   cuttable material per Z-level with nearest-neighbor ordering, stay-down
//!   links, and ramp entries.
//! - [`ReliefRoughingPattern::LegacyRaster`]: classic full-width zigzag kept
//!   for backward compatibility and A/B benchmarking.

use std::collections::HashMap;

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

fn default_roughing_ramp_mm() -> f64 {
    8.0
}

/// Public wrapper for Marching Squares iso-contour extraction reused by relief boundary vectorization.
pub(crate) fn extract_iso_contours(
    dist: &[f64],
    w: usize,
    h: usize,
    x0: f64,
    y0: f64,
    cell_step: f64,
    level: f64,
) -> Vec<Vec<[f64; 2]>> {
    extract_marching_squares_contours(dist, w, h, x0, y0, cell_step, level)
}

/// Public wrapper for Douglas–Peucker simplification reused by relief boundary vectorization.
pub(crate) fn simplify_polyline(pts: &[[f64; 2]], tol: f64) -> Vec<[f64; 2]> {
    simplify_dp(pts, tol)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReliefBoundaryMode {
    #[default]
    MaterialBoundary,
    ModelBoundary,
    SelectedVectors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReliefFinishStrategy {
    #[default]
    Raster,
    OffsetClimb,
    OffsetConventional,
}

fn default_rest_threshold_mm() -> f64 {
    0.05
}
fn default_rest_margin_mm() -> f64 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReliefRoughingPattern {
    #[default]
    ZLevelOffset,
    ThreeDRaster,
    SmartRaster,
    LegacyRaster,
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

/// Summary of unreachable residual stock left above a relief heightfield by a specific cutter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReliefResidualReport {
    pub sample_count: usize,
    pub mean_error_mm: f64,
    pub p95_error_mm: f64,
    pub max_error_mm: f64,
}

/// Measure how much uncut material remains in narrow concave details because a cutter's
/// bottom envelope cannot descend strictly down to `hf(x, y) + stock_to_leave`.
pub fn analyze_relief_tool_residual(
    hf: &Heightfield,
    tool: &Tool,
    stock_to_leave: f64,
    step_mm: f64,
    roi: Option<([f64; 2], [f64; 2])>,
) -> Result<ReliefResidualReport> {
    hf.validate()?;
    ensure!(
        stock_to_leave.is_finite() && stock_to_leave >= 0.0,
        "stock_to_leave must be non-negative"
    );
    ensure!(
        step_mm.is_finite() && step_mm >= 0.05,
        "step_mm must be at least 0.05 mm"
    );
    let profile = BottomProfile::from_tool(tool)?;
    let (hmin, hmax) = hf.bounds_xy();
    let (bmin, bmax) = match roi {
        Some((lo, hi)) => (
            [lo[0].max(hmin[0]), lo[1].max(hmin[1])],
            [hi[0].min(hmax[0]), hi[1].min(hmax[1])],
        ),
        None => (hmin, hmax),
    };
    ensure!(
        bmax[0] > bmin[0] && bmax[1] > bmin[1],
        "Residual analysis domain is empty"
    );
    let nx = (((bmax[0] - bmin[0]) / step_mm).floor() as usize + 1).max(2);
    let ny = (((bmax[1] - bmin[1]) / step_mm).floor() as usize + 1).max(2);
    let dx = (bmax[0] - bmin[0]) / (nx - 1) as f64;
    let dy = (bmax[1] - bmin[1]) / (ny - 1) as f64;

    let mut errs = Vec::with_capacity(nx * ny);
    let mut sum = 0.0_f64;
    let mut max_err = 0.0_f64;
    for r in 0..ny {
        let y = bmin[1] + r as f64 * dy;
        for c in 0..nx {
            let x = bmin[0] + c as f64 * dx;
            if let (Some(tip_z), Some(surf_z)) = (
                tool_tip_z_on_heightfield(hf, profile, x, y, stock_to_leave),
                hf.sample_bilinear(x, y),
            ) {
                let err = (tip_z - (surf_z + stock_to_leave)).max(0.0);
                errs.push(err);
                sum += err;
                if err > max_err {
                    max_err = err;
                }
            }
        }
    }
    ensure!(!errs.is_empty(), "No valid samples inside residual domain");
    errs.sort_by(f64::total_cmp);
    let p95_idx = (((errs.len() - 1) as f64) * 0.95).round() as usize;
    Ok(ReliefResidualReport {
        sample_count: errs.len(),
        mean_error_mm: sum / errs.len() as f64,
        p95_error_mm: errs[p95_idx.min(errs.len() - 1)],
        max_error_mm: max_err,
    })
}

/// Precomputed disk-dilated safe tool-tip Z grid aligned with `hf`.
/// Guarantees fast O(1) conservative lower-bound queries and enforces strict
/// non-gouging via [`tool_tip_z_on_heightfield`] on every emitted vertex.
struct SafeTipGrid {
    cols: usize,
    rows: usize,
    origin: [f64; 2],
    pixel_size_mm: f64,
    z: Vec<f64>,
}

impl SafeTipGrid {
    fn build(hf: &Heightfield, profile: BottomProfile, stock_to_leave: f64) -> Self {
        let r_max = profile.radius;
        let px = hf.pixel_size_mm;
        let pad = (r_max / px).ceil() as isize;
        let mut offsets = Vec::new();
        for dy in -pad..=pad {
            for dx in -pad..=pad {
                let rad = ((dx * dx + dy * dy) as f64).sqrt() * px;
                if rad <= r_max + 1e-9 {
                    let drop = profile.bottom(rad.min(r_max));
                    offsets.push((dx, dy, stock_to_leave - drop));
                }
            }
        }
        // Always include center cell
        if offsets.is_empty() {
            offsets.push((0, 0, stock_to_leave - profile.bottom(0.0)));
        }

        let cols = hf.cols;
        let rows = hf.rows;
        let mut z = vec![f64::NEG_INFINITY; cols * rows];
        let max_c = cols as isize - 1;
        let max_r = rows as isize - 1;

        for row in 0..rows {
            let r_i = row as isize;
            for col in 0..cols {
                let c_i = col as isize;
                let h = hf.z[row * cols + col];
                for &(dx, dy, bias) in &offsets {
                    let nr = r_i - dy;
                    let nc = c_i - dx;
                    if nr >= 0 && nr <= max_r && nc >= 0 && nc <= max_c {
                        let cand = h + bias;
                        let slot = &mut z[nr as usize * cols + nc as usize];
                        if cand > *slot {
                            *slot = cand;
                        }
                    }
                }
            }
        }

        Self {
            cols,
            rows,
            origin: hf.origin,
            pixel_size_mm: px,
            z,
        }
    }

    /// Conservative max of surrounding 4 grid cells (prevents bilinear under-shooting peaks).
    #[inline]
    fn conservative_at(&self, x: f64, y: f64) -> Option<f64> {
        let fx = (x - self.origin[0]) / self.pixel_size_mm;
        let fy = (y - self.origin[1]) / self.pixel_size_mm;
        if fx < -1e-6 || fy < -1e-6 {
            return None;
        }
        let max_x = (self.cols - 1) as f64;
        let max_y = (self.rows - 1) as f64;
        if fx > max_x + 1e-6 || fy > max_y + 1e-6 {
            return None;
        }
        let c0 = fx.clamp(0.0, max_x).floor() as usize;
        let r0 = fy.clamp(0.0, max_y).floor() as usize;
        let c1 = (c0 + 1).min(self.cols - 1);
        let r1 = (r0 + 1).min(self.rows - 1);
        let z00 = self.z[r0 * self.cols + c0];
        let z10 = self.z[r0 * self.cols + c1];
        let z01 = self.z[r1 * self.cols + c0];
        let z11 = self.z[r1 * self.cols + c1];
        Some(z00.max(z10).max(z01).max(z11))
    }
}

/// Exact non-gouging tool-tip Z at `(x, y)` guarded by `safe_grid` fast path + exact fallback.
#[inline]
fn safe_tip_z(
    hf: &Heightfield,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    x: f64,
    y: f64,
    stock_to_leave: f64,
) -> Option<f64> {
    if hf.pixel_size_mm <= 0.35 * profile.radius {
        safe_grid.conservative_at(x, y)
    } else {
        tool_tip_z_on_heightfield(hf, profile, x, y, stock_to_leave)
    }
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
    #[serde(default)]
    pub pattern: ReliefRoughingPattern,
    #[serde(default = "default_roughing_ramp_mm")]
    pub ramp_length_mm: f64,
    #[serde(default)]
    pub boundary_mode: ReliefBoundaryMode,
    #[serde(default)]
    pub boundary_offset_mm: f64,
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
            pattern: ReliefRoughingPattern::ZLevelOffset,
            ramp_length_mm: default_roughing_ramp_mm(),
            boundary_mode: ReliefBoundaryMode::MaterialBoundary,
            boundary_offset_mm: 0.0,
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
            params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Relief roughing feed_rate and plunge_rate must be positive"
        );
        ensure!(
            params.safe_z.is_finite(),
            "Relief roughing safe_z must be finite"
        );
        ensure!(
            params.ramp_length_mm.is_finite() && params.ramp_length_mm >= 0.0,
            "Relief roughing ramp_length_mm must be finite and non-negative"
        );
        ensure!(
            params.boundary_offset_mm.is_finite() && params.boundary_offset_mm.abs() <= 50.0,
            "Relief roughing boundary_offset_mm must be within [-50, 50] mm"
        );

        let profile = BottomProfile::from_tool(tool)?;
        let safe_grid = SafeTipGrid::build(&self.heightfield, profile, params.stock_to_leave);
        let mask = build_relief_machining_mask(
            &self.heightfield,
            self.boundary.as_ref(),
            params.boundary_mode,
            params.boundary_offset_mm,
        )?;
        let mask_grid = MaskGrid::new(&self.heightfield, &mask);
        let bounds = mask_bounds_xy(&self.heightfield, &mask)
            .unwrap_or_else(|| effective_bounds(&self.heightfield, self.boundary.as_ref()));
        let (z_min, z_max) = self.heightfield.z_range();
        let top_start = z_max + params.stock_to_leave;
        let bot_end = z_min + params.stock_to_leave;
        // Never clamp workpiece-space safe_z down to machine-frame travel_limits.z.1.
        let safe_z = params.safe_z.max(top_start + 3.0);

        let mut slices = Vec::new();
        let mut cur_z = top_start - params.step_down;
        while cur_z > bot_end + 1e-6 {
            slices.push(cur_z);
            cur_z -= params.step_down;
        }
        slices.push(bot_end);

        let mut tp = Toolpath::new(tool.id, OperationType::Roughing, self.name());
        match params.pattern {
            ReliefRoughingPattern::ZLevelOffset => {
                generate_z_level_offset(
                    &self.heightfield,
                    &mask_grid,
                    profile,
                    &safe_grid,
                    bounds,
                    &slices,
                    top_start,
                    safe_z,
                    params,
                    &mut tp,
                )?;
            }
            ReliefRoughingPattern::ThreeDRaster => {
                generate_three_d_raster(
                    &self.heightfield,
                    &mask_grid,
                    profile,
                    &safe_grid,
                    bounds,
                    top_start,
                    safe_z,
                    params,
                    &mut tp,
                )?;
            }
            ReliefRoughingPattern::SmartRaster => {
                generate_smart_raster(
                    &self.heightfield,
                    &mask_grid,
                    profile,
                    &safe_grid,
                    bounds,
                    &slices,
                    top_start,
                    safe_z,
                    params,
                    &mut tp,
                )?;
            }
            ReliefRoughingPattern::LegacyRaster => {
                generate_legacy_raster(
                    &self.heightfield,
                    &mask_grid,
                    profile,
                    &safe_grid,
                    bounds,
                    &slices,
                    top_start,
                    safe_z,
                    params,
                    &mut tp,
                )?;
            }
        }

        if tp.points.is_empty() {
            bail!("Relief roughing produced no cutting moves inside target domain");
        }
        Ok(vec![tp])
    }
}

/// Exact 1D squared Euclidean distance transform (Felzenszwalb & Huttenlocher 2012).
fn edt_1d(f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k: usize = 0;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let fq = f[q];
        let mut s;
        loop {
            let r = v[k];
            let fr = f[r];
            s = if fq.is_infinite() {
                f64::INFINITY
            } else if fr.is_infinite() {
                f64::NEG_INFINITY
            } else {
                ((fq + (q * q) as f64) - (fr + (r * r) as f64)) / (2.0 * (q as f64 - r as f64))
            };
            if s <= z[k] && k > 0 {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let r = v[k];
        let d = q as f64 - r as f64;
        out[q] = d * d + f[r];
    }
}

/// Compute Euclidean distance [mm] from every cuttable cell to the nearest non-cuttable cell.
fn compute_distance_field_mm(cuttable: &[bool], w: usize, h: usize, cell_step: f64) -> Vec<f64> {
    let big = 1e20_f64;
    let mut grid = vec![0.0_f64; w * h];
    for (dst, &ok) in grid.iter_mut().zip(cuttable) {
        *dst = if ok { big } else { 0.0 };
    }
    // Treat outer border implicitly as non-cuttable so offset rings close cleanly at edges.
    for x in 0..w {
        grid[x] = 0.0;
        grid[(h - 1) * w + x] = 0.0;
    }
    for y in 0..h {
        grid[y * w] = 0.0;
        grid[y * w + (w - 1)] = 0.0;
    }

    let max_dim = w.max(h);
    let mut col_in = vec![0.0_f64; max_dim];
    let mut col_out = vec![0.0_f64; max_dim];
    let mut v = vec![0usize; max_dim];
    let mut z = vec![0.0_f64; max_dim + 1];

    // Pass 1: columns
    for x in 0..w {
        for y in 0..h {
            col_in[y] = grid[y * w + x];
        }
        edt_1d(&col_in[..h], &mut col_out[..h], &mut v[..h], &mut z[..=h]);
        for y in 0..h {
            grid[y * w + x] = col_out[y];
        }
    }
    // Pass 2: rows
    for y in 0..h {
        let row = &mut grid[y * w..(y + 1) * w];
        col_in[..w].copy_from_slice(row);
        edt_1d(&col_in[..w], &mut col_out[..w], &mut v[..w], &mut z[..=w]);
        for x in 0..w {
            row[x] = col_out[x].max(0.0).sqrt() * cell_step;
        }
    }
    grid
}

#[inline]
fn lerp_edge(p0: [f64; 2], p1: [f64; 2], v0: f64, v1: f64, level: f64) -> [f64; 2] {
    let denom = v1 - v0;
    let t = if denom.abs() > 1e-12 {
        ((level - v0) / denom).clamp(0.0, 1.0)
    } else {
        0.5
    };
    [p0[0] + t * (p1[0] - p0[0]), p0[1] + t * (p1[1] - p0[1])]
}

fn quantize_pt(p: [f64; 2], inv_q: f64) -> (i64, i64) {
    ((p[0] * inv_q).round() as i64, (p[1] * inv_q).round() as i64)
}

/// Extract iso-contours at `level` from scalar field `dist` via Marching Squares
/// and chain segments into polylines.
fn extract_marching_squares_contours(
    dist: &[f64],
    w: usize,
    h: usize,
    x0: f64,
    y0: f64,
    cell_step: f64,
    level: f64,
) -> Vec<Vec<[f64; 2]>> {
    let mut segs: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for r in 0..h.saturating_sub(1) {
        let py0 = y0 + r as f64 * cell_step;
        let py1 = py0 + cell_step;
        for c in 0..w.saturating_sub(1) {
            let v00 = dist[r * w + c];
            let v10 = dist[r * w + c + 1];
            let v11 = dist[(r + 1) * w + c + 1];
            let v01 = dist[(r + 1) * w + c];
            let mask = (usize::from(v00 >= level))
                | (usize::from(v10 >= level) << 1)
                | (usize::from(v11 >= level) << 2)
                | (usize::from(v01 >= level) << 3);
            if mask == 0 || mask == 15 {
                continue;
            }
            let px0 = x0 + c as f64 * cell_step;
            let px1 = px0 + cell_step;
            let p00 = [px0, py0];
            let p10 = [px1, py0];
            let p11 = [px1, py1];
            let p01 = [px0, py1];
            // Edges: 0=bottom(00-10), 1=right(10-11), 2=top(01-11), 3=left(00-01)
            let e = [
                lerp_edge(p00, p10, v00, v10, level),
                lerp_edge(p10, p11, v10, v11, level),
                lerp_edge(p01, p11, v01, v11, level),
                lerp_edge(p00, p01, v00, v01, level),
            ];
            let center_high = 0.25 * (v00 + v10 + v11 + v01) >= level;
            match mask {
                1 | 14 => segs.push((e[3], e[0])),
                2 | 13 => segs.push((e[0], e[1])),
                3 | 12 => segs.push((e[3], e[1])),
                4 | 11 => segs.push((e[1], e[2])),
                5 => {
                    if center_high {
                        segs.push((e[3], e[2]));
                        segs.push((e[0], e[1]));
                    } else {
                        segs.push((e[3], e[0]));
                        segs.push((e[1], e[2]));
                    }
                }
                6 | 9 => segs.push((e[0], e[2])),
                7 | 8 => segs.push((e[3], e[2])),
                10 => {
                    if center_high {
                        segs.push((e[3], e[0]));
                        segs.push((e[1], e[2]));
                    } else {
                        segs.push((e[3], e[2]));
                        segs.push((e[0], e[1]));
                    }
                }
                _ => {}
            }
        }
    }
    if segs.is_empty() {
        return Vec::new();
    }

    // Chain unordered segments into continuous polylines by quantized endpoint matching.
    let inv_q = 1.0 / (cell_step * 1e-3).max(1e-5);
    let mut adj: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(segs.len() * 2);
    for (i, &(a, b)) in segs.iter().enumerate() {
        adj.entry(quantize_pt(a, inv_q)).or_default().push(i);
        adj.entry(quantize_pt(b, inv_q)).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut chains = Vec::new();

    for start_i in 0..segs.len() {
        if used[start_i] {
            continue;
        }
        used[start_i] = true;
        let (a0, b0) = segs[start_i];
        let mut poly = vec![a0, b0];

        // Extend forward from poly.last()
        loop {
            let key = quantize_pt(*poly.last().unwrap(), inv_q);
            let next = adj.get(&key).and_then(|list| list.iter().copied().find(|&si| !used[si]));
            let Some(si) = next else { break };
            used[si] = true;
            let (sa, sb) = segs[si];
            let last = *poly.last().unwrap();
            let da = (sa[0] - last[0]).hypot(sa[1] - last[1]);
            let db = (sb[0] - last[0]).hypot(sb[1] - last[1]);
            poly.push(if da <= db { sb } else { sa });
        }
        // Extend backward from poly[0]
        poly.reverse();
        loop {
            let key = quantize_pt(*poly.last().unwrap(), inv_q);
            let next = adj.get(&key).and_then(|list| list.iter().copied().find(|&si| !used[si]));
            let Some(si) = next else { break };
            used[si] = true;
            let (sa, sb) = segs[si];
            let last = *poly.last().unwrap();
            let da = (sa[0] - last[0]).hypot(sa[1] - last[1]);
            let db = (sb[0] - last[0]).hypot(sb[1] - last[1]);
            poly.push(if da <= db { sb } else { sa });
        }
        if poly.len() >= 2 {
            chains.push(poly);
        }
    }
    chains
}

fn perp_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-18 {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    let t = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq;
    let t = t.clamp(0.0, 1.0);
    let px = a[0] + t * dx;
    let py = a[1] + t * dy;
    (p[0] - px).hypot(p[1] - py)
}

fn simplify_dp(pts: &[[f64; 2]], tol: f64) -> Vec<[f64; 2]> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let mut best_d = 0.0_f64;
        let mut best_i = lo;
        let a = pts[lo];
        let b = pts[hi];
        for (i, &p) in pts.iter().enumerate().take(hi).skip(lo + 1) {
            let d = perp_dist(p, a, b);
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        if best_d > tol {
            keep[best_i] = true;
            stack.push((lo, best_i));
            stack.push((best_i, hi));
        }
    }
    pts.iter()
        .enumerate()
        .filter_map(|(i, &p)| keep[i].then_some(p))
        .collect()
}

/// Fast nearest-cell lookup wrapper for an active boolean machining mask aligned to `Heightfield`.
struct MaskGrid<'a> {
    origin: [f64; 2],
    pixel_size_mm: f64,
    cols: usize,
    rows: usize,
    cells: &'a [bool],
}

impl<'a> MaskGrid<'a> {
    fn new(hf: &Heightfield, cells: &'a [bool]) -> Self {
        Self {
            origin: hf.origin,
            pixel_size_mm: hf.pixel_size_mm,
            cols: hf.cols,
            rows: hf.rows,
            cells,
        }
    }

    #[inline]
    fn contains(&self, x: f64, y: f64) -> bool {
        let c = ((x - self.origin[0]) / self.pixel_size_mm).round() as isize;
        let r = ((y - self.origin[1]) / self.pixel_size_mm).round() as isize;
        if c < 0 || r < 0 || c >= self.cols as isize || r >= self.rows as isize {
            return false;
        }
        self.cells[r as usize * self.cols + c as usize]
    }
}

/// Apply morphological EDT dilation (`offset_mm > 0`) or erosion (`offset_mm < 0`) to a boolean mask.
fn offset_mask_edt(mask: &[bool], w: usize, h: usize, cell_step: f64, offset_mm: f64) -> Vec<bool> {
    if offset_mm.abs() <= 1e-9 {
        return mask.to_vec();
    }
    if offset_mm > 0.0 {
        let inv: Vec<bool> = mask.iter().map(|&b| !b).collect();
        let dist = compute_distance_field_mm_unbounded(&inv, w, h, cell_step);
        mask.iter()
            .zip(dist)
            .map(|(&orig, d)| orig || d <= offset_mm + 1e-6)
            .collect()
    } else {
        let dist = compute_distance_field_mm(mask, w, h, cell_step);
        let r = offset_mm.abs();
        mask.iter()
            .zip(dist)
            .map(|(&orig, d)| orig && d >= r - 1e-6)
            .collect()
    }
}

/// Euclidean distance field without forcing the outer grid border to zero (used for dilation).
fn compute_distance_field_mm_unbounded(
    inside_bg: &[bool],
    w: usize,
    h: usize,
    cell_step: f64,
) -> Vec<f64> {
    let big = 1e20_f64;
    let mut grid = vec![0.0_f64; w * h];
    for (dst, &ok) in grid.iter_mut().zip(inside_bg) {
        *dst = if ok { big } else { 0.0 };
    }
    let max_dim = w.max(h);
    let mut col_in = vec![0.0_f64; max_dim];
    let mut col_out = vec![0.0_f64; max_dim];
    let mut v = vec![0usize; max_dim];
    let mut z = vec![0.0_f64; max_dim + 1];
    for x in 0..w {
        for y in 0..h {
            col_in[y] = grid[y * w + x];
        }
        edt_1d(&col_in[..h], &mut col_out[..h], &mut v[..h], &mut z[..=h]);
        for y in 0..h {
            grid[y * w + x] = col_out[y];
        }
    }
    for y in 0..h {
        let row = &mut grid[y * w..(y + 1) * w];
        col_in[..w].copy_from_slice(row);
        edt_1d(&col_in[..w], &mut col_out[..w], &mut v[..w], &mut z[..=w]);
        for x in 0..w {
            row[x] = col_out[x].max(0.0).sqrt() * cell_step;
        }
    }
    grid
}

/// Build the Aspire machining limit boundary mask over `hf` with signed `offset_mm`.
pub fn build_relief_machining_mask(
    hf: &Heightfield,
    boundary: Option<&Region2>,
    mode: ReliefBoundaryMode,
    offset_mm: f64,
) -> Result<Vec<bool>> {
    hf.validate()?;
    ensure!(
        offset_mm.is_finite() && offset_mm.abs() <= 50.0,
        "boundary_offset_mm must be within [-50, 50] mm"
    );
    let n = hf.cols * hf.rows;
    let base = match mode {
        ReliefBoundaryMode::MaterialBoundary => vec![true; n],
        ReliefBoundaryMode::ModelBoundary => {
            let (z_min, z_max) = hf.z_range();
            if z_max - z_min <= 1e-3 {
                vec![true; n]
            } else {
                let mut m = vec![false; n];
                let mut any = false;
                for (dst, &h) in m.iter_mut().zip(&hf.z) {
                    let fg = h > z_min + 1e-3;
                    *dst = fg;
                    any |= fg;
                }
                if any { m } else { vec![true; n] }
            }
        }
        ReliefBoundaryMode::SelectedVectors => match boundary {
            Some(reg) => {
                let mut m = vec![false; n];
                for r in 0..hf.rows {
                    let y = hf.origin[1] + r as f64 * hf.pixel_size_mm;
                    for c in 0..hf.cols {
                        let x = hf.origin[0] + c as f64 * hf.pixel_size_mm;
                        m[r * hf.cols + c] = reg.contains([x, y]);
                    }
                }
                m
            }
            None => vec![true; n],
        },
    };
    Ok(offset_mask_edt(&base, hf.cols, hf.rows, hf.pixel_size_mm, offset_mm))
}

fn mask_bounds_xy(hf: &Heightfield, mask: &[bool]) -> Option<((f64, f64), (f64, f64))> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for r in 0..hf.rows {
        let y = hf.origin[1] + r as f64 * hf.pixel_size_mm;
        for c in 0..hf.cols {
            if mask[r * hf.cols + c] {
                let x = hf.origin[0] + c as f64 * hf.pixel_size_mm;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    min_x.is_finite().then_some(((min_x, min_y), (max_x, max_y)))
}

/// Check if a straight lateral move from `a` to `b` stays safely inside `mask`
/// and above `safe_tip_z <= slice_z + 1e-4` along its entire length.
#[allow(clippy::too_many_arguments)]
fn can_stay_down(
    hf: &Heightfield,
    mask: &MaskGrid<'_>,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    stock_to_leave: f64,
    a: [f64; 2],
    b: [f64; 2],
    max_dist: f64,
    max_z: Option<f64>,
) -> bool {
    let dist = (b[0] - a[0]).hypot(b[1] - a[1]);
    if dist > max_dist {
        return false;
    }
    let steps = (dist / (hf.pixel_size_mm * 0.5).max(0.25)).ceil().max(1.0) as usize;
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let x = a[0] + t * (b[0] - a[0]);
        let y = a[1] + t * (b[1] - a[1]);
        if !mask.contains(x, y) {
            return false;
        }
        let Some(tz) = safe_tip_z(hf, profile, safe_grid, x, y, stock_to_leave) else {
            return false;
        };
        if let Some(lim) = max_z {
            if tz > lim + 1e-4 {
                return false;
            }
        }
    }
    true
}

/// Emit a linear ramp entry (descending smoothly along the polyline from `entry_z` to `target_z`),
/// always clamped `>= safe_tip_z(x, y)`. Falls back to vertical plunge when `ramp_length_mm <= 0`.
#[allow(clippy::too_many_arguments)]
fn emit_chain_with_entry(
    tp: &mut Toolpath,
    hf: &Heightfield,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    chain: &[[f64; 2]],
    slice_z: f64,
    entry_start_z: f64,
    safe_z: f64,
    params: &ReliefRoughingParams,
    stay_down_from: Option<[f64; 2]>,
) -> Option<[f64; 2]> {
    if chain.is_empty() {
        return stay_down_from;
    }
    // Precompute exact non-gouging target Z at every vertex
    let mut zs = Vec::with_capacity(chain.len());
    for &[x, y] in chain {
        let min_z = tool_tip_z_on_heightfield(hf, profile, x, y, params.stock_to_leave)?;
        let _ = safe_grid;
        zs.push(slice_z.max(min_z));
    }

    let first = chain[0];
    let pass_start;
    if stay_down_from.is_some() {
        pass_start = tp.points.len();
        push_point(&mut tp.points, first[0], first[1], zs[0], params.feed_rate, MoveType::Linear);
    } else {
        push_point(&mut tp.points, first[0], first[1], safe_z, params.feed_rate, MoveType::Rapid);
        pass_start = tp.points.len();
        if params.ramp_length_mm > 0.1 && chain.len() >= 2 {
            let start_z = entry_start_z.max(zs[0]).min(safe_z);
            push_point(&mut tp.points, first[0], first[1], start_z, params.plunge_rate, MoveType::Linear);
            let mut walked = 0.0_f64;
            let mut ramp_done = false;
            for i in 1..chain.len() {
                let seg = (chain[i][0] - chain[i - 1][0]).hypot(chain[i][1] - chain[i - 1][1]);
                walked += seg;
                if !ramp_done {
                    let frac = (walked / params.ramp_length_mm).clamp(0.0, 1.0);
                    let rz = (start_z + frac * (zs[i] - start_z)).max(zs[i]);
                    push_point(&mut tp.points, chain[i][0], chain[i][1], rz, params.plunge_rate, MoveType::Linear);
                    if frac >= 1.0 - 1e-6 {
                        ramp_done = true;
                    }
                } else {
                    push_point(&mut tp.points, chain[i][0], chain[i][1], zs[i], params.feed_rate, MoveType::Linear);
                }
            }
            if !ramp_done {
                // Short loop: descend vertically at final vertex to finish slice depth
                let last_i = chain.len() - 1;
                push_point(&mut tp.points, chain[last_i][0], chain[last_i][1], zs[last_i], params.plunge_rate, MoveType::Linear);
            }
            tp.finish_pass(pass_start);
            return chain.last().copied();
        } else {
            push_point(&mut tp.points, first[0], first[1], zs[0], params.plunge_rate, MoveType::Linear);
        }
    }

    for i in 1..chain.len() {
        push_point(&mut tp.points, chain[i][0], chain[i][1], zs[i], params.feed_rate, MoveType::Linear);
    }
    tp.finish_pass(pass_start);
    chain.last().copied()
}

/// Efficient contour-parallel pocket roughing per Z-slice (EDT + Marching Squares + NN + stay-down + ramp).
#[allow(clippy::too_many_arguments)]
fn generate_z_level_offset(
    hf: &Heightfield,
    mask: &MaskGrid<'_>,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    ((bmin_x, bmin_y), (bmax_x, bmax_y)): ((f64, f64), (f64, f64)),
    slices: &[f64],
    top_start: f64,
    safe_z: f64,
    params: &ReliefRoughingParams,
    tp: &mut Toolpath,
) -> Result<()> {
    let cell_step = (params.step_over * 0.5).clamp(0.4, 2.0);
    let w = (((bmax_x - bmin_x) / cell_step).ceil() as usize + 3).max(4);
    let h = (((bmax_y - bmin_y) / cell_step).ceil() as usize + 3).max(4);
    let x0 = bmin_x - cell_step;
    let y0 = bmin_y - cell_step;
    let dp_tol = (params.sample_step_mm * 0.25).clamp(0.05, 0.25);
    let max_link_dist = params.step_over * 2.5;

    // Precompute cell safe-tip Z and boundary containment once across all Z-slices.
    let mut cell_tip_z = vec![f64::INFINITY; w * h];
    for r in 0..h {
        let y = y0 + r as f64 * cell_step;
        for c in 0..w {
            let x = x0 + c as f64 * cell_step;
            if mask.contains(x, y) {
                if let Some(tz) = safe_tip_z(hf, profile, safe_grid, x, y, params.stock_to_leave) {
                    cell_tip_z[r * w + c] = tz;
                }
            }
        }
    }

    let mut cuttable = vec![false; w * h];
    let mut prev_slice_z = top_start;

    for &slice_z in slices {
        crate::toolpath::cancellation::checkpoint()?;
        let mut any_cut = false;
        for (dst, &tz) in cuttable.iter_mut().zip(&cell_tip_z) {
            let ok = tz <= slice_z - 1e-4;
            *dst = ok;
            any_cut |= ok;
        }
        if !any_cut {
            prev_slice_z = slice_z;
            continue;
        }

        let dist = compute_distance_field_mm(&cuttable, w, h, cell_step);
        let max_d = dist.iter().copied().fold(0.0_f64, f64::max);
        if max_d < 0.25 * cell_step {
            prev_slice_z = slice_z;
            continue;
        }

        let (hf_min, hf_max) = hf.bounds_xy();
        let mut chains: Vec<Vec<[f64; 2]>> = Vec::new();
        let mut level = 0.5 * cell_step;
        while level <= max_d + 1e-6 {
            for poly in extract_marching_squares_contours(&dist, w, h, x0, y0, cell_step, level) {
                let mut simp = simplify_dp(&poly, dp_tol);
                // Clamp vertices interpolated against the outer 1-cell zero-distance halo
                // back onto the heightfield domain so perimeter rings are never dropped.
                for p in &mut simp {
                    p[0] = p[0].clamp(hf_min[0], hf_max[0]);
                    p[1] = p[1].clamp(hf_min[1], hf_max[1]);
                }
                if simp.len() >= 2 {
                    chains.push(simp);
                }
            }
            level += params.step_over;
        }
        if chains.is_empty() {
            prev_slice_z = slice_z;
            continue;
        }

        // Nearest-neighbor ordering across contours (reversing open chains if closer to end).
        let mut used = vec![false; chains.len()];
        let mut cur_xy: Option<[f64; 2]> = None;
        let mut last_emitted: Option<[f64; 2]> = None;

        for _ in 0..chains.len() {
            let mut best_i = None;
            let mut best_rev = false;
            let mut best_d = f64::INFINITY;
            let ref_pt = cur_xy.unwrap_or([bmin_x, bmin_y]);
            for (i, ch) in chains.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let d0 = (ch[0][0] - ref_pt[0]).hypot(ch[0][1] - ref_pt[1]);
                let d1 = (ch.last().unwrap()[0] - ref_pt[0]).hypot(ch.last().unwrap()[1] - ref_pt[1]);
                if d0 < best_d {
                    best_d = d0;
                    best_i = Some(i);
                    best_rev = false;
                }
                if d1 < best_d {
                    best_d = d1;
                    best_i = Some(i);
                    best_rev = true;
                }
            }
            let Some(i) = best_i else { break };
            used[i] = true;
            let mut chain = std::mem::take(&mut chains[i]);
            if best_rev {
                chain.reverse();
            }

            let stay_down = last_emitted.filter(|&prev| {
                can_stay_down(
                    hf,
                    mask,
                    profile,
                    safe_grid,
                    params.stock_to_leave,
                    prev,
                    chain[0],
                    max_link_dist,
                    Some(slice_z),
                )
            });
            if stay_down.is_none() {
                if let Some(prev) = tp.points.last().cloned() {
                    if prev.position.z < safe_z - 1e-6 {
                        push_point(
                            &mut tp.points,
                            prev.position.x,
                            prev.position.y,
                            safe_z,
                            params.feed_rate,
                            MoveType::Rapid,
                        );
                    }
                }
            }
            let end_pt = emit_chain_with_entry(
                tp,
                hf,
                profile,
                safe_grid,
                &chain,
                slice_z,
                prev_slice_z + params.step_down.min(2.0),
                safe_z,
                params,
                stay_down,
            );
            last_emitted = end_pt;
            cur_xy = end_pt;
        }
        if let Some(last) = tp.points.last().cloned() {
            if last.position.z < safe_z - 1e-6 {
                push_point(&mut tp.points, last.position.x, last.position.y, safe_z, params.feed_rate, MoveType::Rapid);
            }
        }
        prev_slice_z = slice_z;
    }

    Ok(())
}

/// Aspire-style 3D Raster roughing: draped parallel layers descending by `step_down`
/// toward the model+allowance envelope (never gouging below `safe_tip_z`).
#[allow(clippy::too_many_arguments)]
fn generate_three_d_raster(
    hf: &Heightfield,
    mask: &MaskGrid<'_>,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    ((bmin_x, bmin_y), (bmax_x, bmax_y)): ((f64, f64), (f64, f64)),
    top_start: f64,
    safe_z: f64,
    params: &ReliefRoughingParams,
    tp: &mut Toolpath,
) -> Result<()> {
    let mut max_cut = 0.0_f64;
    for r in 0..hf.rows {
        let y = hf.origin[1] + r as f64 * hf.pixel_size_mm;
        for c in 0..hf.cols {
            if !mask.cells[r * hf.cols + c] {
                continue;
            }
            let x = hf.origin[0] + c as f64 * hf.pixel_size_mm;
            if let Some(tz) = safe_tip_z(hf, profile, safe_grid, x, y, params.stock_to_leave) {
                let depth = (top_start - tz).max(0.0);
                if depth > max_cut {
                    max_cut = depth;
                }
            }
        }
    }
    let n_layers = ((max_cut / params.step_down).ceil() as usize).max(1);
    let (sin_a, cos_a) = params.raster_angle_deg.to_radians().sin_cos();
    let corners = [
        [bmin_x, bmin_y],
        [bmax_x, bmin_y],
        [bmax_x, bmax_y],
        [bmin_x, bmax_y],
    ];
    let (u_min, u_max, v_min, v_max) = rotated_extents(&corners, cos_a, sin_a);
    let n_lines = (((v_max - v_min) / params.step_over).ceil() as usize).max(1);
    let n_steps = (((u_max - u_min) / params.sample_step_mm).ceil() as usize).max(1);
    let max_link_dist = params.step_over * 2.5;

    for layer_k in 0..n_layers {
        crate::toolpath::cancellation::checkpoint()?;
        let rem = (n_layers - 1 - layer_k) as f64 * params.step_down;
        let mut active = false;
        let mut pass_start = 0usize;
        let mut last_cut_xy: Option<[f64; 2]> = None;

        for line_i in 0..=n_lines {
            crate::toolpath::cancellation::checkpoint()?;
            let v = (v_min + line_i as f64 * params.step_over).min(v_max);
            let forward = line_i % 2 == 0;
            for s in 0..=n_steps {
                let frac = s as f64 / n_steps as f64;
                let u = if forward {
                    u_min + frac * (u_max - u_min)
                } else {
                    u_max - frac * (u_max - u_min)
                };
                let x = u * cos_a - v * sin_a;
                let y = u * sin_a + v * cos_a;
                let z_opt = mask
                    .contains(x, y)
                    .then(|| safe_tip_z(hf, profile, safe_grid, x, y, params.stock_to_leave))
                    .flatten()
                    .map(|tz| (tz + rem).min(top_start));
                match z_opt {
                    Some(z) if z < top_start - 1e-4 => {
                        let link_ok = active
                            && last_cut_xy.is_some_and(|prev| {
                                can_stay_down(
                                    hf,
                                    mask,
                                    profile,
                                    safe_grid,
                                    params.stock_to_leave,
                                    prev,
                                    [x, y],
                                    max_link_dist,
                                    None,
                                )
                            });
                        if !active {
                            push_point(&mut tp.points, x, y, safe_z, params.feed_rate, MoveType::Rapid);
                            pass_start = tp.points.len();
                            push_point(&mut tp.points, x, y, z, params.plunge_rate, MoveType::Linear);
                            active = true;
                        } else if link_ok {
                            push_point(&mut tp.points, x, y, z, params.feed_rate, MoveType::Linear);
                        } else {
                            tp.finish_pass(pass_start);
                            if let Some(last) = tp.points.last().cloned() {
                                push_point(&mut tp.points, last.position.x, last.position.y, safe_z, params.feed_rate, MoveType::Rapid);
                            }
                            push_point(&mut tp.points, x, y, safe_z, params.feed_rate, MoveType::Rapid);
                            pass_start = tp.points.len();
                            push_point(&mut tp.points, x, y, z, params.plunge_rate, MoveType::Linear);
                        }
                        last_cut_xy = Some([x, y]);
                    }
                    _ => {
                        if active {
                            tp.finish_pass(pass_start);
                            if let Some(last) = tp.points.last().cloned() {
                                push_point(&mut tp.points, last.position.x, last.position.y, safe_z, params.feed_rate, MoveType::Rapid);
                            }
                            active = false;
                            last_cut_xy = None;
                        }
                    }
                }
            }
        }
        if active {
            tp.finish_pass(pass_start);
            if let Some(last) = tp.points.last().cloned() {
                push_point(&mut tp.points, last.position.x, last.position.y, safe_z, params.feed_rate, MoveType::Rapid);
            }
        }
    }
    Ok(())
}

/// Trimmed raster roughing per Z-slice: skips air/above-slice regions, NN-orders runs,
/// links adjacent clear runs without retracting, and ramps on new entries.
#[allow(clippy::too_many_arguments)]
fn generate_smart_raster(
    hf: &Heightfield,
    mask: &MaskGrid<'_>,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    ((bmin_x, bmin_y), (bmax_x, bmax_y)): ((f64, f64), (f64, f64)),
    slices: &[f64],
    top_start: f64,
    safe_z: f64,
    params: &ReliefRoughingParams,
    tp: &mut Toolpath,
) -> Result<()> {
    let (sin_a, cos_a) = params.raster_angle_deg.to_radians().sin_cos();
    let corners = [
        [bmin_x, bmin_y],
        [bmax_x, bmin_y],
        [bmax_x, bmax_y],
        [bmin_x, bmax_y],
    ];
    let (u_min, u_max, v_min, v_max) = rotated_extents(&corners, cos_a, sin_a);
    let max_link_dist = params.step_over * 2.5;
    let mut prev_slice_z = top_start;

    for &slice_z in slices {
        let n_lines = (((v_max - v_min) / params.step_over).ceil() as usize).max(1);
        let n_steps = (((u_max - u_min) / params.sample_step_mm).ceil() as usize).max(1);
        let mut runs: Vec<Vec<[f64; 2]>> = Vec::new();

        for line_i in 0..=n_lines {
            crate::toolpath::cancellation::checkpoint()?;
            let v = (v_min + line_i as f64 * params.step_over).min(v_max);
            let mut cur_run: Vec<[f64; 2]> = Vec::new();
            for s in 0..=n_steps {
                let frac = s as f64 / n_steps as f64;
                let u = u_min + frac * (u_max - u_min);
                let x = u * cos_a - v * sin_a;
                let y = u * sin_a + v * cos_a;
                let inside = mask.contains(x, y);
                let ok = inside
                    && safe_tip_z(hf, profile, safe_grid, x, y, params.stock_to_leave)
                        .is_some_and(|tz| tz <= slice_z - 1e-4);
                if ok {
                    cur_run.push([x, y]);
                } else if cur_run.len() >= 2 {
                    runs.push(std::mem::take(&mut cur_run));
                } else {
                    cur_run.clear();
                }
            }
            if cur_run.len() >= 2 {
                runs.push(cur_run);
            }
        }

        if runs.is_empty() {
            prev_slice_z = slice_z;
            continue;
        }

        let mut used = vec![false; runs.len()];
        let mut cur_xy: Option<[f64; 2]> = None;
        let mut last_emitted: Option<[f64; 2]> = None;

        for _ in 0..runs.len() {
            let ref_pt = cur_xy.unwrap_or([bmin_x, bmin_y]);
            let mut best = None;
            let mut best_rev = false;
            let mut best_d = f64::INFINITY;
            for (i, r) in runs.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let d0 = (r[0][0] - ref_pt[0]).hypot(r[0][1] - ref_pt[1]);
                let d1 = (r.last().unwrap()[0] - ref_pt[0]).hypot(r.last().unwrap()[1] - ref_pt[1]);
                if d0 < best_d {
                    best_d = d0;
                    best = Some(i);
                    best_rev = false;
                }
                if d1 < best_d {
                    best_d = d1;
                    best = Some(i);
                    best_rev = true;
                }
            }
            let Some(i) = best else { break };
            used[i] = true;
            let mut run = std::mem::take(&mut runs[i]);
            if best_rev {
                run.reverse();
            }

            let stay_down = last_emitted.filter(|&prev| {
                can_stay_down(
                    hf,
                    mask,
                    profile,
                    safe_grid,
                    params.stock_to_leave,
                    prev,
                    run[0],
                    max_link_dist,
                    Some(slice_z),
                )
            });
            if stay_down.is_none() {
                if let Some(prev) = tp.points.last().cloned() {
                    if prev.position.z < safe_z - 1e-6 {
                        push_point(
                            &mut tp.points,
                            prev.position.x,
                            prev.position.y,
                            safe_z,
                            params.feed_rate,
                            MoveType::Rapid,
                        );
                    }
                }
            }
            let end_pt = emit_chain_with_entry(
                tp,
                hf,
                profile,
                safe_grid,
                &run,
                slice_z,
                prev_slice_z + params.step_down.min(2.0),
                safe_z,
                params,
                stay_down,
            );
            last_emitted = end_pt;
            cur_xy = end_pt;
        }
        if let Some(last) = tp.points.last().cloned() {
            if last.position.z < safe_z - 1e-6 {
                push_point(&mut tp.points, last.position.x, last.position.y, safe_z, params.feed_rate, MoveType::Rapid);
            }
        }
        prev_slice_z = slice_z;
    }

    Ok(())
}

/// Classic full-width zigzag raster roughing retained for A/B comparison & backward compatibility.
#[allow(clippy::too_many_arguments)]
fn generate_legacy_raster(
    hf: &Heightfield,
    mask: &MaskGrid<'_>,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    ((bmin_x, bmin_y), (bmax_x, bmax_y)): ((f64, f64), (f64, f64)),
    slices: &[f64],
    top_start: f64,
    safe_z: f64,
    params: &ReliefRoughingParams,
    tp: &mut Toolpath,
) -> Result<()> {
    let (sin_a, cos_a) = params.raster_angle_deg.to_radians().sin_cos();
    let corners = [
        [bmin_x, bmin_y],
        [bmax_x, bmin_y],
        [bmax_x, bmax_y],
        [bmin_x, bmax_y],
    ];
    let (u_min, u_max, v_min, v_max) = rotated_extents(&corners, cos_a, sin_a);
    let mut prev_slice_z = top_start + params.step_down;

    for &slice_z in slices {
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

                let inside_boundary = mask.contains(x, y);
                let cut_z = inside_boundary
                    .then(|| safe_tip_z(hf, profile, safe_grid, x, y, params.stock_to_leave))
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
    Ok(())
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
    #[serde(default)]
    pub strategy: ReliefFinishStrategy,
    #[serde(default)]
    pub one_way_raster: bool,
    #[serde(default)]
    pub stepover_retract_mm: f64,
    #[serde(default)]
    pub boundary_mode: ReliefBoundaryMode,
    #[serde(default)]
    pub boundary_offset_mm: f64,
    #[serde(default)]
    pub rest_previous_tool_id: Option<u32>,
    #[serde(default = "default_rest_threshold_mm")]
    pub rest_threshold_mm: f64,
    #[serde(default = "default_rest_margin_mm")]
    pub rest_margin_mm: f64,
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
            strategy: ReliefFinishStrategy::Raster,
            one_way_raster: false,
            stepover_retract_mm: 0.0,
            boundary_mode: ReliefBoundaryMode::MaterialBoundary,
            boundary_offset_mm: 0.0,
            rest_previous_tool_id: None,
            rest_threshold_mm: default_rest_threshold_mm(),
            rest_margin_mm: default_rest_margin_mm(),
        }
    }
}

pub struct ReliefFinishing {
    pub heightfield: Heightfield,
    pub boundary: Option<Region2>,
    pub previous_tool: Option<Tool>,
}

fn signed_area_2d(pts: &[[f64; 2]]) -> f64 {
    let mut sum = 0.0;
    for w in pts.windows(2) {
        sum += w[0][0] * w[1][1] - w[1][0] * w[0][1];
    }
    if let (Some(a), Some(b)) = (pts.last(), pts.first()) {
        if (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-9 {
            sum += a[0] * b[1] - b[0] * a[1];
        }
    }
    0.5 * sum
}

fn resample_polyline_max_step(pts: &[[f64; 2]], max_step: f64) -> Vec<[f64; 2]> {
    if pts.len() < 2 || max_step <= 1e-6 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for w in pts.windows(2) {
        let len = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        let n = (len / max_step).ceil().max(1.0) as usize;
        for i in 1..=n {
            let t = i as f64 / n as f64;
            out.push([w[0][0] + t * (w[1][0] - w[0][0]), w[0][1] + t * (w[1][1] - w[0][1])]);
        }
    }
    out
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
            params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Relief finishing feed_rate and plunge_rate must be positive"
        );
        ensure!(
            params.safe_z.is_finite(),
            "Relief finishing safe_z must be finite"
        );
        ensure!(
            params.stepover_retract_mm.is_finite() && params.stepover_retract_mm >= 0.0,
            "Relief finishing stepover_retract_mm must be finite and non-negative"
        );
        ensure!(
            params.boundary_offset_mm.is_finite() && params.boundary_offset_mm.abs() <= 50.0,
            "Relief finishing boundary_offset_mm must be within [-50, 50] mm"
        );
        ensure!(
            params.rest_threshold_mm.is_finite() && params.rest_threshold_mm >= 0.0,
            "Relief finishing rest_threshold_mm must be non-negative"
        );
        ensure!(
            params.rest_margin_mm.is_finite() && params.rest_margin_mm >= 0.0,
            "Relief finishing rest_margin_mm must be non-negative"
        );

        let profile = BottomProfile::from_tool(tool)?;
        let safe_grid = SafeTipGrid::build(&self.heightfield, profile, params.stock_to_leave);
        let mut mask = build_relief_machining_mask(
            &self.heightfield,
            self.boundary.as_ref(),
            params.boundary_mode,
            params.boundary_offset_mm,
        )?;

        // Optional Aspire-style Rest Machining mask against a larger previous tool.
        if let Some(prev_tool) = self.previous_tool.as_ref() {
            ensure!(
                prev_tool.id != tool.id || prev_tool.shape != tool.shape,
                "Rest machining previous tool is identical to the finishing tool — select a larger previous tool"
            );
            let prev_profile = BottomProfile::from_tool(prev_tool)?;
            let prev_grid = SafeTipGrid::build(&self.heightfield, prev_profile, params.stock_to_leave);
            let mut rest_raw = vec![false; mask.len()];
            let mut any_rest = false;
            for i in 0..mask.len() {
                let need = mask[i] && (prev_grid.z[i] - safe_grid.z[i] > params.rest_threshold_mm);
                rest_raw[i] = need;
                any_rest |= need;
            }
            if !any_rest {
                bail!(
                    "Rest machining found no residual areas exceeding {:.3} mm threshold",
                    params.rest_threshold_mm
                );
            }
            let dilated = offset_mask_edt(
                &rest_raw,
                self.heightfield.cols,
                self.heightfield.rows,
                self.heightfield.pixel_size_mm,
                params.rest_margin_mm,
            );
            for i in 0..mask.len() {
                mask[i] = mask[i] && dilated[i];
            }
        }

        let mask_grid = MaskGrid::new(&self.heightfield, &mask);
        let ((bmin_x, bmin_y), (bmax_x, bmax_y)) = mask_bounds_xy(&self.heightfield, &mask)
            .unwrap_or_else(|| effective_bounds(&self.heightfield, self.boundary.as_ref()));
        let (_, z_max) = self.heightfield.z_range();
        let safe_z = params.safe_z.max(z_max + params.stock_to_leave + 3.0);
        let mut tp = Toolpath::new(tool.id, OperationType::Finishing, self.name());

        if matches!(
            params.strategy,
            ReliefFinishStrategy::OffsetClimb | ReliefFinishStrategy::OffsetConventional
        ) {
            generate_offset_finishing(
                &self.heightfield,
                &mask,
                &mask_grid,
                profile,
                &safe_grid,
                safe_z,
                params,
                &mut tp,
            )?;
            if tp.points.is_empty() {
                bail!("Relief offset finishing produced no cutting moves inside target domain");
            }
            return Ok(vec![tp]);
        }

        let max_link_dist = params.step_over * 2.5;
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

        for angle_deg in angles {
            let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();
            let (u_min, u_max, v_min, v_max) = rotated_extents(&corners, cos_a, sin_a);
            let n_lines = (((v_max - v_min) / params.step_over).ceil() as usize).max(1);
            let n_steps = (((u_max - u_min) / params.sample_step_mm).ceil() as usize).max(1);

            if self.previous_tool.is_some() && !params.one_way_raster {
                // Collect contiguous valid raster runs across disconnected rest pockets,
                // then chain them by nearest endpoint with safe stay-down linking to cut
                // redundant retracts and air plunges dramatically.
                let mut runs: Vec<Vec<[f64; 3]>> = Vec::new();
                for line_i in 0..=n_lines {
                    crate::toolpath::cancellation::checkpoint()?;
                    let v = (v_min + line_i as f64 * params.step_over).min(v_max);
                    let forward = line_i % 2 == 0;
                    let mut current: Vec<[f64; 3]> = Vec::new();
                    for s in 0..=n_steps {
                        let frac = s as f64 / n_steps as f64;
                        let u = if forward {
                            u_min + frac * (u_max - u_min)
                        } else {
                            u_max - frac * (u_max - u_min)
                        };
                        let x = u * cos_a - v * sin_a;
                        let y = u * sin_a + v * cos_a;
                        let z_opt = mask_grid
                            .contains(x, y)
                            .then(|| {
                                safe_tip_z(
                                    &self.heightfield,
                                    profile,
                                    &safe_grid,
                                    x,
                                    y,
                                    params.stock_to_leave,
                                )
                            })
                            .flatten();
                        match z_opt {
                            Some(z) => current.push([x, y, z]),
                            None => {
                                if !current.is_empty() {
                                    runs.push(std::mem::take(&mut current));
                                }
                            }
                        }
                    }
                    if !current.is_empty() {
                        runs.push(current);
                    }
                }

                let mut used = vec![false; runs.len()];
                let mut cur_xy = [bmin_x, bmin_y];
                let mut pass_active = false;
                let mut pass_start = 0usize;
                let mut last_cut_xy: Option<[f64; 2]> = None;
                let mut last_cut_z: Option<f64> = None;

                for _ in 0..runs.len() {
                    let mut best: Option<usize> = None;
                    let mut best_rev = false;
                    let mut best_d = f64::INFINITY;
                    for (i, r) in runs.iter().enumerate() {
                        if used[i] {
                            continue;
                        }
                        let d0 = (r[0][0] - cur_xy[0]).hypot(r[0][1] - cur_xy[1]);
                        let last = r.last().unwrap();
                        let d1 = (last[0] - cur_xy[0]).hypot(last[1] - cur_xy[1]);
                        if d0 < best_d {
                            best_d = d0;
                            best = Some(i);
                            best_rev = false;
                        }
                        if d1 < best_d {
                            best_d = d1;
                            best = Some(i);
                            best_rev = true;
                        }
                    }
                    let Some(idx) = best else { break };
                    used[idx] = true;
                    let mut run = std::mem::take(&mut runs[idx]);
                    if best_rev {
                        run.reverse();
                    }
                    let first = run[0];
                    let can_link = pass_active
                        && last_cut_xy.is_some_and(|prev| {
                            can_stay_down(
                                &self.heightfield,
                                &mask_grid,
                                profile,
                                &safe_grid,
                                params.stock_to_leave,
                                prev,
                                [first[0], first[1]],
                                max_link_dist,
                                None,
                            )
                        });
                    if can_link {
                        if params.stepover_retract_mm > 0.0 {
                            let prev_xy = last_cut_xy.unwrap();
                            let lift_z = (last_cut_z.unwrap_or(first[2]).max(first[2])
                                + params.stepover_retract_mm)
                                .min(safe_z);
                            push_point(
                                &mut tp.points,
                                prev_xy[0],
                                prev_xy[1],
                                lift_z,
                                params.feed_rate,
                                MoveType::Linear,
                            );
                            push_point(
                                &mut tp.points,
                                first[0],
                                first[1],
                                lift_z,
                                params.feed_rate,
                                MoveType::Linear,
                            );
                        }
                        push_point(
                            &mut tp.points,
                            first[0],
                            first[1],
                            first[2],
                            params.feed_rate,
                            MoveType::Linear,
                        );
                    } else {
                        if pass_active {
                            tp.finish_pass(pass_start);
                            if let Some(last) = tp.points.last().cloned() {
                                if last.position.z < safe_z - 1e-6 {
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
                        push_point(
                            &mut tp.points,
                            first[0],
                            first[1],
                            safe_z,
                            params.feed_rate,
                            MoveType::Rapid,
                        );
                        pass_start = tp.points.len();
                        push_point(
                            &mut tp.points,
                            first[0],
                            first[1],
                            first[2],
                            params.plunge_rate,
                            MoveType::Linear,
                        );
                        pass_active = true;
                    }
                    for &[x, y, z] in &run[1..] {
                        push_point(&mut tp.points, x, y, z, params.feed_rate, MoveType::Linear);
                    }
                    let tail = *run.last().unwrap();
                    cur_xy = [tail[0], tail[1]];
                    last_cut_xy = Some(cur_xy);
                    last_cut_z = Some(tail[2]);
                }
                if pass_active {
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
                continue;
            }

            let mut pass_active = false;
            let mut pass_start = 0usize;
            let mut last_cut_xy: Option<[f64; 2]> = None;
            let mut last_cut_z: Option<f64> = None;

            for line_i in 0..=n_lines {
                crate::toolpath::cancellation::checkpoint()?;
                let v = (v_min + line_i as f64 * params.step_over).min(v_max);
                let forward = params.one_way_raster || line_i % 2 == 0;
                if params.one_way_raster && pass_active {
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
                    pass_active = false;
                    last_cut_xy = None;
                    last_cut_z = None;
                }

                for s in 0..=n_steps {
                    let frac = s as f64 / n_steps as f64;
                    let u = if forward {
                        u_min + frac * (u_max - u_min)
                    } else {
                        u_max - frac * (u_max - u_min)
                    };
                    let x = u * cos_a - v * sin_a;
                    let y = u * sin_a + v * cos_a;

                    let z_opt = mask_grid
                        .contains(x, y)
                        .then(|| {
                            safe_tip_z(
                                &self.heightfield,
                                profile,
                                &safe_grid,
                                x,
                                y,
                                params.stock_to_leave,
                            )
                        })
                        .flatten();

                    match z_opt {
                        Some(z) => {
                            let is_stepover_turn = s == 0 && pass_active;
                            let can_link = pass_active
                                && last_cut_xy.is_some_and(|prev| {
                                    can_stay_down(
                                        &self.heightfield,
                                        &mask_grid,
                                        profile,
                                        &safe_grid,
                                        params.stock_to_leave,
                                        prev,
                                        [x, y],
                                        max_link_dist,
                                        None,
                                    )
                                });
                            if !pass_active {
                                push_point(
                                    &mut tp.points,
                                    x,
                                    y,
                                    safe_z,
                                    params.feed_rate,
                                    MoveType::Rapid,
                                );
                                pass_start = tp.points.len();
                                push_point(
                                    &mut tp.points,
                                    x,
                                    y,
                                    z,
                                    params.plunge_rate,
                                    MoveType::Linear,
                                );
                                pass_active = true;
                            } else if can_link {
                                if is_stepover_turn && params.stepover_retract_mm > 0.0 {
                                    let prev_xy = last_cut_xy.unwrap();
                                    let lift_z = (last_cut_z.unwrap_or(z).max(z)
                                        + params.stepover_retract_mm)
                                        .min(safe_z);
                                    push_point(&mut tp.points, prev_xy[0], prev_xy[1], lift_z, params.feed_rate, MoveType::Linear);
                                    push_point(&mut tp.points, x, y, lift_z, params.feed_rate, MoveType::Linear);
                                }
                                push_point(&mut tp.points, x, y, z, params.feed_rate, MoveType::Linear);
                            } else {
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
                                push_point(
                                    &mut tp.points,
                                    x,
                                    y,
                                    safe_z,
                                    params.feed_rate,
                                    MoveType::Rapid,
                                );
                                pass_start = tp.points.len();
                                push_point(
                                    &mut tp.points,
                                    x,
                                    y,
                                    z,
                                    params.plunge_rate,
                                    MoveType::Linear,
                                );
                            }
                            last_cut_xy = Some([x, y]);
                            last_cut_z = Some(z);
                        }
                        None => {
                            if pass_active {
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
                                pass_active = false;
                                last_cut_xy = None;
                                last_cut_z = None;
                            }
                        }
                    }
                }
            }
            if pass_active {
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

        if tp.points.is_empty() {
            bail!("Relief finishing produced no cutting moves inside target domain");
        }
        Ok(vec![tp])
    }
}

/// Concentric offset finishing (Aspire Offset Climb / Conventional) driven by exact 2D EDT.
#[allow(clippy::too_many_arguments)]
fn generate_offset_finishing(
    hf: &Heightfield,
    mask: &[bool],
    mask_grid: &MaskGrid<'_>,
    profile: BottomProfile,
    safe_grid: &SafeTipGrid,
    safe_z: f64,
    params: &ReliefFinishingParams,
    tp: &mut Toolpath,
) -> Result<()> {
    let w = hf.cols;
    let h = hf.rows;
    let cell_step = hf.pixel_size_mm;
    let dist = compute_distance_field_mm(mask, w, h, cell_step);
    let max_d = dist.iter().copied().fold(0.0_f64, f64::max);
    if max_d < 0.2 * cell_step {
        return Ok(());
    }
    let (hmin, hmax) = hf.bounds_xy();
    let climb = params.strategy == ReliefFinishStrategy::OffsetClimb;
    let max_link_dist = params.step_over * 3.0;

    let mut level = 0.5 * params.step_over.min(max_d);
    let mut rings: Vec<(f64, Vec<[f64; 2]>)> = Vec::new();
    while level < max_d + 1e-6 {
        crate::toolpath::cancellation::checkpoint()?;
        for mut poly in extract_marching_squares_contours(
            &dist,
            w,
            h,
            hf.origin[0],
            hf.origin[1],
            cell_step,
            level,
        ) {
            for p in &mut poly {
                p[0] = p[0].clamp(hmin[0], hmax[0]);
                p[1] = p[1].clamp(hmin[1], hmax[1]);
            }
            if poly.len() < 2 {
                continue;
            }
            let area = signed_area_2d(&poly);
            if climb && area < 0.0 || !climb && area > 0.0 {
                poly.reverse();
            }
            let dense = resample_polyline_max_step(&poly, params.sample_step_mm.max(0.1));
            if dense.len() >= 2 {
                rings.push((level, dense));
            }
        }
        level += params.step_over;
    }
    // Climb prefers inside-out; Conventional prefers outside-in.
    if climb {
        rings.sort_by(|a, b| b.0.total_cmp(&a.0));
    } else {
        rings.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    let mut last_xy: Option<[f64; 2]> = None;
    let mut last_z: Option<f64> = None;
    let mut pass_active = false;
    let mut pass_start = 0usize;

    for (_, ring) in rings {
        crate::toolpath::cancellation::checkpoint()?;
        let first = ring[0];
        let Some(first_z) = safe_tip_z(hf, profile, safe_grid, first[0], first[1], params.stock_to_leave)
        else {
            continue;
        };
        let link_ok = pass_active
            && last_xy.is_some_and(|prev| {
                can_stay_down(
                    hf,
                    mask_grid,
                    profile,
                    safe_grid,
                    params.stock_to_leave,
                    prev,
                    first,
                    max_link_dist,
                    None,
                )
            });
        if !pass_active {
            push_point(&mut tp.points, first[0], first[1], safe_z, params.feed_rate, MoveType::Rapid);
            pass_start = tp.points.len();
            push_point(&mut tp.points, first[0], first[1], first_z, params.plunge_rate, MoveType::Linear);
            pass_active = true;
        } else if link_ok {
            if params.stepover_retract_mm > 0.0 {
                let prev = last_xy.unwrap();
                let lift_z = (last_z.unwrap_or(first_z).max(first_z) + params.stepover_retract_mm)
                    .min(safe_z);
                push_point(&mut tp.points, prev[0], prev[1], lift_z, params.feed_rate, MoveType::Linear);
                push_point(&mut tp.points, first[0], first[1], lift_z, params.feed_rate, MoveType::Linear);
            }
            push_point(&mut tp.points, first[0], first[1], first_z, params.feed_rate, MoveType::Linear);
        } else {
            tp.finish_pass(pass_start);
            if let Some(prev) = last_xy {
                push_point(&mut tp.points, prev[0], prev[1], safe_z, params.feed_rate, MoveType::Rapid);
            }
            push_point(&mut tp.points, first[0], first[1], safe_z, params.feed_rate, MoveType::Rapid);
            pass_start = tp.points.len();
            push_point(&mut tp.points, first[0], first[1], first_z, params.plunge_rate, MoveType::Linear);
        }
        last_xy = Some(first);
        last_z = Some(first_z);

        for p in ring.iter().skip(1) {
            if let Some(z) = safe_tip_z(hf, profile, safe_grid, p[0], p[1], params.stock_to_leave) {
                push_point(&mut tp.points, p[0], p[1], z, params.feed_rate, MoveType::Linear);
                last_xy = Some(*p);
                last_z = Some(z);
            }
        }
    }
    if pass_active {
        tp.finish_pass(pass_start);
        if let Some(prev) = last_xy {
            push_point(&mut tp.points, prev[0], prev[1], safe_z, params.feed_rate, MoveType::Rapid);
        }
    }
    Ok(())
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

    fn count_rapids_and_dist(tp: &Toolpath) -> (usize, f64, f64) {
        let mut retracts = 0usize;
        let mut rapid_dist = 0.0_f64;
        let mut cut_dist = 0.0_f64;
        for w in tp.points.windows(2) {
            let d = (w[1].position - w[0].position).norm();
            if w[1].move_type == MoveType::Rapid {
                rapid_dist += d;
                if w[0].move_type.is_cutting() {
                    retracts += 1;
                }
            } else {
                cut_dist += d;
            }
        }
        (retracts, rapid_dist, cut_dist)
    }

    #[test]
    fn relief_roughing_all_patterns_maintain_stock_to_leave_above_dome() {
        let hf = dome_relief();
        let mesh = hf.to_tri_mesh(-2.0).unwrap();
        let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
        let tool = Tool::flat_end(1, "6mm", 6.0, 20.0);
        let machine = default_trunnion_config();
        let profile = BottomProfile::from_tool(&tool).unwrap();

        for pattern in [
            ReliefRoughingPattern::ZLevelOffset,
            ReliefRoughingPattern::SmartRaster,
            ReliefRoughingPattern::LegacyRaster,
        ] {
            let params = ReliefRoughingParams {
                step_over: 2.0,
                step_down: 1.5,
                stock_to_leave: 0.5,
                pattern,
                ramp_length_mm: 6.0,
                ..Default::default()
            };
            let paths = ReliefRoughing {
                heightfield: hf.clone(),
                boundary: None,
            }
            .generate(&model, &tool, &machine, &params)
            .unwrap();

            let mut cut_count = 0usize;
            for pt in &paths[0].points {
                if pt.move_type == MoveType::Rapid {
                    assert!(
                        pt.position.z >= 6.5 + 3.0 - 1e-6,
                        "{pattern:?} rapid crashed below relief clearance: z={}",
                        pt.position.z
                    );
                }
                if pt.move_type == MoveType::Linear {
                    cut_count += 1;
                    let min_tip = tool_tip_z_on_heightfield(
                        &hf,
                        profile,
                        pt.position.x,
                        pt.position.y,
                        0.5,
                    )
                    .unwrap();
                    assert!(
                        pt.position.z >= min_tip - 1e-6,
                        "{pattern:?} gouged stock_to_leave at ({}, {}): z={} < {}",
                        pt.position.x,
                        pt.position.y,
                        pt.position.z,
                        min_tip
                    );
                }
            }
            assert!(cut_count > 30, "{pattern:?} produced too few cut moves: {cut_count}");
        }
    }

    #[test]
    fn z_level_offset_reduces_retracts_and_rapid_travel_vs_legacy_raster() {
        let mut z = vec![0.0_f64; 81 * 61];
        for r in 0..61 {
            let y = r as f64;
            for c in 0..81 {
                let x = c as f64;
                // Two raised islands on a flat bed -> forces constant lift/plunge in LegacyRaster.
                let d1 = (x - 22.0).hypot(y - 30.0);
                let d2 = (x - 58.0).hypot(y - 30.0);
                let h1 = (8.0 - d1 * 0.55).max(0.0);
                let h2 = (8.0 - d2 * 0.55).max(0.0);
                z[r * 81 + c] = h1.max(h2);
            }
        }
        let hf = Heightfield {
            cols: 81,
            rows: 61,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            z,
        };
        let mesh = hf.to_tri_mesh(-2.0).unwrap();
        let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
        let tool = Tool::flat_end(1, "4mm", 4.0, 20.0);
        let machine = default_trunnion_config();

        let base = ReliefRoughingParams {
            step_over: 2.0,
            step_down: 2.0,
            stock_to_leave: 0.4,
            ramp_length_mm: 6.0,
            ..Default::default()
        };
        let legacy = ReliefRoughing {
            heightfield: hf.clone(),
            boundary: None,
        }
        .generate(
            &model,
            &tool,
            &machine,
            &ReliefRoughingParams {
                pattern: ReliefRoughingPattern::LegacyRaster,
                ..base.clone()
            },
        )
        .unwrap();
        let offset = ReliefRoughing {
            heightfield: hf.clone(),
            boundary: None,
        }
        .generate(
            &model,
            &tool,
            &machine,
            &ReliefRoughingParams {
                pattern: ReliefRoughingPattern::ZLevelOffset,
                ..base
            },
        )
        .unwrap();

        let (leg_ret, leg_rap, _) = count_rapids_and_dist(&legacy[0]);
        let (off_ret, off_rap, _) = count_rapids_and_dist(&offset[0]);
        assert!(
            off_ret < leg_ret && off_rap < leg_rap,
            "ZLevelOffset should reduce retracts & rapids: offset=({off_ret}, {off_rap:.1} mm) vs legacy=({leg_ret}, {leg_rap:.1} mm)"
        );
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
                previous_tool: None,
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

    #[test]
    fn residual_analyzer_shows_micro_ballnose_clears_narrow_v_groove_better() {
        let cols = 81usize;
        let rows = 41usize;
        let px = 0.25_f64;
        let mut z = vec![3.0_f64; cols * rows];
        for r in 0..rows {
            for c in 0..cols {
                let x = c as f64 * px;
                // Sharp narrow V-valley centered at x = 10 mm, total width = 3 mm, depth = 3 mm
                let d = (x - 10.0).abs();
                if d < 1.5 {
                    z[r * cols + c] = 2.0 * d;
                }
            }
        }
        let hf = Heightfield {
            cols,
            rows,
            origin: [0.0, 0.0],
            pixel_size_mm: px,
            z,
        };
        let b20 = Tool::ball_end(1, "2mm Ball", 2.0, 15.0);
        let b05 = Tool::ball_end(2, "0.5mm Ball", 0.5, 15.0);
        let r20 = analyze_relief_tool_residual(&hf, &b20, 0.0, 0.25, Some(([7.0, 2.0], [13.0, 8.0]))).unwrap();
        let r05 = analyze_relief_tool_residual(&hf, &b05, 0.0, 0.25, Some(([7.0, 2.0], [13.0, 8.0]))).unwrap();
        assert!(
            r05.mean_error_mm < r20.mean_error_mm && r05.max_error_mm < r20.max_error_mm,
            "0.5mm ball ({r05:?}) must leave less residual than 2mm ball ({r20:?})"
        );
    }
}
