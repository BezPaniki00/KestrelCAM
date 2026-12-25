//! Explicit integration suite: cargo test -p openmill-core --test step_import -- --ignored
use nalgebra::Point3;
use openmill_core::*;
use parry3d::query::{Ray, RayCast};
use std::path::{Path, PathBuf};
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}
fn resolve_step_python() -> PathBuf {
    if let Some(p) = std::env::var_os("OPENMILL_PYTHON") {
        return PathBuf::from(p);
    }
    let venv_win = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join(".venv-step/Scripts/python.exe");
    if venv_win.is_file() {
        return venv_win;
    }
    PathBuf::from("python")
}
fn size(model: &WorkpieceModel) -> [f32; 3] {
    let s = model.aabb.maxs - model.aabb.mins;
    [s.x, s.y, s.z]
}
fn close(actual: [f32; 3], expected: [f32; 3]) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() < 0.02, "{a} != {e}");
    }
}

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_mm_and_inch_units_are_converted_to_mm() {
    // Both files contain numeric dimensions 10 x 20 x 5, with different
    // declared file units. 10 inches must become 254 mm, not 10 mm.
    for (name, expected) in [
        ("box_mm.step", [10., 20., 5.]),
        ("box_inch.stp", [254., 508., 127.]),
    ] {
        let model = import_step(&fixture(name)).unwrap();
        close(size(&model), expected);
        assert_eq!(model.mesh.indices().len(), 12);
    }
}
#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_preserves_assembly_locations() {
    let mut model = import_step(&fixture("assembly.step")).unwrap();
    assert_eq!(model.step_faces.len(), 12);
    assert_eq!(model.step_solids.len(), 2);
    for solid in &*model.step_solids {
        assert!(!solid.name.is_empty());
        assert_eq!(solid.face_count, 6);
    }
    let tree_tris: usize = model.step_solids.iter().map(|s| s.triangle_count).sum();
    assert_eq!(tree_tris, model.mesh.indices().len());
    for solid in [1, 2] {
        assert_eq!(model.step_faces.iter().filter(|f| f.solid == Some(solid)).count(), 6);
    }
    close(size(&model), [34., 20., 15.]);
    let ray = Ray::new(Point3::new(32., 3., 30.), -nalgebra::Vector3::z());
    let hit = model.mesh.cast_local_ray(&ray, 100., false).unwrap();
    assert!((30. - hit - 15.).abs() < 0.01);
    let right = model.pick_step_face(ray.origin, ray.dir).unwrap().clone();
    let other = model.pick_step_face(Point3::new(4., 3., 30.), ray.dir).unwrap();
    assert_ne!(other.solid, right.solid);
    assert_eq!(right.surface, "Plane");
    model.set_position(nalgebra::Vector3::new(100., 0., 0.));
    assert!(model.pick_step_face(ray.origin, ray.dir).is_none());
    assert_eq!(model.pick_step_face(Point3::new(132., 3., 30.), ray.dir).unwrap().id, right.id);
}

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_xcaf_extracts_solid_names_and_colors() {
    let python = resolve_step_python();
    let dir = tempfile::tempdir().unwrap();
    let out_step = dir.path().join("named_colored.step");
    let script = r#"
import sys
from OCP.STEPCAFControl import STEPCAFControl_Writer
from OCP.STEPControl import STEPControl_AsIs
from OCP.XCAFDoc import XCAFDoc_DocumentTool, XCAFDoc_ColorGen
from OCP.TDocStd import TDocStd_Document
from OCP.TCollection import TCollection_ExtendedString
from OCP.TDataStd import TDataStd_Name
from OCP.Quantity import Quantity_Color, Quantity_TOC_sRGB
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox

doc = TDocStd_Document(TCollection_ExtendedString("MDTV-XCAF"))
st = XCAFDoc_DocumentTool.ShapeTool_s(doc.Main())
ct = XCAFDoc_DocumentTool.ColorTool_s(doc.Main())
box = BRepPrimAPI_MakeBox(10.0, 20.0, 5.0).Shape()
lbl = st.AddShape(box, False)
TDataStd_Name.Set_s(lbl, TCollection_ExtendedString("KestrelBlock"))
ct.SetColor(lbl, Quantity_Color(220/255.0, 100/255.0, 30/255.0, Quantity_TOC_sRGB), XCAFDoc_ColorGen)
w = STEPCAFControl_Writer()
w.SetNameMode(True)
w.SetColorMode(True)
w.Transfer(doc, STEPControl_AsIs)
assert w.Write(sys.argv[1]) == 1
"#;
    let status = std::process::Command::new(python)
        .args(["-c", script])
        .arg(&out_step)
        .status()
        .unwrap();
    assert!(status.success(), "failed to write colored STEP fixture");

    let model = import_step(&out_step).unwrap();
    assert_eq!(model.step_solids.len(), 1);
    let solid = &model.step_solids[0];
    assert_eq!(solid.name, "KestrelBlock");
    let col = solid.color_rgb.expect("expected RGB color from XCAF");
    assert!(
        (col[0] as i32 - 220).abs() <= 2
            && (col[1] as i32 - 100).abs() <= 2
            && (col[2] as i32 - 30).abs() <= 2,
        "unexpected color: {col:?}"
    );
    assert_eq!(solid.face_count, 6);
    assert!(model.step_faces.iter().all(|f| f.color_rgb == Some(col)));
}
#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_curved_faces_and_tessellation_tolerance() {
    let coarse = import_step_with_options(
        &fixture("cylinder.step"),
        StepImportOptions {
            linear_deflection: 0.5,
            angular_deflection: 0.8,
            ..Default::default()
        },
    )
    .unwrap();
    let fine = import_step_with_options(
        &fixture("cylinder.step"),
        StepImportOptions {
            linear_deflection: 0.01,
            angular_deflection: 0.1,
            ..Default::default()
        },
    )
    .unwrap();
    close(size(&fine), [10., 10., 12.]);
    for model in [&fine, &coarse] {
        assert_eq!(model.step_faces.len(), 3);
        let wall = model.step_faces.iter().find(|f| f.surface == "Cylinder").unwrap();
        assert!(wall.triangles.len() > 2);
        for i in 0..model.mesh.indices().len() {
            assert_eq!(model.step_face_at(i).unwrap().id == wall.id, wall.triangles.contains(&i));
        }
        assert!(model.step_face_at(model.mesh.indices().len()).is_none());
    }
    assert!(fine.mesh.indices().len() > coarse.mesh.indices().len());
}
#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_bytes_unicode_path_and_parallel_calls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("część testowa.STEP");
    std::fs::copy(fixture("box_mm.step"), &path).unwrap();
    let handle = std::thread::spawn(move || import_step(&path).map(|m| size(&m)).unwrap());
    let bytes = std::fs::read(fixture("box_mm.step")).unwrap();
    let model = import_step_reader(&bytes[..]).unwrap();
    close(size(&model), handle.join().unwrap());
}
#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_rejects_corruption_and_mesh_budget_overflow() {
    assert!(import_step_reader(&b"ISO-10303-21; corrupt"[..]).is_err());
    assert!(import_step_reader(
        &b"ISO-10303-21; HEADER; ENDSEC; DATA; ENDSEC; END-ISO-10303-21;"[..]
    )
    .is_err());
    assert!(import_step_with_options(
        &fixture("box_mm.step"),
        StepImportOptions {
            max_triangles: 1,
            ..Default::default()
        }
    )
    .is_err());
}

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_curved_mesh_upper_patches_agree_with_surface_at_interior_points() {
    use openmill_core::surface::{
        upper_patch::{certify_upper_patch, UpperPatchCheck},
        SurfaceEnvelope,
    };
    let model = import_step(&fixture("curved_surface.step")).unwrap();
    let surface = SurfaceEnvelope::from_model(&model).unwrap();
    let (mut upper, mut hidden, mut ambiguous, mut vertical) = (0, 0, 0, 0);
    for index in 0..surface.triangle_count() {
        match certify_upper_patch(&surface, index).unwrap() {
            UpperPatchCheck::Upper(patch) => {
                upper += 1;
                let vertices = patch.triangle().vertices;
                let centre = (vertices[0].coords + vertices[1].coords + vertices[2].coords) / 3.;
                let hit = surface
                    .height([centre.x, centre.y])
                    .expect("upper patch centroid must be supported");
                assert!(
                    (hit.z - centre.z).abs() < 0.0001,
                    "face {index}: height {} differs from centroid {}",
                    hit.z,
                    centre.z
                );
            }
            UpperPatchCheck::Hidden { .. } | UpperPatchCheck::HiddenByUnion { .. } => hidden += 1,
            UpperPatchCheck::Ambiguous { .. } => ambiguous += 1,
            UpperPatchCheck::Vertical => vertical += 1,
        }
    }
    println!("STEP curved mesh: {upper} upper, {hidden} hidden, {ambiguous} ambiguous, {vertical} vertical");
    assert!(upper > 0, "at least some upper faces should be certifiable");
    assert_eq!(
        upper + hidden + ambiguous + vertical,
        surface.triangle_count()
    );
}

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_curved_mesh_ambiguous_faces_are_partitioned_without_area_loss() {
    use openmill_core::surface::{
        upper_patch::{
            certify_upper_patch, partition_upper_patch, UpperPartitionSettings, UpperPatchCheck,
        },
        SurfaceEnvelope, SurfaceTriangle,
    };
    fn area(t: &SurfaceTriangle) -> f64 {
        let [a, b, c] = t.vertices;
        ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5
    }
    let model = import_step(&fixture("curved_surface.step")).unwrap();
    let surface = SurfaceEnvelope::from_model(&model).unwrap();
    let (mut faces, mut upper, mut hidden, mut unresolved) = (0, 0, 0, 0);
    let (mut upper_area, mut hidden_area, mut unresolved_area) = (0_f64, 0_f64, 0_f64);
    let mut unresolved_by_reason = [0_usize; 3];
    for index in 0..surface.triangle_count() {
        if !matches!(
            certify_upper_patch(&surface, index).unwrap(),
            UpperPatchCheck::Ambiguous { .. }
        ) {
            continue;
        }
        faces += 1;
        let result = partition_upper_patch(
            &surface,
            index,
            UpperPartitionSettings {
                max_cells: 1023,
                max_depth: 9,
            },
        )
        .unwrap();
        assert!(!result.vertical);
        let (mut sum_upper, mut sum_hidden, mut sum_unresolved) = (0_f64, 0_f64, 0_f64);
        for piece in &result.upper {
            upper += 1;
            sum_upper += area(piece.triangle());
            let v = piece.triangle().vertices;
            let centre = (v[0].coords + v[1].coords + v[2].coords) / 3.;
            let z = surface.height([centre.x, centre.y]).unwrap().z;
            assert!(
                (z - centre.z).abs() < 0.0001,
                "face {index} piece centroid differs from envelope"
            );
        }
        for piece in &result.hidden {
            hidden += 1;
            sum_hidden += area(&piece.triangle);
        }
        for piece in &result.unresolved {
            unresolved += 1;
            let reason = match piece.reason {
                openmill_core::surface::upper_patch::UnresolvedReason::CellBudget => 0,
                openmill_core::surface::upper_patch::UnresolvedReason::DepthLimit => 1,
                openmill_core::surface::upper_patch::UnresolvedReason::NumericalSplit => 2,
            };
            unresolved_by_reason[reason] += 1;
            sum_unresolved += area(&piece.triangle);
        }
        let expected = area(&surface.triangle(index).unwrap());
        assert!(
            (sum_upper + sum_hidden + sum_unresolved - expected).abs() < 1e-9 * expected.max(1.),
            "source face {index} area mismatch"
        );
        upper_area += sum_upper;
        hidden_area += sum_hidden;
        unresolved_area += sum_unresolved;
    }
    println!("Partitioned {faces} ambiguous STEP faces: {upper} upper pieces ({upper_area:.6} mm²), {hidden} hidden ({hidden_area:.6} mm²), {unresolved} unresolved ({unresolved_area:.6} mm²)");
    println!("Unresolved reasons (budget, depth, numerical split): {unresolved_by_reason:?}");
    assert!(faces > 0 && upper + hidden > 0);
}

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_curved_model_generates_cutter_checked_outline_candidates() {
    use openmill_core::geometry2d::{Affine2, Path2, Region2};
    use openmill_core::surface::compensated_path::{
        generate_outline_candidates, CompensationSettings,
    };
    use openmill_core::surface::contact::ContactSettings;
    use openmill_core::surface::sweep_contact::SweepContactSettings;
    use openmill_core::toolpath::projection::ProjectionParams;
    let mut model = import_step(&fixture("curved_surface.step")).unwrap();
    model.stock = openmill_core::model::StockShape::ImportedModel;
    let ring = Path2::rectangle(19., 10., 2., 2.)
        .unwrap()
        .flatten(0.01, Affine2::default())
        .unwrap();
    let region = Region2::new(vec![ring], 0.01).unwrap();
    let mut tool = Tool::flat_end(7, "V90", 4., 5.);
    tool.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 4.,
        taper_angle: 90.,
        flute_length: 5.,
    };
    tool.holder = Some(ToolHolder {
        name: "test holder".into(),
        profile: vec![(0., 2.5), (5., 2.5)],
        origin: HolderOrigin::default(),
    });
    let outline = OutlineVCarveParams {
        reference_z: 20.,
        max_depth: 1.,
        step_down: 1.,
        sample_step_mm: 2.,
        tolerance: 0.08,
        ..Default::default()
    };
    let projection = ProjectionParams {
        reference_z: 20.,
        safe_z: 50.,
        max_segment_mm: 5.,
        max_slope_deg: 70.,
    };
    let options = CompensationSettings {
        contact: ContactSettings {
            tolerance_mm: 0.03,
            max_cells: 300_000,
            max_triangles: 100_000,
        },
        sweep: SweepContactSettings {
            allowed_gouge_mm: 0.05,
            tolerance_mm: 0.005,
            max_cells: 400_000,
            max_triangles: 100_000,
        },
        lift_margin_mm: 0.1,
        safe_z: 50.,
        max_split_depth: 18,
        max_points: 2000,
        max_contact_queries: 2000,
        max_sweep_queries: 4000,
        max_total_cells: 20_000_000,
    };
    let candidate = generate_outline_candidates(
        &model,
        &region,
        &tool,
        None,
        &kinematics::default_trunnion_config(),
        &outline,
        &projection,
        options,
    )
    .unwrap();
    assert!(!candidate.paths.is_empty() && candidate.sweep_queries > 0);
    use openmill_core::surface::assembly::{AssemblyPart, AssemblySettings, HolderOrigin};
    use openmill_core::surface::motion_audit::{
        audit_compensated_outline_phase, MotionAudit, MotionAuditSettings,
    };
    let initial_tip = candidate.paths[0].points[0].position;
    let audit_settings = MotionAuditSettings {
        assembly: AssemblySettings::default(),
        holder_origin: HolderOrigin::HolderFaceAtOverallLength,
        max_segments: 5000,
        max_obstacle_pairs: 10_000_000,
    };
    assert!(matches!(
        audit_compensated_outline_phase(
            &model,
            &tool,
            initial_tip,
            &candidate,
            &[],
            audit_settings
        )
        .unwrap(),
        MotionAudit::Clear { .. }
    ));
    let fixture = Fixture::new_box(
        "at initial cutter",
        [0.1; 3],
        [initial_tip.x, initial_tip.y, initial_tip.z + 0.5],
    );
    assert!(
        matches!(audit_compensated_outline_phase(&model, &tool, initial_tip, &candidate, &[fixture], audit_settings).unwrap(), MotionAudit::PotentialCollision { collision, .. } if collision.part == AssemblyPart::Cutter)
    );
    // Compose stock-column and full-patch coverage checks on a certified
    // local part of this same imported solid. All candidate cuts are included;
    // path links are at safe height and retracts move vertically.
    use openmill_core::surface::{
        contact::VCarveDepthField,
        coverage::{CoverageCheck, CoverageSettings},
        motion_trace::trace_fixed_axis_paths,
        stock_column::{
            PatchRefinementSettings, RefinedPatchCoverage, RefinedRegionCoverage,
            SolidPatchCoverage, SolidPatchSetCoverage, SolidRegionCoverage, StockColumnAuditor,
            StockColumnSettings,
        },
        upper_patch::{certify_upper_patch, inscribe_upper_patch, UpperPatchCheck},
    };
    let auditor = StockColumnAuditor::new(&model).unwrap();
    let query = [19.37, 10.73];
    let hit = auditor.surface().height(query).unwrap();
    let source = match certify_upper_patch(auditor.surface(), hit.triangle_index).unwrap() {
        UpperPatchCheck::Upper(p) => p,
        other => panic!("Unexpected source face {other:?}"),
    };
    let local = inscribe_upper_patch(auditor.surface(), &source, query, 50_000)
        .unwrap()
        .unwrap();
    let field = VCarveDepthField::new(&region, 90., Some(1.)).unwrap();
    let moves = trace_fixed_axis_paths(
        &candidate.paths,
        &[tool.clone()],
        auditor.stock_top(),
        10_000,
    )
    .unwrap();
    // Attempt the entire outline, collecting only whole upper mesh faces.
    // Partial/ambiguous faces are not silently treated as certified.
    let (low, high) = region.bounds().unwrap();
    let mut patches = Vec::new();
    for i in 0..auditor.surface().triangle_count() {
        let tri = auditor.surface().triangle(i).unwrap();
        let overlaps = (0..2).all(|axis| {
            tri.vertices
                .iter()
                .map(|p| p[axis])
                .fold(f64::NEG_INFINITY, f64::max)
                >= low[axis]
                && tri
                    .vertices
                    .iter()
                    .map(|p| p[axis])
                    .fold(f64::INFINITY, f64::min)
                    <= high[axis]
        });
        if overlaps {
            if let UpperPatchCheck::Upper(patch) =
                certify_upper_patch(auditor.surface(), i).unwrap()
            {
                patches.push(patch);
            }
        }
    }
    assert!(!patches.is_empty());
    let region_result = auditor
        .certify_vcarve_paths(
            &field,
            &patches,
            &candidate.paths,
            &[tool.clone()],
            StockColumnSettings {
                max_triangles: 10_000,
                max_clip_vertices: 1_000_000,
            },
            CoverageSettings {
                allowed_residual_mm: 0.1,
                max_cells: 500,
                max_pose_queries: 200_000,
                max_witness_cells: 10_000,
            },
            10_000,
            1000,
            10_000,
        )
        .unwrap();
    println!(
        "STEP full region audit ({} patches): {region_result:?}",
        patches.len()
    );
    assert!(!matches!(
        region_result,
        SolidRegionCoverage::PatchSet(SolidPatchSetCoverage::Covered { .. })
    ));
    let refined = auditor
        .certify_refined_vcarve_paths(
            &field,
            &patches,
            &candidate.paths,
            &[tool.clone()],
            StockColumnSettings {
                max_triangles: 10_000,
                max_clip_vertices: 1_000_000,
            },
            CoverageSettings {
                allowed_residual_mm: 0.1,
                max_cells: 500,
                max_pose_queries: 200_000,
                max_witness_cells: 10_000,
            },
            10_000,
            1000,
            10_000,
            PatchRefinementSettings {
                max_checks: 100,
                max_depth: 16,
            },
        )
        .unwrap();
    println!("STEP refined region audit: {refined:?}");
    assert!(!matches!(
        refined,
        RefinedRegionCoverage::Patches(RefinedPatchCoverage::Covered { .. })
    ));
    let local_result = auditor
        .certify_coverage(
            &local,
            &field,
            &moves,
            StockColumnSettings {
                max_triangles: 10_000,
                max_clip_vertices: 1_000_000,
            },
            CoverageSettings {
                allowed_residual_mm: 0.1,
                max_cells: 500,
                max_pose_queries: 200_000,
                max_witness_cells: 10_000,
            },
        )
        .unwrap();
    println!("STEP local stock and coverage: {local_result:?}");
    let (witness, proven_lower) = match local_result {
        SolidPatchCoverage::Checked(CoverageCheck::Residual {
            xy,
            residual_lower_mm,
            ..
        }) if residual_lower_mm > 0.1 => (xy, residual_lower_mm),
        other => panic!("Expected a proven residual: {other:?}"),
    };
    // Independent check, directly from the path vertices and rectangle.
    // For a sharp V90, bottom = Z + radius. Extend the cone beyond its
    // rim for a conservative lower bound. Between samples the change is
    // at most the sum of vertical and horizontal travel to a sample.
    assert!(local.contains_xy(witness));
    let [x, y] = witness;
    let top = auditor.surface().height(witness).unwrap().z;
    let target = top - (x - 19.).min(21. - x).min(y - 10.).min(12. - y).clamp(0., 1.);
    let (mut lower, mut upper) = (top, top);
    for path in &candidate.paths {
        for edge in path.points.windows(2) {
            let a = edge[0].position;
            let d = edge[1].position - a;
            let steps = 4096;
            let error = (d.z.abs() + d.x.hypot(d.y)) / (2. * steps as f64) + 1e-9;
            for i in 0..=steps {
                let p = a + d * (i as f64 / steps as f64);
                let r = (x - p.x).hypot(y - p.y);
                lower = lower.min(p.z + r - error);
                if r <= 2. && p.z + 5. >= top {
                    upper = upper.min(p.z + r + 1e-9);
                }
            }
        }
    }
    println!(
        "STEP independent V90 at {witness:?}: target {target:.6}, floor {lower:.6}..{upper:.6}, residual {:.6}..{:.6} mm",
        lower - target, upper - target
    );
    assert!(lower - target > 0.1 && lower <= upper);
    assert!(proven_lower <= upper - target);
    // Iteratively plan sharper-tool spot passes, re-auditing after each. A
    // budget-limited result must retain the next unresolved residual witness.
    use openmill_core::surface::contact::DepthField;
    use openmill_core::surface::motion_audit::audit_fixed_tool_phase;
    use openmill_core::surface::residual_finish::{
        plan_region_residual_spots, plan_residual_spots, RegionFinishSettings, RegionFinishState,
        ResidualFinishSettings, ResidualFinishState,
    };
    let mut finishing_tool = Tool::flat_end(8, "V60 finish", 2., 5.);
    finishing_tool.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 2.,
        taper_angle: 60.,
        flute_length: 5.,
    };
    finishing_tool.holder = Some(ToolHolder {
        name: "finish holder".into(),
        profile: vec![(0., 1.5), (4., 1.5)],
        origin: HolderOrigin::default(),
    });
    let mut finish_options = options;
    finish_options.contact.tolerance_mm = 0.005;
    finish_options.sweep.allowed_gouge_mm = 0.01;
    finish_options.sweep.tolerance_mm = 0.001;
    finish_options.lift_margin_mm = 0.01;
    let process = ToolpathProcess {
        spindle_speed: 14000.,
        coolant: Coolant::Mist,
    };
    let whole_finish = plan_region_residual_spots(
        &auditor,
        &field,
        &patches,
        &candidate.paths,
        &[tool.clone()],
        &finishing_tool,
        120.,
        process,
        RegionFinishSettings {
            stock: StockColumnSettings {
                max_triangles: 10_000,
                max_clip_vertices: 1_000_000,
            },
            coverage: CoverageSettings {
                allowed_residual_mm: 0.1,
                max_cells: 500,
                max_pose_queries: 200_000,
                max_witness_cells: 10_000,
            },
            compensation: finish_options,
            refinement: PatchRefinementSettings {
                max_checks: 32,
                max_depth: 8,
            },
            max_patches: 10_000,
            max_fan_triangles: 1000,
            max_moves: 10_000,
            max_spots: 3,
            max_witness_probes: 64,
        },
    )
    .unwrap();
    println!(
        "STEP whole-region finishing: {} spots, {:?}",
        whole_finish.spots.len(),
        whole_finish.state
    );
    assert_eq!(whole_finish.spots.len(), 3);
    assert!(whole_finish
        .spots
        .iter()
        .all(|path| path.tool_id == finishing_tool.id && path.process == Some(process)));
    assert!(matches!(whole_finish.state,
        RegionFinishState::SpotLimit { residual_lower_mm, .. } if residual_lower_mm > 0.1));
    {
        use openmill_core::surface::contact::DepthField;
        use openmill_core::surface::residual_witness::{
            prove_residual_at_point, ResidualWitnessCheck, ResidualWitnessSettings,
        };
        let mut executed = candidate.paths.clone();
        let tool_set = [tool.clone(), finishing_tool.clone()];
        for spot in &whole_finish.spots {
            let point = spot.points.iter().find(|p| p.move_type == MoveType::LeadIn).unwrap();
            let xy = [point.position.x, point.position.y];
            let hit = auditor.surface().height(xy).unwrap();
            let (depth_lower, _) = field.point_bounds(xy);
            let error = xy[0].abs().max(xy[1].abs()).max(hit.z.abs()).max(1.) * f64::EPSILON * 2048.;
            let witness_limits = ResidualWitnessSettings { allowed_residual_mm: 0.1, max_cells: 10_000 };
            let before = trace_fixed_axis_paths(&executed, &tool_set, auditor.stock_top(), 10_000).unwrap();
            assert!(matches!(prove_residual_at_point(xy, hit.z-error, hit.z+error-depth_lower,
                &before, witness_limits).unwrap(), ResidualWitnessCheck::Proven { residual_lower_mm, .. } if residual_lower_mm > 0.1));
            executed.push(spot.clone());
            let after = trace_fixed_axis_paths(&executed, &tool_set, auditor.stock_top(), 10_000).unwrap();
            assert!(matches!(prove_residual_at_point(xy, hit.z-error, hit.z+error-depth_lower,
                &after, witness_limits).unwrap(), ResidualWitnessCheck::Inconclusive { .. }));
        }
    }
    let finish = plan_residual_spots(
        &auditor,
        &local,
        &field,
        &moves,
        &finishing_tool,
        120.,
        process,
        ResidualFinishSettings {
            stock: StockColumnSettings {
                max_triangles: 10_000,
                max_clip_vertices: 1_000_000,
            },
            coverage: CoverageSettings {
                allowed_residual_mm: 0.1,
                max_cells: 500,
                max_pose_queries: 200_000,
                max_witness_cells: 10_000,
            },
            compensation: finish_options,
            max_spots: 2,
            max_total_moves: 10_000,
            bridge_feed: None,
            planning_residual_mm: None,
        },
    )
    .unwrap();
    assert_eq!(finish.spots.len(), 2);
    assert!(
        matches!(finish.state,ResidualFinishState::SpotLimit { residual_lower_mm, .. } if residual_lower_mm>0.1)
    );
    assert!(finish
        .spots
        .iter()
        .all(|path| path.tool_id == 8 && path.process == Some(process)));
    let surface_height = auditor.surface().height(witness).unwrap().z;
    let target = surface_height - field.depth(witness);
    let tip = finish.spots[0]
        .points
        .iter()
        .find(|point| point.move_type == MoveType::LeadIn)
        .unwrap();
    assert_eq!(
        tip.position.xy(),
        nalgebra::Point2::new(witness[0], witness[1])
    );
    assert_eq!(tip.feed_rate, 120.);
    assert!(
        tip.position.z <= target + 0.1,
        "finish tip {} above target {target}",
        tip.position.z
    );
    assert!(tip.position.z + finishing_tool.shape.flute_length() >= surface_height);
    assert!(matches!(
        audit_fixed_tool_phase(
            &model,
            &finishing_tool,
            finish.spots[0].points[0].position,
            &finish.spots,
            &[],
            audit_settings
        )
        .unwrap(),
        MotionAudit::Clear { .. }
    ));
    println!(
        "STEP V60 finishing: {} spots, {:?}, first spot excess {:.6} mm",
        finish.spots.len(),
        finish.state,
        tip.position.z - target
    );
    // Independent analytic V90 samples against the upper mesh surface. This
    // is an additional check, not a substitute for the continuous certificate.
    let surface = openmill_core::surface::SurfaceEnvelope::from_model(&model).unwrap();
    for path in &candidate.paths {
        for edge in path.points.windows(2) {
            for i in 0..=8 {
                let tip =
                    edge[0].position + (edge[1].position - edge[0].position) * (i as f64 / 8.);
                for radius in [0_f64, 0.5, 1.] {
                    for angle in 0..8 {
                        let t = angle as f64 * std::f64::consts::TAU / 8.;
                        let q = [tip.x + radius * t.cos(), tip.y + radius * t.sin()];
                        let hit = surface.height(q).expect("sample must remain on the model");
                        let target = hit.z - region.signed_distance(q).clamp(0., 1.);
                        assert!(
                            target - (tip.z + radius) <= options.sweep.allowed_gouge_mm + 1e-7,
                            "sample gouge: target {target}, tip {tip:?}, radius {radius}"
                        );
                    }
                }
            }
        }
    }
    println!(
        "STEP candidate: {} paths, {} contacts, {} sweep checks, maximum lift {:.4} mm",
        candidate.paths.len(),
        candidate.contact_queries,
        candidate.sweep_queries,
        candidate.maximum_lift_mm
    );
}

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_curved_closed_stock_has_a_proven_column_under_a_top_face() {
    use openmill_core::geometry2d::{Affine2, Path2, Region2};
    use openmill_core::surface::{
        contact::VCarveDepthField,
        stock_column::{StockColumnAuditor, StockColumnCheck, StockColumnSettings},
        upper_patch::{certify_upper_patch, inscribe_upper_patch, UpperPatchCheck},
    };
    let mut model = import_step(&fixture("curved_surface.step")).unwrap();
    model.stock = openmill_core::model::StockShape::ImportedModel;
    let auditor = StockColumnAuditor::new(&model).unwrap();
    let ring = Path2::rectangle(19., 10., 2., 2.)
        .unwrap()
        .flatten(0.01, Affine2::default())
        .unwrap();
    let region = Region2::new(vec![ring], 0.01).unwrap();
    let field = VCarveDepthField::new(&region, 90., Some(1.)).unwrap();
    let query = [19.37, 10.73];
    let hit = auditor.surface().height(query).unwrap();
    let patch = match certify_upper_patch(auditor.surface(), hit.triangle_index).unwrap() {
        UpperPatchCheck::Upper(patch) => patch,
        other => panic!("Expected a certifiable upper patch: {other:?}"),
    };
    let limits = StockColumnSettings {
        max_triangles: 10_000,
        max_clip_vertices: 1_000_000,
    };
    assert!(matches!(
        auditor.certify(&patch, &field, limits).unwrap(),
        StockColumnCheck::BoundaryCrosses { .. }
    ));
    let local = inscribe_upper_patch(auditor.surface(), &patch, query, 50_000)
        .unwrap()
        .expect("exact interior patch");
    let result = auditor.certify(&local, &field, limits).unwrap();
    println!(
        "STEP source face {}: local stock column {result:?}",
        hit.triangle_index
    );
    assert!(matches!(result, StockColumnCheck::Solid { .. }));
}

#[test]
#[ignore = "requires Python and cadquery-ocp; run explicitly"]
fn step_analytical_cad_metadata_heal_and_transformed_holes() {
    // 1. box_mm.step: 10 x 20 x 5 mm -> 6 planar faces with exact area & outward normals
    let box_model = import_step_with_options(
        &fixture("box_mm.step"),
        StepImportOptions {
            heal_geometry: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(box_model.step_faces.len(), 6);
    let total_box_area: f64 = box_model
        .step_faces
        .iter()
        .map(|f| f.area_mm2.expect("plane area_mm2"))
        .sum();
    let expected_box_area = 2.0 * (10.0 * 20.0 + 10.0 * 5.0 + 20.0 * 5.0);
    assert!(
        (total_box_area - expected_box_area).abs() < 1e-3,
        "box area={total_box_area} != {expected_box_area}"
    );
    for face in &*box_model.step_faces {
        assert_eq!(face.surface, "Plane");
        let n = face.axis_or_normal.expect("plane normal");
        let norm = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((norm - 1.0).abs() < 1e-6);
    }

    // 2. cylinder.step: R=5 mm, H=12 mm -> cylindrical wall with exact radius=5, area=2*pi*5*12
    let mut cyl_model = import_step_with_options(
        &fixture("cylinder.step"),
        StepImportOptions {
            heal_geometry: true,
            ..Default::default()
        },
    )
    .unwrap();
    let wall = cyl_model
        .step_faces
        .iter()
        .find(|f| f.surface == "Cylinder")
        .expect("cylinder wall");
    assert!((wall.radius_mm.unwrap() - 5.0).abs() < 1e-6);
    let expected_cyl_area = 2.0 * std::f64::consts::PI * 5.0 * 12.0;
    assert!((wall.area_mm2.unwrap() - expected_cyl_area).abs() < 1e-3);
    let axis = wall.axis_or_normal.unwrap();
    assert!((axis[2].abs() - 1.0).abs() < 1e-6);

    // Transform cylinder with uniform XY scale (2.0), axial Z scale (1.5), and translation
    let wall_id = wall.id;
    cyl_model.set_transform_full(
        nalgebra::Vector3::new(10.0, -5.0, 2.0),
        [0.0, 0.0, 0.0],
        [2.0, 2.0, 1.5],
    );
    let feat = cyl_model
        .step_face_to_hole_feature(wall_id, 1)
        .expect("uniform radial scale converts cylinder face");
    match feat.kind {
        FeatureKind::Hole {
            axis,
            diameter,
            depth,
            ..
        } => {
            assert!((diameter - 20.0).abs() < 1e-3, "diameter={diameter}");
            assert!((depth - 18.0).abs() < 1e-3, "depth={depth}");
            assert!((axis.z - 1.0).abs() < 1e-4, "outward axis={axis:?}");
        }
        _ => panic!("expected Hole feature"),
    }

    // Non-uniform radial scale must be rejected
    cyl_model.set_transform_full(
        nalgebra::Vector3::zeros(),
        [0.0, 0.0, 0.0],
        [2.0, 1.0, 1.0],
    );
    assert!(cyl_model.step_face_to_hole_feature(wall_id, 1).is_none());

    // 3. Generate a STEP block with a bored Ø8 mm blind hole and verify detect_step_holes()
    let python = resolve_step_python();
    let dir = tempfile::tempdir().unwrap();
    let hole_step = dir.path().join("block_with_blind_hole.step");
    let script = r#"
import sys
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut
from OCP.STEPControl import STEPControl_Writer, STEPControl_AsIs
from OCP.gp import gp_Pnt, gp_Dir, gp_Ax2

box = BRepPrimAPI_MakeBox(gp_Pnt(-15, -15, 0), gp_Pnt(15, 15, 10)).Shape()
cyl = BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(4, -3, 3), gp_Dir(0, 0, 1)), 4.0, 8.0).Shape()
part = BRepAlgoAPI_Cut(box, cyl).Shape()
w = STEPControl_Writer()
w.Transfer(part, STEPControl_AsIs)
assert w.Write(sys.argv[1]) == 1
"#;
    let status = std::process::Command::new(&python)
        .args(["-c", script])
        .arg(&hole_step)
        .status()
        .unwrap();
    assert!(status.success(), "failed to write blind-hole STEP fixture");

    let mut hole_model = import_step(&hole_step).unwrap();
    hole_model.set_transform_full(
        nalgebra::Vector3::new(10.0, 20.0, 5.0),
        [0.0, 0.0, 90.0],
        [1.0, 1.0, 1.0],
    );
    let holes = hole_model.detect_step_holes();
    assert_eq!(holes.len(), 1, "expected 1 detected STEP hole");
    match holes[0].kind {
        FeatureKind::Hole {
            position,
            axis,
            diameter,
            depth,
        } => {
            assert!((diameter - 8.0).abs() < 1e-3, "diameter={diameter}");
            assert!((depth - 7.0).abs() < 1e-3, "depth={depth}");
            assert!((axis.z - 1.0).abs() < 1e-4, "outward axis={axis:?}");
            // Original hole (4, -3, 10) rotated +90° around Z (orig center 0,0,5) -> (3, 4, 10), + (10,20,5) -> (13, 24, 15)
            assert!((position.x - 13.0).abs() < 1e-2, "pos={position:?}");
            assert!((position.y - 24.0).abs() < 1e-2, "pos={position:?}");
            assert!((position.z - 15.0).abs() < 1e-2, "pos={position:?}");
        }
        _ => panic!("expected Hole"),
    }
}
