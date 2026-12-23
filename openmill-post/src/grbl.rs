//! GRBL-compatible post-processor.
//!
//! Simpler than LinuxCNC: no program number, no `%` delimiters.
//! Standard GRBL has XYZ axes only. Rotary paths are explicitly rejected.

use anyhow::{Context, Result};
use openmill_core::{
    Coolant, JointSolver, MachineConfig, MoveType, Operation, OperationType, PostConfig,
    TableTable, Tool, Toolpath, Units,
};

use crate::feed_rate::{planner_feed_word, unreachable_msg};
use crate::traits::{should_start_spindle, spindle_command_for, PostProcessor};

/// GRBL post-processor.
pub struct GrblPost;

impl PostProcessor for GrblPost {
    fn supports_xy_arcs(&self) -> bool {
        true
    }

    fn header(&self, config: &PostConfig) -> String {
        let unit_code = match config.units {
            Units::Metric => "G21",
            Units::Imperial => "G20",
        };
        format!("{unit_code}\nG90\n{}\n", config.work_offset.trim())
    }

    fn process_toolpath(
        &self,
        toolpath: &Toolpath,
        machine: &MachineConfig,
    ) -> Result<Vec<(String, Option<usize>)>> {
        anyhow::ensure!(
            ["G54", "G55", "G56", "G57", "G58", "G59"]
                .iter()
                .any(|supported| supported.eq_ignore_ascii_case(machine.post_config.work_offset.trim())),
            "GRBL work offset must be G54 through G59, got {:?}",
            machine.post_config.work_offset
        );
        crate::validation::validate_path_with_caps(toolpath, false, true)?;
        let scale = crate::validation::units_scale(machine.post_config.units);
        let tt = TableTable::new(machine.clone())?;
        let mut solver = JointSolver::new(&tt);
        let mut out = vec![(format!("({})\nG94\n", toolpath.name), None)];
        let laser = (toolpath.operation == OperationType::Laser)
            .then_some(toolpath.laser)
            .flatten();
        if let Some(lcfg) = laser {
            let mode = if lcfg.dynamic_m4 { "M4" } else { "M3" };
            out.push((format!("{mode} S0 (laser armed)\n"), None));
        }
        for (i, pt) in toolpath.points.iter().enumerate() {
            if let MoveType::Dwell { milliseconds } = pt.move_type {
                // Stock Grbl counts 50 ms steps with a 16-bit delay counter.
                anyhow::ensure!(milliseconds <= u32::from(u16::MAX) * 50,
                    "Point {i}: dwell exceeds the Grbl 1.1 timer range");
                out.push((format!("G4 P{:.3}\n", f64::from(milliseconds) / 1000.), Some(i)));
                continue;
            }
            let [x, y, z, a, c] = solver
                .solve_point(&tt, pt)
                .with_context(|| unreachable_msg(&toolpath.name, i))?;
            anyhow::ensure!(
                a.abs() < 1e-8 && c.abs() < 1e-8,
                "GRBL cannot emit rotary joints"
            );
            let (x, y, z) = (x * scale, y * scale, z * scale);
            let line = match pt.move_type {
                MoveType::Rapid | MoveType::Retract => {
                    if laser.is_some() {
                        format!("G0 X{x:.4} Y{y:.4} Z{z:.4} S0\n")
                    } else {
                        format!("G0 X{x:.4} Y{y:.4} Z{z:.4}\n")
                    }
                }
                MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut => {
                    let f = planner_feed_word(pt.feed_rate * scale, scale.recip(), machine, "GRBL", i)?;
                    if let Some(lcfg) = laser {
                        format!("G1 X{x:.4} Y{y:.4} Z{z:.4} S{:.0} F{f}\n", lcfg.s_value)
                    } else {
                        format!("G1 X{x:.4} Y{y:.4} Z{z:.4} F{f}\n")
                    }
                }
                MoveType::Dwell { .. } => unreachable!(),
            };
            out.push((line, Some(i)));
        }
        if laser.is_some() {
            out.push(("M5 (laser off)\n".to_string(), None));
        }
        Ok(out)
    }

    fn tool_change(&self, tool: &Tool) -> String {
        // GRBL has no real M6 — pause for a manual swap. Coolant off first.
        let mut s = String::new();
        s.push_str("M5\n");
        s.push_str(&format!("{}\n", Coolant::gcode_off()));
        s.push_str(&format!("M0 (Tool change: T{} {})\n", tool.id, tool.name));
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
        "M5\nM9\nM30\n".to_string()
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::{Point3, Vector3};
    use openmill_core::{MoveType, OperationType, Toolpath, ToolpathPoint};

    fn default_machine() -> MachineConfig {
        openmill_core::kinematics::default_trunnion_config()
    }

    #[test]
    fn three_point_toolpath_contains_g0_g1() {
        let machine = default_machine();
        let post = GrblPost;

        let mut tp = Toolpath::new(1, OperationType::Roughing, "grbl-cut");
        tp.points
            .push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 10.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(10.0, 0.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 1000.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(10.0, 0.0, 10.0),
            orientation: Vector3::z_axis(),
            feed_rate: 0.0,
            move_type: MoveType::Retract,
        });

        let gcode_lines = post.process_toolpath(&tp, &machine).unwrap();
        let gcode = gcode_lines.into_iter().map(|(s, _)| s).collect::<String>();

        assert!(gcode.contains("G0 "), "should contain rapid G0");
        assert!(gcode.contains("G1 "), "should contain linear G1");
    }

    #[test]
    fn header_is_simple() {
        let post = GrblPost;
        let config = PostConfig::default();
        let hdr = post.header(&config);
        assert!(hdr.contains("G21"), "should contain metric code");
        assert!(hdr.contains("G90"), "should contain absolute mode");
        assert!(!hdr.contains('%'), "GRBL should not have % delimiter");
        assert!(!hdr.contains('O'), "GRBL should not have O-word");
    }

    #[test]
    fn footer_is_simple() {
        let post = GrblPost;
        let ftr = post.footer();
        assert!(ftr.contains("M5"), "should stop spindle");
        assert!(ftr.contains("M30"), "should end program");
        assert!(!ftr.contains('%'), "GRBL should not have % delimiter");
    }
}
