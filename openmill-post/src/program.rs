//! Assemble actual tool phases, shared by export and the interactive terminal.
use crate::PostProcessor;
use anyhow::{ensure, Context, Result};
use openmill_core::{MachineConfig, Operation, OperationType, Tool, Toolpath, ToolpathProcess};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramPoint {
    pub path_index: usize,
    pub point_index: usize,
}
pub type ProgramLine = (String, Option<ProgramPoint>);

pub(crate) struct PostedPath {
    pub index: usize,
    pub lines: Range<usize>,
    pub tool_change: bool,
    pub spindle_speed: f64,
}

pub(crate) struct PostedOperation {
    pub lines: Vec<ProgramLine>,
    pub paths: Vec<PostedPath>,
}

/// Whether any path in an NC program requests a non-vertical axis.
pub fn requires_rotary<'a>(paths: impl IntoIterator<Item = &'a Toolpath>) -> bool {
    paths.into_iter().any(|path| {
        path.points.iter().any(|point| {
            let axis = point.orientation;
            axis.z < 0.
                || axis.x.hypot(axis.y) >= openmill_core::kinematics::types::SINGULARITY_THRESHOLD
        })
    })
}

/// A path using a secondary tool must carry its own cutting data. Never run a
/// secondary cutter under the primary tool's spindle or coolant settings.
pub fn post_operation(
    post: &dyn PostProcessor,
    operation: &Operation,
    paths: &[Toolpath],
    tools: &[Tool],
    machine: &MachineConfig,
    active_tool: &mut Option<u32>,
) -> Result<Vec<ProgramLine>> {
    post_operation_in_program(
        post,
        operation,
        paths,
        tools,
        machine,
        active_tool,
        requires_rotary(paths),
    )
}

/// Post one operation with the axis requirements of the entire program.
pub fn post_operation_in_program(
    post: &dyn PostProcessor,
    operation: &Operation,
    paths: &[Toolpath],
    tools: &[Tool],
    machine: &MachineConfig,
    active_tool: &mut Option<u32>,
    rotary_program: bool,
) -> Result<Vec<ProgramLine>> {
    Ok(assemble_operation(
        post,
        operation,
        paths,
        tools,
        machine,
        active_tool,
        rotary_program,
    )?
    .lines)
}

// The paths already include the work offset. Find the bottom in that same
// frame, for both cutters together. Only the lowest output bin needs a guard.
fn planar_vcarve_bottom(
    post: &dyn PostProcessor,
    operation: &Operation,
    paths: &[Toolpath],
    units: openmill_core::Units,
) -> Option<f64> {
    if operation.strategy != "Outline V-Carve"
        || operation.params["surface_projection"]["enabled"] == true
        || requires_rotary(paths)
    {
        return None;
    }
    let min_z = paths
        .iter()
        .flat_map(|path| &path.points)
        .filter(|p| p.move_type.is_cutting())
        .map(|p| p.position.z)
        .reduce(f64::min)?;
    let scale =
        crate::validation::units_scale(units) * 10_f64.powi(post.linear_precision(units) as i32);
    let ticks = min_z * scale;
    // An exactly representable decimal depth may be a few ulps off the grid.
    if (ticks - ticks.round()).abs() <= 32. * f64::EPSILON * ticks.abs().max(1.) {
        return None;
    }
    Some(ticks.ceil() / scale)
}

pub(crate) fn assemble_operation(
    post: &dyn PostProcessor,
    operation: &Operation,
    paths: &[Toolpath],
    tools: &[Tool],
    machine: &MachineConfig,
    active_tool: &mut Option<u32>,
    rotary_program: bool,
) -> Result<PostedOperation> {
    let mut output = Vec::new();
    if let Some(area) = paths.iter().find_map(|path| path.partial_outline) {
        ensure!(
            operation.strategy == "Outline V-Carve"
                && operation.params["allow_partial_outline"] == true
                && operation.params["surface_projection"]["enabled"] != true
                && [area.top_mm2, area.floor_mm2]
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.)
                && (area.floor_mm2 == 0. || operation.params["flat_bottom"].is_object()),
            "Regenerate the partial Outline V-Carve operation before export"
        );
        output.push((
            format!(
                "(PARTIAL V-CARVE - EST OMITTED MM2 TOP {:.6} FLOOR {:.6})\n",
                area.top_mm2, area.floor_mm2
            ),
            None,
        ));
    }
    let mut posted_paths = Vec::new();
    let mut active = *active_tool;
    let mut phase: Option<(u32, ToolpathProcess)> = None;
    let mut phase_operation = operation.clone();
    let mut first_phase = true;
    let bottom = planar_vcarve_bottom(post, operation, paths, machine.post_config.units);
    for (path_index, path) in paths.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
        ensure!(
            (operation.strategy == "Tapping") == (path.operation == OperationType::Tapping),
            "Regenerate the toolpaths after changing the tapping strategy"
        );
        ensure!(
            (operation.strategy == "Thread Milling")
                == (path.operation == OperationType::ThreadMilling),
            "Regenerate the toolpaths after changing the thread milling strategy"
        );
        let tool = tools
            .iter()
            .find(|t| t.id == path.tool_id)
            .with_context(|| {
                format!(
                    "Path '{}' refers to missing tool T{}",
                    path.name, path.tool_id
                )
            })?;
        ensure!(
            tools.iter().filter(|t| t.id == tool.id).count() == 1,
            "Duplicate tool T{}",
            tool.id
        );
        ensure!(
            path.tool_id == operation.tool_id || path.process.is_some(),
            "Secondary tool T{} has no explicit cutting data",
            path.tool_id
        );
        let process = path.process.unwrap_or(ToolpathProcess {
            spindle_speed: path
                .tapping
                .map_or(operation.spindle_speed, |tap| f64::from(tap.spindle_rpm)),
            coolant: operation.coolant,
        });
        ensure!(
            process.spindle_speed.is_finite() && process.spindle_speed >= 0.,
            "Invalid spindle speed for T{}",
            tool.id
        );
        ensure!(
            path.process.is_none()
                || process.spindle_speed > 0.
                || matches!(tool.shape, openmill_core::ToolShape::DiamondDrag { .. }),
            "Explicit tool phase requires a positive spindle speed"
        );
        let tool_change = active != Some(tool.id);
        if phase != Some((tool.id, process)) {
            if phase.is_some() {
                append_text(&mut output, post.op_postamble(&phase_operation));
            }
            if tool_change {
                append_text(&mut output, post.tool_change(tool));
                active = Some(tool.id);
            }
            phase_operation = operation.clone();
            phase_operation.tool_id = tool.id;
            phase_operation.spindle_speed = process.spindle_speed;
            phase_operation.coolant = process.coolant;
            if !first_phase {
                phase_operation.gcode_command.clear();
            }
            append_text(&mut output, post.op_preamble(&phase_operation, tool));
            first_phase = false;
            phase = Some((tool.id, process));
        }
        let mut nc_path = std::borrow::Cow::Borrowed(path);
        if let Some(z) = bottom {
            let below =
                |p: &openmill_core::ToolpathPoint| p.move_type.is_cutting() && p.position.z < z;
            if path.points.iter().any(below) {
                for point in nc_path.to_mut().points.iter_mut().filter(|p| below(p)) {
                    point.position.z = z;
                }
            }
        }
        let mut lines = post
            .process_program_toolpath(&nc_path, machine, rotary_program)
            .with_context(|| format!("Cannot post path '{}' with T{}", path.name, tool.id))?;
        if machine.post_config.xy_arcs && post.supports_xy_arcs() && !rotary_program
            && matches!(operation.strategy.as_str(), "2D Profile" | "2D Pocket")
            && operation.gcode_command.trim().is_empty()
            && tool.tool_change_gcode.as_deref().is_none_or(|s| s.trim().is_empty())
            && path.laser.is_none()
            && matches!(path.operation, OperationType::Contour | OperationType::Roughing | OperationType::Finishing)
        {
            let tolerance = operation.params.get("tolerance_mm")
                .map_or(0.01, |v| v.as_f64().unwrap_or(0.));
            crate::arcs::compress(
                &mut lines, path, crate::validation::units_scale(machine.post_config.units), tolerance,
            );
        }
        let start = output.len();
        output.extend(lines.into_iter().map(|(line, index)| {
            (
                line,
                index.map(|point_index| ProgramPoint {
                    path_index,
                    point_index,
                }),
            )
        }));
        posted_paths.push(PostedPath {
            index: path_index,
            lines: start..output.len(),
            tool_change,
            spindle_speed: process.spindle_speed,
        });
    }
    if phase.is_some() {
        append_text(&mut output, post.op_postamble(&phase_operation));
    }
    // Do not partially advance the caller's tool state after a failed phase.
    *active_tool = active;
    Ok(PostedOperation {
        lines: output,
        paths: posted_paths,
    })
}

fn append_text(output: &mut Vec<ProgramLine>, text: String) {
    output.extend(text.lines().map(|line| (format!("{line}\n"), None)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::{Point3, Vector3};
    use openmill_core::{Coolant, Job, MoveType, OperationType, ToolpathPoint};
    fn fixture() -> (Job, Vec<Toolpath>) {
        let mut job = Job::default();
        job.tools = vec![
            Tool::flat_end(7, "clear", 4., 10.),
            Tool::flat_end(2, "engrave", 1., 10.),
        ];
        job.operations=vec![serde_json::from_value(serde_json::json!({"name":"two phases","tool_id":2,"strategy":"Outline V-Carve","params":{},"spindle_speed":12000.,"coolant":"mist","gcode_command":"(ONCE_SETUP)","enabled":true})).unwrap()];
        let mut paths = Vec::new();
        for (tool_id, feed, process) in [
            (
                7,
                600.,
                Some(ToolpathProcess {
                    spindle_speed: 8000.,
                    coolant: Coolant::Flood,
                }),
            ),
            (2, 210., None),
            (2, 210., None),
        ] {
            let mut path = Toolpath::new(tool_id, OperationType::Contour, "phase path");
            path.process = process;
            path.points = vec![
                ToolpathPoint::rapid(Point3::new(1., 1., 10.)),
                ToolpathPoint {
                    position: Point3::new(1., 1., 4.),
                    orientation: Vector3::z_axis(),
                    feed_rate: feed / 2.,
                    move_type: MoveType::LeadIn,
                },
                ToolpathPoint {
                    position: Point3::new(2., 1., 4.),
                    orientation: Vector3::z_axis(),
                    feed_rate: feed,
                    move_type: MoveType::Linear,
                },
                ToolpathPoint::retract(Point3::new(2., 1., 10.)),
            ];
            paths.push(path);
        }
        (job, paths)
    }
    #[test]
    fn partial_outline_is_marked_on_each_controller_and_requires_current_consent() {
        let (mut job, mut paths) = fixture();
        paths[0].partial_outline = Some(openmill_core::toolpath::PartialOutline {
            top_mm2: 1.02,
            floor_mm2: 0.,
        });
        let post = crate::get_post("LinuxCNC");
        assert!(post_operation(
            post.as_ref(),
            &job.operations[0],
            &paths,
            &job.tools,
            &job.machine,
            &mut None
        )
        .is_err());
        job.operations[0].params["allow_partial_outline"] = true.into();
        for name in crate::POST_PROCESSOR_NAMES {
            let post = crate::get_post(name);
            let lines = post_operation(
                post.as_ref(),
                &job.operations[0],
                &paths,
                &job.tools,
                &job.machine,
                &mut None,
            )
            .unwrap();
            assert!(lines[0]
                .0
                .contains("PARTIAL V-CARVE - EST OMITTED MM2 TOP 1.020000 FLOOR 0.000000"));
            assert!(lines[0].1.is_none());
            assert_eq!(lines.iter().filter(|(_, s)| s.is_some()).count(), 12);
        }
    }

    #[test]
    fn planar_vcarve_nc_never_rounds_below_the_deepest_cut() {
        use openmill_core::Units;
        let (mut job, mut paths) = fixture();
        for name in crate::POST_PROCESSOR_NAMES {
            let post = crate::get_post(name);
            for units in [Units::Metric, Units::Imperial] {
                job.machine.post_config.units = units;
                let scale = crate::validation::units_scale(units);
                let quantum = 10_f64.powi(-(post.linear_precision(units) as i32)) / scale;
                for z in [4.49904, -0.50096, -0.5, 0., -quantum * 3.5, quantum * 3.25] {
                    for path in &mut paths {
                        path.points[1].position.z = z;
                        path.points[2].position.z = z + 0.1 * quantum;
                    }
                    let lines = post_operation(
                        post.as_ref(),
                        &job.operations[0],
                        &paths,
                        &job.tools,
                        &job.machine,
                        &mut None,
                    )
                    .unwrap();
                    let mut count = 0;
                    for (line, source) in lines {
                        if !matches!(
                            source,
                            Some(ProgramPoint {
                                point_index: 1 | 2,
                                ..
                            })
                        ) {
                            continue;
                        }
                        let nc_z = line
                            .split_whitespace()
                            .find_map(|s| s.strip_prefix('Z'))
                            .unwrap()
                            .parse::<f64>()
                            .unwrap()
                            / scale;
                        assert!(
                            nc_z >= z - 1e-12 && nc_z < z + quantum - 1e-12,
                            "{name}: {line} vs {z} mm"
                        );
                        count += 1;
                    }
                    assert_eq!(count, 6);
                    assert_eq!(paths[0].points[1].position.z, z);
                }
            }
        }
    }

    #[test]
    fn all_posts_emit_actual_tools_spindles_feeds_and_one_setup_with_source_mapping() {
        let (job, paths) = fixture();
        for name in crate::POST_PROCESSOR_NAMES {
            let post = crate::get_post(name);
            let mut active = None;
            let lines = post_operation(
                post.as_ref(),
                &job.operations[0],
                &paths,
                &job.tools,
                &job.machine,
                &mut active,
            )
            .unwrap();
            let text = lines.iter().map(|p| p.0.as_str()).collect::<String>();
            let clear = text.find("T7").unwrap();
            let engrave = text.find("T2").unwrap();
            assert!(clear < engrave, "{name}: {text}");
            assert_eq!(text.matches("T7").count(), 1, "{name}");
            assert_eq!(text.matches("T2").count(), 1, "{name}");
            assert!(
                text.find("S8000").unwrap() < text.find("S12000").unwrap(),
                "{name}"
            );
            assert_eq!(text.matches("ONCE_SETUP").count(), 1, "{name}");
            assert!(text.contains("F600"), "{name}");
            assert!(text.contains("F210"), "{name}");
            assert_eq!(active, Some(2));
            let sources: Vec<_> = lines.iter().filter_map(|p| p.1).collect();
            assert_eq!(sources.len(), 12);
            for (i, source) in sources.iter().enumerate() {
                assert_eq!(
                    *source,
                    ProgramPoint {
                        path_index: i / 4,
                        point_index: i % 4
                    }
                );
            }
        }
    }
    #[test]
    fn missing_tool_or_cutting_data_cannot_change_active_state() {
        let (job, mut paths) = fixture();
        let post = crate::get_post("LinuxCNC");
        let mut active = Some(99);
        paths[0].process = None;
        assert!(post_operation(
            post.as_ref(),
            &job.operations[0],
            &paths,
            &job.tools,
            &job.machine,
            &mut active
        )
        .is_err());
        assert_eq!(active, Some(99));
        paths[0].tool_id = 88;
        assert!(post_operation(
            post.as_ref(),
            &job.operations[0],
            &paths,
            &job.tools,
            &job.machine,
            &mut active
        )
        .is_err());
        assert_eq!(active, Some(99));
    }
}
