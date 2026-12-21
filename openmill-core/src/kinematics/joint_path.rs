//! Joint-space path solving: continuity-aware selection between IK branches.
//!
//! [`InverseKinematics::ik`] answers a *pointwise* question — "which joint
//! vectors put the tool here, pointing there?" — and can legitimately return
//! two answers.  Picking `solutions[0]` at every point independently is what
//! produces the two classic trunnion accidents:
//!
//! 1. **C wrap-around.**  `C = atan2(dx, dy)` lives in (−180°, 180°].  A path
//!    that crosses the ±180° seam jumps from `+179.9°` to `−179.9°`, and the
//!    control obediently rewinds the table ~360° in the middle of a cut.
//! 2. **Branch flip.**  When travel limits filter the two solutions
//!    differently between adjacent points, the chosen branch can switch from
//!    `(A, C)` to `(−A, C ± 180°)` — the same tool orientation reached by
//!    flipping the table over, mid-cut.
//!
//! Both are *geometrically correct* point by point, which is exactly why they
//! survive a naive verifier.  [`JointSolver`] fixes them by carrying the
//! previous joint vector and choosing the candidate closest to it, after
//! unwinding C by whole turns wherever the C axis has the travel to allow it.
//!
//! ```no_run
//! # use openmill_core::{JointSolver, TableTable, Toolpath};
//! # fn demo(tt: &TableTable, toolpath: &Toolpath) -> anyhow::Result<()> {
//! let mut solver = JointSolver::new(tt);
//! for pt in &toolpath.points {
//!     let [x, y, z, a, c] = solver.solve_point(tt, pt)?;
//!     // …emit a block…
//! }
//! # Ok(()) }
//! ```
//!
//! A solver instance describes one continuous run of the machine, so reset it
//! (or make a new one) whenever the program is allowed to reposition freely —
//! in practice, at every toolpath boundary.

use anyhow::Result;
use nalgebra::{Point3, Unit, Vector3};

use super::table_table::TableTable;
use super::traits::InverseKinematics;
use super::types::{IkError, SINGULARITY_THRESHOLD};
use crate::toolpath::{Toolpath, ToolpathPoint};

/// Cosine of the exact vertical direction. The solver uses the transverse
/// component for its singularity test to distinguish small nonzero tilts.
pub const VERTICAL_AXIS_TOL: f64 = 1.0;

/// How many whole turns of C to consider when unwinding.  ±2 covers any axis
/// with up to ±720° of travel.
const MAX_C_TURNS: i32 = 2;

/// Stateful joint-space solver: picks the IK branch nearest the previous pose.
///
/// See the [module docs](self) for why pointwise IK is not enough.
#[derive(Debug, Clone)]
pub struct JointSolver {
    /// Last accepted joint vector, or `None` at the start of a run.
    prev: Option<[f64; 5]>,
    a_home_deg: f64,
    c_home_deg: f64,
}

impl JointSolver {
    /// Start a run seeded from the machine's home rotary position.
    pub fn new(tt: &TableTable) -> Self {
        let (a_home_deg, c_home_deg) = tt.home_joints_deg();
        JointSolver {
            prev: None,
            a_home_deg,
            c_home_deg,
        }
    }

    /// Start a run continuing from a known joint vector — e.g. the last point
    /// of the preceding toolpath, when the two are known to run back-to-back.
    pub fn continuing_from(joints: [f64; 5]) -> Self {
        JointSolver {
            prev: Some(joints),
            a_home_deg: joints[3],
            c_home_deg: joints[4],
        }
    }

    /// Forget the previous pose; the next solve is treated as a fresh start.
    pub fn reset(&mut self) {
        self.prev = None;
    }

    /// The most recently solved joint vector, if any.
    pub fn last(&self) -> Option<[f64; 5]> {
        self.prev
    }

    /// Rotary pose to stay continuous with: the previous solution, or home.
    fn reference_rotaries(&self) -> (f64, f64) {
        match self.prev {
            Some(j) => (j[3], j[4]),
            None => (self.a_home_deg, self.c_home_deg),
        }
    }

    /// Solve a [`ToolpathPoint`].  Convenience wrapper over [`Self::solve`].
    pub fn solve_point(&mut self, tt: &TableTable, pt: &ToolpathPoint) -> Result<[f64; 5]> {
        self.solve(tt, &pt.position, &pt.orientation)
    }

    /// Resolve `[X mm, Y mm, Z mm, A deg, C deg]` for a tool tip and axis,
    /// choosing whichever reachable solution is closest to the previous pose.
    ///
    /// # Errors
    ///
    /// Propagates [`IkError::OutOfLimits`] when the orientation cannot be
    /// reached at all.  **This is deliberately fatal.**  The obvious
    /// alternative — substituting A = 0, C = 0 so that "the program still
    /// runs" — emits a block whose geometry is wrong by the full commanded
    /// tilt: a point that wanted A = 60° gets cut with the table flat, which
    /// is a gouge or a crash, not a degraded finish.  A post-processor that
    /// cannot express a move must refuse to write it.
    pub fn solve(
        &mut self,
        tt: &TableTable,
        tool_tip: &Point3<f64>,
        tool_axis: &Unit<Vector3<f64>>,
    ) -> Result<[f64; 5]> {
        let (prev_a, prev_c) = self.reference_rotaries();

        // ── Vertical tool axis ────────────────────────────────────────────
        // A is pinned at 0° for +Z and ±180° for -Z, leaving C free.
        // Hold the previous C rather than snapping to 0°,
        // so a vertical retract in the middle of a tilted path doesn't order
        // a full-speed table rewind for no cutting benefit.  The linear axes
        // are then recomputed for that held C — at A = 0 the C table still
        // swings the workpiece under the spindle, so XYZ genuinely depends on
        // it.
        if tool_axis.x.hypot(tool_axis.y) < SINGULARITY_THRESHOLD {
            let a = if tool_axis.z >= 0. {
                [0., 0.]
            } else {
                [180., -180.]
            }
            .into_iter()
            .filter(|a: &f64| tt.a_in_limits(a.to_radians()))
            .min_by(|a, b| (a - prev_a).abs().total_cmp(&(b - prev_a).abs()))
            .ok_or(IkError::OutOfLimits)?;
            let c = self.clamp_c(tt, prev_c);
            let [x, y, z] = tt.linear_axes(tool_tip, a, c);
            let joints = [x, y, z, a, c];
            self.prev = Some(joints);
            return Ok(joints);
        }

        // ── Tilted tool axis ──────────────────────────────────────────────
        // `ik` has already dropped any branch outside the rotary limits and
        // errors when none survive; that error travels straight up.
        let solutions = tt.ik(tool_tip, tool_axis)?;

        let mut best: Option<([f64; 5], f64)> = None;
        for sol in &solutions {
            // Unwinding C by whole turns leaves the orientation and the linear
            // axes untouched — Rz(C + 360°k) ≡ Rz(C) — so the solution's own
            // XYZ carries over unchanged and only the C word differs.
            for k in -MAX_C_TURNS..=MAX_C_TURNS {
                let c = sol[4] + 360.0 * f64::from(k);
                if !tt.c_in_limits(c.to_radians()) {
                    continue;
                }
                // Total rotary travel from the previous pose.  A and C are
                // both in degrees and both carry the table, so an unweighted
                // sum is the right notion of "nearest".
                let cost = (sol[3] - prev_a).abs() + (c - prev_c).abs();
                if best.as_ref().is_none_or(|(_, best_cost)| cost < *best_cost) {
                    best = Some(([sol[0], sol[1], sol[2], sol[3], c], cost));
                }
            }
        }

        let (joints, _) = best.ok_or(IkError::OutOfLimits)?;
        self.prev = Some(joints);
        Ok(joints)
    }

    /// Fold a free C angle into the axis' travel, for the vertical case where
    /// any C is geometrically valid.
    fn clamp_c(&self, tt: &TableTable, c_deg: f64) -> f64 {
        let (lo, hi) = tt.c_limits();
        if !lo.is_finite() || !hi.is_finite() {
            return c_deg;
        }
        c_deg.clamp(lo.to_degrees(), hi.to_degrees())
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinematics::default_machines::default_trunnion_config;
    use crate::kinematics::types::{AxisLimits, KinematicType, MachineConfig, RotaryAxis};
    use crate::toolpath::MoveType;
    use approx::assert_abs_diff_eq;

    /// Tool axis tilted `a_deg` from vertical, swung to `c_deg` about Z.
    fn axis_at(a_deg: f64, c_deg: f64) -> Unit<Vector3<f64>> {
        let (a, c) = (a_deg.to_radians(), c_deg.to_radians());
        Unit::new_normalize(Vector3::new(a.sin() * c.sin(), a.sin() * c.cos(), a.cos()))
    }

    fn machine_with_c_limits(min_deg: f64, max_deg: f64) -> MachineConfig {
        let mut cfg = default_trunnion_config();
        cfg.axes = KinematicType::TableTable {
            a_axis: RotaryAxis {
                axis_vector: Vector3::x_axis(),
                min_angle: (-120_f64).to_radians(),
                max_angle: (120_f64).to_radians(),
                home_angle: 0.0,
            },
            c_axis: RotaryAxis {
                axis_vector: Vector3::z_axis(),
                min_angle: min_deg.to_radians(),
                max_angle: max_deg.to_radians(),
                home_angle: 0.0,
            },
        };
        cfg.travel_limits = AxisLimits {
            x: (-500.0, 500.0),
            y: (-500.0, 500.0),
            z: (-500.0, 500.0),
        };
        cfg
    }

    // ── C seam crossing ───────────────────────────────────────────────────────

    /// Walking the tool axis across the ±180° C seam must produce a small,
    /// monotonic C change — not a ~360° rewind.
    #[test]
    fn crossing_c_seam_unwinds_instead_of_rewinding() {
        let tt = TableTable::new(machine_with_c_limits(-360.0, 360.0)).unwrap();
        // Seed just short of the seam on the +A branch, as a real path
        // arriving at the seam would be. (From a cold start the −A branch is
        // genuinely closer to home and would be picked instead — correct, but
        // not what this test is about.)
        let mut solver = JointSolver::continuing_from([0.0, 0.0, 0.0, 30.0, 165.0]);
        let tip = Point3::new(5.0, 0.0, 0.0);

        // 170° → 190°, i.e. straight through the seam in 5° steps.
        let mut prev_c: Option<f64> = None;
        let mut max_step: f64 = 0.0;
        for i in 0..=4 {
            let c_target = 170.0 + 5.0 * f64::from(i);
            let joints = solver.solve(&tt, &tip, &axis_at(30.0, c_target)).unwrap();
            if let Some(pc) = prev_c {
                max_step = max_step.max((joints[4] - pc).abs());
            }
            prev_c = Some(joints[4]);
        }

        assert!(
            max_step < 10.0,
            "C should step smoothly across the seam, largest step was {max_step}°"
        );
        // The far side of the seam is reached by continuing past +180°, not by
        // jumping back to −170°.
        assert_abs_diff_eq!(prev_c.unwrap(), 190.0, epsilon = 1e-6);
    }

    /// Without room to unwind, a seam crossing is still solved — the guarantee
    /// is only that we never pick a *worse* branch than the naive one.
    #[test]
    fn seam_crossing_on_limited_c_axis_still_solves() {
        let tt = TableTable::new(machine_with_c_limits(-180.0, 180.0)).unwrap();
        let mut solver = JointSolver::continuing_from([0.0, 0.0, 0.0, 30.0, 165.0]);
        let tip = Point3::new(5.0, 0.0, 0.0);

        solver.solve(&tt, &tip, &axis_at(30.0, 175.0)).unwrap();
        let joints = solver.solve(&tt, &tip, &axis_at(30.0, 185.0)).unwrap();
        assert!(tt.c_in_limits(joints[4].to_radians()));
    }

    // ── Branch stability ──────────────────────────────────────────────────────

    /// Adjacent points on a smooth path must stay on one A branch rather than
    /// flipping the table over between them.
    #[test]
    fn branch_does_not_flip_between_adjacent_points() {
        let tt = TableTable::new(machine_with_c_limits(-360.0, 360.0)).unwrap();
        let mut solver = JointSolver::new(&tt);
        let tip = Point3::new(0.0, 0.0, 0.0);

        let first = solver.solve(&tt, &tip, &axis_at(25.0, 40.0)).unwrap();
        let second = solver.solve(&tt, &tip, &axis_at(26.0, 41.0)).unwrap();

        assert!(
            first[3].signum() == second[3].signum(),
            "A flipped sign between adjacent points: {first:?} → {second:?}"
        );
        assert!(
            (second[3] - first[3]).abs() < 5.0,
            "A jumped: {first:?} → {second:?}"
        );
        assert!(
            (second[4] - first[4]).abs() < 5.0,
            "C jumped: {first:?} → {second:?}"
        );
    }

    /// A secondary-branch predecessor keeps its branch when both are legal.
    #[test]
    fn negative_a_branch_is_retained_when_nearest() {
        let tt = TableTable::new(machine_with_c_limits(-360.0, 360.0)).unwrap();
        let tip = Point3::new(0.0, 0.0, 0.0);

        // Seed on the negative-A branch.
        let mut solver = JointSolver::continuing_from([0.0, 0.0, 0.0, -30.0, -140.0]);
        let joints = solver.solve(&tt, &tip, &axis_at(30.0, 40.0)).unwrap();

        assert!(
            joints[3] < 0.0,
            "expected the −A branch to be retained, got {joints:?}"
        );
    }

    // ── Vertical handling ─────────────────────────────────────────────────────

    /// A vertical retract holds C instead of rewinding the table to zero.
    #[test]
    fn vertical_axis_holds_previous_c() {
        let tt = TableTable::new(machine_with_c_limits(-360.0, 360.0)).unwrap();
        let mut solver = JointSolver::new(&tt);
        let tilted = solver
            .solve(&tt, &Point3::new(5.0, 0.0, 0.0), &axis_at(30.0, 90.0))
            .unwrap();

        let vertical = solver
            .solve(
                &tt,
                &Point3::new(5.0, 0.0, 20.0),
                &Unit::new_normalize(Vector3::z()),
            )
            .unwrap();

        assert_abs_diff_eq!(vertical[3], 0.0, epsilon = 1e-12);
        assert_abs_diff_eq!(vertical[4], tilted[4], epsilon = 1e-12);
    }

    /// The held C still has to move the linear axes: at C ≠ 0 the workpiece
    /// origin is no longer under the spindle.
    #[test]
    fn vertical_axis_recomputes_linear_axes_for_held_c() {
        let tt = TableTable::new(machine_with_c_limits(-360.0, 360.0)).unwrap();
        let mut solver = JointSolver::continuing_from([0.0, 0.0, 0.0, 0.0, 90.0]);
        let tip = Point3::new(10.0, 0.0, 0.0);

        let joints = solver
            .solve(&tt, &tip, &Unit::new_normalize(Vector3::z()))
            .unwrap();

        // Rz(90°) maps (10, 0) → (0, 10).
        assert_abs_diff_eq!(joints[0], 0.0, epsilon = 1e-9);
        assert_abs_diff_eq!(joints[1], 10.0, epsilon = 1e-9);
    }

    /// A fresh solver starts from home, so a vertical-only path is unchanged
    /// from the old A = 0, C = 0 behaviour.
    #[test]
    fn fresh_solver_starts_at_home() {
        let tt = TableTable::new(default_trunnion_config()).unwrap();
        let mut solver = JointSolver::new(&tt);
        let joints = solver
            .solve(
                &tt,
                &Point3::new(10.0, 0.0, 0.0),
                &Unit::new_normalize(Vector3::z()),
            )
            .unwrap();
        assert_abs_diff_eq!(joints[3], 0.0, epsilon = 1e-12);
        assert_abs_diff_eq!(joints[4], 0.0, epsilon = 1e-12);
        assert_abs_diff_eq!(joints[0], 10.0, epsilon = 1e-9);
    }

    #[test]
    fn near_vertical_tilt_is_preserved_and_inverted_axis_respects_limits() {
        use crate::kinematics::ForwardKinematics;
        let location = Point3::new(1., 2., 3.);
        let tiny_tilt = Unit::new_normalize(Vector3::new(0.0002, 0.0001, 1.));
        let down = Unit::new_unchecked(-Vector3::z());
        let mut machine = default_trunnion_config();
        let tt = TableTable::new(machine.clone()).unwrap();
        let mut solver = JointSolver::new(&tt);
        let [x, y, z, a, c] = solver.solve(&tt, &location, &tiny_tilt).unwrap();
        let pose = tt.fk(x, y, z, a, c);
        assert!((pose.rotation * Vector3::z() - tiny_tilt.as_ref()).norm() < 1e-9);
        assert!(solver.solve(&tt, &location, &down).is_err());
        let KinematicType::TableTable { a_axis, .. } = &mut machine.axes;
        a_axis.max_angle = std::f64::consts::PI;
        let tt = TableTable::new(machine).unwrap();
        let [x, y, z, a, c] = JointSolver::new(&tt).solve(&tt, &location, &down).unwrap();
        let pose = tt.fk(x, y, z, a, c);
        assert!((pose.rotation * Vector3::z() - down.as_ref()).norm() < 1e-9);
        assert!((pose.translation.vector - location.coords).norm() < 1e-9);
    }

    // ── Failure is loud ───────────────────────────────────────────────────────

    /// An orientation past the A limit is an error, never a silent A = 0.
    #[test]
    fn unreachable_orientation_is_an_error_not_a_flat_move() {
        // A restricted to [0°, 10°]; the secondary branch is negative A and so
        // is out of range too.
        let mut cfg = default_trunnion_config();
        cfg.axes = KinematicType::TableTable {
            a_axis: RotaryAxis {
                axis_vector: Vector3::x_axis(),
                min_angle: 0.0,
                max_angle: 10_f64.to_radians(),
                home_angle: 0.0,
            },
            c_axis: RotaryAxis {
                axis_vector: Vector3::z_axis(),
                min_angle: (-360_f64).to_radians(),
                max_angle: (360_f64).to_radians(),
                home_angle: 0.0,
            },
        };
        let tt = TableTable::new(cfg).unwrap();
        let mut solver = JointSolver::new(&tt);

        let err = solver
            .solve(&tt, &Point3::origin(), &axis_at(60.0, 0.0))
            .expect_err("60° tilt on a ±10° A axis must fail");
        assert!(
            err.to_string().contains("travel limits"),
            "expected an out-of-limits error, got: {err}"
        );
    }

    /// `solve_point` agrees with `solve` on a toolpath point.
    #[test]
    fn solve_point_matches_solve() {
        let tt = TableTable::new(default_trunnion_config()).unwrap();
        let pt = ToolpathPoint {
            position: Point3::new(3.0, 4.0, -5.0),
            orientation: axis_at(20.0, 33.0),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        };
        let direct = JointSolver::new(&tt)
            .solve(&tt, &pt.position, &pt.orientation)
            .unwrap();
        let via_point = JointSolver::new(&tt).solve_point(&tt, &pt).unwrap();
        assert_eq!(direct, via_point);
    }

    #[test]
    fn joint_dynamics_passes_smooth_5axis_arc_and_catches_singularity_c_whip() {
        let tt = TableTable::new(default_trunnion_config()).unwrap();
        let limits = JointDynamicsLimits {
            max_rotary_vel_deg_s: [60.0, 90.0],
            max_rotary_accel_deg_s2: [300.0, 400.0],
            ..Default::default()
        };

        // Smooth 5-axis tilting arc well away from A=0 singularity
        let mut smooth = Toolpath::new(1, crate::OperationType::Finishing, "smooth");
        for i in 0..=10 {
            let t = i as f64 / 10.0;
            smooth.points.push(ToolpathPoint {
                position: Point3::new(t * 20.0, 0.0, 10.0),
                orientation: axis_at(25.0 + t * 5.0, 10.0 + t * 5.0),
                feed_rate: 600.0, // 10 mm/s
                move_type: crate::MoveType::Linear,
            });
        }
        let ok_report = check_joint_dynamics(&tt, &smooth, &limits).unwrap();
        assert!(ok_report.is_within_limits(), "violations: {:?}", ok_report.violations);

        // Near-singularity swing across A ≈ 0° causing a sudden ~180° C-axis whip in 1 mm
        let mut whip = Toolpath::new(1, crate::OperationType::Finishing, "whip");
        whip.points.push(ToolpathPoint {
            position: Point3::new(0.0, 0.0, 10.0),
            orientation: axis_at(1.0, 0.0),
            feed_rate: 600.0, // 10 mm/s => dt = 0.1 s
            move_type: crate::MoveType::Linear,
        });
        whip.points.push(ToolpathPoint {
            position: Point3::new(1.0, 0.0, 10.0),
            orientation: axis_at(1.0, 170.0),
            feed_rate: 600.0,
            move_type: crate::MoveType::Linear,
        });
        let whip_report = check_joint_dynamics(&tt, &whip, &limits).unwrap();
        assert!(!whip_report.is_within_limits(), "expected C-axis velocity violation");
        assert!(whip_report.violations.iter().any(|v| v.axis == "C"));
    }
}

// ── Multi-axis joint velocity & acceleration dynamics audit (E13.2) ──────────

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JointDynamicsLimits {
    pub max_linear_vel_mm_s: [f64; 3],
    pub max_rotary_vel_deg_s: [f64; 2],
    pub max_linear_accel_mm_s2: [f64; 3],
    pub max_rotary_accel_deg_s2: [f64; 2],
    pub rapid_feed_mm_min: f64,
}

impl Default for JointDynamicsLimits {
    fn default() -> Self {
        Self {
            max_linear_vel_mm_s: [100.0, 100.0, 50.0],
            max_rotary_vel_deg_s: [90.0, 180.0],
            max_linear_accel_mm_s2: [500.0, 500.0, 300.0],
            max_rotary_accel_deg_s2: [450.0, 720.0],
            rapid_feed_mm_min: 5000.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JointDynamicsViolation {
    pub point_index: usize,
    pub axis: String,
    pub metric: String,
    pub value: f64,
    pub limit: f64,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JointDynamicsReport {
    pub peak_linear_vel_mm_s: [f64; 3],
    pub peak_rotary_vel_deg_s: [f64; 2],
    pub peak_linear_accel_mm_s2: [f64; 3],
    pub peak_rotary_accel_deg_s2: [f64; 2],
    pub violations: Vec<JointDynamicsViolation>,
}

impl JointDynamicsReport {
    pub fn is_within_limits(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Evaluate per-axis joint velocities and accelerations along a 5-axis toolpath
/// solved through [`JointSolver`] to flag kinematic whips and over-speed moves.
pub fn check_joint_dynamics(
    tt: &TableTable,
    tp: &Toolpath,
    limits: &JointDynamicsLimits,
) -> Result<JointDynamicsReport> {
    anyhow::ensure!(
        limits
            .max_linear_vel_mm_s
            .into_iter()
            .chain(limits.max_rotary_vel_deg_s)
            .chain(limits.max_linear_accel_mm_s2)
            .chain(limits.max_rotary_accel_deg_s2)
            .all(|v| v.is_finite() && v > 0.0)
            && limits.rapid_feed_mm_min.is_finite()
            && limits.rapid_feed_mm_min > 0.0,
        "Joint dynamics limits must be finite and positive"
    );
    let mut report = JointDynamicsReport::default();
    if tp.points.len() < 2 {
        return Ok(report);
    }

    let axis_names = ["X", "Y", "Z", "A", "C"];
    let vel_limits = [
        limits.max_linear_vel_mm_s[0],
        limits.max_linear_vel_mm_s[1],
        limits.max_linear_vel_mm_s[2],
        limits.max_rotary_vel_deg_s[0],
        limits.max_rotary_vel_deg_s[1],
    ];
    let acc_limits = [
        limits.max_linear_accel_mm_s2[0],
        limits.max_linear_accel_mm_s2[1],
        limits.max_linear_accel_mm_s2[2],
        limits.max_rotary_accel_deg_s2[0],
        limits.max_rotary_accel_deg_s2[1],
    ];

    let mut solver = JointSolver::new(tt);
    let mut prev_j = solver.solve_point(tt, &tp.points[0])?;
    let mut prev_vel: Option<([f64; 5], f64)> = None;

    for i in 1..tp.points.len() {
        let p0 = &tp.points[i - 1];
        let p1 = &tp.points[i];
        let j1 = solver.solve_point(tt, p1)?;
        if matches!(p1.move_type, crate::MoveType::Dwell { .. }) {
            prev_j = j1;
            prev_vel = None;
            continue;
        }
        let ds = (p1.position - p0.position).norm();
        let da = (j1[3] - prev_j[3]).abs();
        let dc = (j1[4] - prev_j[4]).abs();
        let is_cut = p1.move_type.is_cutting();
        let dt = if is_cut {
            if ds > 1e-9 && p1.feed_rate > 0.0 {
                (ds / (p1.feed_rate / 60.0)).max(1e-4)
            } else {
                (da / vel_limits[3]).max(dc / vel_limits[4]).max(1e-4)
            }
        } else {
            let lin_t = ds / (limits.rapid_feed_mm_min / 60.0);
            lin_t
                .max(da / vel_limits[3])
                .max(dc / vel_limits[4])
                .max(1e-4)
        };

        let mut vel = [0.0_f64; 5];
        for k in 0..5 {
            vel[k] = (j1[k] - prev_j[k]) / dt;
            let av = vel[k].abs();
            if k < 3 {
                report.peak_linear_vel_mm_s[k] = report.peak_linear_vel_mm_s[k].max(av);
            } else {
                report.peak_rotary_vel_deg_s[k - 3] = report.peak_rotary_vel_deg_s[k - 3].max(av);
            }
            if is_cut && av > vel_limits[k] + 1e-6 {
                report.violations.push(JointDynamicsViolation {
                    point_index: i,
                    axis: axis_names[k].into(),
                    metric: "velocity".into(),
                    value: av,
                    limit: vel_limits[k],
                });
            }
        }

        if is_cut {
            if let Some((pv, pdt)) = prev_vel {
                let dt_avg = (0.5 * (dt + pdt)).max(1e-4);
                for k in 0..5 {
                    let aa = ((vel[k] - pv[k]) / dt_avg).abs();
                    if k < 3 {
                        report.peak_linear_accel_mm_s2[k] =
                            report.peak_linear_accel_mm_s2[k].max(aa);
                    } else {
                        report.peak_rotary_accel_deg_s2[k - 3] =
                            report.peak_rotary_accel_deg_s2[k - 3].max(aa);
                    }
                    if aa > acc_limits[k] + 1e-6 {
                        report.violations.push(JointDynamicsViolation {
                            point_index: i,
                            axis: axis_names[k].into(),
                            metric: "acceleration".into(),
                            value: aa,
                            limit: acc_limits[k],
                        });
                    }
                }
            }
            prev_vel = Some((vel, dt));
        } else {
            prev_vel = None;
        }
        prev_j = j1;
    }

    Ok(report)
}
