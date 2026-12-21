use nalgebra::Point3;
use openmill_core::*;
use openmill_post::{get_post, POST_PROCESSOR_NAMES};

#[test]
fn flat_bottom_pipeline_keeps_islands_and_posts_two_real_tool_phases() {
    let mut model = import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
        "../../openmill-core/tests/fixtures/box_mm.stl"
    )))
    .unwrap();
    model.stock = StockShape::BoundingBox {
        margin: nalgebra::Vector3::zeros(),
    };
    let mut vbit = Tool::flat_end(3, "V90", 6., 10.);
    vbit.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 6.,
        taper_angle: 90.,
        flute_length: 10.,
    };
    let clearing = Tool::flat_end(8, "Clear 1.5", 1.5, 10.);
    let mut job = Job::default();
    job.tools = vec![vbit, clearing];
    job.machine.travel_limits.z = (-200., 200.);
    let id = job.vectors.add(
        "island",
        vec![
            geometry2d::Path2::rectangle(1., 1., 8., 18.).unwrap(),
            geometry2d::Path2::rectangle(4., 8., 2., 4.).unwrap(),
        ],
    );
    let params = OutlineVCarveParams {
        vector_ids: vec![id],
        reference_z: 5.,
        step_down: 0.3,
        feed_rate: 210.,
        plunge_rate: 70.,
        flat_bottom: Some(FlatBottomParams {
            depth_mm: 0.5,
            floor_tolerance_mm: 0.02,
            clearing: Some(FlatClearingParams {
                tool_id: 8,
                feed_rate: 600.,
                plunge_rate: 150.,
                spindle_speed: 8000.,
                ..Default::default()
            }),
        }),
        ..Default::default()
    };
    let strategy = OutlineVCarve {
        region: job.vectors.region(&params.vector_ids).unwrap(),
    };
    assert!(strategy
        .generate(&model, &job.tools[0], &job.machine, &params)
        .is_err());
    let paths = strategy
        .generate_with_clearing_tool(
            &model,
            &job.tools[0],
            Some(&job.tools[1]),
            &job.machine,
            &params,
        )
        .unwrap();
    let split = paths.iter().position(|p| p.tool_id == 3).unwrap();
    assert!(split > 0 && paths[split..].iter().all(|p| p.tool_id == 3));
    let issues = verify_job(&paths, &job.machine, &job.tools, Some(&model));
    assert!(
        !has_errors(&issues),
        "{:?}",
        issues.iter().take(5).collect::<Vec<_>>()
    );
    for path in &paths {
        assert_eq!(path.points[0].position.xy(), path.points[1].position.xy());
        assert_eq!(path.points.last().unwrap().move_type, MoveType::Retract);
        for pair in path
            .points
            .windows(2)
            .filter(|p| matches!(p[1].move_type, MoveType::Linear | MoveType::LeadIn))
        {
            assert!(pair[1].position.z >= 4.5 - 1e-9);
            for i in 0..=10 {
                let p = pair[0].position + (pair[1].position - pair[0].position) * (i as f64 / 10.);
                if p.z <= 5. {
                    assert!(!(p.x > 4. && p.x < 6. && p.y > 8. && p.y < 12.));
                }
            }
        }
    }
    let op:Operation=serde_json::from_value(serde_json::json!({"name":"Flat floor","tool_id":3,"strategy":"Outline V-Carve","params":params,"spindle_speed":12000.,"enabled":true})).unwrap();
    for units in [Units::Metric, Units::Imperial] {
        job.machine.post_config.units = units;
        let scale = if units == Units::Metric { 1. } else { 25.4 };
        for name in POST_PROCESSOR_NAMES {
            let post = get_post(name);
            let output = openmill_post::post_operation(
                post.as_ref(),
                &op,
                &paths,
                &job.tools,
                &job.machine,
                &mut None,
            )
            .unwrap();
            let text = output.iter().map(|p| p.0.as_str()).collect::<String>();
            assert!(
                text.find("T8").unwrap() < text.find("T3").unwrap(),
                "{name}"
            );
            assert!(text.contains("S8000") && text.contains("S12000"));
            for (line, source) in output {
                if let Some(source) = source {
                    let expected = &paths[source.path_index].points[source.point_index];
                    for (axis, prefix) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                        let word = line
                            .split_whitespace()
                            .find(|w| w.starts_with(prefix))
                            .unwrap();
                        let actual = word[1..].parse::<f64>().unwrap() * scale;
                        assert!(
                            (actual - expected.position[axis]).abs() <= 0.002,
                            "{name} {units:?}: {line}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn projected_engraving_verifies_and_posts_to_all_six_controllers() {
    // Original STEP fixture is a 10x20x5 cuboid. Use its binary STL snapshot
    // here so the default post suite does not require a Python runtime.
    let data = include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl");
    let model = import_stl_reader(&mut std::io::Cursor::new(data)).unwrap();
    let mut tool = Tool::flat_end(7, "90 degree V", 6., 10.);
    tool.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 6.,
        taper_angle: 90.,
        flute_length: 10.,
    };
    let mut machine = openmill_core::kinematics::default_machines::default_trunnion_config();
    machine.travel_limits.z = (-200., 200.);
    let params = ProjectedVCarveParams {
        image: Some(RasterImage {
            width: 4,
            height: 3,
            pixels: vec![0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0],
        }),
        width_mm: 4.,
        origin_x: 2.,
        origin_y: 2.,
        max_depth: 0.4,
        ..Default::default()
    };
    let paths = ProjectedVCarve
        .generate(&model, &tool, &machine, &params)
        .unwrap();
    assert!(!has_errors(&verify_job(
        &paths,
        &machine,
        &[tool],
        Some(&model)
    )));
    for name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        let lines: Vec<String> = paths
            .iter()
            .flat_map(|path| post.process_toolpath(path, &machine).unwrap())
            .map(|line| line.0)
            .collect();
        let gcode = lines.concat();
        assert!(gcode.contains("G0") && gcode.contains("G1"), "{name}");
        assert!(!gcode.contains("NaN") && !gcode.contains("inf"), "{name}");
    }
    assert_eq!(paths[0].points[0].position, Point3::new(2.5, 4.5, 15.));
}

#[test]
fn outline_engraving_posted_coordinates_match_actual_motion_in_mm_and_inches() {
    let model = import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
        "../../openmill-core/tests/fixtures/box_mm.stl"
    )))
    .unwrap();
    let mut tool = Tool::flat_end(7, "V90", 6., 10.);
    tool.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 6.,
        taper_angle: 90.,
        flute_length: 10.,
    };
    let region = geometry2d::Region2::new(
        vec![vec![
            [1.12345, 1.34567],
            [8.54321, 1.34567],
            [8.54321, 3.12345],
            [1.12345, 3.12345],
        ]],
        0.005,
    )
    .unwrap();
    let strategy = OutlineVCarve { region };
    let mut machine = kinematics::default_machines::default_trunnion_config();
    let paths = strategy
        .generate(
            &model,
            &tool,
            &machine,
            &OutlineVCarveParams {
                reference_z: 5.,
                tolerance: 0.005,
                ..Default::default()
            },
        )
        .unwrap();
    for units in [Units::Metric, Units::Imperial] {
        machine.post_config.units = units;
        let scale = if units == Units::Imperial { 25.4 } else { 1. };
        for name in POST_PROCESSOR_NAMES {
            let post = get_post(name);
            for path in &paths {
                for (line, index) in post.process_toolpath(path, &machine).unwrap() {
                    let Some(index) = index else { continue };
                    let expected = &path.points[index];
                    let mut xyz = [None; 3];
                    for word in line.split_whitespace() {
                        let axis = match word.as_bytes().first() {
                            Some(b'X') => 0,
                            Some(b'Y') => 1,
                            Some(b'Z') => 2,
                            _ => continue,
                        };
                        xyz[axis] = word[1..].parse::<f64>().ok();
                    }
                    for axis in 0..3 {
                        let emitted = xyz[axis].unwrap() * scale;
                        assert!(
                            (emitted - expected.position[axis]).abs() <= 0.002,
                            "{name} {units:?}: {line}; expected {}",
                            expected.position[axis]
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn surface_projected_compensated_outline_verifies_and_posts_to_all_six_controllers() {
    let stl = "\
solid sloped
facet normal 0 0 1
  outer loop
    vertex 0 0 10
    vertex 20 0 14
    vertex 20 20 14
  endloop
endfacet
facet normal 0 0 1
  outer loop
    vertex 0 0 10
    vertex 20 20 14
    vertex 0 20 10
  endloop
endfacet
facet normal 0 0 -1
  outer loop
    vertex 0 0 0
    vertex 20 20 0
    vertex 20 0 0
  endloop
endfacet
facet normal 0 0 -1
  outer loop
    vertex 0 0 0
    vertex 0 20 0
    vertex 20 20 0
  endloop
endfacet
endsolid sloped
";
    let mut sloped = import_stl_reader(&mut std::io::Cursor::new(stl.as_bytes())).unwrap();
    sloped.stock = StockShape::BoundingBox {
        margin: nalgebra::Vector3::new(1.0, 1.0, 1.0),
    };
    let mut tool = Tool::flat_end(7, "V90", 8., 10.);
    tool.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 8.,
        taper_angle: 90.,
        flute_length: 10.,
    };
    let region = geometry2d::Region2::new(
        vec![vec![[6.0, 6.0], [14.0, 6.0], [14.0, 8.0], [6.0, 8.0]]],
        0.02,
    )
    .unwrap();
    let params = OutlineVCarveParams {
        reference_z: 14.0,
        max_depth: 2.0,
        step_down: 2.0,
        sample_step_mm: 2.0,
        tolerance: 0.05,
        surface_projection: Some(OutlineSurfaceProjection {
            enabled: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut machine = kinematics::default_machines::default_trunnion_config();
    machine.travel_limits.z = (-200., 200.);
    let paths = OutlineVCarve { region }
        .generate(&sloped, &tool, &machine, &params)
        .unwrap();
    assert!(!paths.is_empty());
    assert!(!has_errors(&verify_job(
        &paths,
        &machine,
        &[tool],
        Some(&sloped)
    )));
    for units in [Units::Metric, Units::Imperial] {
        machine.post_config.units = units;
        let scale = if units == Units::Imperial { 25.4 } else { 1. };
        for name in POST_PROCESSOR_NAMES {
            let post = get_post(name);
            for path in &paths {
                for (line, index) in post.process_toolpath(path, &machine).unwrap() {
                    let Some(index) = index else { continue };
                    let expected = &path.points[index];
                    for (axis, prefix) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                        if let Some(word) =
                            line.split_whitespace().find(|w| w.starts_with(prefix))
                        {
                            let emitted = word[1..].parse::<f64>().unwrap() * scale;
                            assert!(
                                (emitted - expected.position[axis]).abs() <= 0.002,
                                "{name} {units:?}: {line}; expected {}",
                                expected.position[axis]
                            );
                        }
                    }
                }
            }
        }
    }
}
