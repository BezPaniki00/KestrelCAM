//! Numeric drafting and freehand input. The unfinished stroke is transient.
use super::*;
use std::f64::consts::TAU;

pub(super) struct DrawingTools {
    origin: Point2,
    radius: f64,
    count: usize,
    ratio: f64,
    angle: f64,
    sweep: f64,
    bezier: [Point2; 4],
    next_point: Point2,
    pub freehand: bool,
    pub capturing: bool,
}
impl Default for DrawingTools {
    fn default() -> Self {
        Self {
            origin: [0.; 2],
            radius: 5.,
            count: 5,
            ratio: 0.5,
            angle: 0.,
            sweep: 90.,
            bezier: [[0., 0.], [0., 10.], [10., 10.], [10., 0.]],
            next_point: [0.; 2],
            freehand: false,
            capturing: false,
        }
    }
}
impl DrawingTools {
    fn radial(&self, star: bool) -> anyhow::Result<Path2> {
        anyhow::ensure!(
            (3..=512).contains(&self.count)
                && self.radius > 0.
                && self.ratio > 0.
                && self.ratio < 1.,
            "Invalid polygon"
        );
        let n = self.count * if star { 2 } else { 1 };
        Path2::polyline(
            (0..n)
                .map(|i| {
                    let (s, c) = (self.angle.to_radians() + TAU * i as f64 / n as f64).sin_cos();
                    let r = if star && i % 2 != 0 {
                        self.radius * self.ratio
                    } else {
                        self.radius
                    };
                    [self.origin[0] + r * c, self.origin[1] + r * s]
                })
                .collect(),
            true,
        )
    }
    fn arc(&self) -> anyhow::Result<Path2> {
        anyhow::ensure!(
            self.sweep.abs() > 0. && self.sweep.abs() <= 360.,
            "Choose a non-zero sweep up to 360°"
        );
        let start = self.angle.to_radians();
        let (s, c) = start.sin_cos();
        Ok(Path2 {
            start: [
                self.origin[0] + self.radius * c,
                self.origin[1] + self.radius * s,
            ],
            segments: vec![Curve2::Arc {
                center: self.origin,
                radii: [self.radius; 2],
                rotation: 0.,
                start,
                sweep: self.sweep.to_radians(),
            }],
            closed: self.sweep.abs() == 360.,
        })
    }
    fn cubic(&self) -> Path2 {
        let [start, control1, control2, end] = self.bezier;
        Path2 {
            start,
            segments: vec![Curve2::Cubic {
                control1,
                control2,
                end,
            }],
            closed: false,
        }
    }
}

fn xy(ui: &mut egui::Ui, p: &mut Point2) {
    for (number, prefix) in p.iter_mut().zip(["X ", "Y "]) {
        ui.add(
            egui::DragValue::new(number)
                .speed(0.1)
                .range(-1e7..=1e7)
                .prefix(prefix)
                .suffix(" mm"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_primitives_keep_centres_orientation_and_curves() {
        let mut d = DrawingTools {
            origin: [3., 2.],
            radius: 4.,
            sweep: -90.,
            angle: 90.,
            ..Default::default()
        };
        let p = d.arc().unwrap();
        assert_eq!(p.end(), [7., 2.]);
        assert!((p.start[0] - 3.).abs() < 1e-10);
        assert_eq!(p.start[1], 6.);
        d.sweep = 0.;
        assert!(d.arc().is_err());
        assert_eq!(d.radial(false).unwrap().node_count(), 5);
        let star = d.radial(true).unwrap();
        assert_eq!(star.node_count(), 10);
        let [x, y] = star.segments[0].end();
        assert!(((x - 3.).hypot(y - 2.) - 2.).abs() < 1e-10);
        assert!(matches!(d.cubic().segments[0], Curve2::Cubic { .. }));
    }
}

impl OpenMillApp {
    pub(super) fn drawing_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let mut create = None;
        let tools = &mut self.design.draft;
        let [w, h] = self.design.size;
        ui.horizontal_wrapped(|ui| {
            let [x, y] = tools.origin;
            let name = tr(lang, "Prostokąt", "Rectangle");
            if ui
                .button(name)
                .on_hover_text(tooltips::tip_for("design_rectangle", lang))
                .clicked()
            {
                create = Some((name, Path2::rectangle(x, y, w, h)));
            }
            let name = tr(lang, "Elipsa", "Ellipse");
            if ui
                .button(name)
                .on_hover_text(tooltips::tip_for("design_circle", lang))
                .clicked()
            {
                create = Some((
                    name,
                    Ok(Path2::ellipse(
                        [x + w * 0.5, y + h * 0.5],
                        [w * 0.5, h * 0.5],
                    )),
                ));
            }
        });
        ui.collapsing(tr(lang,"Położenie, łuk, wielokąt i krzywa","Position, arc, polygon and curve"),|ui| {
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Standard, lang);
                ui.weak(tr(lang,"X/Y to lewy dolny narożnik dla prostokąta i elipsy lub środek dla pozostałych figur.","X/Y sets the lower left of a rectangle or ellipse and the centre of radial shapes."));
            });
            ui.horizontal_wrapped(|ui|xy(ui,&mut tools.origin));
            ui.horizontal_wrapped(|ui|{
                ui.add(egui::DragValue::new(&mut tools.radius).speed(0.1).range(0.001..=1e6).prefix("R ").suffix(" mm"));
                let name=tr(lang,"Okrąg","Circle");
                if ui.button(name).on_hover_text(tooltips::tip_for("design_circle", lang)).clicked(){create=Some((name,Ok(Path2::ellipse(tools.origin,[tools.radius;2]))));}
            });
            ui.horizontal_wrapped(|ui|{
                ui.label(tr(lang,"Kąt początkowy","Start angle"));
                ui.add(egui::DragValue::new(&mut tools.angle).speed(1.).range(-360. ..=360.).suffix("°"));
            });
            ui.horizontal_wrapped(|ui|{
                ui.label(tr(lang,"Rozwarcie","Sweep"));
                ui.add(egui::DragValue::new(&mut tools.sweep).speed(1.).range(-360. ..=360.).suffix("°"));
                let name=tr(lang,"Łuk","Arc");
                if ui.button(name).on_hover_text(tooltips::tip_for("design_arc", lang)).clicked(){create=Some((name,tools.arc()));}
            });
            ui.horizontal_wrapped(|ui|{
                ui.label(tr(lang,"Boki lub ramiona","Sides or tips"));
                ui.add(egui::DragValue::new(&mut tools.count).range(3..=512));
            });
            ui.add(egui::Slider::new(&mut tools.ratio,0.01..=0.99).text(tr(lang,"Promień r/R","Radius r/R")));
            ui.horizontal_wrapped(|ui|{
                for (name,star,tip_key) in [
                    (tr(lang,"Wielokąt foremny","Regular polygon"),false,"design_polygon"),
                    (tr(lang,"Gwiazda","Star"),true,"design_star"),
                ] {
                    if ui.button(name).on_hover_text(tooltips::tip_for(tip_key, lang)).clicked(){create=Some((name,tools.radial(star)));}
                }
            });
            ui.collapsing(tr(lang,"Krzywa Béziera","Bézier curve"),|ui|{
                for (name,p) in [tr(lang,"Początek","Start"),tr(lang,"Uchwyt 1","Handle 1"),tr(lang,"Uchwyt 2","Handle 2"),tr(lang,"Koniec","End")].into_iter().zip(&mut tools.bezier){
                    ui.horizontal_wrapped(|ui|{ui.label(name);xy(ui,p);});
                }
                if ui.button(tr(lang,"Dodaj krzywą","Add curve")).on_hover_text(tooltips::tip_for("design_bezier", lang)).clicked(){create=Some(("Bézier",Ok(tools.cubic())));}
            });
        });
        if let Some((name, result)) = create {
            self.add_draft(name, result);
        }
        if self.design.drawing.is_none() {
            ui.horizontal_wrapped(|ui| {
                for (label, freehand, tip_key) in [
                    (
                        tr(
                            lang,
                            "Rysuj polilinię lub wielokąt",
                            "Draw polyline / polygon",
                        ),
                        false,
                        "design_polyline",
                    ),
                    (tr(lang, "Szkic odręczny", "Freehand"), true, "design_freehand"),
                ] {
                    if ui.button(label).on_hover_text(tooltips::tip_for(tip_key, lang)).clicked() {
                        self.design.measure = None;
                        self.design.draft.freehand = freehand;
                        self.design.draft.capturing = false;
                        self.design.drawing = Some(vec![]);
                    }
                }
            });
        }
        if let Some(points) = &mut self.design.drawing {
            if self.design.draft.freehand {
                ui.weak(tr(
                    lang,
                    "Przeciągnij po rysunku. Zatwierdź linię albo zamknij szkic. Esc anuluje.",
                    "Drag on the canvas. Finish the stroke or close it. Escape cancels.",
                ));
                if ui
                    .button(tr(lang, "Zacznij od nowa", "Start over"))
                    .clicked()
                {
                    points.clear();
                }
            } else {
                ui.weak(tr(
                    lang,
                    "Klikaj punkty lub wpisz X/Y. Alt wyłącza przyciąganie. Esc anuluje.",
                    "Click points or type X/Y. Alt disables snapping. Escape cancels.",
                ));
                ui.horizontal_wrapped(|ui| {
                    xy(ui, &mut self.design.draft.next_point);
                    let p = self.design.draft.next_point;
                    if ui
                        .add_enabled(
                            points.last() != Some(&p),
                            egui::Button::new(tr(lang, "Dodaj punkt", "Add point")),
                        )
                        .clicked()
                    {
                        points.push(p);
                    }
                });
                if ui
                    .add_enabled(
                        !points.is_empty(),
                        egui::Button::new(tr(lang, "Cofnij punkt", "Undo point")),
                    )
                    .clicked()
                {
                    points.pop();
                }
            }
            let count = points.len();
            ui.horizontal_wrapped(|ui| {
                for (label, closed) in [
                    (tr(lang, "Zamknij wielokąt", "Close polygon"), true),
                    (tr(lang, "Zakończ linię", "Finish open"), false),
                ] {
                    if ui
                        .add_enabled(
                            count >= if closed { 3 } else { 2 },
                            egui::Button::new(label),
                        )
                        .clicked()
                    {
                        let points = self.design.drawing.clone().unwrap_or_default();
                        let name = if closed {
                            tr(lang, "Wielokąt", "Polygon")
                        } else {
                            tr(lang, "Polilinia", "Polyline")
                        };
                        self.add_draft(name, Path2::polyline(points, closed));
                        if self.design.error.is_none() {
                            self.design.drawing = None;
                        }
                    }
                }
            });
        }
    }

    fn add_draft(&mut self, name: &str, path: anyhow::Result<Path2>) {
        let result = path.and_then(|p| {
            p.flatten(self.job.vectors.tolerance_mm, Affine2::default())?;
            self.add_design_paths(name, vec![p])?;
            Ok(())
        });
        self.design_result(result);
    }

    pub(super) fn freehand_input(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        world: impl Fn(egui::Pos2) -> Point2,
    ) {
        let Some(points) = &mut self.design.drawing else {
            return;
        };
        let capturing = &mut self.design.draft.capturing;
        let min_step = 2. / self.design.zoom;
        if !ui.input(|i| i.focused) {
            *capturing = false;
            return;
        }
        let events = ui.input(|i| i.events.clone());
        {
            for event in &events {
                let (p, finish) = match *event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } => {
                        *capturing = points.is_empty()
                            && rect.contains(pos)
                            && ui.ctx().layer_id_at(pos) == Some(ui.layer_id());
                        (pos, false)
                    }
                    egui::Event::PointerMoved(pos) => (pos, false),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } => (pos, true),
                    egui::Event::PointerGone => {
                        *capturing = false;
                        continue;
                    }
                    _ => continue,
                };
                if !*capturing {
                    continue;
                }
                let q = world(rect.clamp(p));
                if points.last().is_none_or(|a| {
                    (a[0] - q[0]).hypot(a[1] - q[1]) >= if finish { 1e-9 } else { min_step }
                }) {
                    if points.len() >= 8192 {
                        *capturing = false;
                        self.design.error = Some(
                            tr(
                                self.lang,
                                "Szkic osiągnął limit 8192 punktów.",
                                "Sketch reached 8192 points.",
                            )
                            .into(),
                        );
                        break;
                    }
                    points.push(q);
                }
                if finish || !rect.contains(p) {
                    *capturing = false;
                }
            }
        }
    }
}
