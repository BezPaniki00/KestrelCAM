use nalgebra::{Point3, Vector3};
use openmill_core::geometry2d::{Path2, Region2};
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

#[test]
fn laser_strategy_posts_to_grbl_and_linuxcnc_and_rejects_spindle_only_posts() {
    let model = solid_slab_model(-10.0, 50.0, -10.0, 50.0, 0.0, 10.0);
    let mut machine = kinematics::default_machines::default_trunnion_config();
    machine.travel_limits = AxisLimits {
        x: (-200.0, 200.0),
        y: (-200.0, 200.0),
        z: (-200.0, 200.0),
    };
    let tool = Tool::flat_end(1, "Laser Beam", 0.2, 10.0);
    let tools = vec![tool.clone()];

    let rect = Path2::rectangle(5.0, 5.0, 20.0, 10.0)
        .unwrap()
        .flatten(0.01, Default::default())
        .unwrap();
    let region = Region2::new(vec![rect], 0.01).unwrap();
    let paths = LaserStrategy {
        source: Profile2DSource::Region(region),
    }
    .generate(
        &model,
        &tool,
        &machine,
        &LaserProcessParams {
            mode: LaserMode::FillHatch {
                line_spacing_mm: 2.0,
                angle_deg: 0.0,
            },
            power_percent: 75.0,
            max_s_value: 1000.0,
            overscan_mm: 2.0,
            focus_z: 10.0,
            ..Default::default()
        },
    )
    .unwrap();

    let issues = verify_job(&paths, &machine, &tools, Some(&model));
    assert!(!has_errors(&issues), "verify_job errors: {issues:?}");

    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Laser Hatch",
        "tool_id": 1,
        "strategy": "Laser Cut / Engrave",
        "params": {},
        "spindle_speed": 0.0,
        "enabled": true
    }))
    .unwrap();

    for &name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        let res = post_operation(post.as_ref(), &op, &paths, &tools, &machine, &mut None);
        if matches!(name, "GRBL" | "FluidNC" | "LinuxCNC") {
            let lines = res.expect(name);
            let gcode: String = lines.into_iter().map(|(l, _)| l).collect();
            assert!(gcode.contains("M4 S0"), "{name} missing M4 S0");
            assert!(gcode.contains("S750"), "{name} missing S750 cutting power");
            assert!(gcode.contains("G0 ") && gcode.contains("S0\n"), "{name} missing rapid S0");
            assert!(gcode.contains("M5"), "{name} missing M5 shutoff");
        } else {
            assert!(res.is_err(), "{name} should explicitly reject laser toolpaths");
        }
    }
}

#[test]
fn rotary_wrap_and_normal_projection_post_to_five_axis_controllers_only() {
    let model = solid_slab_model(-60.0, 60.0, -60.0, 60.0, -40.0, 40.0);
    let mut machine = kinematics::default_machines::default_trunnion_config();
    machine.travel_limits = AxisLimits {
        x: (-300.0, 300.0),
        y: (-300.0, 300.0),
        z: (-300.0, 300.0),
    };
    let tool = Tool::ball_end(2, "4mm Ball", 4.0, 20.0);
    let tools = vec![tool.clone()];

    // 1. Cylindrical wrap keeping tilt within default trunnion A-axis range [-30, +30]
    let mut planar = Toolpath::new(2, OperationType::Contour, "arc_wrap");
    planar.points.push(ToolpathPoint::rapid(Point3::new(0.0, -5.0, 5.0)));
    planar.points.push(ToolpathPoint {
        position: Point3::new(0.0, -5.0, -2.0),
        orientation: Vector3::z_axis(),
        feed_rate: 500.0,
        move_type: MoveType::LeadIn,
    });
    planar.points.push(ToolpathPoint {
        position: Point3::new(0.0, 5.0, -2.0),
        orientation: Vector3::z_axis(),
        feed_rate: 500.0,
        move_type: MoveType::Linear,
    });

    let wrapped = wrap_toolpath_cylinder(
        &planar,
        &RotaryWrapParams {
            axis: WrapAxis::AroundX,
            cylinder_radius_mm: 30.0,
            reference_z: 0.0,
            safe_radial_clearance_mm: 5.0,
            max_arc_step_mm: 1.0,
            reject_seam_overlap: true,
        },
    )
    .unwrap();

    // 2. Normal projection onto top slab surface
    let mut flat_top = Toolpath::new(2, OperationType::Contour, "norm_proj");
    flat_top.points.push(ToolpathPoint::rapid(Point3::new(-10.0, 0.0, 5.0)));
    flat_top.points.push(ToolpathPoint {
        position: Point3::new(-10.0, 0.0, -1.0),
        orientation: Vector3::z_axis(),
        feed_rate: 500.0,
        move_type: MoveType::LeadIn,
    });
    flat_top.points.push(ToolpathPoint {
        position: Point3::new(10.0, 0.0, -1.0),
        orientation: Vector3::z_axis(),
        feed_rate: 500.0,
        move_type: MoveType::Linear,
    });
    let normal_tp = project_toolpath_normal(&flat_top, &model, &NormalProjectionParams::default()).unwrap();

    for tp in [wrapped, normal_tp] {
        let issues = verify_job(std::slice::from_ref(&tp), &machine, &tools, Some(&model));
        assert!(!has_errors(&issues), "{issues:?}");
        let op: Operation = serde_json::from_value(serde_json::json!({
            "name": "5ax Wrap",
            "tool_id": 2,
            "strategy": "Surface Normal 5-Axis",
            "params": {},
            "spindle_speed": 10000.0,
            "enabled": true
        }))
        .unwrap();

        let linuxcnc = get_post("LinuxCNC");
        let lines = post_operation(
            linuxcnc.as_ref(),
            &op,
            std::slice::from_ref(&tp),
            &tools,
            &machine,
            &mut None,
        )
        .unwrap();
        assert!(!lines.is_empty());

        let grbl = get_post("GRBL");
        if tp.name.contains("wrapped") {
            assert!(
                post_operation(grbl.as_ref(), &op, &[tp], &tools, &machine, &mut None).is_err(),
                "3-axis GRBL must reject wrapped 5-axis motion"
            );
        }
    }
}

#[test]
fn tiled_toolpath_verifies_and_posts_to_grbl_and_linuxcnc() {
    let model = solid_slab_model(-10.0, 260.0, -10.0, 40.0, 0.0, 15.0);
    let mut machine = kinematics::default_machines::default_trunnion_config();
    machine.travel_limits = AxisLimits {
        x: (-300.0, 300.0),
        y: (-300.0, 300.0),
        z: (-300.0, 300.0),
    };
    let tool = Tool::flat_end(1, "6mm", 6.0, 20.0);
    let tools = vec![tool.clone()];

    let mut tp = Toolpath::new(1, OperationType::Contour, "long_job");
    tp.points.push(ToolpathPoint::rapid(Point3::new(0.0, 10.0, 18.0)));
    tp.points.push(ToolpathPoint {
        position: Point3::new(0.0, 10.0, 10.0),
        orientation: Vector3::z_axis(),
        feed_rate: 700.0,
        move_type: MoveType::LeadIn,
    });
    tp.points.push(ToolpathPoint {
        position: Point3::new(220.0, 10.0, 10.0),
        orientation: Vector3::z_axis(),
        feed_rate: 700.0,
        move_type: MoveType::Linear,
    });
    tp.points.push(ToolpathPoint::retract(Point3::new(220.0, 10.0, 18.0)));

    let tiles = tile_toolpath(
        &tp,
        &TilingParams {
            axis: TileAxis::AlongX,
            tile_size_mm: 100.0,
            overlap_mm: 2.0,
            origin_mm: 0.0,
            safe_z: 18.0,
            reset_tile_origin: true,
        },
    )
    .unwrap();
    assert_eq!(tiles.len(), 3);

    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Tiled",
        "tool_id": 1,
        "strategy": "2D Profile",
        "params": {},
        "spindle_speed": 10000.0,
        "enabled": true
    }))
    .unwrap();

    for tile in tiles {
        let issues = verify_job(std::slice::from_ref(&tile.toolpath), &machine, &tools, Some(&model));
        assert!(!has_errors(&issues), "tile {} error: {issues:?}", tile.tile_index);
        for post_name in ["GRBL", "LinuxCNC"] {
            let post = get_post(post_name);
            let gcode = post_operation(
                post.as_ref(),
                &op,
                std::slice::from_ref(&tile.toolpath),
                &tools,
                &machine,
                &mut None,
            )
            .unwrap();
            assert!(!gcode.is_empty());
        }
    }
}
