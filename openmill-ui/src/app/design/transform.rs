use super::*;
use anyhow::{ensure, Result};
use openmill_core::geometry2d::entity_bounds;

pub(super) struct TransformInput {
    centre: Option<Point2>,
    move_xy: Point2,
    scale: Point2,
    proportional: bool,
    degrees: f64,
}

impl Default for TransformInput {
    fn default() -> Self {
        Self {
            centre: None,
            move_xy: [0.; 2],
            scale: [100.; 2],
            proportional: true,
            degrees: 0.,
        }
    }
}

impl OpenMillApp {
    pub(super) fn transform_controls(&mut self, ui: &mut egui::Ui, editable: bool) {
        let lang = self.lang;
        ui.collapsing(
            tr(lang, "Przekształć zaznaczenie", "Transform selection"),
            |ui| {
                ui.horizontal(|ui| {
                    theme::tier_badge(ui, theme::UiMode::Standard, lang);
                    ui.weak(tr(lang, "Transformacje 2D", "2D transforms"))
                        .on_hover_text(tooltips::tip_for("design_gizmo", lang));
                });
                let input = &mut self.design.transform_input;
                let fields = |ui: &mut egui::Ui, xy: &mut Point2| {
                    for (v, prefix) in xy.iter_mut().zip(["X ", "Y "]) {
                        ui.add(
                            egui::DragValue::new(v)
                                .speed(0.1)
                                .range(-1e7..=1e7)
                                .prefix(prefix)
                                .suffix(" mm"),
                        );
                    }
                };
                ui.label(tr(
                    lang,
                    "Przesunięcie po obrocie",
                    "Translation after rotation",
                ));
                ui.horizontal_wrapped(|ui| fields(ui, &mut input.move_xy));
                ui.checkbox(
                    &mut input.proportional,
                    tr(lang, "Skaluj proporcjonalnie", "Lock aspect ratio"),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut input.scale[0])
                            .speed(0.5)
                            .range(0.001..=1e6)
                            .prefix("X ")
                            .suffix(" %"),
                    );
                    if input.proportional {
                        input.scale[1] = input.scale[0];
                    } else {
                        ui.add(
                            egui::DragValue::new(&mut input.scale[1])
                                .speed(0.5)
                                .range(0.001..=1e6)
                                .prefix("Y ")
                                .suffix(" %"),
                        );
                    }
                    ui.add(
                        egui::DragValue::new(&mut input.degrees)
                            .speed(1.)
                            .range(-360. ..=360.)
                            .suffix("°"),
                    );
                });
                let mut custom = input.centre.is_some();
                if ui
                    .checkbox(
                        &mut custom,
                        tr(
                            lang,
                            "Własny środek skali i obrotu",
                            "Custom scale and rotation centre",
                        ),
                    )
                    .changed()
                {
                    input.centre = custom.then_some([0.; 2]);
                }
                if let Some(p) = &mut input.centre {
                    ui.horizontal_wrapped(|ui| fields(ui, p));
                } else {
                    ui.weak(tr(
                        lang,
                        "Środek wspólnej ramki zaznaczenia.",
                        "Uses the shared selection centre.",
                    ));
                }
                if ui
                    .add_enabled(
                        editable,
                        egui::Button::new(tr(
                            lang,
                            "Zastosuj do zaznaczenia",
                            "Apply to selection",
                        )),
                    )
                    .clicked()
                {
                    let r = self.transform_objects();
                    self.design_result(r);
                }
            },
        );
    }

    fn transform_objects(&mut self) -> Result<()> {
        let doc = &self.job.vectors;
        let ids = &self.design.selected;
        ensure!(
            !ids.is_empty(),
            tr(self.lang, "Wybierz obiekty.", "Choose objects")
        );
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut indices = vec![];
        for (i, e) in doc
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| ids.contains(&e.id))
        {
            ensure!(
                doc.layers
                    .iter()
                    .any(|l| l.id == e.layer_id && l.visible && !l.locked),
                tr(
                    self.lang,
                    "Warstwa jest ukryta lub zablokowana.",
                    "Hidden or locked layer"
                )
            );
            let (a, b) = entity_bounds(e, doc.tolerance_mm)?;
            for k in 0..2 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
            }
            indices.push(i);
        }
        ensure!(
            indices.len() == ids.len(),
            tr(self.lang, "Brak wybranego wektora.", "Missing vector")
        );
        let input = &self.design.transform_input;
        let [x, y] = input
            .centre
            .unwrap_or_else(|| std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5));
        let [sx, sy] = input.scale.map(|s| s / 100.);
        let [dx, dy] = input.move_xy;
        let change = Affine2::translate(-x, -y)
            .then(Affine2::scale(sx, sy))
            .then(Affine2::rotate(input.degrees))
            .then(Affine2::translate(x + dx, y + dy));
        let mut pending = Vec::new();
        for index in indices {
            let e = &doc.entities[index];
            let next = e.transform.then(change);
            if e.transform == next {
                continue;
            }
            for path in &e.paths {
                let points = path.flatten(doc.tolerance_mm, next)?;
                ensure!(
                    points.iter().flatten().all(|v| v.abs() <= 1e8),
                    tr(
                        self.lang,
                        "Przekształcony rysunek wykracza poza zakres.",
                        "Transformed drawing out of range"
                    )
                );
            }
            pending.push((index, next));
        }
        for (i, next) in pending {
            let e = &mut self.job.vectors.entities[i];
            e.transform = next;
            e.revision = e.revision.wrapping_add(1);
        }
        self.design.fit = true;
        self.design.transform_input = Default::default();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_rotate_translate_share_one_pivot_and_undo_step() {
        let mut app = OpenMillApp::initial_state(None, None);
        for x in [0., 8.] {
            let id = app
                .job
                .vectors
                .add("R", vec![Path2::rectangle(x, 0., 2., 2.).unwrap()]);
            app.design.selected.push(id);
        }
        app.history.reset(&app.job);
        app.design.transform_input.scale = [200., 100.];
        app.design.transform_input.degrees = 90.;
        app.design.transform_input.move_xy = [-2., 1.];
        app.transform_objects().unwrap();
        for (e, p) in app.job.vectors.entities.iter().zip([[4., -8.], [4., 8.]]) {
            let q = e.transform.apply(e.paths[0].start);
            assert!((q[0] - p[0]).hypot(q[1] - p[1]) < 1e-10);
        }
        assert!(app.history.undo(&mut app.job));
        assert!(app
            .job
            .vectors
            .entities
            .iter()
            .all(|e| e.transform == Affine2::default()));
    }
}
