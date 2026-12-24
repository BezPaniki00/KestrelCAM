use anyhow::{ensure, Context, Result};
use nalgebra::{Point3, Unit, Vector3};
use serde::{Deserialize, Serialize};

use crate::kinematics::{JointSolver, MachineConfig, TableTable};
use crate::model::WorkpieceModel;
use crate::tool::Tool;
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};

use super::traits::ToolpathStrategy;

/// 5-Axis Drilling.
///
/// Moves the tool to a hole position, aligns with the hole axis, and
/// expands the canned-cycle equivalent of the chosen [`CycleType`] into
/// explicit motion and dwell blocks. The post processors
/// see those blocks (not e.g. a `G83` canned cycle), so output is
/// verbose but works on every dialect — and the simulator can replay
/// every peck visually.
pub struct Drilling5Axis;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub position: Point3<f64>,
    /// Tool axis points out of the hole for drilling and tapping.
    pub axis: Vector3<f64>,
    pub depth: f64,
}

/// Drilling canned-cycle variant. Each maps to a specific Fanuc / ISO
/// G-code in pro CAM output; here we expand each into the equivalent
/// motion sequence so any dialect renders correctly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CycleType {
    /// **G81** — straight plunge to depth, rapid retract.
    Drill,
    /// **G82** — plunge to depth, dwell at bottom, rapid retract.
    /// Use for counter-bores and flat-bottomed holes.
    CounterBore,
    /// **G83** — deep-hole peck: full retract to clearance between
    /// pecks to evacuate chips. Slower but bulletproof.
    Peck,
    /// **G73** — chip-break peck: short retract (a few mm) between
    /// pecks, just enough to snap the chip. Faster than `Peck`,
    /// preferred for ductile materials.
    ChipBreak,
    /// **G85** — feed in, feed out at the same cutting rate.
    /// Reams the hole on both directions; common for precision bores.
    Bore,
}

impl Default for CycleType {
    fn default() -> Self {
        CycleType::Drill
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrillingParams {
    pub holes: Vec<Hole>,
    pub feed_rate: f64,
    /// Dwell at the bottom of the hole [s]. Used by `CounterBore`
    /// and as the per-peck dwell on `Peck` / `ChipBreak`.
    pub dwell: f64,
    /// Cycle variant — defaults to a plain `Drill` (G81) so legacy
    /// jobs round-trip unchanged.
    #[serde(default)]
    pub cycle: CycleType,
    /// Peck depth per pass [mm]. Used by `Peck` and `ChipBreak`. `0.0`
    /// falls back to depth / 4.
    #[serde(default)]
    pub peck_depth: f64,
    /// Retract distance between pecks for `ChipBreak` cycles [mm].
    /// Fanuc default is ~0.5–1.0 mm.
    #[serde(default)]
    pub chipbreak_retract: f64,
    /// Distance to drill past the hole bottom on through-holes [mm].
    /// Clears the burr on the underside. `0.0` stops exactly at depth.
    #[serde(default)]
    pub break_through: f64,
}

impl Default for DrillingParams {
    fn default() -> Self {
        Self {
            holes: Vec::new(),
            feed_rate: 100.0,
            dwell: 0.0,
            cycle: CycleType::Drill,
            peck_depth: 0.0,
            chipbreak_retract: 0.5,
            break_through: 0.0,
        }
    }
}

impl ToolpathStrategy for Drilling5Axis {
    type Params = DrillingParams;

    fn name(&self) -> &str {
        "5-Axis Drilling"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        machine: &MachineConfig,
        params: &DrillingParams,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            params.feed_rate.is_finite() && params.feed_rate > 0.,
            "Drilling feed must be positive"
        );
        ensure!(
            params.break_through.is_finite() && params.break_through >= 0.,
            "Drilling breakthrough must be finite and non-negative"
        );
        if matches!(params.cycle, CycleType::Peck | CycleType::ChipBreak) {
            ensure!(
                params.peck_depth.is_finite() && params.peck_depth >= 0.,
                "Peck depth must be finite and non-negative"
            );
        }
        if params.cycle == CycleType::ChipBreak {
            ensure!(
                params.chipbreak_retract.is_finite() && params.chipbreak_retract > 0.,
                "Chip-break retract must be positive"
            );
        }
        let dwell_ms = if matches!(
            params.cycle,
            CycleType::CounterBore | CycleType::Peck | CycleType::ChipBreak
        ) {
            let milliseconds = (params.dwell * 1000.).round();
            ensure!(
                params.dwell == 0. || (1. ..=f64::from(u32::MAX)).contains(&milliseconds),
                "Drilling dwell must be zero or a positive duration representable in milliseconds"
            );
            milliseconds as u32
        } else {
            0
        };
        let clearance = HoleClearance::new(model, machine)?;
        let mut paths = Vec::new();
        let mut point_budget = 2_000_000;
        for (index, hole) in params.holes.iter().enumerate() {
            crate::toolpath::cancellation::checkpoint()?;
            let (axis, safe_start) = clearance.approach(hole, index + 1)?;
            let mut path = Toolpath::new(
                tool.id,
                OperationType::Drilling,
                format!("5-Axis Drilling — hole {}", index + 1),
            );
            path.rotary_clearance_z = Some(clearance.rotary_clearance_z);
            expand_hole(
                &mut path,
                hole,
                params,
                dwell_ms,
                axis,
                safe_start,
                point_budget,
            )?;
            point_budget -= path.points.len();
            paths.push(path);
        }

        Ok(paths)
    }
}

/// Stock and part clearance for fixed-axis operations around a feature.
pub(super) struct HoleClearance {
    table: TableTable,
    corners: [Point3<f64>; 8],
    pub(super) rotary_clearance_z: f64,
}

const CLEARANCE_MM: f64 = 10.;

impl HoleClearance {
    pub(super) fn new(model: &WorkpieceModel, machine: &MachineConfig) -> Result<Self> {
        let stock = model.stock_aabb();
        let min = stock.mins.coords.inf(&model.aabb.mins.coords).cast::<f64>();
        let max = stock.maxs.coords.sup(&model.aabb.maxs.coords).cast::<f64>();
        let corners: [Point3<f64>; 8] = std::array::from_fn(|i| {
            Point3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        });
        let pivot = machine.pivot_offset;
        // All orientations of a point about the trunnion pivot lie on a
        // sphere. Bound the rotating stock and part before any table index.
        let rotary_clearance_z = pivot.z
            + CLEARANCE_MM
            + corners
                .iter()
                .map(|p| (p.coords - pivot).norm())
                .fold(0., f64::max);
        ensure!(
            rotary_clearance_z.is_finite(),
            "Invalid stock or trunnion pivot for the hole cycle"
        );
        let table = TableTable::new(machine.clone())?;
        Ok(Self { table, corners, rotary_clearance_z })
    }

    pub(super) fn approach(&self, hole: &Hole, number: usize) -> Result<(Unit<Vector3<f64>>, Point3<f64>)> {
        let axis_length = hole.axis.norm();
        ensure!(
            axis_length.is_finite()
                && axis_length > 0.
                && hole
                    .position
                    .iter()
                    .all(|coordinate| coordinate.is_finite()),
            "Hole {} position and axis must be finite, with a nonzero axis",
            number
        );
        let axis = Unit::new_normalize(hole.axis);
        let [_, _, hole_z, a, c] = JointSolver::new(&self.table)
            .solve(&self.table, &hole.position, &axis)
            .with_context(|| format!("Cannot reach the axis of hole {}", number))?;
        let stock_z = self.corners
            .iter()
            .map(|p| self.table.linear_axes(p, a, c)[2])
            .fold(f64::NEG_INFINITY, f64::max);
        let clearance = CLEARANCE_MM + (stock_z - hole_z).max(0.);
        let safe_start = hole.position + axis.into_inner() * clearance;
        Ok((axis, safe_start))
    }
}

/// Expand one hole into the right motion sequence for the selected cycle.
fn expand_hole(
    tp: &mut Toolpath,
    hole: &Hole,
    params: &DrillingParams,
    dwell_ms: u32,
    axis: Unit<Vector3<f64>>,
    safe_start: Point3<f64>,
    point_budget: usize,
) -> Result<()> {
    let total_depth = hole.depth + params.break_through;
    ensure!(
        hole.depth.is_finite() && hole.depth > 0. && total_depth.is_finite(),
        "Drilling depth must be finite and positive"
    );
    let peck = effective_peck(params.peck_depth, total_depth);
    let peck_count = (total_depth / peck).ceil().max(1.);
    let predicted = if matches!(params.cycle, CycleType::Peck | CycleType::ChipBreak) {
        2. + peck_count * 4.
    } else {
        4.
    };
    ensure!(
        predicted <= point_budget as f64,
        "Drilling path exceeds the two-million-point limit"
    );

    let bottom = hole.position - axis.into_inner() * total_depth;
    let feed = params.feed_rate;

    // Rapid to clearance, aligned with the hole.
    tp.points.push(ToolpathPoint {
        position: safe_start,
        orientation: axis,
        feed_rate: 0.0,
        move_type: MoveType::Rapid,
    });

    match params.cycle {
        CycleType::Drill => {
            plunge_to(tp, bottom, axis, feed);
            retract_rapid(tp, safe_start, axis);
        }
        CycleType::CounterBore => {
            plunge_to(tp, bottom, axis, feed);
            dwell_at(tp, bottom, axis, dwell_ms);
            retract_rapid(tp, safe_start, axis);
        }
        CycleType::Peck => {
            // Full-retract peck: every peck dives `peck_depth` further,
            // then rapids back to safe_start to clear chips, then
            // rapids back to just above the last peck and resumes.
            let mut depth_done = 0.0_f64;
            for step in 1..=peck_count as usize {
                let next = peck_end(step, peck, total_depth);
                let target = hole.position - axis.into_inner() * next;
                // Rapid down to just above the previous bottom (skip on
                // first peck — we're already at safe_start).
                if depth_done > 0.0 {
                    let above = hole.position - axis.into_inner() * (depth_done - 0.5).max(0.0);
                    tp.points.push(ToolpathPoint {
                        position: above,
                        orientation: axis,
                        feed_rate: 0.0,
                        move_type: MoveType::Rapid,
                    });
                }
                plunge_to(tp, target, axis, feed);
                dwell_at(tp, target, axis, dwell_ms);
                retract_rapid(tp, safe_start, axis);
                if next == total_depth {
                    break;
                }
                depth_done = next;
            }
        }
        CycleType::ChipBreak => {
            // Short-retract peck: after each `peck_depth` worth of
            // cutting, retract `chipbreak_retract` mm then continue.
            // No full retract until the end.
            let kick = params.chipbreak_retract;
            for step in 1..=peck_count as usize {
                let next = peck_end(step, peck, total_depth);
                let target = hole.position - axis.into_inner() * next;
                plunge_to(tp, target, axis, feed);
                dwell_at(tp, target, axis, dwell_ms);
                if next == total_depth {
                    break;
                }
                let lifted = hole.position - axis.into_inner() * (next - kick).max(0.0);
                tp.points.push(ToolpathPoint {
                    position: lifted,
                    orientation: axis,
                    feed_rate: 0.0,
                    move_type: MoveType::Rapid,
                });
            }
            retract_rapid(tp, safe_start, axis);
        }
        CycleType::Bore => {
            // Plunge at cutting feed, then feed *out* at the same
            // rate — reams the hole on the way back up.
            plunge_to(tp, bottom, axis, feed);
            tp.points.push(ToolpathPoint {
                position: safe_start,
                orientation: axis,
                feed_rate: feed,
                move_type: MoveType::LeadOut,
            });
        }
    }
    Ok(())
}

fn plunge_to(tp: &mut Toolpath, target: Point3<f64>, axis: Unit<Vector3<f64>>, feed: f64) {
    let pass_start = tp.points.len();
    tp.points.push(ToolpathPoint {
        position: target,
        orientation: axis,
        feed_rate: feed,
        move_type: MoveType::LeadIn,
    });
    tp.finish_pass(pass_start);
}

pub(super) fn dwell_at(tp: &mut Toolpath, position: Point3<f64>, axis: Unit<Vector3<f64>>, milliseconds: u32) {
    if milliseconds > 0 {
        tp.points.push(ToolpathPoint {
            position,
            orientation: axis,
            feed_rate: 0.,
            move_type: MoveType::Dwell { milliseconds },
        });
    }
}

fn retract_rapid(tp: &mut Toolpath, safe_start: Point3<f64>, axis: Unit<Vector3<f64>>) {
    tp.points.push(ToolpathPoint {
        position: safe_start,
        orientation: axis,
        feed_rate: 0.0,
        move_type: MoveType::Retract,
    });
}

/// Use the user's peck depth if set, else a quarter of the total depth.
fn effective_peck(user_peck: f64, total_depth: f64) -> f64 {
    if user_peck > 0. {
        user_peck
    } else {
        (total_depth * 0.25).max(0.5)
    }
}

pub(super) fn peck_end(step: usize, peck: f64, total_depth: f64) -> f64 {
    let next = step as f64 * peck;
    if next >= total_depth * (1. - 8. * f64::EPSILON) {
        total_depth
    } else {
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StockShape, WorkpieceModel};
    use parry3d::{math::Point as PPoint, shape::TriMesh};

    fn dummy_model() -> WorkpieceModel {
        let v = vec![
            PPoint::new(0.0, 0.0, 0.0),
            PPoint::new(1.0, 0.0, 0.0),
            PPoint::new(0.0, 1.0, 0.0),
        ];
        let i = vec![[0u32, 1, 2]];
        WorkpieceModel::new(
            TriMesh::new(v, i),
            StockShape::BoundingBox {
                margin: Vector3::new(0.0, 0.0, 0.0),
            },
        )
    }

    fn one_hole(params: DrillingParams) -> Toolpath {
        let tool = Tool::flat_end(1, "t", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let mut p = params;
        p.holes.push(Hole {
            position: Point3::new(0.0, 0.0, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            depth: 10.0,
        });
        Drilling5Axis
            .generate(&dummy_model(), &tool, &machine, &p)
            .unwrap()
            .remove(0)
    }

    #[test]
    fn drill_cycle_has_three_points() {
        let tp = one_hole(DrillingParams {
            cycle: CycleType::Drill,
            feed_rate: 100.0,
            ..DrillingParams::default()
        });
        assert_eq!(tp.points.len(), 3); // rapid, plunge, retract
    }

    #[test]
    fn dwell_is_stationary_and_counted_at_the_bottom_of_each_step() {
        for (cycle, bottoms) in [
            (CycleType::CounterBore, vec![-10.]),
            (CycleType::Peck, vec![-3., -6., -9., -10.]),
            (CycleType::ChipBreak, vec![-3., -6., -9., -10.]),
        ] {
            let path = one_hole(DrillingParams {
                cycle,
                dwell: 1.25,
                peck_depth: 3.,
                ..DrillingParams::default()
            });
            let overridden = path.with_op_feeds(350., 90.);
            overridden.validate_dwells().unwrap();
            let actual: Vec<_> = overridden
                .points
                .windows(2)
                .filter_map(|pair| {
                    let MoveType::Dwell { milliseconds } = pair[1].move_type else {
                        return None;
                    };
                    assert_eq!(milliseconds, 1250);
                    assert_eq!(pair[0].move_type, MoveType::LeadIn);
                    assert_eq!(pair[0].feed_rate, 90.);
                    Some(pair[1].position.z)
                })
                .collect();
            assert_eq!(actual, bottoms);
            assert!(
                (overridden.metrics(5000.).dwell_minutes * 60. - (actual.len() as f64) * 1.25)
                    .abs()
                    < 1e-10
            );
        }
    }

    #[test]
    fn peck_cycle_splits_into_multiple_plunges() {
        let tp = one_hole(DrillingParams {
            cycle: CycleType::Peck,
            feed_rate: 100.0,
            peck_depth: 2.0,
            ..DrillingParams::default()
        });
        // 10 mm hole / 2 mm pecks = 5 pecks. Each peck is plunge + retract,
        // first preceded by rapid down (skipped on iter 0). +1 initial rapid.
        let plunges = tp
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::LeadIn)
            .count();
        assert_eq!(plunges, 5);
    }

    #[test]
    fn chipbreak_short_retracts_between_pecks() {
        let tp = one_hole(DrillingParams {
            cycle: CycleType::ChipBreak,
            feed_rate: 100.0,
            peck_depth: 2.0,
            chipbreak_retract: 0.5,
            ..DrillingParams::default()
        });
        // 5 plunges + 4 chip-break lifts + 1 initial rapid + 1 final retract.
        assert!(tp.points.len() >= 5 + 4 + 1 + 1);
    }

    #[test]
    fn bore_feeds_out_at_cutting_rate() {
        let tp = one_hole(DrillingParams {
            cycle: CycleType::Bore,
            feed_rate: 100.0,
            ..DrillingParams::default()
        });
        // The last move is fed back to the same axial clearance.
        let last = tp.points.last().unwrap();
        assert_eq!(last.move_type, MoveType::LeadOut);
        assert!((last.feed_rate - 100.0).abs() < 1e-6);
    }

    #[test]
    fn break_through_overshoots_bottom() {
        let tp = one_hole(DrillingParams {
            cycle: CycleType::Drill,
            feed_rate: 100.0,
            break_through: 2.0,
            ..DrillingParams::default()
        });
        // The plunge target should be at z = -(10 + 2) = -12.
        let bottom_z = tp
            .points
            .iter()
            .map(|p| p.position.z)
            .fold(f64::INFINITY, f64::min);
        assert!((bottom_z - (-12.0)).abs() < 1e-6, "bottom z = {bottom_z}");
    }

    #[test]
    fn legacy_drilling_json_without_cycle_fields_deserializes_and_generates() {
        let json = r#"{"holes":[{"position":[0.0,0.0,5.0],"axis":[0.0,0.0,1.0],"depth":8.0}],"feed_rate":120.0,"dwell":0.5}"#;
        let params: DrillingParams = serde_json::from_str(json).unwrap();
        assert_eq!(params.cycle, CycleType::Drill);
        assert_eq!(params.peck_depth, 0.0);
        assert_eq!(params.chipbreak_retract, 0.0);
        assert_eq!(params.break_through, 0.0);
        let tp = one_hole(params);
        assert!(tp.points.len() >= 3);
    }
}
