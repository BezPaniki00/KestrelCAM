//! Validated solid stock and shared immutable initial occupancy.
//!
//! The material mask is an initial condition, never a mask that protects a
//! target mesh from subsequent cutting. Every sample is a grid-cell centre.
//! Closed shells use odd/even parity, including nested cavities, independently
//! of the shell's global winding. No geometric epsilon welds vertices or
//! merges distinct ray crossings.
//!
//! Exact expansion predicates use error-free sums and FMA products; see
//! https://www.cs.cmu.edu/~quake/robust.html . Column crossings retain rational
//! numerator/denominator expansions and compare equal only when exactly equal.
use anyhow::{ensure, Context, Result};
use nalgebra::Point3;
use parry3d::shape::TriMesh;
use rayon::prelude::*;
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicUsize, Ordering as AtomicOrdering},
        Arc,
    },
};

const MAX_TRIANGLES: usize = 500_000;
const MAX_SOURCE_VERTICES: usize = 1_500_000;
const MAX_GRID_CELLS: usize = 256 * 256 * 256;
/// The renderer permits higher-resolution readback for rectangular stock.
pub const MAX_VOXEL_READBACK_CELLS: usize = 24 * 1024 * 1024;
const MAX_GRID_AXIS: u32 = 1024;
const MAX_PAIR_TESTS: usize = 4_000_000;
const MAX_QUERY_STEPS: usize = 100_000_000;
const MAX_COORDINATE: f64 = 1e12;
// With f32 mesh coordinates and one f64 grid coordinate, all predicate and
// rational-comparison products stay normal in f64 over this explicit range.
const MIN_NONZERO_COORDINATE: f64 = 6.525304467998525e-55; // 2^-180
type P = [f64; 3];
type P2 = [f64; 2];
type Expansion = Vec<f64>;
type EVec = [Expansion; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSpec {
    min: P,
    max: P,
    resolution: [u32; 3],
    len: usize,
}
impl GridSpec {
    pub fn new(min: P, max: P, resolution: [u32; 3]) -> Result<Self> {
        Self::with_cell_budget(min, max, resolution, MAX_GRID_CELLS)
    }

    pub fn from_voxel_readback(min: P, max: P, resolution: [u32; 3]) -> Result<Self> {
        Self::with_cell_budget(min, max, resolution, MAX_VOXEL_READBACK_CELLS)
    }

    fn with_cell_budget(min: P, max: P, resolution: [u32; 3], cell_budget: usize) -> Result<Self> {
        validate_bounds(min, max)?;
        ensure!(
            resolution.iter().all(|n| *n > 0 && *n <= MAX_GRID_AXIS),
            "Stock grid resolution must be in 1..={MAX_GRID_AXIS} on each axis"
        );
        let len = resolution
            .iter()
            .try_fold(1usize, |value, n| value.checked_mul(*n as usize))
            .context("Stock grid size overflows")?;
        ensure!(
            len <= cell_budget,
            "Stock grid exceeds its budget of {cell_budget} cells"
        );
        let spec = Self {
            min,
            max,
            resolution,
            len,
        };
        // Check the actual centre coordinates once, including that resolution
        // does not collapse distinct samples at a large translated origin.
        for axis in 0..3 {
            let mut previous = min[axis];
            for i in 0..resolution[axis] {
                let value = spec.axis_center(axis, i);
                validate_coordinate(value)?;
                ensure!(
                    value > previous && value < max[axis],
                    "Stock grid centres cannot be resolved at this coordinate scale"
                );
                previous = value;
            }
        }
        Ok(spec)
    }
    pub fn padded_stock_bounds(stock_min: P, stock_max: P, resolution: [u32; 3]) -> Result<Self> {
        validate_bounds(stock_min, stock_max)?;
        ensure!(
            resolution.iter().all(|n| *n >= 3),
            "Padded stock grids require at least three cells on each axis"
        );
        let mut min = stock_min;
        let mut max = stock_max;
        for axis in 0..3 {
            let spacing = (stock_max[axis] - stock_min[axis]) / (resolution[axis] - 2) as f64;
            min[axis] -= spacing;
            max[axis] += spacing;
        }
        Self::new(min, max, resolution)
    }
    pub fn min(&self) -> P {
        self.min
    }
    pub fn max(&self) -> P {
        self.max
    }
    pub fn resolution(&self) -> [u32; 3] {
        self.resolution
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn spacing(&self) -> P {
        std::array::from_fn(|a| (self.max[a] - self.min[a]) / self.resolution[a] as f64)
    }
    fn axis_center(&self, axis: usize, index: u32) -> f64 {
        self.min[axis]
            + (index as f64 + 0.5) * (self.max[axis] - self.min[axis])
                / self.resolution[axis] as f64
    }
    pub fn index(&self, index: [u32; 3]) -> Option<usize> {
        if (0..3).any(|a| index[a] >= self.resolution[a]) {
            return None;
        }
        Some(
            (index[2] as usize * self.resolution[1] as usize + index[1] as usize)
                * self.resolution[0] as usize
                + index[0] as usize,
        )
    }
    pub fn cell_center(&self, index: [u32; 3]) -> Option<P> {
        self.index(index)
            .map(|_| std::array::from_fn(|a| self.axis_center(a, index[a])))
    }
}

#[derive(Debug, Clone)]
pub struct InitialStockGrid {
    spec: GridSpec,
    base: Arc<[u32]>,
}
impl InitialStockGrid {
    pub fn from_box(spec: GridSpec, min: P, max: P) -> Result<Self> {
        validate_bounds(min, max)?;
        Self::from_predicate(spec, |p| {
            Ok((0..3).all(|a| p[a] >= min[a] && p[a] <= max[a]))
        })
    }
    pub fn from_cylinder(
        spec: GridSpec,
        center_xy: P2,
        radius: f64,
        z_min: f64,
        z_max: f64,
    ) -> Result<Self> {
        for value in center_xy.into_iter().chain([radius, z_min, z_max]) {
            validate_coordinate(value)?;
        }
        ensure!(
            radius > 0. && z_max > z_min,
            "Cylinder stock radius and height must be positive"
        );
        Self::from_predicate(spec, |p| {
            if p[2] < z_min || p[2] > z_max {
                return Ok(false);
            }
            let dx = p[0] - center_xy[0];
            let dy = p[1] - center_xy[1];
            let value = dx * dx + dy * dy - radius * radius;
            let bound = 32. * f64::EPSILON * (dx * dx + dy * dy + radius * radius);
            if value.abs() > bound {
                return Ok(value < 0.);
            }
            let exact = add(
                &mul(&diff(p[0], center_xy[0]), &diff(p[0], center_xy[0])),
                &mul(&diff(p[1], center_xy[1]), &diff(p[1], center_xy[1])),
            );
            Ok(sign(&subtract(&exact, &product(radius, radius))) <= 0)
        })
    }
    pub fn from_solid(solid: &ValidatedSolid, spec: GridSpec) -> Result<Self> {
        let never_cancel = std::sync::atomic::AtomicBool::new(false);
        Self::from_solid_cancellable(solid, spec, &never_cancel, None)
    }

    pub fn from_solid_cancellable(
        solid: &ValidatedSolid,
        spec: GridSpec,
        cancel: &std::sync::atomic::AtomicBool,
        completed_columns: Option<&AtomicUsize>,
    ) -> Result<Self> {
        ensure!(
            !cancel.load(AtomicOrdering::Relaxed),
            "Stock mask initialization cancelled"
        );
        let nx = spec.resolution[0] as usize;
        let ny = spec.resolution[1] as usize;
        let budget = Budget::new(MAX_QUERY_STEPS, "Stock column query");
        let columns: Vec<Column> = (0..nx * ny)
            .into_par_iter()
            .map(|index| {
                if cancel.load(AtomicOrdering::Relaxed) {
                    anyhow::bail!("Stock mask initialization cancelled");
                }
                let col = solid.column(
                    [
                        spec.axis_center(0, (index % nx) as u32),
                        spec.axis_center(1, (index / nx) as u32),
                    ],
                    &budget,
                )?;
                if let Some(counter) = completed_columns {
                    counter.fetch_add(1, AtomicOrdering::Relaxed);
                }
                Ok(col)
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            !cancel.load(AtomicOrdering::Relaxed),
            "Stock mask initialization cancelled"
        );
        let mut cells = allocate_cells(spec.len)?;
        cells
            .par_chunks_mut(nx * ny)
            .enumerate()
            .try_for_each(|(z, plane)| -> Result<()> {
                if cancel.load(AtomicOrdering::Relaxed) {
                    anyhow::bail!("Stock mask initialization cancelled");
                }
                let height = spec.axis_center(2, z as u32);
                for (index, cell) in plane.iter_mut().enumerate() {
                    *cell = if columns[index].material_at(height) {
                        0
                    } else {
                        1
                    };
                }
                Ok(())
            })?;
        // Release rational crossing allocations before freezing the base.
        drop(columns);
        Ok(Self {
            spec,
            base: Arc::from(cells),
        })
    }
    fn from_predicate(
        spec: GridSpec,
        predicate: impl Fn(P) -> Result<bool> + Sync,
    ) -> Result<Self> {
        let nx = spec.resolution[0] as usize;
        let ny = spec.resolution[1] as usize;
        let mut cells = allocate_cells(spec.len)?;
        cells
            .par_chunks_mut(nx * ny)
            .enumerate()
            .try_for_each(|(z, plane)| -> Result<()> {
                for (index, cell) in plane.iter_mut().enumerate() {
                    let p = [
                        spec.axis_center(0, (index % nx) as u32),
                        spec.axis_center(1, (index / nx) as u32),
                        spec.axis_center(2, z as u32),
                    ];
                    *cell = if predicate(p)? { 0 } else { 1 };
                }
                Ok(())
            })?;
        Ok(Self {
            spec,
            base: Arc::from(cells),
        })
    }
    pub fn spec(&self) -> GridSpec {
        self.spec
    }
    pub fn cells(&self) -> &[u32] {
        &self.base
    }
    pub fn base_cells(&self) -> Arc<[u32]> {
        self.base.clone()
    }
    pub fn fresh_state(&self) -> Vec<u32> {
        self.base.to_vec()
    }
    pub fn reset(&self, state: &mut [u32]) -> Result<()> {
        ensure!(
            state.len() == self.base.len(),
            "Stock reset destination has the wrong cell count"
        );
        state.copy_from_slice(&self.base);
        Ok(())
    }
}
fn allocate_cells(len: usize) -> Result<Vec<u32>> {
    let mut cells = Vec::new();
    cells
        .try_reserve_exact(len)
        .context("Cannot allocate the stock grid")?;
    cells.resize(len, 1);
    Ok(cells)
}

#[derive(Debug, Clone)]
pub struct ValidatedSolid {
    vertices: Arc<[P]>,
    facets: Arc<[Facet]>,
    index: Arc<FacetIndex>,
    min: P,
    max: P,
    shells: usize,
}
impl ValidatedSolid {
    pub fn from_mesh(mesh: &TriMesh) -> Result<Self> {
        Self::from_triangles(mesh.vertices(), mesh.indices())
    }
    pub fn from_triangles(vertices: &[Point3<f32>], triangles: &[[u32; 3]]) -> Result<Self> {
        ensure!(
            !triangles.is_empty() && triangles.len() <= MAX_TRIANGLES,
            "Solid stock needs 1..={MAX_TRIANGLES} triangles"
        );
        ensure!(
            vertices.len() <= MAX_SOURCE_VERTICES,
            "Solid stock exceeds its source-vertex budget"
        );
        for vertex in vertices {
            for value in [vertex.x, vertex.y, vertex.z] {
                validate_coordinate(value as f64)?;
            }
        }
        let mut mapping = vec![None; vertices.len()];
        let mut weld = HashMap::new();
        let mut welded = Vec::new();
        let mut facets = Vec::new();
        let mut unique_faces = HashSet::new();
        for (number, triangle) in triangles.iter().enumerate() {
            let mut ids = [0u32; 3];
            for corner in 0..3 {
                let source = triangle[corner] as usize;
                let vertex = vertices.get(source).with_context(|| {
                    format!("Triangle {number} references missing vertex {source}")
                })?;
                ids[corner] = if let Some(id) = mapping[source] {
                    id
                } else {
                    let key = [
                        canonical_bits(vertex.x),
                        canonical_bits(vertex.y),
                        canonical_bits(vertex.z),
                    ];
                    let id = *weld.entry(key).or_insert_with(|| {
                        let id = welded.len() as u32;
                        welded.push([
                            zero(vertex.x as f64),
                            zero(vertex.y as f64),
                            zero(vertex.z as f64),
                        ]);
                        id
                    });
                    mapping[source] = Some(id);
                    id
                };
            }
            ensure!(
                ids[0] != ids[1] && ids[1] != ids[2] && ids[2] != ids[0],
                "Degenerate welded triangle {number}"
            );
            let mut sorted = ids;
            sorted.sort_unstable();
            ensure!(
                unique_faces.insert(sorted),
                "Duplicate facet at triangle {number}"
            );
            let points = ids.map(|id| welded[id as usize]);
            let areas = [
                orient2(
                    project(points[0], 0),
                    project(points[1], 0),
                    project(points[2], 0),
                ),
                orient2(
                    project(points[0], 1),
                    project(points[1], 1),
                    project(points[2], 1),
                ),
                orient2(
                    project(points[0], 2),
                    project(points[1], 2),
                    project(points[2], 2),
                ),
            ];
            ensure!(
                areas.iter().any(|area| sign(area) != 0),
                "Degenerate collinear triangle {number}"
            );
            let dominant = (0..3)
                .max_by(|a, b| {
                    estimate(&areas[*a])
                        .abs()
                        .total_cmp(&estimate(&areas[*b]).abs())
                })
                .unwrap();
            let (min, max) = point_bounds(&points);
            facets.push(Facet {
                ids,
                min,
                max,
                dominant,
                xy_sign: sign(&areas[2]),
            });
        }
        validate_manifold(&facets, welded.len())?;
        let (min, max) = point_bounds(&welded);
        validate_bounds(min, max)?;
        let index = FacetIndex::new(&facets);
        let budget = Budget::new(MAX_QUERY_STEPS, "Solid intersection query");
        let pair_budget = Budget::new(MAX_PAIR_TESTS, "Solid self-intersection candidate");
        for (i, facet) in facets.iter().enumerate() {
            index.overlapping(facet.min,facet.max,&budget,|j| {
                if j<=i {return Ok(());}
                pair_budget.charge(1)?;
                ensure!(!forbidden_contact(facet,&facets[j],&welded),"Solid stock has a self-intersection or non-topological contact between triangles {i} and {j}");
                Ok(())
            })?;
        }
        let shells = count_shells(&facets, welded.len());
        Ok(Self {
            vertices: Arc::from(welded),
            facets: Arc::from(facets),
            index: Arc::new(index),
            min,
            max,
            shells,
        })
    }
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }
    pub fn triangle_count(&self) -> usize {
        self.facets.len()
    }
    pub fn shell_count(&self) -> usize {
        self.shells
    }
    pub fn bounds(&self) -> (P, P) {
        (self.min, self.max)
    }
    pub fn contains(&self, point: P) -> Result<bool> {
        for value in point {
            validate_coordinate(value)?;
        }
        if (0..3).any(|a| point[a] < self.min[a] || point[a] > self.max[a]) {
            return Ok(false);
        }
        Ok(self
            .column(
                [point[0], point[1]],
                &Budget::new(MAX_QUERY_STEPS, "Solid point query"),
            )?
            .material_at(point[2]))
    }
    fn column(&self, xy: P2, budget: &Budget) -> Result<Column> {
        let mut column = Column {
            crossings: Vec::new(),
            vertical: Vec::new(),
        };
        if xy[0] < self.min[0] || xy[0] > self.max[0] || xy[1] < self.min[1] || xy[1] > self.max[1]
        {
            return Ok(column);
        }
        self.index.column(xy, budget, |index| {
            budget.charge(1)?;
            let facet = &self.facets[index];
            let mut p = facet.points(&self.vertices);
            if facet.xy_sign == 0 {
                if let Some(span) = vertical_span(p, xy) {
                    column.vertical.push(span);
                }
                return Ok(());
            }
            if facet.xy_sign < 0 {
                p.swap(1, 2);
            }
            let q = p.map(|point| [point[0], point[1]]);
            let weights = [
                orient2(q[1], q[2], xy),
                orient2(q[2], q[0], xy),
                orient2(q[0], q[1], xy),
            ];
            if weights.iter().any(|weight| sign(weight) < 0) {
                return Ok(());
            }
            let owned =
                (0..3).all(|i| sign(&weights[i]) != 0 || top_left(q[(i + 1) % 3], q[(i + 2) % 3]));
            let denominator = orient2(q[0], q[1], q[2]);
            let numerator = add(
                &add(&scale(&weights[0], p[0][2]), &scale(&weights[1], p[1][2])),
                &scale(&weights[2], p[2][2]),
            );
            column
                .crossings
                .push(Crossing::new(numerator, denominator, owned));
            Ok(())
        })?;
        column.crossings.sort_by(|a, b| a.compare(b));
        ensure!(
            column.crossings.iter().filter(|hit| hit.owned).count() % 2 == 0,
            "Cannot certify even crossing parity for stock column X{} Y{}",
            xy[0],
            xy[1]
        );
        Ok(column)
    }
}

fn canonical_bits(value: f32) -> u32 {
    if value == 0. {
        0
    } else {
        value.to_bits()
    }
}
fn zero(value: f64) -> f64 {
    if value == 0. {
        0.
    } else {
        value
    }
}
fn validate_coordinate(value: f64) -> Result<()> {
    ensure!(
        value.is_finite()
            && value.abs() <= MAX_COORDINATE
            && (value == 0. || value.abs() >= MIN_NONZERO_COORDINATE),
        "Stock coordinate exceeds the exact-predicate precision range"
    );
    Ok(())
}
fn validate_bounds(min: P, max: P) -> Result<()> {
    for a in 0..3 {
        validate_coordinate(min[a])?;
        validate_coordinate(max[a])?;
        ensure!(
            max[a] > min[a],
            "Stock bounds must have a positive extent on every axis"
        );
    }
    Ok(())
}
fn point_bounds(points: &[P]) -> (P, P) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in points {
        for a in 0..3 {
            min[a] = min[a].min(p[a]);
            max[a] = max[a].max(p[a]);
        }
    }
    (min, max)
}
fn project(p: P, omit: usize) -> P2 {
    match omit {
        0 => [p[1], p[2]],
        1 => [p[2], p[0]],
        _ => [p[0], p[1]],
    }
}
fn top_left(a: P2, b: P2) -> bool {
    b[1] > a[1] || (b[1] == a[1] && b[0] < a[0])
}

#[derive(Debug, Clone)]
struct Facet {
    ids: [u32; 3],
    min: P,
    max: P,
    dominant: usize,
    xy_sign: i8,
}
impl Facet {
    fn points(&self, vertices: &[P]) -> [P; 3] {
        self.ids.map(|id| vertices[id as usize])
    }
}
fn validate_manifold(facets: &[Facet], vertices: usize) -> Result<()> {
    let mut edges: HashMap<(u32, u32), (u32, u8)> = HashMap::new();
    let mut links = vec![Vec::new(); vertices];
    for facet in facets {
        for i in 0..3 {
            let a = facet.ids[i];
            let b = facet.ids[(i + 1) % 3];
            let key = (a.min(b), a.max(b));
            if let Some((from, count)) = edges.get_mut(&key) {
                ensure!(
                    *count == 1,
                    "Nonmanifold stock edge has more than two incident facets"
                );
                ensure!(
                    *from != a,
                    "Stock facet orientation is inconsistent across an edge"
                );
                *count = 2;
            } else {
                edges.insert(key, (a, 1));
            }
            links[a as usize].push((b, facet.ids[(i + 2) % 3]));
        }
    }
    ensure!(
        edges.values().all(|(_, count)| *count == 2),
        "Solid stock is open: an edge does not have two incident facets"
    );
    for (vertex, link) in links.iter().enumerate() {
        ensure!(
            link.len() >= 3,
            "Nonmanifold stock vertex link at vertex {vertex}"
        );
        let mut adjacent: HashMap<u32, Vec<u32>> = HashMap::new();
        for &(a, b) in link {
            adjacent.entry(a).or_default().push(b);
            adjacent.entry(b).or_default().push(a);
        }
        ensure!(
            adjacent
                .values()
                .all(|neighbors| neighbors.len() == 2 && neighbors[0] != neighbors[1]),
            "Nonmanifold stock vertex link at vertex {vertex}"
        );
        let start = *adjacent.keys().next().unwrap();
        let mut previous = u32::MAX;
        let mut current = start;
        let mut count = 0usize;
        loop {
            let neighbors = &adjacent[&current];
            let next = if neighbors[0] != previous {
                neighbors[0]
            } else {
                neighbors[1]
            };
            previous = current;
            current = next;
            count += 1;
            if current == start {
                break;
            }
            ensure!(count <= adjacent.len(), "Invalid stock vertex-link cycle");
        }
        ensure!(
            count == adjacent.len(),
            "Nonmanifold stock vertex link has disconnected fans at vertex {vertex}"
        );
    }
    Ok(())
}
fn count_shells(facets: &[Facet], vertices: usize) -> usize {
    let mut parent: Vec<_> = (0..vertices).collect();
    fn root(parent: &mut [usize], mut v: usize) -> usize {
        while parent[v] != v {
            parent[v] = parent[parent[v]];
            v = parent[v];
        }
        v
    }
    for facet in facets {
        let a = root(&mut parent, facet.ids[0] as usize);
        for id in &facet.ids[1..] {
            let b = root(&mut parent, *id as usize);
            if a != b {
                parent[b] = a;
            }
        }
    }
    (0..vertices)
        .map(|v| root(&mut parent, v))
        .collect::<HashSet<_>>()
        .len()
}

#[derive(Debug)]
struct Budget {
    used: AtomicUsize,
    limit: usize,
    label: &'static str,
}
impl Budget {
    fn new(limit: usize, label: &'static str) -> Self {
        Self {
            used: AtomicUsize::new(0),
            limit,
            label,
        }
    }
    fn charge(&self, count: usize) -> Result<()> {
        let old = self.used.fetch_add(count, AtomicOrdering::Relaxed);
        ensure!(
            old <= self.limit && count <= self.limit - old,
            "{} exceeds its certification budget",
            self.label
        );
        Ok(())
    }
}
#[derive(Debug)]
struct FacetIndex {
    order: Vec<usize>,
    nodes: Vec<FacetNode>,
}
#[derive(Debug)]
struct FacetNode {
    min: P,
    max: P,
    start: usize,
    end: usize,
    children: Option<(usize, usize)>,
}
impl FacetIndex {
    fn new(facets: &[Facet]) -> Self {
        let mut result = Self {
            order: (0..facets.len()).collect(),
            nodes: Vec::new(),
        };
        let n = facets.len();
        result.build(facets, 0, n);
        result
    }
    fn build(&mut self, facets: &[Facet], start: usize, end: usize) -> usize {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for id in &self.order[start..end] {
            for a in 0..3 {
                min[a] = min[a].min(facets[*id].min[a]);
                max[a] = max[a].max(facets[*id].max[a]);
            }
        }
        let index = self.nodes.len();
        self.nodes.push(FacetNode {
            min,
            max,
            start,
            end,
            children: None,
        });
        if end - start > 12 {
            let axis = (0..3)
                .max_by(|a, b| (max[*a] - min[*a]).total_cmp(&(max[*b] - min[*b])))
                .unwrap();
            self.order[start..end].sort_unstable_by(|a, b| {
                (facets[*a].min[axis] + facets[*a].max[axis])
                    .total_cmp(&(facets[*b].min[axis] + facets[*b].max[axis]))
            });
            let middle = (start + end) / 2;
            let left = self.build(facets, start, middle);
            let right = self.build(facets, middle, end);
            self.nodes[index].children = Some((left, right));
        }
        index
    }
    fn overlapping(
        &self,
        min: P,
        max: P,
        budget: &Budget,
        mut visit: impl FnMut(usize) -> Result<()>,
    ) -> Result<()> {
        let mut stack = vec![0usize];
        while let Some(index) = stack.pop() {
            budget.charge(1)?;
            let node = &self.nodes[index];
            if (0..3).any(|a| max[a] < node.min[a] || min[a] > node.max[a]) {
                continue;
            }
            if let Some((a, b)) = node.children {
                stack.push(a);
                stack.push(b);
            } else {
                for id in &self.order[node.start..node.end] {
                    visit(*id)?;
                }
            }
        }
        Ok(())
    }
    fn column(
        &self,
        xy: P2,
        budget: &Budget,
        mut visit: impl FnMut(usize) -> Result<()>,
    ) -> Result<()> {
        let mut stack = vec![0usize];
        while let Some(index) = stack.pop() {
            budget.charge(1)?;
            let node = &self.nodes[index];
            if xy[0] < node.min[0]
                || xy[0] > node.max[0]
                || xy[1] < node.min[1]
                || xy[1] > node.max[1]
            {
                continue;
            }
            if let Some((a, b)) = node.children {
                stack.push(a);
                stack.push(b);
            } else {
                for id in &self.order[node.start..node.end] {
                    visit(*id)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Column {
    crossings: Vec<Crossing>,
    vertical: Vec<(Crossing, Crossing)>,
}
impl Column {
    fn material_at(&self, z: f64) -> bool {
        if self.vertical.iter().any(|(low, high)| {
            low.compare_z(z) != Ordering::Greater && high.compare_z(z) != Ordering::Less
        }) {
            return true;
        }
        let mut material = false;
        for crossing in &self.crossings {
            match crossing.compare_z(z) {
                Ordering::Less => {
                    if crossing.owned {
                        material = !material
                    }
                }
                Ordering::Equal => return true,
                Ordering::Greater => break,
            }
        }
        material
    }
}
#[derive(Debug, Clone)]
struct Crossing {
    numerator: Expansion,
    denominator: Expansion,
    low: f64,
    high: f64,
    owned: bool,
}
impl Crossing {
    fn new(mut numerator: Expansion, mut denominator: Expansion, owned: bool) -> Self {
        if sign(&denominator) < 0 {
            numerator = negate(&numerator);
            denominator = negate(&denominator);
        }
        let value = estimate(&numerator) / estimate(&denominator);
        let error = value.abs() * f64::EPSILON * 32.;
        Self {
            numerator,
            denominator,
            low: next_down(value - error),
            high: next_up(value + error),
            owned,
        }
    }
    fn scalar(z: f64) -> Self {
        Self::new(scalar(z), scalar(1.), false)
    }
    fn compare(&self, other: &Self) -> Ordering {
        if self.high < other.low {
            Ordering::Less
        } else if self.low > other.high {
            Ordering::Greater
        } else {
            sign(&subtract(
                &mul(&self.numerator, &other.denominator),
                &mul(&other.numerator, &self.denominator),
            ))
            .cmp(&0)
        }
    }
    fn compare_z(&self, z: f64) -> Ordering {
        if self.high < z {
            Ordering::Less
        } else if self.low > z {
            Ordering::Greater
        } else {
            sign(&subtract(&self.numerator, &scale(&self.denominator, z))).cmp(&0)
        }
    }
}
fn vertical_span(points: [P; 3], xy: P2) -> Option<(Crossing, Crossing)> {
    let q = points.map(|p| [p[0], p[1]]);
    let line = (0..3).find(|i| q[*i] != q[(*i + 1) % 3])?;
    if orient2_sign(q[line], q[(line + 1) % 3], xy) != 0 {
        return None;
    }
    let mut hits = Vec::new();
    for i in 0..3 {
        let a = points[i];
        let b = points[(i + 1) % 3];
        let axis = if (b[0] - a[0]).abs() >= (b[1] - a[1]).abs() {
            0
        } else {
            1
        };
        if a[axis] == b[axis] {
            if xy == [a[0], a[1]] {
                hits.push(Crossing::scalar(a[2]));
                hits.push(Crossing::scalar(b[2]));
            }
            continue;
        }
        if xy[axis] < a[axis].min(b[axis]) || xy[axis] > a[axis].max(b[axis]) {
            continue;
        }
        let numerator = add(
            &scale(&diff(b[axis], xy[axis]), a[2]),
            &scale(&diff(xy[axis], a[axis]), b[2]),
        );
        hits.push(Crossing::new(numerator, diff(b[axis], a[axis]), false));
    }
    if hits.is_empty() {
        None
    } else {
        hits.sort_by(|a, b| a.compare(b));
        Some((hits[0].clone(), hits.last().unwrap().clone()))
    }
}

fn forbidden_contact(a: &Facet, b: &Facet, vertices: &[P]) -> bool {
    if (0..3).any(|axis| a.max[axis] < b.min[axis] || b.max[axis] < a.min[axis]) {
        return false;
    }
    let common: Vec<_> = a.ids.into_iter().filter(|id| b.ids.contains(id)).collect();
    let pa = a.points(vertices);
    let pb = b.points(vertices);
    if common.len() == 2 {
        let third_a = pa[a.ids.iter().position(|id| !common.contains(id)).unwrap()];
        let third_b = pb[b.ids.iter().position(|id| !common.contains(id)).unwrap()];
        if orient3_sign(pa[0], pa[1], pa[2], third_b) != 0 {
            return false;
        }
        let edge_a = project(vertices[common[0] as usize], a.dominant);
        let edge_b = project(vertices[common[1] as usize], a.dominant);
        return orient2_sign(edge_a, edge_b, project(third_a, a.dominant))
            == orient2_sign(edge_a, edge_b, project(third_b, a.dominant));
    }
    if common.len() == 1 {
        let shared = vertices[common[0] as usize];
        let coplanar = pb
            .iter()
            .all(|p| orient3_sign(pa[0], pa[1], pa[2], *p) == 0);
        if coplanar {
            return coplanar_extra_contact(pa, pb, shared, a.dominant);
        }
        let da = plane_cut_direction(pa, a.ids, common[0], pb);
        let db = plane_cut_direction(pb, b.ids, common[0], pa);
        if let (Some(da), Some(db)) = (da, db) {
            for axis in 0..3 {
                let first = sign(&da[axis]);
                if first != 0 {
                    return first == sign(&db[axis]);
                }
            }
        }
        return false;
    }
    triangles_intersect(pa, pb)
}
fn plane_cut_direction(points: [P; 3], ids: [u32; 3], shared: u32, plane: [P; 3]) -> Option<EVec> {
    let shared_point = points[ids.iter().position(|id| *id == shared).unwrap()];
    let other: Vec<_> = (0..3)
        .filter(|i| ids[*i] != shared)
        .map(|i| points[i])
        .collect();
    let sa = orient3_sign(plane[0], plane[1], plane[2], other[0]);
    let sb = orient3_sign(plane[0], plane[1], plane[2], other[1]);
    if sa != 0 && sa == sb {
        return None;
    }
    if sa == 0 {
        return Some(evec_difference(other[0], shared_point));
    }
    if sb == 0 {
        return Some(evec_difference(other[1], shared_point));
    }
    let a = orient3(plane[0], plane[1], plane[2], other[0]);
    let b = orient3(plane[0], plane[1], plane[2], other[1]);
    let denominator = subtract(&b, &a);
    let u = evec_difference(other[0], shared_point);
    let v = evec_difference(other[1], shared_point);
    let mut direction = std::array::from_fn(|i| subtract(&mul(&b, &u[i]), &mul(&a, &v[i])));
    if sign(&denominator) < 0 {
        direction = direction.map(|x| negate(&x));
    }
    Some(direction)
}
fn coplanar_extra_contact(a: [P; 3], b: [P; 3], shared: P, axis: usize) -> bool {
    let a = a.map(|p| project(p, axis));
    let b = b.map(|p| project(p, axis));
    let shared = project(shared, axis);
    if a.iter().any(|p| *p != shared && point_in_triangle(*p, b))
        || b.iter().any(|p| *p != shared && point_in_triangle(*p, a))
    {
        return true;
    }
    for i in 0..3 {
        for j in 0..3 {
            if forbidden_segment_contact(a[i], a[(i + 1) % 3], b[j], b[(j + 1) % 3], shared) {
                return true;
            }
        }
    }
    false
}
fn point_in_triangle(p: P2, t: [P2; 3]) -> bool {
    let winding = orient2_sign(t[0], t[1], t[2]);
    (0..3).all(|i| orient2_sign(t[i], t[(i + 1) % 3], p) * winding >= 0)
}
fn point_on_segment(p: P2, a: P2, b: P2) -> bool {
    orient2_sign(a, b, p) == 0 && (0..2).all(|i| p[i] >= a[i].min(b[i]) && p[i] <= a[i].max(b[i]))
}
fn forbidden_segment_contact(a: P2, b: P2, c: P2, d: P2, allowed: P2) -> bool {
    let ab_c = orient2_sign(a, b, c);
    let ab_d = orient2_sign(a, b, d);
    let cd_a = orient2_sign(c, d, a);
    let cd_b = orient2_sign(c, d, b);
    if ab_c * ab_d < 0 && cd_a * cd_b < 0 {
        return true;
    }
    [a, b]
        .into_iter()
        .any(|p| p != allowed && point_on_segment(p, c, d))
        || [c, d]
            .into_iter()
            .any(|p| p != allowed && point_on_segment(p, a, b))
}
fn float_cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn float_sub(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] - b[i])
}
fn float_separates(axis: P, a: [P; 3], b: [P; 3]) -> bool {
    if axis == [0.; 3] {
        return false;
    }
    let bounds = |points: [P; 3]| {
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for point in points {
            let terms = std::array::from_fn::<_, 3, _>(|i| point[i] * axis[i]);
            let value = terms.iter().sum::<f64>();
            let error = terms.iter().map(|v| v.abs()).sum::<f64>() * f64::EPSILON * 32.;
            low = low.min(next_down(value - error));
            high = high.max(next_up(value + error));
        }
        (low, high)
    };
    let (amin, amax) = bounds(a);
    let (bmin, bmax) = bounds(b);
    amax < bmin || bmax < amin
}
fn exact_separates(axis: &EVec, a: [P; 3], b: [P; 3]) -> bool {
    if axis.iter().all(|x| sign(x) == 0) {
        return false;
    }
    let projections = |points: [P; 3]| {
        points.map(|p| {
            add(
                &add(&scale(&axis[0], p[0]), &scale(&axis[1], p[1])),
                &scale(&axis[2], p[2]),
            )
        })
    };
    let pa = projections(a);
    let pb = projections(b);
    let amin = pa.iter().min_by(|x, y| compare(x, y)).unwrap();
    let amax = pa.iter().max_by(|x, y| compare(x, y)).unwrap();
    let bmin = pb.iter().min_by(|x, y| compare(x, y)).unwrap();
    let bmax = pb.iter().max_by(|x, y| compare(x, y)).unwrap();
    compare(amax, bmin) == Ordering::Less || compare(bmax, amin) == Ordering::Less
}
fn triangles_intersect(a: [P; 3], b: [P; 3]) -> bool {
    let ea: [P; 3] = std::array::from_fn(|i| float_sub(a[(i + 1) % 3], a[i]));
    let eb: [P; 3] = std::array::from_fn(|i| float_sub(b[(i + 1) % 3], b[i]));
    let na = float_cross(ea[0], ea[1]);
    let nb = float_cross(eb[0], eb[1]);
    let mut axes = vec![na, nb];
    for u in ea {
        for v in eb {
            axes.push(float_cross(u, v));
        }
    }
    for edge in ea.into_iter().chain(eb) {
        axes.push(float_cross(na, edge));
        axes.push(float_cross(nb, edge));
    }
    if axes.into_iter().any(|axis| float_separates(axis, a, b)) {
        return false;
    }
    let ea: [EVec; 3] = std::array::from_fn(|i| evec_difference(a[(i + 1) % 3], a[i]));
    let eb: [EVec; 3] = std::array::from_fn(|i| evec_difference(b[(i + 1) % 3], b[i]));
    let na = e_cross(&ea[0], &ea[1]);
    let nb = e_cross(&eb[0], &eb[1]);
    let mut axes = vec![na.clone(), nb.clone()];
    for u in &ea {
        for v in &eb {
            axes.push(e_cross(u, v));
        }
    }
    for edge in ea.iter().chain(&eb) {
        axes.push(e_cross(&na, edge));
        axes.push(e_cross(&nb, edge));
    }
    !axes.iter().any(|axis| exact_separates(axis, a, b))
}

// Error-free expansion arithmetic. All mesh inputs are f32 dyadics and grid
// inputs satisfy the explicit coordinate range; degree-five expressions stay
// inside normal f64 range, including their least-significant exact terms.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let bv = sum - a;
    let av = sum - bv;
    (sum, (a - av) + (b - bv))
}
fn scalar(value: f64) -> Expansion {
    if value == 0. {
        Vec::new()
    } else {
        vec![value]
    }
}
fn grow(expansion: &[f64], value: f64) -> Expansion {
    let mut q = value;
    let mut out = Vec::with_capacity(expansion.len() + 1);
    for component in expansion {
        let (sum, error) = two_sum(q, *component);
        if error != 0. {
            out.push(error);
        }
        q = sum;
    }
    if q != 0. {
        out.push(q);
    }
    out
}
fn add(a: &Expansion, b: &Expansion) -> Expansion {
    let mut result = a.clone();
    for value in b {
        result = grow(&result, *value);
    }
    result
}
fn negate(a: &Expansion) -> Expansion {
    a.iter().map(|v| -v).collect()
}
fn subtract(a: &Expansion, b: &Expansion) -> Expansion {
    add(a, &negate(b))
}
fn diff(a: f64, b: f64) -> Expansion {
    grow(&scalar(a), -b)
}
fn product(a: f64, b: f64) -> Expansion {
    let value = a * b;
    let error = a.mul_add(b, -value);
    let mut result = scalar(error);
    if value != 0. {
        result.push(value);
    }
    result
}
fn mul(a: &Expansion, b: &Expansion) -> Expansion {
    let mut result = Vec::new();
    for x in a {
        for y in b {
            result = add(&result, &product(*x, *y));
        }
    }
    result
}
fn scale(a: &Expansion, value: f64) -> Expansion {
    mul(a, &scalar(value))
}
fn sign(a: &Expansion) -> i8 {
    a.last().map(|v| if *v > 0. { 1 } else { -1 }).unwrap_or(0)
}
fn estimate(a: &Expansion) -> f64 {
    a.iter().sum()
}
fn compare(a: &Expansion, b: &Expansion) -> Ordering {
    sign(&subtract(a, b)).cmp(&0)
}
fn evec_difference(a: P, b: P) -> EVec {
    std::array::from_fn(|i| diff(a[i], b[i]))
}
fn e_cross(a: &EVec, b: &EVec) -> EVec {
    [
        subtract(&mul(&a[1], &b[2]), &mul(&a[2], &b[1])),
        subtract(&mul(&a[2], &b[0]), &mul(&a[0], &b[2])),
        subtract(&mul(&a[0], &b[1]), &mul(&a[1], &b[0])),
    ]
}
fn orient2(a: P2, b: P2, c: P2) -> Expansion {
    subtract(
        &mul(&diff(a[0], c[0]), &diff(b[1], c[1])),
        &mul(&diff(a[1], c[1]), &diff(b[0], c[0])),
    )
}
pub(crate) fn orient2_sign(a: P2, b: P2, c: P2) -> i8 {
    let x = (a[0] - c[0]) * (b[1] - c[1]);
    let y = (a[1] - c[1]) * (b[0] - c[0]);
    let value = x - y;
    if value.abs() > (x.abs() + y.abs()) * f64::EPSILON * 32. {
        if value > 0. {
            1
        } else {
            -1
        }
    } else {
        sign(&orient2(a, b, c))
    }
}
fn orient3(a: P, b: P, c: P, d: P) -> Expansion {
    let ad = evec_difference(a, d);
    let bd = evec_difference(b, d);
    let cd = evec_difference(c, d);
    let normal = e_cross(&bd, &cd);
    add(
        &add(&mul(&ad[0], &normal[0]), &mul(&ad[1], &normal[1])),
        &mul(&ad[2], &normal[2]),
    )
}
pub(crate) fn orient3_sign(a: P, b: P, c: P, d: P) -> i8 {
    let ad = float_sub(a, d);
    let bd = float_sub(b, d);
    let cd = float_sub(c, d);
    let terms = [
        ad[0] * bd[1] * cd[2],
        ad[1] * bd[2] * cd[0],
        ad[2] * bd[0] * cd[1],
        -ad[0] * bd[2] * cd[1],
        -ad[1] * bd[0] * cd[2],
        -ad[2] * bd[1] * cd[0],
    ];
    let value = terms.iter().sum::<f64>();
    let error = terms.iter().map(|x| x.abs()).sum::<f64>() * f64::EPSILON * 64.;
    if value.abs() > error {
        if value > 0. {
            1
        } else {
            -1
        }
    } else {
        sign(&orient3(a, b, c, d))
    }
}
fn next_up(value: f64) -> f64 {
    if value == f64::INFINITY {
        value
    } else if value == 0. {
        f64::from_bits(1)
    } else if value > 0. {
        f64::from_bits(value.to_bits() + 1)
    } else {
        f64::from_bits(value.to_bits() - 1)
    }
}
fn next_down(value: f64) -> f64 {
    -next_up(-value)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn box_parts(min: [f32; 3], max: [f32; 3]) -> (Vec<Point3<f32>>, Vec<[u32; 3]>) {
        let [x, y, z] = min;
        let [u, v, w] = max;
        (
            vec![
                Point3::new(x, y, z),
                Point3::new(u, y, z),
                Point3::new(u, v, z),
                Point3::new(x, v, z),
                Point3::new(x, y, w),
                Point3::new(u, y, w),
                Point3::new(u, v, w),
                Point3::new(x, v, w),
            ],
            vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 4, 7],
                [0, 7, 3],
                [1, 2, 6],
                [1, 6, 5],
                [0, 1, 5],
                [0, 5, 4],
                [3, 7, 6],
                [3, 6, 2],
            ],
        )
    }
    fn append(a: &mut (Vec<Point3<f32>>, Vec<[u32; 3]>), b: (Vec<Point3<f32>>, Vec<[u32; 3]>)) {
        let offset = a.0.len() as u32;
        a.0.extend(b.0);
        a.1.extend(b.1.into_iter().map(|t| t.map(|id| id + offset)));
    }
    fn solid(parts: &(Vec<Point3<f32>>, Vec<[u32; 3]>)) -> ValidatedSolid {
        ValidatedSolid::from_triangles(&parts.0, &parts.1).unwrap()
    }
    #[test]
    fn box_grid_and_solid_agree_at_cell_centres_including_closed_boundaries() {
        let parts = box_parts([-1.; 3], [1.; 3]);
        let solid = solid(&parts);
        let spec = GridSpec::new([-1.5; 3], [1.5; 3], [3; 3]).unwrap();
        let mesh_grid = InitialStockGrid::from_solid(&solid, spec).unwrap();
        let box_grid = InitialStockGrid::from_box(spec, [-1.; 3], [1.; 3]).unwrap();
        assert_eq!(mesh_grid.cells(), box_grid.cells());
        assert!(mesh_grid.cells().iter().all(|cell| *cell == 0));
        for point in [
            [-1., 0., 0.],
            [1., 0., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [-1., -1., 1.],
        ] {
            assert!(solid.contains(point).unwrap(), "Closed boundary {point:?}");
        }
        assert!(!solid.contains([1.0001, 0., 0.]).unwrap());
        let padded = GridSpec::padded_stock_bounds([-1.; 3], [1.; 3], [4; 3]).unwrap();
        assert_eq!(padded.min(), [-2.; 3]);
        assert_eq!(padded.spacing(), [1.; 3]);
        let grid = InitialStockGrid::from_solid(&solid, padded).unwrap();
        assert_eq!(grid.cells().iter().filter(|c| **c == 0).count(), 8);
    }
    #[test]
    fn nested_shells_are_cavities_without_changing_their_winding() {
        let mut parts = box_parts([-2.; 3], [2.; 3]);
        append(&mut parts, box_parts([-1.; 3], [1.; 3]));
        let solid = solid(&parts);
        assert_eq!(solid.shell_count(), 2);
        assert!(!solid.contains([0.; 3]).unwrap());
        assert!(solid.contains([1.5, 0., 0.]).unwrap());
        let spec = GridSpec::new([-1.5; 3], [1.5; 3], [3; 3]).unwrap();
        let grid = InitialStockGrid::from_solid(&solid, spec).unwrap();
        assert_eq!(grid.cells()[13], 1);
        assert_eq!(grid.cells().iter().filter(|v| **v == 1).count(), 1);
    }
    #[test]
    fn a_representable_narrow_cavity_is_never_epsilon_merged() {
        let mut parts = box_parts([-1.; 3], [1.; 3]);
        append(
            &mut parts,
            box_parts([-0.75, -0.75, -5e-14], [0.75, 0.75, 5e-14]),
        );
        let solid = solid(&parts);
        let spec = GridSpec::new([-0.5, -0.5, -1.5e-13], [0.5, 0.5, 1.5e-13], [1, 1, 3]).unwrap();
        let grid = InitialStockGrid::from_solid(&solid, spec).unwrap();
        assert_eq!(grid.cells(), &[0, 1, 0]);
    }
    #[test]
    fn cylinder_has_air_outside_its_radius_and_reset_does_not_mutate_the_base() {
        let spec = GridSpec::new([-1.; 3], [1.; 3], [3, 3, 1]).unwrap();
        let grid = InitialStockGrid::from_cylinder(spec, [0., 0.], 0.8, -1., 1.).unwrap();
        assert_eq!(grid.cells().iter().filter(|cell| **cell == 0).count(), 5);
        let original = grid.base_cells();
        let mut live = grid.fresh_state();
        live.fill(9);
        assert_eq!(grid.cells(), original.as_ref());
        grid.reset(&mut live).unwrap();
        assert_eq!(live, grid.cells());
        let mut external = grid.base_cells();
        Arc::make_mut(&mut external)[0] = 99;
        assert_ne!(grid.cells()[0], 99);
        assert!(grid.reset(&mut live[..2]).is_err());
    }
    #[test]
    fn exact_welding_accepts_independent_facet_vertices_and_normalizes_signed_zero() {
        let parts = box_parts([0.; 3], [1.; 3]);
        let mut vertices = Vec::new();
        let mut triangles = Vec::new();
        for t in parts.1 {
            let offset = vertices.len() as u32;
            for id in t {
                let mut p = parts.0[id as usize];
                if p.x == 0. {
                    p.x = -0.;
                }
                vertices.push(p);
            }
            triangles.push([offset, offset + 1, offset + 2]);
        }
        let solid = ValidatedSolid::from_triangles(&vertices, &triangles).unwrap();
        assert_eq!(solid.vertex_count(), 8);
        assert!(solid.contains([0.5; 3]).unwrap());
    }
    #[test]
    fn open_degenerate_duplicate_and_inconsistently_oriented_meshes_are_rejected() {
        let parts = box_parts([-1.; 3], [1.; 3]);
        let mut open = parts.1.clone();
        open.pop();
        assert!(ValidatedSolid::from_triangles(&parts.0, &open)
            .unwrap_err()
            .to_string()
            .contains("open"));
        let mut duplicate = parts.1.clone();
        duplicate.push(duplicate[0]);
        assert!(ValidatedSolid::from_triangles(&parts.0, &duplicate)
            .unwrap_err()
            .to_string()
            .contains("Duplicate"));
        let mut bad = parts.1.clone();
        bad[0].swap(0, 1);
        assert!(ValidatedSolid::from_triangles(&parts.0, &bad)
            .unwrap_err()
            .to_string()
            .contains("orientation"));
        let mut degenerate = parts.1.clone();
        degenerate[0] = [0, 0, 1];
        assert!(ValidatedSolid::from_triangles(&parts.0, &degenerate)
            .unwrap_err()
            .to_string()
            .contains("Degenerate"));
    }
    #[test]
    fn disconnected_vertex_fans_and_interpenetrating_closed_shells_are_rejected() {
        let mut touching = box_parts([0.; 3], [1.; 3]);
        append(&mut touching, box_parts([1.; 3], [2.; 3]));
        assert!(ValidatedSolid::from_triangles(&touching.0, &touching.1)
            .unwrap_err()
            .to_string()
            .contains("vertex link"));
        let mut crossing = box_parts([-1.; 3], [1.; 3]);
        append(
            &mut crossing,
            box_parts([-0.5, -0.5, -0.5], [1.5, 1.5, 1.5]),
        );
        assert!(ValidatedSolid::from_triangles(&crossing.0, &crossing.1)
            .unwrap_err()
            .to_string()
            .contains("self-intersection"));
    }
    #[test]
    fn tessellated_sphere_has_material_inside_and_air_outside() {
        let (segments, rings) = (24u32, 12u32);
        let mut vertices = vec![Point3::new(0., 0., 1.), Point3::new(0., 0., -1.)];
        for j in 1..rings {
            let theta = std::f64::consts::PI * j as f64 / rings as f64;
            for i in 0..segments {
                let phi = std::f64::consts::TAU * i as f64 / segments as f64;
                vertices.push(Point3::new(
                    (theta.sin() * phi.cos()) as f32,
                    (theta.sin() * phi.sin()) as f32,
                    theta.cos() as f32,
                ));
            }
        }
        let mut triangles = Vec::new();
        for i in 0..segments {
            let next = (i + 1) % segments;
            triangles.push([0, 2 + i, 2 + next]);
            let last = 2 + (rings - 2) * segments;
            triangles.push([1, last + next, last + i]);
        }
        for j in 0..rings - 2 {
            for i in 0..segments {
                let next = (i + 1) % segments;
                let a = 2 + j * segments + i;
                let b = 2 + j * segments + next;
                let c = a + segments;
                let d = b + segments;
                triangles.extend([[a, c, d], [a, d, b]]);
            }
        }
        let solid = ValidatedSolid::from_triangles(&vertices, &triangles).unwrap();
        let spec = GridSpec::new([-1.2; 3], [1.2; 3], [9; 3]).unwrap();
        let grid = InitialStockGrid::from_solid(&solid, spec).unwrap();
        for z in 0..9 {
            for y in 0..9 {
                for x in 0..9 {
                    let p = spec.cell_center([x, y, z]).unwrap();
                    let radius = p.iter().map(|v| v * v).sum::<f64>().sqrt();
                    let value = grid.cells()[spec.index([x, y, z]).unwrap()];
                    if radius < 0.8 {
                        assert_eq!(value, 0, "{p:?}");
                    } else if radius > 1. {
                        assert_eq!(value, 1, "{p:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn invalid_grid_sizes_bounds_and_padding_fail_before_allocation() {
        assert!(GridSpec::new([0.; 3], [1.; 3], [0, 2, 2]).is_err());
        assert!(GridSpec::new([0.; 3], [1.; 3], [1024; 3]).is_err());
        assert!(GridSpec::new([0.; 3], [0., 1., 1.], [2; 3]).is_err());
        assert!(GridSpec::padded_stock_bounds([0.; 3], [1.; 3], [2; 3]).is_err());
    }

    #[test]
    fn cancellable_solid_grid_reports_column_progress_and_aborts_when_cancelled() {
        let solid = ValidatedSolid::from_triangles(
            &[
                Point3::new(0., 0., 0.),
                Point3::new(2., 0., 0.),
                Point3::new(2., 2., 0.),
                Point3::new(0., 2., 0.),
                Point3::new(0., 0., 2.),
                Point3::new(2., 0., 2.),
                Point3::new(2., 2., 2.),
                Point3::new(0., 2., 2.),
            ],
            &[
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        )
        .unwrap();
        let spec = GridSpec::new([-0.5; 3], [2.5; 3], [4, 5, 3]).unwrap();
        let done = AtomicUsize::new(0);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let grid =
            InitialStockGrid::from_solid_cancellable(&solid, spec, &cancel, Some(&done)).unwrap();
        assert_eq!(done.load(AtomicOrdering::Relaxed), 4 * 5);
        assert_eq!(grid.cells().len(), 4 * 5 * 3);

        cancel.store(true, AtomicOrdering::Relaxed);
        let err = InitialStockGrid::from_solid_cancellable(&solid, spec, &cancel, None)
            .err()
            .unwrap();
        assert!(err.to_string().contains("cancelled"), "{err:#}");
    }
}
