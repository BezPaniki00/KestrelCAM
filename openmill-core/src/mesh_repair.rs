//! 3D triangle-mesh diagnostics and topological repair (Etap E3.4 / E3.5).
//! Welds duplicate vertices, drops degenerate/duplicate triangles, propagates
//! consistent winding across manifold edges, and orients closed shells outward.

use anyhow::{ensure, Result};
use nalgebra::Point3;
use parry3d::shape::TriMesh;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

const DEGENERATE_NORM: f32 = 1e-10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshDiagnostics {
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub degenerate_triangles: usize,
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub inverted_winding_edges: usize,
    pub is_watertight: bool,
    pub signed_volume_mm3: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshRepairReport {
    pub before: MeshDiagnostics,
    pub after: MeshDiagnostics,
    pub welded_vertices: usize,
    pub removed_degenerate: usize,
    pub flipped_triangles: usize,
}

fn edge_entry(a: u32, b: u32) -> ((u32, u32), bool) {
    if a < b {
        ((a, b), true)
    } else {
        ((b, a), false)
    }
}

fn tri_signed_volume(a: Point3<f32>, b: Point3<f32>, c: Point3<f32>) -> f64 {
    let va = [a.x as f64, a.y as f64, a.z as f64];
    let vb = [b.x as f64, b.y as f64, b.z as f64];
    let vc = [c.x as f64, c.y as f64, c.z as f64];
    let cross = [
        vb[1] * vc[2] - vb[2] * vc[1],
        vb[2] * vc[0] - vb[0] * vc[2],
        vb[0] * vc[1] - vb[1] * vc[0],
    ];
    (va[0] * cross[0] + va[1] * cross[1] + va[2] * cross[2]) / 6.0
}

pub fn diagnose_mesh(mesh: &TriMesh) -> MeshDiagnostics {
    let verts = mesh.vertices();
    let tris = mesh.indices();
    let mut degenerate_triangles = 0usize;
    let mut edges: HashMap<(u32, u32), Vec<(usize, bool)>> = HashMap::new();
    let mut signed_volume_mm3 = 0.0_f64;

    for (ti, &[i0, i1, i2]) in tris.iter().enumerate() {
        let a = verts[i0 as usize];
        let b = verts[i1 as usize];
        let c = verts[i2 as usize];
        let cross_norm = (b - a).cross(&(c - a)).norm();
        if i0 == i1 || i1 == i2 || i2 == i0 || !cross_norm.is_finite() || cross_norm < DEGENERATE_NORM {
            degenerate_triangles += 1;
            continue;
        }
        signed_volume_mm3 += tri_signed_volume(a, b, c);
        for (u, v) in [(i0, i1), (i1, i2), (i2, i0)] {
            let (key, dir) = edge_entry(u, v);
            edges.entry(key).or_default().push((ti, dir));
        }
    }

    let mut boundary_edges = 0usize;
    let mut non_manifold_edges = 0usize;
    let mut inverted_winding_edges = 0usize;
    for uses in edges.values() {
        match uses.len() {
            1 => boundary_edges += 1,
            2 => {
                if uses[0].1 == uses[1].1 {
                    inverted_winding_edges += 1;
                }
            }
            _ => non_manifold_edges += 1,
        }
    }

    let is_watertight = !tris.is_empty()
        && degenerate_triangles == 0
        && boundary_edges == 0
        && non_manifold_edges == 0
        && inverted_winding_edges == 0;

    MeshDiagnostics {
        vertex_count: verts.len(),
        triangle_count: tris.len(),
        degenerate_triangles,
        boundary_edges,
        non_manifold_edges,
        inverted_winding_edges,
        is_watertight,
        signed_volume_mm3,
    }
}

/// Weld near-coincident vertices, remove degenerate/duplicate faces, harmonize
/// winding across manifold edges, and orient closed shells outward.
pub fn repair_mesh(mesh: &TriMesh, weld_epsilon_mm: f32) -> Result<(TriMesh, MeshRepairReport)> {
    ensure!(
        weld_epsilon_mm.is_finite() && (0.0..=1.0).contains(&weld_epsilon_mm),
        "Mesh weld epsilon must be in [0, 1] mm"
    );
    let before = diagnose_mesh(mesh);

    let orig_verts = mesh.vertices();
    let orig_tris = mesh.indices();
    let mut new_verts: Vec<Point3<f32>> = Vec::with_capacity(orig_verts.len());
    let mut remap = vec![0u32; orig_verts.len()];
    let mut welded_vertices = 0usize;

    if weld_epsilon_mm > 0.0 {
        let inv = 1.0_f64 / weld_epsilon_mm as f64;
        let mut cell_map: HashMap<(i64, i64, i64), u32> = HashMap::new();
        for (i, &p) in orig_verts.iter().enumerate() {
            ensure!(
                p.x.is_finite() && p.y.is_finite() && p.z.is_finite(),
                "Mesh contains non-finite vertex coordinates"
            );
            let key = (
                (p.x as f64 * inv).round() as i64,
                (p.y as f64 * inv).round() as i64,
                (p.z as f64 * inv).round() as i64,
            );
            if let Some(&idx) = cell_map.get(&key) {
                remap[i] = idx;
                welded_vertices += 1;
            } else {
                let idx = new_verts.len() as u32;
                cell_map.insert(key, idx);
                new_verts.push(p);
                remap[i] = idx;
            }
        }
    } else {
        let mut exact_map: HashMap<(u32, u32, u32), u32> = HashMap::new();
        for (i, &p) in orig_verts.iter().enumerate() {
            ensure!(
                p.x.is_finite() && p.y.is_finite() && p.z.is_finite(),
                "Mesh contains non-finite vertex coordinates"
            );
            let canon = |v: f32| if v == 0.0 { 0.0_f32.to_bits() } else { v.to_bits() };
            let key = (canon(p.x), canon(p.y), canon(p.z));
            if let Some(&idx) = exact_map.get(&key) {
                remap[i] = idx;
                welded_vertices += 1;
            } else {
                let idx = new_verts.len() as u32;
                exact_map.insert(key, idx);
                new_verts.push(p);
                remap[i] = idx;
            }
        }
    }

    let mut seen_tris: HashSet<[u32; 3]> = HashSet::new();
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(orig_tris.len());
    let mut removed_degenerate = 0usize;
    for &[a, b, c] in orig_tris {
        let [na, nb, nc] = [remap[a as usize], remap[b as usize], remap[c as usize]];
        if na == nb || nb == nc || nc == na {
            removed_degenerate += 1;
            continue;
        }
        let cross_norm = (new_verts[nb as usize] - new_verts[na as usize])
            .cross(&(new_verts[nc as usize] - new_verts[na as usize]))
            .norm();
        if !cross_norm.is_finite() || cross_norm < DEGENERATE_NORM {
            removed_degenerate += 1;
            continue;
        }
        let mut sorted = [na, nb, nc];
        sorted.sort_unstable();
        if !seen_tris.insert(sorted) {
            removed_degenerate += 1;
            continue;
        }
        tris.push([na, nb, nc]);
    }
    ensure!(!tris.is_empty(), "Mesh has no valid triangles after repair");

    // Build manifold adjacency map (edges shared by exactly 2 triangles).
    let mut edges: HashMap<(u32, u32), Vec<(usize, bool)>> = HashMap::new();
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let (key, dir) = edge_entry(u, v);
            edges.entry(key).or_default().push((ti, dir));
        }
    }

    let mut adj: Vec<Vec<(usize, bool)>> = vec![Vec::new(); tris.len()];
    let mut has_boundary = vec![false; tris.len()];
    for uses in edges.values() {
        match uses.len() {
            1 => has_boundary[uses[0].0] = true,
            2 => {
                let (t0, d0) = uses[0];
                let (t1, d1) = uses[1];
                let needs_flip = d0 == d1;
                adj[t0].push((t1, needs_flip));
                adj[t1].push((t0, needs_flip));
            }
            _ => {}
        }
    }

    // BFS winding harmonization + outward orientation for closed shells.
    let mut visited = vec![false; tris.len()];
    let mut flipped_mask = vec![false; tris.len()];
    let mut flipped_triangles = 0usize;

    for start in 0..tris.len() {
        if visited[start] {
            continue;
        }
        let mut queue = VecDeque::new();
        let mut component = Vec::new();
        let mut closed_component = true;
        visited[start] = true;
        queue.push_back(start);

        while let Some(curr) = queue.pop_front() {
            component.push(curr);
            if has_boundary[curr] {
                closed_component = false;
            }
            let curr_flipped = flipped_mask[curr];
            for &(next, rel_same_dir) in &adj[curr] {
                if !visited[next] {
                    visited[next] = true;
                    // If shared edge had the same raw orientation, flip one relative to the other.
                    flipped_mask[next] = curr_flipped ^ rel_same_dir;
                    queue.push_back(next);
                }
            }
        }

        // Apply BFS flips for this component.
        for &ti in &component {
            if flipped_mask[ti] {
                tris[ti].swap(1, 2);
                flipped_triangles += 1;
            }
        }

        // Ensure closed shells have positive signed volume (outward normals).
        if closed_component {
            let vol: f64 = component
                .iter()
                .map(|&ti| {
                    let [a, b, c] = tris[ti];
                    tri_signed_volume(new_verts[a as usize], new_verts[b as usize], new_verts[c as usize])
                })
                .sum();
            if vol < 0.0 {
                for &ti in &component {
                    tris[ti].swap(1, 2);
                }
                // Count net flipped state relative to original input triangles.
                for &ti in &component {
                    if flipped_mask[ti] {
                        flipped_triangles -= 1;
                    } else {
                        flipped_triangles += 1;
                    }
                }
            }
        }
    }

    let repaired = TriMesh::new(new_verts, tris);
    let after = diagnose_mesh(&repaired);
    Ok((
        repaired,
        MeshRepairReport {
            before,
            after,
            welded_vertices,
            removed_degenerate,
            flipped_triangles,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_box_mesh() -> (Vec<Point3<f32>>, Vec<[u32; 3]>) {
        let p = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
            Point3::new(0.0, 0.0, 5.0),
            Point3::new(10.0, 0.0, 5.0),
            Point3::new(10.0, 10.0, 5.0),
            Point3::new(0.0, 10.0, 5.0),
        ];
        let tris = vec![
            // Bottom (-Z)
            [0, 2, 1], [0, 3, 2],
            // Top (+Z)
            [4, 5, 6], [4, 6, 7],
            // Front (-Y)
            [0, 1, 5], [0, 5, 4],
            // Back (+Y)
            [2, 3, 7], [2, 7, 6],
            // Left (-X)
            [0, 4, 7], [0, 7, 3],
            // Right (+X)
            [1, 2, 6], [1, 6, 5],
        ];
        (p.to_vec(), tris)
    }

    #[test]
    fn repair_welds_unindexed_box_and_makes_it_watertight() {
        let (p, tris) = unit_box_mesh();
        let mut verts = Vec::new();
        let mut idx = Vec::new();
        for [a, b, c] in tris {
            let base = verts.len() as u32;
            verts.push(p[a as usize]);
            verts.push(p[b as usize]);
            verts.push(p[c as usize]);
            idx.push([base, base + 1, base + 2]);
        }
        let soup = TriMesh::new(verts, idx);
        let (repaired, report) = repair_mesh(&soup, 1e-4).unwrap();
        assert!(!report.before.is_watertight);
        assert!(report.welded_vertices > 0);
        assert!(report.after.is_watertight);
        assert_eq!(report.after.vertex_count, 8);
        assert_eq!(report.after.triangle_count, 12);
        assert!((report.after.signed_volume_mm3 - 500.0).abs() < 1e-3);
        assert_eq!(repaired.indices().len(), 12);
    }

    #[test]
    fn repair_fixes_locally_flipped_triangle_and_inside_out_shell() {
        let (p, mut tris) = unit_box_mesh();
        // Invert entire shell first, then flip one triangle back.
        for t in &mut tris {
            t.swap(1, 2);
        }
        tris[3].swap(1, 2);
        let broken = TriMesh::new(p, tris);
        let (_, report) = repair_mesh(&broken, 0.0).unwrap();
        assert!(!report.before.is_watertight);
        assert!(report.before.inverted_winding_edges > 0);
        assert!(report.after.is_watertight);
        assert_eq!(report.after.inverted_winding_edges, 0);
        assert!((report.after.signed_volume_mm3 - 500.0).abs() < 1e-3);
    }

    #[test]
    fn repair_removes_degenerate_and_duplicate_triangles() {
        let (p, mut tris) = unit_box_mesh();
        tris.push(tris[0]); // duplicate
        tris.push([0, 0, 1]); // degenerate repeated index
        let mesh = TriMesh::new(p, tris);
        let (_, report) = repair_mesh(&mesh, 0.0).unwrap();
        assert_eq!(report.removed_degenerate, 2);
        assert!(report.after.is_watertight);
        assert_eq!(report.after.triangle_count, 12);
    }

    #[test]
    fn diagnose_detects_open_boundary_edges_without_crashing() {
        let (p, mut tris) = unit_box_mesh();
        tris.pop(); // open hole
        let mesh = TriMesh::new(p, tris);
        let diag = diagnose_mesh(&mesh);
        assert!(!diag.is_watertight);
        assert_eq!(diag.boundary_edges, 3);
        assert!(repair_mesh(&mesh, 2.0).is_err());
    }
}
