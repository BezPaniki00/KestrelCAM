//! Convert fixed-axis toolpaths into conservative, guaranteed linear sweeps.
//! These are not an audit of actual NC, tool changes, collisions or gouges.
use super::{contact::BottomProfile, residual_witness::ResidualSweep};
use crate::{MoveType, Tool, Toolpath};
use anyhow::{ensure, Result};
use nalgebra::Vector3;
use std::collections::HashMap;

/// Extract all within-path motions, using each path's actual cutter profile.
/// Path starts and ends must be above the original stock: unmodelled links
/// between them are then wholly above stock for any independent-axis G0.
/// Every rapid inside stock must be axial; otherwise its actual G0 path is not
/// guaranteed to be the straight line used by material coverage. Inputs must
/// include every physical cutting path and be executed in order. Machine and
/// postprocessor must implement lead moves as G1 and tool changes/initial and
/// final movements must stay above stock; these assumptions are not verified.
pub fn trace_fixed_axis_paths(
    paths: &[Toolpath],
    tools: &[Tool],
    stock_top: f64,
    max_moves: usize,
) -> Result<Vec<ResidualSweep>> {
    ensure!(
        stock_top.is_finite() && stock_top.abs() <= 1e8 && max_moves > 0,
        "Invalid stock top or trace budget"
    );
    ensure!(!paths.is_empty(), "No paths to trace");
    let mut profiles = HashMap::new();
    for tool in tools {
        ensure!(!profiles.contains_key(&tool.id), "Duplicate tool identity");
        profiles.insert(tool.id, BottomProfile::from_tool(tool)?);
    }
    let mut moves = Vec::new();
    for path in paths {
        let profile = *profiles
            .get(&path.tool_id)
            .ok_or_else(|| anyhow::anyhow!("Missing tool T{}", path.tool_id))?;
        ensure!(
            path.points.len() >= 2
                && path.points[0].move_type == MoveType::Rapid
                && path
                    .points
                    .last()
                    .is_some_and(|p| p.move_type == MoveType::Retract)
                && path.points[0].position.z > stock_top
                && path.points.last().unwrap().position.z > stock_top,
            "Path requires a rapid start and retract above stock"
        );
        for point in &path.points {
            ensure!(
                point
                    .position
                    .coords
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1e8)
                    && point.orientation.as_ref() == &Vector3::z(),
                "Trace requires finite coordinates and fixed +Z"
            );
            if matches!(
                point.move_type,
                MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut
            ) {
                ensure!(
                    point.feed_rate.is_finite() && point.feed_rate > 0.,
                    "Invalid cutting feed"
                );
            }
        }
        for edge in path.points.windows(2) {
            if !edge[1].move_type.is_cutting() {
                ensure!(
                    edge[0].position.xy() == edge[1].position.xy()
                        || (edge[0].position.z > stock_top && edge[1].position.z > stock_top),
                    "Non-axial rapid near stock is not a guaranteed linear sweep"
                );
                // Above-stock rapid ordering is arbitrary and removes no stock.
                if edge[0].position.z > stock_top && edge[1].position.z > stock_top {
                    continue;
                }
            }
            ensure!(moves.len() < max_moves, "Trace exceeds move budget");
            moves.push(ResidualSweep {
                start: edge[0].position,
                end: edge[1].position,
                profile,
            });
        }
    }
    Ok(moves)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OperationType, ToolpathPoint};
    use nalgebra::Point3;

    fn path(id: u32) -> Toolpath {
        let mut path = Toolpath::new(id, OperationType::Finishing, "test");
        path.points = vec![
            ToolpathPoint::rapid(Point3::new(0., 0., 5.)),
            ToolpathPoint {
                position: Point3::new(0., 0., -1.),
                orientation: Vector3::z_axis(),
                feed_rate: 100.,
                move_type: MoveType::LeadIn,
            },
            ToolpathPoint {
                position: Point3::new(1., 0., -1.),
                orientation: Vector3::z_axis(),
                feed_rate: 200.,
                move_type: MoveType::Linear,
            },
            ToolpathPoint::retract(Point3::new(1., 0., 5.)),
        ];
        path
    }
    #[test]
    fn preserves_two_tool_profiles_and_rejects_unreliable_motion() {
        let tools = [
            Tool::flat_end(1, "small", 2., 5.),
            Tool::flat_end(2, "large", 4., 5.),
        ];
        let paths = [path(1), path(2)];
        let trace = trace_fixed_axis_paths(&paths, &tools, 0., 6).unwrap();
        assert_eq!(trace.len(), 6);
        assert_eq!(trace[0].profile.radius, 1.);
        assert_eq!(trace[3].profile.radius, 2.);
        assert!(trace_fixed_axis_paths(&paths, &tools[..1], 0., 6).is_err());
        assert!(trace_fixed_axis_paths(&paths, &tools, 0., 5).is_err());
        assert!(
            trace_fixed_axis_paths(&paths, &[tools[0].clone(), tools[0].clone()], 0., 6).is_err()
        );
        let mut unsafe_path = path(1);
        unsafe_path.points[2].move_type = MoveType::Rapid;
        assert!(trace_fixed_axis_paths(&[unsafe_path], &tools, 0., 6).is_err());
        let mut tilted = path(1);
        tilted.points[1].orientation = Vector3::x_axis();
        assert!(trace_fixed_axis_paths(&[tilted], &tools, 0., 6).is_err());
        let mut bad_feed = path(1);
        bad_feed.points[1].feed_rate = f64::NAN;
        assert!(trace_fixed_axis_paths(&[bad_feed], &tools, 0., 6).is_err());
        let mut low_start = path(1);
        low_start.points[0].position.z = 0.;
        assert!(trace_fixed_axis_paths(&[low_start], &tools, 0., 6).is_err());
    }
}
