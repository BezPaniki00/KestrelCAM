//! Regression matrix covering E9.3 (relief rough/finish allowance & NC export),
//! E10.3 (Photo, Sketch, Diamond Drag spindle interlock across all 7 posts),
//! and E13.1 (3+2, 4+1, 4-axis, 5-axis surface/swarf/geodesic/pencil/roughing).

use openmill_core::*;
use openmill_post::{get_post, post_operation, POST_PROCESSOR_NAMES};

fn build_l_bracket_model() -> WorkpieceModel {
    // Connected watertight L-bracket extruded from X=0 to X=20:
    // YZ profile (CCW viewed from +X): (0,0)->(20,0)->(20,20)->(10,20)->(10,10)->(0,10).
    // Shares the true concave 90° inner edge along (0,10,10) -- (20,10,10).
    let prof = [
        (0.0_f64, 0.0_f64),
        (20.0, 0.0),
        (20.0, 20.0),
        (10.0, 20.0),
        (10.0, 10.0),
        (0.0, 10.0),
    ];
    let mut verts = Vec::with_capacity(12);
    for &(y, z) in &prof {
        verts.push([0.0, y, z]);
    }
    for &(y, z) in &prof {
        verts.push([20.0, y, z]);
    }
    let mut tris = vec![
        // X=0 cap (normal -X, CW from +X)
        [0usize, 5, 4], [0, 4, 1], [1, 4, 3], [1, 3, 2],
        // X=20 cap (normal +X, CCW from +X)
        [6, 10, 11], [6, 7, 10], [7, 9, 10], [7, 8, 9],
    ];
    for i in 0usize..6 {
        let j = (i + 1) % 6;
        // Side quad (i -> j -> j+6 -> i+6) outward normal.
        tris.push([i, j, j + 6]);
        tris.push([i, j + 6, i + 6]);
    }
    let mut stl = String::from("solid l_bracket\n");
    for [a, b, c] in tris {
        stl.push_str(&format!(
            "facet normal 0 0 1\n outer loop\n  vertex {} {} {}\n  vertex {} {} {}\n  vertex {} {} {}\n endloop\nendfacet\n",
            verts[a][0], verts[a][1], verts[a][2],
            verts[b][0], verts[b][1], verts[b][2],
            verts[c][0], verts[c][1], verts[c][2],
        ));
    }
    stl.push_str("endsolid l_bracket\n");
    let raw = import_stl_reader(&mut std::io::Cursor::new(stl.into_bytes())).unwrap();
    let (repaired, report) = repair_mesh(&raw.mesh, 0.0).unwrap();
    assert!(report.after.is_watertight, "L-bracket must be watertight: {:?}", report.after);
    WorkpieceModel::new(
        repaired,
        StockShape::BoundingBox {
            margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
        },
    )
}

fn wide_trunnion_machine() -> MachineConfig {
    let mut m = openmill_core::kinematics::default_machines::default_trunnion_config();
    m.travel_limits = AxisLimits {
        x: (-400.0, 400.0),
        y: (-400.0, 400.0),
        z: (-400.0, 400.0),
    };
    let KinematicType::TableTable { a_axis, c_axis } = &mut m.axes;
    a_axis.min_angle = -std::f64::consts::PI;
    a_axis.max_angle = std::f64::consts::PI;
    c_axis.min_angle = -std::f64::consts::TAU;
    c_axis.max_angle = std::f64::consts::TAU;
    m
}

fn domed_heightfield(cols: usize, rows: usize, size_mm: f64) -> Heightfield {
    let step = size_mm / (cols - 1) as f64;
    let mut z = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let y = -size_mm * 0.5 + r as f64 * step;
        for c in 0..cols {
            let x = -size_mm * 0.5 + c as f64 * step;
            let d2 = x * x + y * y;
            let h = (6.0 - 0.015 * d2).max(0.0);
            z.push(h);
        }
    }
    Heightfield {
        cols,
        rows,
        origin: [-size_mm * 0.5, -size_mm * 0.5],
        pixel_size_mm: step,
        z,
    }
}

#[test]
fn e9_3_relief_roughing_and_finishing_respect_allowance_and_export_nc() {
    let hf = domed_heightfield(24, 24, 24.0);
    let model = WorkpieceModel::new(
        hf.to_tri_mesh(-2.0).unwrap(),
        StockShape::FixedBox { width: 24.0, depth: 24.0, height: 8.0 },
    );
    let mut machine = wide_trunnion_machine();
    let flat = Tool::flat_end(1, "Flat Ø4", 4.0, 15.0);
    let ball = Tool::ball_end(2, "Ball Ø3", 3.0, 15.0);

    let rough_params = ReliefRoughingParams {
        step_over: 2.0,
        step_down: 2.0,
        stock_to_leave: 0.5,
        safe_z: 15.0,
        sample_step_mm: 1.5,
        ..Default::default()
    };
    let finish_params = ReliefFinishingParams {
        step_over: 2.0,
        stock_to_leave: 0.0,
        safe_z: 15.0,
        sample_step_mm: 1.5,
        ..Default::default()
    };

    let rough = ReliefRoughing { heightfield: hf.clone(), boundary: None }
        .generate(&model, &flat, &machine, &rough_params)
        .unwrap();
    let finish = ReliefFinishing { heightfield: hf, boundary: None, previous_tool: None }
        .generate(&model, &ball, &machine, &finish_params)
        .unwrap();
    assert!(!rough.is_empty() && !finish.is_empty());

    let min_cut_z = |paths: &[Toolpath]| {
        paths
            .iter()
            .flat_map(|p| &p.points)
            .filter(|pt| pt.move_type.is_cutting())
            .map(|pt| pt.position.z)
            .fold(f64::INFINITY, f64::min)
    };
    let max_z = |paths: &[Toolpath]| {
        paths
            .iter()
            .flat_map(|p| &p.points)
            .map(|pt| pt.position.z)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    assert!(min_cut_z(&rough) + 1e-6 >= min_cut_z(&finish), "roughing must leave allowance above finishing");
    assert!(max_z(&rough) <= 15.0 + 1e-6 && max_z(&finish) <= 15.0 + 1e-6);
    assert!(rough[0].machining_passes().is_some());
    assert!(finish[0].machining_passes().is_some());

    for post_name in ["LinuxCNC", "GRBL"] {
        machine.post_processor = post_name.into();
        let post = get_post(post_name);
        for (name, paths, tool) in [
            ("Relief Roughing", &rough, &flat),
            ("Relief Finishing", &finish, &ball),
        ] {
            let op: Operation = serde_json::from_value(serde_json::json!({
                "name": name, "tool_id": tool.id, "strategy": name,
                "params": {}, "spindle_speed": 12000.0, "enabled": true
            })).unwrap();
            let lines = post_operation(post.as_ref(), &op, paths, &[flat.clone(), ball.clone()], &machine, &mut None).unwrap();
            assert!(!lines.is_empty(), "{name} produced empty NC on {post_name}");
        }
    }
}

#[test]
fn e10_3_photo_sketch_and_diamond_drag_generate_and_never_start_spindle_for_drag() {
    let mut pixels = vec![240u8; 24 * 24];
    for y in 6..18 {
        for x in 6..18 {
            pixels[y * 24 + x] = 20;
        }
    }
    let image = RasterImage { width: 24, height: 24, pixels };
    let model = WorkpieceModel::new(
        build_l_bracket_model().mesh,
        StockShape::FixedBox { width: 30.0, depth: 30.0, height: 10.0 },
    );
    let machine = wide_trunnion_machine();
    let mut vbit = Tool::flat_end(1, "V60", 6.0, 12.0);
    vbit.shape = ToolShape::ChamferMill {
        tip_diameter: 0.0,
        diameter: 6.0,
        taper_angle: 60.0,
        flute_length: 8.0,
    };

    let photo = PhotoVCarve
        .generate(
            &model,
            &vbit,
            &machine,
            &PhotoVCarveParams {
                image: Some(image.clone()),
                origin: [-10.0, -10.0],
                width_mm: 20.0,
                height_mm: 20.0,
                line_spacing_mm: 2.0,
                sample_step_mm: 1.5,
                safe_z: 10.0,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!photo.is_empty() && photo[0].machining_passes().is_some());

    let sketch = SketchCarve { image: Some(image) }
        .generate(
            &model,
            &vbit,
            &machine,
            &SketchCarveParams {
                origin: [-10.0, -10.0],
                width_mm: 20.0,
                surface_z: 0.0,
                safe_z: 10.0,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!sketch.is_empty() && sketch[0].machining_passes().is_some());

    let mut drag_tool = Tool::flat_end(2, "Diamond 90°", 0.2, 12.0);
    drag_tool.shape = ToolShape::DiamondDrag {
        included_angle_deg: 90.0,
        tip_radius_mm: 0.1,
        spring_preload_mm: 2.0,
        flute_length: 12.0,
    };
    let drag_rect = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let drag = DiamondDragEngrave { paths: vec![(drag_rect, true)] }
        .generate(&model, &drag_tool, &machine, &DiamondDragParams::default())
        .unwrap();
    assert!(!drag.is_empty() && drag[0].machining_passes().is_some());

    // Even with non-zero spindle_speed, NONE of the 7 post-processors may emit M3 or M4.
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "DragTest", "tool_id": 2, "strategy": "Diamond Drag",
        "params": {}, "spindle_speed": 12000.0, "enabled": true
    })).unwrap();
    for &name in POST_PROCESSOR_NAMES {
        let mut m = machine.clone();
        m.post_processor = name.into();
        let post = get_post(name);
        let lines = post_operation(post.as_ref(), &op, &drag, std::slice::from_ref(&drag_tool), &m, &mut None).unwrap();
        assert!(!lines.is_empty());
        for (line, _) in &lines {
            let trimmed = line.trim();
            assert!(
                !trimmed.contains("M3") && !trimmed.contains("M03") && !trimmed.contains("M4") && !trimmed.contains("M04"),
                "post {name} illegally started spindle for Diamond Drag: {trimmed}"
            );
        }
    }
}

#[test]
fn e13_1_multiaxis_strategy_matrix_across_controllers() {
    let model = build_l_bracket_model();
    let machine = wide_trunnion_machine();
    let ball = Tool::ball_end(1, "Ball Ø4", 4.0, 20.0);
    let flat = Tool::flat_end(2, "Flat Ø4", 4.0, 20.0);

    let matrix: Vec<(&str, &Tool, Vec<Toolpath>)> = vec![
        (
            "3+2 Indexed",
            &ball,
            ThreePlusTwo
                .generate(
                    &model,
                    &ball,
                    &machine,
                    &ThreePlusTwoParams { a_deg: 20.0, c_deg: 30.0, step_down: 5.0, step_over: 0.8, ..Default::default() },
                )
                .unwrap(),
        ),
        (
            "4+1 Indexed",
            &ball,
            FourPlusOne
                .generate(
                    &model,
                    &ball,
                    &machine,
                    &FourPlusOneParams { a_deg: 20.0, c_start_deg: 0.0, c_step_deg: 90.0, ..Default::default() },
                )
                .unwrap(),
        ),
        (
            "Simultaneous 4-Axis",
            &ball,
            Simultaneous4Axis
                .generate(
                    &model,
                    &ball,
                    &machine,
                    &Simultaneous4AxisParams { step_over_axial: 5.0, angular_resolution_deg: 15.0, ..Default::default() },
                )
                .unwrap(),
        ),
        (
            "Surface Normal 5-Axis",
            &ball,
            SurfaceNormal5Axis
                .generate(
                    &model,
                    &ball,
                    &machine,
                    &SurfaceNormal5AxisParams { step_over: 0.9, ..Default::default() },
                )
                .unwrap(),
        ),
        (
            "Swarf 5-Axis",
            &flat,
            Swarf5Axis
                .generate(
                    &model,
                    &flat,
                    &machine,
                    &Swarf5AxisParams { z_top: 19.0, z_bottom: 12.0, num_passes: 2, step_down: 4.0, ..Default::default() },
                )
                .unwrap(),
        ),
        (
            "Geodesic Parallel",
            &ball,
            GeodesicParallel
                .generate(
                    &model,
                    &ball,
                    &machine,
                    &GeodesicParams { step_over: 4.0, ..Default::default() },
                )
                .unwrap(),
        ),
        (
            "5-Axis Pencil Tracing",
            &ball,
            PencilTracing
                .generate(
                    &model,
                    &ball,
                    &machine,
                    &PencilParams { threshold_deg: 30.0, ..Default::default() },
                )
                .unwrap(),
        ),
        (
            "Simultaneous 5-Axis Roughing",
            &flat,
            MultiAxisRoughing
                .generate(
                    &model,
                    &flat,
                    &machine,
                    &MultiAxisRoughingParams { step_down: 5.0, step_over: 0.9, ..Default::default() },
                )
                .unwrap(),
        ),
    ];

    for (name, tool, paths) in matrix {
        assert!(!paths.is_empty(), "strategy {name} generated zero toolpaths");
        assert!(
            paths.iter().any(|p| !p.points.is_empty()),
            "strategy {name} generated only empty toolpaths"
        );
        assert!(
            paths.iter().any(|p| p.machining_passes().is_some()),
            "strategy {name} missing machining_passes"
        );
        let op: Operation = serde_json::from_value(serde_json::json!({
            "name": name, "tool_id": tool.id, "strategy": name,
            "params": {}, "spindle_speed": 10000.0, "enabled": true
        })).unwrap();
        let rotary_paths = openmill_post::requires_rotary(&paths);
        for &post_name in POST_PROCESSOR_NAMES {
            let mut m = machine.clone();
            m.post_processor = post_name.into();
            let post = get_post(post_name);
            let res = post_operation(post.as_ref(), &op, &paths, &[ball.clone(), flat.clone()], &m, &mut None);
            if post_name == "GRBL" && rotary_paths {
                assert!(res.is_err(), "GRBL must reject rotary strategy {name}");
            } else {
                let lines = res.unwrap_or_else(|e| panic!("{name} failed on {post_name}: {e:#}"));
                assert!(!lines.is_empty(), "{name} produced empty NC on {post_name}");
            }
        }
    }
}
