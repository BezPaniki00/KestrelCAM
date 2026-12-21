use super::{
    assembly::MotionEnvelope,
    rigid_sweep::{Motion, TipFrame},
};
use crate::{AxisLimits, TableTable};
use anyhow::{bail, ensure, Context, Result};
use nalgebra::{Point3, Vector3};

const TRAVEL_TOLERANCE: f64 = 1e-8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisTravelViolation {
    pub axis: char,
    pub position: f64,
    pub limits: (f64, f64),
    pub project_point: Option<Point3<f64>>,
    pub possible: bool,
}

impl std::fmt::Display for AxisTravelViolation {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = if self.possible {
            "Possible overtravel"
        } else {
            "Overtravel"
        };
        let units = if matches!(self.axis, 'A' | 'C') {
            "°"
        } else {
            " mm"
        };
        write!(
            out,
            "{label}: machine {}={:.6}{units} outside [{:.6}, {:.6}]{units}",
            self.axis, self.position, self.limits.0, self.limits.1
        )
    }
}

impl std::error::Error for AxisTravelViolation {}

/// Linear travel in G53. Offsets convert reconstructed NC machine-frame
/// tip coordinates (relative to work zero) to physical position readouts.
pub struct AxisTravel<'a> {
    limits: &'a AxisLimits,
    machine_offset: Vector3<f64>,
    project_origin: Vector3<f64>,
}

impl<'a> AxisTravel<'a> {
    pub fn new(
        limits: &'a AxisLimits,
        machine_offset: Vector3<f64>,
        project_origin: Vector3<f64>,
    ) -> Result<Self> {
        ensure!(
            [limits.x, limits.y, limits.z]
                .into_iter()
                .all(|(min, max)| min.is_finite() && max.is_finite() && min <= max)
                && machine_offset
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1e12),
            "Invalid linear travel limits or machine-coordinate reference"
        );
        Ok(Self {
            limits,
            machine_offset,
            project_origin,
        })
    }

    fn limits(&self) -> [(f64, f64); 3] {
        [self.limits.x, self.limits.y, self.limits.z]
    }

    pub fn check_position(
        &self,
        axes: [Option<f64>; 3],
        project_point: Option<Point3<f64>>,
    ) -> Result<()> {
        for (index, ((value, limits), axis)) in axes
            .into_iter()
            .zip(self.limits())
            .zip(['X', 'Y', 'Z'])
            .enumerate()
        {
            if let Some(position) = value.map(|v| v + self.machine_offset[index]) {
                if outside(position, limits) {
                    return Err(AxisTravelViolation {
                        axis,
                        position,
                        limits,
                        project_point,
                        possible: false,
                    }
                    .into());
                }
            }
        }
        Ok(())
    }

    pub fn check_tcp(
        &self,
        table: &TableTable,
        from: [f64; 5],
        to: [f64; 5],
        envelope: MotionEnvelope,
    ) -> Result<()> {
        if from[3..] == to[3..] && envelope == MotionEnvelope::Linear {
            // With fixed rotation, a straight workpiece move is straight in machine coordinates.
            return Ok(());
        }
        let motion = Motion::new(table, from, to, TipFrame::WorkpieceTcp, envelope)?;
        let mut budget = 8192;
        let hit = motion
            .check(table, 0., &mut budget, |volume| {
                let low = volume.from.inf(&volume.to);
                let high = volume.from.sup(&volume.to);
                for (index, (limits, axis)) in
                    self.limits().into_iter().zip(['X', 'Y', 'Z']).enumerate()
                {
                    for (point, direction) in [(low, -1.), (high, 1.)] {
                        let position = point[index] + self.machine_offset[index];
                        if !outside(position + direction * volume.margin, limits) {
                            continue;
                        }
                        if volume.margin > 0. {
                            bail!("The TCP interval needs subdivision");
                        }
                        // A point on a feed is reconstructed at its sampled rotary
                        // pose. For a rapid this may instead be a corner of the
                        // conservative box of possible axis positions.
                        return Ok(Some(AxisTravelViolation {
                            axis,
                            position,
                            limits,
                            project_point: Some(
                                volume.transform.inverse_transform_point(&point)
                                    + self.project_origin,
                            ),
                            possible: envelope == MotionEnvelope::AxisAlignedBox,
                        }));
                    }
                }
                Ok(None)
            })
            .context("Linear axis clearance during posted TCP motion could not be established")?;
        if let Some(hit) = hit {
            return Err(hit.into());
        }
        Ok(())
    }
}

pub fn outside(value: f64, (min, max): (f64, f64)) -> bool {
    !value.is_finite() || value < min - TRAVEL_TOLERANCE || value > max + TRAVEL_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinematics::default_machines::default_trunnion_config;

    fn setup() -> (TableTable, AxisLimits) {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::zeros();
        let limits = AxisLimits {
            x: (80., 115.),
            y: (-50., 50.),
            z: (-100., 0.),
        };
        (TableTable::new(machine).unwrap(), limits)
    }

    #[test]
    fn tcp_feed_crosses_limit_between_reachable_endpoints() {
        let (table, mut limits) = setup();
        let offset = Vector3::new(100., 0., -50.);
        let project_origin = Vector3::new(4., 1., 9.);
        let from = [20., 0., 0., 0., -60.];
        let to = [20., 0., 0., 0., 60.];
        let travel = AxisTravel::new(&limits, offset, project_origin).unwrap();
        for angle in [from[4], to[4]] {
            let endpoint = table.linear_axes(&Point3::new(20., 0., 0.), 0., angle);
            travel.check_position(endpoint.map(Some), None).unwrap();
        }
        let error = travel
            .check_tcp(&table, from, to, MotionEnvelope::Linear)
            .unwrap_err();
        let issue = error.downcast_ref::<AxisTravelViolation>().unwrap();
        assert_eq!(issue.axis, 'X');
        assert_eq!(issue.position, 120.);
        assert_eq!(issue.project_point, Some(Point3::new(24., 1., 9.)));
        assert!(!issue.possible);

        limits.x.1 = 120.5;
        AxisTravel::new(&limits, offset, project_origin)
            .unwrap()
            .check_tcp(&table, from, to, MotionEnvelope::Linear)
            .unwrap();
    }

    #[test]
    fn tcp_rapid_tests_uncoordinated_axes_at_fixed_table_angle() {
        let (table, mut limits) = setup();
        limits.x.1 = 110.;
        let travel =
            AxisTravel::new(&limits, Vector3::new(100., 0., -50.), Vector3::zeros()).unwrap();
        let start = [0., 0., 0., 0., 45.];
        let end = [20., 20., 0., 0., 45.];
        travel
            .check_tcp(&table, start, end, MotionEnvelope::Linear)
            .unwrap();
        let error = travel
            .check_tcp(&table, start, end, MotionEnvelope::AxisAlignedBox)
            .unwrap_err();
        let issue = error.downcast_ref::<AxisTravelViolation>().unwrap();
        assert_eq!(issue.axis, 'X');
        assert!((issue.position - (100. + 200_f64.sqrt())).abs() < 1e-8);
        assert!(issue.possible);
    }
}
