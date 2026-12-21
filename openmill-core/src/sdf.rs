//! Stock comparison against a closed target mesh.
//! Field samples share the cell-centre convention of the simulation texture.

use crate::stock_grid::{GridSpec, InitialStockGrid, ValidatedSolid};
use anyhow::{ensure, Context, Result};
use nalgebra::Point3;
use parry3d::bounding_volume::Aabb;
use parry3d::query::PointQuery;
use parry3d::shape::TriMesh;
use rayon::prelude::*;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct DistanceField {
    pub grid: GridSpec,
    /// Signed distance to the target boundary in mm. Positive lies outside.
    pub distances_mm: Vec<f32>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Deviation {
    pub volume_beyond_tolerance_mm3: f64,
    /// Bounds due to target-field sampling, relative to the voxelized stock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_bounds_mm3: Option<[f64; 2]>,
    pub max_depth_mm: f32,
    pub location_mm: Option<[f64; 3]>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct DeviationReport {
    pub excess: Deviation,
    pub missing: Deviation,
    pub tolerance_mm: f32,
    pub sample_spacing_mm: [f64; 3],
}

pub fn comparison_grid(stock: &Aabb, target: &Aabb) -> Result<GridSpec> {
    let low: [f64; 3] = stock.mins.inf(&target.mins).coords.cast::<f64>().into();
    let high: [f64; 3] = stock.maxs.sup(&target.maxs).coords.cast::<f64>().into();
    let extents: [f64; 3] = std::array::from_fn(|i| high[i] - low[i]);
    ensure!(
        extents
            .iter()
            .all(|length| length.is_finite() && *length > 0.0),
        "Stock comparison requires finite three-dimensional bounds"
    );
    let longest = extents.into_iter().fold(0.0_f64, f64::max);
    let pitch = (extents.iter().product::<f64>() / f64::from(128u32.pow(3)))
        .cbrt()
        .max(longest / 254.0);
    // Air samples on both sides let the heatmap interpolate at the outer faces.
    GridSpec::new(
        low.map(|value| value - pitch),
        high.map(|value| value + pitch),
        extents.map(|length| (length / pitch).ceil() as u32 + 2),
    )
}

pub fn compute_sdf(mesh: &TriMesh, grid: GridSpec, cancel: &AtomicBool) -> Result<DistanceField> {
    let solid = ValidatedSolid::from_mesh(mesh)
        .context("Stock comparison requires a closed target solid")?;
    let target = InitialStockGrid::from_solid_cancellable(&solid, grid, cancel, None)?;
    let plane = grid.resolution()[0] as usize * grid.resolution()[1] as usize;
    let mut distances_mm = vec![0.0; grid.len()];
    distances_mm
        .par_chunks_mut(plane)
        .enumerate()
        .try_for_each(|(z, row)| -> Result<()> {
            check_cancel(cancel)?;
            for (offset, distance) in row.iter_mut().enumerate() {
                let index = z * plane + offset;
                let position = cell_position(grid, z, offset);
                let p = Point3::from(position.map(|v| v as f32));
                let surface = mesh.project_local_point(&p, false).point;
                let magnitude = (p - surface).norm();
                *distance = if target.cells()[index] == 0 {
                    -magnitude
                } else {
                    magnitude
                };
            }
            Ok(())
        })?;
    Ok(DistanceField { grid, distances_mm })
}

impl DistanceField {
    /// Compare sampled occupancy against the target, including the space
    /// outside the starting stock. Depths are measured to the nominal surface.
    pub fn compare(
        &self,
        tolerance_mm: f32,
        stock_at: impl Fn([f64; 3]) -> bool + Sync,
        cancel: &AtomicBool,
    ) -> Result<DeviationReport> {
        ensure!(
            tolerance_mm.is_finite() && tolerance_mm >= 0.0,
            "Invalid comparison tolerance"
        );
        let spacing = self.grid.spacing();
        let cell_volume: f64 = spacing.iter().product();
        let plane = self.grid.resolution()[0] as usize * self.grid.resolution()[1] as usize;
        let [excess, missing] = self
            .distances_mm
            .par_chunks(plane)
            .enumerate()
            .map(|(z, row)| -> Result<[Deviation; 2]> {
                check_cancel(cancel)?;
                let mut out = [Deviation::default(); 2];
                for (offset, &distance) in row.iter().enumerate() {
                    if distance == 0.0 {
                        continue;
                    }
                    let position = cell_position(self.grid, z, offset);
                    let occupied = stock_at(position);
                    if occupied == (distance < 0.0) {
                        continue;
                    }
                    let summary = &mut out[usize::from(!occupied)];
                    let depth = distance.abs();
                    if depth > summary.max_depth_mm {
                        summary.max_depth_mm = depth;
                        summary.location_mm = Some(position);
                    }
                    if depth > tolerance_mm {
                        summary.volume_beyond_tolerance_mm3 += cell_volume;
                    }
                }
                Ok(out)
            })
            .try_reduce(
                || [Deviation::default(); 2],
                |mut left, right| {
                    for (before, update) in left.iter_mut().zip(right) {
                        if update.max_depth_mm > before.max_depth_mm {
                            before.max_depth_mm = update.max_depth_mm;
                            before.location_mm = update.location_mm;
                        }
                        before.volume_beyond_tolerance_mm3 += update.volume_beyond_tolerance_mm3;
                    }
                    Ok(left)
                },
            )?;
        Ok(DeviationReport {
            excess,
            missing,
            tolerance_mm,
            sample_spacing_mm: spacing,
        })
    }

    /// Measure the intersection of stock voxels and target sampling cells.
    /// Each intersection preserves its physical volume. The estimate samples
    /// the interpolated distance at its centre, while the bounds allow all
    /// distances consistent with the nearest field sample and cell size.
    pub fn compare_voxels(
        &self,
        stock: GridSpec,
        occupied: &[u8],
        tolerance_mm: f32,
        cancel: &AtomicBool,
    ) -> Result<DeviationReport> {
        ensure!(
            tolerance_mm.is_finite() && tolerance_mm >= 0.,
            "Invalid comparison tolerance"
        );
        ensure!(
            occupied.len() == stock.len(),
            "Stock snapshot has the wrong number of voxels"
        );
        let grid = self.grid;
        ensure!(
            self.distances_mm.len() == grid.len(),
            "Target field has the wrong number of samples"
        );
        ensure!(
            (0..3).all(|axis| grid.min()[axis] <= stock.min()[axis]
                && grid.max()[axis] >= stock.max()[axis]),
            "The distance field does not cover the simulation stock"
        );
        let [nx, ny, _] = grid.resolution().map(|n| n as usize);
        let [sx, sy, _] = stock.resolution().map(|n| n as usize);
        let [xs, ys, zs] = std::array::from_fn(|axis| split_cells(grid, stock, axis));
        let spacing = grid.spacing();
        let coordinate_scale = grid
            .min()
            .into_iter()
            .chain(grid.max())
            .map(f64::abs)
            .fold(1., f64::max);
        // Signed distance to a closed solid changes by at most the distance
        // between two sample positions, including across its boundary.
        let field_radius = 0.5 * spacing[0].hypot(spacing[1]).hypot(spacing[2])
            + 32. * f64::from(f32::EPSILON) * coordinate_scale;
        let tolerance = f64::from(tolerance_mm);
        let empty = Deviation {
            volume_bounds_mm3: Some([0.; 2]),
            ..Deviation::default()
        };
        let [excess, missing] = self
            .distances_mm
            .par_chunks(nx * ny)
            .enumerate()
            .map(|(z, plane)| -> Result<[Deviation; 2]> {
                let mut out = [empty; 2];
                for (y, row) in plane.chunks_exact(nx).enumerate() {
                    check_cancel(cancel)?;
                    for (x, &distance) in row.iter().enumerate() {
                        let distance = f64::from(distance);
                        for zp in &zs[z] {
                            for yp in &ys[y] {
                                for xp in &xs[x] {
                                    let solid =
                                        match (xp.stock_index, yp.stock_index, zp.stock_index) {
                                            (Some(x), Some(y), Some(z)) => {
                                                occupied[(z * sy + y) * sx + x] != 0
                                            }
                                            _ => false,
                                        };
                                    let direction = if solid { 1. } else { -1. };
                                    let center = direction * distance;
                                    let min = center - field_radius;
                                    let max = center + field_radius;
                                    if max <= 0. {
                                        continue;
                                    }
                                    let metric = &mut out[usize::from(!solid)];
                                    let possible_volume = max > tolerance;
                                    let certain_volume = min > tolerance;
                                    let check_depth = max > f64::from(metric.max_depth_mm);
                                    if !possible_volume && !check_depth {
                                        continue;
                                    }
                                    let estimate = if (possible_volume && !certain_volume)
                                        || check_depth
                                    {
                                        let depth = (direction * self.sample_distance(xp, yp, zp))
                                            .clamp(min, max);
                                        if depth > f64::from(metric.max_depth_mm) {
                                            metric.max_depth_mm = depth as f32;
                                            metric.location_mm =
                                                Some([xp.center, yp.center, zp.center]);
                                        }
                                        depth
                                    } else {
                                        center
                                    };
                                    let volume = xp.width * yp.width * zp.width;
                                    let bounds = metric
                                        .volume_bounds_mm3
                                        .as_mut()
                                        .expect("volume accumulator");
                                    if certain_volume {
                                        bounds[0] += volume;
                                    }
                                    if possible_volume {
                                        bounds[1] += volume;
                                    }
                                    if estimate > tolerance {
                                        metric.volume_beyond_tolerance_mm3 += volume;
                                    }
                                }
                            }
                        }
                    }
                }
                Ok(out)
            })
            .try_reduce(
                || [empty; 2],
                |mut left, right| {
                    for (before, update) in left.iter_mut().zip(right) {
                        if update.max_depth_mm > before.max_depth_mm {
                            before.max_depth_mm = update.max_depth_mm;
                            before.location_mm = update.location_mm;
                        }
                        before.volume_beyond_tolerance_mm3 += update.volume_beyond_tolerance_mm3;
                        let a = before
                            .volume_bounds_mm3
                            .as_mut()
                            .expect("volume accumulator");
                        let b = update.volume_bounds_mm3.expect("volume accumulator");
                        a[0] += b[0];
                        a[1] += b[1];
                    }
                    Ok(left)
                },
            )?;
        Ok(DeviationReport {
            excess,
            missing,
            tolerance_mm,
            sample_spacing_mm: spacing,
        })
    }

    fn sample_distance(&self, x: &CellPiece, y: &CellPiece, z: &CellPiece) -> f64 {
        let at = |x, y, z| f64::from(self.distances_mm[z + y + x]);
        let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
        let xy = |z| {
            let along_x = |y| {
                lerp(
                    at(x.sample_offsets[0], y, z),
                    at(x.sample_offsets[1], y, z),
                    x.fraction,
                )
            };
            lerp(
                along_x(y.sample_offsets[0]),
                along_x(y.sample_offsets[1]),
                y.fraction,
            )
        };
        lerp(xy(z.sample_offsets[0]), xy(z.sample_offsets[1]), z.fraction)
    }
}

struct CellPiece {
    stock_index: Option<usize>,
    center: f64,
    width: f64,
    sample_offsets: [usize; 2],
    fraction: f64,
}

fn split_cells(field: GridSpec, stock: GridSpec, axis: usize) -> Vec<Vec<CellPiece>> {
    let field_count = field.resolution()[axis] as usize;
    let [nx, ny, _] = field.resolution().map(|n| n as usize);
    let stride = [1, nx, nx * ny][axis];
    let stock_count = stock.resolution()[axis] as usize;
    let field_min = field.min()[axis];
    let stock_min = stock.min()[axis];
    let field_span = field.max()[axis] - field_min;
    let stock_span = stock.max()[axis] - stock_min;
    let stock_edge = |i| {
        if i == stock_count {
            stock.max()[axis]
        } else {
            stock_min + i as f64 * stock_span / stock_count as f64
        }
    };
    let mut next = 0;
    (0..field_count)
        .map(|i| {
            let low = field_min + i as f64 * field_span / field_count as f64;
            let high = if i + 1 == field_count {
                field.max()[axis]
            } else {
                field_min + (i + 1) as f64 * field_span / field_count as f64
            };
            while next < stock_count && stock_edge(next + 1) <= low {
                next += 1;
            }
            let mut pieces = Vec::new();
            let mut add = |from: f64, to: f64, stock_index| {
                if from < to {
                    let center = from + 0.5 * (to - from);
                    let coord = ((center - field_min) * field_count as f64 / field_span - 0.5)
                        .clamp(0., (field_count - 1) as f64);
                    let lower = coord as usize;
                    pieces.push(CellPiece {
                        stock_index,
                        center,
                        width: to - from,
                        sample_offsets: [lower * stride, (lower + 1).min(field_count - 1) * stride],
                        fraction: coord.fract(),
                    });
                }
            };
            add(low, high.min(stock_min), None);
            for index in next..stock_count {
                let start = stock_edge(index);
                if start >= high {
                    break;
                }
                add(low.max(start), high.min(stock_edge(index + 1)), Some(index));
            }
            add(low.max(stock.max()[axis]), high, None);
            pieces
        })
        .collect()
}

fn cell_position(grid: GridSpec, z: usize, offset: usize) -> [f64; 3] {
    let width = grid.resolution()[0] as usize;
    grid.cell_center([(offset % width) as u32, (offset / width) as u32, z as u32])
        .expect("index in comparison grid")
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(
        !cancel.load(Ordering::Relaxed),
        "Stock comparison cancelled"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use parry3d::math::Point as PPoint;

    fn plane_field(grid: GridSpec) -> DistanceField {
        let [nx, _, _] = grid.resolution();
        let distances_mm = (0..grid.len())
            .map(|i| grid.cell_center([(i % nx as usize) as u32, 0, 0]).unwrap()[0] as f32)
            .collect();
        DistanceField { grid, distances_mm }
    }

    #[test]
    fn thin_stock_between_target_field_centers_still_has_volume() {
        let grid = GridSpec::new([-1., -0.1, -0.1], [1., 0.1, 0.1], [4, 1, 1]).unwrap();
        let field = plane_field(grid);
        let stock = GridSpec::new([0.70, 0.04, 0.04], [0.80, 0.07, 0.07], [3, 5, 2]).unwrap();
        let cancel = AtomicBool::new(false);
        let previous = field
            .compare(
                0.05,
                |p| (0..3).all(|axis| (stock.min()[axis]..stock.max()[axis]).contains(&p[axis])),
                &cancel,
            )
            .unwrap();
        assert_eq!(previous.excess.volume_beyond_tolerance_mm3, 0.);
        let report = field
            .compare_voxels(stock, &vec![1; stock.len()], 0.05, &cancel)
            .unwrap();
        let expected = 0.10 * 0.03 * 0.03;
        assert!((report.excess.volume_beyond_tolerance_mm3 - expected).abs() < 1e-12);
        for bound in report.excess.volume_bounds_mm3.unwrap() {
            assert!((bound - expected).abs() < 1e-12);
        }
        let witness = report.excess.location_mm.unwrap();
        assert!((0..3).all(|axis| (stock.min()[axis]..stock.max()[axis]).contains(&witness[axis])));
    }

    #[test]
    fn mismatched_grids_keep_analytic_excess_and_missing_within_the_sampling_bounds() {
        let cancel = AtomicBool::new(false);
        let stock = GridSpec::new([-1.; 3], [1.; 3], [37, 13, 9]).unwrap();
        // A missing band on the negative side of an analytic target plane,
        // plus a narrow residual band on the positive side.
        let cells: Vec<u8> = (0..stock.len())
            .map(|cell| u8::from((23..=26).contains(&(cell % 37))))
            .collect();
        let tolerance = 0.30_f32;
        let stored_high = -1. + 27. * 2. / 37.;
        let stored_low: f64 = -1. + 23. * 2. / 37.;
        let excess = (stored_high - stored_low.max(f64::from(tolerance))) * 4.;
        let missing = (1. - f64::from(tolerance)) * 4.;
        for count in [7, 23, 71] {
            let field = plane_field(GridSpec::new([-1.; 3], [1.; 3], [count, 17, 15]).unwrap());
            let report = field
                .compare_voxels(stock, &cells, tolerance, &cancel)
                .unwrap();
            for (metric, expected) in [(report.excess, excess), (report.missing, missing)] {
                let [low, high] = metric.volume_bounds_mm3.unwrap();
                assert!(low <= expected && expected <= high);
                assert!(
                    metric.volume_beyond_tolerance_mm3 >= low
                        && metric.volume_beyond_tolerance_mm3 <= high
                );
                assert!((metric.volume_beyond_tolerance_mm3 - expected).abs() < 0.2);
            }
        }
    }

    fn unit_cube() -> TriMesh {
        // 1×1×1 cube centred on the origin. Vertices ±0.5 each axis.
        let v: Vec<PPoint<f32>> = vec![
            PPoint::new(-0.5, -0.5, -0.5),
            PPoint::new(0.5, -0.5, -0.5),
            PPoint::new(0.5, 0.5, -0.5),
            PPoint::new(-0.5, 0.5, -0.5),
            PPoint::new(-0.5, -0.5, 0.5),
            PPoint::new(0.5, -0.5, 0.5),
            PPoint::new(0.5, 0.5, 0.5),
            PPoint::new(-0.5, 0.5, 0.5),
        ];
        let i = vec![
            [0, 2, 1],
            [0, 3, 2], // -Z
            [4, 5, 6],
            [4, 6, 7], // +Z
            [0, 4, 7],
            [0, 7, 3], // -X
            [1, 2, 6],
            [1, 6, 5], // +X
            [0, 1, 5],
            [0, 5, 4], // -Y
            [3, 7, 6],
            [3, 6, 2], // +Y
        ];
        TriMesh::new(v, i)
    }

    #[test]
    fn cube_sdf_signs_are_correct() {
        let mesh = unit_cube();
        let aabb = Aabb::new(PPoint::new(-1.0, -1.0, -1.0), PPoint::new(1.0, 1.0, 1.0));
        let res = [16, 16, 16];
        let grid = GridSpec::new(
            aabb.mins.coords.cast::<f64>().into(),
            aabb.maxs.coords.cast::<f64>().into(),
            res,
        )
        .unwrap();
        let sdf = compute_sdf(&mesh, grid, &AtomicBool::new(false))
            .unwrap()
            .distances_mm;

        let at = |x: usize, y: usize, z: usize| -> f32 {
            sdf[(z * res[1] as usize + y) * res[0] as usize + x]
        };
        // Centre of the AABB lies inside the cube → negative.
        let centre = at(8, 8, 8);
        assert!((centre + 0.4375).abs() < 1e-6, "sample inside: {centre}");
        // A corner of the AABB is well outside the cube → positive.
        let corner = at(0, 0, 0);
        assert!(
            (corner - 0.4375 * 3.0_f32.sqrt()).abs() < 1e-6,
            "sample outside: {corner}"
        );
    }

    #[test]
    fn sdf_resolution_matches_request() {
        let mesh = unit_cube();
        let aabb = Aabb::new(PPoint::new(-1.0, -1.0, -1.0), PPoint::new(1.0, 1.0, 1.0));
        let res = [8, 8, 8];
        let grid = GridSpec::new(
            aabb.mins.coords.cast::<f64>().into(),
            aabb.maxs.coords.cast::<f64>().into(),
            res,
        )
        .unwrap();
        let sdf = compute_sdf(&mesh, grid, &AtomicBool::new(false))
            .unwrap()
            .distances_mm;
        assert_eq!(sdf.len(), 512);
    }

    #[test]
    fn comparison_measures_both_sides_and_applies_tolerance() {
        let cube = unit_cube();
        let reversed = TriMesh::new(
            cube.vertices().to_vec(),
            cube.indices().iter().map(|&[a, b, c]| [a, c, b]).collect(),
        );
        let grid = GridSpec::new([-1.0; 3], [1.0; 3], [8; 3]).unwrap();
        let cancel = AtomicBool::new(false);
        let field = compute_sdf(&reversed, grid, &cancel).unwrap();
        let stock_at = |[x, y, z]: [f64; 3]| {
            ((-0.5)..0.5).contains(&x)
                && ((-0.5)..0.5).contains(&y)
                && ((-0.5)..if x < 0.0 { 0.75 } else { 0.25 }).contains(&z)
        };
        let report = field.compare(0.05, stock_at, &cancel).unwrap();
        for metric in [report.excess, report.missing] {
            assert_eq!(metric.volume_beyond_tolerance_mm3, 0.125);
            assert_eq!(metric.max_depth_mm, 0.125);
        }
        assert!(report.excess.location_mm.unwrap()[0] < 0.0);
        assert!(report.missing.location_mm.unwrap()[0] > 0.0);
        let report = field.compare(0.126, stock_at, &cancel).unwrap();
        assert_eq!(report.excess.volume_beyond_tolerance_mm3, 0.0);
        assert_eq!(report.missing.volume_beyond_tolerance_mm3, 0.0);
        assert_eq!(report.missing.max_depth_mm, 0.125);
    }

    #[test]
    fn comparison_handles_target_beyond_stock_and_rejects_open_meshes() {
        let target = unit_cube();
        let stock = Aabb::new(Point3::new(-1.0, -0.5, -0.5), Point3::new(0.0, 0.5, 0.5));
        assert!(comparison_grid(&stock, target.local_aabb()).unwrap().max()[0] > 0.5);
        let grid = GridSpec::new([-1.0; 3], [1.0; 3], [16; 3]).unwrap();
        let cancel = AtomicBool::new(false);
        let field = compute_sdf(&target, grid, &cancel).unwrap();
        let report = field
            .compare(
                0.05,
                |p| stock.contains_local_point(&Point3::from(p.map(|v| v as f32))),
                &cancel,
            )
            .unwrap();
        assert!(report.excess.volume_beyond_tolerance_mm3 > 0.3);
        assert!(report.missing.volume_beyond_tolerance_mm3 > 0.3);
        let open = TriMesh::new(target.vertices().to_vec(), target.indices()[..11].to_vec());
        assert!(compute_sdf(&open, grid, &cancel).is_err());
    }
}
