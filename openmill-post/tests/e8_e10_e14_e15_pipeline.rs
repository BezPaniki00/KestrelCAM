use nalgebra::Point3;
use openmill_core::import::stl::import_stl_reader;
use openmill_core::kinematics::default_machines::default_trunnion_config;
use openmill_core::production::{nest_entities_on_sheets, NestingSettings};
use openmill_core::{
    cabinet_order_to_vector_entities, import_cabinet_csv, map_toolpath_uv, plan_drill_bank,
    CabinetBore, Coolant, DiamondDragEngrave, DiamondDragParams, DrillBankConfig, Job, MoveType,
    Operation, OperationType, RasterImage, SketchCarve, SketchCarveParams, Tool, Toolpath,
    ToolpathPoint, ToolpathStrategy, UvMapParams, UvSurfacePatch, WorkpieceModel,
};
use openmill_post::{get_post, post_operation, GrblStreamer, LoopbackTransport, StreamState};

fn ascii_box_model(sx: f64, sy: f64, sz: f64) -> WorkpieceModel {
    let stl = format!(
        "solid box
facet normal 0 0 1
  outer loop
    vertex 0 0 {sz}
    vertex {sx} 0 {sz}
    vertex {sx} {sy} {sz}
  endloop
endfacet
facet normal 0 0 1
  outer loop
    vertex 0 0 {sz}
    vertex {sx} {sy} {sz}
    vertex 0 {sy} {sz}
  endloop
endfacet
endsolid box\n"
    );
    let mut cur = std::io::Cursor::new(stl.as_bytes());
    import_stl_reader(&mut cur).expect("box stl")
}

fn emit_gcode(
    post_name: &str,
    op_name: &str,
    strategy: &str,
    spindle_speed: f64,
    feed_rate: f64,
    tool: &Tool,
    machine: &openmill_core::MachineConfig,
    toolpath: &Toolpath,
) -> String {
    let post = get_post(post_name);
    let op = Operation {
        id: "op_1".into(),
        name: op_name.into(),
        tool_id: tool.id,
        strategy: strategy.into(),
        enabled: true,
        params: serde_json::json!({}),
        spindle_speed,
        feed_rate,
        plunge_rate: 300.0,
        coolant: Coolant::None,
        stock_to_leave: 0.0,
        leads: Default::default(),
        gcode_command: String::new(),
    };
    let mut active_tool = None;
    let lines = post_operation(
        post.as_ref(),
        &op,
        std::slice::from_ref(toolpath),
        std::slice::from_ref(tool),
        machine,
        &mut active_tool,
    )
    .expect("post_operation");
    let mut gcode = post.header(&machine.post_config);
    for (line, _) in lines {
        gcode.push_str(&line);
    }
    gcode.push_str(&post.footer());
    gcode
}

#[test]
fn diamond_drag_and_sketch_carve_post_to_grbl_and_stream_over_loopback() {
    let model = ascii_box_model(120.0, 120.0, 12.0);
    let mut machine = Job::default().machine;
    machine.post_processor = "GRBL".into();

    let drag_tool = Tool::diamond_drag(5, "Diamond 120", 120.0, 0.1, 1.0);
    let drag_tps = DiamondDragEngrave {
        paths: vec![(vec![[10.0, 10.0], [50.0, 10.0], [50.0, 40.0]], false)],
    }
    .generate(
        &model,
        &drag_tool,
        &machine,
        &DiamondDragParams {
            surface_z: 12.0,
            spring_compression_mm: 0.6,
            safe_z: 16.0,
            ..Default::default()
        },
    )
    .expect("diamond drag toolpath");

    let mut pixels = vec![245u8; 24 * 24];
    for y in 6..18 {
        for x in 6..18 {
            pixels[y * 24 + x] = 15;
        }
    }
    let sketch_tool = Tool::tapered_ball_nose(6, "VCarve 5deg", 0.25, 5.0, 20.0);
    let sketch_tps = SketchCarve {
        image: Some(RasterImage {
            width: 24,
            height: 24,
            pixels,
        }),
    }
    .generate(
        &model,
        &sketch_tool,
        &machine,
        &SketchCarveParams {
            width_mm: 60.0,
            surface_z: 12.0,
            safe_z: 16.0,
            ..Default::default()
        },
    )
    .expect("sketch carve toolpath");

    // Deliberately pass 10000 RPM on Operation to verify ToolpathProcess overrides to S0!
    let drag_gcode = emit_gcode(
        "GRBL",
        "Diamond Drag Scribing",
        "Diamond Drag",
        10000.0,
        1200.0,
        &drag_tool,
        &machine,
        &drag_tps[0],
    );
    assert!(
        !drag_gcode.lines().any(|l| {
            let t = l.trim();
            t == "M3" || t.starts_with("M3 ") || t == "M4" || t.starts_with("M4 ")
        }),
        "DiamondDrag with S0 must NOT start spindle (M3/M4):\n{drag_gcode}"
    );

    let sketch_gcode = emit_gcode(
        "GRBL",
        "Sketch Carve Pass",
        "Sketch Carve",
        18000.0,
        1000.0,
        &sketch_tool,
        &machine,
        &sketch_tps[0],
    );

    let mut streamer = GrblStreamer::new(LoopbackTransport::new(), machine.post_config.units);
    let r1 = streamer.stream_program(&drag_gcode).expect("stream drag");
    let r2 = streamer
        .stream_program(&sketch_gcode)
        .expect("stream sketch");
    assert_eq!(r1.state, StreamState::Completed);
    assert_eq!(r2.state, StreamState::Completed);
    assert_eq!(r1.lines_acked, r1.lines_total);
    assert_eq!(r2.lines_acked, r2.lines_total);
}

#[test]
fn freeform_uv_mapped_toolpath_posts_5axis_linuxcnc_with_rotary_axes() {
    let patch = UvSurfacePatch::from_parametric_grid(12, 12, [0.0, 1.0], [0.0, 1.0], |u, v| {
        Point3::new(
            u * 100.0,
            v * 100.0,
            10.0 + 14.0 * (u - 0.5).powi(2) - 10.0 * (v - 0.5).powi(2),
        )
    })
    .unwrap();

    let mut tp = Toolpath::new(1, OperationType::Contour, "Freeform UV Engraving");
    tp.points
        .push(ToolpathPoint::rapid(Point3::new(10.0, 20.0, 4.0)));
    for i in 0..=8 {
        let t = i as f64 / 8.0;
        tp.points.push(ToolpathPoint {
            position: Point3::new(10.0 + t * 70.0, 20.0 + t * 50.0, -0.5),
            orientation: nalgebra::Vector3::z_axis(),
            feed_rate: 800.0,
            move_type: if i == 0 {
                MoveType::LeadIn
            } else {
                MoveType::Linear
            },
        });
    }
    tp.points
        .push(ToolpathPoint::retract(Point3::new(80.0, 70.0, 4.0)));

    let (mapped, report) = map_toolpath_uv(&tp, &patch, &UvMapParams::default()).unwrap();
    assert!(!report.exceeds_threshold);

    let machine = default_trunnion_config();
    let tool = Tool::ball_end(1, "4mm Ball", 4.0, 16.0);
    let gcode = emit_gcode(
        "LinuxCNC",
        "UV Saddle",
        "Surface Normal 5-Axis",
        14000.0,
        800.0,
        &tool,
        &machine,
        &mapped,
    );
    assert!(gcode.contains("A") || gcode.contains("B") || gcode.contains("C"));
}

#[test]
fn cabinet_csv_nesting_and_system32_drill_bank_post_to_gcode() {
    let csv = "\
name,width_mm,height_mm,thickness_mm,quantity,grain_along_x
Side Panel,580,720,18,2,true
Shelf,764,540,18,1,true";
    let mut order = import_cabinet_csv(csv, "Wardrobe").unwrap();
    order.panels[0].bores = vec![
        CabinetBore { x_mm: 37.0, y_mm: 96.0, diameter_mm: 5.0, depth_mm: 12.0 },
        CabinetBore { x_mm: 37.0, y_mm: 128.0, diameter_mm: 5.0, depth_mm: 12.0 },
        CabinetBore { x_mm: 37.0, y_mm: 160.0, diameter_mm: 5.0, depth_mm: 12.0 },
    ];

    let entities = cabinet_order_to_vector_entities(&order, "cutlist").unwrap();
    let nesting = nest_entities_on_sheets(
        &entities,
        &NestingSettings {
            sheet_width_mm: 2440.0,
            sheet_height_mm: 1220.0,
            margin_mm: 10.0,
            part_clearance_mm: 8.0,
            allow_rotations_deg: vec![0.0],
            tolerance_mm: 0.1,
        },
    )
    .unwrap();
    assert_eq!(nesting.sheet_count, 1);

    let drill_tool = Tool::flat_end(4, "5mm Dowel", 5.0, 25.0);
    let machine = Job::default().machine;
    let plan = plan_drill_bank(
        &order.panels[0].bores,
        &drill_tool,
        &machine,
        &DrillBankConfig::default(),
    )
    .unwrap();
    assert_eq!(plan.strokes.len(), 1);
    assert_eq!(plan.strokes[0].active_spindles, vec![0, 1, 2]);

    let gcode = emit_gcode(
        "LinuxCNC",
        "Drill Bank",
        "5-Axis Drilling",
        4500.0,
        600.0,
        &drill_tool,
        &machine,
        &plan.toolpath,
    );
    assert!(!gcode.is_empty());
}
