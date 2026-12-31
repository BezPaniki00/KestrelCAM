use openmill_core::geometry2d::{create_text_entity, Path2, TextOptions, TextStyle};
use openmill_core::*;
use openmill_post::{get_post, post_operation, POST_PROCESSOR_NAMES};

fn solid_slab_model(
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    bottom_z: f64,
    top_z: f64,
) -> WorkpieceModel {
    let corners = [
        [min_x, min_y, bottom_z],
        [max_x, min_y, bottom_z],
        [max_x, max_y, bottom_z],
        [min_x, max_y, bottom_z],
        [min_x, min_y, top_z],
        [max_x, min_y, top_z],
        [max_x, max_y, top_z],
        [min_x, max_y, top_z],
    ];
    let tris = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let mut stl = String::from("solid slab\n");
    for [a, b, c] in tris {
        stl.push_str(&format!(
            "facet normal 0 0 1\n outer loop\n  vertex {} {} {}\n  vertex {} {} {}\n  vertex {} {} {}\n endloop\nendfacet\n",
            corners[a][0], corners[a][1], corners[a][2],
            corners[b][0], corners[b][1], corners[b][2],
            corners[c][0], corners[c][1], corners[c][2],
        ));
    }
    stl.push_str("endsolid slab\n");
    import_stl_reader(&mut std::io::Cursor::new(stl.into_bytes())).unwrap()
}

fn verify_and_post_all(
    paths: &[Toolpath],
    machine: &MachineConfig,
    tools: &[Tool],
    model: &WorkpieceModel,
    strategy_name: &str,
) {
    let issues = verify_job(paths, machine, tools, Some(model));
    assert!(
        !has_errors(&issues),
        "verify_job failed: {:?}",
        issues
            .iter()
            .filter(|i| i.level == IssueLevel::Error)
            .collect::<Vec<_>>()
    );
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": strategy_name,
        "tool_id": paths[0].tool_id,
        "strategy": strategy_name,
        "params": {},
        "spindle_speed": 10000.0,
        "enabled": true
    }))
    .unwrap();
    for &name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        for units in [Units::Metric, Units::Imperial] {
            let mut m = machine.clone();
            m.post_config.units = units;
            m.post_processor = name.to_string();
            let lines = post_operation(post.as_ref(), &op, paths, tools, &m, &mut None).unwrap();
            assert!(!lines.is_empty(), "empty gcode from {name} ({units:?})");
        }
    }
}

#[test]
fn outlined_text_vcarve_inlay_and_fluting_post_to_all_six_controllers() {
    let model = solid_slab_model(-25.0, 75.0, -25.0, 55.0, 0.0, 15.0);
    let mut machine = kinematics::default_machines::default_trunnion_config();
    machine.travel_limits = AxisLimits {
        x: (-200.0, 200.0),
        y: (-200.0, 200.0),
        z: (-200.0, 200.0),
    };

    let mut vbit = Tool::flat_end(3, "60deg V", 12.0, 20.0);
    vbit.shape = ToolShape::ChamferMill {
        diameter: 12.0,
        tip_diameter: 0.0,
        taper_angle: 60.0,
        flute_length: 20.0,
    };
    let ball = Tool::ball_end(4, "4mm Ball", 4.0, 15.0);
    let tools = vec![vbit.clone(), ball.clone()];

    let mut vectors = geometry2d::VectorDocument::default();
    let text_ent = create_text_entity(
        &TextOptions {
            text: "OM".into(),
            origin: [5.0, 5.0],
            height_mm: 18.0,
            style: TextStyle::Outlined {
                stroke_width_mm: 2.5,
            },
            ..Default::default()
        },
        "default",
        0.02,
    )
    .unwrap();
    let text_id = text_ent.id.clone();
    vectors.entities.push(text_ent);

    let region = vectors.region(&[text_id.clone()]).unwrap();
    let inlay = VCarveInlay { region };

    let female_paths = inlay
        .generate(
            &model,
            &vbit,
            &machine,
            &VCarveInlayParams {
                vector_ids: vec![text_id.clone()],
                part: InlayPart::FemaleSocket,
                start_z: 15.0,
                inlay_depth_mm: 2.5,
                glue_gap_mm: 0.8,
                step_down: 2.0,
                ..Default::default()
            },
        )
        .unwrap();
    verify_and_post_all(&female_paths, &machine, &tools, &model, "V-Carve Inlay");

    let male_paths = inlay
        .generate(
            &model,
            &vbit,
            &machine,
            &VCarveInlayParams {
                vector_ids: vec![text_id],
                part: InlayPart::MalePlug,
                start_z: 15.0,
                inlay_depth_mm: 2.5,
                surface_gap_mm: 1.2,
                plug_margin_mm: 5.0,
                step_down: 2.0,
                ..Default::default()
            },
        )
        .unwrap();
    verify_and_post_all(&male_paths, &machine, &tools, &model, "V-Carve Inlay");

    let flute_id = vectors.add(
        "flute",
        vec![Path2::polyline(vec![[0.0, -10.0], [40.0, -10.0]], false).unwrap()],
    );
    let flute_paths = Fluting {
        paths: vectors.profile_paths(&[flute_id]).unwrap(),
    }
    .generate(
        &model,
        &ball,
        &machine,
        &FlutingParams {
            start_z: 15.0,
            flute_depth_mm: 3.0,
            step_down_mm: 1.5,
            ramp_length_mm: 8.0,
            ..Default::default()
        },
    )
    .unwrap();
    verify_and_post_all(&flute_paths, &machine, &[ball], &model, "Fluting");
}

#[test]
fn relief_roughing_and_finishing_pipeline_verifies_and_posts_to_all_six_controllers() {
    let mut vectors = geometry2d::VectorDocument::default();
    let dome_id = vectors.add("dome", vec![Path2::rectangle(4.0, 4.0, 16.0, 16.0).unwrap()]);
    let relief = ReliefDocument {
        width_mm: 24.0,
        height_mm: 24.0,
        origin: [0.0, 0.0],
        pixel_size_mm: 0.5,
        components: vec![ReliefComponent {
            id: "d".into(),
            name: "Dome".into(),
            enabled: true,
            combine: CombineMode::Add,
            source: ReliefSource::VectorShape {
                vector_ids: vec![dome_id],
                profile: ReliefProfile::Dome { angle_deg: 75.0 },
                height_mm: 6.0,
                base_height_mm: 2.0,
                smooth_radius_mm: 0.0,
            },
            tilt_fade: TiltFade::default(),
            z_scale: 1.0,
        }],
    };
    let hf = relief.bake(&vectors, &AssetStore::default()).unwrap();
    let model = WorkpieceModel::with_uniform_stock(hf.to_tri_mesh(-2.0).unwrap(), 2.0);
    let mut machine = kinematics::default_machines::default_trunnion_config();
    machine.travel_limits = AxisLimits {
        x: (-200.0, 200.0),
        y: (-200.0, 200.0),
        z: (-200.0, 200.0),
    };

    let flat = Tool::flat_end(1, "4mm Flat", 4.0, 15.0);
    let tbn = Tool::tapered_ball_nose(2, "R1 TBN", 1.0, 5.0, 20.0);
    let tools = vec![flat.clone(), tbn.clone()];

    let rough_paths = ReliefRoughing {
        heightfield: hf.clone(),
        boundary: None,
    }
    .generate(
        &model,
        &flat,
        &machine,
        &ReliefRoughingParams {
            step_over: 2.5,
            step_down: 2.0,
            stock_to_leave: 0.4,
            sample_step_mm: 1.0,
            ..Default::default()
        },
    )
    .unwrap();
    let finish_paths = ReliefFinishing {
        heightfield: hf,
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &tbn,
        &machine,
        &ReliefFinishingParams {
            step_over: 1.5,
            cross_hatch: false,
            sample_step_mm: 0.8,
            ..Default::default()
        },
    )
    .unwrap();

    verify_and_post_all(&rough_paths, &machine, &tools, &model, "Relief Roughing");
    verify_and_post_all(&finish_paths, &machine, &tools, &model, "Relief Finishing");
}
