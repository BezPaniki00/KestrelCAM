//! Nominal motion time from the blocks emitted by OpenMill's posts.
use crate::posted_motion::{Block, Motion, Position};
use crate::{
    feed_rate::inverse_seconds, program::assemble_operation, validation::units_scale, PostProcessor,
};
use anyhow::{ensure, Context, Result};
use openmill_core::{
    MachineConfig, Operation, OperationType, TableTable, Tool, Toolpath, ToolpathMetrics,
};
use std::collections::HashSet;

/// Seconds at the end of each CAM point, including its posted NC blocks.
/// The first point can have a nonzero time for setup or a previous approach.
#[derive(Default)]
pub struct PlaybackTimeline(Vec<f64>);

impl PlaybackTimeline {
    pub fn duration(&self) -> f64 {
        self.0.last().copied().unwrap_or(0.)
    }

    /// Convert a seek on the existing point-index slider to program seconds.
    pub fn seconds_at(&self, progress: f64) -> f64 {
        if self.0.is_empty() || !progress.is_finite() || progress <= 0. {
            return 0.;
        }
        let last = self.0.len() - 1;
        let index = progress.min(1.) * last as f64;
        let i = index.floor() as usize;
        let start = self.0[i];
        start + (self.0[(i + 1).min(last)] - start) * index.fract()
    }

    /// Skip points suppressed by NC precision without spending a frame on each.
    pub fn progress_at(&self, seconds: f64) -> f64 {
        if !seconds.is_finite() || seconds <= 0. {
            return 0.;
        }
        let next = self.0.partition_point(|&end| end <= seconds);
        if next == self.0.len() {
            return 1.;
        }
        if next == 0 {
            return 0.;
        }
        let start = self.0[next - 1];
        let fraction = (seconds - start) / (self.0[next] - start);
        ((next - 1) as f64 + fraction) / (self.0.len() - 1) as f64
    }
}

/// Carry the posted position and active tool through enabled operations.
/// The first position after a tool change or custom code is unknown.
pub struct ProgramTimer<'a> {
    post: &'a dyn PostProcessor,
    machine: &'a MachineConfig,
    table: TableTable,
    rotary_program: bool,
    initial_position: Position,
    active_tool: Option<u32>,
    position: Position,
}

impl<'a> ProgramTimer<'a> {
    pub fn new(
        post: &'a dyn PostProcessor,
        machine: &'a MachineConfig,
        rotary_program: bool,
    ) -> Result<Self> {
        ensure!(
            machine.rapid_feed_mm_min.is_finite() && machine.rapid_feed_mm_min > 0.,
            "Rapid feed for the estimate must be finite and positive"
        );
        ensure!(
            machine.tool_change_seconds.is_finite() && machine.tool_change_seconds >= 0.,
            "Tool change time must be finite and non-negative"
        );
        ensure!(
            machine
                .rotary_feed_limits
                .iter()
                .all(|v| v.is_finite() && *v > 0.),
            "Rotary feed limits for the estimate must be finite and positive"
        );
        let initial_position =
            Position::unknown(rotary_program && machine.post_processor != "GRBL");
        Ok(Self {
            post,
            machine,
            table: TableTable::new(machine.clone())?,
            rotary_program,
            initial_position,
            active_tool: None,
            position: initial_position,
        })
    }

    /// Break continuity when an enabled operation has missing or invalid NC.
    pub fn reset(&mut self) {
        self.active_tool = None;
        self.position = self.initial_position;
    }

    pub fn estimate(
        &mut self,
        operation: &Operation,
        paths: &[Toolpath],
        tools: &[Tool],
    ) -> Result<ToolpathMetrics> {
        self.measure(operation, paths, tools, None)
    }

    /// Produce the simulation clock during the same pass as the setup sheet.
    pub fn estimate_with_playback(
        &mut self,
        operation: &Operation,
        paths: &[Toolpath],
        tools: &[Tool],
    ) -> Result<(ToolpathMetrics, PlaybackTimeline)> {
        let mut seconds = Vec::with_capacity(paths.iter().map(|p| p.points.len()).sum());
        let metrics = self.measure(operation, paths, tools, Some(&mut seconds))?;
        let mut elapsed = 0.;
        for value in &mut seconds {
            elapsed += *value * 60.;
            *value = elapsed;
        }
        Ok((metrics, PlaybackTimeline(seconds)))
    }

    fn measure(
        &mut self,
        operation: &Operation,
        paths: &[Toolpath],
        tools: &[Tool],
        mut times: Option<&mut Vec<f64>>,
    ) -> Result<ToolpathMetrics> {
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
        if !operation.gcode_command.trim().is_empty() {
            position = self.initial_position;
        }
        let mut metrics = ToolpathMetrics {
            machining_passes: Some(0),
            ..Default::default()
        };
        let mut in_feed_run = false;
        for portion in program.paths {
            let path = &paths[portion.index];
            let first = metrics.point_count;
            metrics.point_count += path.points.len();
            if let Some(times) = times.as_mut() {
                times.resize(metrics.point_count, 0.);
            }
            if portion.tool_change {
                metrics.tool_changes += 1;
                metrics.tool_change_minutes += self.machine.tool_change_seconds / 60.;
                if let Some(times) = times.as_mut() {
                    times[first] += self.machine.tool_change_seconds / 60.;
                }
                position = self.initial_position;
                in_feed_run = false;
            }
            let ranges = path.machining_passes();
            let mut passes_with_motion = HashSet::new();
            let mut feed_motion = false;
            let mut tap_cycles = 0;
            let mut cursor = first;
            for (block, point) in &program.lines[portion.lines] {
                let previous_cursor = cursor;
                let before = metrics.total_minutes();
                if let Some(point) = point {
                    ensure!(point.point_index < path.points.len(), "Invalid NC point index");
                    cursor = first + point.point_index;
                }
                let source_distance = point.and_then(|point| {
                    let previous = point.point_index.checked_sub(1)?;
                    Some(path.points[previous].distance_to(&path.points[point.point_index]))
                });
                for line in block.lines() {
                    match self.measure_line(&mut position, line, source_distance, &mut metrics)? {
                        MeasuredMotion::Rapid => in_feed_run = false,
                        MeasuredMotion::Feed => {
                            metrics.feed_runs += usize::from(!in_feed_run);
                            in_feed_run = true;
                            feed_motion = true;
                            if let (Some(point), Some(ranges)) = (point, ranges) {
                                let pass = ranges
                                    .partition_point(|span| span.moves.end <= point.point_index);
                                if let Some(span) = ranges
                                    .get(pass)
                                    .filter(|span| span.moves.contains(&point.point_index))
                                {
                                    passes_with_motion.insert(span.number);
                                }
                            }
                        }
                        MeasuredMotion::TapCycle => {
                            metrics.feed_runs += 1;
                            tap_cycles += 1;
                            in_feed_run = false;
                        }
                        MeasuredMotion::Stationary => {}
                    }
                }
                if let Some(times) = times.as_mut() {
                    let elapsed = metrics.total_minutes() - before;
                    let body = crate::arcs::split_seq_prefix(block).1;
                    if cursor > previous_cursor + 1
                        && (body.starts_with("G02 ") || body.starts_with("G03 "))
                    {
                        let steps = previous_cursor + 1..=cursor;
                        let length =
                            |i: usize| path.points[i - first - 1].distance_to(&path.points[i - first]);
                        let total: f64 = steps.clone().map(length).sum();
                        for i in steps {
                            times[i] += elapsed * length(i) / total;
                        }
                    } else {
                        times[cursor] += elapsed;
                    }
                }
            }
            if feed_motion && ranges.is_none() {
                metrics.machining_passes = None;
            } else if let Some(total) = metrics.machining_passes.as_mut() {
                *total += tap_cycles + passes_with_motion.len();
            }
            if path.operation == OperationType::Tapping {
                // Native tapping cycles return to the approach. The planner
                // supplies their nominal feed in, feed out and dwell time.
                let cycle = path.metrics_with_times(self.machine.rapid_feed_mm_min, |i, minutes| {
                    if let Some(times) = times.as_mut() {
                        if !matches!(path.points[i].move_type, openmill_core::MoveType::Rapid | openmill_core::MoveType::Retract) {
                            times[first + i] += minutes;
                        }
                    }
                });
                metrics.cut_distance_mm += cycle.cut_distance_mm;
                metrics.cut_minutes += cycle.cut_minutes;
                metrics.dwell_minutes += cycle.dwell_minutes;
            }
        }
        ensure!(metrics.total_minutes().is_finite(), "Invalid NC duration");
        self.active_tool = active_tool;
        self.position = position;
        Ok(metrics)
    }

    fn measure_line(
        &self,
        position: &mut Position,
        line: &str,
        source_distance: Option<f64>,
        metrics: &mut ToolpathMetrics,
    ) -> Result<MeasuredMotion> {
        let block = position.read(line);
        let Block {
            motion,
            words,
            feed,
            dwell,
            ..
        } = block;
        let Some(motion) = motion else {
            return Ok(MeasuredMotion::Stationary);
        };
        if motion == Motion::Tapping {
            return Ok(MeasuredMotion::TapCycle);
        }
        if motion == Motion::Dwell {
            let duration = dwell.or(words[0]).context("Posted dwell has no duration")?;
            let per_minute = if self.machine.post_processor == "Mach3"
                && self.machine.post_config.mach3_dwell_in_ms
            {
                60_000.
            } else {
                60.
            };
            metrics.dwell_minutes += duration / per_minute;
            return Ok(MeasuredMotion::Stationary);
        }

        let scale = units_scale(self.machine.post_config.units);
        if matches!(motion, Motion::Arc(_)) {
            let arc = crate::arcs::Arc::read(&block, position, scale)?;
            position.move_to(&self.table, words, scale)?;
            metrics.cut_distance_mm += arc.length();
            metrics.cut_minutes += arc.length() * scale / feed.context("Missing arc feed")?;
            return Ok(MeasuredMotion::Feed);
        }
        let start = position.complete();
        position.move_to(&self.table, words, scale)?;
        let travel = start.zip(position.complete()).map(|(from, to)| Distance {
            xyz: (to[0] - from[0])
                .hypot(to[1] - from[1])
                .hypot(to[2] - from[2]),
            a: (to[3] - from[3]).abs(),
            c: (to[4] - from[4]).abs(),
        });
        if motion == Motion::Rapid {
            if let Some(travel) = travel {
                metrics.rapid_distance_mm += travel.xyz;
                metrics.rapid_minutes += (travel.xyz / self.machine.rapid_feed_mm_min)
                    .max(travel.rotary_minutes(self.machine));
            }
            return Ok(MeasuredMotion::Rapid);
        }

        let feed: f64 = feed.context("Posted feed move has no F word")?;
        ensure!(
            feed.is_finite() && feed > 0.,
            "Posted feed move has an invalid F word"
        );
        metrics.cut_distance_mm += source_distance.unwrap_or(0.);
        if position.inverse_time {
            let units_per_minute = if inverse_seconds(self.machine) {
                60.
            } else {
                1.
            };
            metrics.cut_minutes += (feed * units_per_minute).recip();
        } else if let Some(travel) = travel {
            let xyz = if position.tcp {
                source_distance.unwrap_or(travel.xyz)
            } else {
                travel.xyz
            };
            let feed_minutes = if xyz > 0. {
                xyz * scale / feed
            } else {
                travel.a.hypot(travel.c) / feed
            };
            metrics.cut_minutes += feed_minutes.max(travel.rotary_minutes(self.machine));
        }
        let moved = travel.map_or_else(
            || source_distance.is_some_and(|distance| distance > 0.),
            |distance| distance.xyz > 0. || distance.a > 0. || distance.c > 0.,
        );
        Ok(if moved {
            MeasuredMotion::Feed
        } else {
            MeasuredMotion::Stationary
        })
    }
}

enum MeasuredMotion {
    Rapid,
    Feed,
    TapCycle,
    Stationary,
}

#[derive(Clone, Copy)]
struct Distance {
    xyz: f64,
    a: f64,
    c: f64,
}

impl Distance {
    fn rotary_minutes(&self, machine: &MachineConfig) -> f64 {
        (self.a / machine.rotary_feed_limits[0]).max(self.c / machine.rotary_feed_limits[1])
    }
}
