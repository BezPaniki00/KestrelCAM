use std::collections::{HashMap, VecDeque};

use anyhow::Result;
use nalgebra::{Point3, Unit, Vector3};
use parry3d::query::RayCast;
use serde::{Deserialize, Serialize};

use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::tool::Tool;
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};

use super::traits::ToolpathStrategy;

/// Simultaneous 5-axis swarf (flank) milling.
///
/// The side face (flank) of the cutter is held tangent to a ruled surface.
/// Ideal for blades, turbine vanes, and near-vertical ruled walls.
///
/// # Limits of the current ruling extraction
///
/// Rulings are found by casting rays inward from a circle centred on the
/// model's bounding box, one per degree. That only reaches surfaces visible
/// from the centre, so the strategy is limited to **star-convex** walls: a
/// re-entrant pocket, an undercut, or an internal boss shadows itself and its
/// rulings are simply missed (never mis-cut — the raycast returns nothing and
/// the ruling is skipped). Driving swarf from explicit surface geometry rather
/// than a radial scan would lift the restriction.
pub struct Swarf5Axis;

/// Tuning parameters for [`Swarf5Axis`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Swarf5AxisParams {
    /// Top Z level of the wall to swarf [mm].
    pub z_top: f64,
    /// Bottom Z level of the wall to swarf [mm].
    pub z_bottom: f64,
    /// Number of passes along the ruled surface [1..].
    pub num_passes: usize,
    /// Axial step-down between passes [mm].
    pub step_down: f64,
    /// Cutting feed rate [mm/min].
    pub feed_rate: f64,
    /// Compensate for tool overhang / deflection.
    pub overhang_compensation: bool,
}

impl Default for Swarf5AxisParams {
    fn default() -> Self {
        Swarf5AxisParams {
            z_top: 10.0,
            z_bottom: 0.0,
            num_passes: 1,
            step_down: 5.0,
            feed_rate: 500.0,
            overhang_compensation: false,
        }
    }
}

/// Direction to offset a flank-contact point by the tool radius.
///
/// * `hit_normal` — surface normal reported by the raycast, of arbitrary sign.
/// * `outward` — direction from the scan centre toward the ray origin; the
///   true outward normal must point back this way, which is how the sign
///   ambiguity in `hit_normal` is resolved. Getting this wrong offsets the
///   cutter *into* the wall.
/// * `ruling` — unit tool-axis / ruling direction.
///
/// Returns `None` when the face is perpendicular to the ruling (a floor or a
/// roof, not a wall), where no flank contact exists and the projection would
/// otherwise normalize a zero vector into NaNs.
fn flank_offset_dir(
    hit_normal: &nalgebra::Vector3<f32>,
    outward: &nalgebra::Vector3<f64>,
    ruling: &nalgebra::Vector3<f64>,
) -> Option<nalgebra::Vector3<f64>> {
    let mut n = nalgebra::Vector3::new(
        hit_normal.x as f64,
        hit_normal.y as f64,
        hit_normal.z as f64,
    );
    if n.dot(outward) < 0.0 {
        n = -n; // flip to the outward-facing side
    }
    // Strip the component along the ruling: what remains is the in-plane
    // direction the cutter radius spans.
    let perp = n - ruling * n.dot(ruling);
    if perp.norm() < 1e-9 {
        return None;
    }
    Some(perp.normalize())
}

fn quantize_pt(p: Point3<f64>, scale: f64) -> (i64, i64, i64) {
    (
        (p.x * scale).round() as i64,
        (p.y * scale).round() as i64,
        (p.z * scale).round() as i64,
    )
}

fn slice_triangle_at_z(
    verts: [Point3<f64>; 3],
    z: f64,
) -> Option<(Point3<f64>, Point3<f64>)> {
    let above = [verts[0].z >= z, verts[1].z >= z, verts[2].z >= z];
    let cnt = above.iter().filter(|&&b| b).count();
    if cnt == 0 || cnt == 3 {
        return None;
    }
    let mut hits = Vec::with_capacity(2);
    for &(i0, i1) in &[(0usize, 1usize), (1, 2), (2, 0)] {
        if above[i0] != above[i1] {
            let dz = verts[i1].z - verts[i0].z;
            let t = if dz.abs() > 1e-12 {
                ((z - verts[i0].z) / dz).clamp(0.0, 1.0)
            } else {
                0.5
            };
            hits.push(Point3::from(verts[i0].coords.lerp(&verts[i1].coords, t)));
        }
    }
    if hits.len() == 2 && (hits[0] - hits[1]).norm() > 1e-7 {
        Some((hits[0], hits[1]))
    } else {
        None
    }
}

fn closest_point_on_segment(p: Point3<f64>, a: Point3<f64>, b: Point3<f64>) -> Point3<f64> {
    let ab = b - a;
    let len2 = ab.norm_squared();
    if len2 <= 1e-12 {
        return a;
    }
    let t = ((p - a).dot(&ab) / len2).clamp(0.0, 1.0);
    a + ab * t
}

fn extract_flank_cluster_rulings(
    model: &WorkpieceModel,
    params: &Swarf5AxisParams,
    tool_r: f64,
) -> Vec<(Point3<f64>, Point3<f64>)> {
    let verts = model.mesh.vertices();
    let tris = model.mesh.indices();
    if tris.is_empty() || verts.is_empty() {
        return Vec::new();
    }
    let z_lo = params.z_top.min(params.z_bottom);
    let z_hi = params.z_top.max(params.z_bottom);
    if z_hi - z_lo <= 1e-4 {
        return Vec::new();
    }
    let eps = ((z_hi - z_lo) * 1e-3).min(0.01).max(1e-5);
    let z_lo_s = z_lo + eps;
    let z_hi_s = z_hi - eps;

    let mut tri_verts = Vec::with_capacity(tris.len());
    let mut tri_normals = Vec::with_capacity(tris.len());
    let mut is_flank = vec![false; tris.len()];
    let mut edge_tris: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<usize>> = HashMap::new();

    for (ti, idx) in tris.iter().enumerate() {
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
        let raw = (b - a).cross(&(c - a));
        let len = raw.norm();
        let n = if len > 1e-9 {
            raw / len
        } else {
            Vector3::z()
        };
        let tz_min = a.z.min(b.z).min(c.z);
        let tz_max = a.z.max(b.z).max(c.z);
        if len > 1e-9 && n.z.abs() < 0.7 && tz_max >= z_lo_s && tz_min <= z_hi_s {
            is_flank[ti] = true;
            let keys = [
                quantize_pt(a, 1e4),
                quantize_pt(b, 1e4),
                quantize_pt(c, 1e4),
            ];
            for e in [(keys[0], keys[1]), (keys[1], keys[2]), (keys[2], keys[0])] {
                let ek = if e.0 <= e.1 { e } else { (e.1, e.0) };
                edge_tris.entry(ek).or_default().push(ti);
            }
        }
        tri_verts.push([a, b, c]);
        tri_normals.push(n);
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); tris.len()];
    for list in edge_tris.values() {
        if list.len() >= 2 {
            for &i in list {
                for &j in list {
                    if i != j {
                        adj[i].push(j);
                    }
                }
            }
        }
    }

    let mut visited = vec![false; tris.len()];
    let mut out = Vec::new();

    for seed in 0..tris.len() {
        if !is_flank[seed] || visited[seed] {
            continue;
        }
        let mut cluster = Vec::new();
        let mut queue = VecDeque::new();
        queue.push_back(seed);
        visited[seed] = true;
        while let Some(ti) = queue.pop_front() {
            cluster.push(ti);
            for &nb in &adj[ti] {
                if !visited[nb] {
                    visited[nb] = true;
                    queue.push_back(nb);
                }
            }
        }

        let mut top_segs: Vec<(Point3<f64>, Point3<f64>, Vector3<f64>)> = Vec::new();
        let mut bot_segs: Vec<(Point3<f64>, Point3<f64>, Vector3<f64>)> = Vec::new();
        for &ti in &cluster {
            let tv = tri_verts[ti];
            let tn = tri_normals[ti];
            if let Some((p0, p1)) = slice_triangle_at_z(tv, z_hi_s) {
                top_segs.push((p0, p1, tn));
            }
            if let Some((p0, p1)) = slice_triangle_at_z(tv, z_lo_s) {
                bot_segs.push((p0, p1, tn));
            }
        }
        if top_segs.is_empty() || bot_segs.is_empty() {
            continue;
        }

        // Chain top segments into ordered polylines along the flank wall.
        let mut seg_adj: HashMap<(i64, i64, i64), Vec<(usize, bool)>> = HashMap::new();
        for (si, &(a, b, _)) in top_segs.iter().enumerate() {
            seg_adj
                .entry(quantize_pt(a, 1e3))
                .or_default()
                .push((si, true));
            seg_adj
                .entry(quantize_pt(b, 1e3))
                .or_default()
                .push((si, false));
        }

        let mut used = vec![false; top_segs.len()];
        for s0 in 0..top_segs.len() {
            if used[s0] {
                continue;
            }
            used[s0] = true;
            let (a0, b0, n0) = top_segs[s0];
            let mut chain: Vec<(Point3<f64>, Point3<f64>, Vector3<f64>)> = vec![(a0, b0, n0)];

            // Extend forward
            loop {
                let tail = chain.last().unwrap().1;
                let key = quantize_pt(tail, 1e3);
                let next_seg = seg_adj.get(&key).and_then(|cands| {
                    cands.iter().copied().find(|&(si, _)| !used[si])
                });
                if let Some((si, is_start)) = next_seg {
                    used[si] = true;
                    let (sa, sb, sn) = top_segs[si];
                    if is_start {
                        chain.push((sa, sb, sn));
                    } else {
                        chain.push((sb, sa, sn));
                    }
                } else {
                    break;
                }
            }
            // Extend backward
            loop {
                let head = chain.first().unwrap().0;
                let key = quantize_pt(head, 1e3);
                let prev_seg = seg_adj.get(&key).and_then(|cands| {
                    cands.iter().copied().find(|&(si, _)| !used[si])
                });
                if let Some((si, is_start)) = prev_seg {
                    used[si] = true;
                    let (sa, sb, sn) = top_segs[si];
                    if is_start {
                        chain.insert(0, (sb, sa, sn));
                    } else {
                        chain.insert(0, (sa, sb, sn));
                    }
                } else {
                    break;
                }
            }

            // Merge consecutive collinear segments sharing the same flank normal
            // (including closed-loop wrap-around) so triangulated planar walls
            // are treated as continuous wall segments before corner trimming.
            let mut merged: Vec<(Point3<f64>, Point3<f64>, Vector3<f64>)> =
                Vec::with_capacity(chain.len());
            for (p0, p1, n) in chain {
                let seg_v = p1 - p0;
                let seg_l = seg_v.norm();
                if seg_l <= 1e-6 {
                    continue;
                }
                if let Some(last) = merged.last_mut() {
                    let last_v = last.1 - last.0;
                    let last_l = last_v.norm();
                    if last_l > 1e-6
                        && (last.1 - p0).norm() < 1e-2
                        && last.2.dot(&n) > 0.999
                        && (last_v / last_l).dot(&(seg_v / seg_l)) > 0.999
                    {
                        last.1 = p1;
                        continue;
                    }
                }
                merged.push((p0, p1, n));
            }
            if merged.len() >= 2 {
                let first = merged[0];
                let last = *merged.last().unwrap();
                let v0 = first.1 - first.0;
                let v1 = last.1 - last.0;
                let l0 = v0.norm();
                let l1 = v1.norm();
                if l0 > 1e-6
                    && l1 > 1e-6
                    && (last.1 - first.0).norm() < 1e-2
                    && last.2.dot(&first.2) > 0.999
                    && (v1 / l1).dot(&(v0 / l0)) > 0.999
                {
                    merged[0].0 = last.0;
                    merged.pop();
                }
            }

            let is_closed =
                merged.len() >= 3 && (merged.last().unwrap().1 - merged[0].0).norm() < 1e-2;

            // Sample each flank segment using its own per-segment normal (never
            // blending normals across sharp corners) and trim concave corners by
            // `tool_r` so the cutter flank never gouges adjacent pocket walls.
            let mut sampled: Vec<(Point3<f64>, Vector3<f64>)> = Vec::new();
            for idx in 0..merged.len() {
                let (p0, p1, n_curr) = merged[idx];
                let seg_vec = p1 - p0;
                let seg_len = seg_vec.norm();
                if seg_len <= 1e-6 {
                    continue;
                }
                let d_curr = nalgebra::Vector2::new(seg_vec.x, seg_vec.y);
                let d_curr_norm = d_curr.norm();
                let n_curr_xy_raw = nalgebra::Vector2::new(n_curr.x, n_curr.y);
                let n_curr_xy_norm = n_curr_xy_raw.norm();

                let mut trim_start = 0.0_f64;
                let mut trim_end = 0.0_f64;
                if d_curr_norm > 1e-6 && n_curr_xy_norm > 1e-6 && tool_r > 0.0 {
                    let d_curr_xy = d_curr / d_curr_norm;
                    let n_curr_xy = n_curr_xy_raw / n_curr_xy_norm;

                    let prev_idx = if idx > 0 {
                        Some(idx - 1)
                    } else if is_closed {
                        Some(merged.len() - 1)
                    } else {
                        None
                    };
                    if let Some(pi) = prev_idx {
                        if (merged[pi].1 - p0).norm() < 1e-2 {
                            let n_prev = merged[pi].2;
                            let n_prev_xy_raw = nalgebra::Vector2::new(n_prev.x, n_prev.y);
                            if n_prev_xy_raw.norm() > 1e-6 {
                                let n_prev_xy = n_prev_xy_raw.normalize();
                                let approach = d_curr_xy.dot(&n_prev_xy);
                                let denom = 1.0 + n_prev_xy.dot(&n_curr_xy);
                                if approach > 1e-3 && denom > 1e-3 {
                                    trim_start = (tool_r * approach / denom).max(0.0);
                                }
                            }
                        }
                    }

                    let next_idx = if idx + 1 < merged.len() {
                        Some(idx + 1)
                    } else if is_closed {
                        Some(0)
                    } else {
                        None
                    };
                    if let Some(ni) = next_idx {
                        if (p1 - merged[ni].0).norm() < 1e-2 {
                            let n_next = merged[ni].2;
                            let n_next_xy_raw = nalgebra::Vector2::new(n_next.x, n_next.y);
                            if n_next_xy_raw.norm() > 1e-6 {
                                let n_next_xy = n_next_xy_raw.normalize();
                                let depart = -d_curr_xy.dot(&n_next_xy);
                                let denom = 1.0 + n_curr_xy.dot(&n_next_xy);
                                if depart > 1e-3 && denom > 1e-3 {
                                    trim_end = (tool_r * depart / denom).max(0.0);
                                }
                            }
                        }
                    }
                }

                let t_start = (trim_start / seg_len).clamp(0.0, 1.0);
                let t_end = (1.0 - trim_end / seg_len).clamp(0.0, 1.0);
                if t_start >= t_end - 1e-6 {
                    continue;
                }
                let sp0 = Point3::from(p0.coords.lerp(&p1.coords, t_start));
                let sp1 = Point3::from(p0.coords.lerp(&p1.coords, t_end));
                let trimmed_len = (sp1 - sp0).norm();
                let n_sub = (trimmed_len / 1.0).ceil().max(1.0) as usize;
                for k in 0..=n_sub {
                    let t = k as f64 / n_sub as f64;
                    let p = Point3::from(sp0.coords.lerp(&sp1.coords, t));
                    sampled.push((p, n_curr));
                }
            }

            for (p_top_s, n_top) in sampled {
                // Match with closest bottom segment point with compatible normal.
                let mut best_aligned: Option<(f64, Point3<f64>, Vector3<f64>)> = None;
                let mut best_any: Option<(f64, Point3<f64>, Vector3<f64>)> = None;
                for &(ba, bb, bn) in &bot_segs {
                    let cp = closest_point_on_segment(p_top_s, ba, bb);
                    let d2 = (cp - p_top_s).norm_squared();
                    if bn.dot(&n_top) > 0.25
                        && best_aligned.is_none_or(|(bd, _, _)| d2 < bd)
                    {
                        best_aligned = Some((d2, cp, bn));
                    }
                    if best_any.is_none_or(|(bd, _, _)| d2 < bd) {
                        best_any = Some((d2, cp, bn));
                    }
                }
                let Some((_, p_bot_s, n_bot)) = best_aligned.or(best_any) else {
                    continue;
                };

                let raw_ruling = p_top_s - p_bot_s;
                let dz = raw_ruling.z;
                if dz.abs() <= 1e-6 || raw_ruling.norm() <= 1e-6 {
                    continue;
                }
                let p_top = p_bot_s + raw_ruling * ((z_hi - p_bot_s.z) / dz);
                let p_bot = p_bot_s + raw_ruling * ((z_lo - p_bot_s.z) / dz);
                let ruling = p_top - p_bot;
                if ruling.norm() <= 1e-6 {
                    continue;
                }
                let u = ruling.normalize();
                let n_top_f32 = Vector3::new(n_top.x as f32, n_top.y as f32, n_top.z as f32);
                let n_bot_f32 = Vector3::new(n_bot.x as f32, n_bot.y as f32, n_bot.z as f32);
                let (Some(off_top), Some(off_bot)) = (
                    flank_offset_dir(&n_top_f32, &n_top, &u),
                    flank_offset_dir(&n_bot_f32, &n_bot, &u),
                ) else {
                    continue;
                };
                out.push((p_top + off_top * tool_r, p_bot + off_bot * tool_r));
            }
        }
    }
    out
}

impl ToolpathStrategy for Swarf5Axis {
    type Params = Swarf5AxisParams;

    fn name(&self) -> &str {
        "Swarf 5-Axis"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &Swarf5AxisParams,
    ) -> Result<Vec<Toolpath>> {
        use parry3d::query::Ray;

        let mut tp = Toolpath::new(tool.id, OperationType::Finishing, "Swarf 5-Axis Finishing");

        let tool_r = tool.shape.diameter() / 2.0;
        let aabb = &model.aabb;
        let center_x = (aabb.mins.x + aabb.maxs.x) as f64 * 0.5;
        let center_y = (aabb.mins.y + aabb.maxs.y) as f64 * 0.5;
        let scan_r =
            (aabb.maxs.x - aabb.mins.x).max(aabb.maxs.y - aabb.mins.y) as f64 + tool_r + 10.0;

        let (z_lo, z_hi) = (
            params.z_bottom.min(params.z_top),
            params.z_bottom.max(params.z_top),
        );

        let ang_steps = 360;
        let mut rulings = Vec::new();

        for i in 0..=ang_steps {
            crate::toolpath::cancellation::checkpoint()?;
            let angle = (i as f64).to_radians();
            let dir = Vector3::new(angle.cos(), angle.sin(), 0.0);

            // Raycast at top and bottom to find the wall boundaries
            let start_top = Point3::new(center_x, center_y, z_hi) + dir * scan_r;
            let ray_top = Ray::new(start_top.cast::<f32>(), (-dir).cast::<f32>());

            let start_bot = Point3::new(center_x, center_y, z_lo) + dir * scan_r;
            let ray_bot = Ray::new(start_bot.cast::<f32>(), (-dir).cast::<f32>());

            if let (Some(hit_top), Some(hit_bot)) = (
                model
                    .mesh
                    .cast_local_ray_and_get_normal(&ray_top, scan_r as f32 * 2.0, true),
                model
                    .mesh
                    .cast_local_ray_and_get_normal(&ray_bot, scan_r as f32 * 2.0, true),
            ) {
                let p_top = ray_top.point_at(hit_top.time_of_impact).cast::<f64>();
                let p_bot = ray_bot.point_at(hit_bot.time_of_impact).cast::<f64>();

                // The ruling direction is also the tool axis for this station.
                let ruling = p_top - p_bot;
                if ruling.norm() < 1e-9 {
                    continue; // degenerate — top and bottom hits coincide
                }
                let u = ruling.normalize();

                // Offset each end by the tool radius to put the *flank* on the
                // wall. The offset must run along the surface normal with the
                // ruling component removed, so it is perpendicular to the tool
                // axis — that perpendicular distance is what the cutter radius
                // actually spans.
                //
                // Flattening the normal into the XY plane instead is only
                // equivalent for a perfectly vertical wall. On a tapered ruled
                // surface the flattened direction is too long by 1/sin(tilt),
                // so the wall is systematically over- or under-cut by an error
                // that grows with the tilt.
                let (Some(n_top), Some(n_bot)) = (
                    flank_offset_dir(&hit_top.normal, &dir, &u),
                    flank_offset_dir(&hit_bot.normal, &dir, &u),
                ) else {
                    continue; // face is perpendicular to the ruling — not a wall
                };

                let contact_top = p_top + n_top * tool_r;
                let contact_bot = p_bot + n_bot * tool_r;

                rulings.push((contact_top, contact_bot));
            }
        }

        // Augment with flank-face cluster rulings (catches internal pockets & re-entrant walls)
        let cluster_rulings = extract_flank_cluster_rulings(model, params, tool_r);
        for (ct, cb) in cluster_rulings {
            let dup = rulings
                .iter()
                .any(|(rt, rb)| (ct - *rt).norm() < 0.5 && (cb - *rb).norm() < 0.5);
            if !dup {
                rulings.push((ct, cb));
            }
        }

        if rulings.is_empty() {
            // No flank-contact points found — return the empty toolpath rather
            // than an empty Vec so the UI's G-code terminal still shows the
            // post-detected mode header instead of vanishing.
            return Ok(vec![tp]);
        }

        let safe_z = z_hi + 10.0;

        // Initial rapid to start
        let first_ruling = rulings[0];
        tp.points.push(ToolpathPoint {
            position: Point3::new(first_ruling.0.x, first_ruling.0.y, safe_z),
            orientation: Vector3::z_axis(),
            feed_rate: 0.0,
            move_type: MoveType::Rapid,
        });

        // Generate passes. If step_down is provided, we can do multiple axial levels.
        // For simple swarf, we usually do one pass at the bottom, but the tool side
        // contacts the whole ruling.
        let wall_height = z_hi - z_lo;
        let num_axial_passes = if params.step_down > 0.0 {
            (wall_height / params.step_down).ceil() as usize
        } else {
            1
        };

        for pass in 1..=num_axial_passes {
            crate::toolpath::cancellation::checkpoint()?;
            let t_axial = pass as f64 / num_axial_passes as f64;

            // Compute the start position of this pass (first ruling at the
            // interpolated axial height) so we can rapid-over to it at
            // safe-Z before the first cut. Without this the LeadIn would
            // fly diagonally from safe-Z straight into the wall mid-height.
            let (top0, bot0) = rulings[0];
            let start_pos = bot0.coords.lerp(&top0.coords, 1.0 - t_axial);
            tp.points.push(ToolpathPoint {
                position: Point3::new(start_pos.x, start_pos.y, safe_z),
                orientation: Vector3::z_axis(),
                feed_rate: 0.0,
                move_type: MoveType::Rapid,
            });

            let mut pass_start = tp.points.len();
            let mut prev_ruling: Option<(Point3<f64>, Point3<f64>)> = None;
            for &(top, bot) in &rulings {
                let raw_axis = if top.z >= bot.z {
                    top - bot
                } else {
                    bot - top
                };
                let tool_axis = Unit::new_normalize(raw_axis);
                // The tool tip position for a flank cut is interpolated along the ruling
                let pos = bot.coords.lerp(&top.coords, 1.0 - t_axial);

                let jumped = prev_ruling.is_some_and(|(pt, pb)| {
                    (top - pt).norm() > 5.0 || (bot - pb).norm() > 5.0
                });
                if jumped {
                    tp.finish_pass(pass_start);
                    let last_pt = tp.points.last().unwrap().position;
                    tp.points.push(ToolpathPoint {
                        position: Point3::new(last_pt.x, last_pt.y, safe_z),
                        orientation: Vector3::z_axis(),
                        feed_rate: 0.0,
                        move_type: MoveType::Retract,
                    });
                    tp.points.push(ToolpathPoint {
                        position: Point3::new(pos.x, pos.y, safe_z),
                        orientation: Vector3::z_axis(),
                        feed_rate: 0.0,
                        move_type: MoveType::Rapid,
                    });
                    pass_start = tp.points.len();
                    tp.points.push(ToolpathPoint {
                        position: Point3::from(pos),
                        orientation: tool_axis,
                        feed_rate: params.feed_rate * 0.5,
                        move_type: MoveType::LeadIn,
                    });
                } else {
                    let is_first = prev_ruling.is_none();
                    tp.points.push(ToolpathPoint {
                        position: Point3::from(pos),
                        orientation: tool_axis,
                        feed_rate: if is_first {
                            params.feed_rate * 0.5
                        } else {
                            params.feed_rate
                        },
                        move_type: if is_first {
                            MoveType::LeadIn
                        } else {
                            MoveType::Linear
                        },
                    });
                }
                prev_ruling = Some((top, bot));
            }
            tp.finish_pass(pass_start);

            // Retract if there are more passes
            if pass < num_axial_passes {
                let last = tp.points.last().unwrap().position;
                tp.points.push(ToolpathPoint {
                    position: Point3::new(last.x, last.y, safe_z),
                    orientation: Vector3::z_axis(),
                    feed_rate: 0.0,
                    move_type: MoveType::Retract,
                });
            }
        }

        // Final retract
        let last = tp.points.last().unwrap().position;
        tp.points.push(ToolpathPoint {
            position: Point3::new(last.x, last.y, safe_z),
            orientation: Vector3::z_axis(),
            feed_rate: 0.0,
            move_type: MoveType::Retract,
        });

        Ok(vec![tp])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StockShape, WorkpieceModel};
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    /// A simple closed wall — four-sided pyramid trunk so the swarf
    /// raycaster finds rulings all around.
    fn wall_model() -> WorkpieceModel {
        let verts = vec![
            PPoint::new(-5.0, -5.0, 0.0),
            PPoint::new(5.0, -5.0, 0.0),
            PPoint::new(5.0, 5.0, 0.0),
            PPoint::new(-5.0, 5.0, 0.0),
            PPoint::new(-5.0, -5.0, 10.0),
            PPoint::new(5.0, -5.0, 10.0),
            PPoint::new(5.0, 5.0, 10.0),
            PPoint::new(-5.0, 5.0, 10.0),
        ];
        let tris = vec![
            [0u32, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
            },
        )
    }

    /// A tapered wall must be offset along the true (3D) normal.
    ///
    /// Regression: the offset direction used to have its Z zeroed, which is
    /// only correct for a vertical wall. On a wall leaning by θ the flattened
    /// direction is longer than the real perpendicular by 1/cos θ, so the
    /// cutter was pushed too far out — an undercut that grows with the tilt.
    #[test]
    fn tapered_wall_offsets_along_true_normal() {
        use nalgebra::Vector3;

        // Wall leaning 30° from vertical, running along +Y; outward is +X.
        // Ruling (tool axis) = (sin30, 0, cos30), outward normal = (cos30, 0, −sin30).
        let t = 30_f64.to_radians();
        let ruling = Vector3::new(t.sin(), 0.0, t.cos());
        let normal = nalgebra::Vector3::new(t.cos() as f32, 0.0, -t.sin() as f32);
        let outward = Vector3::new(1.0, 0.0, 0.0);

        let d = flank_offset_dir(&normal, &outward, &ruling).unwrap();

        // Exactly the surface normal, and exactly perpendicular to the axis.
        assert!((d.x - t.cos()).abs() < 1e-12, "x = {}", d.x);
        assert!((d.z + t.sin()).abs() < 1e-12, "z = {}", d.z);
        assert!(
            d.dot(&ruling).abs() < 1e-12,
            "offset must be ⊥ to the tool axis"
        );

        // The old flattened direction was (1, 0, 0): out by cos30 ≈ 0.866 in
        // the wall-normal direction, i.e. 13% of the tool radius.
        let flattened = Vector3::new(1.0, 0.0, 0.0);
        assert!(
            (flattened.dot(&d) - 1.0).abs() > 0.1,
            "flattening should differ measurably on a 30° wall"
        );
    }

    /// A vertical wall is the case flattening got right — behaviour there is
    /// unchanged.
    #[test]
    fn vertical_wall_offset_matches_flattened_normal() {
        use nalgebra::Vector3;
        let ruling = Vector3::new(0.0, 0.0, 1.0);
        let normal = nalgebra::Vector3::new(1.0f32, 0.0, 0.0);
        let d = flank_offset_dir(&normal, &Vector3::new(1.0, 0.0, 0.0), &ruling).unwrap();
        assert!((d - Vector3::new(1.0, 0.0, 0.0)).norm() < 1e-12);
    }

    /// An inward-facing normal is flipped rather than trusted — otherwise the
    /// tool is offset into the part by a full radius.
    #[test]
    fn inward_facing_normal_is_flipped_outward() {
        use nalgebra::Vector3;
        let ruling = Vector3::new(0.0, 0.0, 1.0);
        let inward = nalgebra::Vector3::new(-1.0f32, 0.0, 0.0);
        let d = flank_offset_dir(&inward, &Vector3::new(1.0, 0.0, 0.0), &ruling).unwrap();
        assert!(d.x > 0.0, "offset must point away from the part, got {d:?}");
    }

    /// A floor has no flank contact and is skipped, not turned into NaNs.
    #[test]
    fn face_perpendicular_to_ruling_is_skipped() {
        use nalgebra::Vector3;
        let ruling = Vector3::new(0.0, 0.0, 1.0);
        let floor = nalgebra::Vector3::new(0.0f32, 0.0, 1.0);
        assert!(flank_offset_dir(&floor, &Vector3::new(0.0, 0.0, 1.0), &ruling).is_none());
    }

    #[test]
    fn between_pass_first_move_is_rapid_at_safe_z() {
        // Regression: multi-axial-pass swarf used to start each new pass
        // with a LeadIn directly from safe-Z to a mid-height point on the
        // wall, slicing diagonally through the part.
        let model = wall_model();
        let tool = crate::tool::Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let params = Swarf5AxisParams {
            z_top: 10.0,
            z_bottom: 0.0,
            num_passes: 1,
            step_down: 2.5, // forces 4 axial passes
            feed_rate: 500.0,
            overhang_compensation: false,
        };
        let paths = Swarf5Axis
            .generate(&model, &tool, &machine, &params)
            .unwrap();
        assert!(!paths.is_empty());
        let tp = &paths[0];
        let safe_z = params.z_top.max(params.z_bottom) + 10.0;

        // After every Retract there must be either end-of-toolpath or a
        // Rapid (not a LeadIn) at safe_z.
        for i in 0..tp.points.len().saturating_sub(1) {
            if tp.points[i].move_type == MoveType::Retract {
                let next = &tp.points[i + 1];
                assert!(
                    next.move_type == MoveType::Rapid,
                    "expected Rapid after Retract, got {:?} (regression: \
                     bare LeadIn would slice into the wall)",
                    next.move_type,
                );
                assert!(
                    (next.position.z - safe_z).abs() < 1e-6,
                    "the linking Rapid should sit at safe_z={safe_z}, got {}",
                    next.position.z,
                );
            }
        }
    }

    #[test]
    fn extracts_rulings_for_internal_pocket_walls_missed_by_radial_scan() {
        // Outer box [-20..20, -20..20, 0..10] + internal pocket [-6..6, -6..6, 0..10]
        // Radial rays from outside hit the outer box and never reach the internal pocket walls!
        let mut verts = vec![
            PPoint::new(-20.0f32, -20.0, 0.0),
            PPoint::new(20.0, -20.0, 0.0),
            PPoint::new(20.0, 20.0, 0.0),
            PPoint::new(-20.0, 20.0, 0.0),
            PPoint::new(-20.0, -20.0, 10.0),
            PPoint::new(20.0, -20.0, 10.0),
            PPoint::new(20.0, 20.0, 10.0),
            PPoint::new(-20.0, 20.0, 10.0),
        ];
        let mut tris = vec![
            [0u32, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        // Internal pocket walls (wound so normals point inward into the pocket)
        let b = verts.len() as u32;
        verts.extend([
            PPoint::new(-6.0, -6.0, 0.0),
            PPoint::new(6.0, -6.0, 0.0),
            PPoint::new(6.0, 6.0, 0.0),
            PPoint::new(-6.0, 6.0, 0.0),
            PPoint::new(-6.0, -6.0, 10.0),
            PPoint::new(6.0, -6.0, 10.0),
            PPoint::new(6.0, 6.0, 10.0),
            PPoint::new(-6.0, 6.0, 10.0),
        ]);
        tris.extend([
            [b, b + 5, b + 1],
            [b, b + 4, b + 5],
            [b + 1, b + 6, b + 2],
            [b + 1, b + 5, b + 6],
            [b + 2, b + 7, b + 3],
            [b + 2, b + 6, b + 7],
            [b + 3, b + 4, b],
            [b + 3, b + 7, b + 4],
        ]);
        let model = WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
            },
        );
        let tool = crate::tool::Tool::flat_end(1, "4mm flat", 4.0, 15.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let params = Swarf5AxisParams {
            z_top: 10.0,
            z_bottom: 0.0,
            num_passes: 1,
            step_down: 10.0,
            feed_rate: 500.0,
            overhang_compensation: false,
        };
        let paths = Swarf5Axis
            .generate(&model, &tool, &machine, &params)
            .unwrap();
        let tp = &paths[0];
        let interior_cuts = tp
            .points
            .iter()
            .filter(|p| {
                p.move_type.is_cutting()
                    && p.position.x.abs() <= 5.0
                    && p.position.y.abs() <= 5.0
            })
            .count();
        assert!(
            interior_cuts >= 8,
            "expected flank-cluster rulings inside internal pocket (x,y in [-4..4]), got {interior_cuts}"
        );
    }

    #[test]
    fn internal_pocket_maintains_corner_clearance_without_wall_gouge() {
        // Outer box [-20..20, -20..20, 0..10] + internal pocket [-6..6, -6..6, 0..10]
        // With tool_r = 2.0, every tool center along the pocket walls must keep at least
        // tool_r - 1e-3 clearance from all pocket walls (|x| <= 4.001, |y| <= 4.001).
        let mut verts = vec![
            PPoint::new(-20.0f32, -20.0, 0.0),
            PPoint::new(20.0, -20.0, 0.0),
            PPoint::new(20.0, 20.0, 0.0),
            PPoint::new(-20.0, 20.0, 0.0),
            PPoint::new(-20.0, -20.0, 10.0),
            PPoint::new(20.0, -20.0, 10.0),
            PPoint::new(20.0, 20.0, 10.0),
            PPoint::new(-20.0, 20.0, 10.0),
        ];
        let mut tris = vec![
            [0u32, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        let b = verts.len() as u32;
        verts.extend([
            PPoint::new(-6.0, -6.0, 0.0),
            PPoint::new(6.0, -6.0, 0.0),
            PPoint::new(6.0, 6.0, 0.0),
            PPoint::new(-6.0, 6.0, 0.0),
            PPoint::new(-6.0, -6.0, 10.0),
            PPoint::new(6.0, -6.0, 10.0),
            PPoint::new(6.0, 6.0, 10.0),
            PPoint::new(-6.0, 6.0, 10.0),
        ]);
        tris.extend([
            [b, b + 5, b + 1],
            [b, b + 4, b + 5],
            [b + 1, b + 6, b + 2],
            [b + 1, b + 5, b + 6],
            [b + 2, b + 7, b + 3],
            [b + 2, b + 6, b + 7],
            [b + 3, b + 4, b],
            [b + 3, b + 7, b + 4],
        ]);
        let model = WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
            },
        );
        let tool = crate::tool::Tool::flat_end(1, "4mm flat", 4.0, 15.0); // tool_r = 2.0
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let params = Swarf5AxisParams {
            z_top: 10.0,
            z_bottom: 0.0,
            num_passes: 1,
            step_down: 10.0,
            feed_rate: 500.0,
            overhang_compensation: false,
        };
        let paths = Swarf5Axis
            .generate(&model, &tool, &machine, &params)
            .unwrap();
        let tp = &paths[0];
        let pocket_cuts: Vec<_> = tp
            .points
            .iter()
            .filter(|p| {
                p.move_type.is_cutting()
                    && p.position.x.abs() < 10.0
                    && p.position.y.abs() < 10.0
            })
            .collect();
        assert!(
            pocket_cuts.len() >= 16,
            "expected pocket wall cuts, got {}",
            pocket_cuts.len()
        );
        for p in pocket_cuts {
            assert!(
                p.position.x.abs() <= 4.001 && p.position.y.abs() <= 4.001,
                "tool center {:?} gouged into internal pocket wall [-6..6, -6..6] with tool_r=2.0",
                p.position
            );
        }
    }

    #[test]
    fn reversed_z_top_and_z_bottom_still_emits_plus_z_tool_axis() {
        let model = wall_model();
        let tool = crate::tool::Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let params = Swarf5AxisParams {
            z_top: 0.0,     // intentionally swapped (< z_bottom)
            z_bottom: 10.0, // intentionally swapped (> z_top)
            num_passes: 1,
            step_down: 5.0,
            feed_rate: 500.0,
            overhang_compensation: false,
        };
        let paths = Swarf5Axis
            .generate(&model, &tool, &machine, &params)
            .unwrap();
        let tp = &paths[0];
        let cutting: Vec<_> = tp
            .points
            .iter()
            .filter(|p| p.move_type.is_cutting())
            .collect();
        assert!(!cutting.is_empty());
        for p in cutting {
            assert!(
                p.orientation.z > 0.0,
                "expected +Z tool orientation even when z_top < z_bottom, got {:?}",
                p.orientation
            );
        }
    }
}
