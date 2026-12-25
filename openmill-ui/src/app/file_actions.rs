//! File menu actions and generation / G-code emission helpers.
//!
//! Open / save / import / export commands invoked by the File and Export
//! menu bars. Also hosts `generate_selected_toolpath`,
//! `update_sim_gcode`, and `update_sim_viewport` — they share the same
//! "act on the currently selected operation" shape and are the bridge
//! between the strategy layer and the G-code panel / 3-D path overlay.

use std::{
    borrow::Cow, path::Path,
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc},
};

use anyhow::Context;
use openmill_core::*;
use openmill_core::surface::stock_sweep::{StockAudit, StockSweep};
use openmill_post::{get_post, PostProcessor};

use super::{theme::tr, OpenMillApp};
use crate::bundle::{self, load_json_job, ModelBlob};
use crate::setup_sheet::{JobTiming, OperationTiming};

#[derive(Clone, Copy)]
enum NcAction {
    Verify,
    Export,
}

pub(super) struct PendingNc {
    action: NcAction,
    snapshot: Vec<u8>,
    output: mpsc::Receiver<anyhow::Result<CheckedNcProgram>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for PendingNc {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

// ── File actions ────────────────────────────────────────────────────────────

impl OpenMillApp {
    pub(super) fn action_open_job(&mut self) {
        let lang = self.lang;
        let file = rfd::FileDialog::new()
            .add_filter(tr(lang, "Projekt OpenMill", "OpenMill Job"), &["json"])
            .set_title(tr(lang, "Otwórz projekt (.json)", "Open Job"))
            .pick_file();

        let Some(path) = file else { return };
        match load_json_job(&path) {
            Ok(loaded) if self.confirm_replace_job() => {
                self.open_project(loaded);
                self.log.push(format!(
                    "{} {}",
                    tr(lang, "Otwarto projekt z", "Opened job from"),
                    path.display()
                ));
            }
            Ok(_) => {}
            Err(error) => self.log.push(format!(
                "{}: {error:#}",
                tr(lang, "Nie udało się otworzyć projektu", "Failed to open job")
            )),
        }
    }

    pub(super) fn action_save_job(&mut self) {
        let lang = self.lang;
        let file = rfd::FileDialog::new()
            .add_filter(tr(lang, "Projekt OpenMill", "OpenMill Job"), &["json"])
            .set_title(tr(lang, "Zapisz projekt (.json)", "Save Job"))
            .set_file_name(&format!("{}.json", self.job.name))
            .save_file();

        let Some(path) = file else { return };
        match save_json_job(&path, &self.job, self.imported_model.as_ref()) {
            Ok(()) => {
                self.autosave.mark_saved(&self.job);
                self.log.push(format!(
                    "{} {}",
                    tr(lang, "Zapisano projekt do", "Saved job to"),
                    path.display()
                ));
            }
            Err(error) => self.log.push(format!(
                "{}: {error:#}",
                tr(lang, "Nie udało się zapisać projektu", "Failed to save job")
            )),
        }
    }

    /// Render the current job to an HTML setup sheet and prompt for a save
    /// location. The sheet is fully self-contained (CSS inlined, no JS) so
    /// it prints cleanly and survives archival.
    pub(super) fn action_export_drawing(
        &mut self,
        format: geometry2d::export::DrawingFormat,
        only_selection: bool,
    ) {
        use geometry2d::export::DrawingFormat;
        let selection = only_selection.then_some(self.design.selected.as_slice());
        let result = (|| -> anyhow::Result<()> {
            let data = self.job.vectors.export_drawing(format, selection)?;
            let ext = match format {
                DrawingFormat::Svg => "svg",
                DrawingFormat::Dxf => "dxf",
                DrawingFormat::PrintHtml => "html",
                DrawingFormat::Png => "png",
            };
            let Some(mut path) = rfd::FileDialog::new()
                .add_filter(ext.to_uppercase(), &[ext])
                .set_title(tr(self.lang, "Zapisz rysunek w mm", "Save drawing in mm"))
                .set_file_name(format!("drawing.{ext}"))
                .save_file()
            else { return Ok(()); };
            if path.extension().is_none() {
                path.set_extension(ext);
                anyhow::ensure!(!path.exists(), "A file with this extension already exists");
            }
            anyhow::ensure!(path.extension().is_some_and(|s|s.eq_ignore_ascii_case(ext)), "Expected .{ext}");
            persistence::write_atomic(&path, &data)?;
            self.log.push(format!("{} {}", tr(self.lang,"Zapisano rysunek","Saved drawing"),path.display()));
            Ok(())
        })();
        if let Err(error) = result {
            self.log.push(format!("{} — {error:#}", tr(self.lang, "Błąd eksportu rysunku", "Drawing export failed")));
        }
    }

    pub(super) fn action_export_setup_sheet(&mut self) {
        let lang = self.lang;
        if self.paths_are_stale() {
            self.invalidate_toolpaths();
        }
        let file = rfd::FileDialog::new()
            .add_filter(tr(lang, "Dokument HTML", "HTML Document"), &["html", "htm"])
            .set_title(tr(lang, "Zapisz kartę ustawczą", "Save Setup Sheet"))
            .set_file_name(&format!("{}_setup.html", self.job.name))
            .save_file();
        let Some(path) = file else { return };
        let html = crate::setup_sheet::render_html(&self.job, &self.toolpaths, &self.job_timing);
        match openmill_core::persistence::write_atomic(&path, html.as_bytes()) {
            Ok(()) => self.log.push(format!(
                "{} {}",
                tr(lang, "Zapisano kartę ustawczą do", "Setup sheet saved to"),
                path.display()
            )),
            Err(e) => self.log.push(format!(
                "{}: {e}",
                tr(lang, "Nie udało się zapisać karty ustawczej", "Failed to write setup sheet")
            )),
        }
    }

    /// Snapshot the current voxel-stock iso-surface and save it as
    /// binary STL. Useful for handing the post-machining stock off to
    /// a viewer (FreeCAD's Mesh workbench, MeshLab, anything that
    /// eats STL) without needing OpenMill open.
    ///
    /// Triggers a fresh `extract_iso_surface` before the readback so
    /// the file always reflects the current state of the voxel grid
    /// — the user doesn't have to remember to toggle Smooth first.
    fn ensure_stock_export_ready(&self) -> anyhow::Result<()> {
        if !self.stock_at_cursor() || self.sim_progress <= 0.0 || self.paths_are_stale() {
            anyhow::bail!(
                "{}",
                tr(
                    self.lang,
                    "Zatrzymaj symulację i poczekaj na przeliczenie materiału przed eksportem STL.",
                    "Pause the simulation and wait for the selected stock state before exporting STL."
                )
            );
        }
        Ok(())
    }

    pub(super) fn export_carved_stock_to(&mut self, path: &Path) -> anyhow::Result<usize> {
        self.ensure_stock_export_ready()?;
        let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) else {
            anyhow::bail!("Render state unavailable");
        };
        let result = crate::stl_export::write_binary_stl(path, |writer| {
            vp.for_each_stock_surface_batch(&rs.device, &rs.queue, |batch| {
                writer.append(batch)
            })?;
            anyhow::ensure!(!writer.is_empty(), "No remaining stock surface to export");
            Ok(())
        });
        if self.show_iso_surface {
            vp.extract_iso_surface(&rs.device, &rs.queue);
        }
        result
    }

    pub(super) fn action_export_carved_stock_stl(&mut self) {
        let lang = self.lang;
        if let Err(error) = self.ensure_stock_export_ready() {
            self.log.push(format!(
                "{}: {error:#}",
                tr(lang, "Błąd eksportu STL", "STL export failed")
            ));
            return;
        }
        let file = rfd::FileDialog::new()
            .add_filter(tr(lang, "Siatka STL (binarna)", "STL mesh (binary)"), &["stl"])
            .set_title(tr(lang, "Zapisz obrobiony półfabrykat jako STL", "Save Carved Stock as STL"))
            .set_file_name(&format!("{}_stock.stl", self.job.name))
            .save_file();
        let Some(path) = file else { return };
        match self.export_carved_stock_to(&path) {
            Ok(tris) => self.log.push(format!(
                "{} {} ({tris} {}, {} kB)",
                tr(lang, "Zapisano obrobiony półfabrykat do", "Carved stock saved to"),
                path.display(),
                tr(lang, "trójkątów", "triangles"),
                std::fs::metadata(&path)
                    .map(|m| m.len() / 1024)
                    .unwrap_or(0),
            )),
            Err(e) => self.log.push(format!(
                "{}: {e}",
                tr(lang, "Błąd eksportu STL", "STL export failed")
            )),
        }
    }

    /// Save a single-file `.omp` project bundle: zipped job + model (+ optional stock mesh).
    pub(super) fn action_save_bundle(&mut self) {
        let lang = self.lang;
        let file = rfd::FileDialog::new()
            .add_filter(tr(lang, "Projekt OpenMill", "OpenMill Project"), &["omp"])
            .set_title(tr(lang, "Zapisz paczkę projektu (.omp)", "Save Project Bundle"))
            .set_file_name(&format!("{}.omp", self.job.name))
            .save_file();

        let Some(path) = file else { return };
        match bundle::save_bundle_with_stock(
            &path,
            &self.job,
            self.imported_model.as_ref(),
            self.stock_blob.as_ref(),
        ) {
            Ok(()) => {
                // The bundle is now the canonical on-disk copy — drop the
                // autosave so the next launch doesn't offer a stale recovery.
                self.autosave.mark_saved(&self.job);
                self.log.push(format!(
                    "{} {}",
                    tr(lang, "Zapisano paczkę projektu do", "Saved bundle to"),
                    path.display()
                ));
            }
            Err(e) => self.log.push(format!(
                "{}: {e:#}",
                tr(lang, "Nie udało się zapisać paczki", "Failed to save bundle")
            )),
        }
    }

    /// Open a `.omp` bundle. Replaces the current job, model, and stock mesh.
    pub(super) fn action_open_bundle(&mut self) {
        let lang = self.lang;
        let file = rfd::FileDialog::new()
            .add_filter(tr(lang, "Projekt OpenMill", "OpenMill Project"), &["omp"])
            .set_title(tr(lang, "Otwórz paczkę projektu (.omp)", "Open Project Bundle"))
            .pick_file();

        let Some(path) = file else { return };
        match bundle::load_bundle(&path) {
            Ok(loaded) if self.confirm_replace_job() => {
                self.open_project(loaded);
                self.log.push(format!(
                    "{} {}",
                    tr(lang, "Otwarto paczkę projektu z", "Opened bundle from"),
                    path.display()
                ));
            }
            Ok(_) => {}
            Err(error) => self.log.push(format!(
                "{}: {error:#}",
                tr(lang, "Nie udało się otworzyć paczki", "Failed to open bundle")
            )),
        }
    }

    pub(super) fn confirm_replace_job(&self) -> bool {
        if !self.autosave.is_dirty(&self.job) {
            return true;
        }

        let lang = self.lang;
        rfd::MessageDialog::new()
            .set_title(tr(lang, "Niezapisane zmiany", "Unsaved changes"))
            .set_description(tr(
                lang,
                "Odrzucić niezapisane zmiany w bieżącym projekcie?",
                "Discard unsaved changes in this project?",
            ))
            .set_level(rfd::MessageLevel::Warning)
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show()
            == rfd::MessageDialogResult::Ok
    }

    fn open_project(&mut self, loaded: bundle::LoadedBundle) {
        self.replace_document_with_stock(
            loaded.job,
            loaded.model_blob,
            loaded.model,
            loaded.stock_blob,
            loaded.stock_mesh,
        );
        self.autosave.mark_saved(&self.job);
    }

    pub(super) fn action_import_model(&mut self) {
        let lang = self.lang;
        if self.model_import.is_some() {
            self.log.push(
                tr(
                    lang,
                    "Import modelu już trwa; anuluj go lub poczekaj na zakończenie.",
                    "A model import is already running; cancel it or wait for completion.",
                )
                .into(),
            );
            return;
        }
        let file = rfd::FileDialog::new()
            .add_filter(tr(lang, "Modele 3D", "3D Models"), &["stl", "3mf", "step", "stp"])
            .set_title(tr(lang, "Importuj model 3D", "Import Model"))
            .pick_file();

        if let Some(path) = file {
            if let Err(error) = self.job.stock.validate() {
                self.log.push(format!(
                    "{}: {error:#}",
                    tr(lang, "Import zablokowany", "Import blocked")
                ));
                return;
            }
            if let Err(error) = self.job.settings.step_import.validate() {
                self.log.push(format!(
                    "{}: {error:#}",
                    tr(lang, "Nieprawidłowe ustawienia importu STEP", "Invalid STEP import settings")
                ));
                return;
            }
            self.log.push(format!(
                "{} {}...",
                tr(lang, "Importowanie w tle:", "Importing in background:"),
                path.display()
            ));
            self.model_import = Some(crate::import_task::ModelImportTask::spawn(
                path,
                self.job.stock.clone(),
                self.job.settings.step_import,
            ));
        }
    }

    pub(super) fn poll_model_import(&mut self, ctx: &eframe::egui::Context) {
        let lang = self.lang;
        let outcome = {
            let Some(task) = self.model_import.as_ref() else {
                return;
            };
            task.poll()
        };
        let Some(outcome) = outcome else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        if let Some(task) = self.model_import.take() {
            let cancelling = task.is_cancelling();
            task.join();
            if cancelling {
                self.log.push(
                    tr(lang, "Anulowano import modelu.", "Model import cancelled.").into(),
                );
                return;
            }
        }
        match outcome {
            crate::import_task::ImportOutcome::Loaded { path, blob, model } => {
                if let Err(error) = self.install_model(blob, model, &path, true) {
                    self.log.push(format!(
                        "{}: {error:#}",
                        tr(lang, "Nie można zastosować zaimportowanego modelu", "Cannot apply imported model")
                    ));
                }
            }
            crate::import_task::ImportOutcome::Cancelled { path } => {
                self.log.push(format!(
                    "{}: {}",
                    tr(lang, "Anulowano import", "Import cancelled"),
                    path.display()
                ));
            }
            crate::import_task::ImportOutcome::Failed { path, error } => {
                self.log.push(format!(
                    "{} ({}): {error}",
                    tr(lang, "Błąd importu", "Import failed"),
                    path.display()
                ));
            }
        }
    }

    pub(super) fn install_model(
        &mut self,
        blob: ModelBlob,
        mut model: WorkpieceModel,
        path: &Path,
        focus: bool,
    ) -> anyhow::Result<()> {
        let lang = self.lang;
        self.job.stock.validate()?;
        model.stock = self.resolved_stock_shape();
        model.validate_stock()?;
        self.job.model_position = [0.0; 3];
        self.job.model_rotation_deg = [0.0; 3];
        self.job.model_scale = [1.0; 3];
        self.job.model_path = Some(path.to_string_lossy().into_owned());
        self.job.model_source_id = None;
        self.job.repair_imported_mesh = false;
        self.job.model_is_sculpted = false;
        self.model_sources.remember(&mut self.job, &blob, &model);
        self.active_heightfield = None;
        self.sculpt_mode = false;
        self.invalidate_toolpaths();
        self.imported_model = Some(blob);
        let aabb = &model.aabb;
        let size = aabb.maxs - aabb.mins;
        self.log.push(format!(
            "{}: {:.1} × {:.1} × {:.1} mm, {} {}",
            tr(lang, "Zaimportowano model", "Imported model"),
            size.x,
            size.y,
            size.z,
            model.mesh.vertices().len(),
            tr(lang, "wierzchołków", "vertices"),
        ));

        // Upload mesh to GPU and focus camera.
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.upload_mesh(&rs.device, &model.mesh);
            let mins = aabb.mins;
            let maxs = aabb.maxs;
            if focus {
                self.camera
                    .focus_on_aabb([mins.x, mins.y, mins.z], [maxs.x, maxs.y, maxs.z]);
            }
        }

        self.model = Some(model);
        self.refresh_viewport_stock();
        self.projection_picker = Default::default();
        self.features.clear();
        if let (Some(_rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.clear_pick();
        }
        Ok(())
    }

    pub(super) fn action_verify(&mut self) {
        self.verify(false);
    }

    pub(super) fn verify_immediately(&mut self) -> bool {
        self.verify(true)
    }

    fn verify(&mut self, immediately: bool) -> bool {
        if self.nc_check.is_some() {
            self.log.push(
                tr(
                    self.lang,
                    "Weryfikacja NC jest już uruchomiona.",
                    "NC verification is already running.",
                )
                .into(),
            );
            return false;
        }
        if self.paths_are_stale() {
            self.invalidate_toolpaths();
        }
        self.set_verified_contact(None);
        let paths_failed = self.verify_paths();
        if paths_failed || !self.toolpaths.iter().zip(&self.job.operations).any(|(paths, op)|
            op.enabled && paths.iter().any(|path| !path.is_empty())) {
            return paths_failed;
        }
        let name = self.job.machine.post_processor.clone();
        if !immediately {
            self.queue_nc_check(&name, NcAction::Verify);
            return false;
        }
        let checked = build_named_nc_with_stock(
            &name,
            &self.job,
            self.model.as_ref(),
            &self.toolpaths,
            None,
            self.stock_mesh.as_ref(),
            self.lang,
        );
        self.finish_verify(checked)
    }

    fn finish_verify(&mut self, checked: anyhow::Result<CheckedNcProgram>) -> bool {
        let lang = self.lang;
        match checked {
            Ok(program) => {
                self.log.push(
                    tr(
                        lang,
                        "Weryfikacja: sprawdzono wygenerowane ruchy względem skonfigurowanej geometrii.",
                        "Verify: checked posted motion against the configured geometry.",
                    )
                    .into(),
                );
                self.log.push(if self.job.machine_travel_reference.is_some() {
                    tr(lang, "Sprawdzono skonfigurowane limity osi dla ruchów programu.",
                        "Checked configured axis limits for posted moves.")
                } else {
                    tr(lang, "Ustaw odniesienie G53, aby sprawdzić limity liniowe w ruchach NC.",
                        "Set a G53 reference to check linear travel of posted moves.")
                }.into());
                self.log_stock_audit(&program.stock);
                false
            }
            Err(error) => {
                self.log.push(format!(
                    "{}: {error:#}",
                    tr(
                        lang,
                        "Weryfikacja: sprawdzenie ruchów NC nie powiodło się",
                        "Verify: posted motion check failed"
                    )
                ));
                self.set_verified_contact(Some(&error));
                true
            }
        }
    }

    fn log_stock_audit(&mut self, audit: &StockAudit) {
        let lang = self.lang;
        if let Some(reason) = &audit.unavailable {
            self.log.push(format!(
                "{} {} {}. {reason}",
                tr(lang, "Analiza materiału niepełna po", "Stock replay incomplete after"),
                audit.blocks,
                tr(lang, "blokach", "blocks")
            ));
        } else if let Some(cell) = audit.cell_size_mm {
            let summary = match lang {
                super::theme::Lang::Pl => format!(
                    "Analiza materiału sprawdziła {} bloków z rozdzielczością {:.3} mm (niepewnych: {}).",
                    audit.blocks, cell, audit.uncertain_blocks
                ),
                super::theme::Lang::En => format!(
                    "Stock replay checked {} blocks at {:.3} mm. {} blocks had unresolved clearance at this resolution.",
                    audit.blocks, cell, audit.uncertain_blocks
                ),
            };
            self.log.push(summary);
        }
    }

    pub(super) fn verify_paths(&mut self) -> bool {
        let lang = self.lang;
        let all_paths: Vec<openmill_core::Toolpath> = self
            .toolpaths
            .iter()
            .zip(&self.job.operations)
            .filter(|(_, op)| op.enabled)
            .flat_map(|(paths, _)| paths.iter().cloned())
            .collect();
        if all_paths.is_empty() {
            self.log.push(
                tr(
                    lang,
                    "Weryfikacja: brak wygenerowanych ścieżek narzędzia.",
                    "Verify: no toolpaths generated yet.",
                )
                .into(),
            );
            return false;
        }
        let mut issues = openmill_core::verify::verify_toolpath_data_for_job(
            &all_paths,
            &self.job,
            self.model.as_ref(),
        );
        if openmill_post::requires_rotary(&all_paths) {
            if let Ok(tt) = openmill_core::TableTable::new(self.job.machine.clone()) {
                let limits = openmill_core::JointDynamicsLimits::default();
                let mut dyn_violations = 0usize;
                for (tp_idx, tp) in all_paths.iter().enumerate() {
                    if !openmill_post::requires_rotary(std::iter::once(tp)) {
                        continue;
                    }
                    if let Ok(report) = openmill_core::check_joint_dynamics(&tt, tp, &limits) {
                        for v in report.violations.iter().take(5) {
                            dyn_violations += 1;
                            issues.push(openmill_core::verify::Issue {
                                level: openmill_core::IssueLevel::Warning,
                                message: match lang {
                                    super::theme::Lang::Pl => format!(
                                        "Przekroczono dynamikę osi ({}) w punkcie {}: {} ({:.1} > {:.1})",
                                        v.metric, v.point_index, v.axis, v.value, v.limit
                                    ),
                                    super::theme::Lang::En => format!(
                                        "Joint dynamics {} exceeded at point {}: {} ({:.1} > {:.1})",
                                        v.metric, v.point_index, v.axis, v.value, v.limit
                                    ),
                                },
                                toolpath_idx: Some(tp_idx),
                                point_idx: Some(v.point_index),
                            });
                        }
                    }
                }
                if dyn_violations == 0 {
                    self.log.push(
                        tr(
                            self.lang,
                            "Dynamika osi obrotowych (A/C): OK — brak przekroczeń.",
                            "Rotary joint dynamics (A/C): OK — no limit violations.",
                        )
                        .into(),
                    );
                }
            }
        }
        if let Some(budget_issue) =
            openmill_core::check_error_budget_issue(&self.job, self.model.as_ref())
        {
            issues.push(budget_issue);
        }
        if issues.is_empty() {
            self.log.push(
                tr(
                    lang,
                    "Weryfikacja: ✓ brak problemów ze ścieżkami.",
                    "Verify: ✓ no toolpath issues.",
                )
                .into(),
            );
            return false;
        }
        let n_err = issues
            .iter()
            .filter(|i| i.level == openmill_core::IssueLevel::Error)
            .count();
        let n_warn = issues.len() - n_err;
        self.log.push(match lang {
            super::theme::Lang::Pl => format!(
                "Weryfikacja: {n_err} błędów, {n_warn} ostrzeżeń — szczegóły poniżej."
            ),
            super::theme::Lang::En => format!(
                "Verify: {n_err} error(s), {n_warn} warning(s) — see below."
            ),
        });
        for i in &issues {
            let prefix = match i.level {
                openmill_core::IssueLevel::Error => tr(lang, "  ✗ BŁĄD:", "  ✗ ERROR:"),
                openmill_core::IssueLevel::Warning => tr(lang, "  ⚠ ostrz.:", "  ⚠ warn :"),
            };
            self.log.push(format!("{prefix} {}", i.message));
        }
        n_err > 0
    }

    pub(super) fn action_export_default_gcode(&mut self) {
        let name = self.job.machine.post_processor.clone();
        self.action_export_gcode(&name);
    }

    pub(super) fn action_export_gcode(&mut self, controller: &str) {
        let lang = self.lang;
        if self.nc_check.is_some() {
            self.log.push(
                tr(
                    lang,
                    "Weryfikacja NC jest już uruchomiona.",
                    "NC verification is already running.",
                )
                .into(),
            );
            return;
        }
        if let Err(error) = self.job.stock.validate() {
            self.log.push(error.to_string());
            return;
        }
        if self.paths_are_stale() {
            self.invalidate_toolpaths();
            self.log.push(
                tr(
                    lang,
                    "Projekt został zmieniony. Wygeneruj ścieżki ponownie przed eksportem.",
                    "Job changed. Regenerate toolpaths before exporting.",
                )
                .into(),
            );
            return;
        }
        if self.generation.is_some() {
            self.log.push(
                tr(
                    lang,
                    "Eksport zablokowany: trwa generowanie ścieżek.",
                    "Export blocked: generation is still running.",
                )
                .into(),
            );
            return;
        }
        if self.model_import.is_some() {
            self.log.push(
                tr(
                    lang,
                    "Eksport zablokowany: trwa import modelu 3D.",
                    "Export blocked: a model import is still running.",
                )
                .into(),
            );
            return;
        }
        if let Err(error) = verify_export_coverage(&self.job, &self.toolpaths, lang) {
            self.log.push(format!(
                "{}: {error:#}",
                tr(lang, "Eksport zablokowany", "Export blocked")
            ));
            return;
        }

        // Auto-verify before exporting. If any errors fire, refuse to write
        // and ask the user to fix them. Warnings don't block — they're just
        // logged.
        if self.verify_paths() {
            self.log.push(
                tr(
                    lang,
                    "Eksport przerwany: weryfikacja zgłosiła błędy. Napraw je i spróbuj ponownie.",
                    "Export aborted: verification reported errors. Fix them or use Verify menu to review.",
                )
                .into(),
            );
            return;
        }

        self.set_verified_contact(None);
        self.queue_nc_check(controller, NcAction::Export);
    }

    fn queue_nc_check(&mut self, name: &str, action: NcAction) {
        let lang = self.lang;
        if self.generation.is_some() || self.model_import.is_some() {
            self.log.push(
                tr(
                    lang,
                    "Poczekaj na zakończenie generowania ścieżek lub importu modelu.",
                    "Wait for toolpath generation or model import to finish.",
                )
                .into(),
            );
            return;
        }
        let snapshot = match self.job.state_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.log.push(format!(
                    "{}: {error}",
                    tr(
                        lang,
                        "Nie można utworzyć migawki projektu do weryfikacji NC",
                        "Cannot snapshot this job for NC verification"
                    )
                ));
                return;
            }
        };
        let job = self.job.clone();
        let model = self.model.clone();
        let paths = self.toolpaths.clone();
        let stock_mesh = self.stock_mesh.clone();
        let name = name.to_owned();
        let (sender, output) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker = std::thread::Builder::new().name("openmill-nc-check".into()).spawn(move || {
            let result = openmill_core::toolpath::cancellation::with_cancel_flag(worker_cancel.clone(), || {
                build_named_nc_with_stock(&name, &job, model.as_ref(), &paths, Some(&worker_cancel), stock_mesh.as_ref(), lang)
            });
            let _ = sender.send(result);
        });
        match worker {
            Ok(_) => {
                self.nc_check = Some(PendingNc { action, snapshot, output, cancel });
                self.log.push(tr(self.lang, "Sprawdzam program NC…", "Checking the NC program…").into());
            }
            Err(error) => self.log.push(format!(
                "{}: {error}",
                tr(lang, "Nie można uruchomić weryfikacji NC", "Cannot start NC verification")
            )),
        }
    }

    pub(super) fn poll_nc_check(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.nc_check.take() else { return };
        let result = match pending.output.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                self.nc_check = Some(pending);
                ctx.request_repaint_after(std::time::Duration::from_millis(32));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("NC verification stopped unexpectedly")),
        };
        if self.generation.is_some() || self.model_import.is_some()
            || self.job.state_snapshot().ok().as_ref() != Some(&pending.snapshot) {
            self.log.push(tr(self.lang, "Projekt zmienił się podczas weryfikacji. Sprawdź ścieżki ponownie.",
                "The job changed during verification. Check the toolpaths again.").into());
            return;
        }
        match pending.action {
            NcAction::Verify => { self.finish_verify(result); }
            NcAction::Export => self.finish_export_gcode(result),
        }
        ctx.request_repaint();
    }

    pub(super) fn cancel_nc_check(&mut self) {
        if self.nc_check.take().is_some() {
            self.log.push(tr(self.lang, "Anulowano weryfikację NC po zmianie projektu lub ścieżek.",
                "NC verification was cancelled after the job or toolpaths changed.").into());
        }
    }

    fn finish_export_gcode(&mut self, checked: anyhow::Result<CheckedNcProgram>) {
        let lang = self.lang;
        let output = match checked {
            Ok(program) => {
                self.log_stock_audit(&program.stock);
                program.text
            }
            Err(error) => {
                self.log.push(format!(
                    "{}: {error:#}",
                    tr(lang, "Eksport zablokowany", "Export blocked")
                ));
                self.set_verified_contact(Some(&error));
                return;
            }
        };
        let file = rfd::FileDialog::new()
            .add_filter("G-code", &["nc", "ngc", "gcode"])
            .set_title(tr(lang, "Eksportuj G-code", "Export G-code"))
            .set_file_name("output.nc")
            .save_file();

        let Some(path) = file else { return };
        match openmill_core::persistence::write_atomic(&path, output.as_bytes()) {
            Ok(()) => {
                let lines = output.lines().count();
                self.log.push(format!(
                    "{} {} {} {}",
                    tr(lang, "Wyeksportowano", "Exported"),
                    lines,
                    tr(lang, "linii G-code do", "lines of G-code to"),
                    path.display()
                ));
            }
            Err(e) => self.log.push(format!(
                "{}: {e}",
                tr(lang, "Nie udało się zapisać pliku G-code", "Failed to write G-code")
            )),
        }
    }

    /// Generate toolpath for the selected operation.
    pub(super) fn generate_selected_toolpath(&mut self) {
        if let Some(index) = self.selected_op {
            self.start_generation(Some(index));
        }
    }

    pub(super) fn update_sim_gcode(&mut self) {
        let lang = self.lang;
        self.sim_nc_seconds = None;
        self.sim_gcode.clear();
        self.nc_follow = Default::default();
        self.sim_rotary_angles.clear();
        let Some(idx) = self.selected_op else { return };
        if idx >= self.toolpaths.len() || idx >= self.job.operations.len() {
            return;
        }

        if self.toolpaths[idx].is_empty() {
            return;
        }
        let name = &self.job.machine.post_processor;
        if !openmill_post::POST_PROCESSOR_NAMES.contains(&name.as_str()) {
            self.log.push(format!(
                "{} {name:?}.",
                tr(lang, "Nie można podejrzeć NC dla nieznanego kontrolera", "Cannot preview NC for unknown controller")
            ));
            return;
        }
        let post = get_post(name);
        let op = &self.job.operations[idx];
        let mut offsets = Vec::new();
        let mut offset = 0;
        for path in &self.toolpaths[idx] {
            offsets.push(offset);
            offset += path.points.len();
        }
        let (origin, machine) = match nc_coordinates_with_stock(&self.job, self.model.as_ref(), self.stock_mesh.as_ref()) {
            Ok(frame) => frame,
            Err(error) => {
                self.log.push(format!(
                    "{}: {error:#}",
                    tr(lang, "Nie można podejrzeć NC", "Cannot preview NC")
                ));
                return;
            }
        };
        let paths = nc_paths(&self.toolpaths[idx], origin);
        let rotary_program =
            nc_program_uses_rotary(&self.job, &self.toolpaths) || openmill_post::requires_rotary(paths.iter());
        match openmill_post::post_operation_in_program(
            post.as_ref(),
            op,
            &paths,
            &self.job.tools,
            &machine,
            &mut None,
            rotary_program,
        ) {
            Ok(lines) => {
                self.sim_gcode = lines
                    .into_iter()
                    .map(|(line, source)| {
                        (line, source.map(|p| offsets[p.path_index] + p.point_index))
                    })
                    .collect();
                self.nc_follow = super::panels::NcFollow::new(&self.sim_gcode, offset);
                if !self.job.machine.geometry.is_empty() {
                    self.sim_rotary_angles = openmill_post::rotary_angles_by_point(&self.sim_gcode, offset);
                }
            }
            Err(error) => self.log.push(format!(
                "{}: {error:#}",
                tr(lang, "Błąd postprocesora", "Post-processor error")
            )),
        }
    }

    pub(super) fn update_sim_viewport(&mut self) {
        let paths = self
            .selected_op
            .and_then(|index| self.toolpaths.get(index))
            .map(Vec::as_slice)
            .unwrap_or_default();
        self.sim_dwells = openmill_core::toolpath::playback::PlaybackDwells::from_paths(paths);

        // Resolve the stock envelope + tool radius for air-cut shading.
        // Without these the viewport falls back to plain move-type colors.
        let stock_aabb = self.model.as_ref().map(|m| m.stock_aabb()).or_else(|| {
            crate::generate::blank_stock_model_with_mesh(&self.job.stock, self.stock_mesh.as_ref())
                .map(|blank| blank.stock_aabb())
        });
        if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.upload_toolpath(&rs.device, paths, stock_aabb.as_ref(), &self.job.tools);
        }
    }
}

fn requires_rest_check(op: &Operation) -> bool {
    op.enabled && op.strategy == "Outline V-Carve"
        && op.params["surface_projection"]["enabled"] == true
        && op.params["surface_projection"]["finish"].is_object()
}

fn verify_export_coverage(
    job: &Job,
    toolpaths: &[Vec<Toolpath>],
    lang: super::theme::Lang,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        job.operations.iter().any(|op| op.enabled),
        "{}",
        tr(
            lang,
            "Brak włączonych operacji do eksportu.",
            "There are no enabled operations to export."
        )
    );
    let missing: Vec<_> = job
        .operations
        .iter()
        .enumerate()
        .filter(|(index, op)| {
            op.enabled
                && !toolpaths
                    .get(*index)
                    .is_some_and(|paths| paths.iter().any(|path| !path.is_empty()))
        })
        .map(|(index, op)| format!("{} (\"{}\")", index + 1, op.name))
        .collect();
    anyhow::ensure!(
        missing.is_empty(),
        "{}: {}",
        tr(
            lang,
            "Najpierw wygeneruj ścieżki dla włączonych operacji",
            "Generate toolpaths for these enabled operations first"
        ),
        missing.join(", ")
    );
    for (i, op) in job.operations.iter().enumerate().filter(|(_, op)| requires_rest_check(op)) {
        let result = toolpaths[i].iter().find_map(|p| p.projection_residual);
        anyhow::ensure!(
            matches!(result, Some(openmill_core::surface::residual_finish::ProjectionResidual::Covered { .. })),
            "{}",
            match lang {
                super::theme::Lang::Pl => format!(
                    "Wygeneruj ponownie wszystkie ścieżki, aby zweryfikować obróbkę resztek w '{}'",
                    op.name
                ),
                super::theme::Lang::En => format!(
                    "Regenerate all paths to verify residual finishing in '{}'",
                    op.name
                ),
            }
        );
    }
    Ok(())
}

#[derive(Debug)]
pub(super) struct CheckedNcProgram {
    pub text: String,
    pub stock: StockAudit,
}

fn build_named_nc_with_stock(
    name: &str,
    job: &Job,
    model: Option<&WorkpieceModel>,
    toolpaths: &[Vec<Toolpath>],
    cancel: Option<&AtomicBool>,
    stock_mesh: Option<&Arc<parry3d::shape::TriMesh>>,
    lang: super::theme::Lang,
) -> anyhow::Result<CheckedNcProgram> {
    anyhow::ensure!(openmill_post::POST_PROCESSOR_NAMES.contains(&name), "Unknown controller {name:?}");
    build_nc_program_impl(get_post(name).as_ref(), job, model, toolpaths, cancel, stock_mesh, lang)
}

pub(super) fn build_nc_program(
    post: &dyn PostProcessor,
    job: &Job,
    model: Option<&WorkpieceModel>,
    toolpaths: &[Vec<Toolpath>],
) -> anyhow::Result<CheckedNcProgram> {
    build_nc_program_impl(post, job, model, toolpaths, None, None, super::theme::Lang::En)
}

fn build_nc_program_impl(
    post: &dyn PostProcessor,
    job: &Job,
    model: Option<&WorkpieceModel>,
    toolpaths: &[Vec<Toolpath>],
    cancel: Option<&AtomicBool>,
    stock_mesh: Option<&Arc<parry3d::shape::TriMesh>>,
    lang: super::theme::Lang,
) -> anyhow::Result<CheckedNcProgram> {
    verify_export_coverage(job, toolpaths, lang)?;
    let (origin, machine) = nc_coordinates_with_stock(job, model, stock_mesh)?;
    let rotary_program = nc_program_uses_rotary(job, toolpaths);
    let mut output = post.header(&job.machine.post_config);
    let stock = if let Some(model) = model {
        Some(StockSweep::from_model(model, origin))
    } else {
        crate::generate::blank_stock_model_with_mesh(&job.stock, stock_mesh).map(|blank| {
            let bounds = blank.stock_aabb();
            StockSweep::blank_box(bounds.mins.cast().into(), bounds.maxs.cast().into(), origin)
        })
    };
    let mut checked_motion = openmill_post::MotionCheckedProgram::with_project_origin(
        post, &machine, &job.fixtures, rotary_program, origin,
    )?.with_cancellation(cancel);
    let last_finish = job.operations.iter().rposition(requires_rest_check);
    let mut posted_history = crate::generate::ResidualHistory::default();
    if let Some(reference) = &job.machine_travel_reference {
        checked_motion = checked_motion.with_axis_travel(&job.machine.travel_limits, reference);
    }
    if let Some(model) = model {
        checked_motion = checked_motion.with_target(model, origin);
    } else if let Some(blank) = crate::generate::blank_stock_model_with_mesh(&job.stock, stock_mesh) {
        let aabb = blank.stock_aabb();
        checked_motion = checked_motion.with_workpiece_stock(
            [aabb.mins.x as f64, aabb.mins.y as f64, aabb.mins.z as f64],
            [aabb.maxs.x as f64, aabb.maxs.y as f64, aabb.maxs.z as f64],
        )?;
    }
    if let Some(stock) = stock {
        checked_motion = checked_motion.with_stock(stock);
    }
    for (index, op) in job
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.enabled)
    {
        anyhow::ensure!(!cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)), "NC verification cancelled");
        let paths = nc_paths(&toolpaths[index], origin);
        let lines = checked_motion.post_operation(op, &paths, &job.tools)?;
        if last_finish.is_some_and(|last| index <= last) {
            let actual = openmill_post::posted_vertical_paths(&lines, &paths, machine.post_config.units, origin)?;
            posted_history.record(op, &actual);
            if requires_rest_check(op) {
                posted_history.verify_posted(job, op, model.context("Missing projection model")?, &actual, cancel)
                    .with_context(|| format!("Checking posted residuals and overcut for '{}'", op.name))?;
            }
        }
        for (line, _) in lines {
            output.push_str(&line);
        }
    }
    output.push_str(&post.footer());
    let stock = checked_motion.stock_audit();
    Ok(CheckedNcProgram { text: output, stock })
}

#[cfg(test)]
pub(super) fn estimate_job_timing(
    job: &Job,
    model: Option<&WorkpieceModel>,
    toolpaths: &[Vec<Toolpath>],
) -> JobTiming {
    estimate_job_timing_with_stock(job, model, toolpaths, None)
}

pub(super) fn estimate_job_timing_with_stock(
    job: &Job,
    model: Option<&WorkpieceModel>,
    toolpaths: &[Vec<Toolpath>],
    stock_mesh: Option<&Arc<parry3d::shape::TriMesh>>,
) -> JobTiming {
    let paths_for = |index: usize| {
        toolpaths.get(index).filter(|paths| paths.iter().any(|path| !path.is_empty()))
    };
    let estimate = || -> anyhow::Result<JobTiming> {
        let name = &job.machine.post_processor;
        anyhow::ensure!(
            openmill_post::POST_PROCESSOR_NAMES.contains(&name.as_str()),
            "Unknown controller {name:?}"
        );
        let post = get_post(name);
        let (origin, machine) = nc_coordinates_with_stock(job, model, stock_mesh)?;
        let rotary_program = nc_program_uses_rotary(job, toolpaths);
        let mut timer = openmill_post::ProgramTimer::new(post.as_ref(), &machine, rotary_program)?;
        let mut operations = Vec::with_capacity(job.operations.len());
        for (index, op) in job.operations.iter().enumerate() {
            let mut playback = None;
            let timing = if !op.enabled {
                OperationTiming::Disabled
            } else if let Some(paths) = paths_for(index) {
                match timer.estimate_with_playback(op, &nc_paths(paths, origin), &job.tools) {
                    Ok((metrics, clock)) => {
                        playback = Some(clock);
                        OperationTiming::Ready(metrics)
                    }
                    Err(error) => {
                        timer.reset();
                        OperationTiming::Unavailable(format!("{error:#}"))
                    }
                }
            } else {
                timer.reset();
                OperationTiming::Pending
            };
            operations.push((timing, playback));
        }
        Ok(JobTiming(operations))
    };
    estimate().unwrap_or_else(|error| {
        JobTiming(job.operations.iter().enumerate().map(|(index, op)| {
            if !op.enabled {
                OperationTiming::Disabled
            } else if paths_for(index).is_some() {
                OperationTiming::Unavailable(format!("{error:#}"))
            } else {
                OperationTiming::Pending
            }
        }).map(|state| (state, None)).collect())
    })
}

fn nc_program_uses_rotary(job: &Job, toolpaths: &[Vec<Toolpath>]) -> bool {
    openmill_post::requires_rotary(
        job.operations.iter().zip(toolpaths)
            .filter(|(op, _)| op.enabled)
            .flat_map(|(_, paths)| paths),
    )
}

#[cfg(test)]
fn nc_coordinates<'a>(
    job: &'a Job,
    model: Option<&WorkpieceModel>,
) -> anyhow::Result<(nalgebra::Vector3<f64>, Cow<'a, MachineConfig>)> {
    nc_coordinates_with_stock(job, model, None)
}

fn nc_coordinates_with_stock<'a>(
    job: &'a Job,
    model: Option<&WorkpieceModel>,
    stock_mesh: Option<&Arc<parry3d::shape::TriMesh>>,
) -> anyhow::Result<(nalgebra::Vector3<f64>, Cow<'a, MachineConfig>)> {
    let origin = if job.program_uses_work_origin && job.work_origin != WorkOriginPreset::ModelOrigin {
        let bounds = model
            .map(WorkpieceModel::stock_aabb)
            .or_else(|| {
                crate::generate::blank_stock_model_with_mesh(&job.stock, stock_mesh)
                    .map(|blank| blank.stock_aabb())
            })
            .context("A valid stock is required to resolve the program origin")?;
        nalgebra::Vector3::from(
            job.work_origin.point_on_bounds(bounds.mins.into(), bounds.maxs.into()),
        ).cast::<f64>()
    } else {
        nalgebra::Vector3::zeros()
    };
    // Residual verification requires a one-to-one mapping to the CAM points.
    // Custom blocks may also leave a different modal state for later operations.
    let disable_arcs = job.machine.post_config.xy_arcs && (
        job.operations.iter().any(|op| op.enabled && (requires_rest_check(op) || !op.gcode_command.trim().is_empty()))
        || job.tools.iter().any(|tool| tool.tool_change_gcode.as_deref().is_some_and(|s| !s.trim().is_empty()))
    );
    if !disable_arcs && origin == nalgebra::Vector3::zeros() && job.machine_travel_reference.is_none() {
        return Ok((origin, Cow::Borrowed(&job.machine)));
    }
    let mut machine = job.machine.clone();
    machine.post_config.xy_arcs &= !disable_arcs;
    // Keep motion and rotary compensation in the same translated frame.
    machine.pivot_offset -= origin;
    machine.travel_limits.x.0 -= origin.x;
    machine.travel_limits.x.1 -= origin.x;
    machine.travel_limits.y.0 -= origin.y;
    machine.travel_limits.y.1 -= origin.y;
    machine.travel_limits.z.0 -= origin.z;
    machine.travel_limits.z.1 -= origin.z;
    if job.machine_travel_reference.is_some() {
        // The calibrated replay checks the posted lift with the current
        // tool's measured Z. The legacy lift check uses project-space Z.
        machine.travel_limits.z = (f64::NEG_INFINITY, f64::INFINITY);
    }
    Ok((origin, Cow::Owned(machine)))
}

fn nc_paths(paths: &[Toolpath], origin: nalgebra::Vector3<f64>) -> Cow<'_, [Toolpath]> {
    if origin == nalgebra::Vector3::zeros() {
        return Cow::Borrowed(paths);
    }
    let mut translated = paths.to_vec();
    for path in &mut translated {
        if let Some(clearance) = &mut path.rotary_clearance_z {
            *clearance -= origin.z;
        }
        for point in &mut path.points {
            point.position -= origin;
        }
    }
    Cow::Owned(translated)
}


fn save_json_job(path: &Path, job: &Job, blob: Option<&ModelBlob>) -> anyhow::Result<()> {
    use std::hash::{DefaultHasher, Hash, Hasher};

    job.validate_document()?;
    let mut document = job.clone();
    if let Some(blob) = blob {
        let source = job.model_path.as_deref().map(Path::new).filter(|source| {
            source.is_absolute() && std::fs::read(source).is_ok_and(|bytes| bytes == blob.bytes)
        });
        document.model_path = Some(if let Some(source) = source {
            source.to_string_lossy().into_owned()
        } else {
            // Write a local model for imported bundles and generated geometry.
            // Repeated saves reuse it, while different geometry keeps its own file.
            let mut hasher = DefaultHasher::new();
            blob.bytes.hash(&mut hasher);
            let mut name = format!("model-{:016x}.{}", hasher.finish(), blob.ext);
            let mut local_path = path.with_file_name(&name);
            if local_path.exists()
                && !std::fs::read(&local_path).is_ok_and(|bytes| bytes == blob.bytes)
            {
                name = format!("model-{}.{}", openmill_core::job::new_entity_id(), blob.ext);
                local_path = path.with_file_name(&name);
            }
            if !local_path.exists() {
                openmill_core::persistence::write_atomic(&local_path, &blob.bytes)?;
            }
            name
        });
    } else {
        anyhow::ensure!(
            document.model_path.is_none(),
            "Project model is unavailable"
        );
        anyhow::ensure!(
            !matches!(document.stock, StockDef::ImportedModel),
            "Imported model stock requires a model file"
        );
    }
    openmill_core::persistence::write_atomic(path, &serde_json::to_vec_pretty(&document)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_export_requires_exactly_the_displayed_operation_and_cursor() {
        let mut app = OpenMillApp::initial_state(None, None);
        app.view_mode = super::super::ViewMode::Simulation;
        app.selected_op = Some(0);
        app.sim_op_idx = Some(0);
        app.sim_prev_progress = 1.;
        app.sim_progress = 0.4;
        // The slider moved backwards but the GPU still holds the final stock.
        assert!(app.ensure_stock_export_ready().is_err());
        app.sim_prev_progress = f64::from(app.sim_progress);
        assert!(app.ensure_stock_export_ready().is_ok());
        app.sim_op_idx = Some(1);
        assert!(app.ensure_stock_export_ready().is_err());
        app.sim_op_idx = Some(0);
        app.sim_playing = true;
        assert!(app.ensure_stock_export_ready().is_err());
        app.sim_playing = false;
        app.sim_progress = 1.;
        assert!(app.ensure_stock_export_ready().is_err());
        app.sim_prev_progress = 1.;
        assert!(app.ensure_stock_export_ready().is_ok());
        app.toolpaths_job = app.job.toolpath_snapshot().ok();
        app.job.model_position[0] += 1.;
        assert!(app.ensure_stock_export_ready().is_err());
        app.job.model_position[0] -= 1.;
        app.sim_progress = f32::NAN;
        assert!(app.ensure_stock_export_ready().is_err());
    }

    #[test]
    fn setup_runtime_omits_disabled_paths_and_withholds_total_for_missing_nc() {
        let mut job = Job::default();
        job.machine.rapid_feed_mm_min = 600.;
        job.machine.tool_change_seconds = 2.;
        let mut op: Operation = serde_json::from_value(serde_json::json!({
            "name": "Profile", "tool_id": 1, "strategy": "2D Profile",
            "params": {}, "spindle_speed": 10000., "enabled": true
        })).unwrap();
        op.enabled = false;
        let mut skipped = op.clone();
        skipped.name = "Disabled cut".into();
        op.enabled = true;
        job.operations = vec![op.clone(), skipped, op];
        let mut path = Toolpath::new(1, OperationType::Contour, "Profile");
        path.points.push(ToolpathPoint::rapid(nalgebra::Point3::origin()));
        path.points.push(ToolpathPoint {
            position: nalgebra::Point3::new(10., 0., 0.),
            orientation: nalgebra::Vector3::z_axis(),
            feed_rate: 60.,
            move_type: MoveType::Linear,
        });
        path.finish_pass(1);
        let mut paths = vec![vec![path.clone()], vec![path.clone()], vec![]];
        let partial = estimate_job_timing(&job, None, &paths);
        assert!(partial.total().is_none());
        assert!(partial.playback(1).is_none());
        assert!(partial.playback(2).is_none());
        assert!(matches!(partial.operation(1), OperationTiming::Disabled));
        let html = crate::setup_sheet::render_html(&job, &paths, &partial);
        assert!(html.contains("Unavailable until all enabled operations have valid NC"));
        assert!(html.contains("<td>12s</td><td>1</td><td>1</td><td>generated</td>"));

        paths[2].push(path);
        let complete = estimate_job_timing(&job, None, &paths);
        let metrics = complete.total().unwrap();
        assert_eq!(metrics.tool_changes, 1);
        assert_eq!(metrics.feed_runs, 2);
        assert_eq!(metrics.machining_passes, Some(2));
        assert!((metrics.total_minutes() * 60. - 23.).abs() < 1e-8);
        let html = crate::setup_sheet::render_html(&job, &paths, &complete);
        assert!(html.contains("23s (cut 20s · rapid 1s)"));
        assert!(html.contains("<td>—</td><td>—</td><td>—</td><td>disabled</td>"));

        let mut app = OpenMillApp::initial_state(None, None);
        app.job_timing = complete;
        app.sim_use_nc_time = true;
        app.selected_op = Some(0);
        // Two seconds to load the first tool, ten to make the cut.
        app.advance_preview(1.);
        assert_eq!(app.sim_progress, 0.);
        app.advance_preview(6.);
        assert!((app.sim_progress - 0.5).abs() < 1e-6);
        app.sim_progress = 0.25;
        app.advance_preview(1.);
        assert!((app.sim_progress - 0.35).abs() < 1e-6);
        app.reset_playback();
        app.selected_op = Some(2);
        // The same tool returns 10 mm at 600 mm/min before the next cut.
        app.advance_preview(1.);
        assert!(app.sim_progress < 1e-6);
        app.advance_preview(10.);
        assert_eq!(app.sim_progress, 1.);
        app.reset_playback();
        app.sim_use_nc_time = false;
        app.advance_preview(1.);
        assert!((app.sim_progress - 0.1).abs() < 1e-6);
    }

    #[test]
    fn nc_export_rejects_missing_enabled_operations() {
        let mut job: Job =
            serde_json::from_str(include_str!("../../../examples/outline-vcarve/job.json"))
                .unwrap();
        let mut first = job.operations.remove(0);
        first.name = "First".into();
        first.enabled = true;
        let mut second = first.clone();
        second.id = openmill_core::job::new_entity_id();
        second.name = "Finish".into();
        second.enabled = true;
        job.operations = vec![first, second];
        let mut path = Toolpath::new(1, OperationType::Finishing, "Example");
        path.points
            .push(ToolpathPoint::rapid(nalgebra::Point3::origin()));
        let paths = vec![vec![path]];
        let error = verify_export_coverage(&job, &paths, crate::app::theme::Lang::En).unwrap_err();
        assert!(error.to_string().contains("2 (\"Finish\")"));
        job.operations[1].enabled = false;
        verify_export_coverage(&job, &paths, crate::app::theme::Lang::En).unwrap();
    }

    #[test]
    fn fixture_export_uses_work_origin_and_skips_disabled_operations() {
        let mut job = Job {
            work_origin: WorkOriginPreset::BottomFrontLeft,
            program_uses_work_origin: true,
            stock: StockDef::FixedBox { width: 40., depth: 30., height: 20. },
            ..Job::default()
        };
        let op: Operation = serde_json::from_value(serde_json::json!({
            "name": "On clamp", "tool_id": 1, "strategy": "Drilling",
            "params": {}, "spindle_speed": 9000., "enabled": true
        })).unwrap();
        let mut clear = op.clone();
        clear.name = "Beside clamp".into();
        job.operations = vec![op, clear];
        let post = get_post("LinuxCNC");
        let (offset, _) = nc_coordinates(&job, None).unwrap();
        assert_ne!(offset, nalgebra::Vector3::zeros());
        job.fixtures.push(Fixture::new_box("Edge clamp", [0.5; 3],
            [offset.x + 7., offset.y, offset.z + 24.]));
        let path = |x| {
            let mut path = Toolpath::new(1, OperationType::Drilling, "Drill");
            let start = nalgebra::Point3::new(x, offset.y, offset.z + 30.);
            path.points.push(ToolpathPoint::rapid(start));
            path.points.push(ToolpathPoint {
                position: start - nalgebra::Vector3::z() * 12.,
                orientation: nalgebra::Vector3::z_axis(),
                feed_rate: 50.,
                move_type: MoveType::Linear,
            });
            path
        };
        let paths = vec![vec![path(offset.x + 7.)], vec![path(offset.x + 23.)]];
        let error = build_nc_program(post.as_ref(), &job, None, &paths).unwrap_err();
        assert!(format!("{error:#}").contains("Fixture 'Edge clamp': cutter"), "{error:#}");
        job.operations[0].enabled = false;
        let nc = build_nc_program(post.as_ref(), &job, None, &paths).unwrap().text;
        assert!(nc.contains("X23.0000"));
    }

    #[test]
    fn nc_export_returns_rotary_axes_for_a_separate_vertical_operation() {
        let mut job = Job::default();
        let op: Operation = serde_json::from_value(serde_json::json!({
            "name": "Indexed", "tool_id": 1, "strategy": "3+2 Indexed",
            "params": {}, "spindle_speed": 10000., "enabled": true
        })).unwrap();
        let mut vertical_op = op.clone();
        vertical_op.id = openmill_core::job::new_entity_id();
        job.operations = vec![op, vertical_op];
        let mut vertical = Toolpath::new(1, OperationType::Finishing, "Vertical pass");
        vertical.points.push(ToolpathPoint::rapid(nalgebra::Point3::new(0., 0., 5.)));
        let mut tilted = vertical.clone();
        tilted.name = "Tilted pass".into();
        tilted.points[0].orientation = nalgebra::Unit::new_normalize(nalgebra::Vector3::new(0., 0.4, 1.));
        let paths = vec![vec![tilted], vec![vertical]];
        for name in ["FluidNC", "Fanuc"] {
            let post = get_post(name);
            let nc = build_nc_program(post.as_ref(), &job, None, &paths).unwrap().text;
            let (_, vertical) = nc.split_once("(Vertical pass)").unwrap();
            assert!(vertical.lines().any(|line| {
                let words = line.split_whitespace().collect::<Vec<_>>();
                words.contains(&"G0") && ['A', 'C'].into_iter().all(|axis| words.iter().any(|word| {
                    word.strip_prefix(axis).and_then(|value| value.parse::<f64>().ok()) == Some(0.)
                }))
            }), "{name} did not reset the rotary axes in the second operation:\n{vertical}");
        }
        job.operations[0].enabled = false;
        let nc = build_nc_program(get_post("FluidNC").as_ref(), &job, None, &paths).unwrap().text;
        assert!(nc.lines().filter(|line| line.starts_with("G0 ")).all(|line| !line.contains(" A") && !line.contains(" C")));
    }

    #[test]
    fn json_saved_from_an_embedded_model_reopens_with_its_geometry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("job.json");
        let job = Job {
            model_path: Some("embedded.stl".into()),
            model_position: [1.0, 2.0, 3.0],
            ..Job::default()
        };
        let blob = ModelBlob {
            filename: "embedded.stl".into(),
            ext: "stl".into(),
            bytes: include_bytes!("../../../openmill-core/tests/fixtures/box_mm.stl").to_vec(),
        };
        save_json_job(&path, &job, Some(&blob)).unwrap();
        let loaded = load_json_job(&path).unwrap();
        assert_eq!(loaded.model_blob.unwrap().bytes, blob.bytes);
        assert_eq!(
            loaded.model.unwrap().position.as_slice(),
            &job.model_position
        );
    }

    #[test]
    fn omp_profile_arc_export_and_rest_fallback() {
        use openmill_core::{geometry2d::Path2, Profile2DParams, ProfileSide};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("arc.omp");
        let mut job = Job {
            stock: StockDef::FixedBox { width: 80., depth: 60., height: 30. },
            work_origin: WorkOriginPreset::BottomFrontLeft,
            program_uses_work_origin: true,
            ..Job::default()
        };
        assert!(!job.machine.post_config.xy_arcs);
        job.machine.post_processor = "GRBL".into();
        job.machine.post_config.xy_arcs = true;
        job.tools[0] = Tool::flat_end(1, "Flat", 2., 12.);
        let id = job.vectors.add("circle", vec![Path2::ellipse([0.,0.], [10.,10.])]);
        let params = Profile2DParams {
            vector_ids: vec![id],
            side: ProfileSide::OnLine,
            start_z: 0.,
            cut_depth_mm: 1.,
            step_down_mm: 1.,
            ..Default::default()
        };
        job.operations.push(serde_json::from_value(serde_json::json!({
            "name":"Circle","tool_id":1,"strategy":"2D Profile",
            "params":params,"spindle_speed":9000.,"enabled":true
        })).unwrap());
        bundle::save_bundle(&file, &job, None).unwrap();
        let mut job = bundle::load_bundle(&file).unwrap().job;
        let blank = crate::generate::blank_stock_model(&job.stock).unwrap();
        let paths = vec![crate::generate::dispatch_with_document(
            &job.operations[0], &blank, &job.tools[0], &job.machine,
            &job.assets, &job.vectors, &job.tools,
        ).unwrap()];
        let post = get_post("GRBL");
        let export = |job: &Job| build_nc_program(post.as_ref(), job, None, &paths).unwrap().text;
        let nc = export(&job);
        assert!(nc.contains("G02 ") || nc.contains("G03 "), "{nc}");
        job.machine.post_config.xy_arcs = false;
        let linear = export(&job);
        assert!(!linear.contains("G02 ") && !linear.contains("G03 "));
        assert!(nc.len() < linear.len()/2);
        println!("OMP GRBL {} -> {} bytes, G1 {} -> {}, arcs {}", linear.len(), nc.len(),
            linear.matches("G1 ").count(), nc.matches("G1 ").count(),
            nc.matches("G02 ").count()+nc.matches("G03 ").count());
        job.machine.post_config.xy_arcs = true;
        let mut pocket = job.clone();
        pocket.operations[0].strategy = "2D Pocket".into();
        pocket.operations[0].params = serde_json::to_value(openmill_core::Pocket2DParams {
            vector_ids: vec![pocket.vectors.entities[0].id.clone()],
            cut_depth_mm: 1., step_down_mm: 1., ..Default::default()
        }).unwrap();
        let passes = vec![crate::generate::dispatch_with_document(
            &pocket.operations[0], &blank, &pocket.tools[0], &pocket.machine,
            &pocket.assets, &pocket.vectors, &pocket.tools,
        ).unwrap()];
        let compact = build_nc_program(post.as_ref(), &pocket, None, &passes).unwrap().text;
        pocket.machine.post_config.xy_arcs = false;
        let original = build_nc_program(post.as_ref(), &pocket, None, &passes).unwrap().text;
        println!("Pocket GRBL {} -> {} bytes, G1 {} -> {}, arcs {}", original.len(), compact.len(),
            original.matches("G1 ").count(), compact.matches("G1 ").count(),
            compact.matches("G02 ").count()+compact.matches("G03 ").count());
        assert!(compact.contains("G02 ") || compact.contains("G03 "));
        assert!(compact.len() < original.len());
        let mut finish = job.operations[0].clone();
        finish.strategy = "Outline V-Carve".into();
        finish.params = serde_json::json!({"surface_projection":{"enabled":true,"finish":{}}});
        job.operations.push(finish);
        assert!(!nc_coordinates(&job, None).unwrap().1.post_config.xy_arcs);
    }

    #[test]
    fn omp_work_zero_translates_xyz_and_feed_once_in_metric_and_inch_nc() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("offset.omp");
        let mut job = Job {
            stock: StockDef::FixedBox { width: 80., depth: 60., height: 30. },
            work_origin: WorkOriginPreset::BottomFrontLeft,
            program_uses_work_origin: true,
            ..Job::default()
        };
        job.machine.post_processor = "LinuxCNC".into();
        job.machine.post_config.work_offset = "G55".into();
        job.tools[0] = Tool::flat_end(1, "Flat", 2., 12.);
        job.operations.push(serde_json::from_value(serde_json::json!({
            "name":"Test G55","tool_id":1,"strategy":"2D Profile",
            "params":{},"spindle_speed":9000.,"enabled":true
        })).unwrap());
        let mut path = Toolpath::new(1, OperationType::Contour, "G55");
        path.points.push(ToolpathPoint::rapid(nalgebra::Point3::new(-14.6, -17.3, 5.)));
        path.points.push(ToolpathPoint {
            position: nalgebra::Point3::new(-14.6, -17.3, -4.6),
            orientation: nalgebra::Vector3::z_axis(),
            feed_rate: 254.,
            move_type: MoveType::LeadIn,
        });
        let paths = vec![vec![path]];
        let post = get_post("LinuxCNC");
        for (units, mode, expected) in [
            (Units::Metric, "G21", [25.4, 12.7, 25.4, 254.]),
            (Units::Imperial, "G20", [1., 0.5, 1., 10.]),
        ] {
            job.machine.post_config.units = units;
            bundle::save_bundle(&file, &job, None).unwrap();
            let reopened = bundle::load_bundle(&file).unwrap().job;
            let (origin, _) = nc_coordinates(&reopened, None).unwrap();
            assert_eq!(origin.as_slice(), &[-40., -30., -30.]);
            let nc = build_nc_program(post.as_ref(), &reopened, None, &paths).unwrap().text;
            assert!(nc.contains("G55") && nc.contains(mode), "{nc}");
            let cut = nc.lines().find(|line| line.starts_with("G1 ")).unwrap();
            for (letter, value) in ['X', 'Y', 'Z', 'F'].into_iter().zip(expected) {
                let actual = cut.split_whitespace()
                    .find_map(|s| s.strip_prefix(letter)?.parse::<f64>().ok()).unwrap();
                assert!((actual - value).abs() < 1e-8, "{cut}");
            }
        }
        assert_eq!(paths[0][0].points[1].position.z, -4.6);
    }

    #[test]
    fn nc_origin_shifts_paths_and_pivot_only_when_selected_for_programming() {
        let mut reader = std::io::Cursor::new(include_bytes!(
            "../../../openmill-core/tests/fixtures/box_mm.stl"
        ));
        let mut model = import_stl_reader(&mut reader).unwrap();
        let mut job = Job {
            work_origin: WorkOriginPreset::TopCenter,
            stock: StockDef::FixedBox {
                width: 40.0,
                depth: 30.0,
                height: 20.0,
            },
            ..Job::default()
        };
        model.stock = job.stock.to_shape();
        let (original, _) = nc_coordinates(&job, Some(&model)).unwrap();
        assert_eq!(original, nalgebra::Vector3::zeros());

        job.program_uses_work_origin = true;
        let (origin, adjusted) = nc_coordinates(&job, Some(&model)).unwrap();
        assert_eq!(origin.z, f64::from(model.stock_aabb().maxs.z));
        assert_eq!(adjusted.pivot_offset, job.machine.pivot_offset - origin);
        assert_eq!(
            adjusted.travel_limits.z.0,
            job.machine.travel_limits.z.0 - origin.z
        );
        let mut path = Toolpath::new(1, OperationType::Finishing, "Example");
        path.points
            .push(ToolpathPoint::rapid(nalgebra::Point3::from(origin)));
        assert_eq!(
            nc_paths(&[path], origin)[0].points[0].position,
            nalgebra::Point3::origin()
        );
    }
}
