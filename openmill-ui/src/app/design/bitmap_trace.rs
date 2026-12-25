use super::*;
use crate::app::theme::{primary_button, ACCENT_ORANGE, BG_VIEWPORT, BORDER_SUBTLE};
use openmill_core::geometry2d::trace::{
    trace_image, trace_image_with_preview, PictureEdit, TraceResult,
};
use std::sync::{mpsc, Arc};

struct ComputedTrace {
    source: String,
    options: TraceOptions,
    result: Result<TraceResult, String>,
    edited: Option<egui::TextureHandle>,
}

#[derive(Default)]
pub(super) struct TracePreview {
    original: Option<(String, egui::TextureHandle)>,
    pending: Option<mpsc::Receiver<ComputedTrace>>,
    completed: Option<ComputedTrace>,
}

impl TracePreview {
    fn refresh(
        &mut self,
        ctx: &egui::Context,
        source: &str,
        image: Arc<RasterImage>,
        options: &TraceOptions,
    ) {
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(completed) => self.completed = Some(completed),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.completed = Some(ComputedTrace {
                        source: source.into(),
                        options: options.clone(),
                        result: Err("Trace preview worker stopped".into()),
                        edited: None,
                    });
                }
            }
            self.pending = None;
        }
        if self.current(source, options).is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let (worker_ctx, worker_source, worker_options) =
            (ctx.clone(), source.to_owned(), options.clone());
        match std::thread::Builder::new()
            .name("bitmap-trace".into())
            .spawn(move || {
                let mut edited = None;
                let result = trace_image_with_preview(&image, &worker_options, |pixels| {
                    if worker_options.picture != PictureEdit::default() {
                        let mut bitmap =
                            egui::ColorImage::from_gray([image.width, image.height], &pixels.gray);
                        if let Some(keep) = &pixels.visible {
                            for (pixel, &visible) in bitmap.pixels.iter_mut().zip(keep) {
                                if !visible {
                                    *pixel = egui::Color32::TRANSPARENT;
                                }
                            }
                        }
                        edited = Some(worker_ctx.load_texture(
                            "bitmap-edited",
                            bitmap,
                            egui::TextureOptions::NEAREST,
                        ));
                    }
                })
                .map_err(|error| error.to_string());
                let _ = sender.send(ComputedTrace {
                    source: worker_source,
                    options: worker_options,
                    result,
                    edited,
                });
                worker_ctx.request_repaint();
            }) {
            Ok(_) => self.pending = Some(receiver),
            Err(error) => {
                self.completed = Some(ComputedTrace {
                    source: source.into(),
                    options: options.clone(),
                    result: Err(error.to_string()),
                    edited: None,
                });
            }
        }
    }

    fn current(
        &self,
        source: &str,
        options: &TraceOptions,
    ) -> Option<&Result<TraceResult, String>> {
        self.completed
            .as_ref()
            .filter(|preview| preview.source == source && &preview.options == options)
            .map(|preview| &preview.result)
    }
}

impl OpenMillApp {
    pub(in crate::app) fn prepare_trace_smoke(
        &mut self,
        path: &std::path::Path,
    ) -> anyhow::Result<()> {
        self.import_trace_bitmap(path)?;
        let source = self
            .design
            .source_image
            .clone()
            .expect("bitmap was just imported");
        let image = self.job.assets.get(&source)?;
        let traced = trace_image(&image, &self.design.trace)?;
        self.commit_bitmap_trace(source, traced.paths, None)
    }

    pub(in crate::app) fn trace_smoke_ready(&self) -> anyhow::Result<bool> {
        let Some(source) = self.design.source_image.as_deref() else {
            return Ok(false);
        };
        let Some(result) = self
            .design
            .trace_preview
            .current(source, &self.design.trace)
        else {
            return Ok(false);
        };
        let preview = result
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let entity = self
            .job
            .vectors
            .entities
            .iter()
            .find(|entity| Some(&entity.id) == self.design.selected.first())
            .ok_or_else(|| anyhow::anyhow!("The traced object lost its selection"))?;
        anyhow::ensure!(
            entity.paths == preview.paths,
            "The preview differs from the saved geometry"
        );
        Ok(true)
    }

    pub(super) fn picture_underlay(&self) -> Option<(egui::TextureId, [Point2; 4])> {
        if !self.design.picture_underlay {
            return None;
        }
        let source = self.design.source_image.as_ref()?;
        let preview = &self.design.trace_preview;
        let options = &self.design.trace;
        let texture = if options.picture == PictureEdit::default() {
            &preview.original.as_ref().filter(|(id, _)| id == source)?.1
        } else {
            preview
                .completed
                .as_ref()
                .filter(|p| &p.source == source && &p.options == options)?
                .edited
                .as_ref()?
        };
        let transform = if let Some(id) = self
            .design
            .loaded_trace_entity
            .as_ref()
            .filter(|id| self.design.selected.as_slice() == std::slice::from_ref(*id))
        {
            let e = self.job.vectors.entities.iter().find(|e| &e.id == id)?;
            if !self
                .job
                .vectors
                .layers
                .iter()
                .any(|l| l.id == e.layer_id && l.visible)
            {
                return None;
            }
            e.transform
        } else {
            Affine2::default()
        };
        let place = options.picture_transform(transform);
        let [w, h] = texture.size();
        let height = h as f64 / w as f64;
        Some((
            texture.id(),
            [[0., height], [1., height], [1., 0.], [0., 0.]].map(|p| place.apply(p)),
        ))
    }

    pub(super) fn show_bitmap_trace(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            theme::tier_badge(ui, theme::UiMode::Standard, lang);
            ui.heading(tr(lang, "Trasowanie bitmapy", "Bitmap tracing"))
                .on_hover_text(tooltips::tip_for("trace_load", lang));
        });
        if ui
            .button(tr(
                lang,
                "Importuj PNG, JPEG lub BMP",
                "Import PNG, JPEG or BMP",
            ))
            .on_hover_text(tooltips::tip_for("trace_load", lang))
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("PNG / JPEG / BMP", &["png", "jpg", "jpeg", "bmp"])
                .pick_file()
            {
                let result = self.import_trace_bitmap(&path);
                self.design_result(result);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(lang, "Szerokość", "Width"));
            ui.add(
                egui::DragValue::new(&mut self.design.trace.width_mm)
                    .speed(0.01)
                    .range(0.001..=100_000.)
                    .suffix(" mm"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            theme::tier_badge(ui, theme::UiMode::Standard, lang);
            ui.label(tr(lang, "Kolory:", "Colors:"))
                .on_hover_text(tooltips::tip_for("trace_multicolor", lang));
            ui.add(egui::DragValue::new(&mut self.design.color_trace_count).range(2..=12));
            ui.checkbox(
                &mut self.design.color_trace_ignore_bg,
                tr(lang, "Pomiń tło", "Ignore background"),
            ).on_hover_text(tr(lang,
                "Pomiń kolor zajmujący ponad połowę brzegu obrazu. Liczba kolorów obejmuje tło.",
                "Skip a color covering more than half the image border. The color count includes the background.",
            ));
        });
        if ui
            .button(tr(
                lang,
                "Trasuj wielokolorowo (PNG/JPEG/BMP)...",
                "Trace multicolor (PNG/JPEG/BMP)...",
            ))
            .on_hover_text(tooltips::tip_for("trace_multicolor", lang))
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("PNG / JPEG / BMP", &["png", "jpg", "jpeg", "bmp"])
                .pick_file()
            {
                let result = self.import_multicolor_trace(&path).map(|_| ());
                self.design_result(result);
            }
        }
        let Some(source) = self.design.source_image.clone() else {
            return;
        };
        let Ok(image) = self.job.assets.get(&source) else {
            ui.label(tr(
                lang,
                "Brak bitmapy źródłowej",
                "Source image is missing",
            ));
            return;
        };
        let saved = self
            .design
            .loaded_trace_entity
            .as_ref()
            .filter(|id| {
                self.design.selected.len() == 1 && self.design.selected.first() == Some(*id)
            })
            .and_then(|id| {
                self.job
                    .vectors
                    .entities
                    .iter()
                    .find(|entity| &entity.id == id)
            })
            .filter(|entity| entity.source_image_id.as_ref() == Some(&source));
        let saved_id = saved.map(|entity| entity.id.clone());
        let layer_id = saved.map_or(self.design.layer.as_str(), |entity| &entity.layer_id);
        let locked = self
            .job
            .vectors
            .layers
            .iter()
            .any(|layer| layer.id == layer_id && (layer.locked || !layer.visible));
        let options = &mut self.design.trace;
        ui.weak(format!("{} × {} px · {:.4} mm/px", image.width, image.height,
            options.width_mm / image.width as f64));
        if ui
            .checkbox(
                &mut self.design.picture_underlay,
                tr(lang, "Pokaż podkład na rysunku", "Show on canvas"),
            )
            .changed()
        {
            self.design.fit = true;
        }
        ui.collapsing(
            tr(lang, "Edytuj obraz i kadr", "Edit picture and crop"),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(lang, "Położenie X / Y", "Origin X / Y"));
                    for v in &mut options.origin {
                        ui.add(egui::DragValue::new(v).speed(0.1).suffix(" mm"));
                    }
                    ui.add(
                        egui::DragValue::new(&mut options.rotation_deg)
                            .speed(0.5)
                            .suffix("°"),
                    );
                });
                let edit = &mut options.picture;
                ui.add(egui::Slider::new(&mut edit.brightness, -255..=255).text(tr(
                    lang,
                    "Jasność",
                    "Brightness",
                )));
                ui.add(
                    egui::Slider::new(&mut edit.contrast, 0.0..=4.0)
                        .text(tr(lang, "Kontrast", "Contrast")),
                );
                ui.add(egui::Slider::new(&mut edit.gamma, 0.1..=5.).text("Gamma"));
                let mut bw = edit.black_white.is_some();
                if ui
                    .checkbox(&mut bw, tr(lang, "Czarno-biały", "Black and white"))
                    .changed()
                {
                    edit.black_white = bw.then_some(128);
                }
                if let Some(level) = &mut edit.black_white {
                    ui.add(egui::Slider::new(level, 1..=255).text(tr(
                        lang,
                        "Próg czerni",
                        "Black level",
                    )));
                }
                let max_border = (image.width.min(image.height) - 1) / 2;
                if max_border > 0 {
                    ui.add(
                        egui::Slider::new(&mut edit.border_pixels, 0..=max_border).text(tr(
                            lang,
                            "Ramka (px)",
                            "Border (px)",
                        )),
                    );
                    if edit.border_pixels > 0 {
                        ui.add(egui::Slider::new(&mut edit.border_gray, 0..=255).text(tr(
                            lang,
                            "Odcień ramki",
                            "Border gray",
                        )));
                    }
                }
                if ui
                    .button(tr(lang, "Wyzeruj korekty", "Reset adjustments"))
                    .clicked()
                {
                    *edit = PictureEdit {
                        crop: std::mem::take(&mut edit.crop),
                        ..Default::default()
                    };
                }
                let has_crop = !edit.crop.is_empty();
                let entity_transform = saved.map(|e| e.transform).unwrap_or_default();
                let doc = &self.job.vectors;
                ui.menu_button(tr(lang, "Kadruj według konturu", "Crop to outline"), |ui| {
                    let mut found = false;
                    egui::ScrollArea::vertical()
                        .max_height(240.)
                        .show(ui, |ui| {
                            for e in doc.entities.iter().filter(|e| {
                                Some(&e.id) != saved_id.as_ref()
                                    && e.paths.iter().all(|p| p.closed)
                                    && doc.layers.iter().any(|l| l.id == e.layer_id && l.visible)
                            }) {
                                found = true;
                                if ui
                                    .push_id(&e.id, |ui| {
                                        ui.selectable_label(
                                            self.design.selected.contains(&e.id),
                                            &e.name,
                                        )
                                    })
                                    .inner
                                    .clicked()
                                {
                                    let result = doc.region(std::slice::from_ref(&e.id)).and_then(
                                        |region| options.crop_to(&region, entity_transform, &image),
                                    );
                                    self.design.error = result.err().map(|e| e.to_string());
                                    ui.close_menu();
                                }
                            }
                        });
                    if !found {
                        ui.weak(tr(
                            lang,
                            "Dodaj zamknięty kontur na widocznej warstwie.",
                            "Add a closed outline on a visible layer.",
                        ));
                    }
                });
                if has_crop {
                    ui.weak(tr(
                        lang,
                        "Kadr zapisuje kształt w chwili wyboru.",
                        "The crop uses a snapshot of the outline.",
                    ));
                    if ui.button(tr(lang, "Usuń kadr", "Clear crop")).clicked() {
                        options.picture.crop.clear();
                    }
                }
            },
        );
        ui.horizontal_wrapped(|ui| {
            for (preserve, label) in [
                (false, tr(lang, "Automatycznie", "Automatic")),
                (true, tr(lang, "Drobne detale", "Fine details")),
            ] {
                if ui.button(label).clicked() {
                    if let Err(error) = options.auto_curves(&image, preserve) {
                        self.design.error = Some(error.to_string());
                    } else {
                        self.design.error = None;
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            theme::tier_badge(ui, theme::UiMode::Standard, lang);
            ui.label(tr(lang, "Motyw", "Foreground"))
                .on_hover_text(tooltips::tip_for("trace_invert", lang));
            ui.selectable_value(&mut options.invert, false, tr(lang, "Ciemny", "Dark"))
                .on_hover_text(tooltips::tip_for("trace_invert", lang));
            ui.selectable_value(&mut options.invert, true, tr(lang, "Jasny", "Light"))
                .on_hover_text(tooltips::tip_for("trace_invert", lang));
        });
        if ui.checkbox(&mut options.smooth_curves, tr(
            lang, "Wygładź łukami i krzywymi Béziera", "Smooth with arcs and Bézier curves",
        )).changed() && options.smooth_curves && options.smoothing_pixels == 0. {
            options.smoothing_pixels = 1.;
        }
        let saved_from_doc = saved.is_some();
        if theme::should_show_setting(self.ui_mode, theme::UiMode::Advanced, false) {
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Advanced, lang);
                ui.add(egui::Slider::new(&mut options.threshold, 1..=255).text(tr(
                    lang,
                    "Próg",
                    "Threshold",
                )))
                .on_hover_text(tooltips::tip_for("trace_threshold", lang));
            });
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Advanced, lang);
                trace_pixels(
                    ui,
                    tr(lang, "Usuń drobiny do", "Remove specks up to"),
                    &mut options.remove_specks_pixels,
                    tooltips::tip_for("trace_speck_filter", lang),
                );
            });
        }
        if theme::should_show_setting(
            self.ui_mode,
            theme::UiMode::Expert,
            options.fill_holes_pixels > 0,
        ) {
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Expert, lang);
                trace_pixels(
                    ui,
                    tr(lang, "Wypełnij otwory do", "Fill holes up to"),
                    &mut options.fill_holes_pixels,
                    tooltips::tip_for("trace_fill_holes", lang),
                );
            });
        }
        let has_custom_smoothing = saved_from_doc
            && options.smoothing_pixels > 0.0
            && (options.smoothing_pixels - 1.0).abs() > 1e-6
            && (options.smoothing_pixels - 0.8).abs() > 1e-6;
        if theme::should_show_setting(self.ui_mode, theme::UiMode::Advanced, has_custom_smoothing) {
            ui.horizontal_wrapped(|ui| {
                theme::tier_badge(ui, theme::UiMode::Advanced, lang);
                ui.label(tr(lang, "Wygładzenie obrysu", "Outline smoothing"))
                    .on_hover_text(tooltips::tip_for("trace_outline_smoothing", lang));
                ui.add(
                    egui::DragValue::new(&mut options.smoothing_pixels)
                        .speed(0.02)
                        .range(0. ..=10.)
                        .suffix(" px"),
                )
                .on_hover_text(tooltips::tip_for("trace_outline_smoothing", lang));
                ui.weak(format!("≈ {:.3} mm", options.smoothing_pixels * options.width_mm / image.width as f64));
            });
            if options.smoothing_pixels == 0. {
                ui.weak(tr(lang, "0 px zachowuje schodki pikseli.", "0 px preserves pixel steps."));
            }
        }
        let unchanged = saved.is_some_and(|entity| entity.source_trace.as_ref() == Some(options));
        let preview = &mut self.design.trace_preview;
        if preview
            .original
            .as_ref()
            .is_none_or(|(id, _)| id != &source)
        {
            let texture = ui.ctx().load_texture(
                "bitmap-source",
                egui::ColorImage::from_gray([image.width, image.height], &image.pixels),
                egui::TextureOptions::LINEAR,
            );
            preview.original = Some((source.clone(), texture));
        }
        preview.refresh(ui.ctx(), &source, image.clone(), options);
        let result = preview.current(&source, options);
        show_comparison(
            ui,
            lang,
            preview,
            &image,
            options,
            result.and_then(|r| r.as_ref().ok()),
        );
        match result {
            Some(Ok(trace)) => {
                let segments = trace.paths.iter().flat_map(|p| &p.segments);
                let curves = segments.clone().filter(|s| matches!(s,
                    openmill_core::geometry2d::Curve2::Quadratic { .. })).count();
                let arcs = segments.clone().filter(|s| matches!(s,
                    openmill_core::geometry2d::Curve2::Arc { .. })).count();
                ui.label(format!("{} {} · {} {} · {} Bézier", segments.count(),
                    tr(lang, "segmentów", "segments"), arcs, tr(lang, "łuków", "arcs"), curves));
                if trace.frame_selected {
                    ui.colored_label(theme::ACCENT_AMBER, tr(lang,
                        "Zaznaczono całą ramkę obrazu. Jeśli to tło, zmień motyw.",
                        "The entire image border is selected. Switch foreground if this is the background."));
                }
                if trace.curves_fallback {
                    ui.weak(tr(lang, "Zachowano polilinie po kontroli konturów.",
                        "Kept polylines after contour validation."));
                }
                ui.weak(match lang {
                    theme::Lang::Pl => format!(
                        "Kontury: {} · usunięte piksele: {}",
                        trace.paths.len(),
                        trace.removed_pixels
                    ),
                    theme::Lang::En => format!(
                        "Contours: {} · removed pixels: {}",
                        trace.paths.len(),
                        trace.removed_pixels
                    ),
                });
            }
            Some(Err(error)) => {
                ui.colored_label(theme::ACCENT_DANGER, error);
            }
            None => {
                ui.weak(tr(lang, "Obliczam kontury…", "Calculating outlines…"));
            }
        }
        if locked {
            ui.weak(tr(
                lang,
                "Pokaż i odblokuj warstwę, aby zapisać zmiany",
                "Show and unlock the layer to save changes",
            ));
        }
        if !unchanged {
            let label = if saved_id.is_some() {
                tr(lang, "Zaktualizuj kontury", "Update outlines")
            } else {
                tr(lang, "Utwórz kontury", "Create outlines")
            };
            if ui
                .add_enabled(
                    !locked && result.is_some_and(Result::is_ok),
                    primary_button(label),
                )
                .clicked()
            {
                if let Some(Ok(trace)) = result {
                    let paths = trace.paths.clone();
                    let result = self.commit_bitmap_trace(source, paths, saved_id.as_deref());
                    self.design_result(result);
                }
            }
        } else if ui
            .button(tr(lang, "Utwórz Outline V-Carve", "Create Outline V-Carve"))
            .clicked()
        {
            let result = self.create_outline_from_selection();
            self.design_result(result);
        }
    }

    pub(super) fn import_multicolor_trace(
        &mut self,
        path: &std::path::Path,
    ) -> anyhow::Result<usize> {
        use openmill_core::geometry2d::trace::{
            trace_color_image, ColorRasterImage, ColorTraceOptions,
        };
        let image = ColorRasterImage::from_path(path, 1024)?;
        let options = ColorTraceOptions {
            color_count: self.design.color_trace_count.clamp(2, 12),
            ignore_background: self.design.color_trace_ignore_bg,
            trace: TraceOptions {
                tolerance_mm: self.job.vectors.tolerance_mm,
                width_mm: self.design.trace.width_mm,
                origin: self.design.trace.origin,
                rotation_deg: self.design.trace.rotation_deg,
                remove_specks_pixels: self.design.trace.remove_specks_pixels,
                fill_holes_pixels: self.design.trace.fill_holes_pixels,
                smooth_curves: self.design.source_image.is_none() || self.design.trace.smooth_curves,
                smoothing_pixels: if self.design.source_image.is_some() {
                    self.design.trace.smoothing_pixels
                } else {
                    0.8
                },
                ..Default::default()
            },
        };
        let layers = trace_color_image(&image, &options)?;
        anyhow::ensure!(self.job.vectors.entities.len() + layers.len() <= 10_000,
            tr(self.lang, "Import przekroczyłby limit 10 000 obiektów.", "Import would exceed the 10,000 object limit."));
        let mut selected = Vec::with_capacity(layers.len());
        let created = layers.len();
        for cl in layers {
            let layer_id = openmill_core::job::new_entity_id();
            self.job.vectors.layers.push(VectorLayer {
                id: layer_id.clone(),
                name: cl.name.clone(),
                visible: true,
                locked: false,
                color: Some(cl.color),
            });
            let entity_id = self.job.vectors.add(cl.name, cl.trace.paths);
            if let Some(entity) = self.job.vectors.entities.last_mut() {
                entity.layer_id = layer_id;
            }
            selected.push(entity_id);
        }
        self.design.selected = selected;
        self.design.fit = true;
        self.log.push(format!(
            "{} {created}",
            tr(
                self.lang,
                "Utworzono warstwy kolorów z bitmapy:",
                "Created color-traced layers:",
            )
        ));
        Ok(created)
    }

    pub(in crate::app) fn import_trace_bitmap(
        &mut self,
        path: &std::path::Path,
    ) -> anyhow::Result<()> {
        let image = RasterImage::from_trace_path(path)?;
        let mut options = TraceOptions {
            tolerance_mm: self.job.vectors.tolerance_mm,
            ..Default::default()
        };
        options.auto_curves(&image, false)?;
        self.design.source_image = Some(self.job.assets.insert(image)?);
        self.design.trace = options;
        self.design.selected.clear();
        self.design.loaded_trace_entity = None;
        Ok(())
    }

    fn commit_bitmap_trace(
        &mut self,
        source: String,
        paths: Vec<Path2>,
        target: Option<&str>,
    ) -> anyhow::Result<()> {
        let options = self.design.trace.clone();
        if let Some(id) = target {
            let layers = &self.job.vectors.layers;
            let entity = self
                .job
                .vectors
                .entities
                .iter_mut()
                .find(|entity| entity.id == id && entity.source_image_id.as_ref() == Some(&source))
                .ok_or_else(|| {
                    anyhow::anyhow!(tr(
                        self.lang,
                        "Kontur źródłowy już nie istnieje.",
                        "The source outline no longer exists"
                    ))
                })?;
            anyhow::ensure!(
                layers
                    .iter()
                    .any(|l| l.id == entity.layer_id && l.visible && !l.locked),
                tr(
                    self.lang,
                    "Warstwa jest zablokowana lub ukryta.",
                    "Layer is locked or hidden"
                )
            );
            entity.paths = paths;
            entity.source_trace = Some(options);
            entity.revision = entity.revision.wrapping_add(1);
        } else {
            let id =
                self.add_design_paths(tr(self.lang, "Kontury bitmapy", "Traced artwork"), paths)?;
            let entity = self
                .job
                .vectors
                .entities
                .last_mut()
                .expect("outline was just added");
            entity.source_image_id = Some(source);
            entity.source_trace = Some(options);
            self.design.loaded_trace_entity = Some(id);
        }
        self.design.fit = true;
        Ok(())
    }

    pub(super) fn create_outline_from_selection(&mut self) -> anyhow::Result<()> {
        self.job.vectors.region(&self.design.selected)?;
        anyhow::ensure!(
            self.job
                .tools
                .iter()
                .any(|tool| matches!(tool.shape, ToolShape::ChamferMill { .. })),
            tr(
                self.lang,
                "Dodaj frez V w bibliotece narzędzi",
                "Add a V-bit in the tool library first"
            )
        );
        self.add_operation_with_strategy("Outline V-Carve");
        self.switch_workflow_tab(AppTab::Manufacturing);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_and_placed_underlay_match_cropped_trace_and_layer_lock() {
        let mut app = OpenMillApp::initial_state(None, None);
        let img = RasterImage {
            width: 4,
            height: 3,
            pixels: vec![0, 20, 60, 255].repeat(3),
        };
        let source = app.job.assets.insert(img.clone()).unwrap();
        app.design.source_image = Some(source.clone());
        app.design.trace.width_mm = 8.;
        app.design.trace.origin = [10., 4.];
        app.design.trace.rotation_deg = 90.;
        app.design.trace.picture.brightness = 20;
        app.design.trace.picture.crop = vec![vec![[0., 0.], [0.5, 0.], [0.5, 1.], [0., 1.]]];
        app.design.picture_underlay = true;
        let traced = trace_image(&img, &app.design.trace).unwrap();
        assert_eq!(traced.black_pixels, 6);
        app.commit_bitmap_trace(source.clone(), traced.paths, None)
            .unwrap();
        let id = app.design.selected[0].clone();
        app.job.vectors.entities[0].transform = Affine2::translate(1., 2.);
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        loop {
            let _ = ctx.run(Default::default(), |ctx| app.show_design_tab(ctx));
            if app.trace_smoke_ready().unwrap() {
                break;
            }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (_, corners) = app.picture_underlay().unwrap();
        for (p, q) in corners
            .into_iter()
            .zip([[5., 6.], [5., 14.], [11., 14.], [11., 6.]])
        {
            assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 1e-10);
        }
        app.design.trace.picture.contrast = 1.5;
        assert!(app.picture_underlay().is_none());
        app.job.vectors.layers[0].locked = true;
        assert!(app.commit_bitmap_trace(source, vec![], Some(&id)).is_err());
        assert_eq!(app.job.vectors.entities[0].revision, 0);
    }
}

fn trace_pixels(ui: &mut egui::Ui, label: &str, value: &mut usize, tip: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label).on_hover_text(tip);
        ui.add(
            egui::DragValue::new(value)
                .range(0..=100_000)
                .suffix(" px²"),
        )
        .on_hover_text(tip);
    });
}

fn show_comparison(
    ui: &mut egui::Ui,
    lang: theme::Lang,
    preview: &TracePreview,
    image: &RasterImage,
    options: &TraceOptions,
    trace: Option<&TraceResult>,
) {
    let panel_width = ((ui.available_width() - ui.spacing().item_spacing.x) * 0.5).clamp(60., 250.);
    let factor = (panel_width / image.width as f32).min(180. / image.height as f32);
    let image_size = egui::vec2(image.width as f32, image.height as f32) * factor;
    let panel_size = egui::vec2(panel_width, image_size.y.max(24.));
    let pixel_mm = options.width_mm / image.width as f64;
    let unplace = Affine2::translate(-options.origin[0], -options.origin[1])
        .then(Affine2::rotate(-options.rotation_deg));
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            let is_edited = options.picture != PictureEdit::default();
            ui.weak(if is_edited {
                tr(lang, "Po korekcie", "Edited")
            } else {
                tr(lang, "Oryginał", "Original")
            });
            let (panel, _) = ui.allocate_exact_size(panel_size, egui::Sense::hover());
            ui.painter().rect_filled(panel, 3., BG_VIEWPORT);
            let texture = if is_edited {
                preview
                    .completed
                    .as_ref()
                    .filter(|p| {
                        p.options == *options
                            && preview
                                .original
                                .as_ref()
                                .is_some_and(|(id, _)| id == &p.source)
                    })
                    .and_then(|p| p.edited.as_ref())
            } else {
                preview.original.as_ref().map(|(_, t)| t)
            };
            if let Some(texture) = texture {
                ui.painter().image(
                    texture.id(),
                    egui::Rect::from_center_size(panel.center(), image_size),
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
            }
        });
        ui.vertical(|ui| {
            ui.weak(tr(lang, "Kontury do zapisu", "Resulting outlines"));
            let (panel, _) = ui.allocate_exact_size(panel_size, egui::Sense::hover());
            let painter = ui.painter().with_clip_rect(panel);
            painter.rect(
                panel,
                3.,
                BG_VIEWPORT,
                egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
            );
            let frame = egui::Rect::from_center_size(panel.center(), image_size * 0.99);
            if let Some(trace) = trace {
                for ring in &trace.region.rings {
                    let points = ring
                        .iter()
                        .map(|&point| {
                            let [x, y] = unplace.apply(point);
                            egui::pos2(
                                frame.left() + frame.width() * (x / options.width_mm) as f32,
                                frame.bottom()
                                    - frame.height()
                                        * (y / (pixel_mm * image.height as f64)) as f32,
                            )
                        })
                        .collect();
                    painter.add(egui::Shape::closed_line(
                        points,
                        egui::Stroke::new(1.35_f32, ACCENT_ORANGE),
                    ));
                }
            }
        });
    });
}
