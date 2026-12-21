//! Conservative bounds for commanded A/C-table motion, shared by part and workholding checks.
use super::assembly::MotionEnvelope;
use crate::TableTable;
use anyhow::{ensure, Context, Result};
use nalgebra::{Isometry3, Point3};

/// Interpolation frame of the posted tip coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipFrame {
    Machine,
    WorkpieceTcp,
}

#[derive(Clone, Copy)]
pub(super) struct Motion {
    from: [f64; 5],
    to: [f64; 5],
    envelope: MotionEnvelope,
    frame: TipFrame,
}

/// Check the volume at the central rotary pose against the obstacle. A positive
/// margin also covers every intermediate orientation in the interval.
pub(super) struct SweepVolume {
    pub transform: Isometry3<f64>,
    pub angles_deg: [f64; 2],
    pub from: Point3<f64>,
    pub to: Point3<f64>,
    pub envelope: MotionEnvelope,
    pub margin: f64,
}

impl Motion {
    pub(super) fn new(
        table: &TableTable,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        envelope: MotionEnvelope,
    ) -> Result<Self> {
        ensure!(
            from.into_iter()
                .chain(to)
                .all(|value| value.is_finite() && value.abs() <= 1e12)
                && table
                    .config()
                    .pivot_offset
                    .iter()
                    .all(|value| value.is_finite() && value.abs() <= 1e12),
            "Invalid sweep coordinates"
        );
        Ok(Self {
            from,
            to,
            frame,
            envelope,
        })
    }

    pub(super) fn check<T>(
        self,
        table: &TableTable,
        radius: f64,
        budget: &mut usize,
        mut check: impl FnMut(&SweepVolume) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let initial = self;
        let pivot = table.config().pivot_offset;
        // A TCP rapid can be performed in workpiece or joint coordinates. Keep
        // the complete joint XYZ box for every possible rotary orientation.
        let joint_box = (initial.frame == TipFrame::WorkpieceTcp
            && initial.envelope == MotionEnvelope::AxisAlignedBox)
            .then(|| initial.joint_bounds(table));
        let mut pending = vec![(initial, 0)];
        // A rotary configured for rollover can take the shorter arc to the
        // same posted angle. Verify both interpretations of a wide command.
        for axis in [3, 4] {
            let delta = initial.to[axis] - initial.from[axis];
            if delta.abs() < 180. {
                continue;
            }
            let mut short = (delta + 180.).rem_euclid(360.) - 180.;
            if short.abs() == 180. {
                short = -180. * delta.signum();
            }
            for i in 0..pending.len() {
                let mut alternate = pending[i].0;
                alternate.to[axis] = alternate.from[axis] + short;
                pending.push((alternate, 0));
            }
        }
        while let Some((motion, depth)) = pending.pop() {
            *budget = budget
                .checked_sub(1)
                .context("Rotary sweep exceeds its work budget")?;
            let middle = std::array::from_fn::<_, 5, _>(|i| (motion.from[i] + motion.to[i]) * 0.5);
            let angle = ((motion.from[3] - motion.to[3]).abs()
                + (motion.from[4] - motion.to[4]).abs())
            .to_radians()
                * 0.5;
            let transform = table.workpiece_to_machine(middle[3], middle[4]);
            let mut from = tip(motion.from);
            let mut to = tip(motion.to);
            let mut tip_radius = 0.;
            if motion.frame == TipFrame::WorkpieceTcp {
                if let Some((joint_low, joint_high)) = joint_box {
                    let mut low = joint_low;
                    let mut high = joint_high;
                    for x in [from.x, to.x] {
                        for y in [from.y, to.y] {
                            for z in [from.z, to.z] {
                                let corner = Point3::new(x, y, z);
                                tip_radius = (corner.coords - pivot).norm().max(tip_radius);
                                let point = transform * corner;
                                low = low.inf(&point);
                                high = high.sup(&point);
                            }
                        }
                    }
                    (from, to) = (low, high);
                } else {
                    tip_radius = (from.coords - pivot).norm().max((to.coords - pivot).norm());
                    from = transform * from;
                    to = transform * to;
                }
            }

            let mut volume = SweepVolume {
                transform,
                angles_deg: [middle[3], middle[4]],
                from,
                to,
                envelope: motion.envelope,
                margin: 0.,
            };
            if angle == 0. {
                if let Some(hit) = check(&volume)? {
                    return Ok(Some(hit));
                }
                continue;
            }

            // The product of two rotations moves any point by at most its
            // distance to the pivot times the sum of the angular increments.
            volume.margin = (radius + tip_radius) * angle;
            if matches!(check(&volume), Ok(None)) {
                continue;
            }
            if motion.envelope == MotionEnvelope::Linear {
                volume.from += (volume.to - volume.from) * 0.5;
                volume.to = volume.from;
            }
            volume.margin = 0.;
            if let Ok(Some(hit)) = check(&volume) {
                return Ok(Some(hit));
            }
            ensure!(
                depth < 24,
                "Clearance during rotary motion could not be certified"
            );
            let (left, right) = motion.split(middle);
            pending.push((right, depth + 1));
            pending.push((left, depth + 1));
        }
        Ok(None)
    }
}

impl Motion {
    fn joint_bounds(self, table: &TableTable) -> (Point3<f64>, Point3<f64>) {
        let joint_tip = |p: [f64; 5]| table.workpiece_to_machine(p[3], p[4]) * tip(p);
        let from = joint_tip(self.from);
        let to = joint_tip(self.to);
        (from.inf(&to), from.sup(&to))
    }

    fn split(self, middle: [f64; 5]) -> (Self, Self) {
        if self.envelope == MotionEnvelope::Linear {
            return (
                Self { to: middle, ..self },
                Self {
                    from: middle,
                    ..self
                },
            );
        }
        // For an uncoordinated move, keep all XYZ positions in both
        // intervals. Only split the larger angular interval.
        let axis = if (self.from[3] - self.to[3]).abs() > (self.from[4] - self.to[4]).abs() {
            3
        } else {
            4
        };
        let mut left = self;
        let mut right = self;
        left.to[axis] = middle[axis];
        right.from[axis] = middle[axis];
        (left, right)
    }
}

pub(super) fn tip(pose: [f64; 5]) -> Point3<f64> {
    Point3::new(pose[0], pose[1], pose[2])
}
