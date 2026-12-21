use anyhow::Result;
use openmill_core::{MachineConfig, Operation, PostConfig, Tool, Toolpath};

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
