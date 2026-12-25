use super::*;
use openmill_core::geometry2d::deform_selection;

impl OpenMillApp {
    pub(super) fn envelope_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.collapsing(
            tr(lang, "Deformacja obwiednią", "Envelope distortion"),
            |ui| {
                ui.horizontal(|ui| {
                    theme::tier_badge(ui, theme::UiMode::Standard, lang);
                    ui.weak(tr(
                        lang,
                        "Przesunięcia naroży wspólnej ramki w mm. Oryginały pozostaną na miejscu.",
                        "Corner offsets of the shared frame in mm. Originals stay in place.",
                    ));
                });
                for (i, pl, en) in [
                    (3, "Góra lewa", "Top left"),
                    (2, "Góra prawa", "Top right"),
                    (0, "Dół lewy", "Bottom left"),
                    (1, "Dół prawy", "Bottom right"),
                ] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr(lang, pl, en));
                        for (v, prefix) in self.design.envelope[i].iter_mut().zip(["ΔX ", "ΔY "])
                        {
                            ui.add(
                                egui::DragValue::new(v)
                                    .speed(0.1)
                                    .range(-1e7..=1e7)
                                    .prefix(prefix),
                            );
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr(lang, "Wyzeruj", "Reset")).clicked() {
                        self.design.envelope = [[0.; 2]; 4];
                    }
                    if ui
                        .add_enabled(
                            self.active_layer_editable() && self.design.envelope != [[0.; 2]; 4],
                            egui::Button::new(tr(lang, "Utwórz kopie", "Create copies")),
                        )
                        .clicked()
                    {
                        let result = self.apply_envelope();
                        self.design_result(result);
                    }
                });
                ui.weak(tr(
                    lang,
                    "Wygięte kontury są przybliżane poliliniami z tolerancją rysunku.",
                    "Bent contours become polylines at drawing tolerance.",
                ));
            },
        );
    }

    fn apply_envelope(&mut self) -> anyhow::Result<()> {
        let doc = &self.job.vectors;
        anyhow::ensure!(
            self.active_layer_editable()
                && doc.entities.len() + self.design.selected.len() <= 10_000,
            tr(
                self.lang,
                "Sprawdź warstwę docelową i limit obiektów.",
                "Check the destination layer and object limit"
            )
        );
        let entities = self
            .design
            .selected
            .iter()
            .map(|id| {
                let e = doc
                    .entities
                    .iter()
                    .find(|e| &e.id == id)
                    .ok_or_else(|| {
                        anyhow::anyhow!(tr(self.lang, "Brak wybranego konturu.", "Missing contour"))
                    })?;
                anyhow::ensure!(
                    doc.layers.iter().any(|l| l.id == e.layer_id && l.visible),
                    tr(self.lang, "Kontur znajduje się na ukrytej warstwie.", "Hidden contour")
                );
                Ok(e)
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let groups = deform_selection(&entities, self.design.envelope, doc.tolerance_mm)?;
        let mut copies = vec![];
        for (src, paths) in entities.into_iter().zip(groups) {
            let mut copy = src.clone();
            copy.id = openmill_core::job::new_entity_id();
            copy.name = format!(
                "{} · {}",
                src.name,
                tr(self.lang, "deformacja", "distorted")
            );
            copy.layer_id = self.design.layer.clone();
            copy.paths = paths;
            copy.transform = Affine2::default();
            copy.revision = 0;
            copy.source_image_id = None;
            copy.source_trace = None;
            copy.source_text = None;
            copies.push(copy);
        }
        self.design.selected = copies.iter().map(|e| e.id.clone()).collect();
        self.job.vectors.entities.extend(copies);
        self.design.fit = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_creates_separate_objects_or_nothing_and_is_undoable() {
        let mut app = OpenMillApp::initial_state(None, None);
        for x in [0., 5.] {
            let id = app
                .job
                .vectors
                .add("R", vec![Path2::rectangle(x, 0., 4., 3.).unwrap()]);
            app.design.selected.push(id);
        }
        app.history.reset(&app.job);
        app.design.envelope[2] = [-10., 0.];
        assert!(app.apply_envelope().is_err());
        assert_eq!(app.job.vectors.entities.len(), 2);
        app.design.envelope[2] = [3., 0.];
        app.apply_envelope().unwrap();
        assert_eq!(app.job.vectors.entities.len(), 4);
        assert_eq!(app.design.selected.len(), 2);
        assert!(app.history.undo(&mut app.job));
        assert_eq!(app.job.vectors.entities.len(), 2);
    }
}
