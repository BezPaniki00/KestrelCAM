//! End-to-end verification of 2D Profile (with holding tabs and ramping) and
//! 2D Pocket (offset + raster with protected islands) across all 6 CNC
//! post-processors in both Metric and Imperial units.

use openmill_core::*;
use openmill_post::{get_post, POST_PROCESSOR_NAMES};

fn test_model() -> WorkpieceModel {
    let mut model = import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
        "../../openmill-core/tests/fixtures/box_mm.stl"
    )))
    .unwrap();
    model.stock = StockShape::BoundingBox {
        margin: nalgebra::Vector3::zeros(),
    };
    model
}

fn verify_posted_coordinates(
    op: &Operation,
    paths: &[Toolpath],
    job: &mut Job,
) {
    let issues = verify_job(paths, &job.machine, &job.tools, None);
    assert!(
        !has_errors(&issues),
        "verifier errors: {:?}",
        issues.iter().take(5).collect::<Vec<_>>()
    );
    for units in [Units::Metric, Units::Imperial] {
        job.machine.post_config.units = units;
        let scale = if units == Units::Metric { 1.0 } else { 25.4 };
        for name in POST_PROCESSOR_NAMES {
            let post = get_post(name);
            let output = openmill_post::post_operation(
                post.as_ref(),
                op,
                paths,
                &job.tools,
                &job.machine,
                &mut None,
            )
            .unwrap_or_else(|e| panic!("{name} ({units:?}) failed: {e:#}"));
            let mut verified_lines = 0usize;
            for (line, source) in output {
                if let Some(source) = source {
                    let expected = &paths[source.path_index].points[source.point_index];
                    for (axis, prefix) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                        if let Some(word) =
                            line.split_whitespace().find(|w| w.starts_with(prefix))
                        {
                            let actual = word[1..].parse::<f64>().unwrap() * scale;
                            assert!(
                                (actual - expected.position[axis]).abs() <= 0.002,
                                "{name} ({units:?}) {prefix} mismatch: expected {}, got {actual} in `{line}`",
                                expected.position[axis]
                            );
                        }
                    }
                    verified_lines += 1;
                }
            }
            assert!(verified_lines > 5, "{name} emitted too few motion lines");
        }
    }
}

#[test]
fn profile_2d_with_tabs_and_ramping_verifies_across_all_six_posts() {
    let model = test_model();
    let tool = Tool::flat_end(4, "4mm endmill", 4.0, 12.0);
    let mut job = Job::default();
    job.tools = vec![tool.clone()];
    job.machine.travel_limits.z = (-200.0, 200.0);
    let id = job.vectors.add(
        "plate",
        vec![geometry2d::Path2::rectangle(5.0, 5.0, 30.0, 20.0).unwrap()],
    );
    let params = Profile2DParams {
        vector_ids: vec![id],
        side: ProfileSide::Outside,
        start_z: 5.0,
        cut_depth_mm: 5.0,
        step_down_mm: 2.5,
        ramp_length_mm: 6.0,
        tabs: Some(TabConfig {
            count: 4,
            width_mm: 3.0,
            height_mm: 1.2,
            three_d_tabs: false,
        }),
        feed_rate: 500.0,
        plunge_rate: 120.0,
        ..Default::default()
    };
    let region = job.vectors.region(&params.vector_ids).unwrap();
    let paths = Profile2D {
        source: Profile2DSource::Region(region),
    }
    .generate(&model, &tool, &job.machine, &params)
    .unwrap();
    assert_eq!(paths.len(), 1);
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Outer cutout",
        "tool_id": 4,
        "strategy": "2D Profile",
        "params": params,
        "spindle_speed": 12000.0,
        "feed_rate": 500.0,
        "plunge_rate": 120.0,
        "enabled": true
    }))
    .unwrap();
    verify_posted_coordinates(&op, &paths, &mut job);
}

#[test]
fn pocket_2d_with_island_verifies_across_all_six_posts() {
    let model = test_model();
    let tool = Tool::flat_end(5, "3mm endmill", 3.0, 12.0);
    let mut job = Job::default();
    job.tools = vec![tool.clone()];
    job.machine.travel_limits.z = (-200.0, 200.0);
    let id = job.vectors.add(
        "pocket_with_island",
        vec![
            geometry2d::Path2::rectangle(0.0, 0.0, 24.0, 24.0).unwrap(),
            geometry2d::Path2::rectangle(9.0, 9.0, 6.0, 6.0).unwrap(),
        ],
    );
    for pattern in [Pocket2DPattern::Offset, Pocket2DPattern::Raster] {
        let params = Pocket2DParams {
            vector_ids: vec![id.clone()],
            pattern,
            start_z: 5.0,
            cut_depth_mm: 2.0,
            step_down_mm: 1.0,
            stepover_ratio: 0.5,
            raster_angle_deg: 30.0,
            feed_rate: 450.0,
            plunge_rate: 110.0,
            ..Default::default()
        };
        let region = job.vectors.region(&params.vector_ids).unwrap();
        let paths = Pocket2D { region }
            .generate(&model, &tool, &job.machine, &params)
            .unwrap();
        assert!(!paths.is_empty());
        let op: Operation = serde_json::from_value(serde_json::json!({
            "name": "Pocket with island",
            "tool_id": 5,
            "strategy": "2D Pocket",
            "params": params,
            "spindle_speed": 11000.0,
            "feed_rate": 450.0,
            "plunge_rate": 110.0,
            "enabled": true
        }))
        .unwrap();
        verify_posted_coordinates(&op, &paths, &mut job);
    }
}
