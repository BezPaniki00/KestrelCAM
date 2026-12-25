use super::{egui, snap::Snap, theme, tr, OpenMillApp, Point2};
use openmill_core::geometry2d::{Dimension, Guide};

fn label(d: &Dimension) -> String {
    let mm = (d.end[0] - d.start[0]).hypot(d.end[1] - d.start[1]);
    if d.inches {
        format!("{:.5} in", mm / 25.4)
    } else {
        format!("{mm:.3} mm")
    }
}

impl OpenMillApp {
    pub(super) fn pin_dimension(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.design.measure else {
            return;
        };
        let (Some(start), Some(end)) = (m.start, m.end) else {
            return;
        };
        let d = Dimension {
            start,
            end,
            inches: self.design.measure_inches,
        };
        let dimensions = &mut self.job.vectors.dimensions;
        if ui
            .add_enabled(
                !dimensions.contains(&d) && dimensions.len() < 1000,
                egui::Button::new(tr(self.lang, "Zapisz wymiar", "Keep dimension")),
            )
            .on_hover_text(tr(
                self.lang,
                "Wymiar pozostanie w tych punktach rysunku.",
                "The endpoints stay at these drawing coordinates.",
            ))
            .clicked()
        {
            dimensions.push(d);
            self.design.show_dimensions = true;
            self.design.measure = None;
        }
    }

    pub(super) fn annotation_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let guides = &mut self.job.vectors.guides;
        ui.horizontal(|ui| {
            theme::tier_badge(ui, theme::UiMode::Standard, lang);
            ui.checkbox(
                &mut self.design.show_guides,
                tr(
                    lang,
                    "Pokaż prowadnice i przyciągaj",
                    "Show and snap to guides",
                ),
            );
        });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.design.guide_vertical, true, "X");
            ui.selectable_value(&mut self.design.guide_vertical, false, "Y");
            ui.add(
                egui::DragValue::new(&mut self.design.guide_mm)
                    .speed(0.1)
                    .suffix(" mm")
                    .range(-1e7..=1e7),
            );
            let g = Guide {
                vertical: self.design.guide_vertical,
                position_mm: self.design.guide_mm,
            };
            if ui
                .add_enabled(
                    !guides.contains(&g) && guides.len() < 1000,
                    egui::Button::new(tr(lang, "Dodaj", "Add")),
                )
                .clicked()
            {
                guides.push(g);
                self.design.show_guides = true;
            }
        });
        let dimensions = &mut self.job.vectors.dimensions;
        egui::ScrollArea::vertical()
            .max_height(280.)
            .show(ui, |ui| {
                let mut remove = None;
                for (i, g) in guides.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(if g.vertical { "X" } else { "Y" });
                        ui.add(
                            egui::DragValue::new(&mut g.position_mm)
                                .speed(0.1)
                                .suffix(" mm")
                                .range(-1e7..=1e7),
                        );
                        if ui.small_button(tr(lang, "Usuń", "Remove")).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    guides.remove(i);
                }
                ui.separator();
                ui.checkbox(
                    &mut self.design.show_dimensions,
                    tr(lang, "Pokaż wymiary", "Show dimensions"),
                );
                let mut remove = None;
                for (i, d) in dimensions.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(label(d))
                            .on_hover_text(format!("{:?} → {:?} mm", d.start, d.end));
                        ui.checkbox(&mut d.inches, "in");
                        if ui.small_button(tr(lang, "Usuń", "Remove")).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    dimensions.remove(i);
                }
            });
        ui.weak(tr(
            lang,
            "Zapis w OMP. Prowadnice i wymiary nie są frezowane.",
            "Saved with the drawing. Guides and dimensions are excluded from milling.",
        ));
    }

    pub(super) fn paint_annotations(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        screen: impl Fn(Point2) -> egui::Pos2,
        mut snap: Option<&mut Snap>,
    ) {
        if self.design.show_guides {
            for g in &self.job.vectors.guides {
                let p = screen([g.position_mm; 2]);
                let ends = if g.vertical {
                    [egui::pos2(p.x, rect.top()), egui::pos2(p.x, rect.bottom())]
                } else {
                    [egui::pos2(rect.left(), p.y), egui::pos2(rect.right(), p.y)]
                };
                painter.line_segment(ends, egui::Stroke::new(1_f32, theme::TEXT_MUTED));
                if let Some(s) = &mut snap {
                    s.guide(g.vertical, g.position_mm);
                }
            }
        }
        if !self.design.show_dimensions {
            return;
        }
        for d in &self.job.vectors.dimensions {
            let (a, b) = (screen(d.start), screen(d.end));
            if a == b {
                continue;
            }
            let delta = (b - a).normalized();
            let offset = egui::vec2(delta.y, -delta.x);
            let pen = egui::Stroke::new(1_f32, theme::TEXT_PRIMARY);
            for p in [a, b] {
                painter.line_segment([p + offset * 3., p + offset * 27.], pen);
                let tick = (delta + offset) * 3.;
                painter.line_segment([p + offset * 20. - tick, p + offset * 20. + tick], pen);
            }
            painter.line_segment([a + offset * 20., b + offset * 20.], pen);
            let galley =
                painter.layout_no_wrap(label(d), egui::FontId::monospace(12.), theme::TEXT_PRIMARY);
            let origin = a + (b - a) * 0.5 + offset * 20. - galley.size() * 0.5;
            painter.rect_filled(
                egui::Rect::from_min_size(origin, galley.size()).expand(3.),
                3.,
                theme::BG_CARD,
            );
            painter.galley(origin, galley, theme::TEXT_PRIMARY);
        }
    }
}
