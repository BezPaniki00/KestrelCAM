use super::*;
use anyhow::{ensure, Result};

pub(super) struct StrokeTools {
    pub trimming: bool,
    length: f64,
    pitch: f64,
    angle: f64,
    variation: f64,
    extend: f64,
    pub sharp: bool,
}
impl Default for StrokeTools {
    fn default() -> Self {
        Self {
            trimming: false,
            length: 5.,
            pitch: 1.,
            angle: 30.,
            variation: 0.3,
            extend: 1.,
            sharp: false,
        }
    }
}

impl OpenMillApp {
    pub(super) fn trim_at_pointer(&mut self, point: Point2) -> Result<()> {
        let ids = &self.design.selected;
        ensure!(
            ids.len() >= 2,
            tr(
                self.lang,
                "Wybierz obiekt docelowy i obiekt tnący.",
                "Choose a target and a cutting object"
            )
        );
        let doc = &self.job.vectors;
        let i = doc
            .entities
            .iter()
            .position(|e| e.id == ids[0])
            .ok_or_else(|| {
                anyhow::anyhow!(tr(self.lang, "Brak wybranego konturu.", "Missing contour"))
            })?;
        let e = &doc.entities[i];
        ensure!(
            doc.layers
                .iter()
                .any(|l| l.id == e.layer_id && l.visible && !l.locked),
            tr(
                self.lang,
                "Warstwa jest zablokowana lub ukryta.",
                "Layer is locked or hidden"
            )
        );
        let tol = doc.tolerance_mm;
        let mut hit = None;
        let mut best = 6. / self.design.zoom;
        for (j, p) in e.paths.iter().enumerate() {
            let points = p.flatten(tol, e.transform)?;
            for k in 0..points.len() - usize::from(!p.closed) {
                let [x, y] = points[k];
                let [u, v] = points[(k + 1) % points.len()];
                let (dx, dy) = (u - x, v - y);
                let t = (((point[0] - x) * dx + (point[1] - y) * dy) / (dx * dx + dy * dy))
                    .clamp(0., 1.);
                let d = (point[0] - x - t * dx).hypot(point[1] - y - t * dy);
                if d < best {
                    best = d;
                    hit = Some((j, k));
                }
            }
        }
        let (path, edge) = hit.ok_or_else(|| {
            anyhow::anyhow!(tr(
                self.lang,
                "Kliknij na pierwszym obiekcie.",
                "Click on the first selected object."
            ))
        })?;
        let cutters = doc.profile_paths(&ids[1..])?;
        let pieces = e.paths[path].trim_interval(e.transform, tol, edge, point, &cutters)?;
        let back = e.transform.inverse()?;
        let local = pieces
            .iter()
            .map(|p| {
                let q = p.transformed(back)?;
                q.flatten(tol, e.transform)?;
                Ok(q)
            })
            .collect::<Result<Vec<_>>>()?;
        let e = &mut self.job.vectors.entities[i];
        e.paths.splice(path..=path, local);
        e.revision = e.revision.wrapping_add(1);
        self.design.strokes.trimming = false;
        Ok(())
    }

    pub(super) fn stroke_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.collapsing(tr(lang,"Przytnij lub wydłuż","Trim or extend"),|ui| {
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Standard, lang);
                ui.weak(tr(lang, "Edycja konturów", "Contour editing"));
            });
            if ui.add_enabled(self.design.selected.len()>=2,egui::Button::new(tr(lang,"Przytnij kliknięciem","Click to trim"))).clicked() {
                self.design.strokes.trimming=true;
                self.design.edit_nodes=false;
                self.design.measure=None;
                self.design.drawing=None;
            }
            ui.weak(tr(lang,"Zaznacz linie, a na końcu z Ctrl wybierz zamknięty obiekt tnący. Powstanie kopia z polilinii.",
                "Select strokes, then Ctrl-click a closed mask last. The result is a polyline copy."));
            ui.horizontal_wrapped(|ui|{
                for (outside,pl,en) in [(false,"Zachowaj wnętrze","Keep inside"),(true,"Zachowaj zewnętrze","Keep outside")]{
                    if ui.add_enabled(self.design.selected.len()>=2 && self.active_layer_editable(),egui::Button::new(tr(lang,pl,en))).clicked(){
                        let r=self.trim_copy(outside);
                        self.design_result(r);
                    }
                }
            });
            ui.weak(tr(lang,"Wydłuż otwarty kontur wzdłuż stycznej.","Extend an open contour along its tangent."));
            ui.horizontal_wrapped(|ui|{
                ui.add(egui::DragValue::new(&mut self.design.strokes.extend).range(0.001..=1e6).speed(0.1).suffix(" mm"));
                for (start,pl,en) in [(true,"Początek","Start"),(false,"Koniec","End")] {
                    if ui.add_enabled(self.active_layer_editable(),egui::Button::new(tr(lang,pl,en))).clicked() {
                        let r=self.extend_copy(start);
                        self.design_result(r);
                    }
                }
            });
        });
        ui.collapsing(tr(lang, "Tekstura wektorowa", "Vector texture"), |ui| {
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Standard, lang);
                ui.weak(tr(
                    lang,
                    "Odcinki zostaną przycięte do zaznaczonego obszaru z pominięciem otworów.",
                    "Strokes are clipped to the selected region, excluding holes.",
                ));
            });
            let editable = self.active_layer_editable();
            let t = &mut self.design.strokes;
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(lang, "Kierunek", "Direction"));
                ui.add(
                    egui::DragValue::new(&mut t.angle)
                        .speed(1.)
                        .range(-360. ..=360.)
                        .suffix("°"),
                );
            });
            for (p, pl, en) in [
                (&mut t.length, "Długość", "Length"),
                (&mut t.pitch, "Rozstaw", "Pitch"),
            ] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(lang, pl, en));
                    ui.add(
                        egui::DragValue::new(p)
                            .range(0.001..=1e6)
                            .speed(0.1)
                            .suffix(" mm"),
                    );
                });
            }
            ui.add(egui::Slider::new(&mut t.variation, 0.0..=0.9).text(tr(
                lang,
                "Zmienność",
                "Variation",
            )));
            let name = tr(lang, "Tekstura", "Texture");
            if ui
                .add_enabled(
                    editable,
                    egui::Button::new(tr(lang, "Utwórz teksturę", "Create texture")),
                )
                .clicked()
            {
                let paths = self
                    .job
                    .vectors
                    .region(&self.design.selected)
                    .and_then(|r| r.line_texture(t.angle, t.pitch, t.length, t.variation));
                let result = paths.and_then(|paths| self.add_design_paths(name, paths).map(|_| ()));
                self.design_result(result);
            }
        });
    }

    fn extend_copy(&mut self, start: bool) -> Result<()> {
        let doc = &self.job.vectors;
        let mut copy = vec![];
        for id in &self.design.selected {
            let e = doc
                .entities
                .iter()
                .find(|e| &e.id == id)
                .ok_or_else(|| {
                    anyhow::anyhow!(tr(self.lang, "Brak wybranego konturu.", "Missing contour"))
                })?;
            ensure!(
                doc.layers.iter().any(|l| l.id == e.layer_id && l.visible),
                tr(self.lang, "Kontur znajduje się na ukrytej warstwie.", "Hidden contour")
            );
            for path in &e.paths {
                copy.push(path.transformed(e.transform)?.extend_tangent(
                    start,
                    self.design.strokes.extend,
                    doc.tolerance_mm,
                )?);
            }
        }
        self.add_design_paths(tr(self.lang, "Wydłużone", "Extended"), copy)?;
        Ok(())
    }

    fn trim_copy(&mut self, outside: bool) -> Result<()> {
        let (mask, strokes) = self
            .design
            .selected
            .split_last()
            .ok_or_else(|| {
                anyhow::anyhow!(tr(self.lang, "Brak obiektu tnącego.", "Missing mask"))
            })?;
        let doc = &self.job.vectors;
        let region = doc.region(std::slice::from_ref(mask))?;
        let paths = doc
            .profile_paths(strokes)?
            .into_iter()
            .map(|(mut p, closed)| {
                if closed {
                    p.push(p[0]);
                }
                p
            })
            .collect::<Vec<_>>();
        let clipped = region.trim_strokes(&paths, outside)?;
        self.add_design_paths(tr(self.lang, "Przycięte", "Trimmed"), clipped)?;
        Ok(())
    }
}
