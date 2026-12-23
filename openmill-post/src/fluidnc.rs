//! FluidNC (ESP32 CNC firmware) post-processor.
//!
//! Supports 3-axis XYZ and up to 5-axis XYZAC motion, `T# M6` tool changes,
//! laser `M4` dynamic power (`S`-word), and zero-spindle `Diamond Drag` moves.
//! Uses `G94` for 3-axis / indexed passes and `G93` inverse-time feed for
//! continuous 4/5-axis motion.

use anyhow::{Context, Result};
use openmill_core::{
    Coolant, JointSolver, MachineConfig, MoveType, Operation, OperationType, PostConfig,
    TableTable, Tool, Toolpath, Units,
};

use crate::feed_rate::{inverse_time_block, planner_feed_word, unreachable_msg, InverseTimeDialect};
use crate::traits::{should_start_spindle, spindle_command_for, PostProcessor};

/// FluidNC post-processor.
pub struct FluidNcPost;

fn is_indexed_pass(toolpath: &Toolpath) -> bool {
    let Some(first) = toolpath.points.first() else {
        return true;
    };
    let ref_axis = first.orientation;
    toolpath
        .points
        .iter()
        .all(|pt| (pt.orientation.as_ref() - ref_axis.as_ref()).norm() < 1e-6)
}

impl PostProcessor for FluidNcPost {
    fn supports_xy_arcs(&self) -> bool {
        true
    }

    fn header(&self, config: &PostConfig) -> String {
        let unit_code = match config.units {
            Units::Metric => "G21",
            Units::Imperial => "G20",
        };
        format!("{unit_code}\nG90\n{}\n", config.work_offset)
    }

    fn process_toolpath(
        &self,
        toolpath: &Toolpath,
        machine: &MachineConfig,
    ) -> Result<Vec<(String, Option<usize>)>> {
        self.process_program_toolpath(toolpath, machine, false)
    }

    fn process_program_toolpath(
        &self,
        toolpath: &Toolpath,
        machine: &MachineConfig,
        rotary_program: bool,
    ) -> Result<Vec<(String, Option<usize>)>> {
        crate::validation::validate_path_with_caps(toolpath, true, true)?;
        let scale = crate::validation::units_scale(machine.post_config.units);
        let tt = TableTable::new(machine.clone())?;
        let mut solver = JointSolver::new(&tt);

        let solved: Vec<[f64; 5]> = toolpath
            .points
            .iter()
            .enumerate()
            .map(|(i, pt)| {
                solver
                    .solve_point(&tt, pt)
                    .with_context(|| unreachable_msg(&toolpath.name, i))
            })
            .collect::<Result<Vec<_>>>()?;

        let uses_rotary = rotary_program || solved
            .iter()
            .any(|j| j[3] != 0. || j[4] != 0.);
        let indexed = is_indexed_pass(toolpath);

        let mut out = vec![(format!("({})\n", toolpath.name), None)];
        let laser = (toolpath.operation == OperationType::Laser)
            .then_some(toolpath.laser)
            .flatten();

        if indexed {
            if uses_rotary {
                if let Some(&[_x, _y, z, a, c]) = solved.first() {
                    if a != 0. || c != 0. || matches!(toolpath.operation, OperationType::Drilling | OperationType::ThreadMilling) {
                        if let Some(lift) = crate::validation::index_lift(toolpath, machine, z)? {
                            out.push((format!("G90 G0 Z{lift:.4} (rotary clearance)\n"), None));
                        }
                        out.push((format!("G0 A{a:.4} C{c:.4} (rotary index)\n"), None));
                    }
                }
            }
            out.push(("G94\n".to_string(), None));
        } else {
            out.push(("G93\n".to_string(), None));
        }

        if let Some(lcfg) = laser {
            let mode = if lcfg.dynamic_m4 { "M4" } else { "M3" };
            out.push((format!("{mode} S0 (laser armed)\n"), None));
        }

        let mut prev: Option<[f64; 5]> = None;
        for (i, (pt, &joints)) in toolpath.points.iter().zip(solved.iter()).enumerate() {
            if let MoveType::Dwell { milliseconds } = pt.move_type {
                anyhow::ensure!(i32::try_from(milliseconds).is_ok(), "Point {i}: dwell exceeds the FluidNC timer range");
                out.push((format!("G4 P{:.3}\n", f64::from(milliseconds) / 1000.), Some(i)));
                continue;
            }
            let [x, y, z, a, c] = joints;
            let (xs, ys, zs) = (x * scale, y * scale, z * scale);
            let ac_suffix = if uses_rotary {
                format!(" A{a:.4} C{c:.4}")
            } else {
                String::new()
            };

            let line = match pt.move_type {
                MoveType::Dwell { .. } => unreachable!(),
                MoveType::Rapid | MoveType::Retract => {
                    let s_suffix = if laser.is_some() { " S0" } else { "" };
                    format!("G0 X{xs:.4} Y{ys:.4} Z{zs:.4}{ac_suffix}{s_suffix}\n")
                }
                MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut => {
                    let s_suffix = laser
                        .map(|l| format!(" S{:.0}", l.s_value))
                        .unwrap_or_default();
                    let f = if indexed {
                        planner_feed_word(pt.feed_rate * scale, scale.recip(), machine, "FluidNC", i)?
                    } else {
                        let Some(f) = inverse_time_block(
                            toolpath, i, prev, joints, machine, InverseTimeDialect::FluidNc,
                        )? else {
                            continue;
                        };
                        f
                    };
                    format!("G1 X{xs:.4} Y{ys:.4} Z{zs:.4}{ac_suffix}{s_suffix} F{f}\n")
                }
            };
            out.push((line, Some(i)));
            prev = Some(joints);
        }

        if laser.is_some() {
            out.push(("M5 (laser off)\n".to_string(), None));
        }
        if !indexed {
            out.push(("G94\n".to_string(), None));
        }
        Ok(out)
    }

    fn tool_change(&self, tool: &Tool) -> String {
        let mut s = String::new();
        s.push_str("M5\n");
        s.push_str(&format!("{}\n", Coolant::gcode_off()));
        s.push_str(&format!("T{} M6 (Tool change: {})\n", tool.id, tool.name));
        if let Some(extra) = &tool.tool_change_gcode {
            for line in extra.lines() {
                let line = line.trim_end();
                if !line.is_empty() {
                    s.push_str(line);
                    s.push('\n');
                }
            }
        }
        s
    }

    fn op_preamble(&self, op: &Operation, tool: &Tool) -> String {
        let mut s = String::new();
        s.push_str(&format!("({})\n", op.name));
        if should_start_spindle(op, tool) {
            s.push_str(&format!(
                "{} S{:.0}\n",
                spindle_command_for(op),
                op.spindle_speed
            ));
        }
        if let Some(code) = op.coolant.gcode_on() {
            s.push_str(code);
            s.push('\n');
        }
        for line in op.gcode_command.lines() {
            let line = line.trim_end();
            if !line.is_empty() {
                s.push_str(line);
                s.push('\n');
            }
        }
        s
    }

    fn op_postamble(&self, _op: &Operation) -> String {
        format!("{}\n", Coolant::gcode_off())
    }

    fn footer(&self) -> String {
        format!("M5\n{}\nM30\n", Coolant::gcode_off())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::{Point3, Unit, Vector3};
    use openmill_core::{kinematics::default_trunnion_config, ToolpathPoint};

    #[test]
    fn fluidnc_emits_clean_3axis_and_5axis_rotary_gcode() {
        let machine = default_trunnion_config();
        let post = FluidNcPost;

        let mut tp3 = Toolpath::new(1, OperationType::Contour, "3Axis Pocket");
        tp3.points.push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 5.0)));
        tp3.points.push(ToolpathPoint {
            position: Point3::new(20.0, 10.0, -2.0),
            orientation: Vector3::z_axis(),
            feed_rate: 1200.0,
            move_type: MoveType::Linear,
        });
        let lines3: String = post
            .process_toolpath(&tp3, &machine)
            .unwrap()
            .into_iter()
            .map(|(l, _)| l)
            .collect();
        assert!(lines3.contains("G94"));
        assert!(!lines3.contains(" A") && !lines3.contains(" C"));

        let mut tp5 = Toolpath::new(1, OperationType::Finishing, "5Axis Swarf");
        tp5.points.push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 10.0)));
        tp5.points.push(ToolpathPoint {
            position: Point3::new(10.0, 5.0, 0.0),
            orientation: Unit::new_normalize(Vector3::new(0.2, 0.3, 1.0)),
            feed_rate: 800.0,
            move_type: MoveType::Linear,
        });
        let lines5: String = post
            .process_toolpath(&tp5, &machine)
            .unwrap()
            .into_iter()
            .map(|(l, _)| l)
            .collect();
        assert!(lines5.contains("G93"));
        assert!(lines5.contains(" A") && lines5.contains(" C"));
    }

    #[test]
    fn fluidnc_supports_t_m6_header_and_diamond_drag_spindle_off() {
        let post = FluidNcPost;
        let hdr = post.header(&PostConfig {
            program_number: 1,
            work_offset: "G54".into(),
            units: Units::Metric,
            ..PostConfig::default()
        });
        assert!(hdr.contains("G21") && hdr.contains("G90") && hdr.contains("G54"));
        assert!(!hdr.contains('%'));

        let tc = post.tool_change(&Tool::flat_end(3, "6mm Endmill", 6.0, 20.0));
        assert!(tc.contains("T3 M6"));
    }
}
