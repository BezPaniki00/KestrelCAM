use super::{
    theme::{tier_badge, tr, UiMode},
    tooltips::tip_for,
    OpenMillApp, ViewMode,
};
use anyhow::{ensure, Context, Result};
use nalgebra::{Point3, Vector3};
use openmill_core::sdf::{self, Deviation, DeviationReport, DistanceField};
use parry3d::bounding_volume::Aabb;
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};

#[derive(Clone, Copy, Serialize)]
pub(super) struct StockComparison {
    progress: f32,
    stock_spacing_mm: [f64; 3],
    pub metrics: DeviationReport,
}

struct ComparisonTask {
    cancellable: Arc<AtomicBool>,
    progress: Option<f32>,
    result: Receiver<Result<ComparisonOutput>>,
}

struct ComparisonOutput {
    field: Arc<DistanceField>,
    stock: Option<StockComparison>,
}

#[derive(Default)]
pub(super) struct DeviationState {
    pub field: Option<Arc<DistanceField>>,
    task: Option<ComparisonTask>,
    pub report: Option<StockComparison>,
    pub error: Option<String>,
}

impl DeviationState {
    fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.cancellable.store(true, Ordering::Relaxed);
        }
    }

    pub fn reset_field(&mut self) {
        self.cancel();
        *self = Self::default();
    }

    pub fn reset_stock(&mut self) {
        if self
            .task
            .as_ref()
            .is_some_and(|task| task.progress.is_some())
        {
            self.cancel();
        }
        self.report = None;
        if self.field.is_some() {
            self.error = None;
        }
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
}

impl OpenMillApp {
    pub(super) fn stock_at_cursor(&self) -> bool {
        self.view_mode == ViewMode::Simulation
            && !self.sim_playing
            && self.selected_op.is_some()
            && self.sim_op_idx == self.selected_op
            && self.pending_voxel_replay.is_none()
            && self.stock_mask_task.is_none()
            && (0.0..=1.0).contains(&self.sim_progress)
            // A backward seek leaves the old, more deeply cut stock visible
            // until the replay resets it. Only a completed seek copies this
            // exact f32 slider value into the f64 replay cursor.
            && self.sim_prev_progress == f64::from(self.sim_progress)
    }

    pub(super) fn begin_stock_comparison(&mut self, measure_stock: bool) -> Result<()> {
        let lang = self.lang;
        ensure!(
            !self.deviation.busy(),
            "{}",
            tr(
                lang,
                "Porównanie materiału już trwa",
                "A stock comparison is already running"
            )
        );
        ensure!(
            self.view_mode == ViewMode::Simulation && self.stock_mask_task.is_none(),
            "{}",
            tr(
                lang,
                "Materiał symulacji jest nadal przygotowywany",
                "The simulation stock is still being prepared"
            )
        );
        if measure_stock {
            ensure!(
                self.stock_at_cursor() && !self.paths_are_stale(),
                "{}",
                tr(
                    lang,
                    "Zatrzymaj symulację i poczekaj, aż osiągnie wybrany punkt",
                    "Pause the simulation and wait for it to reach the selected point"
                )
            );
        }
        let model = self.model.as_ref().with_context(|| {
            tr(
                lang,
                "Brak wczytanego modelu docelowego",
                "No target model loaded",
            )
        })?;
        let render = self.render_state.as_ref().context("Renderer unavailable")?;
        let viewport = self.viewport.as_ref().context("Viewport unavailable")?;
        let (min, max) = viewport.stock_bounds.context("Stock bounds unavailable")?;
        let bounds = Aabb::new(Point3::from(min), Point3::from(max));
        let grid = sdf::comparison_grid(&bounds, &model.aabb)?;
        let field = self.deviation.field.clone();
        let mesh = field.is_none().then(|| model.mesh.clone());
        let device = render.device.clone();
        let progress = measure_stock.then_some(self.sim_progress);
        let tolerance = self.verify_tolerance_mm;
        // Submit the copy before the next playback frame can change the stock.
        let snapshot = if measure_stock {
            Some(
                viewport
                    .snapshot_stock(&device, &render.queue)
                    .context("Simulation stock unavailable")?,
            )
        } else {
            None
        };
        let cancellable = Arc::new(AtomicBool::new(false));
        let stop = cancellable.clone();
        let (send, result) = mpsc::channel();
        std::thread::Builder::new()
            .name("stock-comparison".into())
            .spawn(move || {
                let output = (|| -> Result<ComparisonOutput> {
                    let field = match field {
                        Some(field) => field,
                        None => Arc::new(sdf::compute_sdf(
                            &mesh.context("Target mesh unavailable")?,
                            grid,
                            &stop,
                        )?),
                    };
                    let stock = if let (Some(snapshot), Some(progress)) = (snapshot, progress) {
                        if stop.load(Ordering::Relaxed) {
                            anyhow::bail!("Stock comparison cancelled");
                        }
                        let sampled = snapshot.read(&device)?;
                        let metrics =
                            field.compare_voxels(sampled.grid, &sampled.cells, tolerance, &stop)?;
                        Some(StockComparison {
                            progress,
                            stock_spacing_mm: sampled.grid.spacing(),
                            metrics,
                        })
                    } else {
                        None
                    };
                    Ok(ComparisonOutput { field, stock })
                })();
                let _ = send.send(output);
            })?;
        self.deviation.error = None;
        self.deviation.task = Some(ComparisonTask {
            cancellable,
            progress,
            result,
        });
        Ok(())
    }

    pub(super) fn poll_stock_comparison(&mut self, ctx: &egui::Context) {
        if self
            .deviation
            .report
            .is_some_and(|report| report.progress != self.sim_progress)
        {
            self.deviation.report = None;
        }
        let Some(task) = self.deviation.task.as_ref() else {
            return;
        };
        if task
            .progress
            .is_some_and(|progress| progress != self.sim_progress)
        {
            self.deviation.cancel();
            return;
        }
        let output = match task.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Stock comparison worker disconnected"))
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
                return;
            }
        };
        self.deviation.task = None;
        match output {
            Ok(output) => {
                if self.deviation.field.is_none() {
                    let (Some(render), Some(viewport)) = (&self.render_state, &mut self.viewport)
                    else {
                        return;
                    };
                    viewport.upload_sdf(&render.device, &render.queue, &output.field);
                }
                self.deviation.field = Some(output.field);
                self.deviation.report = output.stock;
            }
            Err(error) => {
                self.deviation.error = Some(format!("{error:#}"));
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn show_stock_comparison(&mut self, ui: &mut egui::Ui) {
        if self.model.is_none() {
            return;
        }
        let lang = self.lang;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            tier_badge(ui, UiMode::Standard, lang);
            if ui
                .add_enabled(
                    !self.deviation.busy()
                        && self.stock_at_cursor(),
                    egui::Button::new(tr(lang, "Porównaj z modelem", "Compare to target")),
                )
                .on_hover_text(tip_for("sim_deviation_tolerance", lang))
                .on_disabled_hover_text(tr(
                    lang,
                    "Zatrzymaj symulację i poczekaj na przeliczenie materiału.",
                    "Pause playback and wait for the stock to finish updating.",
                ))
                .clicked()
            {
                self.verify_mode = true;
                if let Err(error) = self.begin_stock_comparison(true) {
                    self.deviation.error = Some(format!("{error:#}"));
                }
            }
            ui.add_enabled_ui(!self.deviation.busy(), |ui| {
                if ui
                    .add(
                        egui::DragValue::new(&mut self.verify_tolerance_mm)
                            .range(0.001..=100.0)
                            .speed(0.01)
                            .prefix("±")
                            .suffix(" mm"),
                    )
                    .on_hover_text(tip_for("sim_deviation_tolerance", lang))
                    .changed()
                {
                    self.deviation.report = None;
                }
            });
        });
        if self.deviation.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr(lang, "Porównywanie materiału…", "Comparing stock…"));
            });
        } else if let Some(error) = &self.deviation.error {
            ui.colored_label(
                super::theme::ACCENT_DANGER,
                tr(lang, "Porównanie niedostępne", "Comparison unavailable"),
            )
            .on_hover_text(error.as_str());
        }
        if self.verify_mode && self.deviation.field.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(102, 184, 255),
                    tr(lang, "Naddatek", "Excess"),
                )
                .on_hover_text(tr(
                    lang,
                    "Niebieski: pozostały naddatek powyżej tolerancji.",
                    "Blue: excess material remaining beyond tolerance.",
                ));
                ui.colored_label(
                    egui::Color32::from_rgb(218, 222, 228),
                    tr(lang, "W tolerancji", "In tolerance"),
                )
                .on_hover_text(tr(
                    lang,
                    "Srebrnoszary: powierzchnia mieści się w zadanej tolerancji.",
                    "Silver-gray: surface is within the target tolerance.",
                ));
                ui.colored_label(
                    egui::Color32::from_rgb(255, 104, 92),
                    tr(lang, "Podcięcie", "Overcut"),
                )
                .on_hover_text(tr(
                    lang,
                    "Czerwony: nadmierne wybranie (podcięcie) poniżej tolerancji.",
                    "Red: overcut gouge exceeding the tolerance.",
                ));
            });
        }
        let Some(report) = self
            .deviation
            .report
            .filter(|report| report.progress == self.sim_progress)
        else {
            return;
        };
        for (label, deviation) in [
            (tr(lang, "Naddatek", "Excess"), report.metrics.excess),
            (
                tr(lang, "Brak materiału", "Missing stock"),
                report.metrics.missing,
            ),
        ] {
            self.show_deviation_metric(ui, label, deviation);
        }
        let pitch = report
            .metrics
            .sample_spacing_mm
            .into_iter()
            .fold(0.0, f64::max);
        let stock_pitch = report.stock_spacing_mm.into_iter().fold(0.0, f64::max);
        ui.small(format!(
            "{} {:.3} mm · {} {:.3} mm",
            tr(lang, "Próbka", "Sample"),
            pitch,
            tr(lang, "Symulacja", "Simulation"),
            stock_pitch
        ));
    }

    fn show_deviation_metric(&mut self, ui: &mut egui::Ui, label: &str, deviation: Deviation) {
        let lang = self.lang;
        ui.horizontal_wrapped(|ui| {
            ui.strong(label);
            ui.label(format!("{:.3} mm³", deviation.volume_beyond_tolerance_mm3))
                .on_hover_text(tr(
                    lang,
                    "Szacowana objętość poza tolerancją",
                    "Estimated volume beyond tolerance",
                ));
            ui.label(format!("max {:.3} mm", deviation.max_depth_mm))
                .on_hover_text(tr(
                    lang,
                    "Największa odległość próbki od powierzchni docelowej",
                    "Largest sample distance from the target surface",
                ));
            if let Some(position) = deviation.location_mm {
                if ui.small_button(tr(lang, "Zbliż", "Focus")).clicked() {
                    let point = Vector3::from(position.map(|v| v as f32));
                    let span = Vector3::repeat(5.0);
                    self.camera
                        .focus_on_aabb((point - span).into(), (point + span).into());
                }
            }
        });
        if let Some([minimum, maximum]) = deviation.volume_bounds_mm3 {
            ui.small(format!(
                "{} {:.3}–{:.3} mm³",
                tr(lang, "Zakres próbkowania", "Sampling range"),
                minimum, maximum
            )).on_hover_text(tr(lang,
                "Przedział objętości poza tolerancją wynikający z kroku siatki modelu. Dotyczy bieżącej symulacji materiału.",
                "Volume bounds beyond tolerance from the target sampling step, for the current simulated stock.",
            ));
        }
    }
}
