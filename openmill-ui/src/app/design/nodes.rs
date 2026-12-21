use super::{egui, snap::Snap, theme, tr, Curve2, Point2};
use openmill_core::geometry2d::{NodeEdit, VectorEntity};

/// Hit-test the original press, not the last move in the frame. egui
/// can deliver press, motion and release together and report no drag, or
/// assign the drag to the canvas under the latest pointer position.
#[derive(Default)]
pub(super) struct NodeDrag {
    origin: Option<egui::Pos2>,
    captured: Option<egui::Id>,
    moving: bool,
}

impl NodeDrag {
    pub fn begin_frame(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let (press, pointer, cancelled) = ui.input(|input| {
            let press = input.events.iter().rev().find_map(|e| match e {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                } => Some(*pos),
                _ => None,
            });
            let cancel = input.key_pressed(egui::Key::Escape)
                || !input.focused
                || !(input.pointer.primary_down()
                    || input.pointer.button_released(egui::PointerButton::Primary));
            (press, input.pointer.interact_pos(), cancel)
        });
        if cancelled {
            *self = Self::default();
            return;
        }
        if let Some(p) = press {
            *self = Self::default();
            if rect.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id()) {
                self.origin = Some(p);
            }
        }
        if let (Some(a), Some(p)) = (self.origin, pointer) {
            self.moving |= p.distance(a) > 4.;
        }
    }

    fn moved(&mut self, response: &egui::Response) -> bool {
        if self.captured.is_none()
            && self
                .origin
                .is_some_and(|p| response.interact_rect.contains(p))
        {
            self.captured = Some(response.id);
        }
        self.moving && self.captured == Some(response.id)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn edit(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    lang: theme::Lang,
    index: usize,
    entity: &mut VectorEntity,
    tolerance: f64,
    screen: impl Fn(Point2) -> egui::Pos2,
    snap: Option<&Snap>,
    drag: &mut NodeDrag,
) -> anyhow::Result<bool> {
    let inverse = entity.transform.inverse()?;
    let pos = |p| screen(entity.transform.apply(p));
    let rect = |p| egui::Rect::from_center_size(pos(p), egui::vec2(11., 11.));
    let mut changed = false;
    let mut cut = None;
    for (j, path) in entity.paths.iter_mut().enumerate() {
        let mut action = None;
        let mut reverse = false;
        let n = path.node_count();
        let id = ui.id().with((&entity.id, j));
        for (i, p) in std::iter::once(path.start)
            .chain(path.segments.iter().map(Curve2::end))
            .take(n)
            .enumerate()
        {
            let target = |snap: &Snap, moving| {
                let q = snap
                    .target(moving)
                    .map(|q| {
                        painter.circle_stroke(
                            screen(q),
                            6.,
                            egui::Stroke::new(2_f32, theme::ACCENT_YELLOW),
                        );
                        q
                    })
                    .unwrap_or(snap.raw);
                inverse.apply(q)
            };
            let mut handle = |k, anchor, point| {
                painter.line_segment(
                    [pos(anchor), pos(point)],
                    egui::Stroke::new(1_f32, theme::TEXT_MUTED),
                );
                painter.rect_filled(rect(point).shrink(2.), 1., theme::ACCENT_AMBER);
                let r = ui.interact(rect(point), id.with((i, k)), egui::Sense::drag());
                if let Some(s) = snap.filter(|_| drag.moved(&r)) {
                    action = Some((i, NodeEdit::Control(k, target(s, None))));
                }
            };
            match path.segments.get(i) {
                Some(Curve2::Quadratic { control, end }) => {
                    handle(0, p, *control);
                    painter.line_segment(
                        [pos(*end), pos(*control)],
                        egui::Stroke::new(1_f32, theme::TEXT_MUTED),
                    );
                }
                Some(Curve2::Cubic {
                    control1,
                    control2,
                    end,
                }) => {
                    handle(0, p, *control1);
                    handle(1, *end, *control2);
                }
                _ => {}
            }
            painter.circle_filled(pos(p), 3.5, theme::TEXT_PRIMARY);
            let r = ui.interact(rect(p), id.with(i), egui::Sense::click_and_drag());
            if let Some(s) = snap.filter(|_| drag.moved(&r)) {
                let local = target(s, Some((index, j, i)));
                if local != p {
                    action = Some((i, NodeEdit::Move(local)));
                }
            }
            r.context_menu(|ui| {
                if path.closed || i < path.segments.len() {
                    ui.menu_button(tr(lang,"Następny odcinek","Next segment"),|ui| {
                        for (op,pl,en) in [
                            (NodeEdit::Line,"Linia","Line"),
                            (NodeEdit::Semicircle,"Półokrąg","Semicircle"),
                            (NodeEdit::Bezier,"Bézier (łuk w przybliżeniu)","Bézier (approximate arcs)"),
                        ] {
                            if ui.button(tr(lang,pl,en)).clicked() {
                                action=Some((i,op));
                                ui.close_menu();
                            }
                        }
                    });
                }
                if n>2 && (path.closed || (i>0 && i+1<n)) {
                    for (op,pl,en) in [
                        (NodeEdit::Smooth,"Wygładź połączenie","Smooth join"),
                        (NodeEdit::Corner,"Utwórz naroże","Make corner")
                    ] {
                        if ui.button(tr(lang,pl,en))
                            .on_hover_text(tr(lang,"Zamienia oba odcinki na krzywe Béziera. Uchwyty można potem edytować oddzielnie.",
                            "Converts both segments to Béziers. Handles can then be edited independently.")).clicked() {
                            action=Some((i,op));
                            ui.close_menu();
                        }
                    }
                }
                if path.closed {
                    if ui.button(tr(lang,"Ustaw początek tutaj","Start here")).clicked() {
                        action=Some((i,NodeEdit::SetStart));
                        ui.close_menu();
                    }
                } else {
                    ui.menu_button(tr(lang,"Zamknij kontur","Close contour"), |ui| {
                        for (op,pl,en) in [
                            (NodeEdit::CloseLine,"Linią","Straight line"),
                            (NodeEdit::CloseSmooth,"Gładką krzywą","Smooth curve"),
                            (NodeEdit::CloseSnap,"Przesuń koniec do początku","Move end to start")
                        ] {
                            if ui.button(tr(lang,pl,en)).clicked() {
                                action=Some((i,op));
                                ui.close_menu();
                            }
                        }
                    });
                }
                if (path.closed || (i>0 && i+1<n)) && ui.button(tr(lang,"Rozetnij tutaj","Cut here")).clicked(){
                    cut=Some((j,i));
                    ui.close_menu();
                }
                if ui
                    .add_enabled(
                        path.closed || i < path.segments.len(),
                        egui::Button::new(tr(
                            lang,
                            "Podziel następny odcinek na pół",
                            "Split next segment in half",
                        )),
                    )
                    .clicked()
                {
                    action = Some((i, NodeEdit::SplitAfter));
                    ui.close_menu();
                }
                if ui
                    .add_enabled(
                        n > 1,
                        egui::Button::new(tr(lang, "Usuń węzeł", "Remove node")),
                    )
                    .clicked()
                {
                    action = Some((i, NodeEdit::Remove));
                    ui.close_menu();
                }
                if ui
                    .button(tr(lang, "Odwróć kierunek", "Reverse path"))
                    .clicked()
                {
                    reverse = true;
                    ui.close_menu();
                }
            });
        }
        let next = if let Some((i, edit)) = action {
            path.edit_node(i, edit, tolerance, entity.transform)?
        } else if reverse {
            path.reversed()
        } else {
            continue;
        };
        if *path != next {
            *path = next;
            entity.revision = entity.revision.wrapping_add(1);
            changed = true;
        }
    }
    if let Some((j, i)) = cut {
        let paths = entity.paths[j].cut_at(i, tolerance, entity.transform)?;
        entity.paths.splice(j..=j, paths);
        entity.revision = entity.revision.wrapping_add(1);
        changed = true;
    }
    Ok(changed)
}
