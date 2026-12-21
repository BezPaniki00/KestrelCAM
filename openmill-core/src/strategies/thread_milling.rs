use std::f64::consts::{PI, TAU};

use anyhow::{ensure, Result};
use nalgebra::Vector3;
use serde::{Deserialize, Serialize};

use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::tool::{Tool, ToolShape};
use crate::toolpath::{MoveType, OperationType, Toolpath, ToolpathPoint};

use super::drilling::{Hole, HoleClearance};
use super::traits::ToolpathStrategy;
use super::ThreadDirection;

/// Thread milling strategy.
///
/// Mill threads on a prepared bore or boss using a fixed-axis helix.
/// G1 segments retain the pitch and work with the existing controller posts.
pub struct ThreadMilling;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadMillingParams {
    /// Bore or boss centre at the top. The saved axis points into the feature.
    pub holes: Vec<Hole>,
    /// Major thread diameter [mm]. For external threads also the prepared boss OD.
    pub thread_diameter: f64,
    /// Prepared pilot bore [mm]. Used only for internal threads.
    #[serde(default)]
    pub pilot_diameter_mm: f64,
    /// Target root diameter [mm]. Used only for external threads.
    #[serde(default)]
    pub minor_diameter_mm: f64,
    /// Thread pitch [mm/rev].
    pub thread_pitch: f64,
    /// Total nominal thread length [mm].
    pub thread_depth: f64,
    /// Axial distance [mm] from the tool tip to the first tooth.
    #[serde(default)]
    pub tooth_offset_mm: f64,
    /// Cutting feed rate [mm/min].
    pub feed_rate: f64,
    /// Climb mill (`true`) vs conventional (`false`). Climb winds CCW for an
    /// internal right-hand thread when looking down the tool axis.
    pub climb: bool,
    /// Minimum number of straight-line segments per helix revolution.
    pub segments_per_rev: usize,
    /// Thread hand. Combined with `internal` it determines the helix
    /// winding direction; with `climb` it determines whether the cut
    /// runs climbing or conventional.
    #[serde(default)]
    pub thread_direction: ThreadDirection,
    /// Internal thread (`true`, default — threading inside a bore) vs
    /// external (`false` — threading the outside of a stud / boss).
    /// Flips the helix radius offset relative to the tool axis.
    #[serde(default = "default_internal")]
    pub internal: bool,
}

fn default_internal() -> bool {
    true
}

impl Default for ThreadMillingParams {
    fn default() -> Self {
        Self {
            holes: Vec::new(),
            thread_diameter: 0.0,
            pilot_diameter_mm: 0.0,
            minor_diameter_mm: 0.0,
            thread_pitch: 1.0,
            thread_depth: 5.0,
            tooth_offset_mm: 0.0,
            feed_rate: 300.0,
            climb: true,
            segments_per_rev: 36, // 10° per segment
            thread_direction: ThreadDirection::RightHand,
            internal: true,
        }
    }
}

impl ToolpathStrategy for ThreadMilling {
    type Params = ThreadMillingParams;

    fn name(&self) -> &str {
        "Thread Milling"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        machine: &MachineConfig,
        params: &ThreadMillingParams,
    ) -> Result<Vec<Toolpath>> {
        let ToolShape::ThreadMill {
            diameter,
            pitch: cutter_pitch,
            num_teeth,
            flute_length,
        } = tool.shape
        else {
            anyhow::bail!("Select a Thread Mill tool to generate this operation");
        };
        let pitch = params.thread_pitch;
        let depth = params.thread_depth;
        let offset = params.tooth_offset_mm;
        ensure!(
            [pitch, depth, params.thread_diameter, params.feed_rate, diameter, flute_length, tool.shank_diameter]
                .iter().all(|value| value.is_finite() && *value > 0.) && offset.is_finite() && offset >= 0.,
            "Thread depth, diameters, pitch and feed must be positive, with a non-negative tooth offset"
        );
        ensure!(
            num_teeth > 0,
            "Enter the number of axial teeth on the thread mill"
        );
        let tooth_span = (num_teeth - 1) as f64 * pitch;
        let travel = depth - tooth_span;
        if num_teeth > 1 {
            ensure!(
                (cutter_pitch - pitch).abs() <= 1e-6,
                "Multi-point tool pitch must match the thread pitch"
            );
            ensure!(travel + 1e-9 >= pitch, "The multi-point tool needs at least one full turn within the specified thread length");
        }
        ensure!(
            offset + tooth_span <= flute_length,
            "Thread mill teeth extend beyond its cutting length"
        );

        let tool_radius = diameter * 0.5;
        let major_radius = params.thread_diameter * 0.5;
        let (radius, clearance_radius) = if params.internal {
            let pilot = params.pilot_diameter_mm;
            ensure!(
                pilot.is_finite() && diameter < pilot && pilot < params.thread_diameter,
                "Enter a prepared pilot diameter greater than the cutter and smaller than the major thread diameter"
            );
            let radius = major_radius - tool_radius;
            if depth + offset >= flute_length {
                ensure!(
                    2. * radius + tool.shank_diameter < pilot,
                    "The thread mill shank does not clear the prepared pilot bore at this depth"
                );
            }
            (radius, 0.)
        } else {
            let root = params.minor_diameter_mm;
            ensure!(
                root.is_finite() && 0. < root && root < params.thread_diameter,
                "Enter a minor diameter smaller than the prepared boss diameter"
            );
            if depth + offset >= flute_length {
                ensure!(
                    root + diameter - tool.shank_diameter > params.thread_diameter,
                    "The thread mill shank does not clear the prepared boss at this depth"
                );
            }
            (root * 0.5 + tool_radius, major_radius + tool_radius + 0.5)
        };

        let roll_radius = (clearance_radius - radius).abs() * 0.5;
        let segments = (params.segments_per_rev.max(8) as f64).max(segments_for_radius(radius));
        let roll_steps = (segments_for_radius(roll_radius) * 0.5).ceil();
        let turns = travel / pitch;
        let steps = (turns * segments).ceil().max(1.);
        ensure!(
            (steps + 2. * roll_steps + 3.) * params.holes.len().max(1) as f64 <= 2_000_000.,
            "Thread milling path exceeds the two-million-point limit"
        );
        let clearance = HoleClearance::new(model, machine)?;
        // Looking from the shank, M3 climb milling runs CCW inside a bore
        // and CW around a boss. Thread hand then determines the axial travel.
        let winding = if params.climb == params.internal {
            1.
        } else {
            -1.
        };
        let axial_sign = if params.thread_direction == ThreadDirection::RightHand {
            winding
        } else {
            -winding
        };
        let mut paths = Vec::with_capacity(params.holes.len());

        for (index, hole) in params.holes.iter().enumerate() {
            crate::toolpath::cancellation::checkpoint()?;
            ensure!(
                hole.depth.is_finite() && hole.depth >= depth + offset,
                "Feature {} is shallower than the lowest tool position",
                index + 1
            );
            let approach_hole = Hole {
                axis: -hole.axis,
                ..hole.clone()
            };
            let (axis, safe) = clearance.approach(&approach_hole, index + 1)?;
            let z = axis.into_inner();
            let reference = if z.z.abs() > 0.9 {
                Vector3::x()
            } else {
                Vector3::z()
            };
            let u = (reference - z * reference.dot(&z)).normalize();
            let v = z.cross(&u);
            let top = hole.position - z * (offset + tooth_span);
            let bottom = hole.position - z * (offset + depth);
            let (start, end) = if axial_sign > 0. {
                (bottom, top)
            } else {
                (top, bottom)
            };
            let mut path = Toolpath::new(
                tool.id,
                OperationType::ThreadMilling,
                format!("Thread Milling — feature {}", index + 1),
            );
            path.rotary_clearance_z = Some(clearance.rotary_clearance_z);
            let mut append = |position, move_type, feed_rate| {
                path.points.push(ToolpathPoint {
                    position,
                    orientation: axis,
                    feed_rate,
                    move_type,
                });
            };
            let lead_feed = params.feed_rate * 0.5;
            let roll_centre = (radius + clearance_radius) * 0.5;
            let signed_roll = (radius - clearance_radius) * 0.5;
            append(safe + u * clearance_radius, MoveType::Rapid, 0.);
            append(start + u * clearance_radius, MoveType::Rapid, 0.);
            for step in 1..=roll_steps as usize {
                let angle = PI * (1. - step as f64 / roll_steps);
                let point = start + u * (roll_centre + signed_roll * angle.cos())
                    - v * (winding * roll_radius * angle.sin());
                append(point, MoveType::LeadIn, lead_feed);
            }
            let angle_end = winding * TAU * turns;
            for step in 1..=steps as usize {
                let fraction = step as f64 / steps;
                let (sin, cos) = (angle_end * fraction).sin_cos();
                let point = start.lerp(&end, fraction) + (u * cos + v * sin) * radius;
                append(point, MoveType::Linear, params.feed_rate);
            }
            let (sin, cos) = angle_end.sin_cos();
            let radial = u * cos + v * sin;
            let tangent = v * cos - u * sin;
            for step in 1..=roll_steps as usize {
                let angle = PI * step as f64 / roll_steps;
                let point = end
                    + radial * (roll_centre + signed_roll * angle.cos())
                    + tangent * (winding * roll_radius * angle.sin());
                append(point, MoveType::LeadOut, lead_feed);
            }
            append(safe + radial * clearance_radius, MoveType::Retract, 0.);
            path.finish_pass(2);
            paths.push(path);
        }
        Ok(paths)
    }
}

/// Keep the radial error of each chord below 0.01 mm.
fn segments_for_radius(radius: f64) -> f64 {
    let max_angle = 4. * (0.01 / (2. * radius)).sqrt().min(1.).asin();
    (TAU / max_angle).ceil().max(8.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StockShape, WorkpieceModel};
    use nalgebra::Point3;
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    fn empty_model() -> WorkpieceModel {
        let verts = vec![
            PPoint::<f32>::new(0.0, 0.0, 0.0),
            PPoint::<f32>::new(10.0, 0.0, 0.0),
            PPoint::<f32>::new(5.0, 10.0, 0.0),
        ];
        let tris = vec![[0u32, 1, 2]];
        WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
            },
        )
    }

    fn parameters() -> ThreadMillingParams {
        ThreadMillingParams {
            holes: vec![Hole {
                position: Point3::new(0., 0., 0.),
                axis: -Vector3::z(),
                depth: 6.,
            }],
            thread_diameter: 8.,
            pilot_diameter_mm: 6.8,
            minor_diameter_mm: 6.4,
            thread_pitch: 1.25,
            thread_depth: 3.2,
            segments_per_rev: 8,
            ..Default::default()
        }
    }

    fn cutter(teeth: usize) -> Tool {
        let mut tool = Tool::flat_end(1, "M8 thread mill", 4., 12.);
        tool.shape = ToolShape::ThreadMill {
            diameter: 4.,
            pitch: 1.25,
            num_teeth: teeth,
            flute_length: 12.,
        };
        tool
    }

    /// Includes the lead-in endpoint as the first point on the helix.
    fn helix(path: &Toolpath) -> &[ToolpathPoint] {
        let start = path
            .points
            .iter()
            .position(|point| point.move_type == MoveType::Linear)
            .unwrap();
        let count = path.points[start..]
            .iter()
            .take_while(|point| point.move_type == MoveType::Linear)
            .count();
        &path.points[start - 1..start + count]
    }

    #[test]
    fn keeps_pitch_on_the_fractional_turn_and_the_stored_axis_points_into_the_bore() {
        let machine = crate::kinematics::default_trunnion_config();
        let mut p = parameters();
        p.tooth_offset_mm = 0.30;
        let paths = ThreadMilling
            .generate(&empty_model(), &cutter(1), &machine, &p)
            .unwrap();
        let path = &paths[0];
        let h = helix(path);
        assert!(path.points[0].position.z >= 12.);
        assert!(path
            .points
            .iter()
            .all(|point| point.orientation == Vector3::z_axis()));
        assert!(path.rotary_clearance_z.is_some());
        assert!((h.first().unwrap().position.z + 3.50).abs() < 1e-10);
        assert!((h.last().unwrap().position.z + 0.30).abs() < 1e-10);
        assert_eq!(
            path.points.last().unwrap().position,
            path.points[0].position
        );
        let mut angle = 0.;
        for pair in h.windows(2) {
            let from = pair[0].position;
            let to = pair[1].position;
            let turn = (from.x * to.y - from.y * to.x).atan2(from.x * to.x + from.y * to.y);
            assert!(turn > 0.);
            let delta_z = to.z - from.z;
            assert!((delta_z - p.thread_pitch * turn / TAU).abs() < 1e-10);
            assert!((to.x.hypot(to.y) - 2.).abs() < 1e-10);
            assert!(2. * (1. - (turn * 0.5).cos()) <= 0.01);
            angle += turn;
        }
        assert!((angle / TAU - 3.2 / 1.25).abs() < 1e-10);
    }

    #[test]
    fn hand_and_cut_direction_set_both_components_of_the_helix() {
        let machine = crate::kinematics::default_trunnion_config();
        let mut p = parameters();
        for internal in [true, false] {
            p.internal = internal;
            for climb in [true, false] {
                p.climb = climb;
                for (hand, thread_sign) in [
                    (ThreadDirection::RightHand, 1.),
                    (ThreadDirection::LeftHand, -1.),
                ] {
                    p.thread_direction = hand;
                    let path = ThreadMilling
                        .generate(&empty_model(), &cutter(1), &machine, &p)
                        .unwrap()
                        .remove(0);
                    let h = helix(&path);
                    let turn_sign = if internal == climb { 1. } else { -1. };
                    let r = if internal { 2. } else { 5.2 };
                    let dz = h[1].position.z - h[0].position.z;
                    assert_eq!(h[1].position.y.signum(), turn_sign);
                    assert_eq!(dz.signum(), thread_sign * turn_sign);
                    assert!((h[1].position.x.hypot(h[1].position.y) - r).abs() < 1e-10);
                    if !internal {
                        for i in [0, 1, path.points.len() - 2, path.points.len() - 1] {
                            let p = path.points[i].position;
                            assert!((p.x.hypot(p.y) - 6.5).abs() < 1e-10);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn multi_point_uses_one_turn_for_three_pitches_and_rejects_mismatched_cutter() {
        let machine = crate::kinematics::default_trunnion_config();
        let mut p = parameters();
        p.thread_depth = 3.75;
        p.tooth_offset_mm = 0.4;
        let path = ThreadMilling
            .generate(&empty_model(), &cutter(3), &machine, &p)
            .unwrap()
            .remove(0);
        let h = helix(&path);
        let start = h.first().unwrap().position;
        let end = h.last().unwrap().position;
        assert!((start.z + 4.15).abs() < 1e-10);
        assert!((end.z - start.z - 1.25).abs() < 1e-10);
        assert!((end.xy() - start.xy()).norm() < 1e-10);
        p.thread_pitch = 1.;
        assert!(ThreadMilling
            .generate(&empty_model(), &cutter(3), &machine, &p)
            .unwrap_err()
            .to_string()
            .contains("tool pitch"));
    }

    #[test]
    fn rejects_missing_or_incompatible_dimensions_and_unbounded_resolution() {
        let machine = crate::kinematics::default_trunnion_config();
        let mut p = parameters();
        p.pilot_diameter_mm = 4.;
        assert!(ThreadMilling
            .generate(&empty_model(), &cutter(1), &machine, &p)
            .unwrap_err()
            .to_string()
            .contains("pilot diameter"));
        p.pilot_diameter_mm = 6.8;
        p.holes[0].depth = 3.;
        assert!(ThreadMilling
            .generate(&empty_model(), &cutter(1), &machine, &p)
            .unwrap_err()
            .to_string()
            .contains("shallower"));
        p.holes[0].depth = 6.;
        p.segments_per_rev = usize::MAX;
        assert!(ThreadMilling
            .generate(&empty_model(), &cutter(1), &machine, &p)
            .unwrap_err()
            .to_string()
            .contains("two-million-point"));
    }
}
