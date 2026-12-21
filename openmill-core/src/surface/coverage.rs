//! Conservative coverage checking over a single triangular height patch.
//!
//! Coverage and gouge avoidance are separate questions. This routine only
//! bounds remaining material, and is valid when the triangle is the initial
//! top surface over its XY footprint, with a solid vertical column below it.
use super::{
    contact::DepthField,
    residual_witness::{
        prove_residual_at_point, ResidualSweep, ResidualWitnessCheck, ResidualWitnessSettings,
    },
};
use anyhow::{ensure, Result};
use nalgebra::Point3;
use num_rational::BigRational;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy)]
pub struct CoverageSettings {
    pub allowed_residual_mm: f64,
    pub max_cells: usize,
    pub max_pose_queries: usize,
    /// Total witness subdivisions across all tested points, not per point.
    pub max_witness_cells: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverageLimit {
    CellBudget,
    PoseBudget,
    NumericalResolution,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CoverageCheck {
    /// Upper bound applies everywhere on this patch, not just the samples.
    Covered {
        residual_upper_mm: f64,
        examined_cells: usize,
        pose_queries: usize,
    },
    /// A concrete point at which all supplied moves leave too much stock.
    Residual {
        xy: [f64; 2],
        residual_lower_mm: f64,
        examined_cells: usize,
        pose_queries: usize,
    },
    /// Neither outcome was proved within the requested budgets/precision.
    Inconclusive {
        examined_cells: usize,
        pose_queries: usize,
        reason: CoverageLimit,
    },
}

/// Bound remaining material over a top-surface triangle. The caller must
/// establish that this triangle is the uppermost initial surface everywhere
/// on its footprint, and that the vertical interval between target and top is
/// initially solid. Depth field bounds must enclose the complete XY rectangle.
/// Supply *all* physical tool moves, including inter-path and non-cutting moves,
/// with the correct profiles. Every sweep used to prove coverage must follow
/// the supplied straight-line interpolation; unordered G0 motion cannot be
/// treated as a guaranteed linear cut. The routine does not check gouges, fixture or
/// holder collisions, changing tool axes, or source import tolerance.
pub fn certify_triangle_coverage(
    triangle: [Point3<f64>; 3],
    field: &dyn DepthField,
    moves: &[ResidualSweep],
    settings: CoverageSettings,
) -> Result<CoverageCheck> {
    ensure!(
        settings.allowed_residual_mm.is_finite()
            && settings.allowed_residual_mm >= 1e-5
            && settings.max_cells > 0
            && settings.max_pose_queries > 0
            && settings.max_witness_cells > 0,
        "Invalid coverage accuracy or budget"
    );
    ensure!(
        triangle
            .iter()
            .flat_map(|p| p.iter())
            .all(|v| v.is_finite() && v.abs() <= 1e8),
        "Invalid coverage triangle"
    );
    let area = (triangle[1].x - triangle[0].x) * (triangle[2].y - triangle[0].y)
        - (triangle[1].y - triangle[0].y) * (triangle[2].x - triangle[0].x);
    ensure!(
        area != 0. && area.is_finite(),
        "Coverage triangle has no XY area"
    );
    let mut scale = triangle
        .iter()
        .map(|p| p.coords.amax())
        .fold(1_f64, f64::max);
    for m in moves {
        ensure!(
            m.start
                .iter()
                .chain(m.end.iter())
                .all(|v| v.is_finite() && v.abs() <= 1e8),
            "Invalid coverage move"
        );
        ensure!(
            m.profile.radius.is_finite()
                && m.profile.radius > 0.
                && m.profile.flute_length.is_finite()
                && m.profile.flute_length > 0.,
            "Invalid coverage cutter"
        );
        scale = scale
            .max(m.start.coords.amax())
            .max(m.end.coords.amax())
            .max(m.profile.radius)
            .max(m.profile.flute_length);
    }
    let numeric = scale * f64::EPSILON * 2048.;
    // This upper error includes square-root sensitivity at a ball/bull rim.
    let profile_error = 16. * (scale * numeric).sqrt() + 16. * numeric;
    ensure!(
        profile_error < settings.allowed_residual_mm * 0.05,
        "Coordinate precision exceeds coverage tolerance"
    );
    let mut cells = VecDeque::from([triangle]);
    let mut unresolved = false;
    let (mut examined, mut queries) = (0, 0);
    let mut global_upper = f64::NEG_INFINITY;
    let mut witness_remaining = settings.max_witness_cells;
    while let Some(cell) = cells.pop_front() {
        if examined >= settings.max_cells {
            return Ok(CoverageCheck::Inconclusive {
                examined_cells: examined,
                pose_queries: queries,
                reason: CoverageLimit::CellBudget,
            });
        }
        examined += 1;
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let (mut zlow, mut zhigh) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in cell {
            low[0] = low[0].min(p.x);
            low[1] = low[1].min(p.y);
            high[0] = high[0].max(p.x);
            high[1] = high[1].max(p.y);
            zlow = zlow.min(p.z);
            zhigh = zhigh.max(p.z);
        }
        let (depth_low, depth_high) = field.bounds(low, high);
        crate::toolpath::cancellation::checkpoint()?;
        ensure!(
            depth_low.is_finite()
                && depth_high.is_finite()
                && depth_low >= 0.
                && depth_high >= depth_low,
            "Invalid coverage depth bounds"
        );
        // At each XY position the untouched stock top and its target share
        // the same surface height. Their difference is exactly the requested
        // depth, regardless of the slope across this cell. Adding the full
        // height range would spuriously force subdivision even when the
        // requested removal is already below the residual tolerance.
        let mut remaining_upper = depth_high + 4. * numeric;
        let affine_depth = if remaining_upper > settings.allowed_residual_mm {
            field.affine_upper(cell)
        } else {
            None
        };
        let centre = (cell[0].coords + cell[1].coords + cell[2].coords) / 3.;
        let centre_depth = field.point_bounds([centre.x, centre.y]).0;
        let centre_limit = centre.z - centre_depth + settings.allowed_residual_mm + numeric * 8.;
        'poses: for m in moves {
            if remaining_upper <= settings.allowed_residual_mm {
                break;
            }
            let dx = m.end.x - m.start.x;
            let dy = m.end.y - m.start.y;
            let denom = dx * dx + dy * dy;
            // A cutter entirely above the original stock cannot improve this
            // cell. If even one vertex cannot reach the swept XY footprint,
            // no single pose of this move can cover the complete cell.
            if m.start.z.min(m.end.z) >= zhigh + numeric {
                continue;
            }
            // A single sweep can cover this whole triangle only if it can
            // reach its centre. Separate minima in height and distance are
            // sufficient to discard far-away moves before testing poses.
            let t = if denom > 0. {
                (((centre.x - m.start.x) * dx + (centre.y - m.start.y) * dy) / denom).clamp(0., 1.)
            } else {
                0.
            };
            let r = ((centre.x - m.start.x - t * dx).hypot(centre.y - m.start.y - t * dy)
                - numeric * 8.)
                .max(0.);
            if r > m.profile.radius
                || m.start.z.min(m.end.z) + m.profile.bottom(r) > centre_limit + profile_error
            {
                continue;
            }
            let unreachable_vertex = cell.iter().any(|p| {
                let t = if denom > 0. {
                    (((p.x - m.start.x) * dx + (p.y - m.start.y) * dy) / denom).clamp(0., 1.)
                } else {
                    0.
                };
                (p.x - (m.start.x + dx * t)).hypot(p.y - (m.start.y + dy * t))
                    > m.profile.radius + numeric * 8.
            });
            if unreachable_vertex {
                continue;
            }
            let nearest = if denom > 0. {
                (((centre.x - m.start.x) * dx + (centre.y - m.start.y) * dy) / denom).clamp(0., 1.)
            } else {
                if m.start.z <= m.end.z {
                    0.
                } else {
                    1.
                }
            };
            let lowest = m.start.z.min(m.end.z);
            // For axial moves with enough flute above stock, the lowest tip
            // has the same footprint and dominates every higher pose.
            let only_lowest = denom == 0. && lowest + m.profile.flute_length >= zhigh + numeric;
            let diameter_possible = (0..3).all(|i| {
                (i + 1..3).all(|j| {
                    (cell[i].x - cell[j].x).hypot(cell[i].y - cell[j].y)
                        <= 2. * m.profile.radius + numeric * 16.
                })
            });
            let static_count = if !diameter_possible {
                0
            } else if only_lowest {
                1
            } else {
                4
            };
            for t in [nearest, 0., 0.5, 1.].into_iter().take(static_count) {
                if queries >= settings.max_pose_queries {
                    return Ok(CoverageCheck::Inconclusive {
                        examined_cells: examined,
                        pose_queries: queries,
                        reason: CoverageLimit::PoseBudget,
                    });
                }
                queries += 1;
                let tip = m.start + (m.end - m.start) * t;
                // Convexity of the norm makes the maximum on a triangle occur
                // at a vertex, so this one actual pose covers the whole cell.
                let radial = cell
                    .iter()
                    .map(|p| (p.x - tip.x).hypot(p.y - tip.y))
                    .fold(0_f64, f64::max)
                    + numeric;
                if radial >= m.profile.radius || tip.z + m.profile.flute_length < zhigh + numeric {
                    continue;
                }
                let bottom = m.profile.bottom(radial);
                let error = profile_error + bottom.abs() * f64::EPSILON * 2048.;
                ensure!(
                    bottom.is_finite() && error < settings.allowed_residual_mm * 0.05,
                    "Cutter profile precision exceeds coverage tolerance"
                );
                let candidate = tip.z + bottom + error - zlow + depth_high + numeric * 4.;
                remaining_upper = remaining_upper.min(candidate);
                if remaining_upper <= settings.allowed_residual_mm {
                    break 'poses;
                }
            }
            // For the supported flat, cone, ball and bull profiles, cutter
            // bottom height is convex in radius. The radius constraint and
            // flute-top/stock-height constraint are convex in (XY,time).
            // Thus independently valid poses at the triangle vertices give
            // a valid pose at every barycentric interior point, with bottom
            // height bounded by the maximum of the three vertex bounds.
            let mut bests = [f64::INFINITY; 3];
            // Most paths need just the nearest pose per vertex. Only if it
            // does not prove coverage do we try other times.
            for phase in 0..2 {
                for (index, vertex) in cell.iter().enumerate() {
                    let vertex_t = if denom == 0. {
                        nearest
                    } else {
                        (((vertex.x - m.start.x) * dx + (vertex.y - m.start.y) * dy) / denom)
                            .clamp(0., 1.)
                    };
                    for t in [vertex_t, nearest, 0., 0.5, 1.]
                        .into_iter()
                        .skip(if phase == 0 { 0 } else { 1 })
                        .take(if phase == 0 { 1 } else { 4 })
                    {
                        if queries >= settings.max_pose_queries {
                            return Ok(CoverageCheck::Inconclusive {
                                examined_cells: examined,
                                pose_queries: queries,
                                reason: CoverageLimit::PoseBudget,
                            });
                        }
                        queries += 1;
                        let tip = m.start + (m.end - m.start) * t;
                        let radial = (vertex.x - tip.x).hypot(vertex.y - tip.y) + numeric;
                        if radial >= m.profile.radius
                            || tip.z + m.profile.flute_length < vertex.z + numeric
                        {
                            continue;
                        }
                        let bottom = m.profile.bottom(radial);
                        let error = profile_error + bottom.abs() * f64::EPSILON * 2048.;
                        ensure!(
                            bottom.is_finite() && error < settings.allowed_residual_mm * 0.05,
                            "Cutter profile precision exceeds coverage tolerance"
                        );
                        bests[index] = bests[index].min(tip.z + bottom + error + numeric * 2.);
                    }
                }
                if bests.iter().all(|value| value.is_finite()) {
                    // The initial surface is affine on this cell. Subtract
                    // it at the corresponding vertex, not the global low Z.
                    // Either depth majorant is valid on the entire cell.
                    let swept_upper = |depth: [f64; 3]| {
                        (0..3)
                            .map(|i| bests[i] - cell[i].z + depth[i])
                            .fold(f64::NEG_INFINITY, f64::max)
                            + numeric * 4.
                    };
                    remaining_upper = remaining_upper.min(swept_upper([depth_high; 3]));
                    if let Some(depth) = affine_depth {
                        if depth.iter().all(|d| d.is_finite() && *d >= 0.) {
                            remaining_upper = remaining_upper.min(swept_upper(depth));
                        }
                    }
                    if remaining_upper <= settings.allowed_residual_mm {
                        break 'poses;
                    }
                }
                if only_lowest {
                    break;
                }
            }
        }
        if remaining_upper <= settings.allowed_residual_mm {
            global_upper = global_upper.max(remaining_upper);
            continue;
        }
        // On a thin STEP face, exact splits can keep bisecting the short
        // edge while every centroid misses the design. Probe its overlap
        // once, sharing the same witness budget across the whole patch.
        let mut probes = Vec::new();
        if examined == 1 && centre_depth <= settings.allowed_residual_mm {
            if let Some((min, max)) = field.witness_bounds() {
                let x = low[0].max(min[0]);
                let y = low[1].max(min[1]);
                let dx = high[0].min(max[0]) - x;
                let dy = high[1].min(max[1]) - y;
                if dx > 0. && dy > 0. {
                    for u in [0.5, 0.75, 0.25] {
                        for v in [0.5, 0.75, 0.25] {
                            let xy = [x + u * dx, y + v * dy];
                            if let Some(z) = super::upper_patch::interior_height(&cell, xy, numeric)
                            {
                                probes.push((xy, z));
                            }
                        }
                    }
                }
            }
        }
        for (xy, height) in std::iter::once(([centre.x, centre.y], centre.z)).chain(probes) {
            if witness_remaining == 0 || moves.len() > witness_remaining {
                break;
            }
            let (dlo, dhi) = field.point_bounds(xy);
            ensure!(
                dlo.is_finite() && dhi.is_finite() && dlo >= 0. && dhi >= dlo,
                "Invalid point depth bounds"
            );
            // A low stock top and a high target only weaken the rejection proof.
            let top = height - numeric;
            let target = height + numeric - dlo;
            if target + settings.allowed_residual_mm < top {
                let result = prove_residual_at_point(
                    xy,
                    top,
                    target,
                    moves,
                    ResidualWitnessSettings {
                        allowed_residual_mm: settings.allowed_residual_mm,
                        max_cells: witness_remaining,
                    },
                );
                match result {
                    Ok(ResidualWitnessCheck::Proven {
                        residual_lower_mm, ..
                    }) => {
                        return Ok(CoverageCheck::Residual {
                            xy,
                            residual_lower_mm,
                            examined_cells: examined,
                            pose_queries: queries,
                        })
                    }
                    Ok(ResidualWitnessCheck::Inconclusive { examined_cells }) => {
                        witness_remaining -= examined_cells;
                    }
                    // Numerical ambiguity and witness budget are not a coverage
                    // proof. Continue subdivision instead of claiming failure.
                    Err(_) => {
                        witness_remaining = 0;
                    }
                }
            }
        }
        // A floating midpoint can lie slightly off an edge. Only exact
        // dyadic splits are accepted, so the children provably cover the
        // source cell without an unexamined sliver.
        if let Some(children) = exact_split(cell, numeric) {
            cells.push_back(children[0]);
            cells.push_back(children[1]);
        } else {
            unresolved = true;
        }
    }
    if unresolved {
        return Ok(CoverageCheck::Inconclusive {
            examined_cells: examined,
            pose_queries: queries,
            reason: CoverageLimit::NumericalResolution,
        });
    }
    Ok(CoverageCheck::Covered {
        residual_upper_mm: global_upper.max(0.),
        examined_cells: examined,
        pose_queries: queries,
    })
}

/// Exact dyadic segment interpolation, verified independently of f64
/// rounding. Try all edges and a finite set of fractions; failure means the
/// cell is retained as unresolved, never silently discarded.
fn exact_split(cell: [Point3<f64>; 3], numeric: f64) -> Option<[[Point3<f64>; 3]; 2]> {
    let mut edges = [0_usize, 1, 2];
    edges.sort_by(|a, b| {
        let length = |i: usize| (cell[(i + 1) % 3] - cell[i]).norm_squared();
        length(*b).total_cmp(&length(*a))
    });
    for edge in edges {
        let (a, b, c) = (cell[edge], cell[(edge + 1) % 3], cell[(edge + 2) % 3]);
        if (b - a).norm_squared() <= numeric * numeric {
            continue;
        }
        let mut fractions = vec![0.5];
        for exponent in 2..=16 {
            let t = 2_f64.powi(-exponent);
            fractions.extend([t, 1. - t]);
        }
        for t in fractions {
            let m = Point3::from(a.coords * (1. - t) + b.coords * t);
            if m == a || m == b || !m.coords.iter().all(|v| v.is_finite()) {
                continue;
            }
            let rt = BigRational::from_float(t)?;
            let rs = BigRational::from_float(1. - t)?;
            let exact = (0..3).all(|axis| {
                let ra = BigRational::from_float(a[axis]).unwrap();
                let rb = BigRational::from_float(b[axis]).unwrap();
                let rm = BigRational::from_float(m[axis]).unwrap();
                rm == ra * &rs + rb * &rt
            });
            if exact {
                return Some([[a, m, c], [m, b, c]]);
            }
        }
    }
    None
}

/// Result of first proving a source face belongs to the upper mesh envelope,
/// then checking the whole face. This still requires the caller to establish
/// the solid-column stock condition and provide every actual tool motion.
#[derive(Debug, Clone)]
pub enum MeshPatchCoverage {
    Checked(CoverageCheck),
    UpperSurfaceAmbiguous { competing_triangle: usize },
    Hidden { covering_triangle: usize },
    HiddenByUnion { covering_triangles: Vec<usize> },
    Vertical,
}

/// Check a previously proven upper piece produced by the partitioner.
/// All solid-column and complete-motion requirements still apply.
pub fn certify_upper_piece_coverage(
    patch: &super::upper_patch::UpperPatch,
    field: &dyn DepthField,
    moves: &[ResidualSweep],
    settings: CoverageSettings,
) -> Result<CoverageCheck> {
    certify_triangle_coverage(patch.triangle().vertices, field, moves, settings)
}

pub fn certify_mesh_patch_coverage(
    surface: &super::SurfaceEnvelope,
    triangle_index: usize,
    field: &dyn DepthField,
    moves: &[ResidualSweep],
    settings: CoverageSettings,
) -> Result<MeshPatchCoverage> {
    use super::upper_patch::{certify_upper_patch, UpperPatchCheck};
    match certify_upper_patch(surface, triangle_index)? {
        UpperPatchCheck::Upper(patch) => Ok(MeshPatchCoverage::Checked(certify_triangle_coverage(
            patch.triangle().vertices,
            field,
            moves,
            settings,
        )?)),
        UpperPatchCheck::Ambiguous { competing_triangle } => {
            Ok(MeshPatchCoverage::UpperSurfaceAmbiguous { competing_triangle })
        }
        UpperPatchCheck::Hidden { covering_triangle } => {
            Ok(MeshPatchCoverage::Hidden { covering_triangle })
        }
        UpperPatchCheck::HiddenByUnion { covering_triangles } => {
            Ok(MeshPatchCoverage::HiddenByUnion { covering_triangles })
        }
        UpperPatchCheck::Vertical => Ok(MeshPatchCoverage::Vertical),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{surface::contact::BottomProfile, Tool};
    struct Constant(f64);
    impl DepthField for Constant {
        fn depth(&self, _: [f64; 2]) -> f64 {
            self.0
        }
        fn bounds(&self, _: [f64; 2], _: [f64; 2]) -> (f64, f64) {
            (self.0, self.0)
        }
    }
    fn patch() -> [Point3<f64>; 3] {
        [
            Point3::new(-1., -1., 0.),
            Point3::new(1., -1., 0.),
            Point3::new(0., 1., 0.),
        ]
    }
    fn settings() -> CoverageSettings {
        CoverageSettings {
            allowed_residual_mm: 0.1,
            max_cells: 50_000,
            max_pose_queries: 2_000_000,
            max_witness_cells: 5000,
        }
    }
    fn flat(x: f64, diameter: f64, flute: f64) -> ResidualSweep {
        ResidualSweep {
            start: Point3::new(x, -2., -1.),
            end: Point3::new(x, 2., -1.),
            profile: BottomProfile::from_tool(&Tool::flat_end(1, "flat", diameter, flute)).unwrap(),
        }
    }
    #[test]
    fn certifies_entire_patch_with_overlapping_sweeps() {
        let paths = [flat(-1., 2., 4.), flat(0., 2., 4.), flat(1., 2., 4.)];
        match certify_triangle_coverage(patch(), &Constant(1.), &paths, settings()).unwrap() {
            CoverageCheck::Covered {
                residual_upper_mm,
                examined_cells,
                ..
            } => {
                assert!(residual_upper_mm <= 0.1);
                assert!(examined_cells > 1);
            }
            other => panic!("Expected certified coverage: {other:?}"),
        }
    }
    #[test]
    fn detects_stock_between_separated_paths() {
        let paths = [flat(-0.8, 0.4, 4.), flat(0.8, 0.4, 4.)];
        match certify_triangle_coverage(patch(), &Constant(1.), &paths, settings()).unwrap() {
            CoverageCheck::Residual {
                xy,
                residual_lower_mm,
                ..
            } => {
                assert!(xy[0].abs() < 0.2);
                assert!(residual_lower_mm > 0.9);
            }
            other => panic!("Expected remaining material: {other:?}"),
        }
    }
    #[test]
    fn uncut_stock_is_covered_only_when_depth_is_within_tolerance() {
        assert!(matches!(
            certify_triangle_coverage(patch(), &Constant(0.05), &[], settings()).unwrap(),
            CoverageCheck::Covered { .. }
        ));
        assert!(matches!(
            certify_triangle_coverage(patch(), &Constant(1.), &[], settings()).unwrap(),
            CoverageCheck::Residual { .. }
        ));
    }
    #[test]
    fn untouched_sloped_stock_uses_local_depth_not_total_height_range() {
        let sloped = [
            Point3::new(0., 0., 0.),
            Point3::new(10., 0., 10.),
            Point3::new(0., 10., 20.),
        ];
        let budget = CoverageSettings {
            max_cells: 1,
            ..settings()
        };
        assert!(
            matches!(certify_triangle_coverage(sloped, &Constant(0.05), &[], budget).unwrap(),
            CoverageCheck::Covered { examined_cells: 1, residual_upper_mm, .. } if residual_upper_mm < 0.1)
        );
        assert!(
            matches!(certify_triangle_coverage(sloped, &Constant(0.2), &[], budget).unwrap(),
            CoverageCheck::Residual { residual_lower_mm, .. } if residual_lower_mm > 0.1)
        );
    }
    #[test]
    fn certifies_sharp_v_profile_against_a_variable_depth_field() {
        use crate::geometry2d::{Affine2, Path2, Region2};
        use crate::surface::contact::VCarveDepthField;
        use crate::ToolShape;
        let ring = Path2::rectangle(-1., -10., 2., 20.)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.001).unwrap();
        let field = VCarveDepthField::new(&region, 90., None).unwrap();
        let mut tool = Tool::flat_end(1, "V90", 6., 5.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 5.,
        };
        let sweep = ResidualSweep {
            start: Point3::new(0., -2., -1.),
            end: Point3::new(0., 2., -1.),
            profile: BottomProfile::from_tool(&tool).unwrap(),
        };
        match certify_triangle_coverage(patch(), &field, &[sweep], settings()).unwrap() {
            CoverageCheck::Covered {
                residual_upper_mm,
                examined_cells,
                ..
            } => {
                assert!(residual_upper_mm <= 0.1);
                assert!(examined_cells > 1);
            }
            other => panic!("V profile failed to cover its target: {other:?}"),
        }
    }
    #[test]
    fn compensated_v_pose_on_sloped_surface_does_not_falsely_pass_coverage() {
        use crate::geometry2d::{Affine2, Path2, Region2};
        use crate::surface::contact::VCarveDepthField;
        use crate::ToolShape;
        let ring = Path2::rectangle(0., -50., 10., 100.)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.001).unwrap();
        let field = VCarveDepthField::new(&region, 90., None).unwrap();
        let mut tool = Tool::flat_end(1, "V90", 40., 30.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 40.,
            taper_angle: 90.,
            flute_length: 30.,
        };
        let sweep = ResidualSweep {
            start: Point3::new(5., -20., 8.003),
            end: Point3::new(5., 20., 8.003),
            profile: BottomProfile::from_tool(&tool).unwrap(),
        };
        let sloped = [
            Point3::new(0., -10., 10.),
            Point3::new(10., -10., 13.),
            Point3::new(5., 10., 11.5),
        ];
        match certify_triangle_coverage(sloped, &field, &[sweep], settings()).unwrap() {
            CoverageCheck::Residual {
                xy,
                residual_lower_mm,
                ..
            } => {
                assert!((xy[0] - 5.).abs() < 1e-10);
                assert!(residual_lower_mm > 1.49);
            }
            other => panic!("Expected remaining stock at centre: {other:?}"),
        }
    }
    #[test]
    fn checks_proven_subpieces_of_a_partially_overlapped_mesh_face() {
        use crate::surface::upper_patch::{partition_upper_patch, UpperPartitionSettings};
        use crate::WorkpieceModel;
        use parry3d::shape::TriMesh;
        let vertices = vec![
            Point3::new(0., 0., 0.),
            Point3::new(4., 0., 0.),
            Point3::new(0., 4., 0.),
            Point3::new(0., 0., -2.),
            Point3::new(4., 0., 2.),
            Point3::new(0., 4., -2.),
        ];
        let model = WorkpieceModel::with_uniform_stock(
            TriMesh::new(vertices, vec![[0, 1, 2], [3, 4, 5]]),
            0.,
        );
        let surface = crate::surface::SurfaceEnvelope::from_model(&model).unwrap();
        let partition = partition_upper_patch(
            &surface,
            0,
            UpperPartitionSettings {
                max_cells: 1000,
                max_depth: 8,
            },
        )
        .unwrap();
        assert!(
            !partition.upper.is_empty()
                && !partition.hidden.is_empty()
                && partition.unresolved.is_empty()
        );
        for patch in &partition.upper {
            assert!(matches!(
                certify_upper_piece_coverage(patch, &Constant(0.), &[], settings()).unwrap(),
                CoverageCheck::Covered { .. }
            ));
        }
    }
    #[test]
    fn verifies_real_mesh_top_before_certifying_its_cut() {
        let model = crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        let surface = crate::surface::SurfaceEnvelope::from_model(&model).unwrap();
        let tool = Tool::flat_end(1, "wide", 30., 5.);
        let point = Point3::new(5., 10., 4.);
        let path = [ResidualSweep {
            start: point,
            end: point,
            profile: BottomProfile::from_tool(&tool).unwrap(),
        }];
        let (mut checked, mut excluded) = (0, 0);
        for i in 0..surface.triangle_count() {
            let triangle = surface.triangle(i).unwrap();
            if triangle.vertices.iter().all(|p| p.z == 5.) {
                assert!(matches!(
                    certify_mesh_patch_coverage(&surface, i, &Constant(1.), &path, settings())
                        .unwrap(),
                    MeshPatchCoverage::Checked(CoverageCheck::Covered { .. })
                ));
                checked += 1;
            } else if triangle.vertices.iter().all(|p| p.z == 0.) {
                assert!(matches!(
                    certify_mesh_patch_coverage(&surface, i, &Constant(1.), &path, settings())
                        .unwrap(),
                    MeshPatchCoverage::UpperSurfaceAmbiguous { .. }
                        | MeshPatchCoverage::Hidden { .. }
                        | MeshPatchCoverage::HiddenByUnion { .. }
                ));
                excluded += 1;
            }
        }
        assert_eq!((checked, excluded), (2, 2));
    }
    #[test]
    fn a_continuous_sweep_covers_a_long_patch_without_one_pose_covering_it() {
        let triangle = [
            Point3::new(0., -0.1, 0.),
            Point3::new(10., -0.1, 0.),
            Point3::new(5., 0.1, 0.),
        ];
        let tool = Tool::flat_end(1, "flat", 1., 5.);
        let movement = ResidualSweep {
            start: Point3::new(0., 0., -1.),
            end: Point3::new(10., 0., -1.),
            profile: BottomProfile::from_tool(&tool).unwrap(),
        };
        let mut limits = settings();
        limits.max_cells = 1;
        assert!(matches!(
            certify_triangle_coverage(triangle, &Constant(1.), &[movement], limits).unwrap(),
            CoverageCheck::Covered {
                examined_cells: 1,
                ..
            }
        ));
    }
    #[test]
    fn swept_coverage_handles_sloped_stock_and_changing_tool_height() {
        use crate::ToolShape;
        let triangle = [
            Point3::new(0., -0.01, 0.),
            Point3::new(10., -0.01, 0.05),
            Point3::new(5., 0.01, 0.025),
        ];
        let mut tool = Tool::flat_end(1, "V90", 1., 5.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 1.,
            taper_angle: 90.,
            flute_length: 5.,
        };
        let movement = ResidualSweep {
            start: Point3::new(0., 0., -1.),
            end: Point3::new(10., 0., -0.95),
            profile: BottomProfile::from_tool(&tool).unwrap(),
        };
        let mut limits = settings();
        limits.max_cells = 1;
        let upper = match certify_triangle_coverage(triangle, &Constant(1.), &[movement], limits)
            .unwrap()
        {
            CoverageCheck::Covered {
                residual_upper_mm,
                examined_cells,
                ..
            } => {
                assert_eq!(examined_cells, 1);
                residual_upper_mm
            }
            other => panic!("Expected continuous coverage: {other:?}"),
        };
        for i in 0..=20 {
            for j in 0..=(20 - i) {
                let a = i as f64 / 20.;
                let b = j as f64 / 20.;
                let c = 1. - a - b;
                let point = triangle[0] * a + triangle[1].coords * b + triangle[2].coords * c;
                let time = point.x / 10.;
                let tip = movement.start + (movement.end - movement.start) * time;
                let actual = tip.z + point.y.abs() - (point.z - 1.);
                assert!(
                    actual <= upper + 1e-10,
                    "sample {point:?}, actual {actual}, upper {upper}"
                );
            }
        }
        let short = Tool::flat_end(2, "too short", 1., 0.1);
        let short_move = ResidualSweep {
            profile: BottomProfile::from_tool(&short).unwrap(),
            ..movement
        };
        assert!(matches!(
            certify_triangle_coverage(triangle, &Constant(1.), &[short_move], limits).unwrap(),
            CoverageCheck::Inconclusive { .. }
        ));
    }
    #[test]
    fn swept_vertex_bound_matches_sampled_profiles_and_rejects_short_flutes() {
        use crate::ToolShape;
        let triangle = [
            Point3::new(0., -0.01, 0.),
            Point3::new(10., -0.01, 0.),
            Point3::new(5., 0.01, 0.),
        ];
        let shapes = [
            ToolShape::FlatEnd {
                diameter: 1.,
                flute_length: 5.,
            },
            ToolShape::ChamferMill {
                tip_diameter: 0.,
                diameter: 1.,
                taper_angle: 90.,
                flute_length: 5.,
            },
            ToolShape::BallEnd {
                diameter: 1.,
                flute_length: 5.,
            },
            ToolShape::BullNose {
                diameter: 1.,
                corner_radius: 0.2,
                flute_length: 5.,
            },
        ];
        let mut limits = settings();
        limits.max_cells = 1;
        for (index, shape) in shapes.into_iter().enumerate() {
            let mut tool = Tool::flat_end(1, "sample", 1., 5.);
            tool.shape = shape;
            let movement = ResidualSweep {
                start: Point3::new(0., 0., -1.),
                end: Point3::new(10., 0., -1.),
                profile: BottomProfile::from_tool(&tool).unwrap(),
            };
            assert!(matches!(
                certify_triangle_coverage(triangle, &Constant(1.), &[movement], limits).unwrap(),
                CoverageCheck::Covered { .. }
            ));
            for i in 0..=20 {
                for j in 0..=(20 - i) {
                    let a = i as f64 / 20.;
                    let b = j as f64 / 20.;
                    let c = 1. - a - b;
                    let point = triangle[0] * a + triangle[1].coords * b + triangle[2].coords * c;
                    let r = point.y.abs();
                    let bottom = match index {
                        0 => 0.,
                        1 => r,
                        2 => 0.5 - (0.25 - r * r).sqrt(),
                        3 => {
                            let d = (r - 0.3).max(0.);
                            0.2 - (0.04 - d * d).sqrt()
                        }
                        _ => unreachable!(),
                    };
                    assert!(bottom <= limits.allowed_residual_mm);
                }
            }
        }
        let short = Tool::flat_end(2, "short", 1., 0.1);
        let movement = ResidualSweep {
            start: Point3::new(0., 0., -1.),
            end: Point3::new(10., 0., -1.),
            profile: BottomProfile::from_tool(&short).unwrap(),
        };
        assert!(matches!(
            certify_triangle_coverage(triangle, &Constant(1.), &[movement], limits).unwrap(),
            CoverageCheck::Inconclusive { .. }
        ));
    }
    #[test]
    fn far_and_high_sweeps_do_not_consume_the_pose_budget() {
        let mut limits = settings();
        limits.max_cells = 1;
        limits.max_pose_queries = 1;
        let mut far = flat(100., 2., 4.);
        let high = ResidualSweep {
            start: Point3::new(0., 0., 10.),
            end: Point3::new(0., 0., 20.),
            profile: far.profile,
        };
        far.start.y = 0.;
        far.end.y = 0.;
        let wide = ResidualSweep {
            start: Point3::new(0., 0., -1.),
            end: Point3::new(0., 0., -1.),
            profile: BottomProfile::from_tool(&Tool::flat_end(1, "wide", 20., 5.)).unwrap(),
        };
        assert!(matches!(
            certify_triangle_coverage(patch(), &Constant(1.), &[far, high, wide], limits).unwrap(),
            CoverageCheck::Covered {
                pose_queries: 1,
                ..
            }
        ));
    }
    #[test]
    fn cancellation_during_coverage_never_returns_a_certificate() {
        use crate::toolpath::cancellation::with_cancel_flag;
        use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
        struct StopOnBounds(Arc<AtomicBool>);
        impl DepthField for StopOnBounds {
            fn depth(&self, _: [f64; 2]) -> f64 { 0. }
            fn bounds(&self, _: [f64; 2], _: [f64; 2]) -> (f64, f64) {
                self.0.store(true, Ordering::Relaxed);
                (0., 0.)
            }
        }
        let flag = Arc::new(AtomicBool::new(false));
        let field = StopOnBounds(flag.clone());
        let check = || certify_triangle_coverage(patch(), &field, &[], settings());
        let error = with_cancel_flag(flag.clone(), check).unwrap_err();
        assert!(flag.load(Ordering::Relaxed));
        assert!(error.to_string().contains("cancelled"));
        assert!(matches!(check().unwrap(), CoverageCheck::Covered { .. }));
    }

    #[test]
    fn off_centre_design_requires_an_interior_witness_and_a_complete_trace() {
        use crate::geometry2d::{Affine2, Path2, Region2};
        use crate::surface::contact::VCarveDepthField;
        let ring = Path2::rectangle(0., 0., 2., 2.)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.01).unwrap();
        let field = VCarveDepthField::new(&region, 90., Some(1.)).unwrap();
        let cell = [
            Point3::new(0.5, 22., 1.),
            Point3::new(-1., -8., -2.),
            Point3::new(0.5, -8., 1.),
        ];
        let mut limits = settings();
        limits.max_cells = 1;
        let paths = [flat(10., 1., 5.), flat(11., 1., 5.)];
        for triangle in [cell, [cell[1], cell[0], cell[2]]] {
            let result = certify_triangle_coverage(triangle, &field, &paths, limits).unwrap();
            assert!(
                matches!(result, CoverageCheck::Residual { xy, residual_lower_mm, .. }
                if xy == [0.25, 1.] && residual_lower_mm > 0.24)
            );
        }
        limits.max_witness_cells = 1;
        assert!(matches!(
            certify_triangle_coverage(cell, &field, &paths, limits).unwrap(),
            CoverageCheck::Inconclusive {
                reason: CoverageLimit::CellBudget,
                ..
            }
        ));
        // The bounding boxes intersect, but the triangle misses the design.
        // No probe outside the triangle may produce a rejection.
        let outside = [
            Point3::new(-1., 0.5, 0.),
            Point3::new(0.5, -1., 0.),
            Point3::new(-1., -1., 0.),
        ];
        assert!(matches!(
            certify_triangle_coverage(outside, &field, &[], limits).unwrap(),
            CoverageCheck::Inconclusive { .. }
        ));
    }

    #[test]
    fn exact_split_preserves_rational_area_even_with_tiny_coordinates() {
        let cell = [
            Point3::new(0., 0., 0.),
            Point3::new(1., 1e-20, 0.),
            Point3::new(0., 1., 0.),
        ];
        let children = exact_split(cell, 1e-15).expect("representable exact split");
        let twice_area = |t: [Point3<f64>; 3]| {
            let x = |v: f64| BigRational::from_float(v).unwrap();
            (x(t[1].x) - x(t[0].x)) * (x(t[2].y) - x(t[0].y))
                - (x(t[1].y) - x(t[0].y)) * (x(t[2].x) - x(t[0].x))
        };
        assert_eq!(
            twice_area(children[0]) + twice_area(children[1]),
            twice_area(cell)
        );
    }
    #[test]
    fn already_covered_stock_does_not_consume_pose_budget() {
        let mut limits = settings();
        limits.max_pose_queries = 1;
        let paths = [flat(-1., 2., 4.), flat(0., 2., 4.), flat(1., 2., 4.)];
        assert!(matches!(
            certify_triangle_coverage(patch(), &Constant(0.05), &paths, limits).unwrap(),
            CoverageCheck::Covered {
                pose_queries: 0,
                ..
            }
        ));
    }
    #[test]
    fn short_flute_and_budget_exhaustion_do_not_become_false_coverage() {
        let mut limited = settings();
        limited.max_cells = 2;
        let paths = [flat(-1., 2., 0.1), flat(0., 2., 0.1), flat(1., 2., 0.1)];
        assert!(matches!(
            certify_triangle_coverage(patch(), &Constant(1.), &paths, limited).unwrap(),
            CoverageCheck::Inconclusive { .. }
        ));
        limited.max_pose_queries = 1;
        assert!(matches!(
            certify_triangle_coverage(patch(), &Constant(1.), &paths, limited).unwrap(),
            CoverageCheck::Inconclusive { .. }
        ));
    }
}
