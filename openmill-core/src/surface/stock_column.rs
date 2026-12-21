//! Conservative solid-column certification for an imported closed mesh.
//!
//! Exact rational clipping checks whether any mesh face crosses the *interior*
//! of the triangular prism below a proven upper patch. One strictly interior
//! material probe then classifies that connected prism. Bounds use the maximum
//! depth across the patch, so a failure can be conservative for varying depth.
use super::{
    contact::DepthField,
    coverage::{certify_upper_piece_coverage, CoverageCheck, CoverageSettings},
    residual_witness::ResidualSweep,
    upper_patch::UpperPatch,
    SurfaceEnvelope,
};
use crate::{model::StockShape, stock_grid::ValidatedSolid, WorkpieceModel};
use anyhow::{ensure, Result};
use nalgebra::Point3;
use num_rational::BigRational;
use num_traits::{Signed, Zero};

type R = BigRational;
#[derive(Clone, PartialEq, Eq)]
struct P3 {
    x: R,
    y: R,
    z: R,
}
#[derive(Clone)]
struct Plane {
    x: R,
    y: R,
    z: R,
    c: R,
}
impl Plane {
    fn at(&self, p: &P3) -> R {
        &self.x * &p.x + &self.y * &p.y + &self.z * &p.z + &self.c
    }
}
fn r(x: f64) -> R {
    R::from_float(x).expect("validated finite coordinate")
}
fn p(v: Point3<f64>) -> P3 {
    P3 {
        x: r(v.x),
        y: r(v.y),
        z: r(v.z),
    }
}
fn cross(a: &P3, b: &P3, c: &P3) -> (R, R, R) {
    let (ux, uy, uz) = (&b.x - &a.x, &b.y - &a.y, &b.z - &a.z);
    let (vx, vy, vz) = (&c.x - &a.x, &c.y - &a.y, &c.z - &a.z);
    (
        &uy * &vz - &uz * &vy,
        &uz * &vx - &ux * &vz,
        &ux * &vy - &uy * &vx,
    )
}
fn make_planes(tri: [Point3<f64>; 3], depth: f64) -> Option<[Plane; 5]> {
    let q = tri.map(p);
    let (mut nx, mut ny, mut nz) = cross(&q[0], &q[1], &q[2]);
    if nz.is_zero() {
        return None;
    }
    if nz.is_negative() {
        nx = -nx;
        ny = -ny;
        nz = -nz;
    }
    let orient = if super::upper_patch::exact_winding_for_column(&tri) > 0 {
        1
    } else {
        -1
    };
    let edges: Vec<_> = (0..3)
        .map(|i| {
            let a = &q[i];
            let b = &q[(i + 1) % 3];
            let (mut dx, mut dy) = (&b.x - &a.x, &b.y - &a.y);
            if orient < 0 {
                dx = -dx;
                dy = -dy;
            }
            Plane {
                x: -&dy,
                y: dx.clone(),
                z: R::zero(),
                c: &dy * &a.x - &dx * &a.y,
            }
        })
        .collect();
    let d = &nx * &q[0].x + &ny * &q[0].y + &nz * &q[0].z;
    let top = Plane {
        x: -&nx,
        y: -&ny,
        z: -&nz,
        c: d.clone(),
    };
    let bottom = Plane {
        x: nx,
        y: ny,
        z: nz.clone(),
        c: -d + &nz * r(depth),
    };
    Some([
        edges[0].clone(),
        edges[1].clone(),
        edges[2].clone(),
        top,
        bottom,
    ])
}
fn clip(poly: &[P3], plane: &Plane, work: &mut usize, max_work: usize) -> Option<Vec<P3>> {
    *work = work.checked_add(poly.len())?;
    if *work > max_work || poly.len() > 32 {
        return None;
    }
    if poly.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut a = poly.last().unwrap();
    let mut fa = plane.at(a);
    for b in poly {
        let fb = plane.at(b);
        let ina = !fa.is_negative();
        let inb = !fb.is_negative();
        if ina != inb {
            let t = &fa / (&fa - &fb);
            out.push(P3 {
                x: &a.x + (&b.x - &a.x) * &t,
                y: &a.y + (&b.y - &a.y) * &t,
                z: &a.z + (&b.z - &a.z) * &t,
            });
        }
        if inb {
            out.push(b.clone());
        }
        a = b;
        fa = fb;
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    if out.len() > 32 {
        None
    } else {
        Some(out)
    }
}
/// All inequalities must be satisfiable strictly at the same point. After
/// closed clipping, if each inequality is positive at some vertex, the mean
/// of those witnesses satisfies all strictly by convexity.
fn crosses_interior(
    vertices: [Point3<f64>; 3],
    planes: &[Plane; 5],
    work: &mut usize,
    max_work: usize,
) -> Option<bool> {
    let mut poly = vertices.map(p).to_vec();
    for plane in planes {
        poly = clip(&poly, plane, work, max_work)?;
        if poly.is_empty() {
            return Some(false);
        }
    }
    Some(
        planes
            .iter()
            .all(|plane| poly.iter().any(|v| plane.at(v).is_positive())),
    )
}

#[derive(Debug, Clone, Copy)]
pub struct StockColumnSettings {
    pub max_triangles: usize,
    pub max_clip_vertices: usize,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StockColumnCheck {
    Solid {
        depth_bound_mm: f64,
        triangles_examined: usize,
    },
    BoundaryCrosses {
        triangle_index: usize,
    },
    EmptyAtProbe,
    Inconclusive,
}
/// Immutable snapshot: upper-patch tokens are valid only for this envelope.
pub struct StockColumnAuditor {
    surface: SurfaceEnvelope,
    solid: ValidatedSolid,
}
impl StockColumnAuditor {
    pub fn new(model: &WorkpieceModel) -> Result<Self> {
        ensure!(
            matches!(model.stock, StockShape::ImportedModel),
            "Column proof requires the imported closed model as initial stock"
        );
        Ok(Self {
            surface: SurfaceEnvelope::from_model(model)?,
            solid: ValidatedSolid::from_mesh(&model.mesh)?,
        })
    }
    pub fn surface(&self) -> &SurfaceEnvelope {
        &self.surface
    }
    /// Top of this immutable imported-stock snapshot, in workpiece coordinates.
    pub fn stock_top(&self) -> f64 {
        self.solid.bounds().1[2]
    }
    pub fn certify(
        &self,
        patch: &UpperPatch,
        field: &dyn DepthField,
        settings: StockColumnSettings,
    ) -> Result<StockColumnCheck> {
        ensure!(
            patch.belongs_to(&self.surface),
            "Upper patch belongs to a different model snapshot"
        );
        ensure!(
            settings.max_triangles > 0 && settings.max_clip_vertices > 0,
            "Invalid stock-column work budget"
        );
        let tri = patch.triangle().vertices;
        let low = [
            tri.iter().map(|v| v.x).fold(f64::INFINITY, f64::min),
            tri.iter().map(|v| v.y).fold(f64::INFINITY, f64::min),
        ];
        let high = [
            tri.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max),
            tri.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max),
        ];
        let (dlo, dhi) = field.bounds(low, high);
        ensure!(
            dlo.is_finite() && dhi.is_finite() && dlo >= 0. && dhi >= dlo,
            "Invalid depth bounds for stock column"
        );
        if dhi == 0. {
            return Ok(StockColumnCheck::Solid {
                depth_bound_mm: 0.,
                triangles_examined: 0,
            });
        }
        let planes = make_planes(tri, dhi)
            .ok_or_else(|| anyhow::anyhow!("Upper patch has no height footprint"))?;
        let candidates = self.surface.triangles_in_box(low, high)?;
        if candidates.len() > settings.max_triangles {
            return Ok(StockColumnCheck::Inconclusive);
        }
        let mut work = 0;
        let mut examined = 0;
        for candidate in candidates {
            examined += 1;
            match crosses_interior(
                candidate.vertices,
                &planes,
                &mut work,
                settings.max_clip_vertices,
            ) {
                Some(true) => {
                    return Ok(StockColumnCheck::BoundaryCrosses {
                        triangle_index: candidate.triangle_index,
                    })
                }
                Some(false) => {}
                None => return Ok(StockColumnCheck::Inconclusive),
            }
        }
        // A dyadic interior XY combination reduces rounding; exact plane
        // inequalities validate that the resulting f64 probe is strictly
        // inside before the robust solid membership query is used.
        let mut probe = None;
        for centre in 0..3 {
            let a = tri[centre];
            let b = tri[(centre + 1) % 3];
            let c = tri[(centre + 2) % 3];
            let q = a.coords * 0.5 + b.coords * 0.25 + c.coords * 0.25;
            for fraction in [0.5, 0.25, 0.75] {
                let point = Point3::new(q.x, q.y, q.z - dhi * fraction);
                if point.coords.iter().all(|v| v.is_finite() && v.abs() <= 1e8)
                    && planes.iter().all(|plane| plane.at(&p(point)).is_positive())
                {
                    probe = Some(point);
                    break;
                }
            }
            if probe.is_some() {
                break;
            }
        }
        let Some(probe) = probe else {
            return Ok(StockColumnCheck::Inconclusive);
        };
        if !self.solid.contains([probe.x, probe.y, probe.z])? {
            return Ok(StockColumnCheck::EmptyAtProbe);
        }
        Ok(StockColumnCheck::Solid {
            depth_bound_mm: dhi,
            triangles_examined: examined,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SolidPatchCoverage {
    Checked(CoverageCheck),
    Stock(StockColumnCheck),
}

/// Aggregate result for the explicitly supplied patches only. It does not
/// establish that these patches cover the intended design region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SolidPatchSetCoverage {
    Covered {
        patches: usize,
        residual_upper_mm: f64,
    },
    NotCovered {
        patch_index: usize,
        result: SolidPatchCoverage,
    },
}

/// Result for the full filled vector region, subject to the documented
/// over-coverage and physical-motion assumptions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SolidRegionCoverage {
    FootprintNotProven { ring_index: usize, fan_index: usize },
    PatchSet(SolidPatchSetCoverage),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefinementStop {
    Residual,
    WorkLimit,
    DepthLimit,
    NumericalSplit,
}

/// A result over the supplied patches, not by itself a proof that the patches
/// cover the intended region. Every successful split retains both children.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RefinedPatchCoverage {
    Covered {
        examined_patches: usize,
        residual_upper_mm: f64,
    },
    NotProven {
        patch_index: usize,
        depth: u32,
        examined_patches: usize,
        reason: RefinementStop,
        result: Option<SolidPatchCoverage>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RefinedRegionCoverage {
    FootprintNotProven { ring_index: usize, fan_index: usize },
    Patches(RefinedPatchCoverage),
}

#[derive(Debug, Clone, Copy)]
pub struct PatchRefinementSettings {
    pub max_checks: usize,
    pub max_depth: u32,
}
impl StockColumnAuditor {
    /// Composes upper-surface identity, continuous stock column, and cutter
    /// coverage. All actual tool movements are still a caller responsibility.
    pub fn certify_coverage(
        &self,
        patch: &UpperPatch,
        field: &dyn DepthField,
        moves: &[ResidualSweep],
        stock: StockColumnSettings,
        coverage: CoverageSettings,
    ) -> Result<SolidPatchCoverage> {
        let column = self.certify(patch, field, stock)?;
        match column {
            StockColumnCheck::Solid { .. } => Ok(SolidPatchCoverage::Checked(
                certify_upper_piece_coverage(patch, field, moves, coverage)?,
            )),
            other => Ok(SolidPatchCoverage::Stock(other)),
        }
    }

    /// Check each supplied patch against the same stock snapshot, depth field
    /// and complete physical motion trace. Budgets apply separately per patch;
    /// `max_patches` bounds total work. A residual, inconclusive result or
    /// unproven stock stops the check without certifying later patches.
    /// The caller must prove the patch set covers the entire intended region,
    /// and separately check gouges, assembly, fixtures, tool changes and NC.
    pub fn certify_patch_set_coverage(
        &self,
        patches: &[UpperPatch],
        field: &dyn DepthField,
        moves: &[ResidualSweep],
        stock: StockColumnSettings,
        coverage: CoverageSettings,
        max_patches: usize,
    ) -> Result<SolidPatchSetCoverage> {
        ensure!(
            !patches.is_empty() && max_patches > 0 && patches.len() <= max_patches,
            "Invalid patch-set work budget or empty patch set"
        );
        ensure!(
            patches.iter().all(|p| p.belongs_to(&self.surface)),
            "Upper patch belongs to a different model snapshot"
        );
        let mut upper = 0_f64;
        for (patch_index, patch) in patches.iter().enumerate() {
            let result = self.certify_coverage(patch, field, moves, stock, coverage)?;
            match result {
                SolidPatchCoverage::Checked(CoverageCheck::Covered {
                    residual_upper_mm, ..
                }) => {
                    upper = upper.max(residual_upper_mm);
                }
                other => {
                    return Ok(SolidPatchSetCoverage::NotCovered {
                        patch_index,
                        result: other,
                    })
                }
            }
        }
        Ok(SolidPatchSetCoverage::Covered {
            patches: patches.len(),
            residual_upper_mm: upper,
        })
    }

    /// Prove that the given upper patches cover the full vector region in XY,
    /// then verify the stock and cuts on every patch. Each contour is enclosed
    /// by the union of a fan of exact triangles, including concave contours;
    /// holes are deliberately included in that enclosure. This can reject a
    /// feasible region, but cannot omit material in the intended region.
    /// Exact dyadic/rational clipping never bridges gaps. Geometry limits or
    /// uncovered fan pieces report FootprintNotProven, not successful coverage.
    /// Caller must supply the actual target depth field for this region and all
    /// actual motions. This proves neither cutter gouges, assembly/fixtures,
    /// actual NC, normal depths nor motion omitted by the caller.
    #[allow(clippy::too_many_arguments)]
    pub fn certify_region_coverage(
        &self,
        region: &crate::geometry2d::Region2,
        patches: &[UpperPatch],
        field: &dyn DepthField,
        moves: &[ResidualSweep],
        stock: StockColumnSettings,
        coverage: CoverageSettings,
        max_patches: usize,
        max_fan_triangles: usize,
    ) -> Result<SolidRegionCoverage> {
        if let Some((ring_index, fan_index)) =
            self.certify_region_footprint(region, patches, max_patches, max_fan_triangles)?
        {
            return Ok(SolidRegionCoverage::FootprintNotProven {
                ring_index,
                fan_index,
            });
        }
        Ok(SolidRegionCoverage::PatchSet(
            self.certify_patch_set_coverage(patches, field, moves, stock, coverage, max_patches)?,
        ))
    }

    fn certify_region_footprint(
        &self,
        region: &crate::geometry2d::Region2,
        patches: &[UpperPatch],
        max_patches: usize,
        max_fan_triangles: usize,
    ) -> Result<Option<(usize, usize)>> {
        use super::{exact_union::covered_footprint, SurfaceTriangle};
        use crate::stock_grid::orient2_sign;
        ensure!(
            !patches.is_empty()
                && max_patches > 0
                && patches.len() <= max_patches
                && max_fan_triangles > 0,
            "Invalid region-coverage work budget or empty patch set"
        );
        ensure!(
            patches.iter().all(|p| p.belongs_to(&self.surface)),
            "Upper patch belongs to a different model snapshot"
        );
        // Region fields are public and may have been mutated or deserialized.
        let valid = crate::geometry2d::Region2::new(region.rings.clone(), region.tolerance_mm)?;
        ensure!(!valid.rings.is_empty(), "Empty vector region");
        ensure!(
            valid.rings == region.rings,
            "Region must be normalized before footprint certification"
        );
        let mut count = 0_usize;
        for (ring_index, ring) in valid.rings.iter().enumerate() {
            for fan_index in 1..ring.len() - 1 {
                let xy = [ring[0], ring[fan_index], ring[fan_index + 1]];
                if orient2_sign(xy[0], xy[1], xy[2]) == 0 {
                    continue;
                }
                count = count
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("Region work count overflow"))?;
                ensure!(
                    count <= max_fan_triangles,
                    "Region fan-triangle budget exceeded"
                );
                let source = SurfaceTriangle {
                    vertices: xy.map(|p| Point3::new(p[0], p[1], 0.)),
                    triangle_index: 0,
                };
                let low = [
                    xy.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min),
                    xy.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min),
                ];
                let high = [
                    xy.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max),
                    xy.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max),
                ];
                let covers: Vec<_> = patches
                    .iter()
                    .filter_map(|patch| {
                        let tri = patch.triangle();
                        let overlaps = (0..2).all(|axis| {
                            let min = tri
                                .vertices
                                .iter()
                                .map(|v| v[axis])
                                .fold(f64::INFINITY, f64::min);
                            let max = tri
                                .vertices
                                .iter()
                                .map(|v| v[axis])
                                .fold(f64::NEG_INFINITY, f64::max);
                            max >= low[axis] && min <= high[axis]
                        });
                        overlaps.then(|| tri.clone())
                    })
                    .collect();
                if covered_footprint(&source, &covers).is_none() {
                    return Ok(Some((ring_index, fan_index)));
                }
            }
        }
        ensure!(count > 0, "Region has no nondegenerate footprint");
        Ok(None)
    }

    /// Audit actual fixed-axis V-carve paths against their own design region.
    /// This performs the guaranteed-sweep extraction before region coverage;
    /// the path-order and tool-change assumptions of `trace_fixed_axis_paths`
    /// remain mandatory. It does not certify safety or the final NC program.
    #[allow(clippy::too_many_arguments)]
    pub fn certify_vcarve_paths(
        &self,
        field: &super::contact::VCarveDepthField<'_>,
        patches: &[UpperPatch],
        paths: &[crate::Toolpath],
        tools: &[crate::Tool],
        stock: StockColumnSettings,
        coverage: CoverageSettings,
        max_patches: usize,
        max_fan_triangles: usize,
        max_moves: usize,
    ) -> Result<SolidRegionCoverage> {
        let moves =
            super::motion_trace::trace_fixed_axis_paths(paths, tools, self.stock_top(), max_moves)?;
        self.certify_region_coverage(
            field.region,
            patches,
            field,
            &moves,
            stock,
            coverage,
            max_patches,
            max_fan_triangles,
        )
    }

    /// Certify every supplied upper patch, splitting only when stock or
    /// coverage is inconclusive. Limits apply to the whole set; individual
    /// stock and coverage limits apply to each examined subpatch. This does
    /// not establish that the set covers the vector region.
    pub fn certify_refined_patch_set(
        &self,
        patches: &[UpperPatch],
        field: &dyn DepthField,
        moves: &[ResidualSweep],
        stock: StockColumnSettings,
        coverage: CoverageSettings,
        refinement: PatchRefinementSettings,
    ) -> Result<RefinedPatchCoverage> {
        use super::upper_patch::refine_upper_patch;
        ensure!(
            !patches.is_empty() && refinement.max_checks > 0 && refinement.max_depth <= 48,
            "Invalid patch refinement work budget"
        );
        ensure!(
            patches.iter().all(|p| p.belongs_to(&self.surface)),
            "Upper patch belongs to a different model snapshot"
        );
        let mut pending: std::collections::VecDeque<_> = patches
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.clone(), 0_u32))
            .collect();
        let (mut examined, mut upper) = (0_usize, 0_f64);
        let mut first_incomplete = None;
        while let Some((patch_index, patch, depth)) = pending.pop_front() {
            crate::toolpath::cancellation::checkpoint()?;
            if examined == refinement.max_checks {
                return Ok(RefinedPatchCoverage::NotProven {
                    patch_index,
                    depth,
                    examined_patches: examined,
                    reason: RefinementStop::WorkLimit,
                    result: None,
                });
            }
            examined += 1;
            let result = self.certify_coverage(&patch, field, moves, stock, coverage)?;
            if let SolidPatchCoverage::Checked(CoverageCheck::Covered {
                residual_upper_mm, ..
            }) = result
            {
                upper = upper.max(residual_upper_mm);
                continue;
            }
            if matches!(
                result,
                SolidPatchCoverage::Checked(CoverageCheck::Residual { .. })
            ) {
                return Ok(RefinedPatchCoverage::NotProven {
                    patch_index,
                    depth,
                    examined_patches: examined,
                    reason: RefinementStop::Residual,
                    result: Some(result),
                });
            }
            if depth == refinement.max_depth {
                first_incomplete.get_or_insert((
                    patch_index,
                    depth,
                    RefinementStop::DepthLimit,
                    result,
                ));
                continue;
            }
            let Some([left, right]) = refine_upper_patch(&self.surface, &patch)? else {
                first_incomplete.get_or_insert((
                    patch_index,
                    depth,
                    RefinementStop::NumericalSplit,
                    result,
                ));
                continue;
            };
            pending.push_back((patch_index, left, depth + 1));
            pending.push_back((patch_index, right, depth + 1));
        }
        if let Some((patch_index, depth, reason, result)) = first_incomplete {
            return Ok(RefinedPatchCoverage::NotProven {
                patch_index,
                depth,
                examined_patches: examined,
                reason,
                result: Some(result),
            });
        }
        Ok(RefinedPatchCoverage::Covered {
            examined_patches: examined,
            residual_upper_mm: upper,
        })
    }

    /// Prove the original patch footprint, trace the actual V-carve paths,
    /// then retain both children for every required exact subdivision.
    /// Tool changes, gouges, holder/fixture collisions and NC remain separate.
    #[allow(clippy::too_many_arguments)]
    pub fn certify_refined_vcarve_paths(
        &self,
        field: &super::contact::VCarveDepthField<'_>,
        patches: &[UpperPatch],
        paths: &[crate::Toolpath],
        tools: &[crate::Tool],
        stock: StockColumnSettings,
        coverage: CoverageSettings,
        max_patches: usize,
        max_fan_triangles: usize,
        max_moves: usize,
        refinement: PatchRefinementSettings,
    ) -> Result<RefinedRegionCoverage> {
        ensure!(
            refinement.max_checks > 0 && refinement.max_depth <= 48,
            "Invalid patch refinement work budget"
        );
        let moves =
            super::motion_trace::trace_fixed_axis_paths(paths, tools, self.stock_top(), max_moves)?;
        if let Some((ring_index, fan_index)) =
            self.certify_region_footprint(field.region, patches, max_patches, max_fan_triangles)?
        {
            return Ok(RefinedRegionCoverage::FootprintNotProven {
                ring_index,
                fan_index,
            });
        }
        Ok(RefinedRegionCoverage::Patches(
            self.certify_refined_patch_set(patches, field, &moves, stock, coverage, refinement)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        surface::{
            contact::BottomProfile,
            upper_patch::{certify_upper_patch, UpperPatchCheck},
        },
        Tool,
    };
    use parry3d::shape::TriMesh;
    struct Constant(f64);
    impl DepthField for Constant {
        fn depth(&self, _: [f64; 2]) -> f64 {
            self.0
        }
        fn bounds(&self, _: [f64; 2], _: [f64; 2]) -> (f64, f64) {
            (self.0, self.0)
        }
    }
    fn settings() -> StockColumnSettings {
        StockColumnSettings {
            max_triangles: 1000,
            max_clip_vertices: 100_000,
        }
    }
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
    fn model(cavity: bool) -> WorkpieceModel {
        let (mut vertices, mut faces) = box_parts([0.; 3], [10.; 3]);
        if cavity {
            let (inner, inner_faces) = box_parts([4., 4., 2.], [6., 6., 8.]);
            let offset = vertices.len() as u32;
            vertices.extend(inner);
            faces.extend(inner_faces.into_iter().map(|f| f.map(|i| i + offset)));
        }
        WorkpieceModel::new(TriMesh::new(vertices, faces), StockShape::ImportedModel)
    }
    fn top(auditor: &StockColumnAuditor) -> UpperPatch {
        for i in 0..auditor.surface().triangle_count() {
            let t = auditor.surface().triangle(i).unwrap();
            if t.vertices.iter().all(|p| p.z == 10.) {
                if let UpperPatchCheck::Upper(patch) =
                    certify_upper_patch(auditor.surface(), i).unwrap()
                {
                    return patch;
                }
            }
        }
        panic!("no top face");
    }
    #[test]
    fn proves_a_complete_solid_column_but_detects_cut_below_the_bottom() {
        let auditor = StockColumnAuditor::new(&model(false)).unwrap();
        let patch = top(&auditor);
        assert!(matches!(
            auditor.certify(&patch, &Constant(2.), settings()).unwrap(),
            StockColumnCheck::Solid {
                depth_bound_mm: 2.,
                ..
            }
        ));
        assert!(matches!(
            auditor.certify(&patch, &Constant(11.), settings()).unwrap(),
            StockColumnCheck::BoundaryCrosses { .. }
        ));
        assert!(matches!(
            auditor.certify(&patch, &Constant(0.), settings()).unwrap(),
            StockColumnCheck::Solid {
                depth_bound_mm: 0.,
                ..
            }
        ));
    }
    #[test]
    fn an_internal_cavity_is_detected_without_sampling_its_position() {
        let auditor = StockColumnAuditor::new(&model(true)).unwrap();
        let patch = top(&auditor);
        assert!(matches!(
            auditor.certify(&patch, &Constant(1.), settings()).unwrap(),
            StockColumnCheck::Solid { .. }
        ));
        assert!(matches!(
            auditor.certify(&patch, &Constant(3.), settings()).unwrap(),
            StockColumnCheck::BoundaryCrosses { .. }
        ));
    }
    #[test]
    fn work_limits_and_cross_model_patch_tokens_never_certify_stock() {
        let model = model(false);
        let a = StockColumnAuditor::new(&model).unwrap();
        let b = StockColumnAuditor::new(&model).unwrap();
        let patch = top(&a);
        assert!(b.certify(&patch, &Constant(1.), settings()).is_err());
        assert!(matches!(
            a.certify(
                &patch,
                &Constant(1.),
                StockColumnSettings {
                    max_triangles: 1,
                    ..settings()
                }
            )
            .unwrap(),
            StockColumnCheck::Inconclusive
        ));
        assert!(matches!(
            a.certify(
                &patch,
                &Constant(1.),
                StockColumnSettings {
                    max_clip_vertices: 1,
                    ..settings()
                }
            )
            .unwrap(),
            StockColumnCheck::Inconclusive
        ));
        let mut wrong = model.clone();
        wrong.stock = StockShape::BoundingBox {
            margin: nalgebra::Vector3::zeros(),
        };
        assert!(StockColumnAuditor::new(&wrong).is_err());
    }
    #[test]
    fn integrates_proven_solid_stock_with_whole_patch_cut_coverage() {
        let auditor = StockColumnAuditor::new(&model(false)).unwrap();
        let patch = top(&auditor);
        let tool = Tool::flat_end(1, "wide", 30., 5.);
        let tip = Point3::new(5., 5., 9.);
        let moves = [ResidualSweep {
            start: tip,
            end: tip,
            profile: BottomProfile::from_tool(&tool).unwrap(),
        }];
        let limits = CoverageSettings {
            allowed_residual_mm: 0.1,
            max_cells: 1000,
            max_pose_queries: 100_000,
            max_witness_cells: 1000,
        };
        assert!(matches!(
            auditor
                .certify_coverage(&patch, &Constant(1.), &moves, settings(), limits)
                .unwrap(),
            SolidPatchCoverage::Checked(CoverageCheck::Covered { .. })
        ));
        assert!(matches!(
            auditor
                .certify_coverage(&patch, &Constant(1.), &[], settings(), limits)
                .unwrap(),
            SolidPatchCoverage::Checked(CoverageCheck::Residual { .. })
        ));
        assert!(matches!(
            auditor
                .certify_coverage(&patch, &Constant(11.), &moves, settings(), limits)
                .unwrap(),
            SolidPatchCoverage::Stock(StockColumnCheck::BoundaryCrosses { .. })
        ));
    }

    #[test]
    fn patch_set_requires_every_patch_and_rejects_invalid_inputs() {
        let model = model(false);
        let auditor = StockColumnAuditor::new(&model).unwrap();
        let patches: Vec<_> = (0..auditor.surface().triangle_count())
            .filter_map(|i| {
                let t = auditor.surface().triangle(i).unwrap();
                if t.vertices.iter().all(|p| p.z == 10.) {
                    if let UpperPatchCheck::Upper(p) =
                        certify_upper_patch(auditor.surface(), i).unwrap()
                    {
                        return Some(p);
                    }
                }
                None
            })
            .collect();
        assert_eq!(patches.len(), 2);
        let limits = CoverageSettings {
            allowed_residual_mm: 0.1,
            max_cells: 1000,
            max_pose_queries: 100_000,
            max_witness_cells: 1000,
        };
        let tip = Point3::new(5., 5., 9.);
        let tool = Tool::flat_end(1, "wide", 30., 5.);
        let moves = [ResidualSweep {
            start: tip,
            end: tip,
            profile: BottomProfile::from_tool(&tool).unwrap(),
        }];
        assert!(matches!(
            auditor
                .certify_patch_set_coverage(&patches, &Constant(1.), &moves, settings(), limits, 2)
                .unwrap(),
            SolidPatchSetCoverage::Covered { patches: 2, .. }
        ));
        assert!(matches!(
            auditor
                .certify_patch_set_coverage(&patches, &Constant(1.), &[], settings(), limits, 2)
                .unwrap(),
            SolidPatchSetCoverage::NotCovered {
                patch_index: 0,
                result: SolidPatchCoverage::Checked(CoverageCheck::Residual { .. })
            }
        ));
        // A cutter covers the first top triangle but leaves its opposite
        // corner on the second triangle untouched.
        let first_tip = Point3::new(20. / 3., 10. / 3., 9.);
        let partial_tool = Tool::flat_end(2, "partial", 16., 5.);
        let partial = [ResidualSweep {
            start: first_tip,
            end: first_tip,
            profile: BottomProfile::from_tool(&partial_tool).unwrap(),
        }];
        assert!(matches!(
            auditor
                .certify_patch_set_coverage(
                    &patches,
                    &Constant(1.),
                    &partial,
                    settings(),
                    limits,
                    2
                )
                .unwrap(),
            SolidPatchSetCoverage::NotCovered {
                patch_index: 1,
                result: SolidPatchCoverage::Checked(CoverageCheck::Residual { .. })
            }
        ));
        assert!(matches!(
            auditor
                .certify_patch_set_coverage(&patches, &Constant(11.), &moves, settings(), limits, 2)
                .unwrap(),
            SolidPatchSetCoverage::NotCovered {
                patch_index: 0,
                result: SolidPatchCoverage::Stock(StockColumnCheck::BoundaryCrosses { .. })
            }
        ));
        assert!(auditor
            .certify_patch_set_coverage(&[], &Constant(1.), &moves, settings(), limits, 2)
            .is_err());
        assert!(auditor
            .certify_patch_set_coverage(&patches, &Constant(1.), &moves, settings(), limits, 1)
            .is_err());
        let other = StockColumnAuditor::new(&model).unwrap();
        assert!(other
            .certify_patch_set_coverage(&patches, &Constant(1.), &moves, settings(), limits, 2)
            .is_err());
    }

    #[test]
    fn finish_a_sloped_outline_with_a_narrower_bit() {
        use crate::surface::outline_finish::FinishParams;
        use crate::{
            geometry2d::Region2, OutlineSurfaceProjection, OutlineVCarve, OutlineVCarveParams,
            ToolShape,
        };
        let (mut pts, faces) = box_parts([0., 0., 0.], [10., 20., 5.]);
        for p in &mut pts {
            if p.z > 0. {
                p.z = 4. + p.x / 10.;
            }
        }
        let model = WorkpieceModel::new(TriMesh::new(pts, faces), StockShape::ImportedModel);
        let make = |id, taper_angle| {
            let mut t = Tool::flat_end(id, "V", 6., 10.);
            t.shape = ToolShape::ChamferMill {
                tip_diameter: 0.,
                diameter: 6.,
                flute_length: 10.,
                taper_angle,
            };
            t
        };
        let tools = [make(3, 90.), make(6, 75.)];
        let plan = OutlineVCarve {
            region: Region2::new(vec![vec![[2., 9.], [8., 9.], [8., 11.], [2., 11.]]], 0.01)
                .unwrap(),
        };
        let params = OutlineVCarveParams {
            reference_z: 5.,
            max_depth: 1.1,
            step_down: 1.,
            sample_step_mm: 0.5,
            tolerance: 0.01,
            surface_projection: Some(OutlineSurfaceProjection {
                enabled: true,
                finish: Some(FinishParams {
                    tool_id: 6,
                    step_down_mm: 1.,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        let paths = plan
            .generate_with_history(
                &model,
                &tools[0],
                None,
                &crate::kinematics::default_trunnion_config(),
                &params,
                &[],
                &tools,
            )
            .unwrap();
        assert_eq!(paths[0].tool_id, 3);
        assert_eq!(paths.last().unwrap().tool_id, 6);
        assert!(paths
            .iter()
            .filter(|p| p.tool_id == 6)
            .all(|p| p.process.is_some() && p.machining_passes().is_some()));
    }

    #[test]
    fn projected_residual_checks_both_tools_and_proves_actual_coverage() {
        use crate::surface::residual_finish::{check_projected_operation, ProjectionResidual};
        use crate::{geometry2d::Region2, MoveType, OperationType, Toolpath, ToolpathPoint};
        let model = model(false);
        let region =
            Region2::new(vec![vec![[2., 4.], [8., 4.], [8., 6.], [2., 6.]]], 0.001).unwrap();
        let field = super::super::contact::VCarveDepthField::new(&region, 90., Some(1.)).unwrap();
        let tools = [
            Tool::flat_end(1, "narrow", 1., 5.),
            Tool::flat_end(2, "wide", 8., 5.),
        ];
        let plunge = |id| {
            let mut path = Toolpath::new(id, OperationType::Finishing, "cut");
            let safe = Point3::new(5., 5., 12.);
            path.points = vec![
                ToolpathPoint::rapid(safe),
                ToolpathPoint {
                    position: Point3::new(5., 5., 9.),
                    orientation: nalgebra::Vector3::z_axis(),
                    feed_rate: 100.,
                    move_type: MoveType::Linear,
                },
                ToolpathPoint::retract(safe),
            ];
            path
        };
        let paths = [plunge(1), plunge(2)];
        let check = |paths: &[Toolpath], tools: &[Tool], threshold| {
            check_projected_operation(&model, &field, paths, tools, threshold)
        };
        assert!(matches!(check(&paths[..1], &tools, 0.1).unwrap(),
            ProjectionResidual::Witness { residual_lower_mm, .. } if residual_lower_mm > 0.1));
        assert!(matches!(
            check(&paths, &tools, 0.1).unwrap(),
            ProjectionResidual::Covered { residual_upper_mm, .. } if residual_upper_mm <= 0.1
        ));
        assert!(check(&paths, &tools[..1], 0.1).is_err());
        assert!(check(&paths, &tools, -0.1).is_err());
        assert!(matches!(
            check(&paths[..1], &tools, 1.1).unwrap(),
            ProjectionResidual::Covered { residual_upper_mm, .. } if residual_upper_mm <= 1.1
        ));
        let mut rapid = paths.clone();
        rapid[1].points[1].move_type = MoveType::Rapid;
        assert!(matches!(
            check(&rapid, &tools, 0.1).unwrap(),
            ProjectionResidual::NoWitness { .. }
        ));
    }

    #[test]
    fn region_coverage_checks_concavity_holes_gaps_and_actual_cuts() {
        use crate::geometry2d::Region2;
        let model = model(false);
        let auditor = StockColumnAuditor::new(&model).unwrap();
        let patches: Vec<_> = (0..auditor.surface().triangle_count())
            .filter_map(|i| {
                let t = auditor.surface().triangle(i).unwrap();
                if t.vertices.iter().all(|p| p.z == 10.) {
                    if let UpperPatchCheck::Upper(p) =
                        certify_upper_patch(auditor.surface(), i).unwrap()
                    {
                        return Some(p);
                    }
                }
                None
            })
            .collect();
        assert_eq!(patches.len(), 2);
        let limits = CoverageSettings {
            allowed_residual_mm: 0.1,
            max_cells: 1000,
            max_pose_queries: 100_000,
            max_witness_cells: 1000,
        };
        let tool = Tool::flat_end(1, "wide", 30., 5.);
        let tip = Point3::new(5., 5., 9.);
        let moves = [ResidualSweep {
            start: tip,
            end: tip,
            profile: BottomProfile::from_tool(&tool).unwrap(),
        }];
        let region = Region2::new(
            vec![
                vec![
                    [0., 0.],
                    [10., 0.],
                    [10., 10.],
                    [6., 10.],
                    [6., 4.],
                    [0., 4.],
                ],
                vec![[7., 1.], [8., 1.], [8., 2.], [7., 2.]],
            ],
            0.001,
        )
        .unwrap();
        assert!(matches!(
            auditor
                .certify_region_coverage(
                    &region,
                    &patches,
                    &Constant(1.),
                    &moves,
                    settings(),
                    limits,
                    2,
                    20
                )
                .unwrap(),
            SolidRegionCoverage::PatchSet(SolidPatchSetCoverage::Covered { patches: 2, .. })
        ));
        assert!(matches!(
            auditor
                .certify_region_coverage(
                    &region,
                    &patches,
                    &Constant(1.),
                    &[],
                    settings(),
                    limits,
                    2,
                    20
                )
                .unwrap(),
            SolidRegionCoverage::PatchSet(SolidPatchSetCoverage::NotCovered { .. })
        ));
        assert!(matches!(
            auditor
                .certify_region_coverage(
                    &region,
                    &patches[..1],
                    &Constant(1.),
                    &moves,
                    settings(),
                    limits,
                    2,
                    20
                )
                .unwrap(),
            SolidRegionCoverage::FootprintNotProven { .. }
        ));
        let gap = Region2::new(
            vec![vec![
                [0., 0.],
                [10.000_000_000_001, 0.],
                [10.000_000_000_001, 10.],
                [0., 10.],
            ]],
            0.001,
        )
        .unwrap();
        assert!(matches!(
            auditor
                .certify_region_coverage(
                    &gap,
                    &patches,
                    &Constant(1.),
                    &moves,
                    settings(),
                    limits,
                    2,
                    20
                )
                .unwrap(),
            SolidRegionCoverage::FootprintNotProven { .. }
        ));
        assert!(auditor
            .certify_region_coverage(
                &region,
                &patches,
                &Constant(1.),
                &moves,
                settings(),
                limits,
                2,
                1
            )
            .is_err());
        let other = StockColumnAuditor::new(&model).unwrap();
        assert!(other
            .certify_region_coverage(
                &region,
                &patches,
                &Constant(1.),
                &moves,
                settings(),
                limits,
                2,
                20
            )
            .is_err());
    }

    #[test]
    fn adaptive_stock_refinement_keeps_both_children_and_honors_limits() {
        struct LooseBounds;
        impl DepthField for LooseBounds {
            fn depth(&self, _: [f64; 2]) -> f64 {
                1.
            }
            fn bounds(&self, low: [f64; 2], high: [f64; 2]) -> (f64, f64) {
                (1., if high[0] - low[0] > 6. { 11. } else { 1. })
            }
        }
        let auditor = StockColumnAuditor::new(&model(false)).unwrap();
        let patch = top(&auditor);
        let limits = CoverageSettings {
            allowed_residual_mm: 0.1,
            max_cells: 1000,
            max_pose_queries: 100_000,
            max_witness_cells: 1000,
        };
        let tool = Tool::flat_end(1, "wide", 30., 5.);
        let tip = Point3::new(5., 5., 9.);
        let moves = [ResidualSweep {
            start: tip,
            end: tip,
            profile: BottomProfile::from_tool(&tool).unwrap(),
        }];
        assert!(matches!(
            auditor
                .certify_coverage(&patch, &LooseBounds, &moves, settings(), limits)
                .unwrap(),
            SolidPatchCoverage::Stock(StockColumnCheck::BoundaryCrosses { .. })
        ));
        let refined = auditor
            .certify_refined_patch_set(
                &[patch.clone()],
                &LooseBounds,
                &moves,
                settings(),
                limits,
                PatchRefinementSettings {
                    max_checks: 100,
                    max_depth: 10,
                },
            )
            .unwrap();
        assert!(
            matches!(refined, RefinedPatchCoverage::Covered { examined_patches, .. } if examined_patches >= 3)
        );
        assert!(matches!(
            auditor
                .certify_refined_patch_set(
                    &[patch.clone()],
                    &LooseBounds,
                    &moves,
                    settings(),
                    limits,
                    PatchRefinementSettings {
                        max_checks: 1,
                        max_depth: 10
                    }
                )
                .unwrap(),
            RefinedPatchCoverage::NotProven {
                reason: RefinementStop::WorkLimit,
                ..
            }
        ));
        assert!(matches!(
            auditor
                .certify_refined_patch_set(
                    &[patch.clone()],
                    &LooseBounds,
                    &moves,
                    settings(),
                    limits,
                    PatchRefinementSettings {
                        max_checks: 100,
                        max_depth: 0
                    }
                )
                .unwrap(),
            RefinedPatchCoverage::NotProven {
                reason: RefinementStop::DepthLimit,
                ..
            }
        ));
        assert!(matches!(
            auditor
                .certify_refined_patch_set(
                    &[patch],
                    &Constant(1.),
                    &[],
                    settings(),
                    limits,
                    PatchRefinementSettings {
                        max_checks: 100,
                        max_depth: 10
                    }
                )
                .unwrap(),
            RefinedPatchCoverage::NotProven {
                reason: RefinementStop::Residual,
                ..
            }
        ));
    }

    #[test]
    fn refinement_finds_later_residual_even_if_an_earlier_patch_is_unresolved() {
        struct SplitDepth(f64);
        impl DepthField for SplitDepth {
            fn depth(&self, xy: [f64; 2]) -> f64 {
                if xy[0] < self.0 {
                    11.
                } else {
                    1.
                }
            }
            fn bounds(&self, lo: [f64; 2], hi: [f64; 2]) -> (f64, f64) {
                if hi[0] < self.0 {
                    (11., 11.)
                } else if lo[0] >= self.0 {
                    (1., 1.)
                } else {
                    (1., 11.)
                }
            }
        }
        let auditor = StockColumnAuditor::new(&model(false)).unwrap();
        let mut pieces = vec![top(&auditor)];
        for _ in 0..5 {
            pieces = pieces
                .iter()
                .flat_map(|patch| {
                    super::super::upper_patch::refine_upper_patch(auditor.surface(), patch)
                        .unwrap()
                        .unwrap()
                })
                .collect();
        }
        let bounds = |p: &UpperPatch| {
            let x = p.triangle().vertices.map(|v| v.x);
            (
                x.into_iter().fold(f64::INFINITY, f64::min),
                x.into_iter().fold(f64::NEG_INFINITY, f64::max),
            )
        };
        let left = pieces.iter().find(|p| bounds(p).1 < 4.).unwrap().clone();
        let right = pieces.iter().find(|p| bounds(p).0 >= 6.).unwrap().clone();
        let limits = CoverageSettings {
            allowed_residual_mm: 0.1,
            max_cells: 1000,
            max_pose_queries: 100_000,
            max_witness_cells: 1000,
        };
        let result = auditor
            .certify_refined_patch_set(
                &[left.clone(), right.clone()],
                &SplitDepth(5.),
                &[],
                settings(),
                limits,
                PatchRefinementSettings {
                    max_checks: 2,
                    max_depth: 0,
                },
            )
            .unwrap();
        assert!(matches!(
            result,
            RefinedPatchCoverage::NotProven {
                patch_index: 1,
                reason: RefinementStop::Residual,
                examined_patches: 2,
                ..
            }
        ));
        // Even with nonzero max_depth, breadth-first refinement must examine
        // the second patch before exhausting its work budget on the first.
        let bfs_result = auditor
            .certify_refined_patch_set(
                &[left, right],
                &SplitDepth(5.),
                &[],
                settings(),
                limits,
                PatchRefinementSettings {
                    max_checks: 4,
                    max_depth: 8,
                },
            )
            .unwrap();
        assert!(matches!(
            bfs_result,
            RefinedPatchCoverage::NotProven {
                patch_index: 1,
                reason: RefinementStop::Residual,
                examined_patches: 2,
                ..
            }
        ));
    }
}
