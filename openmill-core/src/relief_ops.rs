//! Advanced 3D relief modeling operations: Two-Rail Sweep, smoothing,
//! sculpting brushes, and Z-layer slicing (Etap E11).

use crate::geometry2d::{distance, lerp, Point2, Region2};
use crate::relief::{Heightfield, MAX_HEIGHTFIELD_CELLS};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

fn polyline_lengths(pts: &[Point2]) -> (Vec<f64>, f64) {
    let mut cum = Vec::with_capacity(pts.len());
    let mut total = 0.0;
    cum.push(0.0);
    for w in pts.windows(2) {
        total += distance(w[0], w[1]);
        cum.push(total);
    }
    (cum, total)
}

fn sample_polyline_at(pts: &[Point2], cum: &[f64], s_norm: f64) -> Point2 {
    let total = *cum.last().unwrap_or(&0.0);
    if total <= 1e-12 || pts.len() < 2 {
        return pts[0];
    }
    let target = s_norm.clamp(0.0, 1.0) * total;
    for i in 0..(cum.len() - 1) {
        let a = cum[i];
        let b = cum[i + 1];
        if target <= b + 1e-12 || i + 2 == cum.len() {
            let span = (b - a).max(1e-12);
            let t = ((target - a) / span).clamp(0.0, 1.0);
            return lerp(pts[i], pts[i + 1], t);
        }
    }
    *pts.last().unwrap()
}

fn eval_section(section: &[(f64, f64)], t: f64) -> f64 {
    let tc = t.clamp(0.0, 1.0);
    if tc <= section[0].0 {
        return section[0].1;
    }
    for w in section.windows(2) {
        let (u0, z0) = w[0];
        let (u1, z1) = w[1];
        if tc <= u1 + 1e-12 {
            let span = (u1 - u0).max(1e-12);
            let f = ((tc - u0) / span).clamp(0.0, 1.0);
            return z0 + (z1 - z0) * f;
        }
    }
    section.last().unwrap().1
}

fn rasterize_triangle_max(
    hf: &mut Heightfield,
    p0: [f64; 3],
    p1: [f64; 3],
    p2: [f64; 3],
) {
    let denom = (p1[1] - p2[1]) * (p0[0] - p2[0]) + (p2[0] - p1[0]) * (p0[1] - p2[1]);
    if denom.abs() < 1e-12 {
        return;
    }
    let min_x = p0[0].min(p1[0]).min(p2[0]);
    let max_x = p0[0].max(p1[0]).max(p2[0]);
    let min_y = p0[1].min(p1[1]).min(p2[1]);
    let max_y = p0[1].max(p1[1]).max(p2[1]);

    let c0 = (((min_x - hf.origin[0]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, hf.cols as isize - 1) as usize;
    let c1 = (((max_x - hf.origin[0]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, hf.cols as isize - 1) as usize;
    let r0 = (((min_y - hf.origin[1]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, hf.rows as isize - 1) as usize;
    let r1 = (((max_y - hf.origin[1]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, hf.rows as isize - 1) as usize;

    for row in r0..=r1 {
        let y = hf.origin[1] + row as f64 * hf.pixel_size_mm;
        for col in c0..=c1 {
            let x = hf.origin[0] + col as f64 * hf.pixel_size_mm;
            let w0 = ((p1[1] - p2[1]) * (x - p2[0]) + (p2[0] - p1[0]) * (y - p2[1])) / denom;
            let w1 = ((p2[1] - p0[1]) * (x - p2[0]) + (p0[0] - p2[0]) * (y - p2[1])) / denom;
            let w2 = 1.0 - w0 - w1;
            if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                let z = w0 * p0[2] + w1 * p1[2] + w2 * p2[2];
                let slot = &mut hf.z[row * hf.cols + col];
                if z > *slot {
                    *slot = z;
                }
            }
        }
    }
}

/// Generate a heightfield by sweeping cross-section `(u, z)` (`u in [0, 1]`)
/// between two guide rails `rail_a` and `rail_b`.
#[allow(clippy::too_many_arguments)]
pub fn two_rail_sweep(
    rail_a: &[Point2],
    rail_b: &[Point2],
    section: &[(f64, f64)],
    scale_height_with_width: bool,
    origin: [f64; 2],
    width_mm: f64,
    height_mm: f64,
    pixel_size_mm: f64,
) -> Result<Heightfield> {
    two_rail_sweep_multi(
        rail_a,
        rail_b,
        &[(0.0, section.to_vec())],
        scale_height_with_width,
        origin,
        width_mm,
        height_mm,
        pixel_size_mm,
    )
}

fn eval_multi_section(sections: &[(f64, Vec<(f64, f64)>)], s: f64, t: f64) -> f64 {
    if sections.len() == 1 || s <= sections[0].0 {
        return eval_section(&sections[0].1, t);
    }
    for w in sections.windows(2) {
        let (s0, sec0) = &w[0];
        let (s1, sec1) = &w[1];
        if s <= *s1 + 1e-12 {
            let f = ((s - *s0) / (*s1 - *s0).max(1e-12)).clamp(0.0, 1.0);
            let z0 = eval_section(sec0, t);
            let z1 = eval_section(sec1, t);
            return z0 + (z1 - z0) * f;
        }
    }
    eval_section(&sections.last().unwrap().1, t)
}

/// Generate a heightfield by sweeping one or more cross-sections `(s_station, [(u, z)])`
/// interpolated linearly along guide rails `rail_a` and `rail_b`.
#[allow(clippy::too_many_arguments)]
pub fn two_rail_sweep_multi(
    rail_a: &[Point2],
    rail_b: &[Point2],
    sections: &[(f64, Vec<(f64, f64)>)],
    scale_height_with_width: bool,
    origin: [f64; 2],
    width_mm: f64,
    height_mm: f64,
    pixel_size_mm: f64,
) -> Result<Heightfield> {
    ensure!(rail_a.len() >= 2 && rail_b.len() >= 2, "Rails require at least 2 points each");
    ensure!(!sections.is_empty(), "At least one sweep cross-section is required");
    ensure!(
        rail_a.iter().chain(rail_b.iter()).flatten().all(|v| v.is_finite()),
        "Rail coordinates must be finite"
    );
    for (i, (station, section)) in sections.iter().enumerate() {
        ensure!(
            station.is_finite() && (0.0..=1.0).contains(station),
            "Section station must lie in [0, 1]"
        );
        if i > 0 {
            ensure!(
                *station > sections[i - 1].0,
                "Section stations must be strictly increasing"
            );
        }
        ensure!(section.len() >= 2, "Sweep cross-section requires at least 2 points");
        ensure!(
            section
                .iter()
                .all(|(u, z)| u.is_finite() && z.is_finite() && *u >= 0.0 && *u <= 1.0),
            "Section parameters must have u in [0, 1] and finite z"
        );
        for w in section.windows(2) {
            ensure!(w[1].0 >= w[0].0, "Section u coordinates must be monotonic non-decreasing");
        }
    }
    ensure!(
        width_mm.is_finite()
            && width_mm > 0.0
            && height_mm.is_finite()
            && height_mm > 0.0
            && pixel_size_mm.is_finite()
            && pixel_size_mm >= 0.02,
        "Invalid sweep grid dimensions"
    );

    let (cum_a, len_a) = polyline_lengths(rail_a);
    let (cum_b, len_b) = polyline_lengths(rail_b);
    ensure!(len_a > 1e-6 && len_b > 1e-6, "Sweep rails must have positive length");

    let cols = ((width_mm / pixel_size_mm).ceil() as usize + 1).max(2);
    let rows = ((height_mm / pixel_size_mm).ceil() as usize + 1).max(2);
    ensure!(
        cols.saturating_mul(rows) <= MAX_HEIGHTFIELD_CELLS,
        "Sweep heightfield exceeds {MAX_HEIGHTFIELD_CELLS} cells"
    );

    let mut hf = Heightfield {
        cols,
        rows,
        origin,
        pixel_size_mm,
        z: vec![0.0_f64; cols * rows],
    };

    let n_u = ((len_a.max(len_b) / (0.5 * pixel_size_mm)).ceil() as usize).clamp(4, 2000);
    let max_span = (0..=n_u)
        .map(|i| {
            let s = i as f64 / n_u as f64;
            distance(sample_polyline_at(rail_a, &cum_a, s), sample_polyline_at(rail_b, &cum_b, s))
        })
        .fold(0.0_f64, f64::max);
    let mean_span = ((0..=n_u)
        .map(|i| {
            let s = i as f64 / n_u as f64;
            distance(sample_polyline_at(rail_a, &cum_a, s), sample_polyline_at(rail_b, &cum_b, s))
        })
        .sum::<f64>()
        / (n_u + 1) as f64)
        .max(1e-6);
    let n_v = ((max_span / (0.5 * pixel_size_mm)).ceil() as usize).clamp(4, 500);

    let mut strip: Vec<Vec<[f64; 3]>> = Vec::with_capacity(n_u + 1);
    for iu in 0..=n_u {
        crate::toolpath::cancellation::checkpoint()?;
        let s = iu as f64 / n_u as f64;
        let pa = sample_polyline_at(rail_a, &cum_a, s);
        let pb = sample_polyline_at(rail_b, &cum_b, s);
        let span = distance(pa, pb);
        let scale = if scale_height_with_width {
            span / mean_span
        } else {
            1.0
        };
        let mut row_pts = Vec::with_capacity(n_v + 1);
        for iv in 0..=n_v {
            let t = iv as f64 / n_v as f64;
            let xy = lerp(pa, pb, t);
            let z = eval_multi_section(sections, s, t) * scale;
            row_pts.push([xy[0], xy[1], z]);
        }
        strip.push(row_pts);
    }

    for iu in 0..n_u {
        crate::toolpath::cancellation::checkpoint()?;
        for iv in 0..n_v {
            let p00 = strip[iu][iv];
            let p10 = strip[iu + 1][iv];
            let p01 = strip[iu][iv + 1];
            let p11 = strip[iu + 1][iv + 1];
            rasterize_triangle_max(&mut hf, p00, p10, p11);
            rasterize_triangle_max(&mut hf, p00, p11, p01);
        }
    }

    Ok(hf)
}

/// Extrude a cross-section `(u, z)` along a single drive curve with optional sinusoidal Z weave.
#[allow(clippy::too_many_arguments)]
pub fn extrude_and_weave(
    drive_path: &[Point2],
    section: &[(f64, f64)],
    half_width_mm: f64,
    weave_amplitude_mm: f64,
    weave_cycles: f64,
    origin: [f64; 2],
    width_mm: f64,
    height_mm: f64,
    pixel_size_mm: f64,
) -> Result<Heightfield> {
    ensure!(drive_path.len() >= 2, "Drive path requires at least 2 points");
    ensure!(
        half_width_mm.is_finite() && half_width_mm > 0.0,
        "half_width_mm must be positive"
    );
    ensure!(
        weave_amplitude_mm.is_finite() && weave_cycles.is_finite(),
        "Weave parameters must be finite"
    );
    let (cum, total_len) = polyline_lengths(drive_path);
    ensure!(total_len > 1e-6, "Drive path must have positive length");
    let n_u = ((total_len / (0.5 * pixel_size_mm)).ceil() as usize).clamp(4, 2000);
    let mut rail_a = Vec::with_capacity(n_u + 1);
    let mut rail_b = Vec::with_capacity(n_u + 1);
    let mut weave_z = Vec::with_capacity(n_u + 1);
    let eps = 0.5 / n_u as f64;
    for i in 0..=n_u {
        let s = i as f64 / n_u as f64;
        let p = sample_polyline_at(drive_path, &cum, s);
        let p_prev = sample_polyline_at(drive_path, &cum, (s - eps).max(0.0));
        let p_next = sample_polyline_at(drive_path, &cum, (s + eps).min(1.0));
        let tx = p_next[0] - p_prev[0];
        let ty = p_next[1] - p_prev[1];
        let norm = tx.hypot(ty).max(1e-12);
        let nx = -ty / norm;
        let ny = tx / norm;
        rail_a.push([p[0] - nx * half_width_mm, p[1] - ny * half_width_mm]);
        rail_b.push([p[0] + nx * half_width_mm, p[1] + ny * half_width_mm]);
        weave_z.push(weave_amplitude_mm * (2.0 * PI * weave_cycles * s).sin());
    }
    let mut hf = two_rail_sweep(
        &rail_a,
        &rail_b,
        section,
        false,
        origin,
        width_mm,
        height_mm,
        pixel_size_mm,
    )?;
    if weave_amplitude_mm.abs() > 1e-9 {
        let n_v = ((2.0 * half_width_mm / (0.5 * pixel_size_mm)).ceil() as usize).clamp(4, 500);
        let mut strip: Vec<Vec<[f64; 3]>> = Vec::with_capacity(n_u + 1);
        for iu in 0..=n_u {
            crate::toolpath::cancellation::checkpoint()?;
            let wz = weave_z[iu];
            let mut row_pts = Vec::with_capacity(n_v + 1);
            for iv in 0..=n_v {
                let t = iv as f64 / n_v as f64;
                let xy = lerp(rail_a[iu], rail_b[iu], t);
                let z = eval_section(section, t) + wz;
                row_pts.push([xy[0], xy[1], z]);
            }
            strip.push(row_pts);
        }
        hf.z.fill(0.0);
        for iu in 0..n_u {
            crate::toolpath::cancellation::checkpoint()?;
            for iv in 0..n_v {
                rasterize_triangle_max(&mut hf, strip[iu][iv], strip[iu + 1][iv], strip[iu + 1][iv + 1]);
                rasterize_triangle_max(&mut hf, strip[iu][iv], strip[iu + 1][iv + 1], strip[iu][iv + 1]);
            }
        }
    }
    Ok(hf)
}

/// Revolve a radial profile `[(radius_mm, z_mm), ...]` 360° around `center` into a [`Heightfield`].
#[allow(clippy::too_many_arguments)]
pub fn turn_spin_profile(
    center: Point2,
    profile: &[(f64, f64)],
    origin: [f64; 2],
    width_mm: f64,
    height_mm: f64,
    pixel_size_mm: f64,
) -> Result<Heightfield> {
    ensure!(center.iter().all(|v| v.is_finite()), "Center must be finite");
    ensure!(profile.len() >= 2, "Revolved profile requires at least 2 points");
    ensure!(
        profile
            .iter()
            .all(|(r, z)| r.is_finite() && z.is_finite() && *r >= 0.0),
        "Profile radii must be non-negative and coordinates finite"
    );
    for w in profile.windows(2) {
        ensure!(w[1].0 >= w[0].0, "Profile radii must be monotonic non-decreasing");
    }
    ensure!(
        width_mm.is_finite()
            && width_mm > 0.0
            && height_mm.is_finite()
            && height_mm > 0.0
            && pixel_size_mm.is_finite()
            && pixel_size_mm >= 0.02,
        "Invalid heightfield dimensions"
    );
    let cols = ((width_mm / pixel_size_mm).ceil() as usize + 1).max(2);
    let rows = ((height_mm / pixel_size_mm).ceil() as usize + 1).max(2);
    ensure!(
        cols.saturating_mul(rows) <= MAX_HEIGHTFIELD_CELLS,
        "Revolved heightfield exceeds {MAX_HEIGHTFIELD_CELLS} cells"
    );
    let r_min = profile.first().unwrap().0;
    let r_max = profile.last().unwrap().0;
    let mut z = vec![0.0_f64; cols * rows];
    for row in 0..rows {
        crate::toolpath::cancellation::checkpoint()?;
        let y = origin[1] + row as f64 * pixel_size_mm;
        for col in 0..cols {
            let x = origin[0] + col as f64 * pixel_size_mm;
            let r = (x - center[0]).hypot(y - center[1]);
            if r < r_min - 1e-9 || r > r_max + 1e-9 {
                continue;
            }
            let mut val = profile.last().unwrap().1;
            for w in profile.windows(2) {
                if r <= w[1].0 + 1e-12 {
                    let span = (w[1].0 - w[0].0).max(1e-12);
                    let f = ((r - w[0].0) / span).clamp(0.0, 1.0);
                    val = w[0].1 + (w[1].1 - w[0].1) * f;
                    break;
                }
            }
            z[row * cols + col] = val;
        }
    }
    Ok(Heightfield {
        cols,
        rows,
        origin,
        pixel_size_mm,
        z,
    })
}

/// Apply normal surface offset `offset_mm` across a [`Heightfield`].
/// Steep slope gain is clamped to `<= 4.0` to avoid spikes at near-vertical cliffs.
pub fn offset_heightfield(hf: &mut Heightfield, offset_mm: f64) -> Result<()> {
    hf.validate()?;
    ensure!(offset_mm.is_finite(), "offset_mm must be finite");
    if offset_mm.abs() <= 1e-12 {
        return Ok(());
    }
    let src = hf.z.clone();
    let cols = hf.cols;
    let rows = hf.rows;
    let inv_2h = 0.5 / hf.pixel_size_mm;
    for r in 0..rows {
        crate::toolpath::cancellation::checkpoint()?;
        let rp = r.saturating_sub(1);
        let rn = (r + 1).min(rows - 1);
        for c in 0..cols {
            let cp = c.saturating_sub(1);
            let cn = (c + 1).min(cols - 1);
            let gx = (src[r * cols + cn] - src[r * cols + cp]) * inv_2h;
            let gy = (src[rn * cols + c] - src[rp * cols + c]) * inv_2h;
            let factor = (1.0 + gx * gx + gy * gy).sqrt().min(4.0);
            hf.z[r * cols + c] = src[r * cols + c] + offset_mm * factor;
        }
    }
    Ok(())
}

/// Relax steep walls outward so all downward slopes satisfy a minimum `draft_deg`
/// angle measured from vertical (preserving peaks).
pub fn apply_draft_angle(hf: &mut Heightfield, draft_deg: f64, passes: usize) -> Result<()> {
    hf.validate()?;
    ensure!(
        draft_deg.is_finite() && draft_deg > 0.0 && draft_deg < 89.0,
        "draft_deg must be within (0, 89) degrees"
    );
    ensure!((1..=64).contains(&passes), "Draft passes must be between 1 and 64");
    let max_dz = hf.pixel_size_mm / draft_deg.to_radians().tan();
    let max_dz_diag = max_dz * std::f64::consts::SQRT_2;
    let cols = hf.cols;
    let rows = hf.rows;
    for _ in 0..passes {
        crate::toolpath::cancellation::checkpoint()?;
        for r in 0..rows {
            for c in 0..cols {
                let idx = r * cols + c;
                let mut h = hf.z[idx];
                if c > 0 { h = h.max(hf.z[idx - 1] - max_dz); }
                if r > 0 { h = h.max(hf.z[idx - cols] - max_dz); }
                if c > 0 && r > 0 { h = h.max(hf.z[idx - cols - 1] - max_dz_diag); }
                if c + 1 < cols && r > 0 { h = h.max(hf.z[idx - cols + 1] - max_dz_diag); }
                hf.z[idx] = h;
            }
        }
        for r in (0..rows).rev() {
            for c in (0..cols).rev() {
                let idx = r * cols + c;
                let mut h = hf.z[idx];
                if c + 1 < cols { h = h.max(hf.z[idx + 1] - max_dz); }
                if r + 1 < rows { h = h.max(hf.z[idx + cols] - max_dz); }
                if c + 1 < cols && r + 1 < rows { h = h.max(hf.z[idx + cols + 1] - max_dz_diag); }
                if c > 0 && r + 1 < rows { h = h.max(hf.z[idx + cols - 1] - max_dz_diag); }
                hf.z[idx] = h;
            }
        }
    }
    Ok(())
}

/// Mask a [`Heightfield`] against a closed [`Region2`], replacing excluded cells with `fill_z`.
pub fn clip_heightfield_to_region(
    hf: &mut Heightfield,
    region: &Region2,
    keep_inside: bool,
    fill_z: f64,
) -> Result<()> {
    hf.validate()?;
    ensure!(fill_z.is_finite(), "fill_z must be finite");
    for r in 0..hf.rows {
        crate::toolpath::cancellation::checkpoint()?;
        let y = hf.origin[1] + r as f64 * hf.pixel_size_mm;
        for c in 0..hf.cols {
            let x = hf.origin[0] + c as f64 * hf.pixel_size_mm;
            if region.contains([x, y]) != keep_inside {
                hf.z[r * hf.cols + c] = fill_z;
            }
        }
    }
    Ok(())
}

/// Apply separable Gaussian smoothing (`passes <= 100`, `strength in [0, 1]`)
/// across a [`Heightfield`].
pub fn smooth_heightfield(hf: &mut Heightfield, passes: usize, strength: f64) -> Result<()> {
    hf.validate()?;
    ensure!(passes <= 100, "Gaussian smoothing passes must be at most 100");
    ensure!(
        strength.is_finite() && (0.0..=1.0).contains(&strength),
        "Smoothing strength must be within [0.0, 1.0]"
    );
    if passes == 0 || strength == 0.0 {
        return Ok(());
    }
    let cols = hf.cols;
    let rows = hf.rows;
    let mut tmp = vec![0.0_f64; cols * rows];

    for _ in 0..passes {
        crate::toolpath::cancellation::checkpoint()?;
        // Horizontal 3-tap [0.25, 0.5, 0.25]
        for r in 0..rows {
            let row_off = r * cols;
            for c in 0..cols {
                let left = hf.z[row_off + c.saturating_sub(1)];
                let mid = hf.z[row_off + c];
                let right = hf.z[row_off + (c + 1).min(cols - 1)];
                let blur = 0.25 * left + 0.5 * mid + 0.25 * right;
                tmp[row_off + c] = mid + (blur - mid) * strength;
            }
        }
        // Vertical 3-tap [0.25, 0.5, 0.25]
        for r in 0..rows {
            let r_prev = r.saturating_sub(1);
            let r_next = (r + 1).min(rows - 1);
            for c in 0..cols {
                let up = tmp[r_prev * cols + c];
                let mid = tmp[r * cols + c];
                let down = tmp[r_next * cols + c];
                let blur = 0.25 * up + 0.5 * mid + 0.25 * down;
                hf.z[r * cols + c] = mid + (blur - mid) * strength;
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SculptBrushKind {
    Raise,
    Lower,
    Smooth,
    Flatten,
    Smudge,
}

/// Apply an interactive sculpting brush stroke with cosine radial falloff centered at `center`.
pub fn sculpt_brush(
    hf: &mut Heightfield,
    kind: SculptBrushKind,
    center: [f64; 2],
    radius_mm: f64,
    strength: f64,
) -> Result<()> {
    let _ = sculpt_brush_ex(hf, kind, center, None, radius_mm, strength, false)?;
    Ok(())
}

/// Extended sculpting brush supporting Aspire-style `Smudge` advection along drag direction
/// and `preserve_zero_plane` (locking base zero-plane cells against modification).
/// Returns the number of modified cells.
pub fn sculpt_brush_ex(
    hf: &mut Heightfield,
    kind: SculptBrushKind,
    center: [f64; 2],
    prev_xy: Option<[f64; 2]>,
    radius_mm: f64,
    strength: f64,
    preserve_zero_plane: bool,
) -> Result<usize> {
    hf.validate()?;
    ensure!(
        center.iter().all(|v| v.is_finite()),
        "Brush center must be finite"
    );
    ensure!(
        radius_mm.is_finite() && radius_mm > 0.0,
        "Brush radius_mm must be finite and positive"
    );
    ensure!(
        strength.is_finite() && strength > 0.0,
        "Brush strength must be finite and positive"
    );

    let (z_min, _) = hf.z_range();
    let center_z = hf.sample_bilinear(center[0], center[1]).unwrap_or(0.0);
    let cols = hf.cols;
    let rows = hf.rows;
    let c0 = (((center[0] - radius_mm - hf.origin[0]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, cols as isize - 1) as usize;
    let c1 = (((center[0] + radius_mm - hf.origin[0]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, cols as isize - 1) as usize;
    let r0 = (((center[1] - radius_mm - hf.origin[1]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, rows as isize - 1) as usize;
    let r1 = (((center[1] + radius_mm - hf.origin[1]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, rows as isize - 1) as usize;

    let snapshot = matches!(kind, SculptBrushKind::Smooth | SculptBrushKind::Smudge)
        .then(|| hf.clone());
    let blend_s = strength.clamp(0.0, 1.0);
    let drag_vec = match (kind, prev_xy) {
        (SculptBrushKind::Smudge, Some(prev)) => {
            let dx = center[0] - prev[0];
            let dy = center[1] - prev[1];
            let len = dx.hypot(dy);
            if len > 1e-6 && len.is_finite() {
                let capped = len.min(radius_mm * 0.75);
                [dx * (capped / len), dy * (capped / len)]
            } else {
                [0.0, 0.0]
            }
        }
        _ => [0.0, 0.0],
    };

    let mut modified = 0usize;
    for row in r0..=r1 {
        let y = hf.origin[1] + row as f64 * hf.pixel_size_mm;
        for col in c0..=c1 {
            let x = hf.origin[0] + col as f64 * hf.pixel_size_mm;
            let r = (x - center[0]).hypot(y - center[1]);
            if r >= radius_mm {
                continue;
            }
            let w = 0.5 * (1.0 + (PI * r / radius_mm).cos());
            let idx = row * cols + col;
            let old_z = hf.z[idx];
            if preserve_zero_plane && old_z <= z_min + 1e-4 {
                continue;
            }
            match kind {
                SculptBrushKind::Raise => hf.z[idx] += strength * w,
                SculptBrushKind::Lower => hf.z[idx] -= strength * w,
                SculptBrushKind::Flatten => hf.z[idx] += (center_z - hf.z[idx]) * blend_s * w,
                SculptBrushKind::Smooth => {
                    let src = &snapshot.as_ref().unwrap().z;
                    let avg = 0.25
                        * (src[row * cols + col.saturating_sub(1)]
                            + src[row * cols + (col + 1).min(cols - 1)]
                            + src[row.saturating_sub(1) * cols + col]
                            + src[(row + 1).min(rows - 1) * cols + col]);
                    hf.z[idx] += (avg - hf.z[idx]) * blend_s * w;
                }
                SculptBrushKind::Smudge => {
                    if drag_vec[0].abs() > 1e-9 || drag_vec[1].abs() > 1e-9 {
                        let src_hf = snapshot.as_ref().unwrap();
                        let sx = x - drag_vec[0] * blend_s * w;
                        let sy = y - drag_vec[1] * blend_s * w;
                        if let Some(sampled) = src_hf.sample_bilinear(sx, sy) {
                            hf.z[idx] += (sampled - old_z) * blend_s * w;
                        }
                    }
                }
            }
            if (hf.z[idx] - old_z).abs() > 1e-12 {
                modified += 1;
            }
        }
    }
    Ok(modified)
}

/// Sparse per-cell delta representing one sculpting or filtering change (E11.3).
#[derive(Debug, Clone, PartialEq)]
pub struct ReliefDelta {
    pub width: usize,
    pub height: usize,
    /// `(cell_index, old_z, new_z)` for every cell modified by more than `1e-12 mm`.
    pub changes: Vec<(usize, f64, f64)>,
}

/// Bounded undo/redo stack storing sparse [`ReliefDelta`] entries so even large
/// heightfields (e.g. 512×512+) only retain modified cells per stroke.
#[derive(Debug, Clone)]
pub struct ReliefDeltaHistory {
    undo_stack: Vec<ReliefDelta>,
    redo_stack: Vec<ReliefDelta>,
    max_entries: usize,
}

impl Default for ReliefDeltaHistory {
    fn default() -> Self {
        Self::new(64)
    }
}

impl ReliefDeltaHistory {
    pub fn new(max_entries: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn record(&mut self, delta: ReliefDelta) {
        if delta.changes.is_empty() {
            return;
        }
        self.redo_stack.clear();
        self.undo_stack.push(delta);
        if self.undo_stack.len() > self.max_entries {
            let overflow = self.undo_stack.len() - self.max_entries;
            self.undo_stack.drain(0..overflow);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, hf: &mut Heightfield) -> Result<bool> {
        let Some(delta) = self.undo_stack.pop() else {
            return Ok(false);
        };
        if hf.cols != delta.width || hf.rows != delta.height {
            let (dw, dh) = (delta.width, delta.height);
            self.undo_stack.push(delta);
            anyhow::bail!(
                "Relief dimensions ({}×{}) do not match undo delta ({dw}×{dh})",
                hf.cols,
                hf.rows,
            );
        }
        for &(idx, old_z, _) in delta.changes.iter().rev() {
            if let Some(cell) = hf.z.get_mut(idx) {
                *cell = old_z;
            }
        }
        self.redo_stack.push(delta);
        Ok(true)
    }

    pub fn redo(&mut self, hf: &mut Heightfield) -> Result<bool> {
        let Some(delta) = self.redo_stack.pop() else {
            return Ok(false);
        };
        if hf.cols != delta.width || hf.rows != delta.height {
            let (dw, dh) = (delta.width, delta.height);
            self.redo_stack.push(delta);
            anyhow::bail!(
                "Relief dimensions ({}×{}) do not match redo delta ({dw}×{dh})",
                hf.cols,
                hf.rows,
            );
        }
        for &(idx, _, new_z) in &delta.changes {
            if let Some(cell) = hf.z.get_mut(idx) {
                *cell = new_z;
            }
        }
        self.undo_stack.push(delta);
        Ok(true)
    }
}

/// Compute a sparse cell-level diff between two identically sized heightfields.
pub fn diff_heightfields(before: &Heightfield, after: &Heightfield) -> Result<ReliefDelta> {
    ensure!(
        before.cols == after.cols && before.rows == after.rows && before.z.len() == after.z.len(),
        "Cannot diff heightfields of different dimensions"
    );
    let mut changes = Vec::new();
    for (idx, (&old_z, &new_z)) in before.z.iter().zip(after.z.iter()).enumerate() {
        if (new_z - old_z).abs() > 1e-12 {
            changes.push((idx, old_z, new_z));
        }
    }
    Ok(ReliefDelta {
        width: after.cols,
        height: after.rows,
        changes,
    })
}

/// Apply a sculpting brush stroke and record a sparse [`ReliefDelta`] touching
/// only cells within the brush's bounding window.
pub fn apply_sculpt_brush_with_delta(
    hf: &mut Heightfield,
    kind: SculptBrushKind,
    center: [f64; 2],
    radius_mm: f64,
    strength: f64,
) -> Result<ReliefDelta> {
    hf.validate()?;
    ensure!(
        center.iter().all(|v| v.is_finite()),
        "Brush center must be finite"
    );
    ensure!(
        radius_mm.is_finite() && radius_mm > 0.0,
        "Brush radius_mm must be finite and positive"
    );
    ensure!(
        strength.is_finite() && strength > 0.0,
        "Brush strength must be finite and positive"
    );
    let cols = hf.cols;
    let rows = hf.rows;
    let c0 = (((center[0] - radius_mm - hf.origin[0]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, cols as isize - 1) as usize;
    let c1 = (((center[0] + radius_mm - hf.origin[0]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, cols as isize - 1) as usize;
    let r0 = (((center[1] - radius_mm - hf.origin[1]) / hf.pixel_size_mm).floor() as isize)
        .clamp(0, rows as isize - 1) as usize;
    let r1 = (((center[1] + radius_mm - hf.origin[1]) / hf.pixel_size_mm).ceil() as isize)
        .clamp(0, rows as isize - 1) as usize;

    let mut saved = Vec::with_capacity((r1 - r0 + 1) * (c1 - c0 + 1));
    for row in r0..=r1 {
        for col in c0..=c1 {
            let idx = row * cols + col;
            saved.push((idx, hf.z[idx]));
        }
    }

    sculpt_brush(hf, kind, center, radius_mm, strength)?;

    let mut changes = Vec::new();
    for (idx, old_z) in saved {
        let new_z = hf.z[idx];
        if (new_z - old_z).abs() > 1e-12 {
            changes.push((idx, old_z, new_z));
        }
    }
    Ok(ReliefDelta {
        width: cols,
        height: rows,
        changes,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReliefSlice {
    pub index: usize,
    pub z_bottom_mm: f64,
    pub z_top_mm: f64,
    pub heightfield: Heightfield,
}

/// Partition a [`Heightfield`] into horizontal Z-slices of at most
/// `slice_thickness_mm` above `base_z` for multi-slab fabrication.
pub fn slice_heightfield_to_z_layers(
    hf: &Heightfield,
    slice_thickness_mm: f64,
    base_z: f64,
) -> Result<Vec<ReliefSlice>> {
    hf.validate()?;
    ensure!(
        slice_thickness_mm.is_finite() && slice_thickness_mm > 0.05,
        "slice_thickness_mm must be finite and > 0.05 mm"
    );
    let (_, z_max) = hf.z_range();
    ensure!(
        base_z.is_finite() && base_z < z_max - 1e-6,
        "base_z ({base_z}) must sit below relief peak ({z_max})"
    );

    let total_height = z_max - base_z;
    let count = (total_height / slice_thickness_mm).ceil() as usize;
    ensure!(count <= 500, "Too many Z slices ({count} > 500)");

    let mut slices = Vec::with_capacity(count);
    for idx in 0..count {
        let z_bottom_mm = base_z + idx as f64 * slice_thickness_mm;
        let z_top_mm = (z_bottom_mm + slice_thickness_mm).min(z_max);
        let sliced_z: Vec<f64> = hf
            .z
            .iter()
            .map(|&v| v.clamp(z_bottom_mm, z_top_mm) - z_bottom_mm)
            .collect();
        slices.push(ReliefSlice {
            index: idx,
            z_bottom_mm,
            z_top_mm,
            heightfield: Heightfield {
                cols: hf.cols,
                rows: hf.rows,
                origin: hf.origin,
                pixel_size_mm: hf.pixel_size_mm,
                z: sliced_z,
            },
        });
    }
    Ok(slices)
}

/// Parametric convex curved substrate onto which a planar relief can be draped.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CurvedSubstrateKind {
    /// Cylindrical arch curving along the X axis (crown runs parallel to Y).
    ArchX { radius_mm: f64 },
    /// Cylindrical arch curving along the Y axis (crown runs parallel to X).
    ArchY { radius_mm: f64 },
    /// Spherical dome curving radially in XY.
    Dome { radius_mm: f64 },
}

impl CurvedSubstrateKind {
    /// Evaluate substrate height [mm] relative to the outer boundary (`0.0` at edges, positive at center).
    pub fn eval_z(&self, x: f64, y: f64, center_x: f64, center_y: f64, half_w: f64, half_h: f64) -> Result<f64> {
        let (r, d, max_d) = match *self {
            Self::ArchX { radius_mm } => (radius_mm, (x - center_x).abs(), half_w),
            Self::ArchY { radius_mm } => (radius_mm, (y - center_y).abs(), half_h),
            Self::Dome { radius_mm } => (
                radius_mm,
                (x - center_x).hypot(y - center_y),
                half_w.hypot(half_h),
            ),
        };
        ensure!(
            r.is_finite() && r > max_d + 1e-4,
            "Curved substrate radius ({r:.2} mm) must exceed half-span ({max_d:.2} mm)"
        );
        let z_edge = (r * r - max_d * max_d).max(0.0).sqrt();
        let z_here = (r * r - d * d).max(0.0).sqrt();
        Ok(z_here - z_edge)
    }

    /// Peak crown height rise [mm] above the substrate edge.
    pub fn crown_rise_mm(&self, half_w: f64, half_h: f64) -> Result<f64> {
        self.eval_z(0.0, 0.0, 0.0, 0.0, half_w, half_h)
    }
}

/// Drape a planar [`Heightfield`] relief onto a convex curved material surface.
/// The relief's lowest Z is shifted to `0.0` and added on top of the curved substrate surface.
pub fn drape_heightfield_onto_curved_surface(
    hf: &Heightfield,
    substrate: CurvedSubstrateKind,
) -> Result<Heightfield> {
    hf.validate()?;
    let (hmin, hmax) = hf.bounds_xy();
    let cx = (hmin[0] + hmax[0]) * 0.5;
    let cy = (hmin[1] + hmax[1]) * 0.5;
    let hw = (hmax[0] - hmin[0]) * 0.5;
    let hh = (hmax[1] - hmin[1]) * 0.5;
    // Validate radius once up front.
    let _ = substrate.crown_rise_mm(hw, hh)?;
    let (z_min, _) = hf.z_range();
    let mut out = Vec::with_capacity(hf.z.len());
    for row in 0..hf.rows {
        let y = hf.origin[1] + row as f64 * hf.pixel_size_mm;
        for col in 0..hf.cols {
            let x = hf.origin[0] + col as f64 * hf.pixel_size_mm;
            let base_z = substrate.eval_z(x, y, cx, cy, hw, hh)?;
            let local_relief = hf.z[row * hf.cols + col] - z_min;
            out.push(base_z + local_relief);
        }
    }
    Ok(Heightfield {
        cols: hf.cols,
        rows: hf.rows,
        origin: hf.origin,
        pixel_size_mm: hf.pixel_size_mm,
        z: out,
    })
}

/// Build a smooth parametric [`crate::UvSurfacePatch`] representing `substrate` over `hf.bounds_xy()`.
pub fn curved_substrate_uv_patch(
    hf: &Heightfield,
    substrate: CurvedSubstrateKind,
    nu: usize,
    nv: usize,
) -> Result<crate::UvSurfacePatch> {
    hf.validate()?;
    let (hmin, hmax) = hf.bounds_xy();
    let cx = (hmin[0] + hmax[0]) * 0.5;
    let cy = (hmin[1] + hmax[1]) * 0.5;
    let hw = (hmax[0] - hmin[0]) * 0.5;
    let hh = (hmax[1] - hmin[1]) * 0.5;
    let _ = substrate.crown_rise_mm(hw, hh)?;
    crate::UvSurfacePatch::from_parametric_grid(nu, nv, [0.0, 1.0], [0.0, 1.0], |u, v| {
        let x = hmin[0] + u * (hmax[0] - hmin[0]);
        let y = hmin[1] + v * (hmax[1] - hmin[1]);
        let z = substrate.eval_z(x, y, cx, cy, hw, hh).unwrap_or(0.0);
        nalgebra::Point3::new(x, y, z)
    })
}

/// Invert relief heights vertically across `[z_min, z_max]` (Aspire negative/mold relief).
pub fn invert_heightfield(hf: &mut Heightfield) -> Result<()> {
    hf.validate()?;
    let (z_min, z_max) = hf.z_range();
    let sum = z_min + z_max;
    for v in &mut hf.z {
        *v = sum - *v;
    }
    Ok(())
}

/// Position and optionally Z-scale a relief inside a stock block of thickness `stock_height_mm`
/// leaving `gap_above_mm` clear material above the highest peak (Aspire Model Position in Material).
pub fn position_relief_in_stock(
    hf: &mut Heightfield,
    stock_height_mm: f64,
    gap_above_mm: f64,
    target_thickness_mm: Option<f64>,
) -> Result<()> {
    hf.validate()?;
    ensure!(
        stock_height_mm.is_finite() && stock_height_mm > 0.0,
        "stock_height_mm must be finite and positive"
    );
    ensure!(
        gap_above_mm.is_finite() && gap_above_mm >= 0.0,
        "gap_above_mm must be finite and non-negative"
    );
    let (z_min, z_max) = hf.z_range();
    let span = z_max - z_min;
    let scale_z = match target_thickness_mm {
        Some(t) => {
            ensure!(
                t.is_finite() && t > 0.0,
                "target_thickness_mm must be finite and positive"
            );
            ensure!(
                t + gap_above_mm <= stock_height_mm + 1e-6,
                "Relief thickness ({t:.2}) + gap above ({gap_above_mm:.2}) exceeds stock height ({stock_height_mm:.2})"
            );
            if span > 1e-9 { t / span } else { 1.0 }
        }
        None => {
            ensure!(
                gap_above_mm <= stock_height_mm + 1e-6,
                "gap_above_mm ({gap_above_mm:.2}) exceeds stock height ({stock_height_mm:.2})"
            );
            1.0
        }
    };
    let new_max_z = stock_height_mm - gap_above_mm;
    for v in &mut hf.z {
        *v = new_max_z - (z_max - *v) * scale_z;
    }
    Ok(())
}

/// Extract closed silhouette boundary vectors around relief pixels exceeding `threshold_z_mm`
/// via Marching Squares + Douglas–Peucker simplification (Aspire *Create Vector Boundary from Selected Component*).
pub fn extract_relief_boundary_vectors(
    hf: &Heightfield,
    threshold_z_mm: f64,
    simplify_tol_mm: f64,
) -> Result<Vec<crate::geometry2d::Path2>> {
    hf.validate()?;
    ensure!(threshold_z_mm.is_finite(), "threshold_z_mm must be finite");
    ensure!(
        simplify_tol_mm.is_finite() && simplify_tol_mm >= 0.0,
        "simplify_tol_mm must be finite and non-negative"
    );
    let (hmin, hmax) = hf.bounds_xy();
    // Pad grid by 1 cell below threshold so silhouettes touching the edge close cleanly.
    let pw = hf.cols + 2;
    let ph = hf.rows + 2;
    let pad_val = threshold_z_mm - 1.0;
    let mut padded = vec![pad_val; pw * ph];
    for r in 0..hf.rows {
        let src = &hf.z[r * hf.cols..(r + 1) * hf.cols];
        let dst = &mut padded[(r + 1) * pw + 1..(r + 1) * pw + 1 + hf.cols];
        dst.copy_from_slice(src);
    }
    let chains = crate::strategies::relief_cam::extract_iso_contours(
        &padded,
        pw,
        ph,
        hf.origin[0] - hf.pixel_size_mm,
        hf.origin[1] - hf.pixel_size_mm,
        hf.pixel_size_mm,
        threshold_z_mm,
    );
    let mut out = Vec::new();
    for mut poly in chains {
        for p in &mut poly {
            p[0] = p[0].clamp(hmin[0], hmax[0]);
            p[1] = p[1].clamp(hmin[1], hmax[1]);
        }
        let simp = if simplify_tol_mm > 0.0 {
            crate::strategies::relief_cam::simplify_polyline(&poly, simplify_tol_mm)
        } else {
            poly
        };
        if simp.len() >= 3 {
            let mut clean = simp;
            if clean
                .first()
                .zip(clean.last())
                .is_some_and(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-6)
            {
                clean.pop();
            }
            if clean.len() >= 3 {
                out.push(crate::geometry2d::Path2::polyline(clean, true)?);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_rail_sweep_builds_smooth_profile_across_widening_rails() {
        let rail_a = vec![[5.0, 2.0], [5.0, 38.0]];
        let rail_b = vec![[15.0, 2.0], [35.0, 38.0]];
        let section = vec![(0.0, 0.0), (0.5, 4.0), (1.0, 0.0)];

        let hf = two_rail_sweep(&rail_a, &rail_b, &section, true, [0.0, 0.0], 40.0, 40.0, 1.0)
            .unwrap();

        let low_mid = hf.sample_bilinear(10.0, 4.0).unwrap();
        let high_mid = hf.sample_bilinear(20.0, 36.0).unwrap();
        assert!(low_mid > 1.5 && high_mid > low_mid * 2.0, "low={low_mid}, high={high_mid}");
        assert!(hf.sample_bilinear(1.0, 20.0).unwrap().abs() < 1e-6);
    }

    #[test]
    fn gaussian_smoothing_reduces_sharp_spike_peak() {
        let mut hf = Heightfield {
            cols: 11,
            rows: 11,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            z: vec![0.0; 121],
        };
        hf.z[5 * 11 + 5] = 10.0;
        smooth_heightfield(&mut hf, 3, 1.0).unwrap();
        assert!(hf.z[5 * 11 + 5] < 4.0);
        assert!(hf.z[5 * 11 + 6] > 0.5);
    }

    #[test]
    fn sculpt_brush_raises_flattens_and_respects_radius() {
        let mut hf = Heightfield {
            cols: 21,
            rows: 21,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            z: vec![0.0; 441],
        };
        sculpt_brush(&mut hf, SculptBrushKind::Raise, [10.0, 10.0], 4.0, 5.0).unwrap();
        assert!((hf.z[10 * 21 + 10] - 5.0).abs() < 1e-6);
        assert!(hf.z[10 * 21 + 15].abs() < 1e-9);

        sculpt_brush(&mut hf, SculptBrushKind::Flatten, [10.0, 10.0], 4.0, 1.0).unwrap();
        // At r = 2 = R/2, cosine falloff weight is 0.5: 2.5 + (5.0 - 2.5) * 0.5 = 3.75
        assert!((hf.z[10 * 21 + 12] - 3.75).abs() < 1e-6);
    }

    #[test]
    fn z_layer_slicing_conserves_exact_total_relief_height() {
        let hf = Heightfield {
            cols: 4,
            rows: 4,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            z: (0..16).map(|i| i as f64 * 0.8).collect(),
        };
        let slices = slice_heightfield_to_z_layers(&hf, 3.0, 0.0).unwrap();
        assert_eq!(slices.len(), 4);
        for cell in 0..16 {
            let reconstructed: f64 = slices.iter().map(|s| s.heightfield.z[cell]).sum();
            assert!((reconstructed - hf.z[cell]).abs() < 1e-9);
        }
    }

    #[test]
    fn two_rail_sweep_multi_interpolates_sections_along_rails() {
        let rail_a = vec![[5.0, 2.0], [5.0, 38.0]];
        let rail_b = vec![[25.0, 2.0], [25.0, 38.0]];
        let low_sec = vec![(0.0, 0.0), (0.5, 2.0), (1.0, 0.0)];
        let high_sec = vec![(0.0, 0.0), (0.5, 8.0), (1.0, 0.0)];
        let hf = two_rail_sweep_multi(
            &rail_a,
            &rail_b,
            &[(0.0, low_sec), (1.0, high_sec)],
            false,
            [0.0, 0.0],
            30.0,
            40.0,
            1.0,
        )
        .unwrap();
        let z_start = hf.sample_bilinear(15.0, 2.0).unwrap();
        let z_mid = hf.sample_bilinear(15.0, 20.0).unwrap();
        let z_end = hf.sample_bilinear(15.0, 38.0).unwrap();
        assert!((z_start - 2.0).abs() < 0.15, "z_start={z_start}");
        assert!((z_mid - 5.0).abs() < 0.15, "z_mid={z_mid}");
        assert!((z_end - 8.0).abs() < 0.15, "z_end={z_end}");
    }

    #[test]
    fn extrude_and_weave_creates_modulated_ridge_along_curve() {
        let drive = vec![[2.0, 10.0], [38.0, 10.0]];
        let section = vec![(0.0, 0.0), (0.5, 4.0), (1.0, 0.0)];
        let hf = extrude_and_weave(
            &drive,
            &section,
            4.0,
            2.0,
            1.0, // sin(2*pi*s): peak at s=0.25 (x=11), trough at s=0.75 (x=29)
            [0.0, 0.0],
            40.0,
            20.0,
            1.0,
        )
        .unwrap();
        let z_peak = hf.sample_bilinear(11.0, 10.0).unwrap();
        let z_trough = hf.sample_bilinear(29.0, 10.0).unwrap();
        assert!(z_peak > 5.5 && z_trough < 2.5, "peak={z_peak}, trough={z_trough}");
    }

    #[test]
    fn turn_spin_profile_creates_radially_symmetric_bowl() {
        let profile = vec![(0.0, 1.0), (5.0, 3.0), (10.0, 7.0)];
        let hf = turn_spin_profile([15.0, 15.0], &profile, [0.0, 0.0], 30.0, 30.0, 1.0).unwrap();
        assert!((hf.sample_bilinear(15.0, 15.0).unwrap() - 1.0).abs() < 1e-6);
        let z_px = hf.sample_bilinear(20.0, 15.0).unwrap();
        let z_ny = hf.sample_bilinear(15.0, 10.0).unwrap();
        assert!((z_px - 3.0).abs() < 1e-6 && (z_ny - 3.0).abs() < 1e-6);
        assert!(hf.sample_bilinear(1.0, 1.0).unwrap().abs() < 1e-9);
    }

    #[test]
    fn offset_draft_and_clip_transform_heightfield_accurately() {
        let mut hf = Heightfield {
            cols: 21,
            rows: 21,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            z: vec![0.0; 441],
        };
        hf.z[10 * 21 + 10] = 10.0;
        apply_draft_angle(&mut hf, 45.0, 4).unwrap();
        // At 45°, max drop per 1 mm pixel is 1.0 mm -> neighbor at distance 1 should be >= 9.0
        assert!((hf.z[10 * 21 + 11] - 9.0).abs() < 1e-6);
        assert!((hf.z[10 * 21 + 13] - 7.0).abs() < 1e-6);

        offset_heightfield(&mut hf, 0.5).unwrap();
        assert!(hf.z[10 * 21 + 10] >= 10.5 - 1e-6);

        let rect = crate::geometry2d::Path2::rectangle(6.0, 6.0, 8.0, 8.0)
            .unwrap()
            .flatten(0.05, Default::default())
            .unwrap();
        let region = Region2::new(vec![rect], 0.05).unwrap();
        clip_heightfield_to_region(&mut hf, &region, true, -1.0).unwrap();
        assert!((hf.sample_bilinear(2.0, 2.0).unwrap() - (-1.0)).abs() < 1e-9);
        assert!(hf.sample_bilinear(10.0, 10.0).unwrap() > 10.0);
    }

    #[test]
    fn relief_delta_history_undoes_and_redoes_multi_stroke_sculpt_exact() {
        let mut hf = Heightfield {
            cols: 32,
            rows: 32,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            z: vec![1.0; 32 * 32],
        };
        let initial = hf.z.clone();
        let mut history = ReliefDeltaHistory::new(16);

        let d1 = apply_sculpt_brush_with_delta(&mut hf, SculptBrushKind::Raise, [10.0, 10.0], 5.0, 1.5).unwrap();
        assert!(!d1.changes.is_empty());
        let after_s1 = hf.z.clone();
        history.record(d1);

        let d2 = apply_sculpt_brush_with_delta(&mut hf, SculptBrushKind::Lower, [20.0, 20.0], 4.0, 0.8).unwrap();
        let after_s2 = hf.z.clone();
        history.record(d2);

        assert_eq!(history.undo_len(), 2);
        assert!(history.undo(&mut hf).unwrap());
        assert_eq!(hf.z, after_s1);
        assert!(history.undo(&mut hf).unwrap());
        assert_eq!(hf.z, initial);
        assert!(!history.undo(&mut hf).unwrap());
        assert!(history.redo(&mut hf).unwrap());
        assert_eq!(hf.z, after_s1);
        assert!(history.redo(&mut hf).unwrap());
        assert_eq!(hf.z, after_s2);
    }

    #[test]
    fn relief_delta_history_scales_sparsely_on_512x512_large_grid() {
        let mut hf = Heightfield {
            cols: 512,
            rows: 512,
            origin: [0.0, 0.0],
            pixel_size_mm: 0.5,
            z: vec![0.0; 512 * 512],
        };
        let mut history = ReliefDeltaHistory::new(32);
        let delta = apply_sculpt_brush_with_delta(&mut hf, SculptBrushKind::Raise, [128.0, 128.0], 10.0, 2.0).unwrap();
        // A 10 mm radius on a 0.5 mm grid touches ~1,250 cells (< 1% of 262,144).
        assert!(!delta.changes.is_empty() && delta.changes.len() < 12_000, "sparse delta size = {}", delta.changes.len());
        let peak = hf.z[256 * 512 + 256];
        assert!((peak - 2.0).abs() < 1e-9);
        history.record(delta);
        assert!(history.undo(&mut hf).unwrap());
        assert!(hf.z.iter().all(|&v| v == 0.0));
        assert!(history.redo(&mut hf).unwrap());
        assert!((hf.z[256 * 512 + 256] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn drape_heightfield_and_uv_patch_match_convex_arch_substrate() {
        let hf = Heightfield {
            cols: 41,
            rows: 21,
            origin: [-20.0, -10.0],
            pixel_size_mm: 1.0,
            z: (0..21)
                .flat_map(|_| (0..41).map(|c| if (15..=25).contains(&c) { 5.0 } else { 2.0 }))
                .collect(),
        };
        let substrate = CurvedSubstrateKind::ArchX { radius_mm: 50.0 };
        let draped = drape_heightfield_onto_curved_surface(&hf, substrate).unwrap();
        let edge_z = draped.sample_bilinear(-20.0, 0.0).unwrap();
        let center_z = draped.sample_bilinear(0.0, 0.0).unwrap();
        let expected_rise = 50.0 - (50.0_f64 * 50.0 - 20.0 * 20.0).sqrt();
        assert!(edge_z.abs() < 1e-6, "edge_z={edge_z}");
        assert!(
            (center_z - (expected_rise + 3.0)).abs() < 1e-3,
            "center_z={center_z}, expected={}",
            expected_rise + 3.0
        );

        // Reject radius smaller than half-span
        assert!(
            drape_heightfield_onto_curved_surface(&hf, CurvedSubstrateKind::ArchX { radius_mm: 10.0 })
                .is_err()
        );

        // Build UV patch and map a planar toolpath onto the arch with tilted normals
        let patch = curved_substrate_uv_patch(&hf, substrate, 16, 8).unwrap();
        let mut tp = crate::Toolpath::new(1, crate::OperationType::Finishing, "Arch UV");
        for x in [-18.0, 0.0, 18.0] {
            tp.points.push(crate::ToolpathPoint {
                position: nalgebra::Point3::new(x, 0.0, 1.0),
                orientation: nalgebra::Vector3::z_axis(),
                feed_rate: 800.0,
                move_type: crate::MoveType::Linear,
            });
        }
        let (mapped, rep) = crate::map_toolpath_uv(
            &tp,
            &patch,
            &crate::UvMapParams {
                xy_origin: [-20.0, -10.0],
                xy_size: [40.0, 20.0],
                align_to_normal: true,
                max_segment_mm: Some(2.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rep.out_of_chart_points, 0);
        assert!(mapped.points[0].orientation.into_inner().x < -0.2);
        assert!(mapped.points.last().unwrap().orientation.into_inner().x > 0.2);
    }
}
