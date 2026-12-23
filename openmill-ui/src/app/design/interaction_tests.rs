//! Exercise the real canvas, including egui hit testing and pointer capture.
//! No window, GPU, global autosave or access to the user's projects.
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2};
use openmill_core::geometry2d::Guide;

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
    let created = app.import_multicolor_trace(&bmp_path).unwrap();
    assert_eq!(created, 2);
    assert_eq!(app.design.selected.len(), 2);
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
    app.selected_op = Some(0);
    app.action_optimize_selected_toolpaths();
    assert_eq!(app.toolpaths[0].len(), 1);
    assert!(app.log.iter().any(|l| l.contains("G0")));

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
