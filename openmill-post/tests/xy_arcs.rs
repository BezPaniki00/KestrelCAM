use nalgebra::{Point3, Vector3};
use openmill_core::{Job, MoveType, OperationType, Tool, Toolpath, ToolpathPoint, Units};
use openmill_post::{get_post, MotionCheckedProgram, ProgramTimer};
use std::f64::consts::TAU;

fn circle(n: usize, cw: bool) -> (Job, Toolpath) {
    let mut job = Job::default();
    job.tools = vec![Tool::flat_end(1, "mill", 3., 12.)];
    job.operations = vec![serde_json::from_value(serde_json::json!({
        "name":"circle", "strategy":"2D Profile", "tool_id":1, "params":{},
        "spindle_speed":10000., "enabled":true
    }))
    .unwrap()];
    job.machine.post_processor = "GRBL".into();
    job.machine.post_config.xy_arcs = true;
    let mut path = Toolpath::new(1, OperationType::Contour, "circle");
    path.points
        .push(ToolpathPoint::rapid(Point3::new(13., -2., 4.)));
    for k in 0..=n {
        let t = TAU * k as f64 / n as f64 * if cw { -1. } else { 1. };
        path.points.push(ToolpathPoint {
            position: Point3::new(3. + 10. * t.cos(), -2. + 10. * t.sin(), -1.),
            orientation: Vector3::z_axis(),
            move_type: MoveType::Linear,
            feed_rate: if k == 0 { 100. } else { 600. },
        });
    }
    path.finish_pass(1);
    path.points
        .push(ToolpathPoint::retract(Point3::new(13., -2., 4.)));
    (job, path)
}

fn post(job: &Job, path: &Toolpath) -> String {
    let post = get_post(&job.machine.post_processor);
    let mut checked = MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], false).unwrap();
    checked
        .post_operation(&job.operations[0], std::slice::from_ref(path), &job.tools)
        .unwrap()
        .into_iter()
        .map(|(line, _)| line)
        .collect()
}

#[test]
fn travel_limit_checks_the_interior_of_a_posted_arc() {
    use openmill_core::surface::axis_travel::AxisTravelViolation;
    use openmill_core::{AxisLimits, MachineTravelReference};
    use openmill_post::PostedMotionSite;
    let (mut job, mut path) = circle(84, false);
    for (i, p) in path.points.iter_mut().enumerate() {
        let t = (i.clamp(1, 85) as f64 - 6.5) * TAU / 84.;
        p.position.x = 3. + 10. * t.cos();
        p.position.y = -2. + 10. * t.sin();
    }
    let limits = AxisLimits {
        x: (-20., 12.997),
        y: (-20., 20.),
        z: (-100., 0.),
    };
    let reference = MachineTravelReference {
        project_zero_machine_xy: [0., 0.],
        tool_machine_z: [(1, -50.)].into(),
    };
    let post = get_post("GRBL");
    let check = |job: &Job| {
        MotionCheckedProgram::new(post.as_ref(), &job.machine, &[], false)
            .unwrap()
            .with_axis_travel(&limits, &reference)
            .post_operation(&job.operations[0], std::slice::from_ref(&path), &job.tools)
    };
    let error = check(&job).unwrap_err();
    assert_eq!(
        error.downcast_ref::<AxisTravelViolation>().unwrap().axis,
        'X'
    );
    assert!(error
        .downcast_ref::<PostedMotionSite>()
        .unwrap()
        .block
        .starts_with("G03 "));
    job.machine.post_config.xy_arcs = false;
    check(&job).unwrap();
}

fn strip_seq(line: &str) -> &str {
    if let Some(rest) = line.strip_prefix('N') {
        if let Some((digits, tail)) = rest.split_once(' ') {
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return tail;
            }
        }
    }
    line
}

#[test]
fn circular_profile_both_directions_units_and_timing() {
    for &name in openmill_post::POST_PROCESSOR_NAMES {
        let is_fanuc_dialect = matches!(name, "Fanuc" | "Centroid");
        for cw in [true, false] {
            for units in [Units::Metric, Units::Imperial] {
                let (mut job, path) = circle(84, cw);
                job.machine.post_processor = name.into();
                job.machine.post_config.units = units;
                job.machine.post_config.xy_arcs = false;
                let old = post(&job, &path);
                job.machine.post_config.xy_arcs = true;
                let nc = post(&job, &path);
                let code = if cw { "G02 " } else { "G03 " };
                if is_fanuc_dialect {
                    assert!(
                        nc.contains("G17 G90 G94"),
                        "{name} {units:?} missing G17 G90 G94:\n{nc}"
                    );
                    assert!(
                        !nc.contains("G91.1"),
                        "{name} {units:?} must omit G91.1:\n{nc}"
                    );
                    for line in nc.lines() {
                        let body = strip_seq(line);
                        if body.starts_with("G0 ")
                            || body.starts_with("G1 ")
                            || body.starts_with("G02 ")
                            || body.starts_with("G03 ")
                            || body.starts_with("G17 ")
                        {
                            assert!(
                                line.starts_with('N'),
                                "{name} {units:?} block missing N-number: {line}"
                            );
                        }
                    }
                } else {
                    assert!(
                        nc.contains("G17 G90 G91.1 G94"),
                        "{name} {units:?} missing G17 G90 G91.1 G94:\n{nc}"
                    );
                }
                assert!(!nc.contains(if cw { "G03 " } else { "G02 " }));
                let arcs = nc.lines().filter(|s| strip_seq(s).starts_with(code)).count();
                assert!(arcs >= 4 && nc.len() < old.len() / 2, "{name} {nc}");
                // Independent reconstruction from the emitted decimal coordinates.
                let scale = if units == Units::Metric { 1. } else { 25.4 };
                let mut start = (13., -2.);
                for line in nc
                    .lines()
                    .map(strip_seq)
                    .filter(|s| s.starts_with(code) || s.starts_with("G1 "))
                {
                    let word = |key| {
                        line.split_whitespace()
                            .find_map(|s| s.strip_prefix(key))
                            .unwrap()
                            .parse::<f64>()
                            .unwrap()
                            * scale
                    };
                    let end = (word('X'), word('Y'));
                    if line.starts_with(code) {
                        let center = (start.0 + word('I'), start.1 + word('J'));
                        let r = word('I').hypot(word('J'));
                        assert!(((end.0 - center.0).hypot(end.1 - center.1) - r).abs() < 0.0001);
                        assert!(
                            (r - 10.).abs() + (center.0 - 3.).hypot(center.1 + 2.) < 0.01,
                            "{name} {units:?} {line} {center:?} {r}"
                        );
                        assert!((word('F') - 600.).abs() < 0.1);
                    }
                    start = end;
                }
                assert!((start.0 - 13.).hypot(start.1 + 2.) < 0.002);
                let processor = get_post(name);
                let (metrics, timeline) =
                    ProgramTimer::new(processor.as_ref(), &job.machine, false)
                        .unwrap()
                        .estimate_with_playback(
                            &job.operations[0],
                            std::slice::from_ref(&path),
                            &job.tools,
                        )
                        .unwrap();
                assert!((metrics.cut_distance_mm - (5. + TAU * 10.)).abs() < 0.02);
                assert!((metrics.cut_minutes - (5. / 100. + TAU * 10. / 600.)).abs() < 0.0001);
                assert!(timeline.seconds_at(0.15) > timeline.seconds_at(0.10));
                assert!(timeline.seconds_at(0.25) > timeline.seconds_at(0.15));
                assert_eq!(metrics.machining_passes, Some(1));
                if !cw && units == Units::Metric {
                    println!(
                        "{name}: {} -> {} bytes, G1 {} -> {}, arcs {arcs}",
                        old.len(),
                        nc.len(),
                        old.matches("G1 ").count(),
                        nc.matches("G1 ").count()
                    );
                }
            }
        }
    }
}

#[test]
fn fallback_for_coarse_polygon_helix_feed_boundaries_and_custom_commands() {
    use nalgebra::Unit;
    use openmill_post::requires_rotary;

    let (mut job, coarse) = circle(24, false);
    let linear = |s: String| assert!(!s.contains("G02 ") && !s.contains("G03 "));
    linear(post(&job, &coarse));
    let (_, mut helix) = circle(84, false);
    for (i, p) in helix.points.iter_mut().enumerate() {
        p.position.z -= i as f64 * 1e-6;
    }
    linear(post(&job, &helix));
    let (_, mut feeds) = circle(84, false);
    for (i, p) in feeds.points.iter_mut().enumerate().skip(1).take(85) {
        p.feed_rate += (i % 2) as f64;
    }
    linear(post(&job, &feeds));
    let (_, path) = circle(84, false);
    job.operations[0].params["tolerance_mm"] = serde_json::json!(0.001);
    linear(post(&job, &path));
    job.operations[0].params["tolerance_mm"] = serde_json::json!(0.01);
    job.operations[0].gcode_command = "G18".into();
    linear(post(&job, &path));
    job.operations[0].gcode_command.clear();

    // Tilted indexed rotary moves must fall back to G1 across all 5-axis posts.
    let (_, mut tilted) = circle(84, false);
    let tilted_axis = Unit::new_normalize(Vector3::new(0.0, 0.25, 1.0));
    for p in &mut tilted.points {
        p.orientation = tilted_axis;
    }
    for name in ["LinuxCNC", "FluidNC", "Fanuc", "Mach3", "Mach4", "Centroid"] {
        job.machine.post_processor = name.into();
        let processor = get_post(name);
        let rotary = requires_rotary(std::slice::from_ref(&tilted));
        assert!(rotary);
        let mut checked =
            MotionCheckedProgram::new(processor.as_ref(), &job.machine, &[], rotary).unwrap();
        let nc: String = checked
            .post_operation(&job.operations[0], std::slice::from_ref(&tilted), &job.tools)
            .unwrap()
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        linear(nc);
    }

    // Continuous 5-axis G93 inverse-time moves must also fall back to G1.
    let (_, mut continuous) = circle(84, false);
    for (i, p) in continuous.points.iter_mut().enumerate() {
        let tilt = 0.2 + 0.001 * i as f64;
        p.orientation = Unit::new_normalize(Vector3::new(0.0, tilt, 1.0));
    }
    job.machine.post_config.mach3_inverse_time = true;
    for name in ["LinuxCNC", "FluidNC", "Mach3", "Mach4", "Centroid"] {
        job.machine.post_processor = name.into();
        let processor = get_post(name);
        let mut checked =
            MotionCheckedProgram::new(processor.as_ref(), &job.machine, &[], true).unwrap();
        let nc: String = checked
            .post_operation(
                &job.operations[0],
                std::slice::from_ref(&continuous),
                &job.tools,
            )
            .unwrap()
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert!(nc.contains("G93"), "{name} should enter G93:\n{nc}");
        linear(nc);
    }
}
