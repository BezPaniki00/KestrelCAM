use anyhow::{ensure, Result};
use openmill_core::{MachineConfig, MoveType, OperationType, Toolpath, Units};

pub fn units_scale(units: Units) -> f64 {
    match units {
        Units::Metric => 1.,
        Units::Imperial => 1. / 25.4,
    }
}

/// Height for a Z-only lift before rotating the table at fixed XYZ.
pub(crate) fn index_lift(
    path: &Toolpath,
    machine: &MachineConfig,
    first_z: f64,
) -> Result<Option<f64>> {
    let Some(clearance) = path.rotary_clearance_z else {
        ensure!(
            !matches!(path.operation, OperationType::Drilling | OperationType::Tapping | OperationType::ThreadMilling),
            "Regenerate the hole cycle to compute rotary clearance"
        );
        return Ok(None);
    };
    ensure!(
        clearance.is_finite()
            && first_z.is_finite()
            && path
                .points
                .first()
                .is_some_and(|p| p.move_type == MoveType::Rapid),
        "Indexed hole cycles require a finite clearance and a rapid approach"
    );
    let z = clearance.max(first_z);
    let (low, high) = machine.travel_limits.z;
    ensure!(
        (low..=high).contains(&z),
        "Rotary clearance Z={z:.3} exceeds the machine travel [{low:.3}, {high:.3}]"
    );
    Ok(Some(z * units_scale(machine.post_config.units)))
}

/// Reject invalid motion data before emitting any code. Machine reachability
/// remains the joint solver's responsibility.
pub fn validate_path(path: &Toolpath, rotary_axes: bool) -> Result<()> {
    validate_path_with_caps(path, rotary_axes, false)
}

/// Controller-capability-aware path validation supporting rotary and laser process checks.
pub fn validate_path_with_caps(
    path: &Toolpath,
    rotary_axes: bool,
    laser_supported: bool,
) -> Result<()> {
    path.validate_dwells()?;
    if matches!(path.operation, OperationType::Drilling | OperationType::ThreadMilling) {
        ensure!(
            path.points
                .windows(2)
                .all(|pair| pair[0].orientation == pair[1].orientation),
            "A hole or thread milling path must hold one tool axis throughout the feature"
        );
    }
    ensure!(
        path.operation != OperationType::Tapping,
        "This controller post does not support tapping cycles with spindle reversal and controlled withdrawal"
    );
    if path.operation == openmill_core::OperationType::Laser {
        ensure!(
            laser_supported,
            "Laser process toolpaths require GRBL or LinuxCNC; this controller post does not support laser mode"
        );
        let lcfg = path.laser.ok_or_else(|| {
            anyhow::anyhow!("Laser toolpath is missing LaserPowerConfig (S-word metadata)")
        })?;
        ensure!(
            lcfg.s_value.is_finite() && lcfg.s_value > 0.0,
            "Laser S power value must be finite and positive"
        );
    }
    validate_motion_points(path, rotary_axes)
}

pub(crate) fn validate_motion_points(path: &Toolpath, rotary_axes: bool) -> Result<()> {
    for (i, point) in path.points.iter().enumerate() {
        ensure!(
            point.position.iter().all(|v| v.is_finite()),
            "Point {i}: non-finite position"
        );
        ensure!(
            point.orientation.iter().all(|v| v.is_finite())
                && (point.orientation.norm_squared() - 1.).abs() < 1e-6,
            "Point {i}: invalid tool axis"
        );
        ensure!(
            point.feed_rate.is_finite() && point.feed_rate >= 0.,
            "Point {i}: invalid feed"
        );
        if point.move_type.is_cutting() {
            ensure!(
                point.feed_rate > 0.,
                "Point {i}: cutting feed must be positive"
            );
        }
        if !rotary_axes {
            ensure!((point.orientation.as_ref()-nalgebra::Vector3::z()).norm()<1e-8, "GRBL supports XYZ with vertical tool axis; rotary motion requires another controller/post");
        }
    }
    Ok(())
}
