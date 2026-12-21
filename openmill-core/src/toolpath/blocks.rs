//! Geometry-preserving editing of cutting blocks and their clearance moves.
//! Rebuilding links requires a fixed tool axis. Changing-axis paths must use
//! the machine-aware multi-axis planner instead of guessing rotary clearance.
use anyhow::{ensure, Context, Result};
use nalgebra::{Point3, Unit, Vector3};
use parry3d::bounding_volume::Aabb;

use super::types::MachiningSpan;
use super::{MoveType, Toolpath, ToolpathPoint};
use crate::strategies::{CutDirection, SpringPass, ZRange};

const EPS: f64 = 1e-8;
const MAX_POINTS: usize = 2_000_000;

#[derive(Clone)]
struct CutPoint {
    point: ToolpathPoint,
    pass: Option<usize>,
}

pub(crate) fn is_cut(kind: MoveType) -> bool {
    kind.is_cutting()
}

pub(crate) fn validate_range(range: &ZRange) -> Result<()> {
    ensure!(
        range
            .top_mm
            .into_iter()
            .chain(range.bottom_mm)
            .all(f64::is_finite),
        "Z limits must be finite"
    );
    if let (Some(bottom), Some(top)) = (range.bottom_mm, range.top_mm) {
        ensure!(bottom <= top, "Bottom Z must not exceed top Z");
    }
    Ok(())
}

pub(crate) fn stock_clearance(path: &Toolpath, stock: &Aabb, gap: f64) -> Result<Option<f64>> {
    ensure!(
        gap.is_finite() && gap > 0.,
        "Clearance above stock must be finite and positive"
    );
    ensure!(
        (0..3).all(|axis| stock.mins[axis].is_finite()
            && stock.maxs[axis].is_finite()
            && stock.mins[axis] <= stock.maxs[axis]),
        "Invalid stock bounds"
    );
    let Some(first) = path.points.iter().find(|p| is_cut(p.move_type)) else {
        return Ok(None);
    };
    let axis = first.orientation;
    let mut plane = f64::NEG_INFINITY;
    for x in [stock.mins.x, stock.maxs.x] {
        for y in [stock.mins.y, stock.maxs.y] {
            for z in [stock.mins.z, stock.maxs.z] {
                plane = plane.max(axis.dot(&Vector3::new(x as f64, y as f64, z as f64)));
            }
        }
    }
    Ok(Some(plane + gap))
}

/// Transactional: an invalid parameter or unsupported tool-axis change leaves
/// the original path intact. `minimum_plane` is measured along the tool axis.
pub(crate) fn transform_blocks(
    path: &mut Toolpath,
    direction: CutDirection,
    range: &ZRange,
    spring: &SpringPass,
    minimum_plane: Option<f64>,
) -> Result<()> {
    transform_blocks_impl(path, direction, range, spring, minimum_plane, false)
}

pub(crate) fn relink_fixed(path: &mut Toolpath) -> Result<()> {
    transform_blocks_impl(
        path,
        CutDirection::Climb,
        &ZRange::default(),
        &SpringPass::default(),
        None,
        true,
    )
}

fn transform_blocks_impl(
    path: &mut Toolpath,
    direction: CutDirection,
    range: &ZRange,
    spring: &SpringPass,
    minimum_plane: Option<f64>,
    force: bool,
) -> Result<()> {
    validate_range(range)?;
    if spring.enabled {
        ensure!(
            spring.feed_fraction.is_finite()
                && spring.feed_fraction > 0.
                && spring.feed_fraction <= 1.,
            "Spring feed fraction must be in (0, 1]"
        );
    }
    let inside = |z: f64| {
        range.bottom_mm.is_none_or(|v| z >= v - EPS) && range.top_mm.is_none_or(|v| z <= v + EPS)
    };
    let needs_clip = range.is_active()
        && path
            .points
            .iter()
            .any(|p| is_cut(p.move_type) && !inside(p.position.z));
    if !force && direction != CutDirection::Conventional && !needs_clip && !spring.enabled {
        return Ok(());
    }
    ensure!(
        path.points
            .iter()
            .all(|p| !matches!(p.move_type, MoveType::Dwell { .. })),
        "Direction, Z-range and link transforms cannot rebuild a drilling cycle with dwells"
    );
    let Some(first) = path.points.iter().find(|p| is_cut(p.move_type)) else {
        return Ok(());
    };
    let axis = first.orientation;
    ensure!(
        minimum_plane.is_none_or(f64::is_finite),
        "Invalid clearance plane"
    );
    ensure!(
        axis.iter().all(|v| v.is_finite()) && (axis.norm_squared() - 1.).abs() < EPS,
        "Invalid tool axis"
    );
    let mut plane = minimum_plane.unwrap_or(f64::NEG_INFINITY);
    let mut cut_top = f64::NEG_INFINITY;
    for p in &path.points {
        ensure!(
            p.position.coords.iter().all(|v| v.is_finite()) && p.feed_rate.is_finite(),
            "Path contains non-finite coordinates or feeds"
        );
        ensure!((p.orientation.as_ref()-axis.as_ref()).norm() < EPS,
            "Direction/Z/spring transforms with a changing tool axis require the multi-axis link planner");
        if is_cut(p.move_type) {
            ensure!(p.feed_rate > 0., "Cutting feed must be positive");
            cut_top = cut_top.max(axis.dot(&p.position.coords));
        } else {
            plane = plane.max(axis.dot(&p.position.coords));
        }
    }
    ensure!(
        plane.is_finite() && plane + EPS >= cut_top,
        "Cannot rebuild cutting links without a clearance plane above all cuts"
    );
    let mut blocks = Vec::new();
    let mut block: Vec<CutPoint> = Vec::new();
    let pass_metadata = path.machining_passes();
    let mut spans = pass_metadata.unwrap_or(&[]).iter().peekable();
    for (index, p) in path.points.iter().enumerate() {
        while spans.peek().is_some_and(|span| span.moves.end <= index) {
            spans.next();
        }
        if is_cut(p.move_type) {
            let pass = spans
                .peek()
                .filter(|span| span.moves.contains(&index))
                .map(|span| span.number);
            if direction == CutDirection::Conventional {
                if let Some(previous) = block.last().filter(|previous| {
                    previous.pass.is_some()
                        && previous.pass != pass
                        && (pass.is_some() || p.move_type == MoveType::LeadIn)
                }) {
                    // Reverse each planned pass in its original depth order.
                    // A shared endpoint anchors the next pass's first edge.
                    let anchor = pass.is_some().then(|| previous.point.clone());
                    blocks.push(std::mem::take(&mut block));
                    if let Some(point) = anchor {
                        block.push(CutPoint { point, pass: None });
                    }
                }
            }
            block.push(CutPoint {
                point: p.clone(),
                pass,
            });
        } else if !block.is_empty() {
            blocks.push(std::mem::take(&mut block));
        }
    }
    if !block.is_empty() {
        blocks.push(block);
    }
    let mut pieces = Vec::new();
    for mut block in blocks {
        let entry_feed = if block[0].point.move_type == MoveType::LeadIn {
            block[0].point.feed_rate
        } else {
            block[0].point.feed_rate * 0.5
        };
        if direction == CutDirection::Conventional {
            let source = block.clone();
            block.reverse();
            let n = block.len();
            block[0].pass = source[0].pass;
            for (i, p) in block.iter_mut().enumerate().skip(1) {
                // Move metadata belongs to the incoming edge, not the vertex.
                let edge = &source[n - i];
                p.pass = edge.pass;
                p.point.feed_rate = edge.point.feed_rate;
                p.point.move_type = match edge.point.move_type {
                    MoveType::LeadIn => MoveType::LeadOut,
                    MoveType::LeadOut => MoveType::LeadIn,
                    other => other,
                };
            }
        }
        let clipped = if needs_clip {
            clip_block(&block, range)
        } else {
            vec![block]
        };
        for piece in clipped {
            if !piece.is_empty() {
                pieces.push((piece, entry_feed));
            }
        }
    }
    if spring.enabled {
        if let Some((last, entry)) = pieces.last().cloned() {
            let mut copy = last;
            let offset = pass_metadata
                .unwrap_or(&[])
                .iter()
                .map(|span| span.number)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .context("Invalid machining pass number")?;
            for p in &mut copy {
                p.point.feed_rate *= spring.feed_fraction;
                if let Some(pass) = p.pass {
                    p.pass = Some(
                        pass.checked_add(offset)
                            .context("Invalid machining pass number")?,
                    );
                }
            }
            pieces.push((copy, entry * spring.feed_fraction));
        }
    }
    let mut output = Vec::new();
    let mut machining_passes: Vec<MachiningSpan> = Vec::new();
    for (mut piece, entry_feed) in pieces {
        ensure!(
            output.len() + piece.len() + 2 <= MAX_POINTS,
            "Transformed path exceeds point limit"
        );
        let first = piece.first().context("Empty cutting block")?;
        output.push(clearance_point(&first.point, axis, plane, MoveType::Rapid));
        piece[0].point.move_type = MoveType::LeadIn;
        piece[0].point.feed_rate = entry_feed;
        let last = piece.last().unwrap().point.clone();
        for cut in piece {
            let index = output.len();
            if let Some(number) = cut.pass {
                match machining_passes.last_mut() {
                    Some(span) if span.number == number && span.moves.end == index => {
                        span.moves.end += 1
                    }
                    _ => machining_passes.push(MachiningSpan {
                        moves: index..index + 1,
                        number,
                    }),
                }
            }
            output.push(cut.point);
        }
        output.push(clearance_point(&last, axis, plane, MoveType::Retract));
    }
    path.machining_passes = pass_metadata.map(|_| machining_passes);
    path.points = output;
    Ok(())
}

fn clearance_point(
    p: &ToolpathPoint,
    axis: Unit<Vector3<f64>>,
    plane: f64,
    kind: MoveType,
) -> ToolpathPoint {
    ToolpathPoint {
        position: Point3::from(
            p.position.coords + axis.into_inner() * (plane - axis.dot(&p.position.coords)),
        ),
        orientation: axis,
        feed_rate: 0.,
        move_type: kind,
    }
}

fn clip_block(block: &[CutPoint], range: &ZRange) -> Vec<Vec<CutPoint>> {
    let low = range.bottom_mm.unwrap_or(f64::NEG_INFINITY);
    let high = range.top_mm.unwrap_or(f64::INFINITY);
    if block.len() == 1 {
        return if block[0].point.position.z >= low - EPS && block[0].point.position.z <= high + EPS
        {
            vec![block.to_vec()]
        } else {
            vec![]
        };
    }
    let mut pieces = Vec::new();
    let mut piece: Vec<CutPoint> = Vec::new();
    for (index, w) in block.windows(2).enumerate() {
        let a = &w[0].point;
        let b = &w[1].point;
        let dz = b.position.z - a.position.z;
        let interval = if dz.abs() < EPS {
            if a.position.z >= low - EPS && a.position.z <= high + EPS {
                Some((0., 1.))
            } else {
                None
            }
        } else {
            let u = (low - a.position.z) / dz;
            let v = (high - a.position.z) / dz;
            let enter = u.min(v).max(0.);
            let exit = u.max(v).min(1.);
            (enter <= exit).then_some((enter, exit))
        };
        let Some((enter, exit)) = interval else {
            if !piece.is_empty() {
                pieces.push(std::mem::take(&mut piece));
            }
            continue;
        };
        let interpolate = |t: f64| ToolpathPoint {
            position: a.position + (b.position - a.position) * t,
            orientation: a.orientation,
            feed_rate: b.feed_rate,
            move_type: b.move_type,
        };
        let start = interpolate(enter);
        let end = interpolate(exit);
        if piece
            .last()
            .is_some_and(|last| (last.point.position - start.position).norm() > EPS)
        {
            pieces.push(std::mem::take(&mut piece));
        }
        if piece.is_empty() {
            let pass = (index == 0 && enter == 0.).then_some(w[0].pass).flatten();
            piece.push(CutPoint { point: start, pass });
        }
        if piece
            .last()
            .is_none_or(|last| (last.point.position - end.position).norm() > EPS)
        {
            piece.push(CutPoint {
                point: end,
                pass: w[1].pass,
            });
        }
        if exit < 1. - EPS {
            pieces.push(std::mem::take(&mut piece));
        }
    }
    if !piece.is_empty() {
        pieces.push(piece);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OperationType;
    fn point(x: f64, z: f64, kind: MoveType, feed: f64) -> ToolpathPoint {
        ToolpathPoint {
            position: Point3::new(x, 0., z),
            orientation: Vector3::z_axis(),
            feed_rate: feed,
            move_type: kind,
        }
    }
    fn path(cuts: Vec<ToolpathPoint>) -> Toolpath {
        let mut p = Toolpath::new(1, OperationType::Contour, "fixture");
        p.points.push(point(0., 10., MoveType::Rapid, 0.));
        p.points.extend(cuts);
        p.points.push(point(20., 10., MoveType::Retract, 0.));
        p
    }

    #[test]
    fn clipping_keeps_pass_identity_across_retracts_and_counts_the_spring_copy() {
        let mut p = path(vec![
            point(0., -1., MoveType::LeadIn, 100.),
            point(5., -1., MoveType::Linear, 300.),
            point(10., 2., MoveType::Linear, 600.),
            point(15., -1., MoveType::Linear, 300.),
            point(20., -1., MoveType::Linear, 600.),
        ]);
        let retract = p.points.pop().unwrap();
        p.finish_pass(2);
        p.points.push(retract);
        transform_blocks(
            &mut p,
            CutDirection::Conventional,
            &ZRange {
                top_mm: Some(0.),
                ..Default::default()
            },
            &SpringPass {
                enabled: true,
                feed_fraction: 0.5,
            },
            None,
        )
        .unwrap();
        let spans = p.machining_passes().unwrap();
        assert_eq!(
            spans.iter().map(|span| span.number).collect::<Vec<_>>(),
            [0, 0, 1]
        );
        assert!(spans.iter().all(|span| p.points[span.moves.clone()]
            .iter()
            .all(|point| point.move_type.is_cutting() && point.position.z <= 0.)));
    }

    #[test]
    fn reversing_closed_passes_keeps_shallow_layers_first() {
        let mut p = Toolpath::new(1, OperationType::Contour, "Three closed passes");
        p.points.push(point(0., 10., MoveType::Rapid, 0.));
        for z in [-1., -2., -3.] {
            p.points.push(point(0., z, MoveType::LeadIn, 100.));
            let first_edge = p.points.len();
            p.points.extend([
                point(3., z, MoveType::Linear, 300.),
                point(9., z, MoveType::Linear, 300.),
                point(0., z, MoveType::Linear, 300.),
            ]);
            p.finish_pass(first_edge);
        }
        p.points.push(point(0., 10., MoveType::Retract, 0.));
        transform_blocks(
            &mut p,
            CutDirection::Conventional,
            &ZRange {
                bottom_mm: Some(-2.5),
                ..Default::default()
            },
            &SpringPass::default(),
            None,
        )
        .unwrap();
        let entries = p
            .points
            .iter()
            .filter(|pt| pt.move_type == MoveType::LeadIn)
            .map(|pt| pt.position.z)
            .collect::<Vec<_>>();
        assert_eq!(entries, [-1., -2.]);
        let spans = p.machining_passes().unwrap();
        assert_eq!(
            spans.iter().map(|span| span.number).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(p.points[spans[0].moves.start].position.x, 9.0);
    }
    #[test]
    fn reversed_cut_has_vertical_links_and_edge_feeds() {
        let mut p = path(vec![
            point(0., 0., MoveType::LeadIn, 100.),
            point(10., 0., MoveType::Linear, 300.),
            point(20., 0., MoveType::Linear, 600.),
        ]);
        transform_blocks(
            &mut p,
            CutDirection::Conventional,
            &ZRange::default(),
            &SpringPass::default(),
            None,
        )
        .unwrap();
        assert_eq!(p.points[0].position.x, 20.);
        assert_eq!(p.points[1].feed_rate, 100.);
        assert_eq!(p.points[2].feed_rate, 600.);
        assert_eq!(p.points[3].feed_rate, 300.);
        assert_eq!(p.points.last().unwrap().position, Point3::new(0., 0., 10.));
    }
    #[test]
    fn clipping_inserts_intersections_and_separates_excursions() {
        let mut p = path(vec![
            point(0., 0., MoveType::LeadIn, 100.),
            point(5., -10., MoveType::Linear, 400.),
            point(10., 0., MoveType::Linear, 500.),
        ]);
        transform_blocks(
            &mut p,
            CutDirection::Climb,
            &ZRange {
                bottom_mm: Some(-5.),
                top_mm: None,
            },
            &SpringPass::default(),
            None,
        )
        .unwrap();
        let cuts: Vec<_> = p.points.iter().filter(|q| is_cut(q.move_type)).collect();
        assert_eq!(cuts.len(), 4);
        assert_eq!(cuts[1].position, Point3::new(2.5, 0., -5.));
        assert_eq!(cuts[2].position, Point3::new(7.5, 0., -5.));
        assert_eq!(
            p.points
                .iter()
                .filter(|p| p.move_type == MoveType::Rapid)
                .count(),
            2
        );
        for pair in p.points.windows(2) {
            if pair[1].move_type == MoveType::Retract || pair[1].move_type == MoveType::LeadIn {
                assert!((pair[0].position.x - pair[1].position.x).abs() < EPS);
            }
        }
    }
    #[test]
    fn segment_with_both_endpoints_outside_is_clipped() {
        let mut p = path(vec![
            point(0., 5., MoveType::LeadIn, 100.),
            point(10., -10., MoveType::Linear, 400.),
        ]);
        transform_blocks(
            &mut p,
            CutDirection::Climb,
            &ZRange {
                bottom_mm: Some(-5.),
                top_mm: Some(0.),
            },
            &SpringPass::default(),
            None,
        )
        .unwrap();
        assert!((p.points[1].position.x - 10. / 3.).abs() < EPS);
        assert_eq!(p.points[1].position.z, 0.);
        assert_eq!(p.points[2].position.z, -5.);
    }
    #[test]
    fn changing_axis_fails_atomically_and_invalid_range_is_rejected() {
        let mut p = path(vec![
            point(0., 0., MoveType::Linear, 400.),
            point(10., 0., MoveType::Linear, 400.),
        ]);
        p.points[2].orientation = Unit::new_normalize(Vector3::new(0., 1., 1.));
        let before = serde_json::to_vec(&p).unwrap();
        assert!(transform_blocks(
            &mut p,
            CutDirection::Conventional,
            &ZRange::default(),
            &SpringPass::default(),
            None
        )
        .is_err());
        assert_eq!(before, serde_json::to_vec(&p).unwrap());
        assert!(validate_range(&ZRange {
            bottom_mm: Some(5.),
            top_mm: Some(0.)
        })
        .is_err());
    }
}
