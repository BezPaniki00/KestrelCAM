use nalgebra::{Point3, Unit, Vector3};
use openmill_core::strategies::Hole;
use openmill_core::{
    import_stl_reader, CycleType, Drilling5Axis, DrillingParams, ForwardKinematics, Job, MoveType,
    Operation, OperationType, TableTable, TapMode, Tapping, TappingParams, ThreadDirection,
    ThreadMilling, ThreadMillingParams, ToolShape, Toolpath, ToolpathPoint, ToolpathStrategy, Units,
};
use openmill_post::{get_post, post_operation, FixtureProgram, ProgramTimer, POST_PROCESSOR_NAMES};

fn path() -> Toolpath {
    let mut path = Toolpath::new(1, OperationType::Finishing, "units");
    path.points
        .push(ToolpathPoint::rapid(Point3::new(0., 0., 25.4)));
    path.points.push(ToolpathPoint {
        position: Point3::new(25.4, 0., 0.),
        orientation: Vector3::z_axis(),
        feed_rate: 254.,
        move_type: MoveType::Linear,
    });
    path
}

#[test]
fn posted_axes_use_the_measured_reference_in_metric_and_imperial() {
    use openmill_core::surface::axis_travel::AxisTravelViolation;
    use openmill_core::{AxisLimits, MachineTravelReference};
    use openmill_post::{MotionCheckedProgram, PostedMotionSite};

    let mut job = Job::default();
    job.machine.post_config.work_offset = "G55".into();
    let operation: Operation = serde_json::from_value(serde_json::json!({
        "name": "Checked profile", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let origin = Vector3::new(-25.4, 25.4, 0.);
    let mut path = path();
    // The test helper supplies project-space geometry. Shift it to NC coordinates.
    for point in &mut path.points {
        point.position -= origin;
    }
    let reference = MachineTravelReference {
        project_zero_machine_xy: [100., 50.],
        tool_machine_z: [(1, -60.)].into(),
    };
    let limits = AxisLimits { x: (80., 120.), y: (40., 70.), z: (-150., 0.) };
    for units in [Units::Metric, Units::Imperial] {
        job.machine.post_config.units = units;
        for name in POST_PROCESSOR_NAMES {
            let post = get_post(name);
            let mut checker = MotionCheckedProgram::with_project_origin(
                post.as_ref(), &job.machine, &[], false, origin,
            ).unwrap().with_axis_travel(&limits, &reference);
            let error = checker.post_operation(&operation, std::slice::from_ref(&path), &job.tools)
                .expect_err("physical X passes 120 mm");
            let site = error.downcast_ref::<PostedMotionSite>().unwrap();
            let travel = error.downcast_ref::<AxisTravelViolation>().unwrap();
            assert_eq!(site.point_index, Some(1), "{name}");
            assert!(site.block.split_ascii_whitespace().any(|word| word == "G1"), "{name}");
            assert_eq!(travel.axis, 'X', "{name}");
            assert!((travel.position - 125.4).abs() < 1e-8, "{name}");
            assert!((travel.project_point.unwrap() - Point3::new(25.4, 0., 0.)).norm() < 1e-8, "{name}");
        }
    }
}

#[test]
fn fanuc_tcp_rejects_an_intermediate_physical_overtravel() {
    use openmill_core::surface::axis_travel::AxisTravelViolation;
    use openmill_core::{AxisLimits, MachineTravelReference};
    use openmill_post::{MotionCheckedProgram, PostedMotionSite};

    let mut job = Job::default();
    job.machine.pivot_offset = Vector3::zeros();
    let operation: Operation = serde_json::from_value(serde_json::json!({
        "name": "Continuous pass", "tool_id": 1, "strategy": "5-Axis Finishing",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let mut path = Toolpath::new(1, OperationType::Finishing, "Constant TCP, rotary sweep");
    let a = 30_f64.to_radians();
    for (c, move_type) in [(-50_f64, MoveType::Rapid), (50., MoveType::Linear)] {
        let c = c.to_radians();
        path.points.push(ToolpathPoint {
            position: Point3::new(20., 0., 0.),
            orientation: Unit::new_normalize(Vector3::new(a.sin() * c.sin(), a.sin() * c.cos(), a.cos())),
            feed_rate: 254.,
            move_type,
        });
    }
    let reference = MachineTravelReference {
        project_zero_machine_xy: [100., 0.],
        tool_machine_z: [(1, -60.)].into(),
    };
    let post = get_post("Fanuc");
    let mut limits = AxisLimits { x: (80., 121.), y: (-100., 100.), z: (-150., 0.) };
    let clear = MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], true)
        .unwrap().with_axis_travel(&limits, &reference)
        .post_operation(&operation, std::slice::from_ref(&path), &job.tools).unwrap();
    assert!(clear.iter().any(|(line, _)| line.contains("G43.4")));
    limits.x.1 = 115.;
    let error = MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], true)
        .unwrap().with_axis_travel(&limits, &reference)
        .post_operation(&operation, &[path], &job.tools).unwrap_err();
    let travel = error.downcast_ref::<AxisTravelViolation>().unwrap();
    let site = error.downcast_ref::<PostedMotionSite>().unwrap();
    assert_eq!(site.point_index, Some(1));
    assert!(site.block.contains("G1") && site.block.contains(" C50.000"), "{site}");
    assert_eq!(travel.axis, 'X');
    assert_eq!(travel.position, 120.);
    assert!(!travel.possible);
}

#[test]
fn rotary_travel_uses_the_rounded_command_even_before_xyz_is_known() {
    use openmill_core::{surface::axis_travel::AxisTravelViolation, KinematicType};
    use openmill_post::{MotionCheckedProgram, PostedMotionSite};

    let mut job = Job::default();
    let KinematicType::TableTable { a_axis, .. } = &mut job.machine.axes;
    a_axis.min_angle = 0.;
    a_axis.max_angle = 30.00053_f64.to_radians();
    let a = 30.00052_f64.to_radians();
    let mut path = path();
    for point in &mut path.points {
        point.orientation = Unit::new_normalize(Vector3::new(0., a.sin(), a.cos()));
    }
    let operation: Operation = serde_json::from_value(serde_json::json!({
        "name": "Indexed pass", "tool_id": 1, "strategy": "5-Axis Finishing",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let post = get_post("Fanuc");
    let error = MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], true)
        .unwrap().post_operation(&operation, &[path], &job.tools).unwrap_err();
    let travel = error.downcast_ref::<AxisTravelViolation>().unwrap();
    let site = error.downcast_ref::<PostedMotionSite>().unwrap();
    assert_eq!(site.point_index, None);
    assert_eq!(travel.axis, 'A');
    assert_eq!(travel.position, 30.001);
    assert_eq!(travel.project_point, None);
    assert!(site.block.contains("A30.001"));
}

#[test]
fn structural_collision_is_checked_on_the_posted_rotary_index_block() {
    use openmill_core::{
        surface::{fixture_sweep::FixtureContactKind, machine_sweep::MachineContact},
        Fixture, MachineBody, MachineMount,
    };
    use openmill_post::{MotionCheckedProgram, PostedMotionSite};

    let mut job = Job::default();
    job.machine.pivot_offset = Vector3::zeros();
    job.machine.geometry.bodies = vec![
        MachineBody {
            mount: MachineMount::Fixed,
            solid: Fixture::new_box("Frame support", [1.4; 3], [40., 10. * 3_f64.sqrt(), 10.]),
            check_tool: false,
            check_workpiece: false,
        },
        MachineBody {
            mount: MachineMount::Tilt,
            solid: Fixture::new_cylinder("Cradle", 1.2, 2.8, [40., 20., 0.]),
            check_tool: false,
            check_workpiece: false,
        },
    ];
    job.machine.geometry.pairs = vec![[0, 1]];
    let first_op: Operation = serde_json::from_value(serde_json::json!({
        "name": "First pass", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let mut second_op = first_op.clone();
    second_op.name = "Index to sixty degrees".into();
    let first = path();
    let mut second = first.clone();
    for point in &mut second.points {
        point.orientation = Unit::new_normalize(Vector3::new(0., 3_f64.sqrt() * 0.5, 0.5));
    }

    for name in POST_PROCESSOR_NAMES.iter().copied().filter(|name| *name != "GRBL") {
        let post = get_post(name);
        let mut checker = MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], true).unwrap();
        checker.post_operation(&first_op, std::slice::from_ref(&first), &job.tools).unwrap();
        let error = checker.post_operation(&second_op, std::slice::from_ref(&second), &job.tools).unwrap_err();
        let site = error.downcast_ref::<PostedMotionSite>().unwrap();
        let hit = error.downcast_ref::<MachineContact>().unwrap();
        assert_eq!(site.point_index, None, "{name}");
        assert_eq!(site.operation_name, second_op.name, "{name}");
        assert!(site.block.contains("A60.") && site.block.contains("G0"), "{name}: {site}");
        assert_eq!(hit.kind, FixtureContactKind::RapidEnvelope, "{name}");
        assert_eq!(hit.angles_deg, [30., 0.], "{name}");
        assert_eq!(hit.tool_part, None, "{name}");
    }
}

#[test]
fn spindle_head_and_workpiece_collisions_block_export() {
    use openmill_core::{
        surface::machine_sweep::MachineContact, Fixture, MachineBody, MachineMount,
    };
    use openmill_post::MotionCheckedProgram;

    let mut job = Job::default();
    job.machine.pivot_offset = Vector3::zeros();
    job.machine.geometry.bodies = vec![
        MachineBody {
            mount: MachineMount::Fixed,
            solid: Fixture::new_box("Frame column", [2., 2., 10.], [0., 0., 25.]),
            check_tool: false,
            check_workpiece: false,
        },
        MachineBody {
            mount: MachineMount::SpindleHead,
            solid: Fixture::new_box("Spindle housing", [5., 5., 8.], [0., 0., 20.]),
            check_tool: false,
            check_workpiece: false,
        },
    ];
    job.machine.geometry.pairs = vec![[0, 1]];
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Head pass", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    }))
    .unwrap();
    let mut tp = Toolpath::new(1, OperationType::Contour, "Head sweep");
    tp.points.push(ToolpathPoint::rapid(Point3::new(-15., 0., 5.)));
    tp.points.push(ToolpathPoint {
        position: Point3::new(15., 0., 5.),
        orientation: Unit::new_normalize(Vector3::z()),
        feed_rate: 500.,
        move_type: MoveType::Linear,
    });
    let post = get_post("LinuxCNC");
    let mut checker = MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], false).unwrap();
    let err = checker
        .post_operation(&op, std::slice::from_ref(&tp), &job.tools)
        .unwrap_err();
    let hit = err.downcast_ref::<MachineContact>().unwrap();
    assert_eq!(hit.body_name, "Spindle housing");
    assert_eq!(hit.other_body, Some((0, "Frame column".into())));

    // Now test Fixed frame vs Stock during A-axis tilt
    let mut rotary_job = Job::default();
    rotary_job.machine.pivot_offset = Vector3::zeros();
    rotary_job.machine.geometry.bodies = vec![MachineBody {
        mount: MachineMount::Fixed,
        solid: Fixture::new_box("Frame", [2., 2., 2.], [0., 10. * 3_f64.sqrt(), 10.]),
        check_tool: false,
        check_workpiece: true,
    }];
    let first_op: Operation = serde_json::from_value(serde_json::json!({
        "name": "First", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    }))
    .unwrap();
    let mut second_op = first_op.clone();
    second_op.name = "Tilt into frame".into();
    let first = path();
    let mut second = first.clone();
    for pt in &mut second.points {
        pt.orientation = Unit::new_normalize(Vector3::new(0., 3_f64.sqrt() * 0.5, 0.5));
    }
    let mut rotary_checker =
        MotionCheckedProgram::new(post.as_ref(), &rotary_job.machine, &[], true)
            .unwrap()
            .with_workpiece_stock([-2., 18., -2.], [2., 22., 2.])
            .unwrap();
    rotary_checker
        .post_operation(&first_op, std::slice::from_ref(&first), &rotary_job.tools)
        .unwrap();
    let err = rotary_checker
        .post_operation(&second_op, std::slice::from_ref(&second), &rotary_job.tools)
        .unwrap_err();
    let hit = err.downcast_ref::<MachineContact>().unwrap();
    assert_eq!(hit.workpiece_part.as_deref(), Some("Stock"));
}

#[test]
fn fixture_check_keeps_the_rapid_link_between_same_tool_operations() {
    use openmill_core::surface::fixture_sweep::{FixtureContact, FixtureContactKind};
    use openmill_post::PostedMotionSite;
    let mut job = Job::default();
    job.tools[0] = openmill_core::Tool::flat_end(1, "2 mm flat cutter", 2., 4.);
    let mut op: Operation = serde_json::from_value(serde_json::json!({
        "name": "First pass", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    op.gcode_command = "(Check fixture) (first pass)".into();
    let mut following = op.clone();
    following.name = "Next pass".into();
    let mut first = Toolpath::new(1, OperationType::Contour, "First profile");
    first.points.push(ToolpathPoint::rapid(Point3::origin()));
    let mut next = first.clone();
    next.name = "Next profile".into();
    next.points[0].position = Point3::new(20., 20., 0.);
    let fixture = openmill_core::Fixture::new_box("Link clamp", [0.2; 3], [18., 2., 2.]);
    for name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        job.machine.post_config.units = Units::Imperial;
        let mut check = FixtureProgram::new(post.as_ref(), &job.machine,
            std::slice::from_ref(&fixture), false).unwrap();
        check.post_operation(&op, std::slice::from_ref(&first), &job.tools).unwrap();
        let error = check.post_operation(&following, std::slice::from_ref(&next), &job.tools)
            .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("Next profile") && message.contains("Fixture 'Link clamp': cutter")
            && message.contains("rapid"), "{name}: {message}");
        let contact = error.downcast_ref::<FixtureContact>().unwrap();
        let site = error.downcast_ref::<PostedMotionSite>().unwrap();
        assert_eq!(contact.kind, FixtureContactKind::RapidEnvelope);
        assert_eq!(contact.fixture_index, 0);
        assert!((contact.location - Point3::from(fixture.position)).abs().amax() <= 0.200001);
        assert_eq!(site.operation_name, following.name);
        assert_eq!(site.path_index, 0);
        assert_eq!(site.point_index, Some(0));
        assert!(site.block.split_ascii_whitespace().any(|word| word == "G0"), "{name}: {}", site.block);
    }
}

#[test]
fn target_check_covers_the_posted_link_between_same_tool_operations() {
    use openmill_core::surface::part_sweep::PartContact;
    use openmill_post::MotionCheckedProgram;

    let mut job = Job::default();
    job.tools[0] = openmill_core::Tool::flat_end(1, "2 mm flat cutter", 2., 4.);
    job.machine.post_config.units = Units::Imperial;
    let wall = b"solid wall\nfacet normal 1 0 0\nouter loop\nvertex 0 -9 7\nvertex 0 9 7\nvertex 0 0 20\nendloop\nendfacet\nendsolid wall\n";
    let model = import_stl_reader(&mut std::io::Cursor::new(wall)).unwrap();
    let first_op: Operation = serde_json::from_value(serde_json::json!({
        "name": "First pass", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let mut next_op = first_op.clone();
    next_op.name = "Next pass".into();
    let path = |name, x| {
        let mut path = Toolpath::new(1, OperationType::Contour, name);
        path.points.push(ToolpathPoint::rapid(Point3::new(x, 0., 0.)));
        path
    };
    for dialect in POST_PROCESSOR_NAMES {
        let post = get_post(dialect);
        let mut check = MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], false)
            .unwrap().with_target(&model, Vector3::zeros());
        check.post_operation(&first_op, &[path("First path", -8.)], &job.tools).unwrap();
        let error = check.post_operation(&next_op, &[path("Next path", 8.)], &job.tools).unwrap_err();
        let contact = error.downcast_ref::<PartContact>().expect("Posted shank collision");
        assert!(contact.rapid && contact.triangle == Some(0), "{dialect}: {error:#}");
        assert!(error.to_string().contains("Next path"), "{dialect}: {error:#}");
    }
}

#[test]
fn fixture_check_distinguishes_shank_and_holder_and_preserves_holder_origin() {
    use openmill_core::{tool::{HolderOrigin, ToolHolder}, Fixture};
    let mut job = Job::default();
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Profile", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let mut path = Toolpath::new(1, OperationType::Contour, "Stationary test");
    path.points.push(ToolpathPoint::rapid(Point3::origin()));
    let post = get_post("LinuxCNC");
    let machine = job.machine.clone();
    let check = |tools: &[openmill_core::Tool], fixture, expected: Option<&str>| {
        let mut check = FixtureProgram::new(post.as_ref(), &machine, &[fixture], false).unwrap();
        let result = check.post_operation(&op, std::slice::from_ref(&path), tools);
        if let Some(part) = expected {
            let message = format!("{:#}", result.unwrap_err());
            assert!(message.contains(part), "{message}");
        } else {
            result.unwrap();
        }
    };
    check(&job.tools, Fixture::new_cylinder("High pin", 0.4, 1., [1., 0., 27.]), Some("High pin': shank"));
    let fixture = Fixture::new_box("High clamp", [0.3; 3], [6., 0., 27.]);
    check(&job.tools, fixture.clone(), None);
    job.tools[0].holder = Some(ToolHolder {
        name: "Test holder".into(), profile: vec![(0., 8.), (14., 8.)],
        origin: HolderOrigin::LegacyHolderAtFluteEnd,
    });
    for (origin, z, expected) in [(HolderOrigin::LegacyHolderAtFluteEnd, 27., true),
        (HolderOrigin::HolderFaceAtOverallLength, 27., false),
        (HolderOrigin::HolderFaceAtOverallLength, 57., true)] {
        job.tools[0].holder.as_mut().unwrap().origin = origin;
        let mut fixture = fixture.clone();
        fixture.position[2] = z;
        check(&job.tools, fixture, expected.then_some("High clamp': holder segment 1"));
    }
}

#[test]
fn fixture_check_includes_nominal_travel_inside_native_tapping_cycles() {
    let (mut job, path) = tapping_fixture(Vector3::z(), ThreadDirection::RightHand, TapMode::Rigid, 0., 0.);
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Tapping", "tool_id": 1, "strategy": "Tapping",
        "params": {}, "spindle_speed": 1000., "enabled": true
    })).unwrap();
    for name in ["LinuxCNC", "Fanuc", "Mach4", "Centroid"] {
        let post = get_post(name);
        job.machine.post_processor = name.into();
        job.machine.post_config.units = Units::Imperial;
        let fixture = openmill_core::Fixture::new_box("Below R", [0.2; 3], [0., 0., -5.]);
        let mut check = FixtureProgram::new(post.as_ref(), &job.machine, &[fixture], false).unwrap();
        let error = check.post_operation(&op, std::slice::from_ref(&path), &job.tools).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("Fixture 'Below R': cutter")
            && (message.contains("G84") || message.contains("G33.1")), "{name}: {message}");
    }
}

#[test]
fn fixture_check_refuses_unmodelled_custom_coordinate_changes() {
    let mut job = Job::default();
    let mut op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Profile", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let fixture = openmill_core::Fixture::new_box("Clamp", [1.; 3], [60., 60., 0.]);
    let post = get_post("LinuxCNC");
    let mut check = FixtureProgram::new(post.as_ref(), &job.machine, &[fixture], false).unwrap();
    op.gcode_command = "(Modal change) G91".into();
    let error = check.post_operation(&op, &[path()], &job.tools).unwrap_err();
    assert!(error.to_string().contains("custom G-code"));
    op.gcode_command.clear();
    job.tools[0].tool_change_gcode = Some("G92 X0".into());
    let error = check.post_operation(&op, &[path()], &job.tools).unwrap_err();
    assert!(error.to_string().contains("custom tool-change G-code"));
}
#[test]
fn every_post_converts_linear_positions_and_g94_feeds_to_inches() {
    for name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        let mut machine = openmill_core::kinematics::default_trunnion_config();
        machine.post_config.units = Units::Imperial;
        let text = post
            .process_toolpath(&path(), &machine)
            .unwrap()
            .into_iter()
            .map(|v| v.0)
            .collect::<String>();
        let cut = text.lines().find(|line| line.contains("G1 ")).unwrap();
        assert!(cut.contains("X1.000"), "{name}: {cut}");
        assert!(cut.contains("F10.0"), "{name}: {cut}");
        assert!(!cut.contains("X25.4"), "{name}: {cut}");
    }
}

fn feed_value(line: &str) -> f64 {
    line.split_whitespace()
        .find_map(|word| word.strip_prefix('F')?.parse().ok())
        .unwrap()
}

#[test]
fn small_feed_checks_the_encoded_word_against_the_planner_minimum() {
    let mut path = path();
    path.points[1].feed_rate = 0.0123;
    for name in ["GRBL", "FluidNC"] {
        let mut machine = openmill_core::kinematics::default_trunnion_config();
        machine.post_processor = name.into();
        machine.post_config.units = Units::Imperial;
        // The input meets this limit, but F0.000484 in/min is 0.0122936 mm/min.
        machine.post_config.planner_min_feed = 0.0123;
        let error = get_post(name).process_toolpath(&path, &machine).unwrap_err();
        assert!(error.to_string().contains("planner minimum"), "{name}: {error:#}");
    }
}

#[test]
fn small_feed_checks_the_encoded_inverse_time_word() {
    let (mut machine, mut path) = timed_motion_fixture();
    machine.post_processor = "FluidNC".into();
    path.points.truncate(2);
    path.points[1].feed_rate = 0.100004;
    // 10 mm of X and one degree of tilt. F0.0100004 becomes F0.0100.
    let distance = 10_f64.hypot(1.);
    machine.post_config.planner_min_feed = distance * 0.0100002;
    let post = get_post("FluidNC");
    let error = post.process_toolpath(&path, &machine).unwrap_err();
    assert!(error.to_string().contains("planner minimum"), "{error:#}");
    machine.post_config.planner_min_feed = distance * 0.01;
    let lines = post.process_toolpath(&path, &machine).unwrap();
    let cut = &lines.iter().find(|(_, point)| *point == Some(1)).unwrap().0;
    assert_eq!(feed_value(cut), 0.01);
}

#[test]
fn g94_preserves_small_positive_feeds_in_both_unit_systems() {
    let mut path = path();
    path.points[1].feed_rate = 0.0123;
    for (units, scale) in [(Units::Metric, 1.), (Units::Imperial, 1. / 25.4)] {
        for &name in POST_PROCESSOR_NAMES {
            let mut machine = openmill_core::kinematics::default_trunnion_config();
            machine.post_processor = name.into();
            machine.post_config.units = units;
            let post = get_post(name);
            if matches!(name, "GRBL" | "FluidNC") {
                let error = post.process_toolpath(&path, &machine).unwrap_err();
                assert!(error.to_string().contains("planner minimum"), "{error:#}");
                machine.post_config.planner_min_feed = 0.01;
            }
            let lines = post.process_toolpath(&path, &machine).unwrap();
            let cut = &lines.iter().find(|(_, point)| *point == Some(1)).unwrap().0;
            let f = feed_value(cut);
            assert!(f > 0. && (f - scale * 0.0123).abs() <= 0.000_000_5, "{name}: {cut}");
            let mut below_precision = path.clone();
            below_precision.points[1].feed_rate = 0.000_000_1;
            machine.post_config.planner_min_feed = 0.;
            let error = post.process_toolpath(&below_precision, &machine).unwrap_err();
            assert!(error.to_string().contains("NC feed precision"), "{name}: {error:#}");
        }
    }
}

fn timed_motion_fixture() -> (openmill_core::MachineConfig, Toolpath) {
    let mut machine = openmill_core::kinematics::default_trunnion_config();
    machine.pivot_offset = Vector3::zeros();
    machine.rotary_feed_limits = [60., 45.];
    let mut path = Toolpath::new(1, OperationType::Finishing, "Timing");
    let axis = |degrees: f64| {
        let (s, c) = degrees.to_radians().sin_cos();
        Unit::new_normalize(Vector3::new(0., s, c))
    };
    path.points.push(ToolpathPoint {
        orientation: axis(14.),
        ..ToolpathPoint::rapid(Point3::origin())
    });
    path.points.push(ToolpathPoint {
        position: Point3::new(10., 0., 0.),
        orientation: axis(15.),
        feed_rate: 0.1,
        move_type: MoveType::Linear,
    });
    let mut dwell = path.points[1].clone();
    dwell.move_type = MoveType::Dwell { milliseconds: 1250 };
    dwell.feed_rate = 0.;
    path.points.push(dwell);
    path.points.push(path.points[1].clone());
    path.points.push(ToolpathPoint {
        orientation: axis(25.),
        feed_rate: 1000.,
        ..path.points[1].clone()
    });
    (machine, path)
}

#[test]
fn timing_uses_posted_inverse_time_and_counts_rotary_rapids_and_dwells() {
    let (machine, fixture) = timed_motion_fixture();
    let tools = Job::default().tools;
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Continuous finishing", "tool_id": 1, "strategy": "Surface Normal 5-Axis",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let mut path = Toolpath::new(1, OperationType::Finishing, "Timing");
    let mut start = fixture.points[1].clone();
    start.move_type = MoveType::Rapid;
    start.feed_rate = 0.;
    path.points.extend([start, fixture.points[2].clone(), fixture.points[4].clone()]);
    let mut rapid = fixture.points[4].clone();
    rapid.position.x += 10.;
    rapid.move_type = MoveType::Rapid;
    rapid.feed_rate = 0.;
    path.points.push(rapid);
    path.points.push(ToolpathPoint {
        move_type: MoveType::Retract,
        orientation: fixture.points[1].orientation,
        ..path.points[3].clone()
    });

    for (name, seconds) in [("LinuxCNC", false), ("Centroid", true), ("Mach3", false)] {
        let post = get_post(name);
        let mut machine = machine.clone();
        machine.post_processor = name.into();
        machine.post_config.centroid_inverse_seconds = seconds;
        machine.post_config.mach3_inverse_time = true;
        machine.post_config.mach3_dwell_in_ms = true;
        machine.rapid_feed_mm_min = 600.;
        machine.tool_change_seconds = 3.;
        let mut timer = ProgramTimer::new(post.as_ref(), &machine, true).unwrap();
        let paths = std::slice::from_ref(&path);
        let (metrics, clock) = timer.estimate_with_playback(&op, paths, &tools).unwrap();
        for (elapsed, progress) in [(2., 0.), (3.625, 0.125), (9.25, 0.375),
                                    (14.75, 0.625), (20.25, 0.875), (25.25, 1.)] {
            assert!((clock.progress_at(elapsed) - progress).abs() < 1e-8, "{name} {elapsed}");
            if progress > 0. {
                assert!((clock.seconds_at(progress) - elapsed).abs() < 1e-8, "{name} {progress}");
            }
        }
        assert!((clock.duration() - 25.25).abs() < 1e-8);
        assert_eq!(metrics.tool_changes, 1, "{name}");
        assert_eq!(metrics.cut_distance_mm, 0., "{name}");
        assert!((metrics.cut_minutes * 60. - 10.).abs() < 1e-8, "{name}");
        assert!((metrics.rapid_minutes * 60. - 11.).abs() < 1e-8, "{name}");
        assert!((metrics.dwell_minutes * 60. - 1.25).abs() < 1e-8, "{name}");
        assert!((metrics.total_minutes() * 60. - 25.25).abs() < 1e-8, "{name}");
        let again = timer.estimate(&op, paths, &tools).unwrap();
        assert_eq!(again.tool_changes, 0, "{name}");
        assert!((again.rapid_minutes * 60. - 12.).abs() < 1e-8, "{name}");
    }
}

#[test]
fn tapping_estimate_uses_nominal_entry_and_return_inside_each_cycle() {
    let (job, path) = tapping_fixture(Vector3::z(), ThreadDirection::RightHand, TapMode::Rigid, 0., 0.);
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Rigid tapping", "tool_id": path.tool_id, "strategy": "Tapping",
        "params": {}, "spindle_speed": 1000., "enabled": true
    })).unwrap();
    let post = get_post("LinuxCNC");
    let mut timer = ProgramTimer::new(post.as_ref(), &job.machine, false).unwrap();
    let (metrics, clock) = timer.estimate_with_playback(&op, std::slice::from_ref(&path), &job.tools).unwrap();
    let nominal_minutes = path.points[0].distance_to(&path.points[1]) * 2. / 1270.;
    assert!((clock.duration() - metrics.total_minutes() * 60.).abs() < 1e-8);
    let at_bottom = metrics.tool_change_minutes * 60. + nominal_minutes * 30.;
    assert!((clock.progress_at(at_bottom) - 0.5).abs() < 1e-8);
    assert!((metrics.cut_minutes - nominal_minutes).abs() < 1e-10);
    assert!(metrics.cut_distance_mm > 0.);
    assert_eq!(metrics.tool_changes, 1);
    assert_eq!(metrics.machining_passes, Some(1));
    assert_eq!(metrics.feed_runs, 1);
}

#[test]
fn reported_passes_and_feed_runs_follow_posted_motion() {
    let mut job = Job::default();
    job.tools[0] = openmill_core::Tool::flat_end(1, "Profile cutter", 2., 10.);
    let operation: Operation = serde_json::from_value(serde_json::json!({
        "name": "Continuous profile", "tool_id": 1, "strategy": "2D Profile",
        "params": {}, "spindle_speed": 9000., "enabled": true
    })).unwrap();
    let mut path = Toolpath::new(1, OperationType::Contour, "Three depth passes");
    path.points.push(ToolpathPoint::rapid(Point3::new(0., 0., 10.)));
    let cut = |x, z| ToolpathPoint {
        position: Point3::new(x, 0., z),
        orientation: Vector3::z_axis(),
        feed_rate: 200.,
        move_type: MoveType::Linear,
    };
    for z in [0., -1., -2.] {
        let start = path.points.len();
        path.points.extend([cut(0., z), cut(10., z), cut(0., z)]);
        path.finish_pass(start);
    }
    let mut hold = path.points.last().unwrap().clone();
    hold.move_type = MoveType::Dwell { milliseconds: 1000 };
    hold.feed_rate = 0.;
    path.points.push(hold);
    let start = path.points.len();
    path.points.push(cut(0.000000001, -2.));
    path.finish_pass(start);
    path.points.push(ToolpathPoint::retract(Point3::new(0., 0., 10.)));

    for &name in POST_PROCESSOR_NAMES {
        for units in [Units::Metric, Units::Imperial] {
            job.machine.post_processor = name.into();
            job.machine.post_config.units = units;
            let post = get_post(name);
            let mut timer = ProgramTimer::new(post.as_ref(), &job.machine, false).unwrap();
            let metrics = timer.estimate(&operation, std::slice::from_ref(&path), &job.tools).unwrap();
            assert_eq!(metrics.machining_passes, Some(3), "{name} {units:?}");
            assert_eq!(metrics.feed_runs, 1, "{name} {units:?}");
        }
    }

    let mut legacy = serde_json::to_value(path).unwrap();
    legacy.as_object_mut().unwrap().remove("machining_passes");
    let legacy: Toolpath = serde_json::from_value(legacy).unwrap();
    let post = get_post(&job.machine.post_processor);
    let mut timer = ProgramTimer::new(post.as_ref(), &job.machine, false).unwrap();
    let metrics = timer.estimate(&operation, &[legacy], &job.tools).unwrap();
    assert_eq!(metrics.machining_passes, None);
    assert_eq!(metrics.feed_runs, 1);
}

#[test]
fn g93_matches_requested_time_for_slow_and_rotary_moves_and_restores_g94() {
    let (machine, path) = timed_motion_fixture();
    for (units, name, seconds) in [
        (Units::Metric, "LinuxCNC", false),
        (Units::Imperial, "LinuxCNC", false),
        (Units::Metric, "Mach4", false),
        (Units::Imperial, "Mach4", false),
        (Units::Metric, "Mach3", false),
        (Units::Imperial, "Mach3", false),
        (Units::Metric, "FluidNC", false),
        (Units::Imperial, "FluidNC", false),
        (Units::Metric, "Centroid", false),
        (Units::Imperial, "Centroid", true),
    ] {
        let mut machine = machine.clone();
        machine.post_processor = name.into();
        machine.post_config.units = units;
        machine.post_config.mach3_inverse_time = true;
        machine.post_config.centroid_inverse_seconds = seconds;
        if name == "FluidNC" {
            // Fixture represents firmware with a lower compiled minimum.
            machine.post_config.planner_min_feed = 0.05;
        }
        let post = get_post(name);
        let lines = post.process_toolpath(&path, &machine).unwrap();
        let text: String = lines.iter().map(|(line, _)| line.as_str()).collect();
        assert!(text.contains("G93") && text.ends_with("G94\n"), "{name}");
        assert!(lines.iter().any(|(line, index)| *index == Some(2) && line.contains("G4 ")));
        assert!(lines.iter().all(|(_, index)| *index != Some(3)));
        let factor = if seconds { 60. } else { 1. };
        let represented = |i| factor * feed_value(&lines.iter().find(|(_, index)| *index == Some(i)).unwrap().0);
        assert!((represented(1).recip() - 100.).abs() < 0.25, "{name} {units:?}: {text}");
        assert!((represented(4) - 6.).abs() < 0.0001, "{name} {units:?}: {text}");
    }
}

#[test]
fn inverse_time_checks_starting_pose_and_firmware_minimum() {
    let (mut machine, mut path) = timed_motion_fixture();
    machine.post_processor = "FluidNC".into();
    let error = get_post("FluidNC").process_toolpath(&path, &machine).unwrap_err();
    assert!(error.to_string().contains("planner minimum"));
    path.points.remove(0);
    let error = get_post("LinuxCNC").process_toolpath(&path, &machine).unwrap_err();
    assert!(error.to_string().contains("preceding pose"));
}

#[test]
fn legacy_machine_profiles_keep_default_feed_configuration() {
    let mut machine = serde_json::to_value(openmill_core::kinematics::default_trunnion_config()).unwrap();
    for field in ["rotary_feed_limits", "rapid_feed_mm_min", "tool_change_seconds"] {
        machine.as_object_mut().unwrap().remove(field);
    }
    let config = machine["post_config"].as_object_mut().unwrap();
    for field in ["mach3_inverse_time", "centroid_inverse_seconds", "planner_min_feed"] {
        config.remove(field);
    }
    let machine: openmill_core::MachineConfig = serde_json::from_value(machine).unwrap();
    assert_eq!(machine.rotary_feed_limits, [3600.; 2]);
    assert_eq!(machine.rapid_feed_mm_min, 5000.);
    assert_eq!(machine.tool_change_seconds, 0.);
    assert_eq!(machine.post_config.planner_min_feed, 1.);
    assert!(!machine.post_config.mach3_inverse_time && !machine.post_config.centroid_inverse_seconds);
}
#[test]
fn grbl_emits_only_xyz_and_rejects_rotary_motion() {
    let machine = openmill_core::kinematics::default_trunnion_config();
    let post = get_post("GRBL");
    let mut path = path();
    let lines = post.process_toolpath(&path, &machine).unwrap();
    for (line, _) in lines {
        if line.starts_with("G0 ") || line.starts_with("G1 ") {
            assert!(!line.contains(" A") && !line.contains(" C"));
        }
    }
    path.points[1].orientation = Unit::new_normalize(Vector3::new(0., 1., 1.));
    assert!(post
        .process_toolpath(&path, &machine)
        .unwrap_err()
        .to_string()
        .contains("GRBL"));
}
#[test]
fn every_post_rejects_nonfinite_coordinates_and_invalid_cutting_feeds() {
    let machine = openmill_core::kinematics::default_trunnion_config();
    for name in POST_PROCESSOR_NAMES {
        for invalid in [f64::NAN, f64::INFINITY, 0., -1.] {
            let mut path = path();
            path.points[1].feed_rate = invalid;
            assert!(
                get_post(name).process_toolpath(&path, &machine).is_err(),
                "{name}: {invalid}"
            );
        }
        let mut path = path();
        path.points[1].position.x = f64::NAN;
        assert!(
            get_post(name).process_toolpath(&path, &machine).is_err(),
            "{name}"
        );
    }
}
#[test]
fn unsupported_synchronized_tapping_cannot_be_exported_as_ordinary_g1_g0() {
    let machine = openmill_core::kinematics::default_trunnion_config();
    let mut path = path();
    path.operation = OperationType::Tapping;
    for name in POST_PROCESSOR_NAMES {
        assert!(get_post(name)
            .process_toolpath(&path, &machine)
            .unwrap_err()
            .to_string()
            .contains("tapping"));
    }
}

fn tapping_fixture(
    axis: Vector3<f64>,
    direction: ThreadDirection,
    mode: TapMode,
    peck_depth: f64,
    dwell: f64,
) -> (Job, Toolpath) {
    let mut job = Job::default();
    job.machine.post_config.rigid_tapping_enabled = true;
    job.machine.travel_limits.z.1 = 120.;
    let model = import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
        "../../openmill-core/tests/fixtures/box_mm.stl"
    )))
    .unwrap();
    let params = TappingParams {
        holes: vec![Hole { position: Point3::new(0., 0., 0.), axis, depth: 8. }],
        thread_pitch: 1.27,
        spindle_rpm: 1000.,
        thread_direction: direction,
        tap_mode: mode,
        peck_depth,
        dwell,
    };
    let path = Tapping.generate(&model, &job.tools[0], &job.machine, &params).unwrap().remove(0);
    (job, path)
}

#[test]
fn rigid_tapping_uses_native_cycles_at_fixed_index_with_metric_and_inch_units() {
    for (direction, standard, mach4, spindle) in [
        (ThreadDirection::RightHand, "G84", "G84.2", "M3 S1000"),
        (ThreadDirection::LeftHand, "G74", "G84.3", "M4 S1000"),
    ] {
        let (mut job, path) = tapping_fixture(Vector3::new(0., 1., 1.), direction, TapMode::Rigid, 0., 0.);
        for (units, pitch, feed) in [(Units::Metric, "1.270000", "1270.000000"), (Units::Imperial, "0.050000", "50.000000")] {
            job.machine.post_config.units = units;
            for (name, cycle, word) in [
                ("LinuxCNC", "G33.1", format!("K{pitch}")),
                ("Mach4", mach4, format!("F{feed}")),
                ("Fanuc", standard, format!("F{feed}")),
                ("Centroid", standard, format!("Q{pitch}")),
            ] {
                let post = get_post(name);
                job.machine.post_processor = name.into();
                let lines = post.process_toolpath(&path, &job.machine).unwrap();
                let text: String = lines.iter().map(|(line, _)| line.as_str()).collect();
                let lift = text.find(" (rotary clearance)").unwrap();
                let index = text.find(" (rotary index)").unwrap();
                let approach = text.find(" X").unwrap();
                let cut = text.find(&format!("{cycle} ")).unwrap();
                assert!(lift < index && index < approach && approach < cut, "{name}: {text}");
                let motion = lines.iter().filter(|(_, idx)| idx.is_some()).collect::<Vec<_>>();
                assert_eq!(motion.len(), 2, "{name}: {text}");
                assert!(motion[1].0.contains(&word), "{name}: {text}");
                assert_eq!(motion[1].1, Some(1));
                assert!(!text.contains("G1 "), "{name}: {text}");
                if name == "Fanuc" {
                    assert!(text.contains(&format!("M29 S1000\n{cycle} Z")), "{text}");
                    assert!(!text.contains(spindle), "{text}");
                } else {
                    assert!(text.contains(spindle) && !text.contains("M29"), "{text}");
                }
                assert!(text.ends_with("M5\n"));
            }
        }
    }
}

#[test]
fn tapping_rejects_bad_controller_setup_and_inconsistent_paths() {
    let (mut job, mut path) = tapping_fixture(Vector3::z(), ThreadDirection::RightHand, TapMode::Rigid, 0., 0.);
    for name in ["GRBL", "FluidNC", "Mach3"] {
        let error = get_post(name).process_toolpath(&path, &job.machine).unwrap_err();
        assert!(error.to_string().contains("does not support tapping"), "{error:#}");
    }
    let post = get_post("LinuxCNC");
    job.machine.post_config.rigid_tapping_enabled = false;
    assert!(post.process_toolpath(&path, &job.machine).unwrap_err().to_string().contains("Enable rigid tapping"));
    job.machine.post_config.rigid_tapping_enabled = true;
    job.machine.post_processor = "Fanuc".into();
    assert!(post.process_toolpath(&path, &job.machine).unwrap_err().to_string().contains("LinuxCNC machine profile"));
    job.machine.post_processor = "LinuxCNC".into();
    path.points[2].move_type = MoveType::Rapid;
    assert!(post.process_toolpath(&path, &job.machine).unwrap_err().to_string().contains("matched entry and withdrawal"));
}

#[test]
fn tapping_pecks_and_dwells_follow_the_selected_controller_cycle() {
    let (mut job, pecks) = tapping_fixture(Vector3::z(), ThreadDirection::LeftHand, TapMode::Rigid, 3., 0.);
    let linuxcnc = get_post("LinuxCNC");
    let lines = linuxcnc.process_toolpath(&pecks, &job.machine).unwrap();
    let cycles: Vec<_> = lines.iter().filter(|(line, _)| line.starts_with("G33.1 ")).collect();
    assert_eq!(cycles.len(), 3);
    assert!(cycles[0].0.contains("Z-3.000000"));
    assert!(cycles[1].0.contains("Z-6.000000"));
    assert!(cycles[2].0.contains("Z-8.000000"));
    let mach4 = get_post("Mach4");
    job.machine.post_processor = "Mach4".into();
    assert!(mach4.process_toolpath(&pecks, &job.machine).unwrap_err().to_string().contains("peck tapping"));
    let (_, mut floating) = tapping_fixture(Vector3::z(), ThreadDirection::LeftHand, TapMode::Floating, 0., 0.125);
    let text: String = linuxcnc.process_toolpath(&floating, &job.machine).unwrap().into_iter().map(|(line, _)| line).collect();
    assert!(text.contains("G74 ") && text.contains("P0.125 F1270.000000"), "{text}");
    assert!(mach4.process_toolpath(&floating, &job.machine).is_err());
    floating.tapping.as_mut().unwrap().mode = TapMode::Rigid;
    let text: String = mach4.process_toolpath(&floating, &job.machine).unwrap().into_iter().map(|(line, _)| line).collect();
    assert!(text.contains("G84.3 ") && text.contains("P0.125 F1270.000000"), "{text}");
    job.machine.post_processor = "LinuxCNC".into();
    assert!(linuxcnc.process_toolpath(&floating, &job.machine).unwrap_err().to_string().contains("dwell"));
}

#[test]
fn floating_tap_cycles_set_feed_for_both_hands_without_rigid_setup() {
    for (direction, cycle, spindle) in [
        (ThreadDirection::RightHand, "G84", "M3"),
        (ThreadDirection::LeftHand, "G74", "M4"),
    ] {
        let (mut job, path) = tapping_fixture(Vector3::z(), direction, TapMode::Floating, 0., 0.);
        job.machine.post_config.rigid_tapping_enabled = false;
        for name in ["LinuxCNC", "Mach4", "Centroid"] {
            let lines = get_post(name).process_toolpath(&path, &job.machine).unwrap();
            let text: String = lines.iter().map(|(line, _)| line.as_str()).collect();
            assert!(text.contains(&format!("{spindle} S1000")) && text.contains("F1270.000000"), "{text}");
            assert!(text.contains(&format!("{cycle} ")) && !text.contains("M29") && !text.contains(" Q"), "{text}");
            if name == "Centroid" {
                assert!(text.contains(&format!("{spindle} S1000 F1270.000000\n{cycle} ")), "{text}");
            }
        }
        assert!(get_post("Fanuc").process_toolpath(&path, &job.machine).is_err());
    }
}

#[test]
fn thread_milling_keeps_clockwise_spindle_and_restores_vertical_index() {
    let mut job = Job::default();
    job.machine.travel_limits.z.1 = 120.;
    job.tools[0].shape = ToolShape::ThreadMill {
        diameter: 4., pitch: 1.25, num_teeth: 1, flute_length: 12.,
    };
    let model = import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
        "../../openmill-core/tests/fixtures/box_mm.stl"
    ))).unwrap();
    let params = ThreadMillingParams {
        holes: vec![
            Hole { position: Point3::new(0., 0., 5.), axis: Vector3::new(0., -0.6, -0.8), depth: 5. },
            Hole { position: Point3::new(8., 7., 5.), axis: -Vector3::z(), depth: 5. },
        ],
        thread_diameter: 8.,
        pilot_diameter_mm: 6.8,
        thread_depth: 3.2,
        thread_pitch: 1.25,
        thread_direction: ThreadDirection::LeftHand,
        ..Default::default()
    };
    let paths = ThreadMilling.generate(&model, &job.tools[0], &job.machine, &params).unwrap();
    let operation = Operation {
        id: openmill_core::job::new_entity_id(),
        name: "Thread milling test".into(),
        tool_id: job.tools[0].id,
        strategy: "Thread Milling".into(),
        params: serde_json::to_value(&params).unwrap(),
        spindle_speed: 9000.,
        feed_rate: 0.,
        plunge_rate: 0.,
        coolant: Default::default(),
        gcode_command: String::new(),
        stock_to_leave: 0.,
        leads: Default::default(),
        enabled: true,
    };
    for &name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        let result = post_operation(post.as_ref(), &operation, &paths, &job.tools, &job.machine, &mut None);
        if name == "GRBL" {
            let error = result.unwrap_err();
            assert!(format!("{error:#}").contains("GRBL supports XYZ"));
            let planar = post_operation(post.as_ref(), &operation, &paths[1..], &job.tools, &job.machine, &mut None).unwrap();
            assert!(planar.iter().any(|(line, _)| line.contains("M3 S9000")));
            continue;
        }
        let text: String = result.unwrap_or_else(|error| panic!("{name}: {error:#}")).into_iter().map(|(line, _)| line).collect();
        assert!(text.contains("M3 S9000") && !text.contains("M4 S9000"), "{name}");
        let lifts: Vec<_> = text.match_indices("(rotary clearance)").map(|(i, _)| i).collect();
        let second_index = text.find("G0 A0.").unwrap();
        assert_eq!(lifts.len(), 2, "{name}");
        assert!(lifts[1] < second_index, "{name}");
        assert!(text.matches("G1 ").count() > 100, "{name}");
    }
}

#[test]
fn all_post_headers_select_the_programmed_work_offset() {
    let mut machine = openmill_core::kinematics::default_trunnion_config();
    machine.post_config.work_offset = "G55".into();
    machine.post_config.units = Units::Imperial;
    for name in POST_PROCESSOR_NAMES {
        let header = get_post(name).header(&machine.post_config);
        for expected in ["G20", "G90", "G55"] {
            assert!(
                header.split_whitespace().any(|word| word == expected),
                "{name}: missing {expected}"
            );
        }
    }
}

#[test]
fn grbl_rejects_work_offsets_outside_its_supported_range() {
    let mut machine = openmill_core::kinematics::default_trunnion_config();
    machine.post_config.work_offset = "G59.1".into();
    let message = get_post("GRBL")
        .process_toolpath(&path(), &machine)
        .unwrap_err()
        .to_string();
    assert!(message.contains("G54 through G59"));
}

#[test]
fn all_posts_emit_a_stationary_dwell_in_their_controller_units() {
    let mut machine = openmill_core::kinematics::default_trunnion_config();
    let mut toolpath = path();
    let mut dwell = toolpath.points.last().unwrap().clone();
    dwell.move_type = MoveType::Dwell { milliseconds: 1250 };
    dwell.feed_rate = 0.;
    toolpath.points.push(dwell);
    toolpath
        .points
        .push(ToolpathPoint::retract(Point3::new(25.4, 0., 25.4)));
    for units in [Units::Metric, Units::Imperial] {
        machine.post_config.units = units;
        for name in POST_PROCESSOR_NAMES {
            let post = get_post(name);
            let output = post.process_toolpath(&toolpath, &machine).unwrap();
            let lines = output
                .iter()
                .filter_map(|(line, point)| point.map(|i| (line, i)))
                .collect::<Vec<_>>();
            assert_eq!(lines.len(), 4, "{name}");
            assert_eq!(lines[2].1, 2);
            let words = lines[2]
                .0
                .split_whitespace()
                .filter(|word| !word.starts_with('N'))
                .collect::<Vec<_>>();
            let parameter = if *name == "Fanuc" { "X1.250" } else { "P1.250" };
            assert_eq!(words, ["G4", parameter], "{name} {units:?}");
            assert!(
                lines[1].0.split_whitespace().any(|word| word == "G1"),
                "{name}"
            );
            assert!(
                lines[3].0.split_whitespace().any(|word| word == "G0"),
                "{name}"
            );
        }
    }
    machine.post_config.mach3_dwell_in_ms = true;
    let lines = get_post("Mach3")
        .process_toolpath(&toolpath, &machine)
        .unwrap();
    assert!(lines
        .iter()
        .any(|(line, point)| line.trim() == "G4 P1250" && *point == Some(2)));

    toolpath.points[2].position.x += 1.;
    for name in POST_PROCESSOR_NAMES {
        assert!(
            get_post(name)
                .process_toolpath(&toolpath, &machine)
                .unwrap_err()
                .to_string()
                .contains("hold the preceding tool pose"),
            "{name}"
        );
    }
}

#[test]
fn indexed_then_vertical_path_reaches_programmed_poses_on_every_rotary_post() {
    let mut job = Job::default();
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Indexed and vertical", "tool_id": 1, "strategy": "3+2 Indexed",
        "params": {}, "spindle_speed": 10000., "enabled": true
    }))
    .unwrap();
    let vertical = path();
    let mut tilted = path();
    let axis = Unit::new_normalize(Vector3::new(0.35, 0.25, 1.));
    for point in &mut tilted.points {
        point.orientation = axis;
    }
    let paths = [tilted, vertical];
    for units in [Units::Metric, Units::Imperial] {
        job.machine.post_config.units = units;
        let mm_per_unit = if units == Units::Imperial { 25.4 } else { 1. };
        let machine = TableTable::new(job.machine.clone()).unwrap();
        for name in POST_PROCESSOR_NAMES
            .iter()
            .copied()
            .filter(|name| *name != "GRBL")
        {
            let post = get_post(name);
            let output = post_operation(
                post.as_ref(),
                &op,
                &paths,
                &job.tools,
                &job.machine,
                &mut None,
            )
            .unwrap_or_else(|error| panic!("{name} ({units:?}): {error:#}"));
            let mut joints = [0.; 5];
            let mut feed_per_minute = false;
            let mut moves = 0;
            for (line, point) in output
                .iter()
                .flat_map(|(block, point)| block.lines().map(move |line| (line, *point)))
            {
                let words = line.split('(').next().unwrap().split_whitespace();
                let mut motion = None;
                let mut feed = None;
                for word in words {
                    if word == "G94" || word == "G93" || word == "G95" {
                        feed_per_minute = word == "G94";
                    } else if matches!(word, "G0" | "G1") {
                        motion = Some(word);
                    } else if motion.is_some() {
                        if let Some(index) = "XYZAC".chars().position(|axis| word.starts_with(axis))
                        {
                            let number: f64 = word[1..].parse().unwrap();
                            joints[index] = if index < 3 {
                                number * mm_per_unit
                            } else {
                                number
                            };
                        }
                        if let Some(value) = word.strip_prefix('F') {
                            feed = Some(value.parse::<f64>().unwrap() * mm_per_unit);
                        }
                    }
                }
                let Some(point) = point else { continue };
                let expected = &paths[point.path_index].points[point.point_index];
                let [x, y, z, a, c] = joints;
                let pose = machine.fk(x, y, z, a, c);
                assert!(
                    (pose.translation.vector - expected.position.coords).norm() < 0.004,
                    "{name} ({units:?}) {line:?} at {:?}: expected {}",
                    pose.translation.vector,
                    expected.position
                );
                assert!(
                    (pose.rotation * Vector3::z() - expected.orientation.as_ref()).norm() < 2e-5,
                    "{name} ({units:?}) {line:?}: wrong tool axis at {point:?}"
                );
                match expected.move_type {
                    MoveType::Rapid | MoveType::Retract => assert_eq!(motion, Some("G0")),
                    _ => {
                        assert_eq!(motion, Some("G1"));
                        assert!(
                            feed_per_minute,
                            "{name} ({units:?}): G94 missing at {line:?}"
                        );
                        // Some controllers serialize G94 feeds to one decimal in the active units.
                        assert!(
                            (feed.unwrap() - expected.feed_rate).abs() <= 0.05 * mm_per_unit + 1e-8
                        );
                    }
                }
                moves += 1;
            }
            assert_eq!(
                moves,
                paths.iter().map(|path| path.points.len()).sum::<usize>()
            );
        }
    }
}

#[test]
fn each_indexed_bore_lifts_before_rotation_and_feeds_out_on_its_axis() {
    let model = import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
        "../../openmill-core/tests/fixtures/box_mm.stl"
    )))
    .unwrap();
    let mut job = Job::default();
    job.machine.travel_limits.z = (-200., 250.);
    let params = DrillingParams {
        cycle: CycleType::Bore,
        feed_rate: 90.,
        holes: vec![
            Hole {
                position: Point3::new(1., 4., 5.),
                axis: Vector3::new(0.35, 0.25, 1.),
                depth: 2.,
            },
            Hole {
                position: Point3::new(6., 6., 5.),
                axis: Vector3::z(),
                depth: 1.5,
            },
        ],
        ..Default::default()
    };
    let paths = Drilling5Axis
        .generate(&model, &job.tools[0], &job.machine, &params)
        .unwrap();
    assert_eq!(paths.len(), params.holes.len());
    let bound = paths[0].rotary_clearance_z.unwrap();
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Bores", "tool_id": job.tools[0].id, "strategy": "5-Axis Drilling",
        "params": params, "spindle_speed": 3000., "enabled": true
    }))
    .unwrap();
    for units in [Units::Metric, Units::Imperial] {
        job.machine.post_config.units = units;
        let mm_per_unit = if units == Units::Imperial { 25.4 } else { 1. };
        let machine = TableTable::new(job.machine.clone()).unwrap();
        for name in POST_PROCESSOR_NAMES
            .iter()
            .copied()
            .filter(|name| *name != "GRBL")
        {
            let post = get_post(name);
            let output = post_operation(
                post.as_ref(),
                &op,
                &paths,
                &job.tools,
                &job.machine,
                &mut None,
            )
            .unwrap();
            let mut joints = [0.; 5];
            let mut lifts = 0;
            let mut cuts = Vec::new();
            for (line, point) in output
                .iter()
                .flat_map(|(block, point)| block.lines().map(move |line| (line, *point)))
            {
                let words = line
                    .split('(')
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .collect::<Vec<_>>();
                let rapid = words.contains(&"G0");
                if !rapid && !words.contains(&"G1") {
                    continue;
                }
                let previous = joints;
                let mut axes = [false; 5];
                for (i, name) in "XYZAC".chars().enumerate() {
                    if let Some(word) = words.iter().find_map(|word| word.strip_prefix(name)) {
                        let number = word.parse::<f64>().unwrap();
                        joints[i] = if i < 3 { number * mm_per_unit } else { number };
                        axes[i] = true;
                    }
                }
                if joints[3..] != previous[3..] {
                    assert!(
                        rapid && !axes[..3].iter().any(|axis| *axis),
                        "{name}: combined index {line}"
                    );
                    assert!(
                        previous[2] >= bound - 0.002,
                        "{name}: rotated below clearance at {line}"
                    );
                }
                if rapid && axes == [false, false, true, false, false] {
                    assert!(joints[2] >= bound - 0.002, "{name}: short lift {line}");
                    lifts += 1;
                }
                let Some(point) = point else { continue };
                let expected = &paths[point.path_index].points[point.point_index];
                let [x, y, z, a, c] = joints;
                let pose = machine.fk(x, y, z, a, c);
                assert!(
                    (pose.translation.vector - expected.position.coords).norm() < 0.004,
                    "{name} {units:?}: {line} moved to {:?}",
                    pose.translation.vector
                );
                assert!(
                    (pose.rotation * Vector3::z() - expected.orientation.as_ref()).norm() < 2e-5
                );
                if !rapid {
                    let feed = words
                        .iter()
                        .find_map(|w| w.strip_prefix('F'))
                        .unwrap()
                        .parse::<f64>()
                        .unwrap();
                    cuts.push(feed);
                    assert!((feed * mm_per_unit - 90.).abs() <= 0.05 * mm_per_unit + 1e-8);
                }
            }
            assert_eq!(lifts, params.holes.len(), "{name}");
            assert_eq!(cuts.len(), params.holes.len() * 2, "{name}");
            assert!(
                cuts.windows(2).all(|pair| pair[0] == pair[1]),
                "{name}: unequal bore feeds"
            );
            let mut limited = job.machine.clone();
            limited.travel_limits.z.1 = bound - 0.5;
            let error = post_operation(post.as_ref(), &op, &paths, &job.tools, &limited, &mut None)
                .unwrap_err();
            assert!(
                format!("{error:#}").contains("Rotary clearance"),
                "{name}: {error:#}"
            );
        }
    }
}

#[test]
fn fanuc_reestablishes_tool_length_on_the_first_xyz_move_after_tcp() {
    let job = Job::default();
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Continuous and indexed", "tool_id": 1, "strategy": "Surface Normal 5-Axis",
        "params": {}, "spindle_speed": 10000., "enabled": true
    }))
    .unwrap();
    let mut continuous = path();
    continuous.name = "TCP pass".into();
    continuous.points[1].orientation = Unit::new_normalize(Vector3::new(0.35, 0.25, 1.));
    let post = get_post("Fanuc");
    let output = post_operation(
        post.as_ref(),
        &op,
        &[continuous, path()],
        &job.tools,
        &job.machine,
        &mut None,
    )
    .unwrap();
    let mut length_mode = "";
    let mut saw_cancel = false;
    for (line, point) in &output {
        let words = line
            .split('(')
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>();
        for &word in &words {
            if matches!(word, "G43" | "G43.4" | "G49") {
                length_mode = word;
                saw_cancel |= word == "G49";
            }
        }
        if point.is_some_and(|point| point.path_index == 1) {
            assert!(saw_cancel, "TCP was never cancelled");
            assert_eq!(
                length_mode, "G43",
                "ordinary compensation is missing at {line:?}"
            );
            assert!(words.iter().any(|word| word.starts_with('Z')));
            if point.unwrap().point_index == 0 {
                assert!(words.contains(&"H1"));
            }
        }
    }
}
