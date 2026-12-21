//! Feed formatting and inverse-time block duration.

use anyhow::{ensure, Context, Result};
use openmill_core::{JointSolver, MachineConfig, TableTable, Toolpath, ToolpathPoint};

/// Default rotary feed limit for profiles without axis feed settings [deg/min].
pub const MAX_ROTARY_VELOCITY: f64 = openmill_core::kinematics::types::DEFAULT_ROTARY_FEED_DEG_MIN;

/// Inverse minutes for the move between two tool poses. The block duration
/// accounts for machine XYZ travel, workpiece tip travel and each rotary
/// axis's feed limit. Invalid or stationary moves have no finite F word.
pub fn compute_inverse_time_feed(
    from: &ToolpathPoint,
    to: &ToolpathPoint,
    machine: &MachineConfig,
) -> Result<f64> {
    let tt = TableTable::new(machine.clone())?;
    let mut solver = JointSolver::new(&tt);
    let sf = solver.solve_point(&tt, from)?;
    let st = solver.solve_point(&tt, to)?;
    validate_rotary_feed_limits(machine.rotary_feed_limits)?;
    let f = block_time(
        &axis_delta(&sf, &st),
        from.distance_to(to),
        to.feed_rate,
        machine.rotary_feed_limits,
    )
    .recip();
    ensure!(
        f.is_finite() && f > 0.,
        "No finite inverse-time feed for this move"
    );
    Ok(f)
}

/// Context line attached when a point cannot be posted.
pub(crate) fn unreachable_msg(toolpath: &str, point_idx: usize) -> String {
    format!(
        "cannot post \"{toolpath}\" point #{point_idx}: no machine position reaches this \
         tool tip and axis — retilt the toolpath or widen the rotary limits"
    )
}

/// Inverse minutes for a move between solved joint vectors in mm and degrees,
/// with the default rotary feed limits. Invalid and stationary moves produce
/// no finite feed.
pub fn inverse_time_feed_from_joints(from: &[f64; 5], to: &[f64; 5], feed_mm_min: f64) -> f64 {
    block_time(
        &axis_delta(from, to),
        0.,
        feed_mm_min,
        [MAX_ROTARY_VELOCITY; 2],
    )
    .recip()
}

fn axis_delta(from: &[f64; 5], to: &[f64; 5]) -> [f64; 5] {
    std::array::from_fn(|i| (to[i] - from[i]).abs())
}

fn block_time(delta: &[f64; 5], tip_travel: f64, feed: f64, rates: [f64; 2]) -> f64 {
    if !feed.is_finite() || feed <= 0. || !delta.iter().all(|d| d.is_finite()) {
        return f64::NAN;
    }
    let xyz = delta[0].hypot(delta[1]).hypot(delta[2]);
    (xyz.max(tip_travel) / feed)
        .max(delta[3] / rates[0])
        .max(delta[4] / rates[1])
}

fn validate_rotary_feed_limits(rates: [f64; 2]) -> Result<()> {
    ensure!(
        rates.iter().all(|rate| rate.is_finite() && *rate > 0.),
        "Machine rotary feed limits for A and C must be finite and positive"
    );
    Ok(())
}

/// Retain up to six decimal places, while keeping the post's usual trailing
/// digits for round numbers.
pub(crate) fn format_feed(feed: f64, decimals: usize, point: usize) -> Result<String> {
    ensure!(
        feed.is_finite() && feed >= 0.000_001,
        "Point {point}: feed {feed} is outside NC feed precision"
    );
    let mut word = format!("{feed:.6}");
    let keep = word.find('.').unwrap() + 1 + decimals;
    while word.len() > keep && word.ends_with('0') {
        word.pop();
    }
    Ok(word)
}

/// Both the requested and the emitted feed must meet the configured minimum.
/// The factor converts one unit of the F word to internal planner units/min.
pub(crate) fn planner_feed_word(
    feed: f64,
    factor: f64,
    machine: &MachineConfig,
    controller: &str,
    point: usize,
) -> Result<String> {
    check_planner_minimum(feed * factor, machine, controller, point)?;
    let word = format_feed(feed, 4, point)?;
    let encoded = word.parse::<f64>()?;
    check_planner_minimum(encoded * factor, machine, controller, point)?;
    Ok(word)
}

fn check_planner_minimum(
    rate: f64,
    machine: &MachineConfig,
    controller: &str,
    point: usize,
) -> Result<()> {
    let minimum = if machine.post_processor == controller {
        machine.post_config.planner_min_feed
    } else {
        openmill_core::PostConfig::default().planner_min_feed
    };
    ensure!(
        minimum.is_finite() && minimum >= 0.,
        "{controller} planner minimum must be finite and non-negative"
    );
    ensure!(
        rate + minimum * 1e-12 >= minimum,
        "Point {point}: {controller} planner minimum is {minimum} in internal units/min, so it would speed up this move ({rate})"
    );
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum InverseTimeDialect {
    Standard,
    FluidNc,
    Centroid,
}

/// Returns no word if the endpoints coincide at the post's axis precision.
pub(crate) fn inverse_time_block(
    path: &Toolpath,
    point: usize,
    from: Option<[f64; 5]>,
    to: [f64; 5],
    machine: &MachineConfig,
    dialect: InverseTimeDialect,
) -> Result<Option<String>> {
    let from =
        from.with_context(|| format!("Point {point}: inverse-time motion needs a preceding pose"))?;
    let scale = crate::validation::units_scale(machine.post_config.units);
    let centroid = matches!(dialect, InverseTimeDialect::Centroid);
    let xyz_digits = if centroid && scale < 1. { 1e6 } else { 1e4 };
    let angle_digits = if centroid { 1e3 } else { 1e4 };
    let encoded = |joints: [f64; 5]| {
        std::array::from_fn(|axis| {
            if axis < 3 {
                (joints[axis] * scale * xyz_digits).round_ties_even() / (scale * xyz_digits)
            } else {
                (joints[axis] * angle_digits).round_ties_even() / angle_digits
            }
        })
    };
    let delta = axis_delta(&encoded(from), &encoded(to));
    if delta == [0.; 5] {
        return Ok(None);
    }
    validate_rotary_feed_limits(machine.rotary_feed_limits)?;
    let motion = &path.points[point];
    let tip_travel = path.points[point - 1].distance_to(motion);
    let minutes = block_time(
        &delta,
        tip_travel,
        motion.feed_rate,
        machine.rotary_feed_limits,
    );
    let mut f = minutes.recip();
    if matches!(dialect, InverseTimeDialect::FluidNc) {
        // The Cartesian planner scales F by the norm of the motor-axis delta.
        let planner_distance = delta.iter().fold(0_f64, |norm, &d| norm.hypot(d));
        return planner_feed_word(f, planner_distance, machine, "FluidNC", point).map(Some);
    }
    if centroid && inverse_seconds(machine) {
        f /= 60.;
    }
    format_feed(f, if centroid { 1 } else { 4 }, point).map(Some)
}

pub(crate) fn inverse_seconds(machine: &MachineConfig) -> bool {
    machine.post_processor == "Centroid" && machine.post_config.centroid_inverse_seconds
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_abs_diff_eq;
    use nalgebra::{Point3, Unit, Vector3};
    use openmill_core::{KinematicType, MoveType, RotaryAxis};

    fn default_machine() -> MachineConfig {
        openmill_core::kinematics::default_trunnion_config()
    }

    #[test]
    fn g93_linear_no_rotation() {
        // 10 mm linear move at F1000 mm/min, no rotation.
        // time = 10/1000 = 0.01 min → F = 100.
        let from = ToolpathPoint {
            position: Point3::new(0.0, 0.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 1000.0,
            move_type: MoveType::Linear,
        };
        let to = ToolpathPoint {
            position: Point3::new(10.0, 0.0, 0.0),
            orientation: Vector3::z_axis(),
            feed_rate: 1000.0,
            move_type: MoveType::Linear,
        };

        let f = compute_inverse_time_feed(&from, &to, &default_machine()).unwrap();
        assert_abs_diff_eq!(f, 100.0, epsilon = 1e-6);
    }

    #[test]
    fn near_singularity_clamps_feed() {
        // Two points with tool axis ~1° from vertical but different C angles.
        // IK gives ΔC ≈ 90°, clamped by MAX_ROTARY_VELOCITY → slow F.
        let a_rad = 1.0_f64.to_radians();
        let from = ToolpathPoint {
            position: Point3::new(0.0, 0.0, 0.0),
            orientation: Unit::new_normalize(Vector3::new(a_rad.sin(), 0.0, a_rad.cos())),
            feed_rate: 1000.0,
            move_type: MoveType::Linear,
        };
        let to = ToolpathPoint {
            position: Point3::new(1.0, 0.0, 0.0),
            orientation: Unit::new_normalize(Vector3::new(0.0, a_rad.sin(), a_rad.cos())),
            feed_rate: 1000.0,
            move_type: MoveType::Linear,
        };

        let f = compute_inverse_time_feed(&from, &to, &default_machine()).unwrap();

        // Without rotary clamping, pure-linear F ≈ 1000 (1 mm at 1000 mm/min).
        // With 90° C rotation at 3600 deg/min max, F ≈ 40.
        assert!(f < 100.0, "near-singularity should clamp F, got {f}");
        assert!(f > 1.0, "F should remain positive, got {f}");
    }

    /// An unreachable orientation is an error, not a silently-flattened move.
    #[test]
    fn unreachable_orientation_is_an_error() {
        let mut machine = default_machine();
        machine.axes = KinematicType::TableTable {
            a_axis: RotaryAxis {
                axis_vector: Vector3::x_axis(),
                min_angle: 0.0,
                max_angle: 5_f64.to_radians(),
                home_angle: 0.0,
            },
            c_axis: RotaryAxis {
                axis_vector: Vector3::z_axis(),
                min_angle: (-360_f64).to_radians(),
                max_angle: (360_f64).to_radians(),
                home_angle: 0.0,
            },
        };
        let tilt = 60_f64.to_radians();
        let pt = ToolpathPoint {
            position: Point3::origin(),
            orientation: Unit::new_normalize(Vector3::new(tilt.sin(), 0.0, tilt.cos())),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        };

        assert!(compute_inverse_time_feed(&pt, &pt, &machine).is_err());
    }

    /// The F word is derived from the joints actually emitted, so an unwound
    /// C (say 190°) is timed as the 10° move it is, not a 350° rewind.
    #[test]
    fn feed_uses_commanded_c_not_wrapped_c() {
        let from = [0.0, 0.0, 0.0, 30.0, 180.0];
        let unwound = [0.0, 0.0, 0.0, 30.0, 190.0];
        let wrapped = [0.0, 0.0, 0.0, 30.0, -170.0];

        let f_unwound = inverse_time_feed_from_joints(&from, &unwound, 1000.0);
        let f_wrapped = inverse_time_feed_from_joints(&from, &wrapped, 1000.0);

        // Larger F = faster move. The 10° step must be far quicker than the
        // 350° one.
        assert!(
            f_unwound > f_wrapped * 30.0,
            "unwound C should time as a short move: {f_unwound} vs {f_wrapped}"
        );
    }
}
