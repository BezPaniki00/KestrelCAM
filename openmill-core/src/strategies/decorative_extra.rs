//! Additional decorative CAM strategies: Prism Carving, Moulding, and
//! continuous-depth Photo V-Carve (Etap E10).

use crate::geometry2d::{distance, lerp, Point2, Region2};
use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::strategies::projected_vcarve::{BitmapError, RasterImage};
use crate::strategies::traits::ToolpathStrategy;
use crate::surface::contact::BottomProfile;
use crate::tool::{Tool, ToolShape};
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};
use anyhow::{bail, ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

fn push_pt(points: &mut Vec<ToolpathPoint>, x: f64, y: f64, z: f64, feed: f64, mv: MoveType) {
    points.push(ToolpathPoint {
        position: Point3::new(x, y, z),
        orientation: Vector3::z_axis(),
        feed_rate: feed,
        move_type: mv,
    });
}

// ── 1. Prism Carving ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrismCarvingParams {
    pub vector_ids: Vec<String>,
    pub start_z: f64,
    pub prism_depth_mm: f64,
    pub step_down_mm: f64,
    pub clearance_mm: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
}

impl Default for PrismCarvingParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            start_z: 0.0,
            prism_depth_mm: 3.0,
            step_down_mm: 1.0,
            clearance_mm: 5.0,
            feed_rate: 600.0,
            plunge_rate: 200.0,
        }
    }
}

/// Raises enclosed vector shapes to a crisp triangular prism crest by stepping a
/// V-bit outward (`offset = +depth * tan(angle / 2)`) down to `prism_depth_mm`.
pub struct PrismCarving {
    pub region: Region2,
}

impl ToolpathStrategy for PrismCarving {
    type Params = PrismCarvingParams;

    fn name(&self) -> &'static str {
        "Prism Carving"
    }

    fn generate(
        &self,
        _model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        let ToolShape::ChamferMill { taper_angle, .. } = tool.shape else {
            bail!("Prism Carving requires a V engraving / ChamferMill cutter");
        };
        ensure!(!self.region.rings.is_empty(), "Prism Carving requires a closed region");
        ensure!(
            params.start_z.is_finite()
                && params.prism_depth_mm.is_finite()
                && params.prism_depth_mm > 0.05
                && params.step_down_mm.is_finite()
                && params.step_down_mm > 0.05
                && params.clearance_mm.is_finite()
                && params.clearance_mm >= 0.5
                && params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Invalid Prism Carving parameters"
        );

        let half_tan = (taper_angle.to_radians() * 0.5).tan();
        let n_passes = (params.prism_depth_mm / params.step_down_mm).ceil().max(1.0) as usize;
        let safe_z = params.start_z + params.clearance_mm;
        let mut tp = Toolpath::new(tool.id, OperationType::Contour, self.name());

        for i in 1..=n_passes {
            crate::toolpath::cancellation::checkpoint()?;
            let depth = (i as f64 * params.step_down_mm).min(params.prism_depth_mm);
            let z = params.start_z - depth;
            let offset_reg = self.region.offset(depth * half_tan)?;
            for ring in &offset_reg.rings {
                if ring.len() < 3 {
                    continue;
                }
                push_pt(&mut tp.points, ring[0][0], ring[0][1], safe_z, 0.0, MoveType::Rapid);
                push_pt(&mut tp.points, ring[0][0], ring[0][1], z, params.plunge_rate, MoveType::LeadIn);
                for &pt in &ring[1..] {
                    push_pt(&mut tp.points, pt[0], pt[1], z, params.feed_rate, MoveType::Linear);
                }
                push_pt(&mut tp.points, ring[0][0], ring[0][1], z, params.feed_rate, MoveType::Linear);
                push_pt(&mut tp.points, ring[0][0], ring[0][1], safe_z, 0.0, MoveType::Retract);
            }
        }

        if tp.points.is_empty() {
            bail!("Prism Carving produced no contours");
        }
        Ok(vec![tp])
    }
}

// ── 2. Moulding Toolpath ────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MouldingParams {
    pub vector_ids: Vec<String>,
    /// Pairs `(radial_distance_from_rail_mm, surface_z_mm)` in monotonic increasing `r >= 0`.
    pub profile_rz: Vec<(f64, f64)>,
    pub step_over_mm: f64,
    pub sample_step_mm: f64,
    pub side_sign: f64,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
}

impl Default for MouldingParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            profile_rz: vec![(0.0, 10.0), (4.0, 10.0), (8.0, 6.0), (12.0, 4.0)],
            step_over_mm: 0.8,
            sample_step_mm: 1.0,
            side_sign: 1.0,
            safe_z: 25.0,
            feed_rate: 900.0,
            plunge_rate: 250.0,
        }
    }
}

/// Sweeps a 2D cross-section profile `profile_rz` along one or more drive rails,
/// compensating cutter tip Z with [`BottomProfile`] so curved/tapered tools never gouge.
pub struct Moulding {
    pub rails: Vec<(Vec<Point2>, bool)>,
}

fn eval_moulding_profile(profile: &[(f64, f64)], d: f64) -> f64 {
    if d <= profile[0].0 {
        return profile[0].1;
    }
    for w in profile.windows(2) {
        if d <= w[1].0 + 1e-12 {
            let span = (w[1].0 - w[0].0).max(1e-12);
            let t = ((d - w[0].0) / span).clamp(0.0, 1.0);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    profile.last().unwrap().1
}

fn compensated_moulding_z(profile_rz: &[(f64, f64)], cutter: BottomProfile, d_center: f64) -> f64 {
    let r_min = profile_rz[0].0;
    let r_max = profile_rz.last().unwrap().0;
    let lo = (d_center - cutter.radius).max(r_min);
    let hi = (d_center + cutter.radius).min(r_max);
    let mut best_z = eval_moulding_profile(profile_rz, d_center.clamp(r_min, r_max));

    let samples = 24usize;
    if hi > lo + 1e-9 {
        for i in 0..=samples {
            let u = lo + (hi - lo) * (i as f64 / samples as f64);
            let rad = (u - d_center).abs().min(cutter.radius);
            let z_cand = eval_moulding_profile(profile_rz, u) - cutter.bottom(rad);
            if z_cand > best_z {
                best_z = z_cand;
            }
        }
    }
    for &(rk, zk) in profile_rz {
        let rad = (rk - d_center).abs();
        if rad <= cutter.radius + 1e-9 {
            let z_cand = zk - cutter.bottom(rad.min(cutter.radius));
            if z_cand > best_z {
                best_z = z_cand;
            }
        }
    }
    best_z
}

fn resample_rail_with_normals(pts: &[Point2], closed: bool, step_mm: f64) -> Vec<(Point2, Point2)> {
    let mut seq = pts.to_vec();
    if closed && seq.len() >= 2 && distance(seq[0], *seq.last().unwrap()) > 1e-9 {
        seq.push(seq[0]);
    }
    let mut dense = Vec::new();
    for (i, win) in seq.windows(2).enumerate() {
        let seg = distance(win[0], win[1]);
        if seg <= 1e-9 {
            continue;
        }
        let n = (seg / step_mm).ceil().max(1.0) as usize;
        let k0 = if i == 0 { 0 } else { 1 };
        for k in k0..=n {
            dense.push(lerp(win[0], win[1], k as f64 / n as f64));
        }
    }
    if dense.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(dense.len());
    for i in 0..dense.len() {
        let a = if i == 0 {
            if closed { dense[dense.len() - 2] } else { dense[0] }
        } else {
            dense[i - 1]
        };
        let b = if i + 1 == dense.len() {
            if closed { dense[1] } else { dense[i] }
        } else {
            dense[i + 1]
        };
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy).max(1e-9);
        out.push((dense[i], [-dy / len, dx / len]));
    }
    out
}

impl ToolpathStrategy for Moulding {
    type Params = MouldingParams;

    fn name(&self) -> &'static str {
        "Moulding"
    }

    fn generate(
        &self,
        _model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(!self.rails.is_empty(), "Moulding requires at least one drive rail");
        ensure!(params.profile_rz.len() >= 2, "Moulding profile_rz requires at least 2 points");
        ensure!(
            params.profile_rz.iter().all(|(r, z)| r.is_finite() && *r >= 0.0 && z.is_finite()),
            "Moulding profile points must be finite with r >= 0"
        );
        for w in params.profile_rz.windows(2) {
            ensure!(w[1].0 >= w[0].0, "Moulding profile r coordinates must be non-decreasing");
        }
        ensure!(
            params.step_over_mm.is_finite()
                && params.step_over_mm > 0.02
                && params.sample_step_mm.is_finite()
                && params.sample_step_mm >= 0.05
                && (params.side_sign == 1.0 || params.side_sign == -1.0)
                && params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Invalid Moulding parameters"
        );

        let cutter = BottomProfile::from_tool(tool)?;
        let r_start = params.profile_rz[0].0;
        let r_end = params.profile_rz.last().unwrap().0;
        ensure!(r_end > r_start + 1e-6, "Moulding profile must have positive width");

        ensure!(
            params.safe_z.is_finite(),
            "Moulding safe_z must be finite"
        );
        let max_prof_z = params
            .profile_rz
            .iter()
            .map(|(_, z)| *z)
            .fold(f64::NEG_INFINITY, f64::max);
        // Never clamp workpiece-space safe_z down to machine-frame travel_limits.z.1.
        let safe_z = params.safe_z.max(max_prof_z + 3.0);
        let n_offsets = (((r_end - r_start) / params.step_over_mm).ceil() as usize).max(1);

        let mut tp = Toolpath::new(tool.id, OperationType::Finishing, self.name());
        for (raw, closed) in &self.rails {
            let rail = resample_rail_with_normals(raw, *closed, params.sample_step_mm);
            if rail.len() < 2 {
                continue;
            }
            for oi in 0..=n_offsets {
                crate::toolpath::cancellation::checkpoint()?;
                let d = r_start + (r_end - r_start) * (oi as f64 / n_offsets as f64);
                let z = compensated_moulding_z(&params.profile_rz, cutter, d);
                let forward = oi % 2 == 0;
                let mut iter_pts: Vec<Point2> = rail
                    .iter()
                    .map(|&(p, n)| [p[0] + n[0] * d * params.side_sign, p[1] + n[1] * d * params.side_sign])
                    .collect();
                if !forward {
                    iter_pts.reverse();
                }
                push_pt(&mut tp.points, iter_pts[0][0], iter_pts[0][1], safe_z, 0.0, MoveType::Rapid);
                let pass_start = tp.points.len();
                push_pt(&mut tp.points, iter_pts[0][0], iter_pts[0][1], z, params.plunge_rate, MoveType::LeadIn);
                for &pt in &iter_pts[1..] {
                    push_pt(&mut tp.points, pt[0], pt[1], z, params.feed_rate, MoveType::Linear);
                }
                tp.finish_pass(pass_start);
                let last = *iter_pts.last().unwrap();
                push_pt(&mut tp.points, last[0], last[1], safe_z, 0.0, MoveType::Retract);
            }
        }

        if tp.points.is_empty() {
            bail!("Moulding generated zero points");
        }
        Ok(vec![tp])
    }
}

// ── 3. Photo V-Carve (continuous halftone V-groove modulation) ──────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoVCarveParams {
    #[serde(default)]
    pub image_asset_id: Option<String>,
    #[serde(default)]
    pub image: Option<RasterImage>,
    pub origin: [f64; 2],
    pub width_mm: f64,
    pub height_mm: f64,
    pub line_angle_deg: f64,
    pub line_spacing_mm: f64,
    pub sample_step_mm: f64,
    pub min_depth_mm: f64,
    pub max_depth_mm: f64,
    pub start_z: f64,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub invert: bool,
}

impl Default for PhotoVCarveParams {
    fn default() -> Self {
        Self {
            image_asset_id: None,
            image: None,
            origin: [0.0, 0.0],
            width_mm: 80.0,
            height_mm: 60.0,
            line_angle_deg: 45.0,
            line_spacing_mm: 1.0,
            sample_step_mm: 0.4,
            min_depth_mm: 0.1,
            max_depth_mm: 2.0,
            start_z: 0.0,
            safe_z: 10.0,
            feed_rate: 900.0,
            plunge_rate: 300.0,
            invert: false,
        }
    }
}

/// Halftone V-bit engraving modulating cutting depth continuously along
/// angled scanlines from bilinear grayscale brightness.
pub struct PhotoVCarve;

fn sample_image_bilinear(img: &RasterImage, x: f64, y: f64, origin: [f64; 2], w: f64, h: f64) -> Option<f64> {
    if x < origin[0] - 1e-9
        || y < origin[1] - 1e-9
        || x > origin[0] + w + 1e-9
        || y > origin[1] + h + 1e-9
    {
        return None;
    }
    let u = (((x - origin[0]) / w).clamp(0.0, 1.0)) * (img.width - 1) as f64;
    let v = (1.0 - ((y - origin[1]) / h).clamp(0.0, 1.0)) * (img.height - 1) as f64;
    let c0 = (u.floor() as usize).min(img.width.saturating_sub(2));
    let r0 = (v.floor() as usize).min(img.height.saturating_sub(2));
    let c1 = (c0 + 1).min(img.width - 1);
    let r1 = (r0 + 1).min(img.height - 1);
    let tx = (u - c0 as f64).clamp(0.0, 1.0);
    let ty = (v - r0 as f64).clamp(0.0, 1.0);

    let p00 = img.pixels[r0 * img.width + c0] as f64 / 255.0;
    let p10 = img.pixels[r0 * img.width + c1] as f64 / 255.0;
    let p01 = img.pixels[r1 * img.width + c0] as f64 / 255.0;
    let p11 = img.pixels[r1 * img.width + c1] as f64 / 255.0;
    let top = p00 + (p10 - p00) * tx;
    let bot = p01 + (p11 - p01) * tx;
    Some(top + (bot - top) * ty)
}

impl ToolpathStrategy for PhotoVCarve {
    type Params = PhotoVCarveParams;

    fn name(&self) -> &'static str {
        "Photo V-Carve"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            matches!(tool.shape, ToolShape::ChamferMill { .. }),
            "Photo V-Carve requires a V engraving / ChamferMill tool"
        );
        let img = params
            .image
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Photo V-Carve requires an imported grayscale image"))?;
        img.validate()?;
        let bit = crate::geometry2d::medial::VBit::from_tool(tool)?;
        ensure!(params.max_depth_mm <= bit.depth_limit(),
            BitmapError::Depth { limit: bit.depth_limit() });
        ensure!(
            params.width_mm.is_finite()
                && params.width_mm > 0.5
                && params.height_mm.is_finite()
                && params.height_mm > 0.5
                && params.line_spacing_mm.is_finite()
                && params.origin.iter().all(|n| n.is_finite())
                && params.line_angle_deg.is_finite()
                && params.safe_z.is_finite()
                && params.line_spacing_mm >= 0.05
                && params.sample_step_mm.is_finite()
                && params.sample_step_mm >= 0.05
                && params.min_depth_mm.is_finite()
                && params.min_depth_mm >= 0.0
                && params.max_depth_mm.is_finite()
                && params.max_depth_mm > params.min_depth_mm
                && params.start_z.is_finite()
                && params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Invalid Photo V-Carve parameters"
        );

        // G53 limits are checked after applying work offsets and kinematics.
        let safe_z = params.safe_z.max(params.start_z + 2.0)
            .max(f64::from(model.stock_aabb().maxs.z) + 1.);
        let (sin_a, cos_a) = params.line_angle_deg.to_radians().sin_cos();
        let corners = [
            params.origin,
            [params.origin[0] + params.width_mm, params.origin[1]],
            [params.origin[0] + params.width_mm, params.origin[1] + params.height_mm],
            [params.origin[0], params.origin[1] + params.height_mm],
        ];
        let mut u_min = f64::INFINITY;
        let mut u_max = f64::NEG_INFINITY;
        let mut v_min = f64::INFINITY;
        let mut v_max = f64::NEG_INFINITY;
        for c in corners {
            let u = c[0] * cos_a + c[1] * sin_a;
            let v = -c[0] * sin_a + c[1] * cos_a;
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }

        let lines = (((v_max - v_min) / params.line_spacing_mm).ceil() as usize).max(1);
        let steps = (((u_max - u_min) / params.sample_step_mm).ceil() as usize).max(1);
        ensure!(lines.saturating_add(1).saturating_mul(steps.saturating_add(3)) <= 2_000_000,
            "Photo V-Carve exceeds the point limit. Increase line spacing or sampling step.");
        let mut tp = Toolpath::new(tool.id, OperationType::Contour, self.name());

        for li in 0..=lines {
            crate::toolpath::cancellation::checkpoint()?;
            let v = (v_min + li as f64 * params.line_spacing_mm).min(v_max);
            // Clip each line to the image before sampling. Sampling the
            // enclosing box drops both ends and can make isolated plunges.
            let (mut lo, mut hi) = (u_min, u_max);
            for (base, dir, start, size) in [
                (-v * sin_a, cos_a, params.origin[0], params.width_mm),
                (v * cos_a, sin_a, params.origin[1], params.height_mm),
            ] {
                if dir.abs() > 1e-12 {
                    let a = (start - base) / dir;
                    let b = (start + size - base) / dir;
                    lo = lo.max(a.min(b));
                    hi = hi.min(a.max(b));
                }
            }
            if hi - lo <= 1e-9 { continue; }
            let count = ((hi - lo) / params.sample_step_mm).ceil() as usize;
            let first = tp.points.len();
            let mut cuts = false;
            for si in 0..=count {
                let t = si as f64 / count as f64;
                let u = if li % 2 == 0 { lo + t*(hi-lo) } else { hi - t*(hi-lo) };
                let x = u * cos_a - v * sin_a;
                let y = u * sin_a + v * cos_a;
                let b = sample_image_bilinear(img, x, y, params.origin, params.width_mm, params.height_mm)
                    .ok_or_else(|| anyhow::anyhow!("Photo V-Carve scanline outside image"))?;
                let dark = if params.invert { b } else { 1.0 - b };
                let depth = params.min_depth_mm + dark * (params.max_depth_mm - params.min_depth_mm);
                let z = params.start_z - depth;
                cuts |= depth > 0.;
                if si == 0 {
                    push_pt(&mut tp.points, x, y, safe_z, 0.0, MoveType::Rapid);
                    push_pt(&mut tp.points, x, y, z, params.plunge_rate, MoveType::LeadIn);
                } else {
                    push_pt(&mut tp.points, x, y, z, params.feed_rate, MoveType::Linear);
                }
            }
            if cuts {
                tp.finish_pass(first + 1);
                let last = tp.points.last().unwrap().position;
                push_pt(&mut tp.points, last.x, last.y, safe_z, 0.0, MoveType::Retract);
            } else {
                tp.points.truncate(first);
            }
        }

        if tp.points.is_empty() {
            bail!(BitmapError::EmptyPhoto);
        }
        Ok(vec![tp])
    }
}

// ── Procedural Texture Strategy (Aspire Hand-Carved Gouge Texture) ──────────

fn default_texture_min_depth_ratio() -> f64 {
    0.4
}
fn default_texture_min_length_ratio() -> f64 {
    0.5
}
fn default_texture_seed() -> u64 {
    42
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextureParams {
    #[serde(default)]
    pub vector_ids: Vec<String>,
    #[serde(default)]
    pub surface_z: f64,
    pub max_cut_depth_mm: f64,
    #[serde(default = "default_texture_min_depth_ratio")]
    pub min_depth_ratio: f64,
    pub max_cut_length_mm: f64,
    #[serde(default = "default_texture_min_length_ratio")]
    pub min_length_ratio: f64,
    #[serde(default)]
    pub max_overlap_pct: f64,
    pub step_over_mm: f64,
    #[serde(default)]
    pub step_over_variation_pct: f64,
    #[serde(default)]
    pub angle_deg: f64,
    #[serde(default)]
    pub boundary_offset_mm: f64,
    #[serde(default = "default_texture_seed")]
    pub seed: u64,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
}

impl Default for TextureParams {
    fn default() -> Self {
        Self {
            vector_ids: Vec::new(),
            surface_z: 0.0,
            max_cut_depth_mm: 2.0,
            min_depth_ratio: 0.4,
            max_cut_length_mm: 25.0,
            min_length_ratio: 0.5,
            max_overlap_pct: 25.0,
            step_over_mm: 3.0,
            step_over_variation_pct: 20.0,
            angle_deg: 0.0,
            boundary_offset_mm: 0.0,
            seed: 42,
            safe_z: 25.0,
            feed_rate: 1200.0,
            plunge_rate: 400.0,
        }
    }
}

pub struct TextureToolpath {
    pub boundary: Option<Region2>,
}

/// Deterministic SplitMix64 PRNG for repeatable decorative textures.
struct SplitMix64(u64);
impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

impl ToolpathStrategy for TextureToolpath {
    type Params = TextureParams;

    fn name(&self) -> &'static str {
        "Texture"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Self::Params,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            params.surface_z.is_finite()
                && params.max_cut_depth_mm.is_finite()
                && params.max_cut_depth_mm > 0.0,
            "Texture max_cut_depth_mm must be finite and positive"
        );
        ensure!(
            params.min_depth_ratio.is_finite() && (0.1..=1.0).contains(&params.min_depth_ratio),
            "Texture min_depth_ratio must be in [0.1, 1.0]"
        );
        ensure!(
            params.max_cut_length_mm.is_finite() && params.max_cut_length_mm >= 1.0,
            "Texture max_cut_length_mm must be at least 1.0 mm"
        );
        ensure!(
            params.min_length_ratio.is_finite() && (0.2..=1.0).contains(&params.min_length_ratio),
            "Texture min_length_ratio must be in [0.2, 1.0]"
        );
        ensure!(
            params.step_over_mm.is_finite() && params.step_over_mm > 0.0,
            "Texture step_over_mm must be positive"
        );
        ensure!(
            params.step_over_variation_pct.is_finite()
                && (0.0..=80.0).contains(&params.step_over_variation_pct),
            "Texture step_over_variation_pct must be in [0, 80]"
        );
        ensure!(
            params.max_overlap_pct.is_finite() && (0.0..=80.0).contains(&params.max_overlap_pct),
            "Texture max_overlap_pct must be in [0, 80]"
        );
        ensure!(
            params.feed_rate.is_finite()
                && params.feed_rate > 0.0
                && params.plunge_rate.is_finite()
                && params.plunge_rate > 0.0,
            "Texture feed_rate and plunge_rate must be positive"
        );

        let effective_region: Option<Region2> = match (&self.boundary, params.boundary_offset_mm.abs() > 1e-6) {
            (Some(reg), true) => reg
                .offset(params.boundary_offset_mm)
                .ok()
                .or_else(|| (params.boundary_offset_mm > 0.0).then(|| reg.clone())),
            (Some(reg), false) => Some(reg.clone()),
            (None, _) => None,
        };

        let (bmin, bmax) = if let Some(reg) = effective_region.as_ref() {
            reg.bounds()
                .ok_or_else(|| anyhow::anyhow!("Texture boundary region is empty"))?
        } else {
            let aabb = model.stock_aabb();
            (
                [aabb.mins.x as f64, aabb.mins.y as f64],
                [aabb.maxs.x as f64, aabb.maxs.y as f64],
            )
        };
        let corners = [
            [bmin[0], bmin[1]],
            [bmax[0], bmin[1]],
            [bmax[0], bmax[1]],
            [bmin[0], bmax[1]],
        ];
        let (sin_a, cos_a) = params.angle_deg.to_radians().sin_cos();
        let (mut u_min, mut u_max, mut v_min, mut v_max) =
            (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for c in corners {
            let u = c[0] * cos_a + c[1] * sin_a;
            let v = -c[0] * sin_a + c[1] * cos_a;
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }

        let safe_z = params.safe_z.max(params.surface_z + 3.0);
        let mut rng = SplitMix64(params.seed);
        let mut tp = Toolpath::new(tool.id, OperationType::Finishing, self.name());
        let samples = 9usize;
        let min_len = params.max_cut_length_mm * params.min_length_ratio;
        let min_depth = params.max_cut_depth_mm * params.min_depth_ratio;
        let var_frac = params.step_over_variation_pct / 100.0;
        let max_overlap_frac = params.max_overlap_pct / 100.0;

        let mut v = v_min + params.step_over_mm * 0.5;
        let mut row_idx = 0usize;
        while v <= v_max + 1e-6 {
            crate::toolpath::cancellation::checkpoint()?;
            let mut u = u_min + rng.next_f64() * (params.max_cut_length_mm * 0.35);
            let mut forward = row_idx % 2 == 0;
            while u < u_max - 1e-6 {
                let len = min_len + rng.next_f64() * (params.max_cut_length_mm - min_len);
                let depth = min_depth + rng.next_f64() * (params.max_cut_depth_mm - min_depth);
                let u0 = u;
                let u1 = (u + len).min(u_max);
                if u1 - u0 >= 0.5 {
                    let (sa, sb) = if forward { (u0, u1) } else { (u1, u0) };
                    let mut pts = Vec::with_capacity(samples);
                    let mut valid = true;
                    for i in 0..samples {
                        let t = i as f64 / (samples - 1) as f64;
                        let uu = sa + t * (sb - sa);
                        let x = uu * cos_a - v * sin_a;
                        let y = uu * sin_a + v * cos_a;
                        let inside = match effective_region.as_ref() {
                            Some(reg) => reg.contains([x, y]),
                            None => x >= bmin[0] && x <= bmax[0] && y >= bmin[1] && y <= bmax[1],
                        };
                        if !inside {
                            valid = false;
                            break;
                        }
                        let z = params.surface_z - depth * (std::f64::consts::PI * t).sin();
                        pts.push([x, y, z]);
                    }
                    if valid {
                        let first = pts[0];
                        let last = *pts.last().unwrap();
                        push_pt(&mut tp.points, first[0], first[1], safe_z, params.feed_rate, MoveType::Rapid);
                        let pass_start = tp.points.len();
                        for (k, p) in pts.into_iter().enumerate() {
                            let mt = if k == 0 { MoveType::LeadIn } else { MoveType::Linear };
                            let rate = if k == 0 { params.plunge_rate } else { params.feed_rate };
                            push_pt(&mut tp.points, p[0], p[1], p[2], rate, mt);
                        }
                        tp.finish_pass(pass_start);
                        push_pt(&mut tp.points, last[0], last[1], safe_z, params.feed_rate, MoveType::Retract);
                    }
                }
                let overlap = rng.next_f64() * max_overlap_frac * len;
                let gap = (1.0 - max_overlap_frac) * 0.2 * len;
                u += (len - overlap + gap).max(0.5);
                forward = !forward;
            }
            let jitter = 1.0 + (rng.next_f64() * 2.0 - 1.0) * var_frac;
            v += (params.step_over_mm * jitter).max(0.25);
            row_idx += 1;
        }

        if tp.points.is_empty() {
            bail!("Texture strategy produced no strokes inside target boundary");
        }
        Ok(vec![tp])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::Path2;
    use crate::kinematics::default_machines::default_trunnion_config;
    use parry3d::shape::TriMesh;

    fn dummy_model() -> WorkpieceModel {
        WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    Point3::new(0.0_f32, 0.0, 0.0),
                    Point3::new(100.0, 0.0, 0.0),
                    Point3::new(0.0, 100.0, 0.0),
                ],
                vec![[0, 1, 2]],
            ),
            5.0,
        )
    }

    fn v90_tool() -> Tool {
        let mut t = Tool::flat_end(1, "90deg V", 12.0, 20.0);
        t.shape = ToolShape::ChamferMill {
            diameter: 12.0,
            tip_diameter: 0.0,
            taper_angle: 90.0,
            flute_length: 20.0,
        };
        t
    }

    #[test]
    fn prism_carving_expands_outward_across_z_passes_and_rejects_flat_tool() {
        let model = dummy_model();
        let vbit = v90_tool();
        let flat = Tool::flat_end(2, "Flat", 6.0, 20.0);
        let machine = default_trunnion_config();
        let rect = Path2::rectangle(20.0, 20.0, 10.0, 10.0)
            .unwrap()
            .flatten(0.01, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.01).unwrap();

        assert!(PrismCarving {
            region: region.clone(),
        }
        .generate(&model, &flat, &machine, &PrismCarvingParams::default())
        .is_err());

        let paths = PrismCarving { region }
            .generate(
                &model,
                &vbit,
                &machine,
                &PrismCarvingParams {
                    start_z: 10.0,
                    prism_depth_mm: 2.0,
                    step_down_mm: 1.0,
                    ..Default::default()
                },
            )
            .unwrap();

        // At Z=9 (depth=1, 90deg => offset=1), X reaches 19..31; at Z=8 (depth=2 => offset=2), X reaches 18..32
        let min_x = paths[0].points.iter().map(|p| p.position.x).fold(f64::INFINITY, f64::min);
        assert!((min_x - 18.0).abs() < 1e-3, "min_x={min_x}");
    }

    #[test]
    fn moulding_strategy_compensates_ball_cutter_without_gouging_profile() {
        let model = dummy_model();
        let ball = Tool::ball_end(2, "6mm Ball", 6.0, 20.0);
        let machine = default_trunnion_config();
        let profile_rz = vec![(0.0, 10.0), (5.0, 10.0), (5.0, 4.0), (12.0, 4.0)];
        let paths = Moulding {
            rails: vec![(vec![[10.0, 10.0], [10.0, 40.0]], false)],
        }
        .generate(
            &model,
            &ball,
            &machine,
            &MouldingParams {
                profile_rz: profile_rz.clone(),
                step_over_mm: 1.0,
                sample_step_mm: 2.0,
                side_sign: -1.0,
                ..Default::default()
            },
        )
        .unwrap();

        let bp = BottomProfile::from_tool(&ball).unwrap();
        assert!(
            paths[0].machining_passes().is_some_and(|p| !p.is_empty()),
            "moulding must record machining passes"
        );
        for pt in paths[0]
            .points
            .iter()
            .filter(|p| matches!(p.move_type, MoveType::Rapid | MoveType::Retract))
        {
            assert!(
                pt.position.z >= 13.0 - 1e-6,
                "moulding rapid/retract crashed below profile clearance: z={}",
                pt.position.z
            );
        }
        for pt in paths[0].points.iter().filter(|p| p.move_type == MoveType::Linear) {
            let d = pt.position.x - 10.0;
            // For d within ball radius (3mm) past the 10->4 step at r=5.0, ball tip stays elevated >= 10 - bottom
            if (5.0..=7.9).contains(&d) {
                let rad_to_step = (d - 5.0).min(bp.radius);
                let min_z = 10.0 - bp.bottom(rad_to_step);
                assert!(
                    pt.position.z >= min_z - 1e-6,
                    "moulding gouged vertical wall at d={d}: z={} < {min_z}",
                    pt.position.z
                );
            }
        }
    }

    #[test]
    fn oblique_photo_strokes_reach_both_borders_without_orphan_plunges() {
        let model = dummy_model();
        let machine = default_trunnion_config();
        let mut p = PhotoVCarveParams {
            image: Some(RasterImage { width: 2, height: 2, pixels: vec![0,255,255,0] }),
            origin: [-7., 2.], width_mm: 12., height_mm: 8.,
            sample_step_mm: 1.7, line_spacing_mm: 0.6,
            ..Default::default()
        };
        let run = |p: &PhotoVCarveParams| PhotoVCarve.generate(&model, &v90_tool(), &machine, p);
        for angle in [0., 34., 90., -62., 180.] {
            p.line_angle_deg = angle;
            let paths = run(&p).unwrap();
            let tp = &paths[0];
            let passes = tp.machining_passes().unwrap();
            assert!(passes.len() >= 10);
            for pass in passes {
                let cut = &tp.points[pass.moves.clone()];
                assert!(cut.len() >= 2 && cut[0].move_type == MoveType::LeadIn);
                for point in [&cut[0], cut.last().unwrap()] {
                    let pos = point.position;
                    let gap = (pos.x+7.).min(5.-pos.x).min(pos.y-2.).min(10.-pos.y);
                    assert!(gap.abs() < 1e-8, "angle {angle} gap {gap}");
                }
                for i in [pass.moves.start-1, pass.moves.end] {
                    assert!(tp.points[i].position.z >= p.safe_z);
                }
            }
        }
        p.width_mm = 1e12;
        assert!(run(&p).unwrap_err().to_string().contains("point limit"));
        p.width_mm = 10.;
        p.max_depth_mm = 6.01;
        assert!(run(&p).unwrap_err().downcast_ref::<BitmapError>().is_some());
        p.max_depth_mm = 0.6;
        p.image.as_mut().unwrap().pixels.push(0);
        assert!(run(&p).is_err());
    }

    #[test]
    fn photo_vcarve_modulates_depth_continuously_from_grayscale_brightness() {
        let model = dummy_model();
        let vbit = v90_tool();
        let machine = default_trunnion_config();
        // Left half black (0 -> deep max_depth=3.0), right half white (255 -> shallow min_depth=0.2)
        let img = RasterImage {
            width: 4,
            height: 2,
            pixels: vec![0, 0, 255, 255, 0, 0, 255, 255],
        };
        let paths = PhotoVCarve
            .generate(
                &model,
                &vbit,
                &machine,
                &PhotoVCarveParams {
                    image: Some(img),
                    origin: [0.0, 0.0],
                    width_mm: 20.0,
                    height_mm: 10.0,
                    line_angle_deg: 0.0,
                    line_spacing_mm: 2.0,
                    sample_step_mm: 1.0,
                    min_depth_mm: 0.2,
                    max_depth_mm: 3.0,
                    start_z: 10.0,
                    ..Default::default()
                },
            )
            .unwrap();

        let left_z = paths[0]
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Linear && p.position.x < 3.0)
            .map(|p| p.position.z)
            .fold(f64::INFINITY, f64::min);
        let right_z = paths[0]
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Linear && p.position.x > 17.0)
            .map(|p| p.position.z)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((left_z - 7.0).abs() < 0.05, "left_z={left_z}");
        assert!((right_z - 9.8).abs() < 0.05, "right_z={right_z}");
    }
}
