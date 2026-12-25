use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

use anyhow::Result;
use nalgebra::{Point3, Unit, Vector3};
use parry3d::query::{Ray, RayCast};
use serde::{Deserialize, Serialize};

use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::tool::Tool;
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};

use super::traits::ToolpathStrategy;

/// Geodesic parallel finishing strategy.
///
/// Toolpaths follow geodesic curves (constant distance along the surface)
/// from a boundary. Eliminates the bunching seen with UV-parameterized paths.
pub struct GeodesicParallel;

/// Tuning parameters for [`GeodesicParallel`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeodesicParams {
    /// Step-over distance along the surface [mm].
    pub step_over: f64,
    /// Cutting feed rate [mm/min].
    pub feed_rate: f64,
    /// Surface chord tolerance [mm].
    pub tolerance: f64,
    /// Stock to leave on the part surface [mm]. Pushes each contact
    /// point outward along the surface normal by this amount.
    /// Defaults to `wall_stock_mm` if that's set; otherwise 0.
    #[serde(default)]
    pub stock_to_leave: f64,
    /// Optional override for the radial (wall) skin [mm]. `None`
    /// falls back to `stock_to_leave`.
    #[serde(default)]
    pub wall_stock_mm: Option<f64>,
    /// Optional override for the axial (floor) skin [mm]. Reserved
    /// for parity with the roughing strategies — Geodesic follows the
    /// part surface and has no explicit floor.
    #[serde(default)]
    pub floor_stock_mm: Option<f64>,
    /// Reserved for parity with the roughing strategies. Ignored at
    /// generation time.
    #[serde(default)]
    pub break_through_mm: f64,
    #[serde(default)]
    pub direction: crate::strategies::CutDirection,
    #[serde(default)]
    pub z_range: crate::strategies::ZRange,
    #[serde(default)]
    pub spring_pass: crate::strategies::SpringPass,
    /// Optional cusp height (mm). Overrides `step_over` when set; the
    /// helper converts via the tool's tip radius.
    #[serde(default)]
    pub step_over_cusp_mm: Option<f64>,
}

impl Default for GeodesicParams {
    fn default() -> Self {
        GeodesicParams {
            step_over: 0.5,
            feed_rate: 400.0,
            tolerance: 0.01,
            stock_to_leave: 0.0,
            wall_stock_mm: None,
            floor_stock_mm: None,
            break_through_mm: 0.0,
            direction: crate::strategies::CutDirection::Climb,
            z_range: crate::strategies::ZRange::default(),
            spring_pass: crate::strategies::SpringPass::default(),
            step_over_cusp_mm: None,
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct DistNode {
    dist: f64,
    id: usize,
}

impl PartialEq for DistNode {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.dist.to_bits() == other.dist.to_bits()
    }
}

impl Eq for DistNode {}

impl Ord for DistNode {
    fn cmp(&self, other: &Self) -> Ordering {
        self.dist
            .total_cmp(&other.dist)
            .then_with(|| self.id.cmp(&other.id))
    }
}

impl PartialOrd for DistNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn quantize_key(p: Point3<f64>, scale: f64) -> (i64, i64, i64) {
    (
        (p.x * scale).round() as i64,
        (p.y * scale).round() as i64,
        (p.z * scale).round() as i64,
    )
}

fn generate_geodesic_mesh(
    model: &WorkpieceModel,
    tool: &Tool,
    params: &GeodesicParams,
    step: f64,
    wall_skin: f64,
) -> Result<Option<Toolpath>> {
    let verts = model.mesh.vertices();
    let tris = model.mesh.indices();
    if tris.len() < 3 || verts.is_empty() {
        return Ok(None);
    }

    // 1. Weld coincident vertices so STL triangles share topological edges.
    let mut key_to_canon: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut orig_to_canon = Vec::with_capacity(verts.len());
    let mut c_pos: Vec<Point3<f64>> = Vec::new();
    for v in verts {
        let p = Point3::new(v.x as f64, v.y as f64, v.z as f64);
        let key = quantize_key(p, 1e4);
        let cid = *key_to_canon.entry(key).or_insert_with(|| {
            let id = c_pos.len();
            c_pos.push(p);
            id
        });
        orig_to_canon.push(cid);
    }
    let n_c = c_pos.len();

    // 2. Compute triangle normals & filter to upper/machinable faces.
    let mut all_tris = Vec::with_capacity(tris.len());
    let mut any_upward = false;
    for t in tris {
        let ca = orig_to_canon[t[0] as usize];
        let cb = orig_to_canon[t[1] as usize];
        let cc = orig_to_canon[t[2] as usize];
        if ca == cb || cb == cc || cc == ca {
            continue;
        }
        let raw = (c_pos[cb] - c_pos[ca]).cross(&(c_pos[cc] - c_pos[ca]));
        let area2 = raw.norm();
        if area2 <= 1e-10 {
            continue;
        }
        let n = raw / area2;
        if n.z > 0.05 {
            any_upward = true;
        }
        all_tris.push(([ca, cb, cc], n, area2 * 0.5));
    }
    let active_tris: Vec<([usize; 3], Vector3<f64>, f64)> = if any_upward {
        all_tris
            .into_iter()
            .filter(|(_, n, _)| n.z > -0.15)
            .collect()
    } else {
        all_tris
            .into_iter()
            .map(|(idx, n, a)| (idx, if n.z < 0.0 { -n } else { n }, a))
            .collect()
    };
    if active_tris.len() < 3 {
        return Ok(None);
    }

    // 3. Accumulate area-weighted vertex normals & build graph + edge counts.
    let mut c_norm = vec![Vector3::<f64>::zeros(); n_c];
    let mut active_vertex = vec![false; n_c];
    let mut edge_counts: HashMap<(usize, usize), usize> = HashMap::new();
    let mut adj_map: Vec<HashMap<usize, f64>> = vec![HashMap::new(); n_c];

    for &(idx, n, area) in &active_tris {
        for &v in &idx {
            active_vertex[v] = true;
            c_norm[v] += n * area;
        }
        for e in [(idx[0], idx[1]), (idx[1], idx[2]), (idx[2], idx[0])] {
            let key = (e.0.min(e.1), e.0.max(e.1));
            *edge_counts.entry(key).or_insert(0) += 1;
            let len = (c_pos[e.1] - c_pos[e.0]).norm();
            if len > 1e-9 {
                adj_map[e.0].insert(e.1, len);
                adj_map[e.1].insert(e.0, len);
            }
        }
    }
    for n in &mut c_norm {
        if n.norm() > 1e-9 {
            *n = n.normalize();
        } else {
            *n = Vector3::z();
        }
        if n.z < 0.0 {
            *n = -*n;
        }
    }

    let mut is_boundary = vec![false; n_c];
    for (&(u, v), &cnt) in &edge_counts {
        if cnt == 1 {
            is_boundary[u] = true;
            is_boundary[v] = true;
        }
    }

    // 4. Seed from top ridge / apex or outer boundary vertices.
    let mut z_top = f64::NEG_INFINITY;
    let mut z_bot = f64::INFINITY;
    for (v, &act) in active_vertex.iter().enumerate() {
        if act {
            z_top = z_top.max(c_pos[v].z);
            z_bot = z_bot.min(c_pos[v].z);
        }
    }

    let mut seeds = Vec::new();
    if z_top - z_bot > 0.2 {
        for (v, &act) in active_vertex.iter().enumerate() {
            if act
                && (c_pos[v].z >= z_top - 0.1
                    || (is_boundary[v] && c_pos[v].z >= z_top - 0.2))
            {
                seeds.push(v);
            }
        }
    } else {
        for (v, &act) in active_vertex.iter().enumerate() {
            if act && is_boundary[v] {
                seeds.push(v);
            }
        }
    }
    if seeds.is_empty() {
        if let Some((best_v, _)) = active_vertex
            .iter()
            .enumerate()
            .filter(|(_, &act)| act)
            .max_by(|(a, _), (b, _)| c_pos[*a].z.total_cmp(&c_pos[*b].z))
        {
            seeds.push(best_v);
        }
    }
    if seeds.is_empty() {
        return Ok(None);
    }

    // 5. Dijkstra geodesic distance field over mesh graph.
    let mut dist = vec![f64::INFINITY; n_c];
    let mut heap = BinaryHeap::new();
    for s in seeds {
        dist[s] = 0.0;
        heap.push(Reverse(DistNode { dist: 0.0, id: s }));
    }
    while let Some(Reverse(DistNode { dist: d, id: u })) = heap.pop() {
        if d > dist[u] {
            continue;
        }
        for (&v, &w) in &adj_map[u] {
            let nd = d + w;
            if nd < dist[v] {
                dist[v] = nd;
                heap.push(Reverse(DistNode { dist: nd, id: v }));
            }
        }
    }

    let d_max = dist
        .iter()
        .copied()
        .filter(|d| d.is_finite())
        .fold(0.0_f64, f64::max);
    if d_max <= 1e-4 {
        return Ok(None);
    }

    // 6. Extract iso-geodesic contour loops at `step` intervals.
    let mut levels = Vec::new();
    let mut cur = step;
    while cur < d_max - 1e-4 {
        levels.push(cur);
        cur += step;
    }
    if levels.is_empty() {
        levels.push(d_max * 0.5);
    }

    let tool_r = tool.shape.diameter() * 0.5;
    let offset = if tool.shape.is_ball() {
        tool_r + wall_skin
    } else {
        wall_skin
    };
    let safe_z = model.aabb.maxs.z as f64 + 10.0;
    let mut tp = Toolpath::new(tool.id, OperationType::Finishing, "Geodesic Finishing");

    for level in levels {
        crate::toolpath::cancellation::checkpoint()?;
        let mut segments: Vec<((Point3<f64>, Vector3<f64>), (Point3<f64>, Vector3<f64>))> =
            Vec::new();

        for &(idx, tri_n, _) in &active_tris {
            let d = [dist[idx[0]], dist[idx[1]], dist[idx[2]]];
            if !d.iter().all(|v| v.is_finite()) {
                continue;
            }
            let above = [d[0] >= level, d[1] >= level, d[2] >= level];
            let count_above = above.iter().filter(|&&b| b).count();
            if count_above == 0 || count_above == 3 {
                continue;
            }

            let mut pts = Vec::with_capacity(2);
            for &(i0, i1) in &[(0usize, 1usize), (1, 2), (2, 0)] {
                if above[i0] != above[i1] {
                    let denom = d[i1] - d[i0];
                    let t = if denom.abs() > 1e-12 {
                        ((level - d[i0]) / denom).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let v0 = idx[i0];
                    let v1 = idx[i1];
                    let p = Point3::from(c_pos[v0].coords.lerp(&c_pos[v1].coords, t));
                    let mut n = c_norm[v0].lerp(&c_norm[v1], t);
                    if n.norm() > 1e-9 {
                        n = n.normalize();
                    } else {
                        n = tri_n;
                    }
                    if n.z < 0.0 {
                        n = -n;
                    }
                    pts.push((p, n, above[i0]));
                }
            }
            if pts.len() == 2 {
                // Keep consistent orientation: lower-distance side on left of tangent.
                if pts[0].2 {
                    segments.push(((pts[1].0, pts[1].1), (pts[0].0, pts[0].1)));
                } else {
                    segments.push(((pts[0].0, pts[0].1), (pts[1].0, pts[1].1)));
                }
            }
        }

        if segments.is_empty() {
            continue;
        }

        // Chain segments into polylines / loops.
        let mut adj_seg: HashMap<(i64, i64, i64), Vec<(usize, bool)>> = HashMap::new();
        for (si, (a, b)) in segments.iter().enumerate() {
            adj_seg
                .entry(quantize_key(a.0, 1e3))
                .or_default()
                .push((si, true));
            adj_seg
                .entry(quantize_key(b.0, 1e3))
                .or_default()
                .push((si, false));
        }

        let mut used = vec![false; segments.len()];
        for start_idx in 0..segments.len() {
            if used[start_idx] {
                continue;
            }
            used[start_idx] = true;
            let mut chain = vec![segments[start_idx].0, segments[start_idx].1];

            // Extend forward from chain end
            loop {
                let tail = chain.last().unwrap().0;
                let key = quantize_key(tail, 1e3);
                let mut found = None;
                if let Some(cands) = adj_seg.get(&key) {
                    for &(si, is_start) in cands {
                        if !used[si] {
                            found = Some((si, is_start));
                            break;
                        }
                    }
                }
                if let Some((si, is_start)) = found {
                    used[si] = true;
                    let next_pt = if is_start {
                        segments[si].1
                    } else {
                        segments[si].0
                    };
                    chain.push(next_pt);
                } else {
                    break;
                }
            }

            // Extend backward from chain start
            loop {
                let head = chain.first().unwrap().0;
                let key = quantize_key(head, 1e3);
                let mut found = None;
                if let Some(cands) = adj_seg.get(&key) {
                    for &(si, is_start) in cands {
                        if !used[si] {
                            found = Some((si, is_start));
                            break;
                        }
                    }
                }
                if let Some((si, is_start)) = found {
                    used[si] = true;
                    let prev_pt = if is_start {
                        segments[si].1
                    } else {
                        segments[si].0
                    };
                    chain.insert(0, prev_pt);
                } else {
                    break;
                }
            }

            // Deduplicate consecutive identical points
            let mut clean: Vec<(Point3<f64>, Vector3<f64>)> = Vec::with_capacity(chain.len());
            for (p, n) in chain {
                if clean
                    .last()
                    .is_none_or(|(prev_p, _)| (*prev_p - p).norm() > 1e-5)
                {
                    clean.push((p, n));
                }
            }
            if clean.len() < 2 {
                continue;
            }

            let first_pos = clean[0].0 + clean[0].1 * offset;
            tp.points
                .push(ToolpathPoint::rapid(Point3::new(first_pos.x, first_pos.y, safe_z)));
            let pass_start = tp.points.len();
            for (idx, (p, n)) in clean.into_iter().enumerate() {
                let pos = p + n * offset;
                tp.points.push(ToolpathPoint {
                    position: pos,
                    orientation: Unit::new_normalize(n),
                    feed_rate: params.feed_rate,
                    move_type: if idx == 0 {
                        MoveType::LeadIn
                    } else {
                        MoveType::Linear
                    },
                });
            }
            tp.finish_pass(pass_start);
            let last = tp.points.last().unwrap().position;
            tp.points
                .push(ToolpathPoint::retract(Point3::new(last.x, last.y, safe_z)));
        }
    }

    if tp.points.is_empty() {
        return Ok(None);
    }
    Ok(Some(tp))
}

impl ToolpathStrategy for GeodesicParallel {
    type Params = GeodesicParams;

    fn name(&self) -> &str {
        "Geodesic Parallel"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        _machine: &MachineConfig,
        params: &GeodesicParams,
    ) -> Result<Vec<Toolpath>> {
        let aabb = &model.aabb;
        let tool_r = tool.shape.diameter() / 2.0;
        let safe_z = aabb.maxs.z as f64 + 10.0;

        let synthetic_fraction = if tool.shape.diameter() > 0.0 {
            params.step_over / tool.shape.diameter()
        } else {
            1.0
        };
        let step_mm = crate::strategies::transforms::step_over_mm_for(
            params.step_over_cusp_mm,
            synthetic_fraction,
            tool,
        )
        .max(0.05);
        let wall_skin = params
            .wall_stock_mm
            .unwrap_or(params.stock_to_leave)
            .max(0.0);

        if let Some(tp) = generate_geodesic_mesh(model, tool, params, step_mm, wall_skin)? {
            return Ok(vec![tp]);
        }

        // Degenerate mesh fallback (< 3 triangles): Z-level waterline scan.
        let mut tp = Toolpath::new(tool.id, OperationType::Finishing, "Geodesic Finishing");
        let z_step = step_mm;

        let z_min = aabb.mins.z as f64;
        let z_max = aabb.maxs.z as f64;

        let mut z = z_max;
        while z >= z_min {
            crate::toolpath::cancellation::checkpoint()?;
            let mut pass_points = Vec::new();
            let ang_steps = 360;
            let center_x = (aabb.mins.x + aabb.maxs.x) as f64 * 0.5;
            let center_y = (aabb.mins.y + aabb.maxs.y) as f64 * 0.5;
            let scan_r =
                (aabb.maxs.x - aabb.mins.x).max(aabb.maxs.y - aabb.mins.y) as f64 + tool_r + 5.0;

            for i in 0..=ang_steps {
                let angle = (i as f64).to_radians();
                let dir = Vector3::new(angle.cos(), angle.sin(), 0.0);
                let start = Point3::new(center_x, center_y, z) + dir * scan_r;
                let ray = Ray::new(start.cast::<f32>(), (-dir).cast::<f32>());

                if let Some(inter) =
                    model
                        .mesh
                        .cast_local_ray_and_get_normal(&ray, scan_r as f32 * 2.0, true)
                {
                    let hit_point = ray.point_at(inter.time_of_impact);
                    let mut normal = Vector3::new(
                        inter.normal.x as f64,
                        inter.normal.y as f64,
                        inter.normal.z as f64,
                    );
                    if normal.z < 0.0 {
                        normal = -normal;
                    }

                    // Wall skin pushes the contact point outward
                    // along the surface normal so the cutter clears
                    // the part by the configured amount. For ball
                    // tools we also add tool_r so the *centre* of the
                    // ball sits at `tool_r + wall_skin` from the
                    // surface (i.e. the cutting edge just touches).
                    let wall_skin = params
                        .wall_stock_mm
                        .unwrap_or(params.stock_to_leave)
                        .max(0.0);
                    let offset = if tool.shape.is_ball() {
                        tool_r + wall_skin
                    } else {
                        wall_skin
                    };
                    let pos = Point3::new(
                        hit_point.x as f64 + normal.x * offset,
                        hit_point.y as f64 + normal.y * offset,
                        hit_point.z as f64 + normal.z * offset,
                    );

                    pass_points.push(ToolpathPoint {
                        position: pos,
                        orientation: Unit::new_normalize(normal),
                        feed_rate: params.feed_rate,
                        move_type: MoveType::Linear,
                    });
                }
            }

            if !pass_points.is_empty() {
                let first = pass_points[0].position;
                tp.points
                    .push(ToolpathPoint::rapid(Point3::new(first.x, first.y, safe_z)));
                let pass_start = tp.points.len();
                for (idx, mut pt) in pass_points.into_iter().enumerate() {
                    if idx == 0 {
                        pt.move_type = MoveType::LeadIn;
                    }
                    tp.points.push(pt);
                }
                tp.finish_pass(pass_start);
                let last = tp.points.last().unwrap().position;
                tp.points
                    .push(ToolpathPoint::retract(Point3::new(last.x, last.y, safe_z)));
            }

            z -= z_step;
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

    fn dome_mesh(radius: f64, rings: usize, segs: usize) -> TriMesh {
        let mut verts = vec![PPoint::new(0.0f32, 0.0, radius as f32)];
        let mut tris = Vec::new();
        for r in 1..=rings {
            let phi = (r as f64 / rings as f64) * (std::f64::consts::FRAC_PI_2 * 0.9);
            let rr = radius * phi.sin();
            let zz = radius * phi.cos();
            for s in 0..segs {
                let theta = (s as f64 / segs as f64) * std::f64::consts::TAU;
                verts.push(PPoint::new(
                    (rr * theta.cos()) as f32,
                    (rr * theta.sin()) as f32,
                    zz as f32,
                ));
            }
        }
        // Cap triangles around apex
        for s in 0..segs {
            let next = (s + 1) % segs;
            tris.push([0u32, 1 + s as u32, 1 + next as u32]);
        }
        // Ring quads
        for r in 1..rings {
            let row0 = 1 + (r - 1) * segs;
            let row1 = 1 + r * segs;
            for s in 0..segs {
                let next = (s + 1) % segs;
                let a = (row0 + s) as u32;
                let b = (row0 + next) as u32;
                let c = (row1 + s) as u32;
                let d = (row1 + next) as u32;
                tris.push([a, c, d]);
                tris.push([a, d, b]);
            }
        }
        TriMesh::new(verts, tris)
    }

    #[test]
    fn geodesic_contours_follow_curved_dome_with_5axis_normals() {
        let model = WorkpieceModel::new(
            dome_mesh(20.0, 12, 32),
            StockShape::BoundingBox {
                margin: Vector3::new(2.0, 2.0, 2.0),
            },
        );
        let tool = Tool::ball_end(1, "6mm ball", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let params = GeodesicParams {
            step_over: 3.0,
            feed_rate: 400.0,
            stock_to_leave: 0.2,
            ..Default::default()
        };
        let paths = GeodesicParallel
            .generate(&model, &tool, &machine, &params)
            .unwrap();
        assert_eq!(paths.len(), 1);
        let tp = &paths[0];
        let cutting: Vec<_> = tp
            .points
            .iter()
            .filter(|p| p.move_type.is_cutting())
            .collect();
        assert!(cutting.len() > 20, "expected geodesic contour points");

        // Verify tilted 5-axis surface normals (not all +Z)
        let tilted = cutting
            .iter()
            .any(|p| p.orientation.x.hypot(p.orientation.y) > 0.25);
        assert!(tilted, "expected 5-axis tilted surface-normal orientations on dome");

        // Verify ball tool + wall_skin radial offset keeps tool center >= R + tool_r + wall_skin from origin
        for p in &cutting {
            let dist_from_sphere_center = p.position.coords.norm();
            assert!(
                dist_from_sphere_center >= 20.0 + 3.0 + 0.2 - 0.5,
                "cutting point inside surface offset: {dist_from_sphere_center}"
            );
        }
    }
}
