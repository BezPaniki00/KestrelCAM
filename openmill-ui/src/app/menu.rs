//! File actions, workspace navigation, and the language switch.

use eframe::egui::{self, Rounding, Stroke, Vec2};
use openmill_post::POST_PROCESSOR_NAMES;

use super::logo::draw_bird_logo;
use super::theme::{
    tr, Lang, UiMode, ACCENT_ORANGE, BG_ELEVATED, BG_PANEL, BORDER_SUBTLE, INK_DARK, TEXT_MUTED,
    TEXT_PRIMARY,
};
use super::{AppTab, OpenMillApp, ViewMode};

impl OpenMillApp {
    pub(super) fn show_top_header(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        egui::TopBottomPanel::top("studio_header")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 7.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if draw_bird_logo(ui, 30.0).on_hover_text("KestrelCAM (based on OpenMill)").clicked() {
                        self.switch_workflow_tab(AppTab::Setup);
                    }
                    ui.label(egui::RichText::new("KestrelCAM").strong().size(18.0));
                    ui.separator();
                    ui.menu_button(tr(lang, "Plik", "File"), |ui| {
                        if ui.button(tr(lang, "Nowy projekt", "New Job")).clicked() {
                            if self.confirm_replace_job() {
                                self.replace_document(Self::blank_job(), None, None);
                                self.load_tools_from_dir();
                                self.history.reset(&self.job);
                                self.autosave.mark_saved(&self.job);
                                self.log.push(
                                    tr(lang, "Utworzono nowy projekt.", "Created a new job.")
                                        .into(),
                                );
                            }
                            ui.close_menu();
                        }
                        ui.menu_button(tr(lang, "Nowy z szablonu", "New from Template"), |ui| {
                            for tpl in openmill_core::builtin_templates() {
                                let name = tr(lang, tpl.name_pl, tpl.name_en);
                                let desc = tr(lang, tpl.description_pl, tpl.description_en);
                                if ui.button(name).on_hover_text(desc).clicked() {
                                    if self.confirm_replace_job() {
                                        match openmill_core::create_job_from_template(tpl.id) {
                                            Ok(mut job) => {
                                                if job.tools.is_empty() {
                                                    job.tools = self.job.tools.clone();
                                                }
                                                self.replace_document(job, None, None);
                                                self.history.reset(&self.job);
                                                self.autosave.mark_saved(&self.job);
                                                self.design.fit = true;
                                                let tab = if tpl.id == "rotary_cylinder" {
                                                    AppTab::Setup
                                                } else {
                                                    AppTab::Design
                                                };
                                                self.switch_workflow_tab(tab);
                                                self.log.push(format!(
                                                    "{} {name}",
                                                    tr(
                                                        lang,
                                                        "Utworzono z szablonu:",
                                                        "Created from template:"
                                                    )
                                                ));
                                            }
                                            Err(e) => {
                                                self.log.push(format!("Template error: {e}"));
                                            }
                                        }
                                    }
                                    ui.close_menu();
                                }
                            }
                        });
                        if ui
                            .button(tr(lang, "Otwórz projekt (.json)...", "Open Job (.json)..."))
                            .clicked()
                        {
                            self.action_open_job();
                            ui.close_menu();
                        }
                        if ui
                            .button(tr(lang, "Zapisz projekt (.json)...", "Save Job (.json)..."))
                            .clicked()
                        {
                            self.action_save_job();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .button(tr(
                                lang,
                                "Otwórz paczkę (.omp)...  (Ctrl+O)",
                                "Open Project (.omp)...  (Ctrl+O)",
                            ))
                            .clicked()
                        {
                            self.action_open_bundle();
                            ui.close_menu();
                        }
                        if ui
                            .button(tr(
                                lang,
                                "Zapisz paczkę (.omp)...  (Ctrl+S)",
                                "Save Project (.omp)...  (Ctrl+S)",
                            ))
                            .clicked()
                        {
                            self.action_save_bundle();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .button(tr(
                                lang,
                                "Importuj model 3D (STL/3MF/STEP)...",
                                "Import Model (STL/3MF/STEP)...",
                            ))
                            .clicked()
                        {
                            self.action_import_model();
                            ui.close_menu();
                        }
                    });

                    ui.menu_button(tr(lang, "Eksport", "Export"), |ui| {
                        ui.menu_button(tr(lang, "Rysunek 2D w mm", "2D drawing in mm"), |ui| {
                            use openmill_core::geometry2d::export::DrawingFormat;
                            for (selected, pl, en) in [
                                (false,"Widoczne obiekty","Visible objects"),
                                (true,"Zaznaczenie","Selection"),
                            ] {
                                ui.weak(tr(lang,pl,en));
                                ui.horizontal(|ui|{
                                    for (format,label,hint) in [
                                        (DrawingFormat::Svg,"SVG…",tr(lang,"Zachowuje krzywe i dopasowuje stronę do rysunku.","Keep curves and fit the page to the drawing.")),
                                        (DrawingFormat::Dxf,"DXF…",tr(lang,"Polilinie w układzie rysunku z tolerancją dokumentu.","World-coordinate polylines at drawing tolerance.")),
                                        (DrawingFormat::Png,"PNG…",tr(lang,"Rysunek 300 dpi w skali szarości.","Grayscale drawing at 300 dpi.")),
                                        (DrawingFormat::PrintHtml,tr(lang,"Do druku…","Print file…"),tr(lang,"HTML z rysunkiem wektorowym. Drukuj w skali 100% bez dopasowania strony.","Vector HTML. Print at actual size, with page scaling disabled.")),
                                    ] {
                                        if ui.add_enabled(!selected || !self.design.selected.is_empty(),egui::Button::new(label)).on_hover_text(hint).clicked(){
                                            self.action_export_drawing(format,selected);
                                            ui.close_menu();
                                        }
                                    }
                                });
                            }
                        });
                        ui.separator();
                        let def_post = self.job.machine.post_processor.clone();
                        if ui
                            .button(format!(
                                "{} ({def_post})",
                                tr(lang, "Eksport G-code", "Export G-code")
                            ))
                            .clicked()
                        {
                            self.action_export_default_gcode();
                            ui.close_menu();
                        }
                        ui.separator();
                        for &name in POST_PROCESSOR_NAMES {
                            if ui.button(format!("{name} G-code...")).clicked() {
                                self.action_export_gcode(name);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui
                            .button(tr(
                                lang,
                                "Karta ustawcza (HTML)...",
                                "Setup Sheet (HTML)...",
                            ))
                            .clicked()
                        {
                            self.action_export_setup_sheet();
                            ui.close_menu();
                        }
                        if ui
                            .button(tr(
                                lang,
                                "Obrobiony Stock (STL)...",
                                "Carved Stock (STL)...",
                            ))
                            .clicked()
                        {
                            self.action_export_carved_stock_stl();
                            ui.close_menu();
                        }
                    });

                    if ui
                        .add_enabled(
                            self.history.can_undo(),
                            egui::Button::new(tr(lang, "Cofnij", "Undo")),
                        )
                        .on_hover_text("Ctrl+Z")
                        .clicked()
                    {
                        self.step_history(false);
                    }
                    if ui
                        .add_enabled(
                            self.history.can_redo(),
                            egui::Button::new(tr(lang, "Ponów", "Redo")),
                        )
                        .on_hover_text("Ctrl+Y / Ctrl+Shift+Z")
                        .clicked()
                    {
                        self.step_history(true);
                    }
                    ui.menu_button(tr(lang, "⌨ Skróty", "⌨ Shortcuts"), |ui| {
                        ui.set_min_width(300.0);
                        ui.strong(tr(lang, "Globalne", "Global"));
                        ui.monospace(tr(lang, "Ctrl+Z / Ctrl+Y   Cofnij / Ponów", "Ctrl+Z / Ctrl+Y   Undo / Redo"));
                        ui.monospace(tr(lang, "Ctrl+S / Ctrl+O   Zapisz / Otwórz .omp", "Ctrl+S / Ctrl+O   Save / Open .omp"));
                        ui.monospace(tr(lang, "Ctrl+Shift+S / O  Zapisz / Otwórz .json", "Ctrl+Shift+S / O  Save / Open .json"));
                        ui.separator();
                        ui.strong(tr(lang, "Tryb 2D (Projekt)", "2D Mode (Design)"));
                        ui.monospace(tr(lang, "Ctrl+A / +Shift   Zaznacz / Odznacz", "Ctrl+A / +Shift   Select / Deselect"));
                        ui.monospace(tr(lang, "Ctrl+C / X / V    Kopiuj / Wytnij / Wklej", "Ctrl+C / X / V    Copy / Cut / Paste"));
                        ui.monospace(tr(lang, "Ctrl+D / Del      Duplikuj / Usuń", "Ctrl+D / Del      Duplicate / Delete"));
                        ui.monospace(tr(lang, "Ctrl+G / +Shift   Grupuj / Rozgrupuj", "Ctrl+G / +Shift   Group / Ungroup"));
                        ui.monospace(tr(lang, "M / S / R / Esc   Przesuń / Skaluj / Obróć", "M / S / R / Esc   Move / Scale / Rotate"));
                        ui.monospace(tr(lang, "F / Home          Dopasuj widok 2D", "F / Home          Fit 2D view"));
                        ui.separator();
                        ui.strong(tr(lang, "Tryb 3D (Widok / CAM)", "3D Mode (Viewport / CAM)"));
                        ui.monospace(tr(lang, "Ctrl+C / X / V    Schowek (mocow./op./model)", "Ctrl+C / X / V    Clipboard (fixt./op./model)"));
                        ui.monospace(tr(lang, "Ctrl+D / Del      Duplikuj / Usuń obiekt", "Ctrl+D / Del      Duplicate / Delete"));
                        ui.monospace(tr(lang, "Ctrl+0            Reset transformacji 3D", "Ctrl+0            Reset 3D transform"));
                        ui.monospace(tr(lang, "M / S / R / Esc   Gizmo 3D", "M / S / R / Esc   3D Gizmo"));
                        ui.monospace(tr(lang, "F / Home          Dopasuj kamerę 3D", "F / Home          Fit 3D camera"));
                        ui.monospace(tr(lang, "1 / 7 / 3 / 5     Iso / Góra / Przód / Prawa", "1 / 7 / 3 / 5     Iso / Top / Front / Right"));
                        ui.monospace(tr(lang, "Space             Start / Pauza symulacji", "Space             Play / Pause simulation"));
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let next = match lang {
                            Lang::Pl => Lang::En,
                            Lang::En => Lang::Pl,
                        };
                        if ui
                            .button(tr(next, "PL", "EN"))
                            .on_hover_text(tr(next, "Polski", "English"))
                            .clicked()
                        {
                            self.lang = next;
                        }
                        egui::ComboBox::from_id_salt("interface_mode")
                            .width(124.)
                            .selected_text(self.ui_mode.label(lang))
                            .show_ui(ui, |ui| {
                                for mode in UiMode::ALL {
                                    ui.selectable_value(&mut self.ui_mode, mode, mode.label(lang))
                                        .on_hover_text(mode.description(lang));
                                }
                            })
                            .response
                            .on_hover_text(tr(lang, "Tryb interfejsu", "Interface mode"));
                        for (tab, label) in [
                            (AppTab::Machine, tr(lang, "Maszyny", "Machines")),
                            (AppTab::Tools, tr(lang, "Narzędzia", "Tools")),
                        ] {
                            if ui.add(tab_button(label, self.active_tab == tab)).clicked() {
                                self.switch_workflow_tab(tab);
                            }
                        }
                    });
                });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    for (tab, label) in [
                        (AppTab::Setup, tr(lang, "Ustawienia", "Setup")),
                        (AppTab::Design, tr(lang, "Projekt 2D", "2D Design")),
                        (AppTab::Sculpt, tr(lang, "Relief 3D", "3D Relief")),
                        (
                            AppTab::Manufacturing,
                            tr(lang, "Obróbka CAM", "Manufacturing"),
                        ),
                        (
                            AppTab::Simulate,
                            tr(lang, "Symulacja i NC", "Simulation & NC"),
                        ),
                    ] {
                        if ui.add(tab_button(label, self.active_tab == tab)).clicked() {
                            self.switch_workflow_tab(tab);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&self.job.name).color(TEXT_MUTED))
                                .truncate(),
                        )
                        .on_hover_text(&self.job.name);
                    });
                });
            });
    }

    pub(super) fn switch_workflow_tab(&mut self, tab: AppTab) {
        if tab != AppTab::Setup {
            self.placing_fixture = false;
        }
        self.active_tab = tab;
        match tab {
            AppTab::Sculpt => {
                if self.active_heightfield.is_some() {
                    self.sculpt_mode = true;
                }
                self.view_mode = ViewMode::Plan;
                self.sim_playing = false;
            }
            AppTab::Simulate => {
                self.sculpt_mode = false;
                if self.view_mode != ViewMode::Simulation {
                    self.enter_simulation_view();
                }
            }
            AppTab::Setup | AppTab::Manufacturing => {
                self.sculpt_mode = false;
                self.view_mode = ViewMode::Plan;
                self.sim_playing = false;
            }
            _ => {
                self.sculpt_mode = false;
                self.sim_playing = false;
            }
        }
    }
}

fn tab_button(label: &str, active: bool) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).strong().color(if active {
        INK_DARK
    } else {
        TEXT_PRIMARY
    }))
    .fill(if active { ACCENT_ORANGE } else { BG_ELEVATED })
    .stroke(Stroke::new(
        1.0_f32,
        if active { ACCENT_ORANGE } else { BORDER_SUBTLE },
    ))
    .rounding(Rounding::same(6.0))
    .min_size(Vec2::new(0.0, 28.0))
}
