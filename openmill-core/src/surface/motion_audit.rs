//! Continuous fixture and non-cutting assembly checks for a known fixed-tool
//! phase. This does not certify cutter/stock removal, inter-tool change macros,
//! machine limits, unmodelled holder geometry, or final NC rounding.
use super::{
    assembly::{
        AssemblyCollision, AssemblyPart, AssemblySettings, AssemblySweepCheck, AxialAssembly,
        AxialFrustum, HolderOrigin, MotionEnvelope,
    },
    contact::BottomProfile,
    SurfaceEnvelope,
};
use crate::{Fixture, MoveType, Tool, Toolpath, WorkpieceModel};
use anyhow::{ensure, Context, Result};
use nalgebra::{Point3, Vector3};

#[derive(Debug, Clone, Copy)]
pub struct MotionAuditSettings {
    pub assembly: AssemblySettings,
    pub holder_origin: HolderOrigin,
    pub max_segments: usize,
    pub max_obstacle_pairs: usize,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MotionAudit {
    /// No assembly/fixture collision found under the supplied model and bounds.
    Clear {
        checked_segments: usize,
        checked_obstacle_pairs: usize,
    },
    /// A box-rapid envelope may overlap even when the actual controller move
    /// would not; a linear move has the continuous sweep overlap reported.
    PotentialCollision {
        path_index: usize,
        point_index: usize,
        motion: MotionEnvelope,
        collision: AssemblyCollision,
    },
}

/// Audit all moves of one fixed-tool phase, including from a known initial tool
/// tip to its first path and every inter-path link. The initial complete tool
/// starts above both stock and part bounds; this prevents an embedded shank
/// being mistaken for clearance by a surface-only mesh test. An explicitly
/// defined holder is mandatory. All path points must use the fixed +Z axis.
///
/// Linear cuts use their exact linear sweep; G0/retract and inter-path links
/// use the conservative Cartesian box enclosing any axis ordering. The cutter
/// is enclosed by its maximum-radius cylinder for fixture checks. Shank/holder
/// checks use the original part surface; protruding raw stock is not included.
/// Custom NC, tool changes, holder setup, and machine motion outside this phase
/// require separate validation, as do stock removal and cutter/target gouges.
pub fn audit_fixed_tool_phase(
    model: &WorkpieceModel,
    tool: &Tool,
    initial_tip: Point3<f64>,
    paths: &[Toolpath],
    fixtures: &[Fixture],
    settings: MotionAuditSettings,
) -> Result<MotionAudit> {
    ensure!(
        tool.holder.is_some(),
        "A complete holder profile is required for assembly audit"
    );
    ensure!(
        settings.max_segments > 0 && settings.max_obstacle_pairs > 0,
        "Invalid motion-audit work limits"
    );
    ensure!(
        initial_tip
            .coords
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1e8),
        "Invalid initial tool position"
    );
    let top = (model.aabb.maxs.z as f64).max(model.stock_aabb().maxs.z as f64);
    ensure!(
        initial_tip.z > top + settings.assembly.clearance_mm,
        "Initial tool tip must be above the part and stock"
    );
    ensure!(!paths.is_empty(), "Motion audit requires at least one path");
    let noncut = AxialAssembly::from_tool(tool, settings.holder_origin)?;
    ensure!(
        noncut
            .parts
            .iter()
            .any(|part| matches!(part.part, AssemblyPart::HolderSegment(_))
                && part.top_z > part.bottom_z
                && part.bottom_radius.max(part.top_radius) > 0.),
        "Holder profile must include a nonzero solid segment"
    );
    let profile = BottomProfile::from_tool(tool)?;
    let mut full = noncut.clone();
    full.parts.push(AxialFrustum {
        bottom_z: 0.,
        top_z: profile.flute_length,
        bottom_radius: profile.radius,
        top_radius: profile.radius,
        part: AssemblyPart::Cutter,
    });
    let surface = SurfaceEnvelope::from_model(model)?;
    let mut position = initial_tip;
    let (mut segments, mut pairs) = (0_usize, 0_usize);
    for (path_index, path) in paths.iter().enumerate() {
        ensure!(
            path.tool_id == tool.id,
            "Tool change requires a separate audited phase and known start position"
        );
        ensure!(
            path.points.len() >= 2
                && path.points[0].move_type == MoveType::Rapid
                && path
                    .points
                    .last()
                    .is_some_and(|point| point.move_type == MoveType::Retract),
            "Each audited path must start with a rapid and finish with a retract"
        );
        for (point_index, point) in path.points.iter().enumerate() {
            ensure!(
                point
                    .position
                    .coords
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1e8)
                    && point.orientation.as_ref() == &Vector3::z(),
                "Motion audit requires finite coordinates and exact fixed +Z"
            );
            ensure!(
                segments < settings.max_segments,
                "Motion audit exceeds the segment budget"
            );
            segments += 1;
            let motion = if point_index == 0
                || matches!(point.move_type, MoveType::Rapid | MoveType::Retract)
            {
                MotionEnvelope::AxisAlignedBox
            } else {
                MotionEnvelope::Linear
            };
            let bounds = noncut.sweep_bounds(position, point.position)?;
            let triangles = if let Some((low, high)) = bounds {
                // Include the requested clearance and a broad-phase roundoff pad.
                let scale = low.iter().chain(&high).fold(1_f64, |a, b| a.max(b.abs()));
                let pad = settings.assembly.clearance_mm + scale * f64::EPSILON * 4096. + 1e-10;
                surface.triangles_in_box(
                    [low[0] - pad, low[1] - pad],
                    [high[0] + pad, high[1] + pad],
                )?
            } else {
                Vec::new()
            };
            let work = triangles
                .len()
                .checked_mul(noncut.parts.len())
                .and_then(|n| {
                    fixtures
                        .len()
                        .checked_mul(full.parts.len())
                        .and_then(|f| n.checked_add(f))
                })
                .ok_or_else(|| anyhow::anyhow!("Motion audit work counter overflow"))?;
            pairs = pairs
                .checked_add(work)
                .ok_or_else(|| anyhow::anyhow!("Motion audit work counter overflow"))?;
            ensure!(
                pairs <= settings.max_obstacle_pairs,
                "Motion audit exceeds the obstacle-pair budget"
            );
            let assembly = noncut
                .check_mesh_motion(
                    position,
                    point.position,
                    &triangles,
                    settings.assembly,
                    motion,
                )
                .with_context(|| {
                    format!("Cannot certify assembly at path {path_index}, point {point_index}")
                })?;
            if let AssemblySweepCheck::Collision(collision) = assembly {
                return Ok(MotionAudit::PotentialCollision {
                    path_index,
                    point_index,
                    motion,
                    collision,
                });
            }
            let fixture = full
                .check_fixtures_motion(
                    position,
                    point.position,
                    fixtures,
                    settings.assembly,
                    motion,
                )
                .with_context(|| {
                    format!("Cannot certify fixtures at path {path_index}, point {point_index}")
                })?;
            if let AssemblySweepCheck::Collision(collision) = fixture {
                return Ok(MotionAudit::PotentialCollision {
                    path_index,
                    point_index,
                    motion,
                    collision,
                });
            }
            position = point.position;
        }
    }
    Ok(MotionAudit::Clear {
        checked_segments: segments,
        checked_obstacle_pairs: pairs,
    })
}

/// Audit a generated candidate when it consists of a single tool phase.
/// Multiple tools must be split at a known, separately audited change position.
pub fn audit_compensated_outline_phase(
    model: &WorkpieceModel,
    tool: &Tool,
    initial_tip: Point3<f64>,
    candidate: &super::compensated_path::CompensatedOutlineCandidates,
    fixtures: &[Fixture],
    settings: MotionAuditSettings,
) -> Result<MotionAudit> {
    audit_fixed_tool_phase(
        model,
        tool,
        initial_tip,
        &candidate.paths,
        fixtures,
        settings,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OperationType, ToolHolder, ToolpathPoint};
    fn model() -> WorkpieceModel {
        let mut model = crate::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/box_mm.stl"
        )))
        .unwrap();
        model.stock = crate::model::StockShape::ImportedModel;
        model
    }
    fn tool() -> Tool {
        let mut tool = Tool::flat_end(1, "flat", 1., 2.);
        tool.overall_length = 10.;
        tool.holder = Some(ToolHolder {
            name: "holder".into(),
            profile: vec![(0., 0.5), (2., 1.)],
            origin: HolderOrigin::default(),
        });
        tool
    }
    fn path(x: f64, z: f64) -> Toolpath {
        let mut path = Toolpath::new(1, OperationType::Contour, "path");
        path.points = vec![
            ToolpathPoint::rapid(Point3::new(x, 5., 10.)),
            ToolpathPoint {
                position: Point3::new(x, 5., z),
                orientation: Vector3::z_axis(),
                feed_rate: 100.,
                move_type: MoveType::LeadIn,
            },
            ToolpathPoint::retract(Point3::new(x, 5., 10.)),
        ];
        path
    }
    fn settings() -> MotionAuditSettings {
        MotionAuditSettings {
            assembly: AssemblySettings::default(),
            holder_origin: HolderOrigin::HolderFaceAtOverallLength,
            max_segments: 100,
            max_obstacle_pairs: 100_000,
        }
    }
    #[test]
    fn catches_shank_fixture_between_two_individually_clear_paths() {
        let paths = [path(1., 4.), path(9., 4.)];
        let start = Point3::new(1., 5., 10.);
        let fixture = Fixture::new_box("bridge clamp", [0.2; 3], [5., 5., 13.]);
        assert!(matches!(
            audit_fixed_tool_phase(&model(), &tool(), start, &paths, &[], settings()).unwrap(),
            MotionAudit::Clear {
                checked_segments: 6,
                ..
            }
        ));
        match audit_fixed_tool_phase(&model(), &tool(), start, &paths, &[fixture], settings())
            .unwrap()
        {
            MotionAudit::PotentialCollision {
                path_index,
                point_index,
                motion,
                collision,
            } => {
                assert_eq!((path_index, point_index), (1, 0));
                assert_eq!(motion, MotionEnvelope::AxisAlignedBox);
                assert_eq!(collision.part, AssemblyPart::Shank);
            }
            other => panic!("Expected inter-path fixture collision: {other:?}"),
        }
    }
    #[test]
    fn catches_cutter_against_fixture_and_shank_against_part() {
        let start = Point3::new(1., 5., 10.);
        let fixture = Fixture::new_box("cutter obstruction", [0.2; 3], [1., 5., 10.8]);
        let result = audit_fixed_tool_phase(
            &model(),
            &tool(),
            start,
            &[path(1., 4.)],
            &[fixture],
            settings(),
        )
        .unwrap();
        assert!(matches!(
            result,
            MotionAudit::PotentialCollision {
                collision: AssemblyCollision {
                    part: AssemblyPart::Cutter,
                    ..
                },
                ..
            }
        ));
        let result =
            audit_fixed_tool_phase(&model(), &tool(), start, &[path(1., 2.)], &[], settings())
                .unwrap();
        assert!(matches!(
            result,
            MotionAudit::PotentialCollision {
                collision: AssemblyCollision {
                    part: AssemblyPart::Shank,
                    ..
                },
                ..
            }
        ));
    }
    #[test]
    fn missing_holder_unknown_tool_change_and_low_start_are_errors() {
        let start = Point3::new(1., 5., 10.);
        let mut t = tool();
        t.holder = Some(ToolHolder {
            name: "empty".into(),
            profile: vec![(0., 0.), (2., 0.)],
            origin: HolderOrigin::default(),
        });
        assert!(
            audit_fixed_tool_phase(&model(), &t, start, &[path(1., 4.)], &[], settings()).is_err()
        );
        t.holder = None;
        assert!(
            audit_fixed_tool_phase(&model(), &t, start, &[path(1., 4.)], &[], settings()).is_err()
        );
        let mut second = path(9., 4.);
        second.tool_id = 2;
        assert!(audit_fixed_tool_phase(
            &model(),
            &tool(),
            start,
            &[path(1., 4.), second],
            &[],
            settings()
        )
        .is_err());
        assert!(audit_fixed_tool_phase(
            &model(),
            &tool(),
            Point3::new(1., 5., 4.),
            &[path(1., 4.)],
            &[],
            settings()
        )
        .is_err());
        let mut limited = settings();
        limited.max_segments = 1;
        assert!(
            audit_fixed_tool_phase(&model(), &tool(), start, &[path(1., 4.)], &[], limited)
                .is_err()
        );
    }
}
