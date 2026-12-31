//! Comparative Vectric Aspire 12 parity benchmarks and verification suite.
//!
//! Run with `-- --nocapture` to print measured comparative metrics:
//!   cargo test -p openmill-core --test aspire_parity_tests --locked -- --nocapture

use openmill_core::geometry2d::{Path2, Region2};
use openmill_core::kinematics::default_machines::default_trunnion_config;
use openmill_core::surface::contact::BottomProfile;
use openmill_core::toolpath::{MoveType, Toolpath};
use openmill_core::{
    apply_draft_angle, build_relief_machining_mask, drape_heightfield_onto_curved_surface,
    extract_relief_boundary_vectors, extrude_and_weave, invert_heightfield, offset_heightfield,
    position_relief_in_stock, sculpt_brush_ex, slice_heightfield_to_z_layers, tool_tip_z_on_heightfield,
    turn_spin_profile, two_rail_sweep, CombineMode, CurvedSubstrateKind, Heightfield,
    Profile2D, Profile2DParams, Profile2DSource, ProfileSide, ReliefBoundaryMode, ReliefComponent,
    ReliefDocument, ReliefFinishStrategy, ReliefFinishing, ReliefFinishingParams, ReliefProfile,
    ReliefRoughing, ReliefRoughingParams, ReliefRoughingPattern, ReliefSource, SculptBrushKind,
    TabConfig, TextureParams, TextureToolpath, TiltFade, Tool, ToolpathStrategy, WorkpieceModel,
};

struct PathStats {
    points: usize,
    cut_dist_mm: f64,
    lateral_cut_mm: f64,
    plunge_mm: f64,
    rapid_dist_mm: f64,
    retracts: usize,
}

fn measure_toolpath(tp: &Toolpath, rapid_z_thresh: f64) -> PathStats {
    let mut cut_dist_mm = 0.0;
    let mut lateral_cut_mm = 0.0;
    let mut plunge_mm = 0.0;
    let mut rapid_dist_mm = 0.0;
    let mut retracts = 0usize;
    for w in tp.points.windows(2) {
        let a = w[0].position;
        let b = w[1].position;
        let d = (b - a).norm();
        let dxy = (b.x - a.x).hypot(b.y - a.y);
        if matches!(w[1].move_type, MoveType::Rapid | MoveType::Retract) {
            rapid_dist_mm += d;
            if a.z < rapid_z_thresh - 1e-3 && b.z >= rapid_z_thresh - 1e-3 {
                retracts += 1;
            }
        } else {
            cut_dist_mm += d;
            if dxy <= 1e-4 && b.z < a.z {
                plunge_mm += d;
            } else {
                lateral_cut_mm += d;
            }
        }
    }
    PathStats {
        points: tp.points.len(),
        cut_dist_mm,
        lateral_cut_mm,
        plunge_mm,
        rapid_dist_mm,
        retracts,
    }
}

fn assert_no_gouge(hf: &Heightfield, tool: &Tool, tp: &Toolpath, allowance: f64, label: &str) {
    let profile = BottomProfile::from_tool(tool).unwrap();
    for pt in &tp.points {
        if pt.move_type == MoveType::Linear {
            let min_z = tool_tip_z_on_heightfield(hf, profile, pt.position.x, pt.position.y, allowance)
                .unwrap_or(f64::NEG_INFINITY);
            assert!(
                pt.position.z >= min_z - 1e-3,
                "{label}: gouge at ({:.2}, {:.2}): z={:.4} < min={:.4}",
                pt.position.x,
                pt.position.y,
                pt.position.z,
                min_z
            );
        }
    }
}

/// 80×80 mm medallion with wide flat zero-plane border, dome body, and sharp carved groove cross.
fn medallion_heightfield() -> Heightfield {
    let cols = 81usize;
    let rows = 81usize;
    let mut z = vec![0.0_f64; cols * rows];
    for r in 0..rows {
        let y = r as f64 - 40.0;
        for c in 0..cols {
            let x = c as f64 - 40.0;
            let rad = x.hypot(y);
            if rad <= 26.0 {
                let dome = 8.0 * (1.0 - (rad / 26.0).powi(2)).sqrt();
                // Narrow crisp cross grooves to trigger Rest Machining contrast
                let g1 = if x.abs() < 1.8 && y.abs() < 18.0 {
                    3.2 * (1.0 - (x.abs() / 1.8))
                } else {
                    0.0
                };
                let g2 = if y.abs() < 1.8 && x.abs() < 18.0 {
                    3.2 * (1.0 - (y.abs() / 1.8))
                } else {
                    0.0
                };
                z[r * cols + c] = (dome - g1.max(g2)).max(0.0);
            }
        }
    }
    Heightfield {
        cols,
        rows,
        origin: [-40.0, -40.0],
        pixel_size_mm: 1.0,
        z,
    }
}

fn rect_region(x0: f64, y0: f64, w: f64, h: f64) -> Region2 {
    let p = Path2::rectangle(x0, y0, w, h)
        .unwrap()
        .flatten(0.05, Default::default())
        .unwrap();
    Region2::new(vec![p], 0.05).unwrap()
}

#[test]
fn aspire_roughing_four_way_benchmark() {
    let hf = medallion_heightfield();
    let mesh = hf.to_tri_mesh(-2.0).unwrap();
    let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
    let tool = Tool::flat_end(1, "Flat 6mm", 6.0, 22.0);
    let machine = default_trunnion_config();
    let safe_z = 25.0;

    println!("\n=== ASPIRE ROUGHING 4-WAY BENCHMARK (80x80x8 mm Medallion, Flat Ø6) ===");
    for pattern in [
        ReliefRoughingPattern::ZLevelOffset,
        ReliefRoughingPattern::ThreeDRaster,
        ReliefRoughingPattern::SmartRaster,
        ReliefRoughingPattern::LegacyRaster,
    ] {
        let tp = ReliefRoughing {
            heightfield: hf.clone(),
            boundary: None,
        }
        .generate(
            &model,
            &tool,
            &machine,
            &ReliefRoughingParams {
                step_over: 2.5,
                step_down: 2.5,
                stock_to_leave: 0.5,
                sample_step_mm: 1.0,
                safe_z,
                pattern,
                ..Default::default()
            },
        )
        .unwrap()
        .remove(0);

        assert_no_gouge(&hf, &tool, &tp, 0.5, &format!("{pattern:?}"));
        let st = measure_toolpath(&tp, safe_z - 0.5);
        assert!(st.points > 20, "{pattern:?} too few points");
        println!(
            "  {pattern:14?} | pts={:5} | cut={:7.1} mm | rapid={:7.1} mm | retracts={:3}",
            st.points, st.cut_dist_mm, st.rapid_dist_mm, st.retracts
        );
    }
}

#[test]
fn aspire_finishing_raster_vs_offset_and_retract() {
    let hf = medallion_heightfield();
    let mesh = hf.to_tri_mesh(-2.0).unwrap();
    let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
    let tool = Tool::ball_end(2, "Ball 2mm", 2.0, 14.0);
    let machine = default_trunnion_config();
    let safe_z = 25.0;

    println!("\n=== ASPIRE FINISHING STRATEGIES BENCHMARK (Ball Ø2, stepover 1.0 mm) ===");
    let configs = [
        ("Raster ZigZag", ReliefFinishStrategy::Raster, false, 0.0),
        ("Raster OneWay", ReliefFinishStrategy::Raster, true, 0.0),
        ("Raster Retract", ReliefFinishStrategy::Raster, false, 1.5),
        ("Offset Climb", ReliefFinishStrategy::OffsetClimb, false, 0.0),
        ("Offset Conv.", ReliefFinishStrategy::OffsetConventional, false, 1.0),
    ];
    for (name, strategy, one_way, retract) in configs {
        let tp = ReliefFinishing {
            heightfield: hf.clone(),
            boundary: None,
            previous_tool: None,
        }
        .generate(
            &model,
            &tool,
            &machine,
            &ReliefFinishingParams {
                step_over: 1.0,
                sample_step_mm: 0.8,
                safe_z,
                strategy,
                one_way_raster: one_way,
                stepover_retract_mm: retract,
                ..Default::default()
            },
        )
        .unwrap()
        .remove(0);

        assert_no_gouge(&hf, &tool, &tp, 0.0, name);
        let st = measure_toolpath(&tp, safe_z - 0.5);
        assert!(st.points > 100, "{name}: too few points {}", st.points);
        println!(
            "  {name:15} | pts={:5} | cut={:7.1} mm | rapid={:7.1} mm | retracts={:3}",
            st.points, st.cut_dist_mm, st.rapid_dist_mm, st.retracts
        );
    }
}

#[test]
fn aspire_rest_machining_benchmark() {
    let hf = medallion_heightfield();
    let mesh = hf.to_tri_mesh(-2.0).unwrap();
    let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
    let prev_tool = Tool::ball_end(1, "Ball 4mm", 4.0, 18.0);
    let detail_tool = Tool::tapered_ball_nose(2, "TBN R0.25", 0.25, 5.0, 22.0);
    let machine = default_trunnion_config();
    let safe_z = 25.0;

    let full_tp = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &detail_tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 0.8,
            sample_step_mm: 0.6,
            safe_z,
            boundary_mode: ReliefBoundaryMode::ModelBoundary,
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    let rest_tp = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: None,
        previous_tool: Some(prev_tool.clone()),
    }
    .generate(
        &model,
        &detail_tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 0.8,
            sample_step_mm: 0.6,
            safe_z,
            boundary_mode: ReliefBoundaryMode::ModelBoundary,
            rest_threshold_mm: 0.20,
            rest_margin_mm: 0.8,
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    let rest_offset_tp = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: None,
        previous_tool: Some(prev_tool),
    }
    .generate(
        &model,
        &detail_tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 0.8,
            sample_step_mm: 0.6,
            safe_z,
            strategy: ReliefFinishStrategy::OffsetClimb,
            boundary_mode: ReliefBoundaryMode::ModelBoundary,
            rest_threshold_mm: 0.20,
            rest_margin_mm: 0.8,
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    assert_no_gouge(&hf, &detail_tool, &rest_tp, 0.0, "Rest Machining Raster");
    assert_no_gouge(&hf, &detail_tool, &rest_offset_tp, 0.0, "Rest Machining OffsetClimb");
    let st_full = measure_toolpath(&full_tp, safe_z - 0.5);
    let st_rest = measure_toolpath(&rest_tp, safe_z - 0.5);
    let st_rest_off = measure_toolpath(&rest_offset_tp, safe_z - 0.5);
    let lateral_reduction_pct = (1.0 - st_rest.lateral_cut_mm / st_full.lateral_cut_mm) * 100.0;
    let offset_reduction_pct = (1.0 - st_rest_off.lateral_cut_mm / st_full.lateral_cut_mm) * 100.0;
    println!("\n=== ASPIRE REST MACHINING BENCHMARK (Ball Ø4 -> TBN R0.25) ===");
    println!(
        "  Full Model Fin  | pts={:5} | lat_cut={:7.1} mm | plunge={:6.1} mm | rapid={:7.1} mm | retracts={:3}",
        st_full.points, st_full.lateral_cut_mm, st_full.plunge_mm, st_full.rapid_dist_mm, st_full.retracts
    );
    println!(
        "  Rest (Raster)   | pts={:5} | lat_cut={:7.1} mm | plunge={:6.1} mm | rapid={:7.1} mm | retracts={:3} ({lateral_reduction_pct:.1}% lateral cut saved)",
        st_rest.points, st_rest.lateral_cut_mm, st_rest.plunge_mm, st_rest.rapid_dist_mm, st_rest.retracts
    );
    println!(
        "  Rest (OffsetCl) | pts={:5} | lat_cut={:7.1} mm | plunge={:6.1} mm | rapid={:7.1} mm | retracts={:3} ({offset_reduction_pct:.1}% lateral cut saved)",
        st_rest_off.points, st_rest_off.lateral_cut_mm, st_rest_off.plunge_mm, st_rest_off.rapid_dist_mm, st_rest_off.retracts
    );
    let _ = (st_full.cut_dist_mm, st_rest.cut_dist_mm, st_rest_off.cut_dist_mm);
    assert!(
        lateral_reduction_pct >= 30.0,
        "Expected >= 30% lateral cut distance reduction in rest machining (Raster), got {lateral_reduction_pct:.1}%"
    );
    assert!(
        offset_reduction_pct >= 30.0,
        "Expected >= 30% lateral cut distance reduction in rest machining (OffsetClimb), got {offset_reduction_pct:.1}%"
    );
    assert!(
        st_rest.retracts < 90,
        "Expected NN rest-raster ordering to keep retracts < 90 (was 146 before optimization), got {}",
        st_rest.retracts
    );
    // Verify Rest Machining still enters the crisp center groove
    assert!(rest_tp
        .points
        .iter()
        .any(|p| p.move_type == MoveType::Linear && p.position.x.abs() < 3.0 && p.position.y.abs() < 3.0));
}

#[test]
fn aspire_rest_identical_tool_rejected_and_flat_boundary_empty() {
    let hf = medallion_heightfield();
    let mesh = hf.to_tri_mesh(-2.0).unwrap();
    let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
    let ball2 = Tool::ball_end(2, "Ball 2mm", 2.0, 14.0);
    let machine = default_trunnion_config();

    let err = ReliefFinishing {
        heightfield: hf,
        boundary: None,
        previous_tool: Some(ball2.clone()),
    }
    .generate(
        &model,
        &ball2,
        &machine,
        &ReliefFinishingParams {
            step_over: 1.0,
            sample_step_mm: 0.8,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.to_lowercase().contains("identical") || err.to_lowercase().contains("larger"),
        "Expected clear error when previous_tool == finishing tool, got: {err}"
    );

    let flat = Heightfield {
        cols: 20,
        rows: 20,
        origin: [0.0, 0.0],
        pixel_size_mm: 1.0,
        z: vec![0.0; 400],
    };
    let loops = extract_relief_boundary_vectors(&flat, 0.1, 0.2).unwrap();
    assert!(loops.is_empty(), "Expected no boundary vectors on a flat heightfield, got {}", loops.len());
}

#[test]
fn aspire_machining_limit_boundaries_and_offset() {
    let hf = medallion_heightfield();
    let mesh = hf.to_tri_mesh(-2.0).unwrap();
    let model = WorkpieceModel::with_uniform_stock(mesh, 2.0);
    let tool = Tool::ball_end(1, "Ball 2mm", 2.0, 14.0);
    let machine = default_trunnion_config();

    let mat_tp = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 2.0,
            sample_step_mm: 1.0,
            boundary_mode: ReliefBoundaryMode::MaterialBoundary,
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    let mod_tp = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 2.0,
            sample_step_mm: 1.0,
            boundary_mode: ReliefBoundaryMode::ModelBoundary,
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    let mod_off_tp = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 2.0,
            sample_step_mm: 1.0,
            boundary_mode: ReliefBoundaryMode::ModelBoundary,
            boundary_offset_mm: 4.0,
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    let vec_reg = rect_region(-15.0, -15.0, 30.0, 30.0);
    let vec_tp = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: Some(vec_reg),
        previous_tool: None,
    }
    .generate(
        &model,
        &tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 2.0,
            sample_step_mm: 1.0,
            boundary_mode: ReliefBoundaryMode::SelectedVectors,
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    println!("\n=== ASPIRE MACHINING LIMIT BOUNDARIES ===");
    println!(
        "  Material={:4} pts | Model={:4} pts | Model+4mm={:4} pts | SelectedVec={:4} pts",
        mat_tp.points.len(),
        mod_tp.points.len(),
        mod_off_tp.points.len(),
        vec_tp.points.len()
    );
    assert!(
        mod_tp.points.len() < mat_tp.points.len() * 4 / 5,
        "ModelBoundary should trim >20% empty border"
    );
    let max_x_mod = mod_tp.points.iter().map(|p| p.position.x).fold(f64::NEG_INFINITY, f64::max);
    let max_x_off = mod_off_tp.points.iter().map(|p| p.position.x).fold(f64::NEG_INFINITY, f64::max);
    assert!(max_x_off > max_x_mod + 1.5, "boundary_offset_mm=+4 should expand XY reach");
    assert!(
        vec_tp
            .points
            .iter()
            .filter(|p| p.move_type == MoveType::Linear)
            .all(|p| p.position.x.abs() <= 16.0 && p.position.y.abs() <= 16.0)
    );

    // Mask check
    let m_in = build_relief_machining_mask(&hf, None, ReliefBoundaryMode::ModelBoundary, -3.0).unwrap();
    let m_out = build_relief_machining_mask(&hf, None, ReliefBoundaryMode::ModelBoundary, 3.0).unwrap();
    assert!(m_out.iter().filter(|&&b| b).count() > m_in.iter().filter(|&&b| b).count());
}

#[test]
fn aspire_relief_modeling_and_sculpting_parity() {
    // ZeroPlane + CombineModes + TiltFade
    let mut doc = ReliefDocument {
        width_mm: 40.0,
        height_mm: 40.0,
        origin: [-20.0, -20.0],
        pixel_size_mm: 1.0,
        components: Vec::new(),
    };
    doc.add_zero_plane(2.0).unwrap();
    doc.components.push(ReliefComponent {
        id: "c1".into(),
        name: "Dome".into(),
        enabled: true,
        combine: CombineMode::Add,
        source: ReliefSource::VectorShape {
            vector_ids: vec![],
            profile: ReliefProfile::Dome { angle_deg: 45.0 },
            height_mm: 5.0,
            base_height_mm: 0.0,
            smooth_radius_mm: 0.0,
        },
        tilt_fade: TiltFade {
            tilt_x_deg: 2.0,
            tilt_y_deg: 0.0,
            fade_strength: 0.2,
            fade_angle_deg: 0.0,
        },
        z_scale: 1.0,
    });
    let mut hf = medallion_heightfield();
    let (orig_min, orig_max) = hf.z_range();

    // Invert Z
    invert_heightfield(&mut hf).unwrap();
    let (inv_min, inv_max) = hf.z_range();
    assert!((inv_min - orig_min).abs() < 1e-6 && (inv_max - orig_max).abs() < 1e-6);
    invert_heightfield(&mut hf).unwrap();

    // Position in Material
    position_relief_in_stock(&mut hf, 20.0, 2.0, Some(10.0)).unwrap();
    let (pmin, pmax) = hf.z_range();
    assert!((pmax - 18.0).abs() < 1e-6 && (pmin - 8.0).abs() < 1e-6);

    // Extract closed silhouette boundary vector
    let boundary_paths = extract_relief_boundary_vectors(&hf, 8.2, 0.2).unwrap();
    assert!(!boundary_paths.is_empty(), "should extract closed medallion outline");
    assert!(boundary_paths.iter().all(|p| p.closed));

    // Sculpting: Smudge + Preserve Zero Plane
    let mut sculpt_hf = medallion_heightfield();
    let modified = sculpt_brush_ex(
        &mut sculpt_hf,
        SculptBrushKind::Smudge,
        [2.0, 0.0],
        Some([0.0, 0.0]),
        8.0,
        0.8,
        true,
    )
    .unwrap();
    assert!(modified > 0);
    // Border zero-plane corner must remain locked at 0.0
    assert!(sculpt_hf.z[0].abs() < 1e-9);

    // Two-rail sweep, Extrude & Weave, Turn/Spin, Draft, Offset, Slice, Curved Draping
    let swept = two_rail_sweep(
        &[[0.0, 0.0], [20.0, 0.0]],
        &[[0.0, 10.0], [20.0, 10.0]],
        &[(0.0, 0.0), (0.5, 4.0), (1.0, 0.0)],
        true,
        [0.0, 0.0],
        20.0,
        10.0,
        1.0,
    )
    .unwrap();
    assert!(swept.z_range().1 > 2.0);
    let _ = extrude_and_weave(
        &[[0.0, 5.0], [20.0, 5.0]],
        &[(0.0, 0.0), (0.5, 2.0), (1.0, 0.0)],
        2.0,
        0.5,
        2.0,
        [0.0, 0.0],
        20.0,
        10.0,
        1.0,
    )
    .unwrap();
    let _ = turn_spin_profile([0.0, 0.0], &[(0.0, 4.0), (8.0, 0.0)], [-10.0, -10.0], 20.0, 20.0, 1.0).unwrap();
    let mut mod_hf = swept;
    apply_draft_angle(&mut mod_hf, 30.0, 2).unwrap();
    offset_heightfield(&mut mod_hf, 0.5).unwrap();
    let slices = slice_heightfield_to_z_layers(&mod_hf, 2.0, 0.0).unwrap();
    assert!(!slices.is_empty());
    let draped = drape_heightfield_onto_curved_surface(&hf, CurvedSubstrateKind::Dome { radius_mm: 180.0 }).unwrap();
    assert!(draped.z_range().1 > hf.z_range().1 - 5.0);
}

#[test]
fn aspire_texture_toolpath_determinism_and_clipping() {
    let hf = medallion_heightfield();
    let model = WorkpieceModel::with_uniform_stock(hf.to_tri_mesh(-2.0).unwrap(), 2.0);
    let ball = Tool::ball_end(1, "Ball 3mm", 3.0, 14.0);
    let machine = default_trunnion_config();
    let boundary = rect_region(-25.0, -25.0, 50.0, 50.0);

    let params = TextureParams {
        surface_z: 0.0,
        max_cut_depth_mm: 2.0,
        step_over_mm: 3.0,
        max_cut_length_mm: 16.0,
        seed: 777,
        ..Default::default()
    };
    let tp1 = TextureToolpath { boundary: Some(boundary.clone()) }
        .generate(&model, &ball, &machine, &params)
        .unwrap()
        .remove(0);
    let tp2 = TextureToolpath { boundary: Some(boundary) }
        .generate(&model, &ball, &machine, &params)
        .unwrap()
        .remove(0);
    assert_eq!(tp1.points.len(), tp2.points.len(), "Texture must be deterministic");
    for pt in &tp1.points {
        if matches!(pt.move_type, MoveType::Linear | MoveType::LeadIn) {
            assert!(pt.position.z >= -2.0 - 1e-6 && pt.position.z <= 0.0 + 1e-6);
            assert!(pt.position.x.abs() <= 25.01 && pt.position.y.abs() <= 25.01);
        }
    }
    println!(
        "\n=== ASPIRE TEXTURE TOOLPATH ===\n  Deterministic seed=777 | points={} | passes={}",
        tp1.points.len(),
        tp1.machining_passes().map_or(0, |p| p.len())
    );
}

#[test]
fn aspire_3d_ramped_tabs_on_profile_2d() {
    let hf = medallion_heightfield();
    let model = WorkpieceModel::with_uniform_stock(hf.to_tri_mesh(-2.0).unwrap(), 2.0);
    let flat = Tool::flat_end(1, "Flat 4mm", 4.0, 18.0);
    let machine = default_trunnion_config();
    let reg = rect_region(-20.0, -20.0, 40.0, 40.0);

    let tp = Profile2D {
        source: Profile2DSource::Region(reg),
    }
    .generate(
        &model,
        &flat,
        &machine,
        &Profile2DParams {
            side: ProfileSide::Outside,
            start_z: 0.0,
            cut_depth_mm: 6.0,
            step_down_mm: 6.0,
            tabs: Some(TabConfig {
                count: 4,
                width_mm: 6.0,
                height_mm: 2.0,
                three_d_tabs: true,
            }),
            ..Default::default()
        },
    )
    .unwrap()
    .remove(0);

    // 3D ramped tabs must contain sloped moves moving simultaneously in XY and Z over the tab peak (-4.0 mm)
    let mut ramped_count = 0usize;
    let mut peak_hits = 0usize;
    for w in tp.points.windows(2) {
        let a = w[0].position;
        let b = w[1].position;
        let dxy = (b.x - a.x).hypot(b.y - a.y);
        let dz = (b.z - a.z).abs();
        if w[1].move_type == MoveType::Linear && dxy > 0.2 && dz > 0.2 && a.z <= -3.5 && b.z <= -3.5 {
            ramped_count += 1;
        }
        if (b.z - (-4.0)).abs() < 1e-4 {
            peak_hits += 1;
        }
    }
    assert!(ramped_count >= 8, "Expected >=8 sloped 3D tab moves (4 tabs × up/down), got {ramped_count}");
    assert!(peak_hits >= 4, "Expected >=4 tab peaks at Z=-4.0 mm, got {peak_hits}");
    println!("\n=== ASPIRE 3D RAMPED TABS ===\n  sloped_moves={ramped_count} | peaks={peak_hits}");
}
