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
        },
        openmill_core::import::step::StepFace {
            id: 2,
            solid: Some(2),
            surface: "cylinder",
            triangles: 1..2,
            color_rgb: Some([60, 130, 220]),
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
