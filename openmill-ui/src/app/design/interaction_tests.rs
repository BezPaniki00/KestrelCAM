//! Exercise the real canvas, including egui hit testing and pointer capture.
//! No window, GPU, global autosave or access to the user's projects.
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2};
use openmill_core::geometry2d::Guide;

#[test]
fn multicolor_selection_keeps_layer_rgb_and_adds_a_highlight() {
    for rgb in [egui::Color32::RED, egui::Color32::BLUE, egui::Color32::BLACK] {
        let (outer, inner) = contour_strokes(true, Some(rgb));
        assert_eq!(inner.color, rgb);
        assert!(outer.unwrap().width > inner.width);
        let (normal, line) = contour_strokes(false, Some(rgb));
        assert!(normal.is_none());
        assert_eq!(line.color, rgb);
    }
    assert_eq!(contour_strokes(true, None).1.color, crate::app::theme::ACCENT_YELLOW);
}

struct Canvas {
    ctx: egui::Context,
    app: OpenMillApp,
    centre: Pos2,
    labels: Vec<(String, Pos2)>,
}

impl Canvas {
    fn new() -> Self {
        let mut app = OpenMillApp::initial_state(None, None);
        let id = app.job.vectors.add(
            "CAD",
            vec![
                Path2::polyline(vec![[0., 0.], [4., -3.], [4., -28.4]], false).unwrap(),
                Path2::ellipse([10., -10.], [2., 1.]),
            ],
        );
        app.job.vectors.entities[0].transform = Affine2::rotate(90.);
        app.design.selected = vec![id];
        app.design.fit = false;
        app.history.reset(&app.job);
        let mut canvas = Self {
            ctx: egui::Context::default(),
            app,
            centre: Pos2::ZERO,
            labels: Vec::new(),
        };
        canvas.frame(vec![], false);
        canvas
    }

    fn frame(&mut self, events: Vec<Event>, alt: bool) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(900., 600.),
            )),
            events,
            modifiers: Modifiers {
                alt,
                ..Default::default()
            },
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.centre = ui.available_rect_before_wrap().center();
                self.app.design_canvas(ui);
            });
        });
        self.labels = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                }
                _ => None,
            })
            .collect();
        self.app.history.frame(&self.app.job);
    }

    fn gesture(&mut self, from: [f32; 2], to: [f32; 2], alt: bool) {
        let screen = |[x, y]: [f32; 2]| self.centre + egui::vec2(x, -y) * 10.;
        let (a, b) = (screen(from), screen(to));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers {
                alt,
                ..Default::default()
            },
        };
        self.frame(vec![Event::PointerMoved(a)], alt);
        self.frame(vec![button(a, true)], alt);
        if a != b {
            self.frame(vec![Event::PointerMoved(b)], alt);
        }
        self.frame(vec![button(b, false)], alt);
    }
    fn click(&mut self, p: [f32; 2], alt: bool) {
        self.gesture(p, p, alt);
    }
}

#[test]
fn click_to_trim_operates_in_world_space_and_preserves_cutters() {
    let mut c = Canvas::new();
    let doc = &mut c.app.job.vectors;
    let first = doc.entities[0].paths.clone();
    let cutter = Path2::rectangle(8., 2., 4., 4.).unwrap();
    let id = doc.add("mask", vec![cutter.clone()]);
    c.app.design.selected.push(id);
    c.app.design.strokes.trimming = true;
    c.app.history.reset(&c.app.job);
    c.click([10., 4.], false);
    let e = &c.app.job.vectors.entities[0];
    assert_eq!(e.paths.len(), 3);
    let p = e.transform.apply(e.paths[0].end());
    assert!((p[0] - 8.).hypot(p[1] - 4.) < 1e-10);
    assert_eq!(c.app.job.vectors.entities[1].paths, vec![cutter]);
    assert!(c.app.history.undo(&mut c.app.job));
    assert_eq!(c.app.job.vectors.entities[0].paths, first);
}

#[test]
fn drag_selects_whole_objects_but_skips_hidden_layers() {
    let mut c = Canvas::new();
    c.app.design.selected.clear();
    let id = c
        .app
        .job
        .vectors
        .add("inside", vec![Path2::rectangle(-9., -9., 2., 2.).unwrap()]);
    c.gesture([-10., -10.], [-5., -5.], false);
    assert_eq!(c.app.design.selected, vec![id]);
    c.app.job.vectors.layers[0].visible = false;
    c.gesture([-10., -10.], [-5., -5.], false);
    assert!(c.app.design.selected.is_empty());
}

#[test]
fn freehand_stroke_is_captured_without_snapping_and_cannot_bridge_two_gestures() {
    let mut c = Canvas::new();
    c.app.design.drawing = Some(vec![]);
    c.app.design.draft.freehand = true;
    c.gesture([0.3, 0.2], [3., 5.], false);
    c.gesture([5., 5.], [7., 6.], false);
    let points = c.app.design.drawing.as_ref().unwrap();
    assert_eq!(points.len(), 2);
    assert!((points[0][0] - 0.3).abs() < 0.001);
    assert_eq!(points[1], [3., 5.]);
    assert_eq!(c.app.job.vectors.entities.len(), 1);
}

#[test]
fn canvas_snaps_measurement_draws_free_with_alt_and_roundtrips_omp() {
    let mut c = Canvas::new();
    c.app.design.measure = Some(Default::default());
    c.click([0.3, 0.2], false);
    c.click([3.2, 4.2], false);
    assert!(c
        .app
        .design
        .measure
        .as_ref()
        .unwrap()
        .readout(None, false)
        .unwrap()
        .starts_with("5.000 mm"));
    c.click([3.2, 4.2], false);
    c.click([28.1, 4.1], false);
    assert!(c
        .app
        .design
        .measure
        .as_ref()
        .unwrap()
        .readout(None, true)
        .unwrap()
        .starts_with("1.00000 in"));
    c.app.design.measure = None;
    c.app.design.drawing = Some(vec![]);
    c.app.job.vectors.guides.push(Guide {
        vertical: true,
        position_mm: 6.25,
    });
    c.click([0.2, 0.3], false);
    c.click([0.2, 0.3], true);
    c.click([6.5, 2.], false);
    let points = c.app.design.drawing.take().unwrap();
    assert_eq!(points, vec![[0., 0.], [0.2, 0.3], [6.25, 2.]]);
    c.app
        .add_design_paths("line", vec![Path2::polyline(points, false).unwrap()])
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("canvas.omp");
    crate::bundle::save_bundle(&path, &c.app.job, None).unwrap();
    let restored = crate::bundle::load_bundle(&path).unwrap().job;
    assert_eq!(restored.vectors.entities.len(), 2);
    assert!(matches!(
        restored.vectors.entities[0].paths[1].segments[0],
        Curve2::Arc { .. }
    ));
    assert_eq!(
        restored.vectors.entities[1].paths,
        c.app.job.vectors.entities[1].paths
    );
}

#[test]
fn node_menu_splits_the_original_ellipse_and_undo_restores_it() {
    let mut c = Canvas::new();
    c.app.design.edit_nodes = true;
    c.app.lang = theme::Lang::Pl;
    c.frame(vec![], false);
    let click = |canvas: &mut Canvas, pos, button| {
        canvas.frame(vec![Event::PointerMoved(pos)], false);
        for pressed in [true, false] {
            canvas.frame(
                vec![Event::PointerButton {
                    pos,
                    pressed,
                    button,
                    modifiers: Default::default(),
                }],
                false,
            );
        }
        canvas.frame(vec![], false);
    };
    let seam = c.centre + egui::vec2(100., -120.);
    click(&mut c, seam, PointerButton::Secondary);
    let item = c
        .labels
        .iter()
        .find(|(s, _)| s.starts_with("Podziel następny"))
        .unwrap_or_else(|| panic!("Missing node command: {:?}", c.labels))
        .1;
    click(&mut c, item, PointerButton::Primary);
    let split = &c.app.job.vectors.entities[0].paths[1];
    assert_eq!(split.node_count(), 2);
    assert!(split
        .segments
        .iter()
        .all(|s| matches!(s, Curve2::Arc { .. })));
    assert!(c.app.history.undo(&mut c.app.job));
    assert_eq!(c.app.job.vectors.entities[0].paths[1].node_count(), 1);
}

#[test]
fn drag_finishing_within_one_frame_moves_arc_to_guide() {
    for split in 1..=4 {
        drag_with_frame_boundary(split);
    }
}

fn drag_with_frame_boundary(split: usize) {
    let mut c = Canvas::new();
    c.app.design.edit_nodes = true;
    c.app.job.vectors.guides.push(Guide {
        vertical: false,
        position_mm: 10.,
    });
    c.frame(vec![], false);
    // The local ellipse starts at [12,-10], or [10,12] after rotation.
    let a = c.centre + egui::vec2(100., -120.);
    let b = c.centre + egui::vec2(150., -102.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Default::default(),
    };
    let mut events = vec![
        Event::PointerMoved(a),
        button(a, true),
        Event::PointerMoved(b),
        button(b, false),
    ];
    let remaining = events.split_off(split);
    c.frame(events, false);
    c.frame(remaining, false);
    let e = &c.app.job.vectors.entities[0];
    let moved = e.transform.apply(e.paths[1].start);
    assert!(
        (moved[0] - 15.).abs() < 1e-10 && (moved[1] - 10.).abs() < 1e-10,
        "split after event {split}, got {moved:?}"
    );
}

#[test]
fn rotated_drag_respects_layer_lock_and_undo() {
    let mut c = Canvas::new();
    c.app.design.edit_nodes = true;
    c.frame(vec![], false);
    let start = |c: &Canvas| {
        let e = &c.app.job.vectors.entities[0];
        e.transform.apply(e.paths[0].start)
    };
    let original = c.app.job.vectors.entities[0].transform;
    c.gesture([0., 0.], [2., 1.], false);
    assert_eq!(start(&c), [2., 1.]);
    c.app.step_history(false);
    assert_eq!(start(&c), [0., 0.]);
    assert_eq!(c.app.job.vectors.entities[0].transform, original);
    c.app.step_history(true);
    assert_eq!(start(&c), [2., 1.]);
    c.app.job.vectors.layers[0].locked = true;
    c.frame(vec![], false);
    c.gesture([2., 1.], [5., 7.], false);
    assert_eq!(start(&c), [2., 1.]);
    assert!(c
        .app
        .add_design_paths("blocked", vec![Path2::ellipse([0., 0.], [2., 1.])])
        .is_err());
    assert_eq!(c.app.job.vectors.entities.len(), 1);
}

#[test]
fn clipart_and_layer_color_roundtrip_and_export_svg() {
    use openmill_core::geometry2d::export::DrawingFormat;
    let mut app = OpenMillApp::initial_state(None, None);
    let paths = openmill_core::instantiate_clipart("gear_12", 60.0, [0.0, 0.0]).unwrap();
    let id = app.add_design_paths("Gear 12Z", paths).unwrap();
    app.job.vectors.layers[0].color = Some([210, 80, 20]);
    app.design.selected = vec![id];

    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.show_design_tab(ctx));

    let svg = String::from_utf8(
        app.job
            .vectors
            .export_drawing(DrawingFormat::Svg, None)
            .unwrap(),
    )
    .unwrap();
    assert!(svg.contains(r##"stroke="#d25014""##), "{svg}");
}

#[test]
fn bezier_fit_and_templates_and_multicolor_trace_ui_integration() {
    let mut app = OpenMillApp::initial_state(None, None);
    let circle_pts: Vec<[f64; 2]> = (0..64)
        .map(|i| {
            let a = (i as f64) * std::f64::consts::TAU / 64.0;
            [20.0 * a.cos(), 20.0 * a.sin()]
        })
        .collect();
    let id = app
        .add_design_paths("PolyCircle", vec![Path2::polyline(circle_pts, true).unwrap()])
        .unwrap();
    let entity = app
        .job
        .vectors
        .entities
        .iter()
        .find(|e| e.id == id)
        .unwrap()
        .clone();
    let fitted = openmill_core::geometry2d::fit_entity_beziers(&entity, 0.05, 45.0).unwrap();
    assert!(fitted.paths[0].segments.len() < 32);

    let tpl_job = openmill_core::create_job_from_template("laser_plaque").unwrap();
    assert_eq!(tpl_job.vectors.layers.len(), 2);
    assert_eq!(tpl_job.vectors.layers[0].color, Some([220, 40, 40]));
    assert_eq!(tpl_job.vectors.layers[1].color, Some([40, 120, 230]));
    app.replace_document(tpl_job, None, None);

    // Build a temporary 2-color 24-bit BMP on a white background and trace it via UI helper.
    let dir = tempfile::tempdir().unwrap();
    let bmp_path = dir.path().join("two_color.bmp");
    let (w, h) = (24u32, 16u32);
    let row_bytes = (w * 3) as usize;
    let padded_row = (row_bytes + 3) & !3;
    let pixel_size = padded_row * h as usize;
    let file_size = 54 + pixel_size;
    let mut bmp = vec![0u8; file_size];
    bmp[0..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&w.to_le_bytes());
    bmp[22..26].copy_from_slice(&h.to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
    bmp[34..38].copy_from_slice(&(pixel_size as u32).to_le_bytes());
    for y in 0..h as usize {
        for x in 0..w as usize {
            let (r, g, b) = if (3..13).contains(&y) && (3..10).contains(&x) {
                (220u8, 30u8, 30u8)
            } else if (3..13).contains(&y) && (14..21).contains(&x) {
                (30u8, 70u8, 220u8)
            } else {
                (255u8, 255u8, 255u8)
            };
            let off = 54 + (h as usize - 1 - y) * padded_row + x * 3;
            bmp[off] = b;
            bmp[off + 1] = g;
            bmp[off + 2] = r;
        }
    }
    std::fs::write(&bmp_path, bmp).unwrap();

    app.design.color_trace_count = 3;
    app.design.color_trace_ignore_bg = true;
    app.design.trace.width_mm = 0.48;
    let created = app.import_multicolor_trace(&bmp_path).unwrap();
    assert_eq!(created, 2);
    assert_eq!(app.design.selected.len(), 2);
    let area = app.job.vectors.region(&app.design.selected).unwrap().area();
    assert!((area - 140. * 0.02_f64.powi(2)).abs() < 1e-8, "area {area}");
    let file = dir.path().join("color-layers.omp");
    crate::bundle::save_bundle(&file, &app.job, None).unwrap();
    let reopened = crate::bundle::load_bundle(&file).unwrap().job;
    let svg = String::from_utf8(reopened.vectors.export_drawing(
        openmill_core::geometry2d::export::DrawingFormat::Svg, None,
    ).unwrap()).unwrap();
    for color in ["#dc1e1e", "#1e46dc"] {
        assert!(svg.contains(color), "lost layer color {color}");
    }
    let before = app.job.vectors.entities.len();
    let layers = app.job.vectors.layers.len();
    let selected = app.design.selected.clone();
    let square = Path2::rectangle(0.,0.,1.,1.).unwrap();
    for _ in before..9999 {
        app.job.vectors.add("limit", vec![square.clone()]);
    }
    assert!(app.import_multicolor_trace(&bmp_path).is_err());
    assert_eq!(app.job.vectors.entities.len(), 9999);
    assert_eq!(app.job.vectors.layers.len(), layers);
    assert_eq!(app.design.selected, selected);
    app.job.vectors.entities.truncate(before);
}

#[test]
fn relief_ops_rapid_optimizer_laser_raster_and_joint_dynamics_ui_acceptance() {
    use nalgebra::{Point3, Unit, Vector3};
    use openmill_core::{
        LaserMode, LaserProcessParams, MoveType, OperationType, Toolpath, ToolpathPoint,
    };

    let mut app = OpenMillApp::initial_state(None, None);
    let blank = crate::generate::blank_stock_model(&app.job.stock).unwrap();
    app.model = Some(blank.clone());

    // 1. Rapid G0 optimizer: two far-apart segments separated by another segment.
    let make_tp = |name: &str, x: f64, z: f64| {
        let mut tp = Toolpath::new(1, OperationType::Contour, name);
        tp.points.push(ToolpathPoint::rapid(Point3::new(x, 0.0, 10.0)));
        tp.points.push(ToolpathPoint {
            position: Point3::new(x, 0.0, z),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint {
            position: Point3::new(x + 2.0, 0.0, z),
            orientation: Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        tp.points
            .push(ToolpathPoint::retract(Point3::new(x + 2.0, 0.0, 10.0)));
        tp.finish_pass(0);
        tp
    };
    app.job.operations.push(
        serde_json::from_value(serde_json::json!({
            "name": "OptTest",
            "tool_id": 1,
            "strategy": "2D Profile",
            "params": openmill_core::Profile2DParams::default(),
            "spindle_speed": 10000.0,
            "enabled": true
        }))
        .unwrap(),
    );
    app.toolpaths.push(vec![
        make_tp("A", 0.0, -1.0),
        make_tp("B", 100.0, -1.0),
        make_tp("C", 4.0, -1.0),
    ]);
    app.toolpaths.push(Vec::new());
    app.selected_op = Some(1);
    app.action_optimize_selected_toolpaths();
    assert_eq!(app.toolpaths[0].len(), 3);
    app.toolpaths.pop();
    app.selected_op = Some(0);
    app.action_optimize_selected_toolpaths();
    assert_eq!(app.toolpaths[0].len(), 1);
    assert!(app.log.iter().any(|l| l.contains("G0")));
    app.toolpaths[0] = vec![make_tp("First", 0., -1.), make_tp("Second", 4., -1.)];
    app.action_optimize_selected_toolpaths();
    assert_eq!(app.toolpaths[0].len(), 2, "equal length must preserve the original");

    // 2. Laser Raster Image UI rendering & dispatch.
    let img = openmill_core::RasterImage {
        width: 4,
        height: 4,
        pixels: vec![0, 0, 255, 255].repeat(4),
    };
    let asset_id = app.job.assets.insert(img).unwrap();
    let laser_params = LaserProcessParams {
        mode: LaserMode::RasterImage {
            origin: [0.0, 0.0],
            width_mm: 8.0,
            height_mm: 8.0,
            threshold: 128,
        },
        image_asset_id: Some(asset_id),
        overscan_mm: 1.0,
        ..Default::default()
    };
    let mut laser_op: openmill_core::Operation = serde_json::from_value(serde_json::json!({
        "name": "LaserRaster",
        "tool_id": 1,
        "strategy": "Laser Cut / Engrave",
        "params": laser_params,
        "spindle_speed": 0.0,
        "enabled": true
    }))
    .unwrap();
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            crate::app::strategy_params::show_strategy_params(
                ui,
                &mut laser_op,
                Some(&blank.aabb),
                &mut app.job.assets,
                &app.job.tools,
                app.lang,
                app.ui_mode,
            );
        });
    });
    let generated = crate::generate::dispatch_with_document(
        &laser_op,
        &blank,
        &app.job.tools[0],
        &app.job.machine,
        &app.job.assets,
        &app.job.vectors,
        &app.job.tools,
    )
    .unwrap();
    assert!(!generated.is_empty());

    // 3. Rotary joint dynamics check executes cleanly through verify_paths().
    let mut rotary_tp = Toolpath::new(1, OperationType::Finishing, "RotaryCheck");
    rotary_tp
        .points
        .push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 10.0)));
    rotary_tp.points.push(ToolpathPoint {
        position: Point3::new(5.0, 0.0, 5.0),
        orientation: Unit::new_normalize(Vector3::new(0.5, 0.0, 0.8660254)),
        feed_rate: 600.0,
        move_type: MoveType::Linear,
    });
    rotary_tp.finish_pass(0);
    app.toolpaths[0] = vec![rotary_tp];
    let _ = app.verify_paths();
    assert!(app.log.iter().any(|l| l.contains("A/C") || l.contains("Verif")));
}

#[test]
fn two_sided_flip_dowels_tiling_mesh_repair_and_e14_wrap_ui_acceptance() {
    use nalgebra::{Point3, Vector3};
    use openmill_core::{MoveType, OperationType, StockShape, Toolpath, ToolpathPoint, WorkpieceModel, WrapAxis};
    use parry3d::shape::TriMesh;

    let mut app = OpenMillApp::initial_state(None, None);
    app.job.stock = openmill_core::StockDef::FixedBox {
        width: 120.0,
        depth: 80.0,
        height: 12.0,
    };

    // 1. Registration dowels & two-sided flip.
    let rect_id = app
        .add_design_paths("Part", vec![Path2::rectangle(10.0, 10.0, 20.0, 15.0).unwrap()])
        .unwrap();
    app.design.selected = vec![rect_id];
    let dowels = app.action_add_registration_dowels().unwrap();
    assert_eq!(dowels, 4);
    assert!(app.job.vectors.layers.iter().any(|l| l.name == "Dowels"));
    app.design.selected = vec![app.job.vectors.entities[0].id.clone()];
    let flipped = app.action_flip_selected_back_side().unwrap();
    assert_eq!(flipped, 1);
    assert!(app.job.vectors.layers.iter().any(|l| l.name == "Back Side"));
    let back_ent = app.job.vectors.entities.last().unwrap();
    let p_top = back_ent.transform.apply(back_ent.paths[0].start);
    assert!((p_top[1] + 10.0).abs() < 1e-6, "expected mirrored Y=-10, got {}", p_top[1]);

    // 2. 3D Mesh repair on unindexed + flipped-triangle box.
    let pts = [
        Point3::new(0.0_f32, 0.0, 0.0),
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(10.0, 10.0, 0.0),
        Point3::new(0.0, 10.0, 0.0),
        Point3::new(0.0, 0.0, 5.0),
        Point3::new(10.0, 0.0, 5.0),
        Point3::new(10.0, 10.0, 5.0),
        Point3::new(0.0, 10.0, 5.0),
    ];
    let tris = [
        [0, 1, 2], [0, 3, 2], [4, 5, 6], [4, 6, 7],
        [0, 1, 5], [0, 5, 4], [2, 3, 7], [2, 7, 6],
        [0, 4, 7], [0, 7, 3], [1, 2, 6], [1, 6, 5],
    ];
    let mut soup_v = Vec::new();
    let mut soup_i = Vec::new();
    for [a, b, c] in tris {
        let base = soup_v.len() as u32;
        soup_v.push(pts[a]);
        soup_v.push(pts[b]);
        soup_v.push(pts[c]);
        soup_i.push([base, base + 1, base + 2]);
    }
    app.model = Some(WorkpieceModel::new(
        TriMesh::new(soup_v, soup_i),
        StockShape::BoundingBox { margin: Vector3::new(2.0, 2.0, 2.0) },
    ));
    app.toolpaths.push(vec![Toolpath::new(1, OperationType::Contour, "stale")]);
    app.sim_gcode.push(("stale".into(), None));
    let report = app.action_repair_model_mesh().unwrap();
    assert!(app.toolpaths.iter().all(Vec::is_empty));
    assert!(app.sim_gcode.is_empty());
    assert!(app.job.repair_imported_mesh);
    assert!(!report.before.is_watertight);
    assert!(report.after.is_watertight);
    assert!((report.after.signed_volume_mm3 - 500.0).abs() < 1e-3);

    // 3. Toolpath tiling across 400 mm path.
    let mut long_tp = Toolpath::new(1, OperationType::Contour, "LongPass");
    long_tp.points.push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 10.0)));
    long_tp.points.push(ToolpathPoint {
        position: Point3::new(0.0, 0.0, -1.0),
        orientation: Vector3::z_axis(),
        feed_rate: 500.0,
        move_type: MoveType::LeadIn,
    });
    long_tp.points.push(ToolpathPoint {
        position: Point3::new(400.0, 0.0, -1.0),
        orientation: Vector3::z_axis(),
        feed_rate: 500.0,
        move_type: MoveType::Linear,
    });
    long_tp.points.push(ToolpathPoint::retract(Point3::new(400.0, 0.0, 10.0)));
    app.job.operations.push(
        serde_json::from_value(serde_json::json!({
            "name": "TileOp",
            "tool_id": 1,
            "strategy": "2D Profile",
            "params": openmill_core::Profile2DParams::default(),
            "spindle_speed": 10000.0,
            "enabled": true
        }))
        .unwrap(),
    );
    app.toolpaths.push(vec![long_tp]);
    app.selected_op = Some(0);
    app.tile_size_mm = 150.0;
    let tile_count = app.action_tile_selected_toolpath().unwrap();
    assert!(tile_count >= 3, "expected >= 3 tiles, got {tile_count}");

    // 4. Rotary cylinder wrap transforms orientation onto radial vectors.
    let mut wrap_tp = Toolpath::new(1, OperationType::Contour, "WrapPass");
    wrap_tp.points.push(ToolpathPoint::rapid(Point3::new(0.0, 0.0, 10.0)));
    wrap_tp.points.push(ToolpathPoint {
        position: Point3::new(0.0, 0.0, -1.0),
        orientation: Vector3::z_axis(),
        feed_rate: 400.0,
        move_type: MoveType::LeadIn,
    });
    wrap_tp.points.push(ToolpathPoint {
        position: Point3::new(0.0, 20.0, -1.0),
        orientation: Vector3::z_axis(),
        feed_rate: 400.0,
        move_type: MoveType::Linear,
    });
    wrap_tp.points.push(ToolpathPoint::retract(Point3::new(0.0, 20.0, 10.0)));
    app.toolpaths[0] = vec![wrap_tp];
    app.sim_gcode.push(("stale".into(), None));
    assert_eq!(app.action_wrap_cylinder_selected(30.0, WrapAxis::AroundX).unwrap(), 1);
    assert!(!app.sim_gcode.iter().any(|(line, _)| line == "stale"));
    assert!(app.toolpaths[0][0]
        .points
        .iter()
        .any(|p| p.move_type.is_cutting() && p.orientation.y.abs() > 0.1));
}

#[test]
fn multi_setup_relief_delta_and_cabinet_ui_acceptance() {
    let mut app = OpenMillApp::initial_state(None, None);

    // 1. E1.3 multi-setup switching + .omp round-trip.
    let idx = app
        .job
        .add_setup(
            "Spód",
            openmill_core::WorkSide::Bottom,
            "G55",
            openmill_core::WorkOriginPreset::BottomFrontLeft,
            Some(openmill_core::FlipAxis::FlipAroundX),
        )
        .unwrap();
    app.job.activate_setup(idx).unwrap();
    assert_eq!(app.job.machine.post_config.work_offset, "G55");
    assert!(app.job.program_uses_work_origin);
    let dir = tempfile::tempdir().unwrap();
    let omp = dir.path().join("setups.omp");
    crate::bundle::save_bundle(&omp, &app.job, None).unwrap();
    let reopened = crate::bundle::load_bundle(&omp).unwrap().job;
    assert_eq!(reopened.setups.len(), 2);
    assert_eq!(reopened.active_setup, 1);

    // 2. E11.3 sparse relief delta undo/redo wired to UI helpers.
    let mut hf = openmill_core::Heightfield {
        cols: 32,
        rows: 32,
        origin: [0.0, 0.0],
        pixel_size_mm: 1.0,
        z: vec![2.0; 32 * 32],
    };
    let initial_z = hf.z.clone();
    let d1 = openmill_core::apply_sculpt_brush_with_delta(
        &mut hf,
        openmill_core::SculptBrushKind::Raise,
        [16.0, 16.0],
        5.0,
        1.0,
    )
    .unwrap();
    let after_1 = hf.z.clone();
    app.relief_history.record(d1);
    let d2 = openmill_core::apply_sculpt_brush_with_delta(
        &mut hf,
        openmill_core::SculptBrushKind::Lower,
        [8.0, 8.0],
        4.0,
        0.5,
    )
    .unwrap();
    app.relief_history.record(d2);
    app.active_heightfield = Some(hf);

    assert!(app.action_relief_undo().unwrap());
    assert_eq!(app.active_heightfield.as_ref().unwrap().z, after_1);
    assert!(app.action_relief_undo().unwrap());
    assert_eq!(app.active_heightfield.as_ref().unwrap().z, initial_z);
    assert!(app.action_relief_redo().unwrap());
    assert_eq!(app.active_heightfield.as_ref().unwrap().z, after_1);

    // 3. E12.4 cabinet CSV + System-32 bores import UI helper.
    let order = openmill_core::CabinetOrder {
        order_name: "Test".into(),
        panels: vec![openmill_core::CabinetPanel {
            name: "Side".into(),
            width_mm: 300.0,
            height_mm: 500.0,
            thickness_mm: 18.0,
            quantity: 1,
            grain_along_x: false,
            bores: (0..4)
                .map(|i| openmill_core::CabinetBore {
                    x_mm: 37.0,
                    y_mm: 100.0 + i as f64 * 32.0,
                    diameter_mm: 5.0,
                    depth_mm: 13.0,
                })
                .collect(),
            grooves: vec![],
        }],
    };
    let (entities, strokes) = app.import_cabinet_order_into_design(&order).unwrap();
    assert!(entities >= 5, "expected panel + 4 bores, got {entities}");
    assert!(strokes > 0, "expected System-32 drill bank strokes > 0");
    assert!(app.job.vectors.layers.iter().any(|l| l.name == "Cabinet Panels"));
    assert!(app.job.vectors.layers.iter().any(|l| l.name == "Cabinet Bores"));
}

#[test]
fn manip_2d_toolbar_and_canvas_gizmo_move_scale_rotate_and_respect_lock() {
    use crate::app::gizmo::ManipTool;

    let mut app = OpenMillApp::initial_state(None, None);
    let rect_path =
        Path2::polyline(vec![[-5., -3.], [5., -3.], [5., 3.], [-5., 3.]], true).unwrap();
    let id = app.job.vectors.add("Rect", vec![rect_path]);
    app.design.selected = vec![id.clone()];
    app.design.fit = false;
    app.design.zoom = 10.0;
    app.design.pan = egui::Vec2::ZERO;
    app.history.reset(&app.job);

    let mut canvas = Canvas {
        ctx: egui::Context::default(),
        app,
        centre: Pos2::ZERO,
        labels: Vec::new(),
    };
    canvas.frame(vec![], false);

    // Activate Move tool via helper and drag the center handle by (+2, +1) mm
    canvas.app.set_2d_manip_tool(ManipTool::Move);
    canvas.frame(vec![], false);
    canvas.gesture([0.0, 0.0], [2.0, 1.0], false);
    let idx = canvas.app.editable_selected_indices();
    let (lo, hi) = canvas.app.selection_world_bounds(&idx).unwrap();
    let cx = (lo[0] + hi[0]) * 0.5;
    let cy = (lo[1] + hi[1]) * 0.5;
    assert!((cx - 2.0).abs() < 0.15, "expected cx≈2.0, got {cx}");
    assert!((cy - 1.0).abs() < 0.15, "expected cy≈1.0, got {cy}");

    // Undo restores original center (0, 0)
    assert!(canvas.app.history.undo(&mut canvas.app.job));
    let idx = canvas.app.editable_selected_indices();
    let (lo, hi) = canvas.app.selection_world_bounds(&idx).unwrap();
    assert!(((lo[0] + hi[0]) * 0.5).abs() < 1e-3);
    assert!(((lo[1] + hi[1]) * 0.5).abs() < 1e-3);

    // Scale tool: drag top-right corner (5, 3) outward to (10, 6) relative to bottom-left (-5, -3)
    canvas.app.set_2d_manip_tool(ManipTool::Scale);
    canvas.frame(vec![], false);
    canvas.gesture([5.0, 3.0], [10.0, 6.0], false);
    let idx = canvas.app.editable_selected_indices();
    let (lo, hi) = canvas.app.selection_world_bounds(&idx).unwrap();
    let w = hi[0] - lo[0];
    let h = hi[1] - lo[1];
    assert!(w > 13.5, "expected scaled width > 13.5 mm, got {w}");
    assert!(h > 8.0, "expected scaled height > 8.0 mm, got {h}");

    // Rotate tool: drag the rotation knob above top-center downward-right
    canvas.app.set_2d_manip_tool(ManipTool::Rotate);
    canvas.frame(vec![], false);
    let idx = canvas.app.editable_selected_indices();
    let (lo, hi) = canvas.app.selection_world_bounds(&idx).unwrap();
    let cx = (lo[0] + hi[0]) * 0.5;
    let cy = (lo[1] + hi[1]) * 0.5;
    let knob_screen = canvas.centre
        + egui::vec2((cx * 10.0) as f32, -(hi[1] * 10.0) as f32 - 28.0);
    let target_screen = canvas.centre + egui::vec2((cx * 10.0) as f32 + 60.0, -(cy * 10.0) as f32);
    let btn = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::default(),
    };
    canvas.frame(vec![Event::PointerMoved(knob_screen)], false);
    canvas.frame(vec![btn(knob_screen, true)], false);
    canvas.frame(vec![Event::PointerMoved(target_screen)], false);
    canvas.frame(vec![btn(target_screen, false)], false);
    let xf = canvas.app.job.vectors.entities[0].transform;
    assert!(xf.0[1].abs() > 0.2 || xf.0[2].abs() > 0.2, "expected rotation applied: {xf:?}");

    // Locking the layer blocks 2D gizmo editing completely
    let layer_id = canvas.app.job.vectors.entities[0].layer_id.clone();
    canvas
        .app
        .job
        .vectors
        .layers
        .iter_mut()
        .find(|l| l.id == layer_id)
        .unwrap()
        .locked = true;
    assert!(canvas.app.editable_selected_indices().is_empty());
    let before = canvas.app.job.vectors.entities[0].transform;
    canvas.app.set_2d_manip_tool(ManipTool::Move);
    canvas.frame(vec![], false);
    canvas.gesture([0.0, 0.0], [5.0, 5.0], false);
    assert_eq!(canvas.app.job.vectors.entities[0].transform, before);
}

#[test]
fn manip_3d_toolbar_move_scale_rotate_drop_to_bed_and_omp_roundtrip() {
    use crate::app::gizmo::ManipTool;
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    let verts = vec![
        PPoint::new(-10.0, -5.0, 4.0),
        PPoint::new(10.0, -5.0, 4.0),
        PPoint::new(10.0, 5.0, 4.0),
        PPoint::new(-10.0, 5.0, 4.0),
        PPoint::new(-10.0, -5.0, 12.0),
        PPoint::new(10.0, -5.0, 12.0),
        PPoint::new(10.0, 5.0, 12.0),
        PPoint::new(-10.0, 5.0, 12.0),
    ];
    let tris = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
    let model = WorkpieceModel::new(TriMesh::new(verts, tris), StockShape::BoundingBox {
        margin: nalgebra::Vector3::zeros(),
    });

    let mut app = OpenMillApp::initial_state(None, None);
    app.model = Some(model);
    app.job.model_path = Some("cube.stl".into());
    app.active_tab = AppTab::Setup;
    app.view_mode = ViewMode::Plan;

    // Headless render of central panel across all 3 PrusaSlicer manipulation tools
    let ctx = egui::Context::default();
    for tool in [ManipTool::Select, ManipTool::Move, ManipTool::Scale, ManipTool::Rotate] {
        app.manip3d.tool = tool;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 720.0))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            app.show_central_panel(ctx);
        });
    }

    // Exercise transform, Drop-to-Bed, Center XY, and Reset
    app.apply_model_transform([12.0, -7.0, 5.0], [0.0, 0.0, 90.0], [2.0, 1.5, 3.0]);
    let ext = app.model.as_ref().unwrap().aabb.maxs - app.model.as_ref().unwrap().aabb.mins;
    assert!((ext.x - 15.0).abs() < 1e-2, "ext.x={}", ext.x);
    assert!((ext.y - 40.0).abs() < 1e-2, "ext.y={}", ext.y);
    assert!((ext.z - 24.0).abs() < 1e-2, "ext.z={}", ext.z);

    app.drop_model_to_bed();
    assert!(app.model.as_ref().unwrap().aabb.mins.z.abs() < 1e-3);

    app.center_model_xy();
    let c = app.model.as_ref().unwrap().aabb.center();
    assert!(c.x.abs() < 1e-3 && c.y.abs() < 1e-3);

    // Save & reload OMP bundle preserves position, rotation, and scale
    let dir = tempfile::tempdir().unwrap();
    let omp = dir.path().join("manip3d.omp");
    let expected_pos = app.job.model_position;
    let expected_rot = app.job.model_rotation_deg;
    let expected_scale = app.job.model_scale;
    let blob = crate::bundle::ModelBlob {
        filename: "cube.stl".into(),
        ext: "stl".into(),
        bytes: include_bytes!("../../../../openmill-core/tests/fixtures/box_mm.stl").to_vec(),
    };
    crate::bundle::save_bundle(&omp, &app.job, Some(&blob)).unwrap();
    let reopened = crate::bundle::load_bundle(&omp).unwrap();
    assert_eq!(reopened.job.model_position, expected_pos);
    assert_eq!(reopened.job.model_rotation_deg, expected_rot);
    assert_eq!(reopened.job.model_scale, expected_scale);
    let mut reopened_model = reopened.model.unwrap();
    crate::model_sources::ModelSources::position(&reopened.job, &mut reopened_model).unwrap();
    assert_eq!(reopened_model.scale, expected_scale);
    assert_eq!(reopened_model.rotation_deg, expected_rot);

    app.reset_model_transform();
    assert_eq!(app.job.model_position, [0.0; 3]);
    assert_eq!(app.job.model_rotation_deg, [0.0; 3]);
    assert_eq!(app.job.model_scale, [1.0; 3]);
}

#[test]
fn streamer_shared_library_uv_map_and_setup_sheet_acceptance() {
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    let mut app = OpenMillApp::initial_state(None, None);
    let dir = tempfile::tempdir().unwrap();

    // 1. E15F.1 Streamer Loopback + WCS mismatch rejection
    app.job.machine.post_config.work_offset = "G54".into();
    app.job.machine.post_config.units = openmill_core::Units::Metric;
    app.sim_gcode = vec![
        ("G90 G21 G54".into(), None),
        ("G0 X0 Y0 Z5".into(), None),
        ("G1 Z-1 F300".into(), None),
        ("M30".into(), None),
    ];
    let rep = app.action_stream_current_nc().unwrap();
    assert_eq!(rep.state, openmill_post::StreamState::Completed);
    assert_eq!(rep.lines_acked, 4);
    assert!(app.action_streamer_realtime(b'?').unwrap().is_some());
    assert!(app.action_streamer_realtime(b'!').unwrap().is_some());
    assert!(app.action_streamer_realtime(b'~').unwrap().is_some());
    assert!(app.action_streamer_realtime(0x18).unwrap().is_some());

    // WCS mismatch must be rejected before streaming
    app.sim_gcode[0].0 = "G90 G21 G55".into();
    assert!(app.action_stream_current_nc().is_err());

    // 2. E15C.1 Shared Library export (ReadOnly), tamper detection, and auto-fork merge
    let pkg_path = dir.path().join("team.json");
    let checksum = app
        .action_export_shared_library(&pkg_path, "team-cat", "1.0", true)
        .unwrap();
    assert_eq!(checksum.len(), 16);

    let bad_path = dir.path().join("team_tampered.json");
    let tampered = std::fs::read_to_string(&pkg_path)
        .unwrap()
        .replace("6mm Flat End", "6mm Hacked End");
    std::fs::write(&bad_path, tampered).unwrap();
    assert!(app.action_import_shared_library(&bad_path).is_err());

    let (imported, _merge, was_forked) = app.action_import_shared_library(&pkg_path).unwrap();
    assert!(was_forked, "ReadOnly package must fork before merge");
    assert!(imported >= 1);

    // 3. E14.2 Mesh UV mapping onto dome TriMesh
    let n = 8usize;
    let mut verts = Vec::new();
    for iy in 0..=n {
        for ix in 0..=n {
            let x = -15.0 + (ix as f64 / n as f64) * 30.0;
            let y = -15.0 + (iy as f64 / n as f64) * 30.0;
            let z = (8.0 - (x * x + y * y) * 0.015).max(0.0);
            verts.push(PPoint::new(x as f32, y as f32, z as f32));
        }
    }
    let mut tris = Vec::new();
    let stride = (n + 1) as u32;
    for iy in 0..n as u32 {
        for ix in 0..n as u32 {
            let i00 = iy * stride + ix;
            let i10 = i00 + 1;
            let i01 = (iy + 1) * stride + ix;
            let i11 = i01 + 1;
            tris.push([i00, i10, i11]);
            tris.push([i00, i11, i01]);
        }
    }
    app.model = Some(WorkpieceModel::new(
        TriMesh::new(verts, tris),
        StockShape::BoundingBox {
            margin: nalgebra::Vector3::zeros(),
        },
    ));
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "UV Test",
        "tool_id": 1,
        "strategy": "2D Profile",
        "params": {},
        "spindle_speed": 10000.0,
        "enabled": true
    }))
    .unwrap();
    app.job.operations.push(op);
    let mut tp = Toolpath::new(1, OperationType::Contour, "Planar");
    for [x, y] in [[-10.0, -10.0], [0.0, 0.0], [10.0, 10.0]] {
        tp.points.push(ToolpathPoint {
            position: nalgebra::Point3::new(x, y, 0.0),
            orientation: nalgebra::Vector3::z_axis(),
            feed_rate: 400.0,
            move_type: MoveType::Linear,
        });
    }
    app.toolpaths.push(vec![tp]);
    app.selected_op = Some(0);
    let uv_report = app.action_map_uv_selected().unwrap();
    assert_eq!(uv_report.out_of_chart_points, 0);
    let mapped_pts = &app.toolpaths[0][0].points;
    let center_z = mapped_pts
        .iter()
        .min_by(|a, b| a.position.x.hypot(a.position.y).total_cmp(&b.position.x.hypot(b.position.y)))
        .unwrap()
        .position
        .z;
    assert!(center_z > mapped_pts[0].position.z + 1.0, "expected dome curvature");
    assert!(app.verified_contact.is_none());

    // 4. Headless egui render check for Machine & Tools tabs
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 720.0))),
        ..Default::default()
    };
    let _ = ctx.run(input.clone(), |ctx| {
        app.show_machine_tab(ctx);
    });
    app.selected_tool = Some(0);
    let _ = ctx.run(input, |ctx| {
        app.show_tools_tab(ctx);
    });
}

#[test]
fn commands_step_tree_and_tool_library_ui_acceptance() {
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    let mut app = OpenMillApp::initial_state(None, None);
    app.history.reset(&app.job);

    // 1. E15B.1 Declarative JSON command script + transactional rollback + Undo
    app.job.settings.tolerance = 0.1;
    let before_count = app.job.vectors.entities.len();
    let report = app
        .action_run_command_script(OpenMillApp::SAMPLE_COMMAND_SCRIPT)
        .unwrap();
    assert_eq!(report.steps.len(), 3);
    assert!(report.error_budget_ok);
    assert!(app.job.vectors.entities.len() >= before_count + 4);
    let after_valid = app.job.vectors.entities.len();

    // Failing second step must leave document completely unchanged
    let failing = r#"[
        { "cmd": "add_rectangle", "name": "TempShouldRollback", "x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0 },
        { "cmd": "apply_corner_relief", "entity_name": "DoesNotExist", "radius_mm": 1.0, "kind": "fillet" }
    ]"#;
    assert!(app.action_run_command_script(failing).is_err());
    assert_eq!(app.job.vectors.entities.len(), after_valid);
    assert!(!app
        .job
        .vectors
        .entities
        .iter()
        .any(|e| e.name == "TempShouldRollback"));

    // 2. E3.4 Two-solid STEP model tree AABB lookup & camera focus
    let verts = vec![
        PPoint::new(0.0, 0.0, 0.0),
        PPoint::new(10.0, 0.0, 0.0),
        PPoint::new(10.0, 10.0, 6.0),
        PPoint::new(40.0, 20.0, 0.0),
        PPoint::new(60.0, 20.0, 0.0),
        PPoint::new(60.0, 35.0, 12.0),
    ];
    let tris = vec![[0, 1, 2], [3, 4, 5]];
    let mut model = WorkpieceModel::new(
        TriMesh::new(verts, tris),
        StockShape::BoundingBox {
            margin: nalgebra::Vector3::zeros(),
        },
    );
    model.step_faces = vec![
        openmill_core::import::step::StepFace {
            id: 1,
            solid: Some(1),
            surface: "plane",
            triangles: 0..1,
            color_rgb: Some([220, 100, 30]),
            area_mm2: None,
            axis_or_normal: None,
            origin_mm: None,
            radius_mm: None,
        },
        openmill_core::import::step::StepFace {
            id: 2,
            solid: Some(2),
            surface: "cylinder",
            triangles: 1..2,
            color_rgb: Some([60, 130, 220]),
            area_mm2: None,
            axis_or_normal: None,
            origin_mm: None,
            radius_mm: None,
        },
    ]
    .into();
    model.step_solids = vec![
        openmill_core::import::step::StepSolid {
            id: 1,
            name: "Plate".into(),
            color_rgb: Some([220, 100, 30]),
            face_count: 1,
            triangle_count: 1,
        },
        openmill_core::import::step::StepSolid {
            id: 2,
            name: "Boss".into(),
            color_rgb: Some([60, 130, 220]),
            face_count: 1,
            triangle_count: 1,
        },
    ]
    .into();
    let b2 = model.step_solid_aabb(2).unwrap();
    app.camera.focus_on_aabb(
        [b2.mins.x, b2.mins.y, b2.mins.z],
        [b2.maxs.x, b2.maxs.y, b2.maxs.z],
    );
    assert!((app.camera.target[0] - 50.0).abs() < 1e-2);
    assert!((app.camera.target[1] - 27.5).abs() < 1e-2);
    app.model = Some(model);

    // 3. E2.4 / E10.4 FormTool from polyline ([radius_x, height_y]) + headless render of Design/Tools tabs
    let profile = vec![[1.0, 0.0], [3.0, 3.0], [3.0, 6.0], [6.0, 10.0]];
    let form_shape = ToolShape::form_tool_from_polyline("Ogee Form", &profile).unwrap();
    form_shape.validate_profile().unwrap();
    app.job.tools.push(Tool {
        id: 9,
        name: "Ogee Form".into(),
        shape: form_shape,
        flutes: 2,
        shank_diameter: 6.0,
        overall_length: 45.0,
        holder: None,
        presets: vec![],
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    });
    app.selected_tool = Some(app.job.tools.len() - 1);

    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 720.0))),
        ..Default::default()
    };
    let _ = ctx.run(input.clone(), |ctx| {
        app.show_design_tab(ctx);
    });
    let _ = ctx.run(input, |ctx| {
        app.show_tools_tab(ctx);
    });
}

#[test]
fn keyboard_shortcuts_2d_and_3d_work_and_respect_locks_and_sculpt_history() {
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    let press = |app: &mut OpenMillApp, ctx: &egui::Context, key: egui::Key, ctrl: bool, shift: bool| {
        let modifiers = Modifiers {
            ctrl,
            shift,
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 600.0))),
            modifiers,
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            app.handle_shortcuts(ctx);
        });
    };

    let mut app = OpenMillApp::initial_state(None, None);
    let ctx = egui::Context::default();

    // 2D Mode shortcuts
    app.active_tab = AppTab::Design;
    let hidden_id = app.ensure_named_layer("Hidden", [100, 100, 100]);
    app.job.vectors.layers.iter_mut().find(|l| l.id == hidden_id).unwrap().visible = false;
    let vis_rect = Path2::polyline(vec![[0., 0.], [10., 0.], [10., 10.], [0., 10.]], true).unwrap();
    let vis_id = app.job.vectors.add("Visible", vec![vis_rect.clone()]);
    let hidden_ent_id = app.job.vectors.add("HiddenObj", vec![vis_rect]);
    app.job.vectors.entities.last_mut().unwrap().layer_id = hidden_id;
    app.history.reset(&app.job);

    // Ctrl+A selects visible only
    press(&mut app, &ctx, egui::Key::A, true, false);
    assert_eq!(app.design.selected, vec![vis_id.clone()]);

    // Ctrl+C + Ctrl+V doubles visible entity
    press(&mut app, &ctx, egui::Key::C, true, false);
    press(&mut app, &ctx, egui::Key::V, true, false);
    assert_eq!(app.job.vectors.entities.len(), 3);
    assert_ne!(app.design.selected[0], vis_id);

    // Ctrl+D duplicates selected
    press(&mut app, &ctx, egui::Key::D, true, false);
    assert_eq!(app.job.vectors.entities.len(), 4);

    // Ctrl+A (3 visible) -> Ctrl+G groups -> Ctrl+Shift+G ungroups
    press(&mut app, &ctx, egui::Key::A, true, false);
    assert_eq!(app.design.selected.len(), 3);
    press(&mut app, &ctx, egui::Key::G, true, false);
    assert_eq!(app.job.vectors.groups.len(), 1);
    press(&mut app, &ctx, egui::Key::G, true, true);
    assert!(app.job.vectors.groups.is_empty());

    // Delete removes selected visible entities (hidden stays)
    press(&mut app, &ctx, egui::Key::Delete, false, false);
    assert_eq!(app.job.vectors.entities.len(), 1);
    assert_eq!(app.job.vectors.entities[0].name, "HiddenObj");

    // Ctrl+Shift+A deselects; F fits 2D canvas
    app.design.selected = vec![hidden_ent_id];
    app.design.fit = false;
    press(&mut app, &ctx, egui::Key::A, true, true);
    assert!(app.design.selected.is_empty());
    press(&mut app, &ctx, egui::Key::F, false, false);
    assert!(app.design.fit);

    // Ctrl+Z undoes back to baseline (2 entities: Visible + HiddenObj)
    app.history.frame(&app.job);
    press(&mut app, &ctx, egui::Key::Z, true, false);
    assert_eq!(app.job.vectors.entities.len(), 2);

    // 3D Mode: model transform copy/reset/paste
    app.active_tab = AppTab::Setup;
    let verts = vec![
        PPoint::new(-5., -5., 0.),
        PPoint::new(5., -5., 0.),
        PPoint::new(5., 5., 5.),
    ];
    app.model = Some(WorkpieceModel::new(
        TriMesh::new(verts, vec![[0, 1, 2]]),
        StockShape::BoundingBox {
            margin: nalgebra::Vector3::zeros(),
        },
    ));
    app.apply_model_transform([12.0, -4.0, 3.0], [0.0, 0.0, 45.0], [2.0, 1.5, 1.0]);
    press(&mut app, &ctx, egui::Key::C, true, false);
    press(&mut app, &ctx, egui::Key::Num0, true, false);
    assert_eq!(app.job.model_position, [0.0; 3]);
    assert_eq!(app.job.model_scale, [1.0; 3]);
    press(&mut app, &ctx, egui::Key::V, true, false);
    assert_eq!(app.job.model_position, [12.0, -4.0, 3.0]);
    assert_eq!(app.job.model_rotation_deg, [0.0, 0.0, 45.0]);
    assert_eq!(app.job.model_scale, [2.0, 1.5, 1.0]);

    // 3D Mode: fixtures Ctrl+D, Ctrl+X, Ctrl+V, Delete
    app.job.fixtures.push(openmill_core::Fixture::new_box("Clamp", [5.0, 5.0, 4.0], [0.0, 0.0, 4.0]));
    app.selected_fixture = Some(0);
    press(&mut app, &ctx, egui::Key::D, true, false);
    assert_eq!(app.job.fixtures.len(), 2);
    assert!((app.job.fixtures[1].position[0] - 10.0).abs() < 1e-6);
    press(&mut app, &ctx, egui::Key::X, true, false);
    assert_eq!(app.job.fixtures.len(), 1);
    press(&mut app, &ctx, egui::Key::V, true, false);
    assert_eq!(app.job.fixtures.len(), 2);
    press(&mut app, &ctx, egui::Key::Delete, false, false);
    assert_eq!(app.job.fixtures.len(), 1);

    // 3D Mode: operations Ctrl+C, Ctrl+V, Delete
    app.active_tab = AppTab::Manufacturing;
    let op: Operation = serde_json::from_value(serde_json::json!({
        "name": "Op1",
        "tool_id": 1,
        "strategy": "2D Profile",
        "params": {},
        "spindle_speed": 10000.0,
        "enabled": true
    }))
    .unwrap();
    app.job.operations.push(op);
    app.toolpaths.push(vec![]);
    app.selected_op = Some(0);
    press(&mut app, &ctx, egui::Key::C, true, false);
    press(&mut app, &ctx, egui::Key::V, true, false);
    assert_eq!(app.job.operations.len(), 2);
    assert_eq!(app.toolpaths.len(), 2);
    assert_ne!(app.job.operations[0].id, app.job.operations[1].id);
    press(&mut app, &ctx, egui::Key::Delete, false, false);
    assert_eq!(app.job.operations.len(), 1);
    assert_eq!(app.toolpaths.len(), 1);

    // 3D Camera views & Simulation Space
    app.view_mode = ViewMode::Simulation;
    app.sim_playing = false;
    press(&mut app, &ctx, egui::Key::Num7, false, false);
    assert!(app.camera.elevation > 1.5);
    press(&mut app, &ctx, egui::Key::Num1, false, false);
    assert!((app.camera.elevation - 0.5).abs() < 1e-3);
    press(&mut app, &ctx, egui::Key::Space, false, false);
    assert!(app.sim_playing);

    // Sculpt relief delta Undo / Redo via Ctrl+Z / Ctrl+Y
    let mut hf = openmill_core::Heightfield {
        cols: 16,
        rows: 16,
        origin: [0.0, 0.0],
        pixel_size_mm: 1.0,
        z: vec![1.0; 16 * 16],
    };
    let z0 = hf.z.clone();
    let d = openmill_core::apply_sculpt_brush_with_delta(
        &mut hf,
        openmill_core::SculptBrushKind::Raise,
        [8.0, 8.0],
        4.0,
        1.0,
    )
    .unwrap();
    let z1 = hf.z.clone();
    app.relief_history.record(d);
    app.active_heightfield = Some(hf);
    app.sculpt_mode = true;
    press(&mut app, &ctx, egui::Key::Z, true, false);
    assert_eq!(app.active_heightfield.as_ref().unwrap().z, z0);
    press(&mut app, &ctx, egui::Key::Y, true, false);
    assert_eq!(app.active_heightfield.as_ref().unwrap().z, z1);
}

#[test]
fn cumulative_simulation_preserves_prior_op_and_plays_all_sequentially() {
    let mut app = OpenMillApp::initial_state(None, None);
    for name in ["Roughing", "Finishing"] {
        let op: Operation = serde_json::from_value(serde_json::json!({
            "name": name,
            "tool_id": 1,
            "strategy": "2D Profile",
            "params": {},
            "spindle_speed": 10000.0,
            "enabled": true
        }))
        .unwrap();
        app.job.operations.push(op);
        let mut tp = Toolpath::new(1, OperationType::Contour, name);
        tp.points.push(ToolpathPoint::rapid(nalgebra::Point3::new(0.0, 0.0, 5.0)));
        tp.points.push(ToolpathPoint {
            position: nalgebra::Point3::new(0.0, 0.0, -1.0),
            orientation: nalgebra::Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        tp.points.push(ToolpathPoint {
            position: nalgebra::Point3::new(10.0, 0.0, -1.0),
            orientation: nalgebra::Vector3::z_axis(),
            feed_rate: 500.0,
            move_type: MoveType::Linear,
        });
        app.toolpaths.push(vec![tp]);
    }

    // Cold start on Op 0
    app.view_mode = ViewMode::Simulation;
    app.select_simulation_operation(0);
    assert_eq!(app.selected_op, Some(0));
    assert_eq!(app.pending_voxel_replay.unwrap().target_op, 0);

    // Simulate Op 0 finishing at 100% -> advancing to Op 1 does direct cumulative handoff (no reset!)
    app.pending_voxel_replay = None;
    app.sim_op_idx = Some(0);
    app.sim_progress = 1.0;
    app.sim_prev_progress = 1.0;
    app.select_simulation_operation(1);
    assert_eq!(app.selected_op, Some(1));
    assert_eq!(app.sim_op_idx, Some(1), "Op 1 must hand off directly without resetting voxel stock");
    assert!(app.pending_voxel_replay.is_none());

    // Simulate partial Op 0 (40%) -> advancing to Op 1 resumes cumulatively from start_progress=0.4!
    app.sim_op_idx = Some(0);
    app.selected_op = Some(0);
    app.sim_progress = 0.4;
    app.sim_prev_progress = 0.4;
    app.select_simulation_operation(1);
    let pending = app.pending_voxel_replay.expect("should queue delta fast-forward");
    assert_eq!(pending.cur_op, 0);
    assert_eq!(pending.target_op, 1);
    assert!((pending.start_progress.unwrap() - 0.4).abs() < 1e-6);

    // Jumping backwards (Op 1 -> Op 0) must rebuild from blank (start_progress = None)
    app.sim_op_idx = Some(1);
    app.selected_op = Some(1);
    app.pending_voxel_replay = None;
    app.select_simulation_operation(0);
    let back = app.pending_voxel_replay.expect("backward jump rebuilds");
    assert_eq!(back.cur_op, 0);
    assert_eq!(back.target_op, 0);
    assert!(back.start_progress.is_none());

    // Preview All transitions Op 0 -> Op 1 cleanly
    app.reset_playback();
    app.start_preview_all_operations();
    assert!(app.sim_play_all);
    assert!(app.sim_playing);
    assert_eq!(app.selected_op, Some(0));
    assert_eq!(app.next_enabled_sim_op(), Some(1));
}

// ── Headless egui helpers for R1–R4 acceptance tests ────────────────────────

fn run_headless_frame(
    ctx: &egui::Context,
    size: [f32; 2],
    events: Vec<Event>,
    draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size.into())),
        events,
        ..Default::default()
    };
    ctx.run(input, draw)
}

fn collect_text_positions(output: &egui::FullOutput) -> Vec<(String, Pos2)> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((
                t.galley.text().replace('\n', " "),
                t.pos + t.galley.size() * 0.5,
            )),
            _ => None,
        })
        .collect()
}

fn collect_texts(output: &egui::FullOutput) -> Vec<String> {
    collect_text_positions(output)
        .into_iter()
        .map(|(t, _)| t)
        .collect()
}

fn click_pos(
    ctx: &egui::Context,
    size: [f32; 2],
    pos: Pos2,
    mut draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    let _ = run_headless_frame(ctx, size, vec![Event::PointerMoved(pos)], &mut draw);
    let _ = run_headless_frame(
        ctx,
        size,
        vec![Event::PointerButton {
            pos,
            pressed: true,
            button: PointerButton::Primary,
            modifiers: Modifiers::default(),
        }],
        &mut draw,
    );
    let _ = run_headless_frame(
        ctx,
        size,
        vec![Event::PointerButton {
            pos,
            pressed: false,
            button: PointerButton::Primary,
            modifiers: Modifiers::default(),
        }],
        &mut draw,
    );
    run_headless_frame(ctx, size, vec![], &mut draw)
}

fn click_label(
    ctx: &egui::Context,
    size: [f32; 2],
    label: &str,
    mut draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    let _ = run_headless_frame(ctx, size, vec![], &mut draw);
    let out = run_headless_frame(ctx, size, vec![], &mut draw);
    let texts = collect_text_positions(&out);
    let pos = texts
        .iter()
        .find(|(t, _)| t == label || t.contains(label))
        .unwrap_or_else(|| {
            panic!(
                "Expected UI label matching {label:?}; got {:?}",
                texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()
            )
        })
        .1;
    click_pos(ctx, size, pos, draw)
}

fn hover_label(
    ctx: &egui::Context,
    size: [f32; 2],
    label: &str,
    mut draw: impl FnMut(&egui::Context),
) -> Vec<String> {
    let out = run_headless_frame(ctx, size, vec![], &mut draw);
    let texts = collect_text_positions(&out);
    let pos = texts
        .iter()
        .find(|(t, _)| t == label || t.contains(label))
        .unwrap_or_else(|| {
            panic!(
                "Missing hover target {label:?}; got {:?}",
                texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()
            )
        })
        .1;
    // egui requires strictly monotonic timestamps on an already-used Context.
    let base_t = ctx.input(|i| i.time);
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size.into())),
        events: vec![Event::PointerMoved(pos)],
        time: Some(base_t + 0.05),
        ..Default::default()
    };
    let _ = ctx.run(input.clone(), &mut draw);
    input.events.clear();
    input.time = Some(base_t + 1.6);
    let out = ctx.run(input, &mut draw);
    collect_texts(&out)
}

#[test]
fn r2_strategy_picker_and_settings_visibility_across_tiers() {
    use theme::{Lang, UiMode};

    let strategy_btn_label = |s: &'static str| -> &'static str {
        if s == "Projected V-Carve" {
            "Raster V-Carve · 2D / 3D"
        } else {
            s
        }
    };
    let four_axis = ["4+1 Indexed", "Simultaneous 4-Axis"];
    let five_axis = [
        "3+2 Indexed",
        "Surface Normal 5-Axis",
        "Swarf 5-Axis",
        "Geodesic Parallel",
        "5-Axis Pencil Tracing",
        "Simultaneous 5-Axis Roughing",
    ];

    // 1. Strategy picker modal filtering across Standard (23), Advanced (25), Expert (31).
    for (mode, expected_count) in [
        (UiMode::Standard, 23usize),
        (UiMode::Advanced, 25usize),
        (UiMode::Expert, 31usize),
    ] {
        let mut app = OpenMillApp::initial_state(None, None);
        app.ui_mode = mode;
        app.lang = Lang::Pl;
        app.show_add_op_modal = true;
        let ctx = egui::Context::default();
        let _ = run_headless_frame(&ctx, [1200.0, 900.0], vec![], |ctx| {
            app.show_strategy_picker_modal(ctx);
        });
        let out = run_headless_frame(&ctx, [1200.0, 900.0], vec![], |ctx| {
            app.show_strategy_picker_modal(ctx);
        });
        let texts = collect_texts(&out);
        let visible_strategies: Vec<&str> = crate::app::STRATEGIES
            .iter()
            .copied()
            .filter(|s| texts.iter().any(|t| t == strategy_btn_label(s)))
            .collect();
        assert_eq!(
            visible_strategies.len(),
            expected_count,
            "mode={mode:?} visible={visible_strategies:?} all_texts={texts:?}"
        );
        for s in four_axis {
            assert_eq!(
                visible_strategies.contains(&s),
                mode >= UiMode::Advanced,
                "{s} visibility mismatch in {mode:?}"
            );
        }
        for s in five_axis {
            assert_eq!(
                visible_strategies.contains(&s),
                mode >= UiMode::Expert,
                "{s} visibility mismatch in {mode:?}"
            );
        }
    }

    // 2. Tab & panel setting gating (default values) across Standard -> Advanced -> Expert.
    let render_all_tabs = |mode: UiMode| -> Vec<String> {
        let mut app = OpenMillApp::initial_state(None, None);
        app.ui_mode = mode;
        app.lang = Lang::Pl;
        app.selected_tool = Some(0);
        if app.machine_library.machines.is_empty() {
            app.machine_library.machines.push(app.job.machine.clone());
        }
        let rect_id = app
            .add_design_paths("Rect", vec![Path2::rectangle(0.0, 0.0, 20.0, 10.0).unwrap()])
            .unwrap();
        app.design.selected = vec![rect_id];
        // Add a default Adaptive Clearing op + dummy toolpath so Manufacturing panel renders Tiling/E14.
        app.add_operation_with_strategy("Adaptive Clearing");
        app.toolpaths[0].push(Toolpath::new(1, OperationType::Contour, "Dummy"));

        let ctx = egui::Context::default();
        let mut all = Vec::new();
        let size = [1400.0, 4200.0];

        // Setup (expand Settings & STEP collapsing section)
        let _ = click_label(&ctx, size, "Ustawienia CAM / STEP", |ctx| {
            app.show_setup_workspace(ctx);
        });
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_setup_workspace(ctx);
        })));

        // Design (expand 3D Relief + Import SVG/DXF collapsing sections)
        let _ = click_label(&ctx, size, "Komponent reliefu 3D", |ctx| {
            app.show_design_tab(ctx);
        });
        let _ = click_label(&ctx, size, "Import SVG / DXF", |ctx| {
            app.show_design_tab(ctx);
        });
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_design_tab(ctx);
        })));

        // Manufacturing (expand Mapowanie 3D / Walec (E14) when Advanced+)
        if mode >= UiMode::Advanced {
            let _ = click_label(&ctx, size, "Mapowanie 3D / Walec (E14)", |ctx| {
                app.show_cam_workspace(ctx);
            });
        }
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_cam_workspace(ctx);
        })));

        // Machines & Tools
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_machine_tab(ctx);
        })));
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_tools_tab(ctx);
        })));
        all
    };

    let has = |texts: &[String], needle: &str| texts.iter().any(|t| t.contains(needle));

    let std_texts = render_all_tabs(UiMode::Standard);
    // 3-axis & two-sided flip remain visible in Standard
    assert!(has(&std_texts, "Obróbka dwustronna (Flip)"));
    assert!(has(&std_texts, "Kostka W×D×H"));
    assert!(has(&std_texts, "Maks. kąt opasania"));
    // Advanced & Expert controls must be hidden in Standard
    for hidden in [
        "Siatka z pliku",
        "Limity przejazdu G53",
        "Napraw geometrię STEP",
        "+ Indeks",
        "Geometria maszyny",
        "Nesting (wieloarkuszowy)",
        "Tabliczki i arkusze",
        "Import meblarski",
        "Automatyzacja JSON (E15B)",
        "Kafelkowanie (Tiling)",
        "Owiń na walec",
        "Rzut po normalnej 5-osiowej",
        "Mapuj UV na model 3D",
        "Własny G-code operacji",
        "Głębokość i naddatki",
        "Tryb wejścia w materiał",
        "Transmisja CNC",
        "Oś A (Przechył)",
        "Oś C (Obrót)",
        "Odsunięcie punktu obrotu",
        "Eksport v1",
        "Dane skrawania (materiał × maszyna)",
    ] {
        assert!(!has(&std_texts, hidden), "Standard must hide {hidden:?}");
    }

    let adv_texts = render_all_tabs(UiMode::Advanced);
    for revealed_adv in [
        "Siatka z pliku",
        "Limity przejazdu G53",
        "Napraw geometrię STEP",
        "Nesting (wieloarkuszowy)",
        "Tabliczki i arkusze",
        "Import meblarski",
        "Automatyzacja JSON (E15B)",
        "Kafelkowanie (Tiling)",
        "Owiń na walec",
        "Głębokość i naddatki",
        "Tryb wejścia w materiał",
        "Transmisja CNC",
        "Oś A (Przechył)",
        "Eksport v1",
        "Dane skrawania (materiał × maszyna)",
        "Podziel na warstwy Z",
        "Przeciągnięcie po 2 szynach",
    ] {
        assert!(has(&adv_texts, revealed_adv), "Advanced must reveal {revealed_adv:?}");
    }
    for still_hidden_exp in [
        "+ Indeks",
        "Geometria maszyny",
        "Rzut po normalnej 5-osiowej",
        "Mapuj UV na model 3D",
        "Własny G-code operacji",
        "Oś C (Obrót)",
        "Odsunięcie punktu obrotu",
        "Częściowy import",
        "Spłaszcz niezerową wysokość DXF",
    ] {
        assert!(
            !has(&adv_texts, still_hidden_exp),
            "Advanced must still hide Expert control {still_hidden_exp:?}"
        );
    }

    let exp_texts = render_all_tabs(UiMode::Expert);
    for revealed_exp in [
        "+ Indeks",
        "Geometria maszyny",
        "Rzut po normalnej 5-osiowej",
        "Mapuj UV na model 3D",
        "Własny G-code operacji",
        "Oś C (Obrót)",
        "Odsunięcie punktu obrotu",
        "Częściowy import",
        "Spłaszcz niezerową wysokość DXF",
    ] {
        assert!(has(&exp_texts, revealed_exp), "Expert must reveal {revealed_exp:?}");
    }
}

#[test]
fn r2_downgrade_to_standard_preserves_loaded_higher_tier_ops_and_settings() {
    use theme::{Lang, UiMode};

    let mut app = OpenMillApp::initial_state(None, None);
    app.lang = Lang::Pl;
    app.ui_mode = UiMode::Expert;

    // 1. Higher-tier operations: Simultaneous 4-Axis (Advanced), Swarf 5-Axis (Expert),
    //    Adaptive Clearing with wall_stock_mm (Advanced), 2D Profile with raw gcode_command (Expert),
    //    5-Axis Drilling with tilted hole axis (Expert).
    app.add_operation_with_strategy("Simultaneous 4-Axis");
    app.job.operations[0].name = "Rot4Axis".into();
    app.add_operation_with_strategy("Swarf 5-Axis");
    app.job.operations[1].name = "Swarf5Axis".into();

    app.add_operation_with_strategy("Adaptive Clearing");
    let mut ac: openmill_core::AdaptiveClearingParams =
        openmill_core::decode_params(&app.job.operations[2].params).unwrap();
    ac.wall_stock_mm = Some(0.35);
    app.job.operations[2].params = serde_json::to_value(ac).unwrap();

    app.add_operation_with_strategy("2D Profile");
    app.job.operations[3].gcode_command = "G38.2 Z-5 F80".into();

    app.add_operation_with_strategy("5-Axis Drilling");
    let mut dr: openmill_core::DrillingParams =
        openmill_core::decode_params(&app.job.operations[4].params).unwrap();
    dr.holes.push(openmill_core::strategies::Hole {
        position: nalgebra::Point3::new(5.0, 5.0, 10.0),
        axis: nalgebra::Vector3::new(0.25, 0.0, 0.968),
        depth: 6.0,
    });
    app.job.operations[4].params = serde_json::to_value(dr).unwrap();

    // 2. Higher-tier settings with non-default values across Setup, Design, Machines, Tools.
    app.job.fixtures.push(openmill_core::Fixture {
        rotation_deg: [12.0, -8.0, 0.0],
        ..openmill_core::Fixture::new_box("TiltedClamp", [8.0, 8.0, 6.0], [30.0, 0.0, 0.0])
    });
    app.selected_fixture = Some(0);
    app.job.machine_travel_reference = Some(openmill_core::MachineTravelReference::default());
    app.job.machine.geometry = openmill_core::MachineGeometry {
        bodies: vec![openmill_core::MachineBody {
            mount: openmill_core::MachineMount::SpindleHead,
            solid: openmill_core::Fixture::new_box("Head", [20.0, 20.0, 20.0], [0.0, 0.0, 80.0]),
            check_tool: true,
            check_workpiece: false,
        }],
        pairs: Vec::new(),
    };
    app.job.add_setup(
        "SideA",
        openmill_core::WorkSide::Indexed,
        "G56",
        openmill_core::WorkOriginPreset::TopCenter,
        None,
    )
    .unwrap();
    app.job.stock = openmill_core::StockDef::MeshFile {
        path: "cast_blank.stl".into(),
    };
    app.job.settings.step_import.heal_geometry = true;
    app.design.import_options.allow_partial = true;
    app.design.import_options.allow_flatten_elevation = true;
    let img = openmill_core::RasterImage {
        width: 4,
        height: 4,
        pixels: vec![0, 255, 255, 0].repeat(4),
    };
    app.design.source_image = Some(app.job.assets.insert(img).unwrap());
    app.design.trace.fill_holes_pixels = 5;
    app.job.tools[0].tool_change_gcode = Some("G43 H1".into());
    app.selected_tool = Some(0);

    // Now DOWNGRADE to Standard!
    app.ui_mode = UiMode::Standard;

    let ctx = egui::Context::default();
    let size = [1400.0, 3200.0];
    let has = |texts: &[String], needle: &str| texts.iter().any(|t| t.contains(needle));

    // A. Strategy picker modal STILL hides 4/5-axis strategies when downgraded
    app.show_add_op_modal = true;
    let modal_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_strategy_picker_modal(ctx);
    }));
    assert!(!has(&modal_texts, "Simultaneous 4-Axis"));
    assert!(!has(&modal_texts, "Swarf 5-Axis"));
    app.show_add_op_modal = false;

    // B. CAM Operations Tree & Operation Inspector preserve higher-tier ops & settings
    for (op_idx, expected_text) in [
        (0usize, "Rot4Axis"),
        (1usize, "Swarf5Axis"),
        (2usize, "Głębokość i naddatki"),
        (3usize, "Własny G-code operacji"),
        (4usize, "Oś na zewnątrz"),
    ] {
        app.selected_op = Some(op_idx);
        let cam_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_cam_workspace(ctx);
        }));
        assert!(
            has(&cam_texts, expected_text),
            "op[{op_idx}] missing {expected_text:?} after downgrade; got {cam_texts:?}"
        );
        if op_idx <= 1 {
            assert!(
                has(&cam_texts, "zachowana do edycji") && (has(&cam_texts, "ZAAW") || has(&cam_texts, "EKSP")),
                "op[{op_idx}] must show tier notice & badge in inspector"
            );
        }
    }

    // C. Setup preserves MeshFile, Indexed setup, G53, Machine geometry, Fixture tilt, STEP heal_geometry
    let _ = click_label(&ctx, size, "Ustawienia CAM / STEP", |ctx| {
        app.show_setup_workspace(ctx);
    });
    let setup_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_setup_workspace(ctx);
    }));
    for needle in [
        "cast_blank.stl",
        "SideA",
        "Limity przejazdu G53",
        "Geometria maszyny",
        "Pochylenie",
        "Napraw geometrię STEP",
    ] {
        assert!(has(&setup_texts, needle), "Setup must preserve {needle:?} in Standard");
    }

    // D. Design preserves partial SVG/DXF, flatten elevation, and trace fill holes.
    // Let background bitmap-trace preview settle first so layout height stabilizes before clicking "Import SVG / DXF".
    let _ = run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_design_tab(ctx);
    });
    std::thread::sleep(std::time::Duration::from_millis(80));
    let _ = run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_design_tab(ctx);
    });
    let _ = click_label(&ctx, size, "Import SVG / DXF", |ctx| {
        app.show_design_tab(ctx);
    });
    let design_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_design_tab(ctx);
    }));
    for needle in [
        "Częściowy import",
        "Spłaszcz niezerową wysokość DXF",
        "Wypełnij otwory do",
    ] {
        assert!(
            has(&design_texts, needle),
            "Design must preserve {needle:?} in Standard; got {design_texts:?}"
        );
    }

    // E. Tools preserves tool_change_gcode
    let tools_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_tools_tab(ctx);
    }));
    assert!(has(&tools_texts, "Własny G-code wymiany narzędzia"));

    // Verify underlying data was never stripped
    assert_eq!(app.job.operations.len(), 5);
    assert_eq!(app.job.operations[1].strategy, "Swarf 5-Axis");
    assert!(matches!(app.job.stock, openmill_core::StockDef::MeshFile { .. }));
    assert!(app.job.settings.step_import.heal_geometry);
}

#[test]
fn r3_tier_palette_and_full_crate_forbidden_color_audit() {
    fn rgb_to_hsv(c: egui::Color32) -> (f32, f32, f32) {
        let r = c.r() as f32 / 255.0;
        let g = c.g() as f32 / 255.0;
        let b = c.b() as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let s = if max <= 1e-6 { 0.0 } else { d / max };
        let h = if d <= 1e-6 {
            0.0
        } else if (max - r).abs() <= 1e-6 {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if (max - g).abs() <= 1e-6 {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        (h, s, max)
    }

    // 1. Category colors follow Gray / Yellow-Gold / Orange-Amber palette and are non-forbidden.
    let std_c = theme::TIER_STANDARD_COLOR;
    let adv_c = theme::TIER_ADVANCED_COLOR;
    let exp_c = theme::TIER_EXPERT_COLOR;
    assert_ne!(std_c, adv_c);
    assert_ne!(adv_c, exp_c);
    assert_ne!(std_c, exp_c);
    for c in [
        std_c,
        theme::TIER_STANDARD_BG,
        adv_c,
        theme::TIER_ADVANCED_BG,
        exp_c,
        theme::TIER_EXPERT_BG,
    ] {
        assert!(!theme::is_forbidden_color32(c), "Forbidden tier color: {c:?}");
    }
    let (_, std_s, _) = rgb_to_hsv(std_c);
    let (adv_h, adv_s, _) = rgb_to_hsv(adv_c);
    let (exp_h, exp_s, _) = rgb_to_hsv(exp_c);
    assert!(std_s < 0.20, "Standard tier must be neutral gray, got S={std_s}");
    assert!((40.0..=55.0).contains(&adv_h) && adv_s > 0.60, "Advanced tier must be yellow/gold, got H={adv_h} S={adv_s}");
    assert!((15.0..=35.0).contains(&exp_h) && exp_s > 0.60, "Expert tier must be orange/amber, got H={exp_h} S={exp_s}");

    // 2. Full-crate recursive static color audit across ALL openmill-ui/src/**/*.{rs,wgsl}.
    fn collect_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect_files(&path, out);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e == "rs" || e == "wgsl")
            {
                out.push(path);
            }
        }
    }

    let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_files(&src_root, &mut files);
    files.sort();
    assert!(files.len() >= 45, "Expected full openmill-ui/src scan, found {}", files.len());

    let banned_named = [
        concat!("Color32::", "GREEN"),
        concat!("Color32::", "LIGHT_GREEN"),
        concat!("Color32::", "DARK_GREEN"),
        concat!("Color32::", "PURPLE"),
        concat!("Color32::", "VIOLET"),
        concat!("Color32::", "CYAN"),
        concat!("Color32::", "TEAL"),
    ];

    let mut violations: Vec<String> = Vec::new();

    for path in &files {
        let rel = path.strip_prefix(&src_root).unwrap_or(path).display().to_string();
        let raw = std::fs::read_to_string(path).unwrap();
        let is_wgsl = path.extension().and_then(|e| e.to_str()) == Some("wgsl");
        let is_theme_rs = rel.replace('\\', "/") == "app/theme.rs";
        let is_this_test = rel.replace('\\', "/") == "app/design/interaction_tests.rs";

        for (line_idx, raw_line) in raw.lines().enumerate() {
            let line_no = line_idx + 1;
            // Skip theme.rs #[cfg(test)] which explicitly asserts bad colors fail is_forbidden_ui_color.
            if is_theme_rs && raw_line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            // Strip line comments so documentation words don't trigger.
            let line = raw_line.split("//").next().unwrap_or("");
            if line.trim().is_empty() {
                continue;
            }

            // A. Named forbidden Color32 constants (skip self-check concat lines in interaction_tests).
            if !is_this_test {
                for tok in banned_named {
                    if line.contains(tok) {
                        violations.push(format!("{rel}:{line_no}: forbidden token {tok}"));
                    }
                }
            }

            // B. Color32::from_rgb(r, g, b) & Color32::from_rgba_{unmultiplied,premultiplied}(r, g, b, a)
            for prefix in [
                "Color32::from_rgb(",
                "Color32::from_rgba_unmultiplied(",
                "Color32::from_rgba_premultiplied(",
            ] {
                let mut rest = line;
                while let Some(pos) = rest.find(prefix) {
                    rest = &rest[pos + prefix.len()..];
                    if let Some(end) = rest.find(')') {
                        let inside = &rest[..end];
                        let nums: Vec<f32> = inside
                            .split(',')
                            .take(3)
                            .filter_map(|p| {
                                p.trim()
                                    .trim_end_matches("u8")
                                    .parse::<u8>()
                                    .ok()
                                    .map(|v| v as f32 / 255.0)
                            })
                            .collect();
                        if nums.len() == 3 && theme::is_forbidden_ui_color(nums[0], nums[1], nums[2]) {
                            violations.push(format!("{rel}:{line_no}: forbidden {prefix}{inside})"));
                        }
                    }
                }
            }

            // C. WGSL vec3<f32>(...) / vec3(...) in .wgsl or embedded shader strings (.rs)
            let scan_vec3 = is_wgsl
                || rel.contains("marching_cubes")
                || line.contains("vec3<f32>(");
            if scan_vec3 {
                for prefix in ["vec3<f32>(", "vec3("] {
                    let mut rest = line;
                    while let Some(pos) = rest.find(prefix) {
                        rest = &rest[pos + prefix.len()..];
                        if let Some(end) = rest.find(')') {
                            let inside = &rest[..end];
                            let parts: Vec<&str> = inside.split(',').map(str::trim).collect();
                            if parts.len() == 3 && parts.iter().all(|p| p.contains('.')) {
                                if let (Ok(r), Ok(g), Ok(b)) = (
                                    parts[0].parse::<f32>(),
                                    parts[1].parse::<f32>(),
                                    parts[2].parse::<f32>(),
                                ) {
                                    // Skip geometric unit/cube corners and normalized light/direction vectors.
                                    let is_geom_vec = line.contains("normalize(")
                                        || line.contains("corners")
                                        || ((r == 0.0 || r == 1.0)
                                            && (g == 0.0 || g == 1.0)
                                            && (b == 0.0 || b == 1.0)
                                            && !line.contains("color")
                                            && !line.contains("albedo")
                                            && !line.contains("palette"));
                                    if !is_geom_vec
                                        && (0.0..=1.0).contains(&r)
                                        && (0.0..=1.0).contains(&g)
                                        && (0.0..=1.0).contains(&b)
                                        && theme::is_forbidden_ui_color(r, g, b)
                                    {
                                        violations.push(format!("{rel}:{line_no}: forbidden {prefix}{inside})"));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // D. Rust [f32; 3] / [f32; 4] RGB float literals
            if !is_wgsl {
                let mut rest = line;
                while let Some(open) = rest.find('[') {
                    rest = &rest[open + 1..];
                    if let Some(close) = rest.find(']') {
                        let inside = &rest[..close];
                        let parts: Vec<&str> = inside.split(',').map(str::trim).collect();
                        if (parts.len() == 3 || parts.len() == 4)
                            && parts.iter().all(|p| p.contains('.'))
                        {
                            let parsed: Vec<f32> = parts
                                .iter()
                                .filter_map(|p| p.trim_end_matches("f32").trim_end_matches("_f32").parse::<f32>().ok())
                                .collect();
                            if parsed.len() == parts.len()
                                && parsed.iter().all(|v| (0.0..=1.0).contains(v))
                            {
                                let is_geom = (parsed[..3] == [0.0, 1.0, 0.0]
                                    || line.trim_start().starts_with("axis:")
                                    || line.trim_start().starts_with("normal:"))
                                    && !line.contains("color")
                                    && !line.contains("COLOR");
                                if !is_geom && theme::is_forbidden_ui_color(parsed[0], parsed[1], parsed[2]) {
                                    violations.push(format!("{rel}:{line_no}: forbidden float RGB [{inside}]"));
                                }
                            }
                        }
                    }
                }
            }

            // E. Integer [r, g, b] layer/theme colors on lines mentioning layer/color
            if !is_wgsl && (line.contains("layer") || line.contains("color") || line.contains("Color")) {
                let mut rest = line;
                while let Some(open) = rest.find('[') {
                    rest = &rest[open + 1..];
                    if let Some(close) = rest.find(']') {
                        let inside = &rest[..close];
                        let parts: Vec<&str> = inside.split(',').map(str::trim).collect();
                        if parts.len() == 3 && parts.iter().all(|p| !p.contains('.')) {
                            if let (Ok(r), Ok(g), Ok(b)) = (
                                parts[0].parse::<u8>(),
                                parts[1].parse::<u8>(),
                                parts[2].parse::<u8>(),
                            ) {
                                if theme::is_forbidden_ui_color(
                                    r as f32 / 255.0,
                                    g as f32 / 255.0,
                                    b as f32 / 255.0,
                                ) {
                                    violations.push(format!("{rel}:{line_no}: forbidden RGB [{inside}]"));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Forbidden mint/green/turquoise/purple colors found in openmill-ui/src:\n{}",
        violations.join("\n")
    );
}

#[test]
fn r4_bilingual_pl_en_tooltips_and_header_language_switcher() {
    use theme::{Lang, UiMode};

    let mut app = OpenMillApp::initial_state(None, None);
    app.ui_mode = UiMode::Expert;
    app.lang = Lang::Pl;
    app.add_operation_with_strategy("2D Profile");
    app.selected_op = Some(0);
    // Add diverse ToolShape variants to verify bilingual tool parameter labels & tooltips.
    app.job.tools.push(Tool {
        id: 11,
        name: "V90".into(),
        shape: ToolShape::ChamferMill {
            tip_diameter: 0.2,
            diameter: 6.0,
            taper_angle: 90.0,
            flute_length: 12.0,
        },
        flutes: 2,
        shank_diameter: 6.0,
        overall_length: 45.0,
        holder: None,
        presets: vec![],
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    });
    app.job.tools.push(Tool {
        id: 12,
        name: "Drill5".into(),
        shape: ToolShape::Drill {
            diameter: 5.0,
            point_angle: 118.0,
            flute_length: 30.0,
        },
        flutes: 2,
        shank_diameter: 5.0,
        overall_length: 55.0,
        holder: None,
        presets: vec![],
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    });
    app.job.tools.push(Tool {
        id: 13,
        name: "Drag".into(),
        shape: ToolShape::DiamondDrag {
            included_angle_deg: 120.0,
            tip_radius_mm: 0.1,
            spring_preload_mm: 1.0,
            flute_length: 10.0,
        },
        flutes: 1,
        shank_diameter: 6.0,
        overall_length: 50.0,
        holder: None,
        presets: vec![],
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    });

    let ctx = egui::Context::default();
    let size = [1400.0, 1400.0];
    let has = |texts: &[String], needle: &str| texts.iter().any(|t| t.contains(needle));

    let collect_tab_texts = |app: &mut OpenMillApp| -> Vec<String> {
        let mut all = Vec::new();
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_top_header(ctx);
            app.show_setup_workspace(ctx);
        })));
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_design_tab(ctx);
        })));
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_cam_workspace(ctx);
        })));
        all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_machine_tab(ctx);
        })));
        for t_idx in 0..app.job.tools.len() {
            app.selected_tool = Some(t_idx);
            all.extend(collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
                app.show_tools_tab(ctx);
            })));
        }
        all
    };

    // 1. Verify Polish UI labels & tooltip hover in Lang::Pl
    let pl_texts = collect_tab_texts(&mut app);
    for pl_needle in [
        "Materiał i półfabrykat",
        "Rysunek wektorowy",
        "Operacje CAM",
        "Biblioteka maszyn",
        "Biblioteka narzędzi",
        "Ugięcie sprężyny:",
        "Kąt wierzchołka:",
        "Śr. wierzchołka:",
    ] {
        assert!(has(&pl_texts, pl_needle), "Missing PL UI label {pl_needle:?}");
    }
    let pl_hover = hover_label(&ctx, size, "Siatka z pliku", |ctx| {
        app.show_setup_workspace(ctx);
    });
    assert!(
        has(&pl_hover, "STL/3MF") && has(&pl_hover, "odlewu"),
        "Expected Polish hover tooltip for Stock Mesh File, got {pl_hover:?}"
    );

    // 2. Click header language toggle button ("EN") -> switches to Lang::En
    let _ = click_label(&ctx, size, "EN", |ctx| {
        app.show_top_header(ctx);
    });
    assert_eq!(app.lang, Lang::En);

    // 3. Re-render all tabs in Lang::En and verify labels & tooltips switched to English
    let en_texts = collect_tab_texts(&mut app);
    for en_needle in [
        "Stock & material",
        "Vector drawing",
        "CAM operations",
        "Machine library",
        "Tool library",
        "Spring preload:",
        "Point angle:",
        "Tip diameter:",
    ] {
        assert!(has(&en_texts, en_needle), "Missing EN UI label {en_needle:?}");
    }
    let en_hover = hover_label(&ctx, size, "Mesh File", |ctx| {
        app.show_setup_workspace(ctx);
    });
    assert!(
        has(&en_hover, "STL/3MF") && has(&en_hover, "watertight"),
        "Expected English hover tooltip for Stock Mesh File, got {en_hover:?}"
    );

    // 4. Toggle back to Polish via header "PL" button
    let _ = click_label(&ctx, size, "PL", |ctx| {
        app.show_top_header(ctx);
    });
    assert_eq!(app.lang, Lang::Pl);
}

#[test]
fn r1_two_rail_sweep_multi_and_slice_to_z_layers_ui() {
    let mut app = OpenMillApp::initial_state(None, None);
    app.lang = theme::Lang::En;
    app.ui_mode = theme::UiMode::Advanced;

    // 2 drive rails + 2 cross-section vectors => 4 selected vectors (>= 3)
    let r1 = app
        .add_design_paths(
            "Rail1",
            vec![Path2::polyline(vec![[0.0, 0.0], [30.0, 0.0]], false).unwrap()],
        )
        .unwrap();
    let r2 = app
        .add_design_paths(
            "Rail2",
            vec![Path2::polyline(vec![[0.0, 20.0], [30.0, 20.0]], false).unwrap()],
        )
        .unwrap();
    let cs1 = app
        .add_design_paths(
            "CrossA",
            vec![Path2::polyline(vec![[0.0, 0.0], [5.0, 4.0], [10.0, 0.0]], false).unwrap()],
        )
        .unwrap();
    let cs2 = app
        .add_design_paths(
            "CrossB",
            vec![Path2::polyline(vec![[0.0, 0.0], [5.0, 8.0], [10.0, 0.0]], false).unwrap()],
        )
        .unwrap();
    app.design.selected = vec![r1, r2, cs1, cs2];

    let ctx = egui::Context::default();
    let size = [1200.0, 1400.0];

    // Open the 3D Relief Component collapsing section and click Two Rail Sweep
    let _ = click_label(&ctx, size, "3D Relief Component", |ctx| {
        app.show_design_tab(ctx);
    });
    let _ = click_label(&ctx, size, "Two Rail Sweep", |ctx| {
        app.show_design_tab(ctx);
    });
    assert_eq!(app.job.relief.components.len(), 1);
    assert_eq!(app.job.relief.components[0].name, "Two Rail Sweep");
    let baked = app.job.relief.bake(&app.job.vectors, &app.job.assets).unwrap();
    let (z_min, z_max) = baked.z_range();
    assert!(
        z_max - z_min > 4.0,
        "Expected multi-cross-section sweep peak > 4 mm, got {z_min}..{z_max}"
    );

    // Slice to Z Layers into 2.5 mm slabs
    app.design.relief_slice_thickness_mm = 2.5;
    let _ = click_label(&ctx, size, "Slice to Z Layers", |ctx| {
        app.show_design_tab(ctx);
    });
    assert!(
        app.job.relief.components.len() >= 3,
        "Expected >= 3 Z slices, got {}",
        app.job.relief.components.len()
    );
    assert!(app.job.relief.components[0].name.starts_with("Slice Z1"));
    assert!(app.log.iter().any(|l| l.contains("Relief slice #1/")));
}

#[test]
fn r1_xy_arcs_all_controllers_cutting_data_and_mesh_stock_ui() {
    use theme::{Lang, UiMode};

    let mut app = OpenMillApp::initial_state(None, None);
    app.lang = Lang::En;
    app.ui_mode = UiMode::Advanced;
    let ctx = egui::Context::default();
    let size = [1300.0, 1400.0];

    // 1. Machine tab: xy_arcs checkbox is visible for Fanuc, Mach3, Mach4, Centroid (all 7 controllers).
    for ctrl in ["Fanuc", "Mach3", "Mach4", "Centroid"] {
        let mut m = app.job.machine.clone();
        m.name = format!("Test {ctrl}");
        m.post_processor = ctrl.into();
        app.machine_library.machines = vec![m];
        let out = run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_machine_tab(ctx);
        });
        let texts = collect_texts(&out);
        assert!(
            texts.iter().any(|t| t == "XY arcs G02/G03 (0.01 mm)"),
            "{ctrl} missing XY arcs checkbox"
        );
    }
    // Click XY arcs checkbox on Centroid machine and verify post_config.xy_arcs toggles true
    let _ = click_label(&ctx, size, "XY arcs G02/G03 (0.01 mm)", |ctx| {
        app.show_machine_tab(ctx);
    });
    assert!(app.machine_library.machines[0].post_config.xy_arcs);

    // 2. Tools tab: ToolLibraryDocument E2 cutting data & per-machine T assignment UI
    app.selected_tool = Some(0);
    let _ = click_label(&ctx, size, "Material & Machine Cutting Data (E2)", |ctx| {
        app.show_tools_tab(ctx);
    });
    let _ = click_label(&ctx, size, "Initialize E2 Data", |ctx| {
        app.show_tools_tab(ctx);
    });
    assert!(app.tool_library_doc.is_some());
    let _ = click_label(&ctx, size, "+ Add Rule (material × machine)", |ctx| {
        app.show_tools_tab(ctx);
    });
    let _ = click_label(&ctx, size, "Apply to job", |ctx| {
        app.show_tools_tab(ctx);
    });
    assert!(
        app.log.iter().any(|l| l.contains("Applied E2 tool library to job")),
        "Expected E2 apply log, got {:?}",
        app.log
    );

    // 3. Setup tab: StockDef::MeshFile valid closed STL + explicit open mesh error display
    let dir = tempfile::tempdir().unwrap();
    let valid_stl = dir.path().join("stock_box.stl");
    std::fs::write(
        &valid_stl,
        include_bytes!("../../../../openmill-core/tests/fixtures/box_mm.stl"),
    )
    .unwrap();
    let (blob, mesh) = crate::import_task::load_stock_mesh_blob(&valid_stl).unwrap();
    app.job.stock = StockDef::MeshFile {
        path: valid_stl.to_string_lossy().into_owned(),
    };
    app.stock_blob = Some(blob);
    app.stock_mesh = Some(mesh);
    app.stock_mesh_error = None;

    let ok_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_setup_workspace(ctx);
    }));
    assert!(ok_texts.iter().any(|t| t.contains("stock_box.stl")));
    assert!(ok_texts.iter().any(|t| t.contains("Δ")));

    // Open / non-watertight STL must fail load_stock_mesh_blob and surface error in UI
    let open_stl = dir.path().join("open.stl");
    let open_mesh = parry3d::shape::TriMesh::new(
        vec![
            nalgebra::Point3::new(0.0, 0.0, 0.0),
            nalgebra::Point3::new(10.0, 0.0, 0.0),
            nalgebra::Point3::new(0.0, 10.0, 0.0),
        ],
        vec![[0, 1, 2]],
    );
    std::fs::write(&open_stl, crate::stl_export::mesh_to_binary_stl(&open_mesh).unwrap()).unwrap();
    let err = match crate::import_task::load_stock_mesh_blob(&open_stl) {
        Ok(_) => panic!("Open single-triangle STL must fail stock mesh validation"),
        Err(e) => e,
    };
    app.stock_mesh_error = Some(format!("Stock mesh error: {err:#}"));
    let err_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_setup_workspace(ctx);
    }));
    assert!(err_texts.iter().any(|t| t.contains("Stock mesh error")));
}

#[test]
fn r2_fluidnc_zero_pivot_offset_hides_expert_control_in_standard_mode() {
    use theme::{Lang, UiMode};

    let shipped_json: serde_json::Value =
        serde_json::from_str(include_str!("../../../../machines/fluidnc_3axis_router.json"))
            .expect("valid JSON in fluidnc_3axis_router.json");
    assert_eq!(shipped_json["name"], "FluidNC 3-Axis Router");
    assert_eq!(
        shipped_json["pivot_offset"],
        serde_json::json!([0.0, 0.0, 0.0])
    );

    let mut fluidnc = openmill_core::kinematics::default_machines::default_trunnion_config();
    fluidnc.name = "FluidNC 3-Axis Router".into();
    fluidnc.post_processor = "FluidNC".into();
    fluidnc.pivot_offset = nalgebra::Vector3::zeros();
    assert_eq!(fluidnc.pivot_offset, nalgebra::Vector3::zeros());

    let mut app = OpenMillApp::initial_state(None, None);
    app.ui_mode = UiMode::Standard;
    app.machine_library.machines = vec![fluidnc.clone()];
    let ctx = egui::Context::default();
    let size = [1300.0, 1400.0];

    for lang in [Lang::Pl, Lang::En] {
        app.lang = lang;
        let texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
            app.show_machine_tab(ctx);
        }));
        assert!(
            texts.iter().any(|t| t.contains("FluidNC 3-Axis Router")),
            "FluidNC card should render in {lang:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("Odsunięcie punktu obrotu") || t.contains("Pivot Offset")),
            "Zero pivot_offset must not leak Expert Pivot Offset in Standard mode ({lang:?}): {texts:?}"
        );
    }

    // Standard default (0, 0, -50) also remains hidden in Standard mode.
    app.lang = Lang::En;
    app.machine_library.machines[0].pivot_offset = nalgebra::Vector3::new(0.0, 0.0, -50.0);
    let default_neg50_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_machine_tab(ctx);
    }));
    assert!(
        !default_neg50_texts
            .iter()
            .any(|t| t.contains("Pivot Offset")),
        "Default (0, 0, -50) pivot_offset must not show in Standard mode"
    );

    // Custom pivot_offset triggers downgrade preservation in Standard mode.
    app.machine_library.machines[0].pivot_offset = nalgebra::Vector3::new(1.0, 0.0, -50.0);
    let custom_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_machine_tab(ctx);
    }));
    assert!(
        custom_texts.iter().any(|t| t.contains("Pivot Offset")),
        "Custom pivot_offset should remain visible in Standard mode via downgrade preservation"
    );

    // FluidNC [0, 0, 0] still shows Pivot Offset in Expert mode.
    app.machine_library.machines[0] = fluidnc;
    app.ui_mode = UiMode::Expert;
    let expert_texts = collect_texts(&run_headless_frame(&ctx, size, vec![], |ctx| {
        app.show_machine_tab(ctx);
    }));
    assert!(
        expert_texts.iter().any(|t| t.contains("Pivot Offset")),
        "Pivot Offset must be visible in Expert mode"
    );
}

#[test]
fn e2_initialize_links_tools_and_apply_to_job_remaps_t_number_and_op_tool_id() {
    use theme::{Lang, UiMode};

    let mut app = OpenMillApp::initial_state(None, None);
    app.lang = Lang::En;
    app.ui_mode = UiMode::Advanced;
    assert_eq!(app.job.tools[0].id, 1);
    assert!(app.job.tools[0].library.is_none());

    let op: openmill_core::Operation = serde_json::from_value(serde_json::json!({
        "name": "E2 Remap Op",
        "tool_id": 1,
        "strategy": "2D Profile",
        "params": {},
        "spindle_speed": 10000.0,
        "enabled": true
    }))
    .unwrap();
    app.job.operations.push(op);
    app.selected_tool = Some(0);

    let ctx = egui::Context::default();
    let size = [1300.0, 1400.0];

    let _ = click_label(&ctx, size, "Material & Machine Cutting Data (E2)", |ctx| {
        app.show_tools_tab(ctx);
    });
    let _ = click_label(&ctx, size, "Initialize E2 Data", |ctx| {
        app.show_tools_tab(ctx);
    });

    let doc = app
        .tool_library_doc
        .as_mut()
        .expect("tool_library_doc initialized");
    let link = app.job.tools[0]
        .library
        .as_ref()
        .expect("Initialize E2 Data must link job.tools[0].library");
    assert_eq!(link.tool_uid, "legacy-tool-1");

    let active_machine = app.job.machine.name.clone();
    let assign = doc
        .assignments
        .iter_mut()
        .find(|a| a.tool_uid == "legacy-tool-1" && a.machine_id == active_machine)
        .expect("assignment for active machine");
    assign.t_number = 7;

    let _ = click_label(&ctx, size, "Apply to job", |ctx| {
        app.show_tools_tab(ctx);
    });

    assert_eq!(app.job.tools[0].id, 7);
    assert_eq!(
        app.job.tools[0]
            .library
            .as_ref()
            .expect("tool stays linked")
            .tool_uid,
        "legacy-tool-1"
    );
    assert_eq!(app.job.operations[0].tool_id, 7);
    assert!(
        app.log
            .iter()
            .any(|l| l.contains("Applied E2 tool library to job")),
        "Expected E2 apply log, got {:?}",
        app.log
    );
}
