//! Certify whether an entire source triangle belongs to the upper XY envelope.
//!
//! Predicates operate on the original positioned f32 mesh promoted to f64.
//! They use exact expansion signs: no tolerance closes small gaps, merges
//! different heights, or silently chooses between crossing sheets. This is a
//! conservative proof; intersecting or ambiguous overlaps are not accepted.
use super::{SurfaceEnvelope, SurfaceTriangle};
use crate::stock_grid::{orient2_sign, orient3_sign};
use anyhow::{ensure, Result};
use nalgebra::Point3;

type Point2 = [f64; 2];
type Point = [f64; 3];

/// Only constructed after checking every candidate face against the surface.
#[derive(Debug, Clone)]
pub struct UpperPatch {
    triangle: SurfaceTriangle,
    identity: std::sync::Arc<()>,
}
impl UpperPatch {
    pub fn triangle(&self) -> &SurfaceTriangle {
        &self.triangle
    }
    pub(super) fn belongs_to(&self, surface: &SurfaceEnvelope) -> bool {
        surface.owns_identity(&self.identity)
    }
    /// Exact containment in the closed XY triangle of this patch.
    pub fn contains_xy(&self, point: [f64; 2]) -> bool {
        if !point.iter().all(|v| v.is_finite() && v.abs() <= 1e8) {
            return false;
        }
        let a = &self.triangle.vertices;
        let sign = winding(a);
        sign != 0 && (0..3).all(|i| orient2_sign(xy(a[i]), xy(a[(i + 1) % 3]), point) * sign >= 0)
    }
}
#[derive(Debug, Clone)]
pub enum UpperPatchCheck {
    Upper(UpperPatch),
    /// A single other face covers this entire XY footprint and is no lower.
    /// Its own coverage must still be checked before skipping this face.
    Hidden {
        covering_triangle: usize,
    },
    /// The listed higher faces jointly cover the entire projected patch.
    /// Each covering face remains a dependency for the complete model audit.
    HiddenByUnion {
        covering_triangles: Vec<usize>,
    },
    /// The source cannot be proved upper over its whole footprint. The named
    /// face may be above only part of it, or even be a conservative false alarm.
    Ambiguous {
        competing_triangle: usize,
    },
    /// The source has no 2D height footprint.
    Vertical,
}
fn xy(p: Point3<f64>) -> Point2 {
    [p.x, p.y]
}
fn point(p: Point3<f64>) -> Point {
    [p.x, p.y, p.z]
}
fn winding(p: &[Point3<f64>; 3]) -> i8 {
    orient2_sign(xy(p[0]), xy(p[1]), xy(p[2]))
}
pub(super) fn exact_winding_for_column(p: &[Point3<f64>; 3]) -> i8 {
    winding(p)
}
/// Exact sign of p.z minus the infinite plane height at p.xy.
fn above(plane: &[Point3<f64>; 3], w: i8, p: Point3<f64>) -> i8 {
    -w * orient3_sign(point(plane[0]), point(plane[1]), point(plane[2]), point(p))
}

/// A point for a rejection proof must lie inside this triangle, even on a
/// thin sliver. Verify both sides of the height bracket with exact signs.
pub(super) fn interior_height(plane: &[Point3<f64>; 3], q: Point2, error: f64) -> Option<f64> {
    let w = winding(plane);
    if w == 0 || (0..3).any(|i| orient2_sign(xy(plane[i]), xy(plane[(i + 1) % 3]), q) * w <= 0) {
        return None;
    }
    let normal = (plane[1] - plane[0]).cross(&(plane[2] - plane[0]));
    let z =
        plane[0].z - ((q[0] - plane[0].x) * normal.x + (q[1] - plane[0].y) * normal.y) / normal.z;
    (z.is_finite()
        && z.abs() <= 1e8
        && above(plane, w, Point3::new(q[0], q[1], z - error)) <= 0
        && above(plane, w, Point3::new(q[0], q[1], z + error)) >= 0)
        .then_some(z)
}

/// If all vertices of B lie outside or on one edge of A, then the two XY
/// triangles meet at most on that edge. Only B vertices exactly on that line
/// can contribute points there. Their heights suffice by convexity.
fn separated_or_safe_edge(a: &[Point3<f64>; 3], aw: i8, b: &[Point3<f64>; 3]) -> bool {
    for i in 0..3 {
        let start = xy(a[i]);
        let end = xy(a[(i + 1) % 3]);
        let sides = b.map(|p| orient2_sign(start, end, xy(p)) * aw);
        if sides.iter().all(|s| *s <= 0)
            && b.iter()
                .zip(sides)
                .all(|(p, side)| side != 0 || above(a, aw, *p) <= 0)
        {
            return true;
        }
    }
    false
}

/// A symmetric version is needed when a separating edge belongs to B. Here
/// A is the source plane; its on-edge points must be at least as high as B.
fn separated_by_competitor(a: &[Point3<f64>; 3], b: &[Point3<f64>; 3], bw: i8) -> bool {
    for i in 0..3 {
        let start = xy(b[i]);
        let end = xy(b[(i + 1) % 3]);
        let sides = a.map(|p| orient2_sign(start, end, xy(p)) * bw);
        if sides.iter().all(|s| *s <= 0)
            && a.iter()
                .zip(sides)
                .all(|(p, side)| side != 0 || above(b, bw, *p) >= 0)
        {
            return true;
        }
    }
    false
}

pub fn certify_upper_patch(
    surface: &SurfaceEnvelope,
    triangle_index: usize,
) -> Result<UpperPatchCheck> {
    let source = surface
        .triangle(triangle_index)
        .ok_or_else(|| anyhow::anyhow!("Unknown surface triangle {triangle_index}"))?;
    classify_patch(surface, source, true, None)
}

/// This narrower claim must never produce a reusable whole-face certificate.
/// A competing sheet outside the XY box is irrelevant for this drawing.
pub(super) fn upper_in_box(
    surface: &SurfaceEnvelope,
    source: SurfaceTriangle,
    low: Point2,
    high: Point2,
) -> Result<bool> {
    Ok(matches!(
        classify_patch(surface, source, false, Some((low, high)))?,
        UpperPatchCheck::Upper(_)
    ))
}

fn classify_patch(
    surface: &SurfaceEnvelope,
    source: SurfaceTriangle,
    try_union: bool,
    scope: Option<(Point2, Point2)>,
) -> Result<UpperPatchCheck> {
    let triangle_index = source.triangle_index;
    let a = &source.vertices;
    let aw = winding(a);
    if aw == 0 {
        return Ok(UpperPatchCheck::Vertical);
    }
    // SurfaceEnvelope uses a floating normal to evaluate height. Refuse a
    // face when that representation cannot even preserve its exact winding.
    let approximate_area = (a[1] - a[0]).cross(&(a[2] - a[0])).z;
    ensure!(
        approximate_area != 0. && (approximate_area > 0.) == (aw > 0),
        "Surface triangle height cannot be represented reliably"
    );
    let low = [
        a.iter().map(|p| p.x).fold(f64::INFINITY, f64::min),
        a.iter().map(|p| p.y).fold(f64::INFINITY, f64::min),
    ];
    let high = [
        a.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max),
        a.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max),
    ];
    let (low, high) = if let Some((min, max)) = scope {
        (
            [low[0].max(min[0]), low[1].max(min[1])],
            [high[0].min(max[0]), high[1].min(max[1])],
        )
    } else {
        (low, high)
    };
    let candidates = surface.triangles_in_box(low, high)?;
    // Do not rely on a competitor if its exact projected winding disagrees
    // with the floating representation used by SurfaceEnvelope::height.
    for candidate in &candidates {
        if candidate.triangle_index == triangle_index {
            continue;
        }
        let b = &candidate.vertices;
        let exact = winding(b);
        let approximate = (b[1] - b[0]).cross(&(b[2] - b[0])).z;
        if (exact == 0) != (approximate == 0.) || (exact != 0 && (approximate > 0.) != (exact > 0))
        {
            return Ok(UpperPatchCheck::Ambiguous {
                competing_triangle: candidate.triangle_index,
            });
        }
    }
    // Find complete dominance before considering partial overlaps. A higher
    // face may hide the source even when an earlier candidate merely crosses.
    for candidate in &candidates {
        if candidate.triangle_index == triangle_index {
            continue;
        }
        let b = &candidate.vertices;
        let bw = winding(b);
        if bw == 0 {
            continue;
        }
        let contains = a
            .iter()
            .all(|p| (0..3).all(|i| orient2_sign(xy(b[i]), xy(b[(i + 1) % 3]), xy(*p)) * bw >= 0));
        if !contains {
            continue;
        }
        let signs = a.map(|p| above(b, bw, p));
        if signs.iter().all(|sign| *sign <= 0)
            && (signs.iter().any(|sign| *sign < 0) || candidate.triangle_index < triangle_index)
        {
            return Ok(UpperPatchCheck::Hidden {
                covering_triangle: candidate.triangle_index,
            });
        }
    }
    if try_union {
        // Each admitted face is strictly higher over the *whole* patch, or
        // no lower and earlier in a deterministic order. This makes every
        // individual dependency monotonically better, including boundaries.
        let eligible: Vec<_> = candidates
            .iter()
            .filter(|candidate| {
                if candidate.triangle_index == triangle_index {
                    return false;
                }
                let b = &candidate.vertices;
                let bw = winding(b);
                if bw == 0 {
                    return false;
                }
                let signs = a.map(|p| above(b, bw, p));
                signs.iter().all(|v| *v < 0)
                    || (candidate.triangle_index < triangle_index && signs.iter().all(|v| *v <= 0))
            })
            .take(16)
            .cloned()
            .collect();
        if let Some(covering_triangles) = super::exact_union::covered_by_union(&source, &eligible) {
            return Ok(UpperPatchCheck::HiddenByUnion { covering_triangles });
        }
    }
    for candidate in candidates {
        if candidate.triangle_index == triangle_index {
            continue;
        }
        let b = &candidate.vertices;
        let bw = winding(b);
        // Vertical faces do not supply height in SurfaceEnvelope. They still
        // must be examined separately by cutter and assembly collision checks.
        if bw == 0 {
            continue;
        }
        if b.iter().all(|p| above(a, aw, *p) <= 0)
            || a.iter().all(|p| above(b, bw, *p) >= 0)
            || separated_or_safe_edge(a, aw, b)
            || separated_by_competitor(a, b, bw)
        {
            continue;
        }
        return Ok(UpperPatchCheck::Ambiguous {
            competing_triangle: candidate.triangle_index,
        });
    }
    ensure!(
        source.triangle_index == triangle_index,
        "Surface triangle identity mismatch"
    );
    Ok(UpperPatchCheck::Upper(UpperPatch {
        triangle: source,
        identity: surface.identity(),
    }))
}

/// Refine an already certified upper patch into two exact subpatches. The
/// surface identity and original plane are preserved; an unrepresentable
/// split returns None rather than inventing a gap or overlap.
pub fn refine_upper_patch(
    surface: &SurfaceEnvelope,
    patch: &UpperPatch,
) -> Result<Option<[UpperPatch; 2]>> {
    ensure!(
        patch.belongs_to(surface),
        "Upper patch belongs to a different model snapshot"
    );
    let triangle = &patch.triangle;
    let original = surface
        .triangle(triangle.triangle_index)
        .ok_or_else(|| anyhow::anyhow!("Missing source face"))?;
    let vertices = triangle.vertices;
    let mut edges = [0_usize, 1, 2];
    edges.sort_by(|a, b| {
        let length = |i: usize| {
            (vertices[(i + 1) % 3].x - vertices[i].x).hypot(vertices[(i + 1) % 3].y - vertices[i].y)
        };
        length(*b).total_cmp(&length(*a))
    });
    for edge in edges {
        let (a, b, c) = (
            vertices[edge],
            vertices[(edge + 1) % 3],
            vertices[(edge + 2) % 3],
        );
        // A midpoint may not be representable on a long edge with tiny STEP
        // offsets. Try dyadic splits nearer either endpoint and retain only
        // those proved to be exactly on the edge and original plane.
        let mut fractions = vec![0.5];
        for exponent in 2..=24 {
            let t = 2_f64.powi(-exponent);
            fractions.push(t);
            fractions.push(1. - t);
        }
        for t in fractions {
            let mid = Point3::from(a.coords * (1. - t) + b.coords * t);
            let on_plane = orient3_sign(
                point(original.vertices[0]),
                point(original.vertices[1]),
                point(original.vertices[2]),
                point(mid),
            ) == 0;
            let on_edge = orient2_sign(xy(a), xy(b), xy(mid)) == 0
                && (0..2).all(|axis| {
                    xy(mid)[axis] >= xy(a)[axis].min(xy(b)[axis])
                        && xy(mid)[axis] <= xy(a)[axis].max(xy(b)[axis])
                });
            if xy(mid) == xy(a) || xy(mid) == xy(b) || !on_plane || !on_edge {
                continue;
            }
            let left = SurfaceTriangle {
                vertices: [a, mid, c],
                triangle_index: triangle.triangle_index,
            };
            let right = SurfaceTriangle {
                vertices: [mid, b, c],
                triangle_index: triangle.triangle_index,
            };
            if winding(&left.vertices) == 0 || winding(&right.vertices) == 0 {
                continue;
            }
            return Ok(Some([
                UpperPatch {
                    triangle: left,
                    identity: patch.identity.clone(),
                },
                UpperPatch {
                    triangle: right,
                    identity: patch.identity.clone(),
                },
            ]));
        }
    }
    Ok(None)
}

/// Find a certified interior subpatch containing `query`. This may cover only
/// a small part of the original triangle; callers must retain the remainder.
/// Candidates use dyadic points and are accepted only when every vertex lies
/// exactly on the original plane and inside the previously certified patch.
/// The finite search can return None even when such a subpatch exists.
pub fn inscribe_upper_patch(
    surface: &SurfaceEnvelope,
    patch: &UpperPatch,
    query: [f64; 2],
    max_trials: usize,
) -> Result<Option<UpperPatch>> {
    ensure!(
        patch.belongs_to(surface),
        "Upper patch belongs to a different model snapshot"
    );
    ensure!(
        max_trials > 0 && max_trials <= 100_000,
        "Invalid inscribed-patch work budget"
    );
    ensure!(
        patch.contains_xy(query),
        "Query point is outside the upper patch"
    );
    let source = surface
        .triangle(patch.triangle.triangle_index)
        .ok_or_else(|| anyhow::anyhow!("Missing source face"))?;
    let vertices = patch.triangle.vertices;
    let mut trials = 0;
    // On a doubly sloped face changing X or Y alone moves the vertex
    // off the plane. Contract all three coordinates towards a dyadic
    // interior point instead. Certify the result with exact predicates,
    // including after any rounding of the convex combinations.
    let centre = (vertices[0].coords + vertices[1].coords) * 0.25 + vertices[2].coords * 0.5;
    for exponent in 1..=24 {
        if trials == max_trials {
            return Ok(None);
        }
        trials += 1;
        let fraction = 2_f64.powi(-exponent);
        let candidate =
            vertices.map(|v| Point3::from(v.coords * (1. - fraction) + centre * fraction));
        let w = winding(&candidate);
        if w != 0
            && (0..3)
                .all(|i| orient2_sign(xy(candidate[i]), xy(candidate[(i + 1) % 3]), query) * w > 0)
            && candidate.iter().all(|v| {
                patch.contains_xy(xy(*v))
                    && orient3_sign(
                        point(source.vertices[0]),
                        point(source.vertices[1]),
                        point(source.vertices[2]),
                        point(*v),
                    ) == 0
            })
        {
            return Ok(Some(UpperPatch {
                triangle: SurfaceTriangle {
                    vertices: candidate,
                    triangle_index: source.triangle_index,
                },
                identity: patch.identity.clone(),
            }));
        }
    }
    let mut bases = Vec::new();
    for i in 0..3 {
        let a = vertices[i];
        let b = vertices[(i + 1) % 3];
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let base = Point3::from(a.coords * (1. - t) + b.coords * t);
            if orient3_sign(
                point(source.vertices[0]),
                point(source.vertices[1]),
                point(source.vertices[2]),
                point(base),
            ) == 0
            {
                bases.push(base);
            }
        }
    }
    for varying_axis in 0..2 {
        let other = 1 - varying_axis;
        let low = vertices
            .iter()
            .map(|p| p[varying_axis])
            .fold(f64::INFINITY, f64::min);
        let high = vertices
            .iter()
            .map(|p| p[varying_axis])
            .fold(f64::NEG_INFINITY, f64::max);
        let span = high - low;
        if span <= 0. {
            continue;
        }
        for a in &bases {
            for b in &bases {
                if !((a[other] < query[other] && b[other] > query[other])
                    || (a[other] > query[other] && b[other] < query[other]))
                {
                    continue;
                }
                for exponent in 1..=24 {
                    if trials >= max_trials {
                        return Ok(None);
                    }
                    trials += 1;
                    let delta = span * 2_f64.powi(-exponent);
                    let mut v0 = *a;
                    let mut v1 = *a;
                    let mut v2 = *b;
                    v0[varying_axis] = query[varying_axis] - delta;
                    v1[varying_axis] = query[varying_axis] + delta;
                    v2[varying_axis] = query[varying_axis];
                    let candidate = [v0, v1, v2];
                    if !candidate.iter().all(|p| {
                        p.coords.iter().all(|v| v.is_finite() && v.abs() <= 1e8)
                            && patch.contains_xy(xy(*p))
                            && orient3_sign(
                                point(source.vertices[0]),
                                point(source.vertices[1]),
                                point(source.vertices[2]),
                                point(*p),
                            ) == 0
                    }) {
                        continue;
                    }
                    let w = winding(&candidate);
                    if w == 0
                        || !(0..3).all(|i| {
                            orient2_sign(xy(candidate[i]), xy(candidate[(i + 1) % 3]), query) * w
                                > 0
                        })
                    {
                        continue;
                    }
                    return Ok(Some(UpperPatch {
                        triangle: SurfaceTriangle {
                            vertices: candidate,
                            triangle_index: patch.triangle.triangle_index,
                        },
                        identity: patch.identity.clone(),
                    }));
                }
            }
        }
    }
    Ok(None)
}

/// Output pieces preserve the whole XY domain of one source face. Hidden
/// pieces require the covering face to be checked separately. Unresolved
/// pieces must not be discarded when establishing complete coverage.
#[derive(Debug, Clone)]
pub struct UpperPartition {
    pub upper: Vec<UpperPatch>,
    pub hidden: Vec<HiddenPiece>,
    pub unresolved: Vec<UnresolvedPiece>,
    pub vertical: bool,
    pub examined_cells: usize,
}
#[derive(Debug, Clone)]
pub struct HiddenPiece {
    pub triangle: SurfaceTriangle,
    pub covering_triangles: Vec<usize>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnresolvedReason {
    CellBudget,
    DepthLimit,
    NumericalSplit,
}
#[derive(Debug, Clone)]
pub struct UnresolvedPiece {
    pub triangle: SurfaceTriangle,
    pub reason: UnresolvedReason,
}
#[derive(Debug, Clone, Copy)]
pub struct UpperPartitionSettings {
    /// Includes the initial triangle; all children share this total budget.
    pub max_cells: usize,
    pub max_depth: u32,
}

/// Subdivide an ambiguous face without inventing or omitting XY area. Every
/// split midpoint is checked with exact orientation predicates: it must lie on
/// the original plane and on the chosen edge, strictly between its endpoints.
/// If that cannot be represented, the original piece remains unresolved.
pub fn partition_upper_patch(
    surface: &SurfaceEnvelope,
    triangle_index: usize,
    settings: UpperPartitionSettings,
) -> Result<UpperPartition> {
    ensure!(
        settings.max_cells > 0 && settings.max_cells <= 2_000_000 && settings.max_depth <= 48,
        "Invalid upper-surface subdivision budget"
    );
    let source = surface
        .triangle(triangle_index)
        .ok_or_else(|| anyhow::anyhow!("Unknown surface triangle {triangle_index}"))?;
    let mut result = UpperPartition {
        upper: Vec::new(),
        hidden: Vec::new(),
        unresolved: Vec::new(),
        vertical: false,
        examined_cells: 0,
    };
    if winding(&source.vertices) == 0 {
        result.vertical = true;
        return Ok(result);
    }
    let mut pending = vec![(source.clone(), 0_u32)];
    while let Some((triangle, depth)) = pending.pop() {
        if result.examined_cells >= settings.max_cells {
            result.unresolved.push(UnresolvedPiece {
                triangle,
                reason: UnresolvedReason::CellBudget,
            });
            continue;
        }
        result.examined_cells += 1;
        match classify_patch(surface, triangle.clone(), depth == 0, None)? {
            UpperPatchCheck::Upper(patch) => result.upper.push(patch),
            UpperPatchCheck::Hidden { covering_triangle } => result.hidden.push(HiddenPiece {
                triangle,
                covering_triangles: vec![covering_triangle],
            }),
            UpperPatchCheck::HiddenByUnion { covering_triangles } => {
                result.hidden.push(HiddenPiece {
                    triangle,
                    covering_triangles,
                })
            }
            UpperPatchCheck::Vertical => result.unresolved.push(UnresolvedPiece {
                triangle,
                reason: UnresolvedReason::NumericalSplit,
            }),
            UpperPatchCheck::Ambiguous { .. } if depth >= settings.max_depth => {
                result.unresolved.push(UnresolvedPiece {
                    triangle,
                    reason: UnresolvedReason::DepthLimit,
                })
            }
            UpperPatchCheck::Ambiguous { .. } => {
                let vertices = triangle.vertices;
                let width = vertices
                    .iter()
                    .map(|p| p.x)
                    .fold(f64::NEG_INFINITY, f64::max)
                    - vertices.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
                let height = vertices
                    .iter()
                    .map(|p| p.y)
                    .fold(f64::NEG_INFINITY, f64::max)
                    - vertices.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                let elongated = width.max(height) > 4. * width.min(height);
                // Prefer an edge crossing the domain boundary of a face that
                // is above the entire source plane patch. This helps separate
                // hidden regions when covering triangles use different diagonals.
                let low = [
                    vertices.iter().map(|p| p.x).fold(f64::INFINITY, f64::min),
                    vertices.iter().map(|p| p.y).fold(f64::INFINITY, f64::min),
                ];
                let high = [
                    vertices
                        .iter()
                        .map(|p| p.x)
                        .fold(f64::NEG_INFINITY, f64::max),
                    vertices
                        .iter()
                        .map(|p| p.y)
                        .fold(f64::NEG_INFINITY, f64::max),
                ];
                let mut preferred = [false; 3];
                let mut best_inside = 0;
                for candidate in surface.triangles_in_box(low, high)? {
                    if candidate.triangle_index == triangle_index {
                        continue;
                    }
                    let b = &candidate.vertices;
                    let bw = winding(b);
                    if bw == 0 || !vertices.iter().all(|p| above(b, bw, *p) <= 0) {
                        continue;
                    }
                    let inside = vertices.map(|p| {
                        (0..3).all(|i| orient2_sign(xy(b[i]), xy(b[(i + 1) % 3]), xy(p)) * bw >= 0)
                    });
                    let count = inside.iter().filter(|flag| **flag).count();
                    if count == 0 || count == 3 || count <= best_inside {
                        continue;
                    }
                    best_inside = count;
                    preferred = std::array::from_fn(|i| inside[i] != inside[(i + 1) % 3]);
                }
                let mut edges = [0_usize, 1, 2];
                let score = |i: usize| {
                    let a = vertices[i];
                    let b = vertices[(i + 1) % 3];
                    let (mut dx, mut dy) = (b.x - a.x, b.y - a.y);
                    if elongated {
                        if width > 0. {
                            dx /= width;
                        }
                        if height > 0. {
                            dy /= height;
                        }
                    }
                    dx.hypot(dy)
                };
                edges.sort_by(|a, b| {
                    preferred[*b]
                        .cmp(&preferred[*a])
                        .then_with(|| score(*b).total_cmp(&score(*a)))
                });
                let mut split = None;
                // A numerically unsuitable midpoint on the preferred edge
                // must not prevent trying the other two exact edges.
                for edge in edges {
                    let (a, b, c) = (
                        vertices[edge],
                        vertices[(edge + 1) % 3],
                        vertices[(edge + 2) % 3],
                    );
                    let mid = Point3::from((a.coords + b.coords) * 0.5);
                    let on_original_plane = orient3_sign(
                        point(source.vertices[0]),
                        point(source.vertices[1]),
                        point(source.vertices[2]),
                        point(mid),
                    ) == 0;
                    let on_edge = orient2_sign(xy(a), xy(b), xy(mid)) == 0
                        && (0..2).all(|axis| {
                            xy(mid)[axis] >= xy(a)[axis].min(xy(b)[axis])
                                && xy(mid)[axis] <= xy(a)[axis].max(xy(b)[axis])
                        });
                    if xy(mid) != xy(a) && xy(mid) != xy(b) && on_original_plane && on_edge {
                        split = Some((a, b, c, mid));
                        break;
                    }
                }
                let Some((a, b, c, mid)) = split else {
                    result.unresolved.push(UnresolvedPiece {
                        triangle,
                        reason: UnresolvedReason::NumericalSplit,
                    });
                    continue;
                };
                let left = SurfaceTriangle {
                    vertices: [a, mid, c],
                    triangle_index,
                };
                let right = SurfaceTriangle {
                    vertices: [mid, b, c],
                    triangle_index,
                };
                pending.push((right, depth + 1));
                pending.push((left, depth + 1));
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorkpieceModel;
    use parry3d::shape::TriMesh;
    fn surface(v: &[[f32; 3]], f: &[[u32; 3]]) -> SurfaceEnvelope {
        let mesh = TriMesh::new(v.iter().copied().map(Point3::from).collect(), f.to_vec());
        SurfaceEnvelope::from_model(&WorkpieceModel::with_uniform_stock(mesh, 0.)).unwrap()
    }
    fn area(triangle: &SurfaceTriangle) -> f64 {
        let a = triangle.vertices;
        ((a[1].x - a[0].x) * (a[2].y - a[0].y) - (a[1].y - a[0].y) * (a[2].x - a[0].x)).abs() * 0.5
    }
    #[test]
    fn partitions_a_crossing_face_without_losing_or_inventing_area() {
        let env = surface(
            &[
                [0., 0., 0.],
                [4., 0., 0.],
                [0., 4., 0.],
                [0., 0., -2.],
                [4., 0., 2.],
                [0., 4., -2.],
            ],
            &[[0, 1, 2], [3, 4, 5]],
        );
        let partition = partition_upper_patch(
            &env,
            0,
            UpperPartitionSettings {
                max_cells: 1000,
                max_depth: 8,
            },
        )
        .unwrap();
        assert!(!partition.upper.is_empty() && !partition.hidden.is_empty());
        assert!(
            partition.unresolved.is_empty(),
            "{:?}",
            partition.unresolved
        );
        let sum: f64 = partition
            .upper
            .iter()
            .map(|p| area(p.triangle()))
            .sum::<f64>()
            + partition
                .hidden
                .iter()
                .map(|p| area(&p.triangle))
                .sum::<f64>();
        assert!((sum - area(&env.triangle(0).unwrap())).abs() < 1e-12);
    }
    #[test]
    fn budget_and_non_dyadic_intersections_preserve_unresolved_pieces() {
        let env = surface(
            &[
                [0., 0., 0.],
                [4., 0., 0.],
                [0., 4., 0.],
                [0., 0., -1.3],
                [4., 0., 2.7],
                [0., 4., -1.3],
            ],
            &[[0, 1, 2], [3, 4, 5]],
        );
        let limits = UpperPartitionSettings {
            max_cells: 1,
            max_depth: 8,
        };
        let tiny = partition_upper_patch(&env, 0, limits).unwrap();
        assert!(tiny.upper.is_empty() && tiny.hidden.is_empty());
        assert_eq!(tiny.unresolved.len(), 2);
        assert!(tiny
            .unresolved
            .iter()
            .all(|p| p.reason == UnresolvedReason::CellBudget));
        let partition = partition_upper_patch(
            &env,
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
                && !partition.unresolved.is_empty()
        );
        let sum = partition
            .upper
            .iter()
            .map(|p| area(p.triangle()))
            .sum::<f64>()
            + partition
                .hidden
                .iter()
                .map(|p| area(&p.triangle))
                .sum::<f64>()
            + partition
                .unresolved
                .iter()
                .map(|p| area(&p.triangle))
                .sum::<f64>();
        assert!((sum - area(&env.triangle(0).unwrap())).abs() < 1e-12);
    }
    #[test]
    fn inscribed_patch_on_a_doubly_sloped_facet_preserves_exact_plane() {
        let env = surface(
            &[[2., 9., 4.5], [2.5, 9., 4.75], [2.5, 9.5, 4.875]],
            &[[0, 1, 2]],
        );
        let UpperPatchCheck::Upper(patch) = certify_upper_patch(&env, 0).unwrap() else {
            panic!()
        };
        let q = [2. + 3. / 17., 9. + 2. / 17.];
        let inner = inscribe_upper_patch(&env, &patch, q, 24).unwrap().unwrap();
        assert!(inner.contains_xy(q));
        assert!(area(inner.triangle()) < area(patch.triangle()));
        for v in inner.triangle().vertices {
            assert!(patch.contains_xy([v.x, v.y]));
            assert_eq!(v.z, 4.5 + (v.x - 2.) * 0.5 + (v.y - 9.) * 0.25);
        }
    }

    #[test]
    fn inscribed_patch_stays_inside_source_and_cannot_cross_snapshots() {
        let env = surface(&[[0., 0., 2.], [4., 0., 2.], [0., 4., 2.]], &[[0, 1, 2]]);
        let patch = match certify_upper_patch(&env, 0).unwrap() {
            UpperPatchCheck::Upper(p) => p,
            other => panic!("{other:?}"),
        };
        let q = [1., 1.];
        let inner = inscribe_upper_patch(&env, &patch, q, 10_000)
            .unwrap()
            .unwrap();
        assert!(inner.contains_xy(q));
        assert!(inner
            .triangle()
            .vertices
            .iter()
            .all(|v| patch.contains_xy([v.x, v.y])));
        assert!(area(inner.triangle()) < area(patch.triangle()));
        assert!(inscribe_upper_patch(&env, &patch, [4., 4.], 10_000).is_err());
        let other = surface(&[[0., 0., 2.], [4., 0., 2.], [0., 4., 2.]], &[[0, 1, 2]]);
        assert!(inscribe_upper_patch(&other, &patch, q, 10_000).is_err());
    }
    #[test]
    fn refinement_preserves_area_membership_and_surface_identity() {
        let env = surface(&[[0., 0., 2.], [4., 0., 2.], [0., 4., 2.]], &[[0, 1, 2]]);
        let patch = match certify_upper_patch(&env, 0).unwrap() {
            UpperPatchCheck::Upper(p) => p,
            other => panic!("{other:?}"),
        };
        let children = refine_upper_patch(&env, &patch).unwrap().unwrap();
        assert!(
            (children.iter().map(|p| area(p.triangle())).sum::<f64>() - area(patch.triangle()))
                .abs()
                < 1e-12
        );
        for q in [[0.5, 0.5], [3., 0.5], [0.5, 3.], [2., 2.]] {
            assert_eq!(
                patch.contains_xy(q),
                children.iter().any(|p| p.contains_xy(q))
            );
        }
        let other = surface(&[[0., 0., 2.], [4., 0., 2.], [0., 4., 2.]], &[[0, 1, 2]]);
        assert!(refine_upper_patch(&other, &patch).is_err());
    }
    #[test]
    fn planar_solid_top_is_certified_and_bottom_is_not() {
        let model = crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        let env = SurfaceEnvelope::from_model(&model).unwrap();
        let mut tops = 0;
        let mut bottoms = 0;
        for i in 0..env.triangle_count() {
            let tri = env.triangle(i).unwrap();
            let all_top = tri.vertices.iter().all(|p| p.z == 5.);
            let all_bottom = tri.vertices.iter().all(|p| p.z == 0.);
            match certify_upper_patch(&env, i).unwrap() {
                UpperPatchCheck::Upper(_) if all_top => tops += 1,
                UpperPatchCheck::Ambiguous { .. }
                | UpperPatchCheck::Hidden { .. }
                | UpperPatchCheck::HiddenByUnion { .. }
                    if all_bottom =>
                {
                    bottoms += 1
                }
                UpperPatchCheck::Vertical if !all_top && !all_bottom => {}
                other => panic!("Unexpected face {i}: {other:?}"),
            }
        }
        assert_eq!(tops, 2);
        assert_eq!(bottoms, 2);
    }
    #[test]
    fn multiple_higher_faces_jointly_hide_the_source_without_closing_a_gap() {
        let vertices = [
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [0., 0., 1.],
            [2., 0., 1.],
            [0., 1., 1.],
            [2., 0., 1.],
            [0., 2., 1.],
            [0., 1., 1.],
        ];
        let env = surface(&vertices, &[[0, 1, 2], [3, 4, 5], [6, 7, 8]]);
        assert!(
            matches!(certify_upper_patch(&env, 0).unwrap(), UpperPatchCheck::HiddenByUnion { covering_triangles } if covering_triangles == vec![1,2])
        );
        let mut gap = vertices;
        gap[8][1] = 1.000_001;
        let env = surface(&gap, &[[0, 1, 2], [3, 4, 5], [6, 7, 8]]);
        assert!(matches!(
            certify_upper_patch(&env, 0).unwrap(),
            UpperPatchCheck::Ambiguous { .. }
        ));
    }
    #[test]
    fn coplanar_union_uses_a_stable_identity_order() {
        let vertices = [
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 1., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [0., 1., 0.],
        ];
        let earlier = surface(&vertices, &[[0, 1, 2], [3, 4, 5], [6, 7, 8]]);
        assert!(matches!(
            certify_upper_patch(&earlier, 0).unwrap(),
            UpperPatchCheck::Upper(_)
        ));
        let later = surface(&vertices, &[[3, 4, 5], [6, 7, 8], [0, 1, 2]]);
        assert!(
            matches!(certify_upper_patch(&later, 2).unwrap(), UpperPatchCheck::HiddenByUnion { covering_triangles } if covering_triangles == vec![0,1])
        );
    }
    #[test]
    fn adjacent_sloping_faces_with_shared_edge_are_not_rejected() {
        let env = surface(
            &[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 1.]],
            &[[0, 1, 2], [1, 3, 2]],
        );
        assert!(matches!(
            certify_upper_patch(&env, 0).unwrap(),
            UpperPatchCheck::Upper(_)
        ));
        assert!(matches!(
            certify_upper_patch(&env, 1).unwrap(),
            UpperPatchCheck::Upper(_)
        ));
    }
    #[test]
    fn crossing_and_isolated_higher_boundary_cannot_be_mistaken_for_upper() {
        let crossing = surface(
            &[
                [0., 0., 0.],
                [2., 0., 0.],
                [0., 2., 0.],
                [0., 0., -1.],
                [2., 0., 1.],
                [0., 2., -1.],
            ],
            &[[0, 1, 2], [3, 4, 5]],
        );
        assert!(matches!(
            certify_upper_patch(&crossing, 0).unwrap(),
            UpperPatchCheck::Ambiguous {
                competing_triangle: 1
            }
        ));
        assert!(matches!(
            certify_upper_patch(&crossing, 1).unwrap(),
            UpperPatchCheck::Ambiguous {
                competing_triangle: 0
            }
        ));
        let jump = surface(
            &[
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [1., 0., 1.],
                [1., 1., 1.],
                [0., 1., 1.],
            ],
            &[[0, 1, 2], [3, 4, 5]],
        );
        assert!(matches!(
            certify_upper_patch(&jump, 0).unwrap(),
            UpperPatchCheck::Ambiguous { .. }
        ));
        assert!(matches!(
            certify_upper_patch(&jump, 1).unwrap(),
            UpperPatchCheck::Upper(_)
        ));
    }
    #[test]
    fn exact_submicron_height_difference_and_invalid_index_are_not_hidden() {
        let z = f32::from_bits(0x3f800001);
        let env = surface(
            &[
                [0., 0., 1.],
                [1., 0., 1.],
                [0., 1., 1.],
                [0., 0., z],
                [1., 0., z],
                [0., 1., z],
            ],
            &[[0, 1, 2], [3, 4, 5]],
        );
        assert!(matches!(
            certify_upper_patch(&env, 0).unwrap(),
            UpperPatchCheck::Hidden {
                covering_triangle: 1
            }
        ));
        assert!(matches!(
            certify_upper_patch(&env, 1).unwrap(),
            UpperPatchCheck::Upper(_)
        ));
        assert!(certify_upper_patch(&env, 10).is_err());
    }
}
