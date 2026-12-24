//! Production workflows: multi-sheet true-shape 2D nesting, two-sided
//! setup flip, and toolpath tiling (Etap E12).

use crate::geometry2d::{Affine2, BooleanOp, Point2, Region2, VectorEntity};
use crate::toolpath::{MoveType, Toolpath, ToolpathPoint};
use anyhow::{ensure, Result};
use nalgebra::{Point3, Unit, Vector3};
use serde::{Deserialize, Serialize};
pub mod plates;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NestingSettings {
    pub sheet_width_mm: f64,
    pub sheet_height_mm: f64,
    pub margin_mm: f64,
    pub part_clearance_mm: f64,
    pub allow_rotations_deg: Vec<f64>,
    pub tolerance_mm: f64,
}

impl Default for NestingSettings {
    fn default() -> Self {
        Self {
            sheet_width_mm: 600.0,
            sheet_height_mm: 400.0,
            margin_mm: 5.0,
            part_clearance_mm: 4.0,
            allow_rotations_deg: vec![0.0, 90.0, 180.0, 270.0],
            tolerance_mm: 0.05,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NestedPlacement {
    pub entity_id: String,
    pub sheet_index: usize,
    pub rotation_deg: f64,
    pub transform: Affine2,
    pub bounds: (Point2, Point2),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NestingReport {
    pub sheet_count: usize,
    pub placements: Vec<NestedPlacement>,
    pub sheet_utilization: Vec<f64>,
    pub unplaced_ids: Vec<String>,
}

fn transform_region(rings: &[Vec<Point2>], xform: Affine2, tol: f64) -> Result<Region2> {
    let transformed: Vec<Vec<Point2>> = rings
        .iter()
        .map(|ring| ring.iter().map(|&p| xform.apply(p)).collect())
        .collect();
    Region2::new(transformed, tol)
}

fn boxes_disjoint(a: (Point2, Point2), b: (Point2, Point2), pad: f64) -> bool {
    a.1[0] + pad <= b.0[0]
        || b.1[0] + pad <= a.0[0]
        || a.1[1] + pad <= b.0[1]
        || b.1[1] + pad <= a.0[1]
}

struct PlacedPart {
    bounds: (Point2, Point2),
    region: Region2,
    clearance_zone: Region2,
    area: f64,
}

/// Nest closed vector parts across one or more rectangular sheets using
/// rotation candidates, true-polygon non-overlap checks, and explicit margin/clearance.
pub fn nest_entities_on_sheets(
    entities: &[VectorEntity],
    settings: &NestingSettings,
) -> Result<NestingReport> {
    ensure!(!entities.is_empty(), "Nesting requires at least one entity");
    ensure!(
        settings.sheet_width_mm.is_finite()
            && settings.sheet_width_mm > 0.0
            && settings.sheet_height_mm.is_finite()
            && settings.sheet_height_mm > 0.0
            && settings.margin_mm.is_finite()
            && settings.margin_mm >= 0.0
            && settings.part_clearance_mm.is_finite()
            && settings.part_clearance_mm >= 0.0
            && settings.tolerance_mm.is_finite()
            && settings.tolerance_mm >= 1e-4,
        "Invalid nesting sheet/clearance dimensions"
    );
    let usable_min = [settings.margin_mm, settings.margin_mm];
    let usable_max = [
        settings.sheet_width_mm - settings.margin_mm,
        settings.sheet_height_mm - settings.margin_mm,
    ];
    ensure!(
        usable_max[0] > usable_min[0] && usable_max[1] > usable_min[1],
        "Sheet margins consume entire sheet area"
    );
    let rotations = if settings.allow_rotations_deg.is_empty() {
        vec![0.0]
    } else {
        settings.allow_rotations_deg.clone()
    };

    struct Candidate<'a> {
        entity: &'a VectorEntity,
        rings: Vec<Vec<Point2>>,
        area: f64,
    }

    let mut parts = Vec::with_capacity(entities.len());
    for e in entities {
        ensure!(
            !e.paths.is_empty() && e.paths.iter().all(|p| p.closed),
            "Nesting entity \"{}\" must contain only closed contours",
            e.name
        );
        let mut rings = Vec::with_capacity(e.paths.len());
        for p in &e.paths {
            rings.push(p.flatten(settings.tolerance_mm, e.transform)?);
        }
        let region = Region2::new(rings.clone(), settings.tolerance_mm)?;
        let area = region.area().abs();
        parts.push(Candidate {
            entity: e,
            rings,
            area,
        });
    }
    // Largest-area-first improves packing density cleanly
    parts.sort_by(|a, b| b.area.total_cmp(&a.area));

    let usable_area = (usable_max[0] - usable_min[0]) * (usable_max[1] - usable_min[1]);
    let mut sheets: Vec<Vec<PlacedPart>> = Vec::new();
    let mut placements = Vec::with_capacity(parts.len());
    let mut unplaced_ids = Vec::new();

    for part in parts {
        let mut placed_ok = None;

        'sheet_loop: for s_idx in 0..=sheets.len() {
            let is_new_sheet = s_idx == sheets.len();
            let existing = if is_new_sheet {
                &[][..]
            } else {
                &sheets[s_idx][..]
            };

            let mut cand_xs = vec![usable_min[0]];
            let mut cand_ys = vec![usable_min[1]];
            for p in existing {
                cand_xs.push(p.bounds.1[0] + settings.part_clearance_mm);
                cand_ys.push(p.bounds.1[1] + settings.part_clearance_mm);
                // Also try placing smaller parts inside inner holes of already-placed parts.
                for ring in &p.clearance_zone.rings {
                    if ring.len() < 3 {
                        continue;
                    }
                    let origin = ring[0];
                    let mut area2 = 0.0;
                    let mut min_x = f64::INFINITY;
                    let mut min_y = f64::INFINITY;
                    for i in 0..ring.len() {
                        let a = ring[i];
                        let b = ring[(i + 1) % ring.len()];
                        area2 += (a[0] - origin[0]) * (b[1] - origin[1])
                            - (b[0] - origin[0]) * (a[1] - origin[1]);
                        min_x = min_x.min(a[0]);
                        min_y = min_y.min(a[1]);
                    }
                    if area2 < 0.0 && min_x.is_finite() && min_y.is_finite() {
                        cand_xs.push(min_x);
                        cand_ys.push(min_y);
                    }
                }
            }
            cand_xs.sort_by(f64::total_cmp);
            cand_xs.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
            cand_ys.sort_by(f64::total_cmp);
            cand_ys.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

            for &rot_deg in &rotations {
                let rot = Affine2::rotate(rot_deg.to_radians());
                let rot_reg = transform_region(&part.rings, rot, settings.tolerance_mm)?;
                let Some((rlo, rhi)) = rot_reg.bounds() else {
                    continue;
                };
                let pw = rhi[0] - rlo[0];
                let ph = rhi[1] - rlo[1];
                if pw > usable_max[0] - usable_min[0] + 1e-6
                    || ph > usable_max[1] - usable_min[1] + 1e-6
                {
                    continue;
                }

                for &cy in &cand_ys {
                    if cy + ph > usable_max[1] + 1e-6 {
                        continue;
                    }
                    for &cx in &cand_xs {
                        if cx + pw > usable_max[0] + 1e-6 {
                            continue;
                        }
                        let dx = cx - rlo[0];
                        let dy = cy - rlo[1];
                        let cand_bounds = ([cx, cy], [cx + pw, cy + ph]);

                        let mut overlaps = false;
                        let mut exact_region_cache: Option<Region2> = None;

                        for other in existing {
                            if boxes_disjoint(cand_bounds, other.bounds, settings.part_clearance_mm - 1e-6) {
                                continue;
                            }
                            if exact_region_cache.is_none() {
                                let xform = rot.then(Affine2::translate(dx, dy));
                                exact_region_cache =
                                    Some(transform_region(&part.rings, xform, settings.tolerance_mm)?);
                            }
                            let cand_reg = exact_region_cache.as_ref().unwrap();
                            let inter = if settings.part_clearance_mm > 1e-4 {
                                cand_reg.boolean(&other.clearance_zone, BooleanOp::Intersection)?
                            } else {
                                cand_reg.boolean(&other.region, BooleanOp::Intersection)?
                            };
                            if !inter.rings.is_empty() {
                                overlaps = true;
                                break;
                            }
                        }

                        if !overlaps {
                            let xform = rot.then(Affine2::translate(dx, dy));
                            let final_reg = match exact_region_cache {
                                Some(r) => r,
                                None => transform_region(&part.rings, xform, settings.tolerance_mm)?,
                            };
                            let clearance_zone = if settings.part_clearance_mm > 1e-4 {
                                final_reg.offset(settings.part_clearance_mm - 1e-4)?
                            } else {
                                final_reg.clone()
                            };
                            placed_ok = Some((
                                s_idx,
                                rot_deg,
                                xform,
                                cand_bounds,
                                PlacedPart {
                                    bounds: cand_bounds,
                                    region: final_reg,
                                    clearance_zone,
                                    area: part.area,
                                },
                            ));
                            break 'sheet_loop;
                        }
                    }
                }
            }
        }

        if let Some((s_idx, rot_deg, xform, bounds, pp)) = placed_ok {
            if s_idx == sheets.len() {
                sheets.push(Vec::new());
            }
            sheets[s_idx].push(pp);
            placements.push(NestedPlacement {
                entity_id: part.entity.id.clone(),
                sheet_index: s_idx,
                rotation_deg: rot_deg,
                transform: xform,
                bounds,
            });
        } else {
            unplaced_ids.push(part.entity.id.clone());
        }
    }

    let sheet_utilization = sheets
        .iter()
        .map(|s| {
            let used: f64 = s.iter().map(|p| p.area).sum();
            (used / usable_area).clamp(0.0, 1.0)
        })
        .collect();

    Ok(NestingReport {
        sheet_count: sheets.len(),
        placements,
        sheet_utilization,
        unplaced_ids,
    })
}

/// Apply computed [`NestingReport`] transforms back onto `entities`, spacing multiple
/// sheets horizontally along +X by `sheet_width_mm + sheet_gap_mm`.
pub fn apply_nesting_to_entities(
    entities: &mut [VectorEntity],
    report: &NestingReport,
    sheet_width_mm: f64,
    sheet_gap_mm: f64,
) {
    for p in &report.placements {
        if let Some(ent) = entities.iter_mut().find(|e| e.id == p.entity_id) {
            let sheet_x = p.sheet_index as f64 * (sheet_width_mm + sheet_gap_mm);
            let final_xform = p.transform.then(Affine2::translate(sheet_x, 0.0));
            ent.transform = ent.transform.then(final_xform);
            ent.revision = ent.revision.wrapping_add(1);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipAxis {
    /// Flip board top-to-bottom across X axis (`Y' = y0 + y1 - Y`).
    FlipAroundX,
    /// Flip board left-to-right across Y axis (`X' = x0 + x1 - X`).
    FlipAroundY,
}

/// Mirror 2D vector entities across the workpiece stock centerline when flipping
/// to the opposite face of a two-sided job.
pub fn two_sided_flip_entities(
    entities: &mut [VectorEntity],
    axis: FlipAxis,
    stock_bounds_xy: (Point2, Point2),
) -> Result<()> {
    let ([x0, y0], [x1, y1]) = stock_bounds_xy;
    ensure!(
        x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite() && x1 > x0 && y1 > y0,
        "Invalid stock XY bounds for two-sided flip"
    );
    let xform = match axis {
        FlipAxis::FlipAroundX => {
            let cy = 0.5 * (y0 + y1);
            Affine2::translate(0.0, -cy)
                .then(Affine2::scale(1.0, -1.0))
                .then(Affine2::translate(0.0, cy))
        }
        FlipAxis::FlipAroundY => {
            let cx = 0.5 * (x0 + x1);
            Affine2::translate(-cx, 0.0)
                .then(Affine2::scale(-1.0, 1.0))
                .then(Affine2::translate(cx, 0.0))
        }
    };
    for e in entities {
        e.transform = e.transform.then(xform);
        e.revision = e.revision.wrapping_add(1);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DowelPinConfig {
    pub diameter_mm: f64,
    pub margin_mm: f64,
    pub asymmetric: bool,
    pub axis: FlipAxis,
}

impl Default for DowelPinConfig {
    fn default() -> Self {
        Self {
            diameter_mm: 6.0,
            margin_mm: 12.0,
            asymmetric: true,
            axis: FlipAxis::FlipAroundX,
        }
    }
}

/// Generate closed circular alignment-dowel contours that map identically onto
/// themselves when the stock is flipped across `cfg.axis`, while breaking 180°
/// in-plane rotational symmetry when `cfg.asymmetric` is enabled.
pub fn generate_registration_dowels(
    stock_bounds_xy: (Point2, Point2),
    cfg: &DowelPinConfig,
) -> Result<Vec<crate::geometry2d::Path2>> {
    let ([x0, y0], [x1, y1]) = stock_bounds_xy;
    ensure!(
        x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite() && x1 > x0 && y1 > y0,
        "Invalid stock XY bounds for registration dowels"
    );
    ensure!(
        cfg.diameter_mm.is_finite() && (1.0..=50.0).contains(&cfg.diameter_mm),
        "Dowel diameter must be between 1 and 50 mm"
    );
    let r = cfg.diameter_mm * 0.5;
    let m = cfg.margin_mm;
    ensure!(
        m.is_finite() && m >= r + 1.0,
        "Dowel margin must be at least radius + 1 mm"
    );
    let w = x1 - x0;
    let h = y1 - y0;
    ensure!(
        w > 2.0 * m + cfg.diameter_mm && h > 2.0 * m + cfg.diameter_mm,
        "Stock is too small for registration dowels with current margin/diameter"
    );
    let cx = 0.5 * (x0 + x1);
    let cy = 0.5 * (y0 + y1);
    let centers: Vec<Point2> = match cfg.axis {
        FlipAxis::FlipAroundX => {
            if cfg.asymmetric {
                vec![
                    [x0 + m, y0 + m],
                    [x0 + m, y1 - m],
                    [x1 - m, cy],
                    [x0 + 0.35 * w, cy],
                ]
            } else {
                vec![[x0 + m, cy], [x1 - m, cy]]
            }
        }
        FlipAxis::FlipAroundY => {
            if cfg.asymmetric {
                vec![
                    [x0 + m, y0 + m],
                    [x1 - m, y0 + m],
                    [cx, y1 - m],
                    [cx, y0 + 0.35 * h],
                ]
            } else {
                vec![[cx, y0 + m], [cx, y1 - m]]
            }
        }
    };
    Ok(centers
        .into_iter()
        .map(|c| crate::geometry2d::Path2::ellipse(c, [r, r]))
        .collect())
}

/// Transform a [`Toolpath`] into the flipped opposite-side stock frame.
pub fn two_sided_flip_toolpath(
    tp: &Toolpath,
    axis: FlipAxis,
    stock_min: Point3<f64>,
    stock_max: Point3<f64>,
) -> Result<Toolpath> {
    ensure!(
        stock_max.x > stock_min.x && stock_max.y > stock_min.y && stock_max.z > stock_min.z,
        "Invalid 3D stock bounds for two-sided flip"
    );
    let mut out = tp.clone();
    out.name = format!("{} (flipped)", tp.name);
    // A workpiece flip changes the relation of the stock to the rotary pivot.
    out.rotary_clearance_z = None;
    for pt in &mut out.points {
        let p = pt.position;
        let o = pt.orientation.into_inner();
        match axis {
            FlipAxis::FlipAroundX => {
                pt.position = Point3::new(
                    p.x,
                    stock_min.y + stock_max.y - p.y,
                    stock_min.z + stock_max.z - p.z,
                );
                pt.orientation = Unit::new_normalize(Vector3::new(o.x, -o.y, -o.z));
            }
            FlipAxis::FlipAroundY => {
                pt.position = Point3::new(
                    stock_min.x + stock_max.x - p.x,
                    p.y,
                    stock_min.z + stock_max.z - p.z,
                );
                pt.orientation = Unit::new_normalize(Vector3::new(-o.x, o.y, -o.z));
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileAxis {
    #[default]
    AlongX,
    AlongY,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TilingParams {
    pub axis: TileAxis,
    pub tile_size_mm: f64,
    pub overlap_mm: f64,
    pub origin_mm: f64,
    pub safe_z: f64,
    pub reset_tile_origin: bool,
}

impl Default for TilingParams {
    fn default() -> Self {
        Self {
            axis: TileAxis::AlongX,
            tile_size_mm: 300.0,
            overlap_mm: 2.0,
            origin_mm: 0.0,
            safe_z: 20.0,
            reset_tile_origin: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolpathTile {
    pub tile_index: usize,
    pub range_min_mm: f64,
    pub range_max_mm: f64,
    pub toolpath: Toolpath,
}

fn axis_val(p: &Point3<f64>, axis: TileAxis) -> f64 {
    match axis {
        TileAxis::AlongX => p.x,
        TileAxis::AlongY => p.y,
    }
}

fn lerp_pt(a: &ToolpathPoint, b: &ToolpathPoint, t: f64, move_type: MoveType, feed: f64) -> ToolpathPoint {
    let pos = Point3::from(a.position.coords * (1.0 - t) + b.position.coords * t);
    let orient = Unit::new_normalize(
        a.orientation.into_inner() * (1.0 - t) + b.orientation.into_inner() * t,
    );
    ToolpathPoint {
        position: pos,
        orientation: orient,
        feed_rate: feed,
        move_type,
    }
}

fn clip_segment_to_slab(c0: f64, c1: f64, lo: f64, hi: f64) -> Option<(f64, f64)> {
    let dc = c1 - c0;
    if dc.abs() <= 1e-12 {
        return (c0 >= lo - 1e-9 && c0 <= hi + 1e-9).then_some((0.0, 1.0));
    }
    let t_a = (lo - c0) / dc;
    let t_b = (hi - c0) / dc;
    let t0 = t_a.min(t_b).max(0.0);
    let t1 = t_a.max(t_b).min(1.0);
    if t1 > t0 + 1e-9 {
        Some((t0, t1))
    } else {
        None
    }
}

/// Partition a [`Toolpath`] into feed-through tiles along `X` or `Y` with exact
/// segment clipping, safe entry/exit retracts, and optional per-tile zeroing.
pub fn tile_toolpath(tp: &Toolpath, params: &TilingParams) -> Result<Vec<ToolpathTile>> {
    ensure!(
        tp.operation != crate::OperationType::Tapping,
        "Regenerate tapping cycles with their hole positions in each tile"
    );
    ensure!(
        params.tile_size_mm.is_finite() && params.tile_size_mm > 1.0,
        "tile_size_mm must be > 1.0 mm"
    );
    ensure!(
        params.overlap_mm.is_finite() && params.overlap_mm >= 0.0 && params.overlap_mm < params.tile_size_mm,
        "overlap_mm must be in [0, tile_size_mm)"
    );
    ensure!(
        params.origin_mm.is_finite() && params.safe_z.is_finite(),
        "Tiling origin and safe_z must be finite"
    );
    ensure!(!tp.points.is_empty(), "Cannot tile an empty toolpath");
    tp.validate_dwells()?;

    let mut min_c = f64::INFINITY;
    let mut max_c = f64::NEG_INFINITY;
    for pt in &tp.points {
        let v = axis_val(&pt.position, params.axis);
        min_c = min_c.min(v);
        max_c = max_c.max(v);
    }

    let first_idx = ((min_c - params.origin_mm) / params.tile_size_mm).floor() as isize;
    let last_idx = ((max_c - params.origin_mm) / params.tile_size_mm).floor() as isize;
    let count = (last_idx - first_idx + 1).max(1) as usize;
    ensure!(count <= 200, "Tiling produced too many tiles ({count} > 200)");

    let mut tiles = Vec::new();
    for slot in 0..count {
        let tile_idx = first_idx + slot as isize;
        let lo = params.origin_mm + tile_idx as f64 * params.tile_size_mm;
        let hi = lo + params.tile_size_mm + params.overlap_mm;

        let mut tile_tp = Toolpath::new(tp.tool_id, tp.operation, format!("{} [Tile {}]", tp.name, slot + 1));
        tile_tp.process = tp.process;
        tile_tp.laser = tp.laser;
        // Translating the stock relative to the pivot can grow the swept
        // radius by at most the length of the translation.
        tile_tp.rotary_clearance_z = tp.rotary_clearance_z.map(|z| {
            if params.reset_tile_origin { z + lo.abs() } else { z }
        });

        let mut cutting = false;
        let mut has_cut = false;
        let mut pass_start = 0usize;
        for win in tp.points.windows(2) {
            let a = &win[0];
            let b = &win[1];
            if matches!(b.move_type, MoveType::Dwell { .. }) {
                let coordinate = axis_val(&b.position, params.axis);
                if cutting && (lo..=hi).contains(&coordinate) {
                    if let Some(last) = tile_tp.points.last() {
                        tile_tp.points.push(ToolpathPoint {
                            position: last.position,
                            orientation: last.orientation,
                            ..b.clone()
                        });
                    }
                }
                continue;
            }
            if !b.move_type.is_cutting() {
                if cutting {
                    tile_tp.finish_pass(pass_start);
                    if let Some(last) = tile_tp.points.last().cloned() {
                        tile_tp.points.push(ToolpathPoint {
                            position: Point3::new(last.position.x, last.position.y, params.safe_z.max(last.position.z)),
                            orientation: last.orientation,
                            feed_rate: 0.0,
                            move_type: MoveType::Retract,
                        });
                    }
                    cutting = false;
                }
                continue;
            }

            let c0 = axis_val(&a.position, params.axis);
            let c1 = axis_val(&b.position, params.axis);
            if let Some((t0, t1)) = clip_segment_to_slab(c0, c1, lo, hi) {
                has_cut = true;
                let entry_pt = lerp_pt(a, b, t0, MoveType::Linear, b.feed_rate);
                let exit_pt = lerp_pt(a, b, t1, b.move_type, b.feed_rate);
                if !cutting || t0 > 1e-6 {
                    if cutting {
                        tile_tp.finish_pass(pass_start);
                        if let Some(last) = tile_tp.points.last().cloned() {
                            tile_tp.points.push(ToolpathPoint {
                                position: Point3::new(last.position.x, last.position.y, params.safe_z.max(last.position.z)),
                                orientation: last.orientation,
                                feed_rate: 0.0,
                                move_type: MoveType::Retract,
                            });
                        }
                    }
                    tile_tp.points.push(ToolpathPoint {
                        position: Point3::new(
                            entry_pt.position.x,
                            entry_pt.position.y,
                            params.safe_z.max(entry_pt.position.z + 1.0),
                        ),
                        orientation: entry_pt.orientation,
                        feed_rate: 0.0,
                        move_type: MoveType::Rapid,
                    });
                    pass_start = tile_tp.points.len();
                    tile_tp.points.push(ToolpathPoint {
                        move_type: MoveType::LeadIn,
                        ..entry_pt
                    });
                }
                tile_tp.points.push(exit_pt);
                cutting = t1 >= 1.0 - 1e-6;
                if !cutting {
                    tile_tp.finish_pass(pass_start);
                    if let Some(last) = tile_tp.points.last().cloned() {
                        tile_tp.points.push(ToolpathPoint {
                            position: Point3::new(last.position.x, last.position.y, params.safe_z.max(last.position.z)),
                            orientation: last.orientation,
                            feed_rate: 0.0,
                            move_type: MoveType::Retract,
                        });
                    }
                }
            } else if cutting {
                tile_tp.finish_pass(pass_start);
                if let Some(last) = tile_tp.points.last().cloned() {
                    tile_tp.points.push(ToolpathPoint {
                        position: Point3::new(last.position.x, last.position.y, params.safe_z.max(last.position.z)),
                        orientation: last.orientation,
                        feed_rate: 0.0,
                        move_type: MoveType::Retract,
                    });
                }
                cutting = false;
            }
        }

        if cutting {
            tile_tp.finish_pass(pass_start);
            if let Some(last) = tile_tp.points.last().cloned() {
                tile_tp.points.push(ToolpathPoint {
                    position: Point3::new(last.position.x, last.position.y, params.safe_z.max(last.position.z)),
                    orientation: last.orientation,
                    feed_rate: 0.0,
                    move_type: MoveType::Retract,
                });
            }
        }

        if has_cut && !tile_tp.points.is_empty() {
            if params.reset_tile_origin {
                for pt in &mut tile_tp.points {
                    match params.axis {
                        TileAxis::AlongX => pt.position.x -= lo,
                        TileAxis::AlongY => pt.position.y -= lo,
                    }
                }
            }
            tiles.push(ToolpathTile {
                tile_index: tiles.len(),
                range_min_mm: lo,
                range_max_mm: hi,
                toolpath: tile_tp,
            });
        }
    }

    ensure!(!tiles.is_empty(), "No cutting moves intersected any tile");
    Ok(tiles)
}

/// Merge multiple compatible single-tool fixed-axis toolpaths into one optimized
/// toolpath. Independent blocks are grouped by exact cutting depth,
/// executed top-down so shallower passes always precede deeper passes, and
/// greedily ordered by nearest-neighbor XY distance to reduce rapid travel.
pub fn merge_and_optimize_toolpaths(paths: &[Toolpath], safe_z: f64) -> Result<Toolpath> {
    ensure!(!paths.is_empty(), "Cannot merge zero toolpaths");
    ensure!(safe_z.is_finite(), "safe_z must be finite");
    let first = &paths[0];
    ensure!(
        !matches!(first.operation, crate::OperationType::Tapping | crate::OperationType::ThreadMilling),
        "Cannot reorder tapping or thread milling cycles"
    );
    let tool_id = first.tool_id;
    let operation = first.operation;
    let process = first.process;
    let laser = first.laser;
    let ref_axis = first
        .points
        .iter()
        .find(|p| p.move_type.is_cutting())
        .map(|p| p.orientation)
        .unwrap_or_else(Vector3::z_axis);

    struct CutBlock {
        depth: f64,
        entry_xy: [f64; 2],
        exit_xy: [f64; 2],
        points: Vec<ToolpathPoint>,
    }

    let mut blocks = Vec::new();
    let mut clearance = safe_z;
    for tp in paths {
        ensure!(
            tp.partial_outline.is_none() && tp.projection_residual.is_none()
                && tp.rotary_clearance_z.is_none() && tp.tapping.is_none(),
            "Cannot discard partial, residual, index or tapping metadata"
        );
        ensure!(
            tp.tool_id == tool_id
                && tp.operation == operation
                && tp.process == process
                && tp.laser == laser,
            "All merged toolpaths must share tool_id, operation, process, and laser metadata"
        );
        ensure!(
            tp.points
                .iter()
                .all(|p| !matches!(p.move_type, MoveType::Dwell { .. })),
            "Cannot reorder toolpaths containing dwells"
        );
        ensure!(
            tp.points
                .iter()
                .all(|p| p.orientation == Vector3::z_axis() && p.position.iter().all(|v| v.is_finite())),
            "Rebuilt Z approaches require finite coordinates and a fixed +Z tool axis"
        );

        let mut cur: Vec<ToolpathPoint> = Vec::new();
        for (i, pt) in tp.points.iter().enumerate() {
            clearance = clearance.max(if pt.move_type.is_cutting() {
                pt.position.z + 1.
            } else {
                pt.position.z
            });
            if pt.move_type.is_cutting() {
                if cur.is_empty() {
                    ensure!(i > 0 && tp.points[i-1].position.xy() == pt.position.xy()
                        && tp.points[i-1].position.z >= pt.position.z,
                        "Cannot replace an unknown, rising or diagonal approach with a plunge");
                }
                cur.push(pt.clone());
            } else if !cur.is_empty() {
                ensure!(tp.points[i-1].position.xy() == pt.position.xy()
                    && tp.points[i-1].position.z <= pt.position.z,
                    "Cannot replace a diagonal or descending exit with a retract");
                let min_z = cur
                    .iter()
                    .map(|p| p.position.z)
                    .fold(f64::INFINITY, f64::min);
                let e0 = cur.first().unwrap().position;
                let e1 = cur.last().unwrap().position;
                blocks.push(CutBlock {
                    depth: min_z,
                    entry_xy: [e0.x, e0.y],
                    exit_xy: [e1.x, e1.y],
                    points: std::mem::take(&mut cur),
                });
            }
        }
        if !cur.is_empty() {
            let min_z = cur
                .iter()
                .map(|p| p.position.z)
                .fold(f64::INFINITY, f64::min);
            let e0 = cur.first().unwrap().position;
            let e1 = cur.last().unwrap().position;
            blocks.push(CutBlock {
                depth: min_z,
                entry_xy: [e0.x, e0.y],
                exit_xy: [e1.x, e1.y],
                points: cur,
            });
        }
    }
    ensure!(!blocks.is_empty(), "No cutting blocks found to merge");

    // Closed profiles can have hole-before-outer dependencies absent from
    // the point list. Leave their ordering to the profile planner.
    ensure!(operation != crate::OperationType::Contour || blocks.len() < 2 ||
        !blocks.iter().any(|b| b.points.len() > 2 && b.entry_xy == b.exit_xy),
        "Keep the original order of closed contours");
    let mut z_levels: Vec<f64> = blocks.iter().map(|b| b.depth).collect();
    z_levels.sort_unstable_by(|a, b| b.total_cmp(a));
    z_levels.dedup();

    let mut out = Toolpath::new(tool_id, operation, format!("Merged ({} paths)", paths.len()));
    out.process = process;
    out.laser = laser;
    let mut cur_xy = [0.0_f64, 0.0_f64];
    let mut used = vec![false; blocks.len()];

    for depth in z_levels {
        loop {
            let mut best: Option<(usize, f64)> = None;
            for (idx, b) in blocks.iter().enumerate() {
                if used[idx] || b.depth != depth {
                    continue;
                }
                let d = (b.entry_xy[0] - cur_xy[0]).hypot(b.entry_xy[1] - cur_xy[1]);
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((idx, d));
                }
            }
            let Some((pick, _)) = best else {
                break;
            };
            used[pick] = true;
            let block = &blocks[pick];
            out.points.push(ToolpathPoint {
                position: Point3::new(block.entry_xy[0], block.entry_xy[1], clearance),
                orientation: ref_axis,
                feed_rate: 0.0,
                move_type: MoveType::Rapid,
            });
            let pass_start = out.points.len();
            out.points.extend(block.points.iter().cloned());
            out.finish_pass(pass_start);
            out.points.push(ToolpathPoint {
                position: Point3::new(block.exit_xy[0], block.exit_xy[1], clearance),
                orientation: ref_axis,
                feed_rate: 0.0,
                move_type: MoveType::Retract,
            });
            cur_xy = block.exit_xy;
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{entity_bounds, Path2, VectorDocument};
    use crate::OperationType;

    #[test]
    fn multi_sheet_nesting_packs_without_overlap_and_spills_cleanly() {
        let mut doc = VectorDocument::default();
        for i in 0..5 {
            doc.add(
                format!("part_{i}"),
                vec![Path2::rectangle(0.0, 0.0, 80.0, 60.0).unwrap()],
            );
        }
        let settings = NestingSettings {
            sheet_width_mm: 200.0,
            sheet_height_mm: 160.0,
            margin_mm: 5.0,
            part_clearance_mm: 5.0,
            allow_rotations_deg: vec![0.0, 90.0],
            tolerance_mm: 0.05,
        };
        let report = nest_entities_on_sheets(&doc.entities, &settings).unwrap();
        assert!(report.unplaced_ids.is_empty());
        assert_eq!(report.placements.len(), 5);
        assert!(report.sheet_count >= 2, "expected spillover across >=2 small sheets");

        // Verify zero pairwise overlap on same sheet with clearance
        for i in 0..report.placements.len() {
            for j in (i + 1)..report.placements.len() {
                let a = &report.placements[i];
                let b = &report.placements[j];
                if a.sheet_index == b.sheet_index {
                    assert!(
                        boxes_disjoint(a.bounds, b.bounds, settings.part_clearance_mm - 1e-4),
                        "parts {i} and {j} violate clearance"
                    );
                }
            }
        }

        apply_nesting_to_entities(&mut doc.entities, &report, settings.sheet_width_mm, 20.0);
        for e in &doc.entities {
            let (lo, _) = entity_bounds(e, 0.05).unwrap();
            assert!(lo[0] >= 5.0 - 1e-4 && lo[1] >= 5.0 - 1e-4);
        }
    }

    #[test]
    fn two_sided_flip_is_exact_involution_for_vectors_and_toolpaths() {
        let mut doc = VectorDocument::default();
        doc.add("asym", vec![Path2::rectangle(10.0, 20.0, 15.0, 8.0).unwrap()]);
        let orig = entity_bounds(&doc.entities[0], 0.01).unwrap();
        two_sided_flip_entities(&mut doc.entities, FlipAxis::FlipAroundX, ([0.0, 0.0], [100.0, 80.0])).unwrap();
        let flipped = entity_bounds(&doc.entities[0], 0.01).unwrap();
        // Original Y [20, 28] flipped across Y=40 becomes [52, 60]
        assert!((flipped.0[1] - 52.0).abs() < 1e-6 && (flipped.1[1] - 60.0).abs() < 1e-6);

        two_sided_flip_entities(&mut doc.entities, FlipAxis::FlipAroundX, ([0.0, 0.0], [100.0, 80.0])).unwrap();
        let restored = entity_bounds(&doc.entities[0], 0.01).unwrap();
        assert!((restored.0[1] - orig.0[1]).abs() < 1e-6);

        let mut tp = Toolpath::new(1, OperationType::Contour, "sideA");
        tp.points.push(ToolpathPoint {
            position: Point3::new(10.0, 20.0, 15.0),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        let flip_tp = two_sided_flip_toolpath(
            &tp,
            FlipAxis::FlipAroundY,
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(100.0, 80.0, 20.0),
        )
        .unwrap();
        assert!((flip_tp.points[0].position.x - 90.0).abs() < 1e-6);
        assert!((flip_tp.points[0].position.z - 5.0).abs() < 1e-6);
        assert!((flip_tp.points[0].orientation.z + 1.0).abs() < 1e-6);
    }

    #[test]
    fn toolpath_tiling_clips_segments_and_resets_tile_origin() {
        let mut tp = Toolpath::new(1, OperationType::Contour, "long_line");
        tp.points.push(ToolpathPoint::rapid(Point3::new(0.0, 5.0, 15.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(0.0, 5.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 600.0,
            move_type: MoveType::LeadIn,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(250.0, 5.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 600.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(250.0, 5.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 0.0,
            move_type: MoveType::Dwell { milliseconds: 1250 },
        });
        tp.points.push(ToolpathPoint::retract(Point3::new(250.0, 5.0, 15.0)));

        let tiles = tile_toolpath(
            &tp,
            &TilingParams {
                axis: TileAxis::AlongX,
                tile_size_mm: 100.0,
                overlap_mm: 0.0,
                origin_mm: 0.0,
                safe_z: 15.0,
                reset_tile_origin: true,
            },
        )
        .unwrap();

        assert_eq!(tiles.len(), 3);
        for tile in &tiles {
            tile.toolpath.validate_dwells().unwrap();
            assert!(tile.toolpath.machining_passes().is_some());
            for pt in &tile.toolpath.points {
                assert!(
                    pt.position.x >= -1e-6 && pt.position.x <= 100.0 + 1e-6,
                    "tile {} X out of range [0, 100]: {}",
                    tile.tile_index,
                    pt.position.x
                );
            }
        }
        let last_tile_max_x = tiles[2]
            .toolpath
            .points
            .iter()
            .map(|p| p.position.x)
            .fold(0.0_f64, f64::max);
        assert!((last_tile_max_x - 50.0).abs() < 1e-6);
        assert_eq!(
            tiles.iter().map(|tile| {
                tile.toolpath.points.iter()
                    .filter(|point| matches!(point.move_type, MoveType::Dwell { milliseconds: 1250 }))
                    .count()
            }).collect::<Vec<_>>(),
            [0, 0, 1]
        );
    }

    #[test]
    fn small_part_nests_inside_hole_of_larger_frame_on_same_sheet() {
        let mut doc = VectorDocument::default();
        let outer = Path2::rectangle(0.0, 0.0, 100.0, 100.0).unwrap();
        let hole = Path2::rectangle(25.0, 25.0, 50.0, 50.0).unwrap();
        let frame_id = doc.add("Frame", vec![outer, hole]);
        let insert_id = doc.add("Insert", vec![Path2::rectangle(0.0, 0.0, 20.0, 20.0).unwrap()]);
        // Usable sheet = 110 x 110 (120 - 2*5). Side-by-side (100+4+20=124) does NOT fit,
        // so both parts can share 1 sheet ONLY if the insert nests inside the frame's hole!
        let report = nest_entities_on_sheets(
            &doc.entities,
            &NestingSettings {
                sheet_width_mm: 120.0,
                sheet_height_mm: 120.0,
                margin_mm: 5.0,
                part_clearance_mm: 4.0,
                allow_rotations_deg: vec![0.0],
                tolerance_mm: 0.05,
            },
        )
        .unwrap();
        assert_eq!(report.sheet_count, 1, "expected insert nested inside frame hole");
        assert!(report.unplaced_ids.is_empty());
        let p_frame = report.placements.iter().find(|p| p.entity_id == frame_id).unwrap();
        let p_ins = report.placements.iter().find(|p| p.entity_id == insert_id).unwrap();
        // Frame sits at [5..105], its hole at [30..80]; insert must keep >= 4 mm clearance inside [34..76]
        assert!(p_frame.bounds.0[0] >= 4.99 && p_frame.bounds.1[0] <= 105.01);
        assert!(
            p_ins.bounds.0[0] >= 33.9 && p_ins.bounds.1[0] <= 76.1,
            "insert X bounds {:?} violate hole clearance",
            p_ins.bounds
        );
        assert!(
            p_ins.bounds.0[1] >= 33.9 && p_ins.bounds.1[1] <= 76.1,
            "insert Y bounds {:?} violate hole clearance",
            p_ins.bounds
        );
    }

    #[test]
    fn merge_rejects_lost_entry_and_partial_outline_metadata() {
        let mut path = Toolpath::new(1, OperationType::Contour, "ramp");
        path.points.push(ToolpathPoint::rapid(Point3::new(0.,0.,12.)));
        path.points.push(ToolpathPoint {
            position: Point3::new(3.,0.,-1.), orientation: Vector3::z_axis(),
            feed_rate: 120., move_type: MoveType::LeadIn,
        });
        path.points.push(ToolpathPoint::retract(Point3::new(3.,0.,12.)));
        assert!(merge_and_optimize_toolpaths(&[path.clone()],12.).is_err());
        path.points[0].position.x = 3.;
        let merged = merge_and_optimize_toolpaths(&[path.clone()],5.).unwrap();
        assert_eq!(merged.points[0].position.z,12.);
        path.partial_outline = Some(crate::toolpath::PartialOutline { top_mm2: 1., floor_mm2: 0. });
        assert!(merge_and_optimize_toolpaths(&[path],12.).is_err());
    }

    #[test]
    fn merge_and_optimize_toolpaths_reduces_rapids_and_preserves_z_order() {
        let make_line = |name: &str, x0: f64, x1: f64, z: f64| -> Toolpath {
            let mut tp = Toolpath::new(1, OperationType::Contour, name);
            tp.points.push(ToolpathPoint::rapid(Point3::new(x0, 0.0, 10.0)));
            tp.points.push(ToolpathPoint {
                position: Point3::new(x0, 0.0, z),
                orientation: Vector3::z_axis(),
                feed_rate: 500.0,
                move_type: MoveType::LeadIn,
            });
            tp.points.push(ToolpathPoint {
                position: Point3::new(x1, 0.0, z),
                orientation: Vector3::z_axis(),
                feed_rate: 500.0,
                move_type: MoveType::Linear,
            });
            tp.finish_pass(1);
            tp.points.push(ToolpathPoint::retract(Point3::new(x1, 0.0, 10.0)));
            tp
        };
        // Unordered: far block first, deep block middle, near shallow block last.
        let p_far = make_line("far", 100.0, 110.0, -1.0);
        let p_deep = make_line("deep", 2.0, 8.0, -1.01);
        let p_near = make_line("near", 1.0, 9.0, -1.0);
        let merged = merge_and_optimize_toolpaths(&[p_far, p_deep, p_near], 10.0).unwrap();
        let spans = merged.machining_passes().unwrap();
        assert_eq!(spans.len(), 3);
        let order: Vec<(f64, f64)> = spans
            .iter()
            .map(|s| {
                let pt = &merged.points[s.moves.start];
                (pt.position.x, pt.position.z)
            })
            .collect();
        // Even a 0.01 mm difference must prevent taking the nearer deep pass first.
        assert_eq!(order, vec![(1.0, -1.0), (100.0, -1.0), (2.0, -1.01)]);
    }

    #[test]
    fn registration_dowels_are_invariant_under_two_sided_flip_and_asymmetric_in_plane() {
        let bounds = ([-60.0, -40.0], [60.0, 40.0]);
        for axis in [FlipAxis::FlipAroundX, FlipAxis::FlipAroundY] {
            let cfg = DowelPinConfig {
                diameter_mm: 6.0,
                margin_mm: 10.0,
                asymmetric: true,
                axis,
            };
            let paths = generate_registration_dowels(bounds, &cfg).unwrap();
            assert_eq!(paths.len(), 4);
            let center_of = |p: &crate::geometry2d::Path2| -> Point2 {
                let pts = p.flatten(0.1, Affine2::default()).unwrap();
                let mut sx = 0.0;
                let mut sy = 0.0;
                for pt in &pts {
                    sx += pt[0];
                    sy += pt[1];
                }
                [sx / pts.len() as f64, sy / pts.len() as f64]
            };
            let orig_centers: Vec<Point2> = paths.iter().map(center_of).collect();
            let mut entity = VectorEntity {
                id: "dowels".into(),
                name: "Dowels".into(),
                layer_id: "default".into(),
                paths,
                transform: Affine2::default(),
                revision: 0,
                fill_rule: Default::default(),
                source_image_id: None,
                source_trace: None,
                source_text: None,
            };
            two_sided_flip_entities(std::slice::from_mut(&mut entity), axis, bounds).unwrap();
            for p in &entity.paths {
                let moved = entity.transform.apply(center_of(p));
                assert!(
                    orig_centers
                        .iter()
                        .any(|c| (c[0] - moved[0]).hypot(c[1] - moved[1]) < 1e-6),
                    "flipped dowel {moved:?} missed original centers {orig_centers:?}"
                );
            }
            // Double-flipping a toolpath restores exact XYZ coordinates.
            let mut tp = Toolpath::new(1, OperationType::Contour, "flip_rt");
            tp.points.push(ToolpathPoint::rapid(Point3::new(12.5, -7.25, 4.0)));
            let f1 = two_sided_flip_toolpath(
                &tp,
                axis,
                Point3::new(-60.0, -40.0, -10.0),
                Point3::new(60.0, 40.0, 10.0),
            )
            .unwrap();
            let f2 = two_sided_flip_toolpath(
                &f1,
                axis,
                Point3::new(-60.0, -40.0, -10.0),
                Point3::new(60.0, 40.0, 10.0),
            )
            .unwrap();
            assert!((f2.points[0].position - tp.points[0].position).norm() < 1e-9);
        }
    }
}
