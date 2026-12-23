use anyhow::Result;
use openmill_core::{MachineConfig, Operation, PostConfig, Tool, Toolpath};

/// Whether `op_preamble` may spin up the spindle (`M3`/`M4`).
/// Never start a spindle for lasers, spring-loaded diamond drag scribers,
/// or zero/non-positive RPM operations.
pub fn should_start_spindle(op: &Operation, tool: &Tool) -> bool {
    op.spindle_speed > 0.0
        && !matches!(tool.shape, openmill_core::ToolShape::DiamondDrag { .. })
        && !matches!(op.strategy.as_str(), "Laser Cut / Engrave" | "Diamond Drag")
}

/// Spindle command (`"M3"` clockwise or `"M4"` counter-clockwise) for an
/// op. Tapping with a left-hand tap uses M4. A thread mill keeps the
/// same spindle rotation for both thread hands.
pub fn spindle_command_for(op: &Operation) -> &'static str {
    let is_tapping = op.strategy == "Tapping";
    let left_hand = op.params.get("thread_direction").and_then(|v| v.as_str()) == Some("left_hand");
    if is_tapping && left_hand {
        "M4"
    } else {
        "M3"
    }
}

// ── PostProcessor trait ──────────────────────────────────────────────────────

/// Trait implemented by each G-code dialect (LinuxCNC, GRBL, etc.).
///
/// **Per-operation emission order** (used by the UI G-code terminal and the
/// exporter):
///
/// 1. [`tool_change`] — physical swap (`M5`, `M9`, `M6 T#`, then any tool-level
///    `tool_change_gcode`).
/// 2. [`op_preamble`] — spindle on at op RPM, coolant on, free-form
///    `op.gcode_command`.
/// 3. [`process_toolpath`] for each toolpath in the op.
/// 4. [`op_postamble`] — coolant off (`M9`).
///
/// Steps 1–4 repeat per operation. [`header`] runs once at program start and
/// [`footer`] once at program end.
pub trait PostProcessor {
    /// Supports G17, G91.1 and incremental IJ arc centres.
    fn supports_xy_arcs(&self) -> bool {
        false
    }

    /// Decimal places used for linear coordinates in the output units.
    fn linear_precision(&self, _units: openmill_core::Units) -> usize {
        4
    }

    /// Program header: %, O-number, modal setup, etc.
    fn header(&self, config: &PostConfig) -> String;

    /// Convert a toolpath into G-code lines, each paired with the point index that generated it.
    fn process_toolpath(
        &self,
        toolpath: &Toolpath,
        machine: &MachineConfig,
    ) -> Result<Vec<(String, Option<usize>)>>;

    /// Emit a path within a program. In a rotary program, sparse-axis posts must
    /// explicitly position rotary joints even on a subsequent vertical path.
    fn process_program_toolpath(
        &self,
        toolpath: &Toolpath,
        machine: &MachineConfig,
        _rotary_program: bool,
    ) -> Result<Vec<(String, Option<usize>)>> {
        self.process_toolpath(toolpath, machine)
    }

    /// G-code for a tool change sequence (stop spindle, stop coolant, swap
    /// tool, run any tool-level setup G-code).
    fn tool_change(&self, tool: &Tool) -> String;

    /// G-code emitted at the start of an operation: spindle on at op RPM,
    /// coolant on, then any free-form `op.gcode_command`.
    fn op_preamble(&self, op: &Operation, tool: &Tool) -> String;

    /// G-code emitted at the end of an operation: coolant off.
    fn op_postamble(&self, op: &Operation) -> String;

    /// Program footer: M5, M30, %, etc.
    fn footer(&self) -> String;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_seven_posts_never_start_spindle_for_diamond_drag_or_laser() {
        let posts: Vec<Box<dyn PostProcessor>> = vec![
            Box::new(crate::LinuxCncPost),
            Box::new(crate::GrblPost),
            Box::new(crate::FluidNcPost),
            Box::new(crate::FanucPost),
            Box::new(crate::Mach3Post),
            Box::new(crate::Mach4Post),
            Box::new(crate::CentroidPost),
        ];
        let flat = Tool::flat_end(1, "6mm", 6.0, 20.0);
        let drag = Tool::diamond_drag(2, "Drag 120", 120.0, 0.1, 1.0);
        let cases = [
            ("Diamond Drag", &flat),
            ("Quick Engrave", &drag),
            ("Laser Cut / Engrave", &flat),
        ];
        for (strategy, tool) in cases {
            let op: Operation = serde_json::from_value(serde_json::json!({
                "name": "NoSpindle",
                "tool_id": tool.id,
                "strategy": strategy,
                "params": {},
                "spindle_speed": 12000.0,
                "enabled": true
            }))
            .unwrap();
            for post in &posts {
                let preamble = post.op_preamble(&op, tool);
                assert!(
                    !preamble.contains("M3") && !preamble.contains("M4"),
                    "strategy={strategy} tool={} erroneously emitted spindle start:\n{preamble}",
                    tool.name
                );
            }
        }
    }
}
