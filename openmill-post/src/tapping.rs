use crate::validation::{index_lift, units_scale, validate_motion_points};
use anyhow::{ensure, Context, Result};
use openmill_core::{
    JointSolver, MachineConfig, MoveType, TableTable, TapMode, ThreadDirection, Toolpath,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TapDialect {
    LinuxCnc,
    Mach4,
    Fanuc,
    Centroid,
}

impl TapDialect {
    fn controller(self) -> &'static str {
        match self {
            Self::LinuxCnc => "LinuxCNC",
            Self::Mach4 => "Mach4",
            Self::Fanuc => "Fanuc",
            Self::Centroid => "Centroid",
        }
    }
}

/// One path represents one fixed-axis hole. Each in/out pair maps to a
/// controller-owned cycle, including the reversal and withdrawal.
pub(crate) fn emit_tapping(
    dialect: TapDialect,
    path: &Toolpath,
    machine: &MachineConfig,
    rotary_program: bool,
) -> Result<Vec<(String, Option<usize>)>> {
    let tap = path
        .tapping
        .context("Regenerate the path to include tapping cycle data")?;
    let rigid = tap.mode == TapMode::Rigid;
    let controller = dialect.controller();
    ensure!(
        !rigid
            || (machine.post_config.rigid_tapping_enabled && machine.post_processor == controller),
        "Enable rigid tapping in the {controller} machine profile after setting up spindle feedback on the controller"
    );
    ensure!(
        dialect != TapDialect::Fanuc || rigid,
        "This Fanuc post supports the M29 rigid tapping cycle"
    );
    let feed_mm_min = tap.feed_mm_min();
    ensure!(
        tap.pitch_mm.is_finite()
            && tap.pitch_mm > 0.
            && feed_mm_min.is_finite()
            && feed_mm_min > 0.,
        "Tapping requires a finite positive pitch and RPM"
    );
    ensure!(
        path.process
            .is_none_or(|process| process.spindle_speed == f64::from(tap.spindle_rpm)),
        "Tapping spindle speed differs from its tool phase"
    );
    let has_dwell = tap.dwell_ms != 0;
    let supports_dwell = matches!(
        (dialect, rigid),
        (TapDialect::LinuxCnc, false) | (TapDialect::Mach4, true)
    );
    ensure!(
        !has_dwell || supports_dwell,
        "{controller} does not export a dwell in this tapping mode"
    );
    let repeated_cycle = dialect == TapDialect::LinuxCnc && rigid;
    validate_motion_points(path, true)?;
    path.validate_dwells()?;

    let first = path
        .points
        .first()
        .context("Tapping path has no approach")?;
    ensure!(
        first.move_type == MoveType::Rapid,
        "Tapping requires a rapid approach"
    );
    let stride = if has_dwell { 3 } else { 2 };
    let moves = &path.points[1..];
    ensure!(
        !moves.is_empty() && moves.len() % stride == 0,
        "Tapping path has an incomplete cycle"
    );
    ensure!(
        repeated_cycle || moves.len() == stride,
        "{controller} does not export full-withdrawal peck tapping in this mode"
    );
    ensure!(
        moves
            .iter()
            .all(|point| point.orientation == first.orientation),
        "Tapping must hold the tool axis fixed throughout each hole"
    );

    let table = TableTable::new(machine.clone())?;
    let mut solver = JointSolver::new(&table);
    let [x, y, approach_z, a, c] = solver.solve_point(&table, first)?;
    let limits = &machine.travel_limits;
    ensure!(
        (limits.x.0..=limits.x.1).contains(&x)
            && (limits.y.0..=limits.y.1).contains(&y)
            && (limits.z.0..=limits.z.1).contains(&approach_z),
        "Tapping approach exceeds the machine travel"
    );
    let scale = units_scale(machine.post_config.units);
    let x = x * scale;
    let y = y * scale;
    let r = approach_z * scale;
    let pitch = tap.pitch_mm * scale;
    let feed = feed_mm_min * scale;
    ensure!(
        pitch >= 1e-6 && feed >= 1e-6,
        "Tapping pitch/feed is below the available G-code precision"
    );

    let left_hand = tap.direction == ThreadDirection::LeftHand;
    let rpm = tap.spindle_rpm;
    let spindle = if left_hand { "M4" } else { "M3" };
    let standard_cycle = if left_hand { "G74" } else { "G84" };
    let length_comp = if dialect == TapDialect::Fanuc {
        format!(" G43 H{}", path.tool_id)
    } else {
        String::new()
    };
    let mut out = vec![
        (format!("({})\n", path.name), None),
        ("M5\n".into(), None),
        ("G80 G90 G17 G94\n".into(), None),
    ];
    if rotary_program || a != 0. || c != 0. {
        let lift =
            index_lift(path, machine, approach_z)?.context("Missing tapping rotary clearance")?;
        out.push((
            format!("G0{length_comp} Z{lift:.6} (rotary clearance)\n"),
            None,
        ));
        out.push((format!("G0 A{a:.6} C{c:.6} (rotary index)\n"), None));
    }
    out.push((
        format!("G0{length_comp} X{x:.6} Y{y:.6} Z{r:.6}\n"),
        Some(0),
    ));
    if !repeated_cycle {
        out.push(("G99\n".into(), None));
    }
    if dialect == TapDialect::Fanuc {
        out.push((format!("M29 S{rpm}\n"), None));
    } else if dialect == TapDialect::Centroid && !rigid {
        out.push((format!("{spindle} S{rpm} F{feed:.6}\n"), None));
    } else {
        out.push((format!("{spindle} S{rpm}\n"), None));
    }

    let dwell = f64::from(tap.dwell_ms) / 1000.;
    let mut previous_z = r;
    for (cycle, steps) in moves.chunks_exact(stride).enumerate() {
        let bottom = &steps[0];
        let withdraw = &steps[stride - 1];
        ensure!(
            bottom.move_type == MoveType::LeadIn
                && withdraw.move_type == MoveType::LeadOut
                && withdraw.position == first.position
                && bottom.feed_rate == feed_mm_min
                && withdraw.feed_rate == feed_mm_min,
            "Tapping cycle requires matched entry and withdrawal at pitch × RPM"
        );
        if has_dwell {
            ensure!(
                steps[1].move_type
                    == (MoveType::Dwell {
                        milliseconds: tap.dwell_ms
                    }),
                "Tapping dwell differs from its cycle data"
            );
        }
        let [tx, ty, tz, ta, tc] = solver.solve_point(&table, bottom)?;
        ensure!(
            (tx * scale - x).abs() <= 1e-7
                && (ty * scale - y).abs() <= 1e-7
                && (ta - a).abs() <= 1e-7
                && (tc - c).abs() <= 1e-7,
            "Tapping must move only along the machine Z axis"
        );
        ensure!(
            (limits.z.0..=limits.z.1).contains(&tz),
            "Tapping depth exceeds the machine Z travel"
        );
        let z = tz * scale;
        ensure!(
            (z * 1e6).round() < (previous_z * 1e6).round(),
            "Tapping depths must progress below the approach at G-code precision"
        );
        previous_z = z;
        let line = match (dialect, rigid) {
            (TapDialect::LinuxCnc, true) => format!("G33.1 Z{z:.6} K{pitch:.6}"),
            (TapDialect::LinuxCnc, false) => {
                format!("{standard_cycle} X{x:.6} Y{y:.6} Z{z:.6} R{r:.6} P{dwell:.3} F{feed:.6}")
            }
            (TapDialect::Mach4, true) => {
                let code = if left_hand { "G84.3" } else { "G84.2" };
                format!("{code} X{x:.6} Y{y:.6} Z{z:.6} R{r:.6} P{dwell:.3} F{feed:.6}")
            }
            (TapDialect::Centroid, true) => {
                format!("{standard_cycle} X{x:.6} Y{y:.6} Z{z:.6} R{r:.6} Q{pitch:.6}")
            }
            (TapDialect::Fanuc, _) => format!("{standard_cycle} Z{z:.6} R{r:.6} F{feed:.6}"),
            (TapDialect::Mach4, false) => {
                format!("{standard_cycle} X{x:.6} Y{y:.6} Z{z:.6} R{r:.6} F{feed:.6}")
            }
            (TapDialect::Centroid, false) => {
                format!("{standard_cycle} X{x:.6} Y{y:.6} Z{z:.6} R{r:.6}")
            }
        };
        out.push((format!("{line}\n"), Some(1 + cycle * stride)));
    }
    if !repeated_cycle {
        out.push(("G80\n".into(), None));
    }
    out.push(("M5\n".into(), None));
    Ok(out)
}
