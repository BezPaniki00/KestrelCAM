//! Verify the machine travel, target and fixtures against controller-specific blocks.
use crate::{
    posted_motion::{Block, Motion, Position},
    program::assemble_operation,
    validation::units_scale,
    PostProcessor, ProgramLine,
};
use anyhow::{ensure, Context, Result};
use nalgebra::{Point3, Vector3};
use openmill_core::{
    surface::{
        assembly::{AxialAssembly, MotionEnvelope},
        axis_travel::{outside, AxisTravel, AxisTravelViolation},
        fixture_sweep::{FixtureSweep, TipFrame},
        machine_sweep::MachineSweep,
        part_sweep::PartSweep,
        stock_sweep::{StockAudit, StockMove, StockSweep},
    },
    AxisLimits, Fixture, MachineConfig, MachineTravelReference, Operation, TableTable, Tool,
    Toolpath, WorkpieceModel,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Locates a rejected controller block in the generated paths.
#[derive(Debug, Clone)]
pub struct PostedMotionSite {
    pub operation_id: String,
    pub operation_name: String,
    pub path_index: usize,
    pub path_name: String,
    pub point_index: Option<usize>,
    pub tool_id: u32,
    pub block: String,
}

impl std::fmt::Display for PostedMotionSite {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let location = self.point_index.map_or_else(
            || "positioning".into(),
            |index| format!("point {}", index + 1),
        );
        write!(
            out,
            "Operation '{}' / path '{}' / T{} / {location} ({})",
            self.operation_name, self.path_name, self.tool_id, self.block
        )
    }
}

pub struct MotionCheckedProgram<'a> {
    post: &'a dyn PostProcessor,
    machine: &'a MachineConfig,
    table: TableTable,
    project_origin: Vector3<f64>,
    travel: Option<(&'a AxisLimits, &'a MachineTravelReference)>,
    machine_sweep: Option<MachineSweep>,
    machine_fixtures: Vec<Fixture>,
    machine_setup_error: Option<String>,
    fixtures: Option<FixtureSweep>,
    part: Option<PartSweep<'a>>,
    stock: Option<StockSweep<'a>>,
    stock_unavailable: Option<String>,
    rotary_program: bool,
    active_tool: Option<u32>,
    position: Position,
    cancellation: Option<&'a AtomicBool>,
}

impl<'a> MotionCheckedProgram<'a> {
    pub fn new(
        post: &'a dyn PostProcessor,
        machine: &'a MachineConfig,
        fixtures: &[Fixture],
        rotary_program: bool,
    ) -> Result<Self> {
        Self::with_project_origin(post, machine, fixtures, rotary_program, Vector3::zeros())
    }

    pub fn with_project_origin(
        post: &'a dyn PostProcessor,
        machine: &'a MachineConfig,
        fixtures: &[Fixture],
        rotary_program: bool,
        origin: Vector3<f64>,
    ) -> Result<Self> {
        if !fixtures.is_empty() || !machine.geometry.is_empty() {
            ensure_standard_offset(machine)?;
        }
        let table = TableTable::new(machine.clone())?;
        let mut machine_sweep = (!machine.geometry.is_empty())
            .then(|| MachineSweep::new(&table, origin))
            .transpose()?;
        if let Some(sweep) = &mut machine_sweep {
            sweep.set_workpiece(&table, fixtures, None)?;
        }
        Ok(Self {
            post,
            machine,
            table,
            project_origin: origin,
            travel: None,
            machine_sweep,
            machine_fixtures: fixtures.to_vec(),
            machine_setup_error: None,
            fixtures: (!fixtures.is_empty())
                .then(|| FixtureSweep::with_project_origin(fixtures, origin))
                .transpose()?,
            part: None,
            stock: None,
            stock_unavailable: None,
            rotary_program,
            active_tool: None,
            position: Position::unknown(rotary_program),
            cancellation: None,
        })
    }

    pub fn with_axis_travel(
        mut self,
        limits: &'a AxisLimits,
        reference: &'a MachineTravelReference,
    ) -> Self {
        self.travel = Some((limits, reference));
        self
    }

    pub fn with_target(mut self, model: &'a WorkpieceModel, origin: Vector3<f64>) -> Self {
        if let Some(sweep) = &mut self.machine_sweep {
            if let Err(error) =
                sweep.set_workpiece(&self.table, &self.machine_fixtures, Some(model.stock_aabb()))
            {
                self.machine_setup_error = Some(format!("{error:#}"));
            }
        }
        self.part = Some(PartSweep::new(model, origin));
        self
    }

    pub fn with_workpiece_stock(mut self, mins: [f64; 3], maxs: [f64; 3]) -> Result<Self> {
        if let Some(sweep) = &mut self.machine_sweep {
            sweep.set_workpiece_bounds(&self.table, &self.machine_fixtures, Some((mins, maxs)))?;
        }
        Ok(self)
    }

    pub fn with_stock(mut self, stock: Result<StockSweep<'a>>) -> Self {
        match stock {
            Ok(stock) => self.stock = Some(stock),
            Err(error) => self.stock_unavailable = Some(format!("{error:#}")),
        }
        self
    }

    pub fn stock_audit(&self) -> StockAudit {
        self.stock.as_ref().map_or_else(
            || StockAudit {
                unavailable: self.stock_unavailable.clone(),
                ..Default::default()
            },
            |stock| stock.audit().clone(),
        )
    }

    pub fn with_cancellation(mut self, flag: Option<&'a AtomicBool>) -> Self {
        self.cancellation = flag;
        self
    }

    pub fn post_operation(
        &mut self,
        operation: &Operation,
        paths: &[Toolpath],
        tools: &[Tool],
    ) -> Result<Vec<ProgramLine>> {
        let checkpoint = self.stock.as_ref().map(StockSweep::checkpoint);
        let result = self.post_checked(operation, paths, tools);
        if let (Some(stock), Some(checkpoint)) = (&mut self.stock, checkpoint) {
            if result.is_ok() {
                stock.commit();
            } else {
                stock.rollback(checkpoint);
            }
        }
        result
    }

    fn post_checked(
        &mut self,
        operation: &Operation,
        paths: &[Toolpath],
        tools: &[Tool],
    ) -> Result<Vec<ProgramLine>> {
        if let Some(error) = &self.machine_setup_error {
            anyhow::bail!("{error}");
        }
        let check_machine_tool = self
            .machine_sweep
            .as_ref()
            .is_some_and(MachineSweep::has_tool_checks);
        let needs_exact_geometry =
            self.part.is_some() || self.fixtures.is_some() || check_machine_tool;
        let needs_standard_motion =
            needs_exact_geometry || self.travel.is_some() || self.machine_sweep.is_some();
        if let Err(error) = ensure_standard_offset(self.machine) {
            if needs_standard_motion {
                return Err(error);
            }
            if let Some(stock) = &mut self.stock {
                stock.disable(error.to_string());
            }
        }
        if !comments_only(&operation.gcode_command) {
            let message = format!(
                "Cannot verify operation '{}': custom G-code can change motion or coordinate modes",
                operation.name
            );
            ensure!(!needs_standard_motion, "{message}");
            if let Some(stock) = &mut self.stock {
                stock.disable(message);
            }
        }
        if operation.strategy == "Laser Cut / Engrave" {
            if let Some(stock) = &mut self.stock {
                stock.disable("Stock replay requires a modeled rotating cutter");
            }
        }
        let mut active_tool = self.active_tool;
        let program = assemble_operation(
            self.post,
            operation,
            paths,
            tools,
            self.machine,
            &mut active_tool,
            self.rotary_program,
        )?;
        let mut position = self.position;
        let mut assembly = None;
        for portion in &program.paths {
            let path = &paths[portion.index];
            if portion.spindle_speed <= 0.5 {
                if let Some(stock) = &mut self.stock {
                    stock.disable(format!(
                        "The spindle speed for path '{}' does not model a rotating cutter",
                        path.name
                    ));
                }
            }
            if portion.tool_change {
                position = Position::unknown(self.rotary_program);
            }
            if assembly
                .as_ref()
                .is_none_or(|(tool, _): &(&Tool, _)| tool.id != path.tool_id)
            {
                let tool = tools
                    .iter()
                    .find(|tool| tool.id == path.tool_id)
                    .context("Missing tool for motion check")?;
                if portion.tool_change
                    && !tool.tool_change_gcode.as_deref().is_none_or(comments_only)
                {
                    let message = format!(
                        "Cannot verify motion: T{} has custom tool-change G-code",
                        tool.id
                    );
                    ensure!(!needs_standard_motion, "{message}");
                    if let Some(stock) = &mut self.stock {
                        stock.disable(message);
                    }
                }
                let geometry = if self.fixtures.is_some() || check_machine_tool {
                    AxialAssembly::for_fixtures(tool)
                } else {
                    AxialAssembly::for_part(tool)
                }
                .with_context(|| format!("Cannot verify tool clearance for T{}", tool.id));
                let geometry = match geometry {
                    Ok(geometry) => Some(geometry),
                    Err(error) if !needs_exact_geometry => {
                        if let Some(stock) = &mut self.stock {
                            stock.disable(format!("{error:#}"));
                        }
                        None
                    }
                    Err(error) => return Err(error),
                };
                assembly = Some((tool, geometry));
            }
            let (tool, geometry) = assembly.as_ref().context("Missing tool assembly")?;
            let travel = self
                .travel
                .map(|(limits, reference)| {
                    let offset = reference
                        .machine_offset(tool.id)
                        .with_context(|| format!("Set the machine Z reference for T{}", tool.id))?;
                    AxisTravel::new(limits, offset + self.project_origin, self.project_origin)
                        .with_context(|| {
                            format!("Invalid axis travel configuration for T{}", tool.id)
                        })
                })
                .transpose()?;
            for (block, source) in &program.lines[portion.lines.clone()] {
                ensure!(
                    !self
                        .cancellation
                        .is_some_and(|flag| flag.load(Ordering::Relaxed)),
                    "NC verification cancelled"
                );
                for line in block.lines() {
                    self.check_block(
                        &mut position,
                        geometry.as_ref(),
                        tool,
                        travel.as_ref(),
                        line,
                    )
                    .with_context(|| PostedMotionSite {
                        operation_id: operation.id.clone(),
                        operation_name: operation.name.clone(),
                        path_index: portion.index,
                        path_name: path.name.clone(),
                        point_index: source.map(|point| point.point_index),
                        tool_id: path.tool_id,
                        block: line.trim().into(),
                    })?;
                }
            }
        }
        self.active_tool = active_tool;
        self.position = position;
        Ok(program.lines)
    }

    fn check_block(
        &mut self,
        position: &mut Position,
        assembly: Option<&AxialAssembly>,
        tool: &Tool,
        travel: Option<&AxisTravel<'_>>,
        line: &str,
    ) -> Result<()> {
        let block = position.read(line);
        let Block { motion, words, .. } = block;
        let Some(motion) = motion else { return Ok(()) };
        if motion == Motion::Dwell {
            return Ok(());
        }
        let scale = units_scale(self.machine.post_config.units);
        if matches!(motion, Motion::Arc(_)) {
            let arc = crate::arcs::Arc::read(&block, position, scale)?;
            for xy in arc.samples() {
                let axes = [Some(xy.x*scale), Some(xy.y*scale), None, None, None];
                self.check_segment(position, assembly, tool, travel, Motion::Feed, axes)?;
            }
            return Ok(());
        }
        self.check_segment(position, assembly, tool, travel, motion, words)
    }

    fn check_segment(
        &mut self,
        position: &mut Position,
        assembly: Option<&AxialAssembly>,
        tool: &Tool,
        travel: Option<&AxisTravel<'_>>,
        motion: Motion,
        words: [Option<f64>; 5],
    ) -> Result<()> {
        let scale = units_scale(self.machine.post_config.units);
        let start = position.complete();
        let start_angles = position.rotary_angles();
        if motion == Motion::Tapping {
            // Built-in posts approach the R plane first. The cycle then
            // descends along machine Z and returns along the same segment.
            let start = start.context("The approach to the tapping cycle is unknown")?;
            let mut bottom = start;
            bottom[2] = words[2].context("Posted tapping cycle has no Z depth")? / scale;
            if let Some(travel) = travel {
                travel.check_position(
                    [None, None, Some(bottom[2])],
                    Some(self.project_tip(bottom)),
                )?;
            }
            if let Some(assembly) = assembly {
                self.check_motion(
                    assembly,
                    tool,
                    start,
                    bottom,
                    TipFrame::Machine,
                    StockMove::Tapping,
                )?;
            }
            return Ok(());
        }

        position.move_to(&self.table, words, scale)?;
        let end = position.complete();
        let project_point = end.map(|pose| self.project_tip(pose));
        for (axis, word, (min, max)) in [
            ('A', words[3], self.table.a_limits()),
            ('C', words[4], self.table.c_limits()),
        ] {
            let limits = (min.to_degrees(), max.to_degrees());
            if let Some(value) = word {
                if (axis != 'C' || (min.is_finite() && max.is_finite())) && outside(value, limits) {
                    return Err(AxisTravelViolation {
                        axis,
                        position: value,
                        limits,
                        project_point,
                        possible: false,
                    }
                    .into());
                }
            }
        }
        if let Some(travel) = travel {
            travel.check_position(position.linear_axes(), project_point)?;
        }
        let kind = if motion == Motion::Rapid {
            StockMove::Rapid
        } else {
            StockMove::Feed
        };
        if let (Some(sweep), Some(angles)) = (&self.machine_sweep, position.rotary_angles()) {
            // Indexing may establish the rotary pose before a complete XYZ is known.
            if sweep.has_rotary_checks() && (start.is_none() || start_angles != Some(angles)) {
                sweep.check_pairs(
                    &self.table,
                    start_angles.unwrap_or(angles),
                    angles,
                    envelope(kind),
                )?;
            }
        }
        let Some(mut end) = end else {
            return Ok(());
        };
        // After a tool change or at program start, check the first fully
        // commanded pose. The controller's approach from its unknown pose
        // cannot be reconstructed from these blocks.
        let known_start = start.is_some();
        let mut start = start.unwrap_or(end);
        let frame = if position.tcp {
            for pose in [&mut start, &mut end] {
                let transform = self.table.workpiece_to_machine(pose[3], pose[4]);
                let xyz =
                    transform.inverse_transform_point(&Point3::new(pose[0], pose[1], pose[2]));
                pose[..3].copy_from_slice(xyz.coords.as_slice());
            }
            TipFrame::WorkpieceTcp
        } else {
            TipFrame::Machine
        };
        if frame == TipFrame::WorkpieceTcp && known_start {
            if let Some(travel) = travel {
                travel.check_tcp(&self.table, start, end, envelope(kind))?;
            }
        }
        if let Some(assembly) = assembly {
            self.check_motion(assembly, tool, start, end, frame, kind)?;
        }
        Ok(())
    }

    fn project_tip(&self, pose: [f64; 5]) -> Point3<f64> {
        self.table
            .workpiece_to_machine(pose[3], pose[4])
            .inverse_transform_point(&Point3::new(pose[0], pose[1], pose[2]))
            + self.project_origin
    }

    fn check_motion(
        &mut self,
        assembly: &AxialAssembly,
        tool: &Tool,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        kind: StockMove,
    ) -> Result<()> {
        let envelope = envelope(kind);
        if let Some(sweep) = &self.machine_sweep {
            if sweep.has_tool_checks() {
                sweep.check_tool(&self.table, assembly, from, to, frame, envelope)?;
            }
            if sweep.has_head_checks() {
                sweep.check_head(&self.table, from, to, frame, envelope)?;
            }
        }
        if let Some(fixtures) = &self.fixtures {
            fixtures.check_motion(&self.table, assembly, from, to, frame, envelope)?;
        }
        if let Some(part) = &self.part {
            part.check_motion(&self.table, assembly, from, to, frame, envelope)?;
        }
        if let Some(stock) = &mut self.stock {
            stock.trace(&self.table, assembly, &tool.shape, from, to, frame, kind)?;
        }
        Ok(())
    }
}

fn envelope(kind: StockMove) -> MotionEnvelope {
    if kind == StockMove::Rapid {
        MotionEnvelope::AxisAlignedBox
    } else {
        MotionEnvelope::Linear
    }
}

fn ensure_standard_offset(machine: &MachineConfig) -> Result<()> {
    ensure!(
        matches!(
            machine
                .post_config
                .work_offset
                .trim()
                .to_ascii_uppercase()
                .as_str(),
            "G54" | "G55" | "G56" | "G57" | "G58" | "G59" | "G59.1" | "G59.2" | "G59.3"
        ),
        "Cannot verify posted motion with work offset {:?}",
        machine.post_config.work_offset
    );
    Ok(())
}

fn comments_only(code: &str) -> bool {
    code.lines().all(|line| {
        let mut text = line.trim();
        while let Some(comment) = text.strip_prefix('(') {
            let Some((comment, rest)) = comment.split_once(')') else {
                return false;
            };
            if comment.contains('(') {
                return false;
            }
            text = rest.trim_start();
        }
        text.is_empty()
    })
}
