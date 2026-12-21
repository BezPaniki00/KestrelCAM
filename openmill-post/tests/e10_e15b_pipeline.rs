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
fn command_script_e15b_and_e10_prism_moulding_photo_post_to_all_six_controllers() {
    let model = solid_slab_model(-20.0, 120.0, -20.0, 120.0, 0.0, 20.0);
    let mut job = Job::default();
    job.machine.travel_limits = AxisLimits {
        x: (-300.0, 300.0),
        y: (-300.0, 300.0),
        z: (-300.0, 300.0),
    };
    let mut vbit = Tool::flat_end(3, "90deg V", 12.0, 20.0);
    vbit.shape = ToolShape::ChamferMill {
        diameter: 12.0,
        tip_diameter: 0.0,
        taper_angle: 90.0,
        flute_length: 20.0,
    };
    let ball = Tool::ball_end(4, "6mm Ball", 6.0, 20.0);
    job.tools.extend([vbit.clone(), ball.clone()]);

    let script = r#"[
        {"cmd":"add_rectangle","name":"plaque","x":15,"y":15,"width":20,"height":15},
        {"cmd":"add_circle","name":"medallion","cx":70,"cy":40,"radius":12},
        {"cmd":"add_operation","name":"Prism Plaque","strategy":"Prism Carving","tool_id":3,"spindle_speed":12000,"params":{"vector_ids":["plaque"],"start_z":20.0,"prism_depth_mm":2.0,"step_down_mm":1.0}},
        {"cmd":"add_operation","name":"Mould Frame","strategy":"Moulding","tool_id":4,"spindle_speed":14000,"params":{"vector_ids":["medallion"],"step_over_mm":1.5,"sample_step_mm":2.0}}
    ]"#;
    let cmds = parse_command_script_json(script).unwrap();
    let report = run_command_script(&mut job, &cmds).unwrap();
    assert_eq!(report.steps.len(), 4);
    assert_eq!(job.operations.len(), 2);

    let plaque_id = job.vectors.entities[0].id.clone();
    let prism_params: PrismCarvingParams = decode_params(&job.operations[0].params).unwrap();
    let prism_paths = PrismCarving {
        region: job.vectors.region(&[plaque_id]).unwrap(),
    }
    .generate(&model, &vbit, &job.machine, &prism_params)
    .unwrap();
    verify_and_post_all(&prism_paths, &job.machine, &job.tools, &model, "Prism Carving");

    let medal_id = job.vectors.entities[1].id.clone();
    let mould_params: MouldingParams = decode_params(&job.operations[1].params).unwrap();
    let mould_paths = Moulding {
        rails: job.vectors.profile_paths(&[medal_id]).unwrap(),
    }
    .generate(&model, &ball, &job.machine, &mould_params)
    .unwrap();
    verify_and_post_all(&mould_paths, &job.machine, &job.tools, &model, "Moulding");

    let img = RasterImage {
        width: 4,
        height: 4,
        pixels: (0..16).map(|i| (i * 17) as u8).collect(),
    };
    let photo_paths = PhotoVCarve
        .generate(
            &model,
            &vbit,
            &job.machine,
            &PhotoVCarveParams {
                image: Some(img),
                origin: [10.0, 10.0],
                width_mm: 30.0,
                height_mm: 20.0,
                line_spacing_mm: 3.0,
                sample_step_mm: 2.0,
                min_depth_mm: 0.2,
                max_depth_mm: 2.5,
                start_z: 20.0,
                ..Default::default()
            },
        )
        .unwrap();
    verify_and_post_all(&photo_paths, &job.machine, &job.tools, &model, "Photo V-Carve");
}
