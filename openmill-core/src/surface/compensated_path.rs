//! Cutter-compensated fixed-+Z path candidate on an already projected surface.
//!
//! This stage proves every returned in-path cutter segment against the target
//! depth field. It is deliberately not a complete CAM acceptance check:
//! callers must still verify residual material, stock, fixtures, the shank,
//! holder, inter-path/tool-change motion, machine limits and export precision.
use super::{
    contact::{ContactSettings, CutterContact, DepthField},
    sweep_contact::{check_cutter_sweep, CutterSweepCheck, SweepContactSettings},
    SurfaceEnvelope,
};
use crate::{MoveType, Tool, Toolpath, ToolpathPoint};
use anyhow::{bail, ensure, Context, Result};
use nalgebra::Vector3;

#[derive(Debug, Clone, Copy)]
pub struct CompensationSettings {
    pub contact: ContactSettings,
    pub sweep: SweepContactSettings,
    /// Additional lift above the certified static height. This is not an
    /// allowance to gouge: it helps the full-segment check converge.
    pub lift_margin_mm: f64,
    pub safe_z: f64,
    pub max_split_depth: u32,
    pub max_points: usize,
    pub max_contact_queries: usize,
    pub max_sweep_queries: usize,
    pub max_total_cells: usize,
}

#[derive(Debug, Clone)]
pub struct CompensatedCandidate {
    pub path: Toolpath,
    pub contact_queries: usize,
    pub sweep_queries: usize,
    pub examined_cells: usize,
    pub maximum_lift_mm: f64,
}

/// Compensate an existing +Z, vertically projected path using the actual
/// cutter profile and prove the complete linear sweeps against the supplied
/// target. Any ambiguous check or exhausted budget is an error. This does not
/// prove removal of all requested stock, and must not by itself enable export.
pub fn compensate_projected_path(
    surface: &SurfaceEnvelope,
    field: &dyn DepthField,
    tool: &Tool,
    projected: &Toolpath,
    settings: CompensationSettings,
) -> Result<CompensatedCandidate> {
    ensure!(
        projected.tool_id == tool.id,
        "Compensation tool identity does not match the path"
    );
    ensure!(
        settings.safe_z.is_finite()
            && settings.safe_z.abs() <= 1e8
            && settings.lift_margin_mm.is_finite()
            && settings.lift_margin_mm >= settings.sweep.tolerance_mm * 2.
            && settings.lift_margin_mm > 0.
            && settings.max_split_depth <= 32
            && settings.max_points >= 2
            && settings.max_contact_queries > 0
            && settings.max_sweep_queries > 0
            && settings.max_total_cells > 0,
        "Invalid compensation limits or safety margin"
    );
    ensure!(
        projected.points.len() >= 2 && projected.points.len() <= settings.max_points,
        "Invalid projected path size"
    );
    ensure!(
        matches!(projected.points[0].move_type, MoveType::Rapid)
            && projected.points[0].position.z >= settings.safe_z,
        "Compensation requires an explicit initial rapid point on the safe plane"
    );
    for point in &projected.points {
        ensure!(
            point
                .position
                .coords
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1e8)
                && point.orientation.as_ref() == &Vector3::z()
                && point.feed_rate.is_finite(),
            "Compensation requires finite positions and an exact fixed +Z axis"
        );
        if matches!(
            point.move_type,
            MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut
        ) {
            ensure!(
                point.feed_rate > 0. && point.position.z < settings.safe_z,
                "Invalid cutting feed or clearance"
            );
        } else {
            ensure!(
                point.position.z >= settings.safe_z,
                "Rapid and retract endpoints must be on or above the safe plane"
            );
        }
    }
    let contact = CutterContact::new(surface, field, tool, settings.contact)?;
    let mut planner = Planner {
        surface,
        field,
        contact,
        settings,
        contacts: 0,
        sweeps: 0,
        cells: 0,
        max_lift: 0.,
    };
    let mut adjusted = Vec::with_capacity(projected.points.len());
    for point in &projected.points {
        let mut next = point.clone();
        if matches!(
            next.move_type,
            MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut
        ) {
            planner.lift(&mut next)?;
        }
        adjusted.push(next);
    }
    let mut path = Toolpath::new(
        projected.tool_id,
        projected.operation,
        format!("{} (cutter compensated candidate)", projected.name),
    );
    path.process = projected.process;
    path.points.push(adjusted[0].clone());
    for pair in adjusted.windows(2) {
        planner.append_checked(&pair[0], &pair[1], 0, &mut path.points)?;
    }
    Ok(CompensatedCandidate {
        path,
        contact_queries: planner.contacts,
        sweep_queries: planner.sweeps,
        examined_cells: planner.cells,
        maximum_lift_mm: planner.max_lift,
    })
}

/// Propose a single axial finishing pass at a selected XY location using a
/// second tool. The actual tool contact and complete plunge/retract are checked
/// against the same target field. This can reduce a residual at the point but
/// does not prove area coverage, safe tool changes, or export readiness.
#[allow(clippy::too_many_arguments)]
pub fn propose_residual_spot_candidate(
    surface: &SurfaceEnvelope,
    field: &dyn DepthField,
    tool: &Tool,
    xy: [f64; 2],
    plunge_rate: f64,
    process: crate::ToolpathProcess,
    settings: CompensationSettings,
) -> Result<CompensatedCandidate> {
    use nalgebra::{Point3, Vector3};
    ensure!(
        xy.iter().all(|v| v.is_finite() && v.abs() <= 1e8)
            && plunge_rate.is_finite()
            && plunge_rate > 0.
            && process.spindle_speed.is_finite()
            && process.spindle_speed > 0.,
        "Invalid residual finishing point or process"
    );
    let hit = surface
        .height(xy)
        .ok_or_else(|| anyhow::anyhow!("No model surface under residual finishing point"))?;
    let depth = field.depth(xy);
    ensure!(
        depth.is_finite() && depth >= 0.,
        "Invalid residual target depth"
    );
    let proposed_z = hit.z - depth;
    ensure!(
        proposed_z.is_finite() && proposed_z < settings.safe_z,
        "Invalid residual finishing height"
    );
    let mut path = Toolpath::new(
        tool.id,
        crate::OperationType::Contour,
        "Residual point finishing candidate",
    );
    path.process = Some(process);
    path.points.push(ToolpathPoint::rapid(Point3::new(
        xy[0],
        xy[1],
        settings.safe_z,
    )));
    path.points.push(ToolpathPoint {
        position: Point3::new(xy[0], xy[1], proposed_z),
        orientation: Vector3::z_axis(),
        feed_rate: plunge_rate,
        move_type: MoveType::LeadIn,
    });
    path.points.push(ToolpathPoint::retract(Point3::new(
        xy[0],
        xy[1],
        settings.safe_z,
    )));
    compensate_projected_path(surface, field, tool, &path, settings)
}

/// Propose a continuous fixed-axis finishing pass between two residual
/// locations. Every resulting segment, including the bridge, is checked
/// against the target; stock, fixtures, machine and NC still need separate
/// validation. The bridge may cross surface gaps only if the cutter sweep can
/// be certified against every represented obstacle.
#[allow(clippy::too_many_arguments)]
pub fn propose_residual_bridge_candidate(
    surface: &SurfaceEnvelope,
    field: &dyn DepthField,
    tool: &Tool,
    from_xy: [f64; 2],
    to_xy: [f64; 2],
    plunge_rate: f64,
    cut_feed: f64,
    process: crate::ToolpathProcess,
    settings: CompensationSettings,
) -> Result<CompensatedCandidate> {
    use nalgebra::{Point3, Vector3};
    ensure!(
        from_xy
            .iter()
            .chain(&to_xy)
            .all(|v| v.is_finite() && v.abs() <= 1e8)
            && plunge_rate.is_finite()
            && plunge_rate > 0.
            && cut_feed.is_finite()
            && cut_feed > 0.
            && process.spindle_speed.is_finite()
            && process.spindle_speed > 0.,
        "Invalid residual bridge parameters"
    );
    let height = |xy: [f64; 2]| -> Result<f64> {
        let hit = surface
            .height(xy)
            .ok_or_else(|| anyhow::anyhow!("No surface under residual bridge endpoint"))?;
        let depth = field.depth(xy);
        ensure!(
            depth.is_finite() && depth >= 0.,
            "Invalid residual target depth"
        );
        let z = hit.z - depth;
        ensure!(
            z.is_finite() && z < settings.safe_z,
            "Invalid residual bridge height"
        );
        Ok(z)
    };
    let z0 = height(from_xy)?;
    let z1 = height(to_xy)?;
    let mut path = Toolpath::new(
        tool.id,
        crate::OperationType::Contour,
        "Residual bridge finishing candidate",
    );
    path.process = Some(process);
    path.points.push(ToolpathPoint::rapid(Point3::new(
        from_xy[0],
        from_xy[1],
        settings.safe_z,
    )));
    path.points.push(ToolpathPoint {
        position: Point3::new(from_xy[0], from_xy[1], z0),
        orientation: Vector3::z_axis(),
        feed_rate: plunge_rate,
        move_type: MoveType::LeadIn,
    });
    path.points.push(ToolpathPoint {
        position: Point3::new(to_xy[0], to_xy[1], z1),
        orientation: Vector3::z_axis(),
        feed_rate: cut_feed,
        move_type: MoveType::Linear,
    });
    path.points.push(ToolpathPoint::retract(Point3::new(
        to_xy[0],
        to_xy[1],
        settings.safe_z,
    )));
    compensate_projected_path(surface, field, tool, &path, settings)
}

/// Experimental, not export-ready results from the actual outline planner.
/// The returned paths have each passed fixed-axis cutter/target sweep checks;
/// complete material, fixtures, machine and program-link checks are still
/// required before this can become a production operation.
#[derive(Debug, Clone)]
pub struct CompensatedOutlineCandidates {
    pub paths: Vec<Toolpath>,
    pub contact_queries: usize,
    pub sweep_queries: usize,
    pub examined_cells: usize,
    pub maximum_lift_mm: f64,
}

/// Generate the actual 2D outline/flat-floor passes, project them through the
/// model envelope, then compensate every in-path motion using the cutter for
/// that tool phase. All budgets apply to the complete returned operation.
#[allow(clippy::too_many_arguments)]
pub fn generate_outline_candidates(
    model: &crate::WorkpieceModel,
    region: &crate::geometry2d::Region2,
    primary: &Tool,
    secondary: Option<&Tool>,
    machine: &crate::MachineConfig,
    outline: &crate::OutlineVCarveParams,
    projection: &crate::toolpath::projection::ProjectionParams,
    settings: CompensationSettings,
) -> Result<CompensatedOutlineCandidates> {
    use crate::geometry2d::medial::VBit;
    use crate::surface::contact::VCarveDepthField;
    use crate::toolpath::projection::SurfaceProjector;
    ensure!(
        projection.reference_z == outline.reference_z && projection.safe_z == settings.safe_z,
        "Projection reference or clearance differs from the outline/compensation settings"
    );
    let mut projector = SurfaceProjector::new(model)?;
    if let Some(face) = outline
        .surface_projection
        .filter(|sp| sp.enabled)
        .and_then(|sp| sp.face)
    {
        projector.restrict_to_face(face, region, projection.max_slope_deg)?;
    }
    let bit = VBit::from_tool(primary)?;
    let depth = outline
        .flat_bottom
        .as_ref()
        .map(|f| f.depth_mm)
        .unwrap_or(outline.max_depth);
    let field = VCarveDepthField::new(region, bit.included_angle_deg, Some(depth))?;
    let strategy = crate::OutlineVCarve {
        region: region.clone(),
    };
    let mut planar_params = outline.clone();
    planar_params.surface_projection = None;
    let planar =
        strategy.generate_with_clearing_tool(model, primary, secondary, machine, &planar_params)?;
    ensure!(!planar.is_empty(), "Outline operation generated no paths");
    let surface = projector.envelope();
    let mut result = CompensatedOutlineCandidates {
        paths: Vec::with_capacity(planar.len()),
        contact_queries: 0,
        sweep_queries: 0,
        examined_cells: 0,
        maximum_lift_mm: 0.,
    };
    let mut total_points = 0_usize;
    for path in planar {
        let tool = if path.tool_id == primary.id {
            primary
        } else {
            secondary
                .filter(|tool| tool.id == path.tool_id)
                .ok_or_else(|| {
                    anyhow::anyhow!("Missing tool T{} for projected outline phase", path.tool_id)
                })?
        };
        let mut remaining = settings;
        remaining.max_points = settings
            .max_points
            .checked_sub(total_points)
            .ok_or_else(|| anyhow::anyhow!("Outline compensation exceeds its point budget"))?;
        remaining.max_contact_queries = settings
            .max_contact_queries
            .checked_sub(result.contact_queries)
            .ok_or_else(|| anyhow::anyhow!("Outline compensation exceeds its contact budget"))?;
        remaining.max_sweep_queries = settings
            .max_sweep_queries
            .checked_sub(result.sweep_queries)
            .ok_or_else(|| anyhow::anyhow!("Outline compensation exceeds its sweep budget"))?;
        remaining.max_total_cells = settings
            .max_total_cells
            .checked_sub(result.examined_cells)
            .ok_or_else(|| anyhow::anyhow!("Outline compensation exceeds its geometry budget"))?;
        let projected = projector.project_path(&path, projection)?;
        let mut candidate =
            compensate_projected_path(&surface, &field, tool, &projected, remaining)
                .with_context(|| format!("Compensating outline path {}", path.name))?;
        // Each outline branch or floor loop has a single pass. Projection and
        // sweep refinement can both add points, including on the plunge.
        // Recover the new range without counting approach or retract moves.
        if let Some([pass]) = path.machining_passes() {
            let points = &candidate.path.points;
            if let Some(first) = points.iter().position(|p| p.move_type == MoveType::Linear) {
                let end = points.len() - 1;
                if points[end].move_type == MoveType::Retract
                    && points[first..end]
                        .iter()
                        .all(|p| p.move_type == MoveType::Linear)
                {
                    candidate.path.machining_passes = Some(vec![crate::toolpath::MachiningSpan {
                        moves: first..end,
                        number: pass.number,
                    }]);
                }
            }
        }
        total_points = total_points
            .checked_add(candidate.path.points.len())
            .ok_or_else(|| anyhow::anyhow!("Outline point count overflow"))?;
        result.contact_queries += candidate.contact_queries;
        result.sweep_queries += candidate.sweep_queries;
        result.examined_cells += candidate.examined_cells;
        result.maximum_lift_mm = result.maximum_lift_mm.max(candidate.maximum_lift_mm);
        result.paths.push(candidate.path);
    }
    Ok(result)
}

struct Planner<'a> {
    surface: &'a SurfaceEnvelope,
    field: &'a dyn DepthField,
    contact: CutterContact<'a>,
    settings: CompensationSettings,
    contacts: usize,
    sweeps: usize,
    cells: usize,
    max_lift: f64,
}
impl Planner<'_> {
    fn add_cells(&mut self, n: usize) -> Result<()> {
        self.cells = self
            .cells
            .checked_add(n)
            .ok_or_else(|| anyhow::anyhow!("Compensation work counter overflow"))?;
        ensure!(
            self.cells <= self.settings.max_total_cells,
            "Compensation exceeds its total geometry work budget"
        );
        Ok(())
    }
    fn lift(&mut self, point: &mut ToolpathPoint) -> Result<()> {
        ensure!(
            self.contacts < self.settings.max_contact_queries,
            "Compensation exceeds its contact-query budget"
        );
        self.contacts += 1;
        let result = self
            .contact
            .minimum_tip_height([point.position.x, point.position.y])?
            .ok_or_else(|| anyhow::anyhow!("No cutter contact under compensated point"))?;
        self.add_cells(result.examined_cells)?;
        let before = point.position.z;
        point.position.z = before.max(result.upper_z + self.settings.lift_margin_mm);
        ensure!(
            point.position.z.is_finite() && point.position.z < self.settings.safe_z,
            "Compensated cutter reaches the rapid plane; increase clearance or revise the geometry"
        );
        self.max_lift = self.max_lift.max(point.position.z - before);
        Ok(())
    }
    fn append_checked(
        &mut self,
        a: &ToolpathPoint,
        b: &ToolpathPoint,
        depth: u32,
        output: &mut Vec<ToolpathPoint>,
    ) -> Result<()> {
        ensure!(
            self.sweeps < self.settings.max_sweep_queries,
            "Compensation exceeds its sweep-query budget"
        );
        self.sweeps += 1;
        let result = check_cutter_sweep(
            self.surface,
            self.field,
            self.contact.profile,
            a.position,
            b.position,
            self.settings.sweep,
        )
        .with_context(|| {
            format!(
                "Cannot certify compensated segment from {:?} to {:?}",
                a.position, b.position
            )
        })?;
        let examined = match &result {
            CutterSweepCheck::Clear { examined_cells, .. }
            | CutterSweepCheck::Gouge { examined_cells, .. } => *examined_cells,
        };
        self.add_cells(examined)?;
        match result {
            CutterSweepCheck::Clear { .. } => {
                ensure!(
                    output.len() < self.settings.max_points,
                    "Compensation exceeds its path-point budget"
                );
                output.push(b.clone());
                Ok(())
            }
            CutterSweepCheck::Gouge { witness, .. } => {
                ensure!(
                    matches!(
                        b.move_type,
                        MoveType::Linear | MoveType::LeadIn | MoveType::LeadOut
                    ),
                    "A rapid or retract cutter sweep intersects the protected target"
                );
                ensure!(
                    depth < self.settings.max_split_depth,
                    "Compensated cutter sweep exceeds the subdivision limit"
                );
                let t = if witness.time > 0.05 && witness.time < 0.95 {
                    witness.time
                } else {
                    0.5
                };
                let mut mid = b.clone();
                mid.position = a.position + (b.position - a.position) * t;
                if mid.position == a.position || mid.position == b.position {
                    bail!("Compensated segment cannot be subdivided at this precision");
                }
                self.lift(&mut mid)?;
                self.append_checked(a, &mid, depth + 1, output)?;
                self.append_checked(&mid, b, depth + 1, output)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry2d::{Affine2, Path2, Region2},
        surface::contact::VCarveDepthField,
        toolpath::projection::{ProjectionParams, SurfaceProjector},
        Coolant, OperationType, ToolShape, ToolpathProcess, WorkpieceModel,
    };
    use nalgebra::{Point3, Vector3};
    use parry3d::shape::TriMesh;
    fn settings() -> CompensationSettings {
        CompensationSettings {
            contact: ContactSettings {
                tolerance_mm: 0.003,
                max_cells: 400_000,
                max_triangles: 100_000,
            },
            sweep: SweepContactSettings {
                allowed_gouge_mm: 0.01,
                tolerance_mm: 0.001,
                max_cells: 500_000,
                max_triangles: 100_000,
            },
            lift_margin_mm: 0.02,
            safe_z: 30.,
            max_split_depth: 18,
            max_points: 1000,
            max_contact_queries: 1000,
            max_sweep_queries: 2000,
            max_total_cells: 5_000_000,
        }
    }
    fn vbit() -> Tool {
        let mut tool = Tool::flat_end(7, "V90", 40., 30.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 40.,
            taper_angle: 90.,
            flute_length: 30.,
        };
        tool
    }
    fn model(slope: f32) -> WorkpieceModel {
        WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    Point3::new(-20., -60., 10. - 20. * slope),
                    Point3::new(30., -60., 10. + 30. * slope),
                    Point3::new(30., 60., 10. + 30. * slope),
                    Point3::new(-20., 60., 10. - 20. * slope),
                ],
                vec![[0, 1, 2], [0, 2, 3]],
            ),
            0.,
        )
    }
    fn projected(model: &WorkpieceModel) -> Toolpath {
        let mut source = Toolpath::new(7, OperationType::Contour, "V branch");
        source.process = Some(ToolpathProcess {
            spindle_speed: 12000.,
            coolant: Coolant::None,
        });
        source
            .points
            .push(ToolpathPoint::rapid(Point3::new(5., -0.5, 30.)));
        for (y, movement) in [(-0.5, MoveType::LeadIn), (0.5, MoveType::Linear)] {
            source.points.push(ToolpathPoint {
                position: Point3::new(5., y, -5.),
                orientation: Vector3::z_axis(),
                feed_rate: 100.,
                move_type: movement,
            });
        }
        source
            .points
            .push(ToolpathPoint::retract(Point3::new(5., 0.5, 30.)));
        SurfaceProjector::new(model)
            .unwrap()
            .project_path(
                &source,
                &ProjectionParams {
                    reference_z: 0.,
                    safe_z: 30.,
                    max_segment_mm: 2.,
                    max_slope_deg: 70.,
                },
            )
            .unwrap()
    }
    fn field_region() -> Region2 {
        let ring = Path2::rectangle(0., -50., 10., 100.)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        Region2::new(vec![ring], 0.001).unwrap()
    }
    #[test]
    fn actual_outline_generation_projects_and_compensates_all_of_its_paths() {
        let model = model(0.3);
        let ring = Path2::rectangle(1., -1., 4., 2.)
            .unwrap()
            .flatten(0.01, Affine2::default())
            .unwrap();
        let region = Region2::new(vec![ring], 0.01).unwrap();
        let mut tool = Tool::flat_end(7, "V90", 6., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        let outline = crate::OutlineVCarveParams {
            reference_z: 10.,
            max_depth: 2.,
            step_down: 2.,
            sample_step_mm: 2.,
            tolerance: 0.05,
            ..Default::default()
        };
        let projection = ProjectionParams {
            reference_z: 10.,
            safe_z: 30.,
            max_segment_mm: 5.,
            max_slope_deg: 70.,
        };
        let mut limits = settings();
        limits.contact.tolerance_mm = 0.01;
        limits.sweep.allowed_gouge_mm = 0.03;
        limits.sweep.tolerance_mm = 0.003;
        limits.lift_margin_mm = 0.05;
        let result = generate_outline_candidates(
            &model,
            &region,
            &tool,
            None,
            &crate::kinematics::default_trunnion_config(),
            &outline,
            &projection,
            limits,
        )
        .unwrap();
        assert!(!result.paths.is_empty());
        assert!(result.contact_queries > 0 && result.sweep_queries > 0);
        assert!(result
            .paths
            .iter()
            .all(|p| p.tool_id == 7 && p.points.len() >= 3));
        let mut bad = projection.clone();
        bad.reference_z = 0.;
        assert!(generate_outline_candidates(
            &model,
            &region,
            &tool,
            None,
            &crate::kinematics::default_trunnion_config(),
            &outline,
            &bad,
            limits
        )
        .is_err());
    }
    #[test]
    fn tilted_surface_lifts_a_real_projected_v_branch_and_certifies_every_segment() {
        let model = model(0.3);
        let surface = SurfaceEnvelope::from_model(&model).unwrap();
        let region = field_region();
        let field = VCarveDepthField::new(&region, 90., None).unwrap();
        let source = projected(&model);
        assert!((source.points[1].position.z - 6.5).abs() < 1e-6);
        let result =
            compensate_projected_path(&surface, &field, &vbit(), &source, settings()).unwrap();
        assert!(result.maximum_lift_mm > 1.49);
        assert_eq!(result.path.tool_id, 7);
        assert_eq!(result.path.process, source.process);
        for point in result
            .path
            .points
            .iter()
            .filter(|p| matches!(p.move_type, MoveType::LeadIn | MoveType::Linear))
        {
            assert!((8.0..8.05).contains(&point.position.z), "{point:?}");
            assert_eq!(point.feed_rate, 100.);
        }
        let profile = super::super::contact::BottomProfile::from_tool(&vbit()).unwrap();
        for edge in result.path.points.windows(2) {
            assert!(matches!(
                check_cutter_sweep(
                    &surface,
                    &field,
                    profile,
                    edge[0].position,
                    edge[1].position,
                    settings().sweep
                )
                .unwrap(),
                CutterSweepCheck::Clear { .. }
            ));
        }
        // Assuming these are all the physical cuts, no-gouge is not enough:
        // the lifted branch leaves material at the centre of the V design.
        use super::super::residual_witness::{
            prove_residual_at_point, ResidualSweep, ResidualWitnessCheck, ResidualWitnessSettings,
        };
        let movements: Vec<_> = result
            .path
            .points
            .windows(2)
            .map(|edge| ResidualSweep {
                start: edge[0].position,
                end: edge[1].position,
                profile,
            })
            .collect();
        assert!(
            matches!(prove_residual_at_point([5.,0.], 11.5, 6.5, &movements,
            ResidualWitnessSettings { allowed_residual_mm: 0.1, max_cells: 100_000 }).unwrap(),
            ResidualWitnessCheck::Proven { residual_lower_mm, .. } if residual_lower_mm > 1.4)
        );
    }
    struct ZeroDepth;
    impl DepthField for ZeroDepth {
        fn depth(&self, _: [f64; 2]) -> f64 {
            0.
        }
        fn bounds(&self, _: [f64; 2], _: [f64; 2]) -> (f64, f64) {
            (0., 0.)
        }
    }
    #[test]
    fn subdivides_and_lifts_a_sweep_over_a_ridge_between_safe_endpoints() {
        let vertices = vec![
            Point3::new(-5., -5., 0.),
            Point3::new(5., -5., 0.),
            Point3::new(5., 5., 0.),
            Point3::new(-5., 5., 0.),
            Point3::new(-1., -5., 0.),
            Point3::new(0., -5., 2.),
            Point3::new(1., -5., 0.),
            Point3::new(-1., 5., 0.),
            Point3::new(0., 5., 2.),
            Point3::new(1., 5., 0.),
        ];
        let faces = vec![
            [0, 1, 2],
            [0, 2, 3],
            [4, 5, 8],
            [4, 8, 7],
            [5, 6, 9],
            [5, 9, 8],
        ];
        let model = WorkpieceModel::with_uniform_stock(TriMesh::new(vertices, faces), 0.);
        let surface = SurfaceEnvelope::from_model(&model).unwrap();
        let tool = Tool::flat_end(1, "flat", 1., 5.);
        let mut source = Toolpath::new(1, OperationType::Contour, "ridge crossing");
        source.points = vec![
            ToolpathPoint::rapid(Point3::new(-3., 0., 30.)),
            ToolpathPoint {
                position: Point3::new(-3., 0., 0.),
                orientation: Vector3::z_axis(),
                feed_rate: 100.,
                move_type: MoveType::LeadIn,
            },
            ToolpathPoint {
                position: Point3::new(3., 0., 0.),
                orientation: Vector3::z_axis(),
                feed_rate: 200.,
                move_type: MoveType::Linear,
            },
            ToolpathPoint::retract(Point3::new(3., 0., 30.)),
        ];
        let result =
            compensate_projected_path(&surface, &ZeroDepth, &tool, &source, settings()).unwrap();
        assert!(result.path.points.len() > source.points.len());
        assert!(result.maximum_lift_mm > 1.9);
        let profile = super::super::contact::BottomProfile::from_tool(&tool).unwrap();
        for edge in result.path.points.windows(2) {
            assert!(matches!(
                check_cutter_sweep(
                    &surface,
                    &ZeroDepth,
                    profile,
                    edge[0].position,
                    edge[1].position,
                    settings().sweep
                )
                .unwrap(),
                CutterSweepCheck::Clear { .. }
            ));
        }
    }
    #[test]
    fn fails_closed_for_wrong_tool_rotary_motion_and_exhausted_budget() {
        let model = model(0.3);
        let surface = SurfaceEnvelope::from_model(&model).unwrap();
        let region = field_region();
        let field = VCarveDepthField::new(&region, 90., None).unwrap();
        let source = projected(&model);
        let mut wrong = vbit();
        wrong.id = 9;
        assert!(compensate_projected_path(&surface, &field, &wrong, &source, settings()).is_err());
        let mut tilted = source.clone();
        tilted.points[1].orientation = nalgebra::Unit::new_normalize(Vector3::new(0.1, 0., 1.));
        assert!(compensate_projected_path(&surface, &field, &vbit(), &tilted, settings()).is_err());
        let mut limited = settings();
        limited.max_contact_queries = 1;
        assert!(compensate_projected_path(&surface, &field, &vbit(), &source, limited).is_err());
    }
}
