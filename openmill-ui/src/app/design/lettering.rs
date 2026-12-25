//! Lettering is available even in an empty document. A saved source can
//! be reused without installing the originating font on this machine.
use super::*;
use anyhow::{ensure, Result};
use openmill_core::geometry2d::{typeset::TextSource, TextAlign, TextOnArc, TextStyle};
use openmill_core::import::fonts::DrawingFont;
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Lettering {
    source: TextSource,
    pub(super) loaded: Option<DrawingFont>,
    installed: Option<Vec<PathBuf>>,
    filter: String,
    pair: usize,
    editing: Option<String>,
}

fn installed_fonts() -> Vec<PathBuf> {
    let mut dirs = vec![];
    if let Some(root) = std::env::var_os("WINDIR") {
        dirs.push(PathBuf::from(root).join("Fonts"));
    }
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(root).join("Microsoft/Windows/Fonts"));
    }
    #[cfg(not(target_os = "windows"))]
    {
        dirs.extend(
            [
                "/Library/Fonts",
                "/System/Library/Fonts",
                "/usr/share/fonts/truetype",
                "/usr/local/share/fonts",
            ]
            .map(PathBuf::from),
        );
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".local/share/fonts"));
        }
    }
    let mut paths = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()).is_some_and(|s| {
                ["ttf", "otf", "shx"]
                    .iter()
                    .any(|e| s.eq_ignore_ascii_case(e))
            }) {
                paths.push(path);
            }
        }
    }
    paths.sort_by_cached_key(|p| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    paths
}

impl OpenMillApp {
    pub(super) fn lettering_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.collapsing(tr(lang, "Tekst i fonty", "Text and fonts"), |ui| {
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Standard, lang);
                ui.weak(tr(lang, "Liternictwo wektorowe", "Vector lettering"))
                    .on_hover_text(tooltips::tip_for("design_lettering", lang));
            });
            let selected = &self.design.selected;
            let entity = self
                .job
                .vectors
                .entities
                .iter()
                .find(|e| selected.len() == 1 && selected[0] == e.id);
            let state = &mut self.design.lettering;
            if let Some((e, source)) = entity.and_then(|e| Some((e, e.source_text.as_ref()?))) {
                if ui
                    .button(tr(
                        lang,
                        "Wczytaj zaznaczony napis",
                        "Load selected lettering",
                    ))
                    .clicked()
                {
                    state.source = (**source).clone();
                    state.loaded = None;
                    state.editing = Some(e.id.clone());
                    state.pair = 1;
                }
            }
            let mut file = None;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(tr(lang, "Plik fontu…", "Font file…"))
                    .on_hover_text(tooltips::tip_for("design_font_ttf_shx", lang))
                    .clicked()
                {
                    file = rfd::FileDialog::new()
                        .add_filter("TTF / OTF / SHX", &["ttf", "otf", "shx"])
                        .pick_file();
                }
                if ui.button(tr(lang, "Wbudowany", "Built-in")).clicked() {
                    state.loaded = None;
                    state.source.font = None;
                }
            });
            ui.collapsing(tr(lang, "Fonty systemowe", "System fonts"), |ui| {
                let installed = state.installed.get_or_insert_with(installed_fonts);
                ui.add(egui::TextEdit::singleline(&mut state.filter).hint_text(tr(
                    lang,
                    "Filtruj nazwy",
                    "Filter by name",
                )));
                let query = state.filter.to_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("font-list")
                    .max_height(155.)
                    .show(ui, |ui| {
                        for path in installed.iter() {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            if name.to_lowercase().contains(&query)
                                && ui.selectable_label(false, name.as_ref()).clicked()
                            {
                                file = Some(path.clone());
                            }
                        }
                    });
            });
            if let Some(path) = file {
                match DrawingFont::read(&path) {
                    Ok(font) => {
                        state.source.font = None;
                        state.loaded = Some(font);
                        self.design.error = None;
                    }
                    Err(err) => self.design.error = Some(err.to_string()),
                }
            }
            let source = &mut state.source;
            if let Some(font) = &state.loaded {
                ui.label(font.label());
                ui.weak(tr(
                    lang,
                    "OMP zapisze krzywe i metryki użytych znaków.",
                    "OMP will keep curves and metrics of used characters.",
                ));
            } else if let Some(f) = &source.font {
                ui.label(format!("{} · OMP ({})", f.label, f.len()));
                ui.weak(tr(
                    lang,
                    "Dla dodatkowych znaków ponownie wczytaj plik fontu.",
                    "Reload the font file to use more characters.",
                ));
            } else {
                ui.label(tr(lang, "OpenMill · jednotorowy", "OpenMill · single line"));
            }
            let opts = &mut source.options;
            if ui
                .add(
                    egui::TextEdit::multiline(&mut opts.text)
                        .desired_rows(2)
                        .char_limit(4096),
                )
                .changed()
            {
                source.corrections.clear();
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(lang, "Wysokość", "Height"));
                ui.add(
                    egui::DragValue::new(&mut opts.height_mm)
                        .speed(0.1)
                        .range(0.1..=1000.)
                        .suffix(" mm"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                for (value, pl, en) in [
                    (TextAlign::Left, "Lewo", "Left"),
                    (TextAlign::Center, "Środek", "Centre"),
                    (TextAlign::Right, "Prawo", "Right"),
                ] {
                    ui.selectable_value(&mut opts.align, value, tr(lang, pl, en));
                }
            });
            let external = source.font.is_some() || state.loaded.is_some();
            if !external {
                let mut outlined = matches!(opts.style, TextStyle::Outlined { .. });
                if ui
                    .checkbox(
                        &mut outlined,
                        tr(lang, "Obrys do V-Carve", "V-carve outline"),
                    )
                    .changed()
                {
                    opts.style = if outlined {
                        TextStyle::Outlined {
                            stroke_width_mm: (opts.height_mm * 0.1).max(0.02),
                        }
                    } else {
                        TextStyle::SingleLine
                    };
                }
                if let TextStyle::Outlined { stroke_width_mm } = &mut opts.style {
                    ui.add(
                        egui::DragValue::new(stroke_width_mm)
                            .speed(0.05)
                            .range(0.02..=opts.height_mm)
                            .suffix(" mm"),
                    );
                }
            } else {
                opts.style = TextStyle::SingleLine;
                ui.checkbox(
                    &mut source.kerning,
                    tr(lang, "Kerning z tabeli kern", "Use kern table"),
                );
            }
            ui.collapsing(tr(lang, "Odstępy i dopasowanie", "Spacing and fit"), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(lang, "Między literami", "Tracking"));
                    let mut mm = opts.letter_spacing * opts.height_mm;
                    if ui
                        .add(
                            egui::DragValue::new(&mut mm)
                                .speed(0.02)
                                .range(-0.2 * opts.height_mm..=10. * opts.height_mm)
                                .suffix(" mm"),
                        )
                        .changed()
                    {
                        opts.letter_spacing = (mm / opts.height_mm).clamp(-0.2, 10.);
                    }
                });
                ui.add(egui::Slider::new(&mut opts.line_spacing, 0.8..=4.).text(tr(
                    lang,
                    "Interlinia",
                    "Line spacing",
                )));
                let chars = opts.text.chars().collect::<Vec<_>>();
                if chars.len() >= 2 {
                    state.pair = state.pair.clamp(1, chars.len() - 1);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr(lang, "Para", "Pair"));
                        ui.add(egui::DragValue::new(&mut state.pair).range(1..=chars.len() - 1));
                        let i = state.pair;
                        ui.label(format!("{}{}", chars[i - 1], chars[i]));
                        let mut delta = source.corrections.get(&i).copied().unwrap_or(0.);
                        if ui
                            .add(
                                egui::DragValue::new(&mut delta)
                                    .range(-1000. ..=1000.)
                                    .speed(0.01)
                                    .suffix(" mm"),
                            )
                            .changed()
                        {
                            if delta == 0. {
                                source.corrections.remove(&i);
                            } else {
                                source.corrections.insert(i, delta);
                            }
                        }
                    });
                }
                let mut fit = source.width_mm.is_some();
                if ui
                    .checkbox(
                        &mut fit,
                        tr(lang, "Dopasuj szerokość wiersza", "Fit advance width"),
                    )
                    .changed()
                {
                    source.width_mm = fit.then_some(50.);
                }
                if let Some(w) = &mut source.width_mm {
                    ui.add(
                        egui::DragValue::new(w)
                            .range(0.01..=1e6)
                            .speed(0.1)
                            .suffix(" mm"),
                    );
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(
                        opts.arc.is_none() && source.guide.is_empty(),
                        tr(lang, "Prosto", "Straight"),
                    )
                    .clicked()
                {
                    opts.arc = None;
                    source.guide.clear();
                }
                if ui
                    .selectable_label(opts.arc.is_some(), tr(lang, "Na łuku", "On arc"))
                    .clicked()
                {
                    opts.arc.get_or_insert_with(TextOnArc::default);
                    source.guide.clear();
                }
                if ui
                    .add_enabled(
                        entity.is_some(),
                        egui::Button::new(tr(lang, "Po zaznaczonej krzywej", "Use selected curve")),
                    )
                    .clicked()
                {
                    let result = self
                        .job
                        .vectors
                        .profile_paths(selected)
                        .and_then(|mut paths| {
                            ensure!(
                                paths.len() == 1,
                                tr(lang, "Wybierz pojedynczą ścieżkę.", "Select one path.")
                            );
                            let (mut points, closed) = paths.pop().unwrap();
                            if closed {
                                points.push(points[0]);
                            }
                            source.guide = points;
                            opts.arc = None;
                            Ok(())
                        });
                    self.design.error = result.err().map(|e| e.to_string());
                }
            });
            if !source.guide.is_empty() {
                let length = source
                    .guide
                    .windows(2)
                    .map(|p| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]))
                    .sum::<f64>();
                ui.label(format!("{} · {length:.3} mm", tr(lang, "Krzywa", "Curve")));
                if ui
                    .button(tr(lang, "Dopasuj do długości", "Fit to path"))
                    .clicked()
                {
                    source.width_mm = Some(length);
                }
            } else {
                let base = if let Some(a) = &mut opts.arc {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut a.radius_mm)
                                .range(1. ..=1e6)
                                .speed(0.1)
                                .prefix("R ")
                                .suffix(" mm"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut a.start_angle_deg)
                                .speed(1.)
                                .suffix("°"),
                        );
                    });
                    ui.checkbox(&mut a.clockwise, tr(lang, "Zgodnie z zegarem", "Clockwise"));
                    &mut a.center
                } else {
                    &mut opts.origin
                };
                ui.horizontal_wrapped(|ui| {
                    for (v, prefix) in base.iter_mut().zip(["X ", "Y "]) {
                        ui.add(
                            egui::DragValue::new(v)
                                .speed(0.1)
                                .prefix(prefix)
                                .suffix(" mm"),
                        );
                    }
                });
            }
            let update = state
                .editing
                .as_ref()
                .is_some_and(|id| entity.is_some_and(|e| &e.id == id && e.source_text.is_some()));
            if update
                && ui
                    .button(tr(
                        lang,
                        "Zastąp zaznaczony napis",
                        "Replace selected lettering",
                    ))
                    .on_hover_text(tr(
                        lang,
                        "Wygeneruje ścieżki ponownie, zastępując ręczne poprawki węzłów.",
                        "Regenerates paths and replaces manual node edits.",
                    ))
                    .clicked()
            {
                let result = self.commit_lettering(true);
                self.design_result(result);
            }
            if ui
                .add_enabled(
                    self.active_layer_editable(),
                    egui::Button::new(tr(lang, "Dodaj nowy napis", "Add new lettering")),
                )
                .clicked()
            {
                let result = self.commit_lettering(false);
                self.design_result(result);
            }
        });
    }

    fn commit_lettering(&mut self, update: bool) -> Result<()> {
        let state = &self.design.lettering;
        let mut source = state.source.clone();
        if let Some(font) = &state.loaded {
            source.font = Some(font.subset(&source.options.text)?);
        }
        let paths = source.layout(self.job.vectors.tolerance_mm)?;
        let name = source
            .options
            .text
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(64)
            .collect::<String>();
        let id = if update {
            let id = state
                .editing
                .clone()
                .ok_or_else(|| {
                    anyhow::anyhow!(tr(self.lang, "Nie wybrano napisu.", "No lettering selected"))
                })?;
            ensure!(
                self.design.selected.as_slice() == std::slice::from_ref(&id),
                tr(self.lang, "Zmieniono zaznaczenie.", "Selection changed")
            );
            let doc = &mut self.job.vectors;
            let entity = doc
                .entities
                .iter_mut()
                .find(|e| e.id == id && e.source_text.is_some())
                .ok_or_else(|| {
                    anyhow::anyhow!(tr(
                        self.lang,
                        "Źródło napisu jest niedostępne.",
                        "Source lettering is unavailable"
                    ))
                })?;
            ensure!(
                doc.layers
                    .iter()
                    .any(|l| l.id == entity.layer_id && l.visible && !l.locked),
                tr(
                    self.lang,
                    "Warstwa jest zablokowana lub ukryta.",
                    "Layer is locked or hidden"
                )
            );
            for p in &paths {
                p.flatten(doc.tolerance_mm, entity.transform)?;
            }
            entity.paths = paths;
            entity.name = name;
            entity.revision = entity.revision.wrapping_add(1);
            id
        } else {
            self.add_design_paths(&name, paths)?
        };
        let entity = self
            .job
            .vectors
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .unwrap();
        entity.source_text = Some(std::sync::Arc::new(source));
        self.design.lettering.editing = Some(id);
        self.design.fit = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_job_can_create_its_first_object_from_the_text_panel() {
        let mut app = OpenMillApp::initial_state(None, None);
        app.lang = theme::Lang::Pl;
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.);
        let mut frame = |events: Vec<egui::Event>| {
            let screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1250., 950.),
            ));
            let output = ctx.run(
                egui::RawInput {
                    screen_rect,
                    events,
                    ..Default::default()
                },
                |ctx| app.show_design_tab(ctx),
            );
            output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for label in ["Tekst i fonty", "Dodaj nowy napis"] {
            frame(vec![]);
            let labels = frame(vec![]);
            let pos = labels
                .iter()
                .find(|(s, _)| s == label)
                .unwrap_or_else(|| panic!("Missing: {label}"))
                .1;
            frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
        }
        assert_eq!(app.job.vectors.entities.len(), 1);
        let e = &app.job.vectors.entities[0];
        assert_eq!(e.source_text.as_ref().unwrap().options.text, "OpenMill");
        assert_eq!(app.design.selected[0], e.id);
        app.job.validate_document().unwrap();
    }

    #[test]
    fn lettering_edits_preserve_object_and_lock_and_undo_safely() {
        let mut app = OpenMillApp::initial_state(None, None);
        app.design.lettering.source.options.text = "ABC".into();
        app.commit_lettering(false).unwrap();
        let id = app.design.selected[0].clone();
        let paths = app.job.vectors.entities[0].paths.clone();
        app.design.lettering.source.options.text = "ABA".into();
        app.job.vectors.layers[0].locked = true;
        assert!(app.commit_lettering(true).is_err());
        assert_eq!(app.job.vectors.entities[0].paths, paths);
        app.job.vectors.layers[0].locked = false;
        app.history.reset(&app.job);
        app.commit_lettering(true).unwrap();
        assert_eq!(app.job.vectors.entities[0].id, id);
        assert_ne!(app.job.vectors.entities[0].paths, paths);
        assert!(app.history.undo(&mut app.job));
        assert_eq!(app.job.vectors.entities[0].paths, paths);
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn omp_uses_only_saved_glyphs_after_the_font_file_is_unloaded() {
        let path = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts/arial.ttf");
        if !path.is_file() {
            return;
        }
        let mut app = OpenMillApp::initial_state(None, None);
        let state = &mut app.design.lettering;
        state.loaded = Some(DrawingFont::read(&path).unwrap());
        state.source.options.text = "AV Żółć".into();
        state.source.options.letter_spacing = 0.;
        state.source.guide = vec![[2., 2.], [70., 2.], [130., 22.]];
        state.source.width_mm = Some(100.);
        app.commit_lettering(false).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("lettering.omp");
        crate::bundle::save_bundle(&file, &app.job, None).unwrap();
        drop(app);
        let job = crate::bundle::load_bundle(&file).unwrap().job;
        let e = &job.vectors.entities[0];
        let mut src = (**e.source_text.as_ref().unwrap()).clone();
        assert_eq!(src.layout(job.vectors.tolerance_mm).unwrap(), e.paths);
        src.options.text = "VA".into();
        assert!(!src.layout(job.vectors.tolerance_mm).unwrap().is_empty());
        src.options.text.push('X');
        assert!(src.layout(job.vectors.tolerance_mm).is_err());
    }
}
