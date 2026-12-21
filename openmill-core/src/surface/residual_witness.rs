//! A conservative point witness for stock remaining after fixed-axis cuts.
//!
//! This is a rejection test, not an area-coverage certificate. For each input
//! move, interval bounds cover every tool pose, including rapid and retract
//! moves when provided. If the bound proves too much stock remains at the
//! specified XY, the caller may reject the plan. Failure to prove a witness
//! says nothing about coverage elsewhere, or even about this point.
use super::contact::BottomProfile;
use anyhow::{ensure, Result};
use nalgebra::Point3;

#[derive(Clone, Copy)]
pub struct ResidualSweep {
    pub start: Point3<f64>,
    pub end: Point3<f64>,
    pub profile: BottomProfile,
}

#[derive(Debug, Clone, Copy)]
pub struct ResidualWitnessSettings {
    pub allowed_residual_mm: f64,
    pub max_cells: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResidualWitnessCheck {
    /// A lower bound on material remaining at this exact XY location.
    Proven {
        residual_lower_mm: f64,
        examined_cells: usize,
    },
    /// No conclusion; the stock can still remain, including at this location.
    Inconclusive { examined_cells: usize },
}

/// Try to prove that too much stock remains at one point on a continuous
/// vertical stock column. `surface_z` is its original top and `target_z` its
/// intended final top. All physical sweeps must be supplied, including moves
/// occurring between toolpaths and all tools. Otherwise the result is not a
/// valid rejection witness for the complete program.
///
/// Each cutter is deliberately treated as an infinitely tall column above its
/// bottom profile. This overestimates removal and can only weaken a witness;
/// it avoids assuming that a cutter can reach down through remaining stock.
/// The path and target must refer to the same workpiece coordinates and stock
/// state. This routine does not check holder collisions or gouges.
pub fn prove_residual_at_point(
    xy: [f64; 2],
    surface_z: f64,
    target_z: f64,
    moves: &[ResidualSweep],
    settings: ResidualWitnessSettings,
) -> Result<ResidualWitnessCheck> {
    ensure!(
        xy.into_iter()
            .chain([surface_z, target_z])
            .all(|v| v.is_finite() && v.abs() <= 1e8),
        "Invalid residual witness coordinates"
    );
    ensure!(
        surface_z >= target_z,
        "Residual target lies above the stock surface"
    );
    ensure!(
        settings.allowed_residual_mm.is_finite()
            && settings.allowed_residual_mm >= 1e-6
            && settings.max_cells > 0,
        "Invalid residual witness tolerance or budget"
    );
    ensure!(
        moves.len() <= settings.max_cells,
        "Residual witness exceeds move budget"
    );
    let threshold = target_z + settings.allowed_residual_mm;
    if surface_z <= threshold {
        return Ok(ResidualWitnessCheck::Inconclusive { examined_cells: 0 });
    }
    let mut scale = xy[0]
        .abs()
        .max(xy[1].abs())
        .max(surface_z.abs())
        .max(target_z.abs())
        .max(1.);
    for movement in moves {
        ensure!(
            movement
                .start
                .iter()
                .chain(movement.end.iter())
                .all(|v| v.is_finite() && v.abs() <= 1e8),
            "Invalid residual sweep coordinates"
        );
        ensure!(
            movement.profile.radius.is_finite()
                && movement.profile.radius > 0.
                && movement.profile.flute_length.is_finite()
                && movement.profile.flute_length > 0.,
            "Invalid residual cutter profile"
        );
        scale = scale
            .max(movement.start.coords.amax())
            .max(movement.end.coords.amax())
            .max(movement.profile.radius)
            .max(movement.profile.flute_length);
    }
    let numeric = scale * f64::EPSILON * 1024.;
    // Square-root cutter profiles are only Hölder-continuous at their rim.
    // This guard covers cancellation close to that rim as well as linear
    // coordinate arithmetic; cone profiles also receive a local height guard.
    let curved_error = 8. * (scale * numeric).sqrt() + numeric * 8.;
    ensure!(
        curved_error < settings.allowed_residual_mm * 0.05,
        "Coordinate precision exceeds residual witness tolerance"
    );
    let mut examined = 0;
    let mut certified_floor = surface_z - numeric;
    for movement in moves {
        let mut intervals = vec![(0., 1.)];
        while let Some((lo, hi)) = intervals.pop() {
            crate::toolpath::cancellation::checkpoint()?;
            if examined == settings.max_cells {
                return Ok(ResidualWitnessCheck::Inconclusive {
                    examined_cells: examined,
                });
            }
            examined += 1;
            let a = movement.start + (movement.end - movement.start) * lo;
            let b = movement.start + (movement.end - movement.start) * hi;
            let vx = b.x - a.x;
            let vy = b.y - a.y;
            let length2 = vx * vx + vy * vy;
            let t = if length2 > 0. {
                (((xy[0] - a.x) * vx + (xy[1] - a.y) * vy) / length2).clamp(0., 1.)
            } else {
                0.
            };
            let dx = xy[0] - (a.x + vx * t);
            let dy = xy[1] - (a.y + vy * t);
            let radial_lower = (dx.hypot(dy) - numeric).max(0.);
            if radial_lower > movement.profile.radius + numeric {
                continue;
            }
            let bottom = movement.profile.bottom(radial_lower);
            let floor_error = curved_error + bottom.abs() * f64::EPSILON * 1024.;
            ensure!(
                floor_error < settings.allowed_residual_mm * 0.05,
                "Cutter profile precision exceeds residual witness tolerance"
            );
            let floor_lower = a.z.min(b.z) + bottom - floor_error;
            ensure!(floor_lower.is_finite(), "Invalid residual interval bound");
            if floor_lower > threshold {
                certified_floor = certified_floor.min(floor_lower);
                continue;
            }
            // An actual low sample disproves this particular sufficient proof.
            // Returning inconclusive here does not assert that stock was cut.
            for u in [0., 0.5, 1.] {
                let p = a + (b - a) * u;
                let radius = (xy[0] - p.x).hypot(xy[1] - p.y);
                if radius <= movement.profile.radius
                    && p.z + movement.profile.bottom(radius) <= threshold
                {
                    return Ok(ResidualWitnessCheck::Inconclusive {
                        examined_cells: examined,
                    });
                }
            }
            let mid = lo + (hi - lo) * 0.5;
            if mid <= lo || mid >= hi {
                return Ok(ResidualWitnessCheck::Inconclusive {
                    examined_cells: examined,
                });
            }
            intervals.push((lo, mid));
            intervals.push((mid, hi));
        }
    }
    let lower = certified_floor - target_z - numeric;
    if lower > settings.allowed_residual_mm {
        Ok(ResidualWitnessCheck::Proven {
            residual_lower_mm: lower,
            examined_cells: examined,
        })
    } else {
        Ok(ResidualWitnessCheck::Inconclusive {
            examined_cells: examined,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Tool, ToolShape};
    fn vbit() -> BottomProfile {
        let mut tool = Tool::flat_end(1, "V90", 6., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        BottomProfile::from_tool(&tool).unwrap()
    }
    fn settings(budget: usize) -> ResidualWitnessSettings {
        ResidualWitnessSettings {
            allowed_residual_mm: 0.1,
            max_cells: budget,
        }
    }
    #[test]
    fn proves_residual_even_when_z_and_radial_extrema_occur_at_different_times() {
        // bottom = tip_z + radial distance = 1 throughout the first half;
        // naive endpoint-independent bound is -1 and proves nothing.
        let movement = ResidualSweep {
            start: Point3::new(-2., 0., -1.),
            end: Point3::new(2., 0., 3.),
            profile: vbit(),
        };
        match prove_residual_at_point([0., 0.], 2., 0., &[movement], settings(1000)).unwrap() {
            ResidualWitnessCheck::Proven {
                residual_lower_mm,
                examined_cells,
            } => {
                assert!(residual_lower_mm > 0.1 && residual_lower_mm <= 1.);
                assert!(examined_cells > 1);
            }
            other => panic!("Expected a remaining-stock witness: {other:?}"),
        }
    }
    #[test]
    fn does_not_claim_residual_when_cut_occurs_between_initial_samples() {
        let movement = ResidualSweep {
            start: Point3::new(-1., 0., 0.),
            end: Point3::new(3., 0., 0.),
            profile: vbit(),
        };
        assert!(matches!(
            prove_residual_at_point([0., 0.], 2., 0., &[movement], settings(100)).unwrap(),
            ResidualWitnessCheck::Inconclusive { .. }
        ));
    }
    #[test]
    fn respects_all_tools_and_fails_closed_on_exhausted_budget() {
        let far = ResidualSweep {
            start: Point3::new(10., 0., 0.),
            end: Point3::new(11., 0., 0.),
            profile: vbit(),
        };
        let cut = ResidualSweep {
            start: Point3::new(0., 0., 0.),
            end: Point3::new(0., 0., 0.),
            profile: vbit(),
        };
        assert!(matches!(
            prove_residual_at_point([0., 0.], 2., 0., &[far], settings(20)).unwrap(),
            ResidualWitnessCheck::Proven { .. }
        ));
        assert!(matches!(
            prove_residual_at_point([0., 0.], 2., 0., &[far, cut], settings(20)).unwrap(),
            ResidualWitnessCheck::Inconclusive { .. }
        ));
        let sloping = ResidualSweep {
            start: Point3::new(-2., 0., -1.),
            end: Point3::new(2., 0., 3.),
            profile: vbit(),
        };
        assert!(matches!(
            prove_residual_at_point([0., 0.], 2., 0., &[sloping], settings(1)).unwrap(),
            ResidualWitnessCheck::Inconclusive { .. }
        ));
    }
    #[test]
    fn proven_bounds_never_exceed_independent_sampled_sweeps_for_cutter_profiles() {
        let shapes = [
            ToolShape::FlatEnd {
                diameter: 4.,
                flute_length: 5.,
            },
            ToolShape::ChamferMill {
                tip_diameter: 0.6,
                diameter: 4.,
                taper_angle: 70.,
                flute_length: 5.,
            },
            ToolShape::BallEnd {
                diameter: 4.,
                flute_length: 5.,
            },
            ToolShape::BullNose {
                diameter: 4.,
                corner_radius: 0.7,
                flute_length: 5.,
            },
        ];
        let mut random = 0x7d31_20e5_7ac9_61bfu64;
        let mut next = || {
            random = random
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((random >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let mut proven = 0;
        for shape in shapes {
            let mut tool = Tool::flat_end(1, "test", 4., 5.);
            tool.shape = shape.clone();
            let profile = BottomProfile::from_tool(&tool).unwrap();
            for _ in 0..250 {
                let movement = ResidualSweep {
                    start: Point3::new(next() * 10. - 5., next() * 10. - 5., next() * 4. - 1.),
                    end: Point3::new(next() * 10. - 5., next() * 10. - 5., next() * 4. - 1.),
                    profile,
                };
                if let ResidualWitnessCheck::Proven {
                    residual_lower_mm, ..
                } =
                    prove_residual_at_point([0., 0.], 3., 0., &[movement], settings(500)).unwrap()
                {
                    proven += 1;
                    let mut independent = 3_f64;
                    for i in 0..=2000 {
                        let p =
                            movement.start + (movement.end - movement.start) * (i as f64 / 2000.);
                        let r = p.x.hypot(p.y);
                        if r > profile.radius {
                            continue;
                        }
                        let bottom = match shape {
                            ToolShape::FlatEnd { .. } => 0.,
                            ToolShape::ChamferMill { .. } => {
                                ((r - 0.3) / 35_f64.to_radians().tan()).max(0.)
                            }
                            ToolShape::BallEnd { .. } => 2. - (4. - r * r).max(0.).sqrt(),
                            ToolShape::BullNose { .. } => {
                                let d = (r - 1.3).max(0.);
                                0.7 - (0.49 - d * d).max(0.).sqrt()
                            }
                            _ => unreachable!(),
                        };
                        independent = independent.min(p.z + bottom);
                    }
                    assert!(residual_lower_mm <= independent + 1e-10,
                        "witness {residual_lower_mm} exceeds sampled removal {independent}; shape {shape:?}");
                }
            }
        }
        assert!(proven > 100, "random cases must exercise successful proofs");
    }
    #[test]
    fn rejects_unresolvable_coordinates_and_invalid_inputs() {
        assert!(prove_residual_at_point([f64::NAN, 0.], 2., 0., &[], settings(5)).is_err());
        assert!(prove_residual_at_point([0., 0.], 0., 1., &[], settings(5)).is_err());
        assert!(prove_residual_at_point([1e8, 0.], 2., 0., &[], settings(5)).is_err());
    }
}
