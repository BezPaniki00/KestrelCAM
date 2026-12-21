//! Flat-bottom geometry and residual stock for a planar V-carve.
//! Keep contours separate and join adjacent raster strokes only when the
//! swept tool fits the cutting region over the entire link.
use super::{
    medial::{swept_disk_fits, VBit},
    BooleanOp, Point2, Region2,
};
use anyhow::{ensure, Result};

#[derive(Debug, Clone)]
pub struct FlatFloorPlan {
    /// Area of the nominal floor excluded from a requested partial cut.
    pub omitted_floor_mm2: f64,
    pub floor: Region2,
    pub vbit_centres: Region2,
    pub clearing_centres: Region2,
    pub clearing_coverage: Region2,
    pub residual: Region2,
    pub clearing_paths: Vec<Vec<Point2>>,
    pub vbit_paths: Vec<Vec<Point2>>,
    pub vbit_effective_radius: f64,
}

pub fn plan_flat_floor(
    region: &Region2,
    bit: VBit,
    depth: f64,
    floor_tolerance: f64,
    clearing_radius: Option<f64>,
    clearing_stepover_ratio: f64,
) -> Result<FlatFloorPlan> {
    plan_floor_with_policy(
        region,
        bit,
        depth,
        floor_tolerance,
        clearing_radius,
        clearing_stepover_ratio,
        false,
    )
}

pub(crate) fn plan_floor_with_policy(
    region: &Region2,
    bit: VBit,
    depth: f64,
    floor_tolerance: f64,
    clearing_radius: Option<f64>,
    clearing_stepover_ratio: f64,
    allow_partial: bool,
) -> Result<FlatFloorPlan> {
    bit.validate()?;
    ensure!(
        depth.is_finite() && depth > 0. && depth <= bit.depth_limit(),
        "Flat floor depth exceeds V-bit geometry"
    );
    ensure!(
        floor_tolerance.is_finite() && floor_tolerance >= 1e-5 && floor_tolerance < depth,
        "Flat floor tolerance must be positive and smaller than its depth"
    );
    ensure!(
        clearing_stepover_ratio.is_finite()
            && clearing_stepover_ratio > 0.
            && clearing_stepover_ratio <= 0.9,
        "Clearing stepover ratio must be in (0,0.9]"
    );
    if let Some(radius) = clearing_radius {
        ensure!(
            radius.is_finite() && radius > 0.,
            "Invalid clearing cutter radius"
        );
    }
    // Offset rounding receives only a small part of the floor-height budget.
    // A positive radial margin keeps the actual swept cutter inside the wall.
    let radial_budget = floor_tolerance * bit.tangent();
    let geometric_tolerance = (radial_budget * 0.01).max(1e-7);
    let arc_sagitta = bit.radius_at_depth(depth) * 0.0002;
    let margin = (geometric_tolerance * 4.).max(arc_sagitta.min(radial_budget * 0.2));
    ensure!(
        radial_budget > margin * 4.,
        "V-bit angle exceeds flat-floor resolution budget"
    );
    let precise = Region2::new(region.rings.clone(), geometric_tolerance)?;
    let floor = precise.offset(-depth * bit.tangent())?;
    let vbit_centres = precise.offset(-(bit.radius_at_depth(depth) + margin))?;
    let empty = Region2::new(vec![], geometric_tolerance)?;
    let effective = bit.tip_diameter * 0.5 + radial_budget * 0.8;
    let reachable = vbit_centres.offset(effective)?;
    let unreachable = floor.boolean(&reachable, BooleanOp::Difference)?;
    let omitted_floor_mm2 = unreachable.area();
    let floor = if unreachable.rings.is_empty() {
        floor
    } else {
        if !allow_partial || bit.tip_diameter <= 0. || vbit_centres.rings.is_empty() {
            return Err(super::medial::VCarveError::UnreachableFloor {
                area: omitted_floor_mm2,
            }
            .into());
        }
        // Restrict both the clearing and the residual plan. A smaller
        // secondary cutter must not enter a slot the bevel cannot follow.
        let available = floor.boolean(&reachable, BooleanOp::Intersection)?;
        ensure!(!available.rings.is_empty(), "No reachable flat floor");
        available
    };

    let clearing_centres = if let Some(radius) = clearing_radius {
        let clear_margin = margin.max(radius * 0.0002);
        floor.offset(-(radius + clear_margin))?
    } else {
        empty.clone()
    };
    let clearing_paths = if let Some(radius) = clearing_radius {
        cover_paths(
            &clearing_centres,
            2. * radius * clearing_stepover_ratio,
            &floor,
            radius,
        )?
    } else {
        vec![]
    };
    // Erode the computed coverage so offset chords cannot overstate what the
    // large cutter has removed. Any uncertainty is finished by the V-bit.
    let clearing_coverage = if let Some(radius) = clearing_radius {
        let clear_margin = margin.max(radius * 0.0002);
        clearing_centres.offset(radius)?.offset(-clear_margin)?
    } else {
        empty
    };
    let residual = floor.boolean(&clearing_coverage, BooleanOp::Difference)?;
    // The depth-limit contour cuts the bevel and covers the perimeter strip.
    // Outside vbit_centres, reachability was checked above. Inside, keep a
    // safety overlap to account for offset rounding. Expanding the residual
    // instead would raster the same narrow strip all around every island.
    let v_radius = bit.radius_at_depth(depth);
    let spacing = 2. * effective * 0.8;
    let vbit_paths = if clearing_paths.is_empty() {
        // cover_paths already includes the complete outline.
        cover_paths(&vbit_centres, spacing, &precise, v_radius)?
    } else {
        let interior = vbit_centres.offset(-0.75 * effective)?;
        let rest = interior.boolean(&residual, BooleanOp::Intersection)?;
        let mut paths = closed_contours(&vbit_centres);
        paths.extend(cover_paths(&rest, spacing, &precise, v_radius)?);
        paths
    };
    if let Some(radius) = clearing_radius {
        validate_sweeps(&floor, &clearing_paths, radius)?;
    }
    validate_sweeps(&precise, &vbit_paths, bit.radius_at_depth(depth))?;
    ensure!(
        clearing_paths
            .iter()
            .chain(&vbit_paths)
            .map(Vec::len)
            .sum::<usize>()
            <= 500_000,
        "Flat floor exceeds 500000 centre points"
    );
    Ok(FlatFloorPlan {
        omitted_floor_mm2,
        floor,
        vbit_centres,
        clearing_centres,
        clearing_coverage,
        residual,
        clearing_paths,
        vbit_paths,
        vbit_effective_radius: effective,
    })
}

fn closed_contours(region: &Region2) -> Vec<Vec<Point2>> {
    region
        .rings
        .iter()
        .map(|ring| ring.iter().copied().chain(ring.first().copied()).collect())
        .collect()
}
fn cover_paths(
    region: &Region2,
    spacing: f64,
    safe_region: &Region2,
    radius: f64,
) -> Result<Vec<Vec<Point2>>> {
    let mut paths = closed_contours(region);
    let Some((low, high)) = region.bounds() else {
        return Ok(paths);
    };
    let rows = ((high[1] - low[1]) / spacing).ceil().max(1.) as usize;
    ensure!(rows <= 100_000, "Flat floor exceeds 100000 raster rows");
    let step = (high[1] - low[1]) / rows as f64;
    let mut edges_tested = 0_usize;
    let link_edges = safe_region.segments().count();
    let mut link_budget = 20_000_000_usize;
    let mut previous: Vec<(f64, usize)> = Vec::new();
    let mut current = Vec::new();
    let mut strokes = 0;
    for row in 0..rows {
        let y = low[1] + (row as f64 + 0.5) * step;
        let mut intersections = Vec::new();
        for (a, b) in region.segments() {
            edges_tested += 1;
            ensure!(
                edges_tested <= 20_000_000,
                "Flat floor exceeds scanline intersection budget"
            );
            if (a[1] <= y && b[1] > y) || (b[1] <= y && a[1] > y) {
                intersections.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
            }
        }
        intersections.sort_by(f64::total_cmp);
        ensure!(intersections.len() % 2 == 0, "Ambiguous floor scanline");
        // Both directions visit intervals in ascending X order. Previous
        // endpoints are sorted, so matching adjacent rows stays linear.
        let mut next = 0;
        current.clear();
        for pair in intersections.chunks_exact(2) {
            if pair[1] - pair[0] <= 1e-12 {
                continue;
            }
            let mut line = [[pair[0], y], [pair[1], y]];
            if row % 2 == 1 {
                line.reverse();
            }
            strokes += 1;
            ensure!(
                strokes <= 100_000,
                "Flat floor exceeds 100000 raster strokes"
            );
            let start_x = line[0][0];
            while next + 1 < previous.len()
                && (previous[next + 1].0 - start_x).abs() < (previous[next].0 - start_x).abs()
            {
                next += 1;
            }
            let link = previous.get(next).and_then(|&(x, index)| {
                if (x - start_x).abs() > spacing || link_budget < link_edges {
                    return None;
                }
                link_budget -= link_edges;
                let last = *paths[index].last()?;
                swept_disk_fits(safe_region, last, line[0], radius, radius, 0.).then_some(index)
            });
            let index = if let Some(index) = link {
                next += 1;
                paths[index].extend(line);
                index
            } else {
                paths.push(line.to_vec());
                paths.len() - 1
            };
            current.push((line[1][0], index));
        }
        std::mem::swap(&mut previous, &mut current);
        ensure!(
            paths.len() <= 100_000,
            "Flat floor exceeds 100000 separate paths"
        );
    }
    Ok(paths)
}
fn validate_sweeps(region: &Region2, paths: &[Vec<Point2>], radius: f64) -> Result<()> {
    let mut queries = 0_usize;
    let edges = region.segments().count();
    for path in paths {
        for pair in path.windows(2) {
            queries += edges;
            ensure!(
                queries <= 20_000_000,
                "Flat floor exceeds swept-volume validation budget"
            );
            ensure!(
                swept_disk_fits(
                    region,
                    pair[0],
                    pair[1],
                    radius,
                    radius,
                    region.tolerance_mm * 0.1
                ),
                "Flat floor cutter sweep crosses an outline or island"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{segment_distance, Affine2, Path2};
    fn rectangle(x: f64, y: f64, w: f64, h: f64) -> Vec<Point2> {
        Path2::rectangle(x, y, w, h)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap()
    }
    fn bit(tip: f64) -> VBit {
        VBit {
            included_angle_deg: 90.,
            tip_diameter: tip,
            diameter: 20.,
            flute_length: 20.,
        }
    }
    fn nearest(paths: &[Vec<Point2>], point: Point2) -> f64 {
        paths
            .iter()
            .flat_map(|p| p.windows(2))
            .map(|p| segment_distance(point, p[0], p[1]))
            .fold(f64::INFINITY, f64::min)
    }
    #[test]
    fn clearing_and_vbit_rest_cover_the_floor_within_height_tolerance() {
        let region = Region2::new(vec![rectangle(0., 0., 20., 12.)], 0.01).unwrap();
        let plan = plan_flat_floor(&region, bit(0.), 1., 0.02, Some(2.), 0.45).unwrap();
        assert!(!plan.clearing_paths.is_empty());
        assert!(!plan.vbit_paths.is_empty());
        assert!(plan.residual.area() < plan.floor.area() * 0.1);
        for ix in 0..181 {
            for iy in 0..101 {
                let p = [1. + ix as f64 * 0.1, 1. + iy as f64 * 0.1];
                let clearance = nearest(&plan.clearing_paths, p);
                let vbit = nearest(&plan.vbit_paths, p);
                assert!(
                    clearance <= 2. + 1e-8 || vbit <= 0.02 + 1e-8,
                    "unremoved floor {p:?}: clear={clearance}, V={vbit}"
                );
            }
        }
    }
    #[test]
    fn partial_floor_excludes_unfinishable_slots_even_when_the_flat_cutter_fits() {
        let region = Region2::new(
            vec![rectangle(0., 0., 5., 5.), rectangle(7., 0., 1.3, 5.)],
            0.002,
        )
        .unwrap();
        // At Z -0.5 the separate slot has a 0.3 mm nominal floor. T8
        // (0.2 mm) could enter, but the 0.4 mm V tip cannot finish there.
        let tool = bit(0.4);
        assert!(plan_flat_floor(&region, tool, 0.5, 0.02, Some(0.1), 0.45).is_err());
        let plan = plan_floor_with_policy(&region, tool, 0.5, 0.02, Some(0.1), 0.45, true).unwrap();
        assert!((1.2..1.24).contains(&plan.omitted_floor_mm2));
        assert!((plan.floor.area() + plan.omitted_floor_mm2 - 17.2).abs() < 1e-6);
        assert!(!plan.floor.contains([7.65, 2.5]));
        assert!(!plan.clearing_paths.is_empty() && !plan.vbit_paths.is_empty());
        for path in plan.clearing_paths.iter().chain(&plan.vbit_paths) {
            assert!(path.iter().all(|p| p[0] < 5.));
        }
        for ix in 0..=80 {
            for iy in 0..=80 {
                let p = [0.5 + ix as f64 * 0.05, 0.5 + iy as f64 * 0.05];
                if plan.floor.contains(p) {
                    assert!(
                        nearest(&plan.clearing_paths, p) <= 0.1
                            || nearest(&plan.vbit_paths, p) <= 0.22,
                        "gap at {p:?}"
                    );
                }
            }
        }
        let slot = Region2::new(vec![rectangle(7., 0., 1.3, 5.)], 0.002).unwrap();
        assert!(plan_floor_with_policy(&slot, tool, 0.5, 0.02, Some(0.1), 0.45, true).is_err());
    }

    #[test]
    fn islands_and_narrow_necks_do_not_get_a_cutting_bridge() {
        let region = Region2::new(
            vec![rectangle(0., 0., 20., 20.), rectangle(8., 4., 4., 12.)],
            0.01,
        )
        .unwrap();
        let plan = plan_flat_floor(&region, bit(0.), 0.8, 0.03, Some(1.5), 0.45).unwrap();
        for paths in [&plan.clearing_paths, &plan.vbit_paths] {
            for path in paths {
                for pair in path.windows(2) {
                    for i in 0..=20 {
                        let t = i as f64 / 20.;
                        let p = super::super::lerp(pair[0], pair[1], t);
                        assert!(region.contains(p));
                    }
                }
            }
        }
        for p in [[2., 10.], [6., 10.], [14., 10.], [18., 10.]] {
            assert!(nearest(&plan.clearing_paths, p) <= 1.5 || nearest(&plan.vbit_paths, p) < 0.03);
        }
    }
    #[test]
    fn island_cleanup_does_not_raster_the_already_finished_wall_strip() {
        let region = Region2::new(
            vec![rectangle(1., 1., 8., 18.), rectangle(4., 8., 2., 4.)],
            0.005,
        )
        .unwrap();
        let plan = plan_flat_floor(&region, bit(0.), 0.5, 0.02, Some(0.75), 0.45).unwrap();
        assert!(plan.clearing_paths.len() < 12);
        assert!(plan.vbit_paths.len() < 80, "{}", plan.vbit_paths.len());
        // Check the hard-to-reach rounded remainders in all four corners.
        for ix in 0..=80 {
            for iy in 0..=80 {
                for (x, sx) in [(1.5, 1.), (8.5, -1.)] {
                    for (y, sy) in [(1.5, 1.), (18.5, -1.)] {
                        let point = [x + sx * ix as f64 * 0.01, y + sy * iy as f64 * 0.01];
                        let r = nearest(&plan.vbit_paths, point);
                        assert!(
                            r <= 0.02 || nearest(&plan.clearing_paths, point) <= 0.75,
                            "uncut corner at {point:?}, V-bit distance {r}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn no_clearing_tool_joins_rows_without_duplicating_the_perimeter_or_crossing_a_slot() {
        let region = Region2::new(
            vec![rectangle(0., 0., 8., 5.), rectangle(3.9, 1., 0.2, 3.)],
            0.005,
        )
        .unwrap();
        let plan = plan_flat_floor(&region, bit(0.), 0.3, 0.02, None, 0.45).unwrap();
        assert!(plan.clearing_paths.is_empty());
        assert!(plan.vbit_paths.len() < 24);
        for contour in closed_contours(&plan.vbit_centres) {
            assert_eq!(plan.vbit_paths.iter().filter(|p| **p == contour).count(), 1);
        }
        for path in &plan.vbit_paths {
            for edge in path.windows(2) {
                assert!(swept_disk_fits(&region, edge[0], edge[1], 0.3, 0.3, 0.));
            }
        }
    }

    #[test]
    fn inaccessible_large_tool_falls_back_to_vbit_and_unreachable_flat_tip_is_reported() {
        let region = Region2::new(vec![rectangle(0., 0., 5., 3.)], 0.01).unwrap();
        let plan = plan_flat_floor(&region, bit(0.), 0.5, 0.02, Some(8.), 0.45).unwrap();
        assert!(plan.clearing_paths.is_empty());
        assert!(!plan.vbit_paths.is_empty());
        assert!(plan_flat_floor(&region, bit(0.6), 0.5, 0.01, None, 0.45)
            .unwrap_err()
            .to_string()
            .contains("unreachable"));
    }
    #[test]
    fn no_depth_limit_intersection_means_no_artificial_flat_floor() {
        let region = Region2::new(vec![rectangle(0., 0., 5., 1.)], 0.01).unwrap();
        let plan = plan_flat_floor(&region, bit(0.), 0.8, 0.02, None, 0.45).unwrap();
        assert!(plan.floor.rings.is_empty());
        assert!(plan.vbit_paths.is_empty());
    }
}
