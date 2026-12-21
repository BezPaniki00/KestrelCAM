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
