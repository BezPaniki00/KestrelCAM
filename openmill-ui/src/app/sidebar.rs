//! Clean, card-based studio workspaces:
//! - `show_setup_workspace`: Stock & Material (left) + 3D Model Import & Orientation (right)
//! - `show_sculpt_workspace`: 3D Relief & Brush Studio (left)
//! - `show_cam_workspace`: Operations Tree & Features (left) + Contextual Op Inspector (right)
//! - `show_strategy_picker_modal`: Categorized "+ Add Operation" picker

use eframe::egui::{self, Color32, Rounding, Stroke};
use openmill_core::*;
use openmill_post::POST_PROCESSOR_NAMES;

use crate::viewport::StockRenderMode;

use super::theme::{
    card_frame, gold_button, primary_button, setting_label_with_tier, should_show_setting,
    strategy_tier, tier_badge, tier_bg, tier_color, tr, ACCENT_AMBER, ACCENT_DANGER,
    ACCENT_ORANGE, ACCENT_ORANGE_HOVER, ACCENT_YELLOW, BG_CARD, BG_ELEVATED, BG_PANEL,
    BORDER_SUBTLE, INK_DARK, TEXT_MUTED, TEXT_PRIMARY, UiMode,
};
use super::tooltips::{strategy_tip, tip_for};
use super::{
    default_params_for, show_strategy_params, AppTab, FeatureAssignTarget,
    OpenMillApp, StockUnits, STRATEGIES,
};

fn strategy_label(op: &Operation, lang: super::theme::Lang) -> &str {
    if op.strategy == "Projected V-Carve" {
        if op.params["project_on_model"] == false {
            "Raster V-Carve · 2D"
        } else {
            tr(lang, "Raster V-Carve · projekcja 3D", "Raster V-Carve · 3D projection")
        }
    } else {
        &op.strategy
    }
}

const STRATEGY_CATEGORIES: &[(&str, &str, &[&str])] = &[
    (
        "2D i kontury",
        "2D & Contours",
        &["2D Profile", "2D Pocket", "Chamfer 2D", "Fluting"],
    ),
    (
        "Grawerowanie i V-Carve",
        "V-Carve & Engraving",
        &[
            "Outline V-Carve",
            "V-Carve Inlay",
            "Profile Inlay",
            "Projected V-Carve",
            "Photo V-Carve",
            "Sketch Carve",
            "Quick Engrave",
            "Diamond Drag",
            "Texture",
            "Prism Carving",
        ],
    ),
    (
        "3D i reliefy",
        "3D & Relief",
        &[
            "Relief Roughing",
            "Relief Finishing",
            "Adaptive Clearing",
            "Contour Parallel",
            "Moulding",
        ],
    ),
    (
        "4 / 5 osi i otwory",
        "4 / 5-Axis & Holes",
        &[
            "3+2 Indexed",
            "4+1 Indexed",
            "Simultaneous 4-Axis",
            "Surface Normal 5-Axis",
            "Swarf 5-Axis",
            "Geodesic Parallel",
            "5-Axis Pencil Tracing",
            "Simultaneous 5-Axis Roughing",
            "Pocket Clearing",
            "5-Axis Drilling",
            "Tapping",
            "Thread Milling",
        ],
    ),
    ("Laser", "Laser", &["Laser Cut / Engrave"]),
];

fn panel_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .inner_margin(egui::Margin::same(10.0))
}

impl OpenMillApp {
    // ═════════════════════════════════════════════════════════════════════════
    // ① SETUP WORKSPACE
    // ═════════════════════════════════════════════════════════════════════════

    pub(super) fn show_setup_workspace(&mut self, ctx: &egui::Context) {
        let lang = self.lang;

        // Left: Stock, Material & Active Controller
        egui::SidePanel::left("setup_stock_panel")
            .resizable(true)
            .default_width(305.0)
            .frame(panel_frame())
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Materiał i półfabrykat",
                            "Stock & material",
                        ))
                        .heading()
                        .strong()
                        .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    self.ui_stock_and_material_card(ui);
                    ui.add_space(8.0);
                    self.ui_setups_card(ui);
                    ui.add_space(8.0);
                    self.ui_quick_machine_card(ui);
                    ui.add_space(8.0);
                    self.section_settings(ui);
                });
            });

        // Right: 3D Model Import, Orientation & Position
        egui::SidePanel::right("setup_model_panel")
            .resizable(true)
            .default_width(290.0)
            .frame(panel_frame())
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.ui_fixtures_card(ui);
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Model 3D i Orientacja",
                            "3D Model & Orientation",
                        ))
                        .heading()
                        .strong()
                        .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    self.ui_model_transform_card(ui);
                    ui.add_space(10.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 32.0],
                            gold_button(tr(lang, "Przejdź do obróbki CAM", "Open CAM")),
                        )
                        .clicked()
                    {
                        self.switch_workflow_tab(AppTab::Manufacturing);
                    }
                });
            });
    }

    // ═════════════════════════════════════════════════════════════════════════
    // ③ SCULPT 3D WORKSPACE
    // ═════════════════════════════════════════════════════════════════════════

    pub(super) fn show_sculpt_workspace(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        egui::SidePanel::left("sculpt_studio_panel")
            .resizable(true)
            .default_width(295.0)
            .frame(panel_frame())
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "3. Studio Rzeźbienia 3D",
                            "3. 3D Relief Sculpt Studio",
                        ))
                        .heading()
                        .strong()
                        .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);

                    card_frame().show(ui, |ui| {
                        ui.strong(tr(lang, "Powierzchnia robocza", "Sculpt Surface"));
                        ui.add_space(4.0);
                        if self.active_heightfield.is_none() {
                            ui.weak(tr(
                                lang,
                                "Zainicjuj relief z wczytanego modelu 3D albo wypiecz wektory w kroku 2. 2D.",
                                "Initialize a relief from your 3D model, or bake vectors in step 2. 2D.",
                            ));
                            ui.add_space(4.0);
                            if ui
                                .add_enabled(
                                    self.model.is_some(),
                                    primary_button(tr(
                                        lang,
                                        "Utwórz powierzchnię z modelu 3D",
                                        "Initialize Sculpt Surface from Model",
                                    )),
                                )
                                .clicked()
                            {
                                if let Some(model) = &self.model {
                                    match openmill_core::Heightfield::from_model_top(model, 1.0) {
                                        Ok(hf) => {
                                            self.active_heightfield = Some(hf);
                                            self.sculpt_mode = true;
                                        }
                                        Err(e) => {
                                            self.log.push(format!(
                                                "{}: {e}",
                                                tr(
                                                    lang,
                                                    "Nie można zainicjować rzeźbienia",
                                                    "Sculpt init failed",
                                                )
                                            ));
                                        }
                                    }
                                }
                            }
                            if ui
                                .add_enabled(
                                    !self.job.relief.components.is_empty(),
                                    egui::Button::new(tr(
                                        lang,
                                        "Wypiecz komponenty reliefu",
                                        "Bake 2D Relief Components",
                                    )),
                                )
                                .clicked()
                            {
                                if let Err(error) = self.bake_relief_model() {
                                    self.log.push(format!(
                                        "{}: {error:#}",
                                        tr(
                                            lang,
                                            "Nie można wypiec reliefu",
                                            "Cannot bake relief",
                                        )
                                    ));
                                }
                            }
                        } else {
                            ui.toggle_value(
                                &mut self.sculpt_mode,
                                tr(
                                    lang,
                                    "Pędzel aktywny (maluj LPM w 3D)",
                                    "Brush Active (drag LMB in 3D)",
                                ),
                            );
                            ui.weak(tr(
                                lang,
                                "Prawy/środkowy przycisk nadal przesuwa kamerę.",
                                "Right/middle drag pans the camera.",
                            ));
                        }
                    });

                    if self.active_heightfield.is_some() {
                        ui.add_space(8.0);
                        card_frame().show(ui, |ui| {
                            ui.strong(tr(lang, "Wybierz pędzel", "Brush Tool"));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for (kind, pl, en) in [
                                    (SculptBrushKind::Raise, "Wypukl", "Raise"),
                                    (SculptBrushKind::Lower, "Wgłęb", "Lower"),
                                    (SculptBrushKind::Smooth, "Wygładź", "Smooth"),
                                    (SculptBrushKind::Flatten, "Spłaszcz", "Flatten"),
                                    (SculptBrushKind::Smudge, "Rozmaż", "Smudge"),
                                ] {
                                    let sel = self.sculpt_kind == kind;
                                    let btn = egui::Button::new(
                                        egui::RichText::new(tr(lang, pl, en))
                                            .color(if sel { INK_DARK } else { TEXT_PRIMARY }),
                                    )
                                    .fill(if sel { ACCENT_ORANGE } else { BG_ELEVATED });
                                    if ui.add(btn).clicked() {
                                        self.sculpt_kind = kind;
                                        self.sculpt_mode = true;
                                        self.sculpt_last_xy = None;
                                    }
                                }
                            });
                            ui.add_space(6.0);
                            ui.add(
                                egui::Slider::new(&mut self.sculpt_radius_mm, 1.0..=50.0)
                                    .text(tr(lang, "Promień (mm)", "Radius (mm)")),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.sculpt_strength, 0.05..=2.0)
                                    .text(tr(lang, "Siła pędzla", "Strength")),
                            );
                            ui.checkbox(
                                &mut self.sculpt_preserve_zero,
                                tr(
                                    lang,
                                    "Zachowaj płaszczyznę Z=0",
                                    "Preserve zero plane",
                                ),
                            )
                            .on_hover_text(tr(
                                lang,
                                "Blokuje punkty tła na najniższym poziomie Z podczas rzeźbienia (Aspire Preserve Transparency).",
                                "Locks background cells at minimum Z while sculpting (Aspire Preserve Transparency).",
                            ));
                            ui.add_space(4.0);
                            if ui
                                .button(tr(
                                    lang,
                                    "Wygładź całość (filtr Gaussa)",
                                    "Global Gaussian Smooth",
                                ))
                                .clicked()
                            {
                                if let Some(mut hf) = self.active_heightfield.clone() {
                                    let before = hf.clone();
                                    let result = openmill_core::smooth_heightfield(&mut hf, 1, 1.5)
                                        .and_then(|_| {
                                            let delta = openmill_core::diff_heightfields(&before, &hf)?;
                                            self.relief_history.record(delta);
                                            self.apply_relief_model(hf, true)
                                        });
                                    if let Err(error) = result {
                                        self.log.push(format!(
                                            "{}: {error:#}",
                                            tr(
                                                lang,
                                                "Nie można wygładzić reliefu",
                                                "Cannot smooth relief",
                                            )
                                        ));
                                    }
                                }
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        self.relief_history.can_undo(),
                                        egui::Button::new(format!(
                                            "{} ({})",
                                            tr(lang, "Cofnij", "Undo"),
                                            self.relief_history.undo_len()
                                        )),
                                    )
                                    .clicked()
                                {
                                    if let Err(err) = self.action_relief_undo() {
                                        self.log.push(format!(
                                            "{}: {err:#}",
                                            tr(
                                                lang,
                                                "Nie można cofnąć reliefu",
                                                "Relief undo failed",
                                            )
                                        ));
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        self.relief_history.can_redo(),
                                        egui::Button::new(format!(
                                            "{} ({})",
                                            tr(lang, "Ponów", "Redo"),
                                            self.relief_history.redo_len()
                                        )),
                                    )
                                    .clicked()
                                {
                                    if let Err(err) = self.action_relief_redo() {
                                        self.log.push(format!(
                                            "{}: {err:#}",
                                            tr(
                                                lang,
                                                "Nie można ponowić reliefu",
                                                "Relief redo failed",
                                            )
                                        ));
                                    }
                                }
                            });
                        });

                        ui.add_space(8.0);
                        card_frame().show(ui, |ui| {
                            ui.strong(tr(lang, "Narzędzia reliefu (Aspire)", "Relief Tools (Aspire)"));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(tr(lang, "Dodaj Zero Plane", "Add Zero Plane")).clicked() {
                                    if let Err(e) = self.job.relief.add_zero_plane(0.0) {
                                        self.log.push(format!("ZeroPlane: {e:#}"));
                                    } else {
                                        self.log.push(tr(lang, "Dodano płaszczyznę zero (Z=0 mm).", "Added Zero Plane (Z=0 mm).").into());
                                    }
                                }
                                if ui.button(tr(lang, "Odwróć Z (Negatyw)", "Invert Z (Mold)")).clicked() {
                                    if let Some(mut hf) = self.active_heightfield.clone() {
                                        let before = hf.clone();
                                        let res = openmill_core::invert_heightfield(&mut hf).and_then(|_| {
                                            let delta = openmill_core::diff_heightfields(&before, &hf)?;
                                            self.relief_history.record(delta);
                                            self.apply_relief_model(hf, true)
                                        });
                                        if let Err(e) = res {
                                            self.log.push(format!("Invert: {e:#}"));
                                        }
                                    }
                                }
                                if ui.button(tr(lang, "Obrys → Wektor 2D", "Boundary → 2D Vector")).clicked() {
                                    if let Some(hf) = self.active_heightfield.clone() {
                                        let (z_min, _) = hf.z_range();
                                        match openmill_core::extract_relief_boundary_vectors(&hf, z_min + 0.05, 0.15) {
                                            Ok(paths) if !paths.is_empty() => {
                                                let layer_id = self.job.vectors.layers.first().map(|l| l.id.clone()).unwrap_or_else(|| "default".into());
                                                self.job.vectors.entities.push(openmill_core::geometry2d::VectorEntity {
                                                    id: openmill_core::job::new_entity_id(),
                                                    name: "Relief Boundary".into(),
                                                    layer_id,
                                                    paths,
                                                    transform: openmill_core::geometry2d::Affine2::default(),
                                                    revision: 1,
                                                    fill_rule: Default::default(),
                                                    source_image_id: None,
                                                    source_trace: None,
                                                    source_text: None,
                                                });
                                                self.log.push(tr(lang, "Utworzono wektor obrysu reliefu w Projekcie 2D.", "Created relief boundary vector in 2D Design.").into());
                                            }
                                            Ok(_) => self.log.push(tr(lang, "Nie znaleziono obrysu powyżej płaszczyzny bazowej.", "No boundary contour above base plane.").into()),
                                            Err(e) => self.log.push(format!("Boundary extract: {e:#}")),
                                        }
                                    }
                                }
                            });
                            ui.separator();
                            ui.label(egui::RichText::new(tr(lang, "Pozycja w materiale", "Position in Material")).size(12.0).color(TEXT_MUTED));
                            ui.horizontal_wrapped(|ui| {
                                ui.add(egui::DragValue::new(&mut self.relief_gap_above_mm).range(0.0..=200.0).speed(0.2).prefix(tr(lang, "Luka: ", "Gap: ")).suffix(" mm"));
                                ui.add(egui::DragValue::new(&mut self.relief_target_thickness_mm).range(0.1..=500.0).speed(0.5).prefix("H: ").suffix(" mm"));
                                if ui.small_button(tr(lang, "Ustaw", "Apply")).clicked() {
                                    let stock_h = match self.job.stock {
                                        StockDef::FixedBox { height, .. } => height,
                                        StockDef::Cylinder { height, .. } => height,
                                        _ => self.relief_gap_above_mm + self.relief_target_thickness_mm,
                                    };
                                    if let Some(mut hf) = self.active_heightfield.clone() {
                                        let before = hf.clone();
                                        let res = openmill_core::position_relief_in_stock(
                                            &mut hf,
                                            stock_h,
                                            self.relief_gap_above_mm,
                                            Some(self.relief_target_thickness_mm),
                                        )
                                        .and_then(|_| {
                                            let delta = openmill_core::diff_heightfields(&before, &hf)?;
                                            self.relief_history.record(delta);
                                            self.apply_relief_model(hf, true)
                                        });
                                        if let Err(e) = res {
                                            self.log.push(format!("Position in stock: {e:#}"));
                                        }
                                    }
                                }
                            });
                            ui.separator();
                            ui.label(egui::RichText::new(tr(lang, "Podłoże krzywoliniowe (Draping)", "Curved Substrate Draping")).size(12.0).color(TEXT_MUTED));
                            ui.horizontal_wrapped(|ui| {
                                let label = match self.curved_kind_idx {
                                    1 => tr(lang, "Łuk Y", "Arch Y"),
                                    2 => tr(lang, "Kopuła", "Dome"),
                                    _ => tr(lang, "Łuk X", "Arch X"),
                                };
                                egui::ComboBox::from_id_salt("curved_substrate_kind")
                                    .width(92.0)
                                    .selected_text(label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut self.curved_kind_idx, 0, tr(lang, "Łuk X", "Arch X"));
                                        ui.selectable_value(&mut self.curved_kind_idx, 1, tr(lang, "Łuk Y", "Arch Y"));
                                        ui.selectable_value(&mut self.curved_kind_idx, 2, tr(lang, "Kopuła", "Dome"));
                                    });
                                ui.add(egui::DragValue::new(&mut self.curved_radius_mm).range(10.0..=5000.0).speed(5.0).prefix("R ").suffix(" mm"));
                                if ui.small_button(tr(lang, "Nałóż", "Drape")).clicked() {
                                    let kind = match self.curved_kind_idx {
                                        1 => CurvedSubstrateKind::ArchY { radius_mm: self.curved_radius_mm },
                                        2 => CurvedSubstrateKind::Dome { radius_mm: self.curved_radius_mm },
                                        _ => CurvedSubstrateKind::ArchX { radius_mm: self.curved_radius_mm },
                                    };
                                    if let Some(hf) = self.active_heightfield.as_ref() {
                                        match openmill_core::drape_heightfield_onto_curved_surface(hf, kind) {
                                            Ok(draped) => {
                                                let before = hf.clone();
                                                if let Ok(delta) = openmill_core::diff_heightfields(&before, &draped) {
                                                    self.relief_history.record(delta);
                                                }
                                                if let Err(e) = self.apply_relief_model(draped, true) {
                                                    self.log.push(format!("Drape: {e:#}"));
                                                }
                                            }
                                            Err(e) => self.log.push(format!("Drape: {e:#}")),
                                        }
                                    }
                                }
                            });
                        });
                    }

                    if !self.job.relief.components.is_empty() {
                        ui.add_space(8.0);
                        card_frame().show(ui, |ui| {
                            ui.strong(tr(lang, "Komponenty reliefu", "Relief Components"));
                            ui.add_space(4.0);
                            for (ci, comp) in self.job.relief.components.iter_mut().enumerate() {
                                ui.push_id(ci, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.checkbox(&mut comp.enabled, &comp.name);
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        let cm_label = match comp.combine {
                                            CombineMode::Add => tr(lang, "Dodaj", "Add"),
                                            CombineMode::Subtract => tr(lang, "Odejmij", "Subtract"),
                                            CombineMode::MergeHigh => tr(lang, "Łącz (wyższe)", "Merge High"),
                                            CombineMode::MergeLow => tr(lang, "Łącz (niższe)", "Merge Low"),
                                            CombineMode::Multiply => tr(lang, "Mnóż", "Multiply"),
                                        };
                                        egui::ComboBox::from_id_salt("combine_mode")
                                            .width(105.0)
                                            .selected_text(cm_label)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut comp.combine, CombineMode::Add, tr(lang, "Dodaj", "Add"));
                                                ui.selectable_value(&mut comp.combine, CombineMode::Subtract, tr(lang, "Odejmij", "Subtract"));
                                                ui.selectable_value(&mut comp.combine, CombineMode::MergeHigh, tr(lang, "Łącz (wyższe)", "Merge High"));
                                                ui.selectable_value(&mut comp.combine, CombineMode::MergeLow, tr(lang, "Łącz (niższe)", "Merge Low"));
                                                ui.selectable_value(&mut comp.combine, CombineMode::Multiply, tr(lang, "Mnóż", "Multiply"));
                                            });
                                        ui.add(
                                            egui::DragValue::new(&mut comp.z_scale)
                                                .range(-10.0..=10.0)
                                                .speed(0.05)
                                                .prefix("Z×"),
                                        );
                                    });
                                    ui.collapsing(tr(lang, "Pochylenie i zanikanie (Tilt/Fade)", "Tilt & Fade"), |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add(egui::DragValue::new(&mut comp.tilt_fade.tilt_x_deg).range(-45.0..=45.0).speed(0.5).prefix("TX ").suffix("°"));
                                            ui.add(egui::DragValue::new(&mut comp.tilt_fade.tilt_y_deg).range(-45.0..=45.0).speed(0.5).prefix("TY ").suffix("°"));
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add(egui::Slider::new(&mut comp.tilt_fade.fade_strength, 0.0..=1.0).text(tr(lang, "Zanik", "Fade")));
                                            ui.add(egui::DragValue::new(&mut comp.tilt_fade.fade_angle_deg).range(-180.0..=180.0).speed(5.0).suffix("°"));
                                        });
                                    });
                                    ui.separator();
                                });
                            }
                            if ui.button(tr(lang, "Wypiecz komponenty do 3D", "Bake Components to 3D")).clicked() {
                                if let Err(error) = self.bake_relief_model() {
                                    self.log.push(format!("Bake: {error:#}"));
                                }
                            }
                        });
                    }

                    if self.active_heightfield.is_some() {
                        ui.add_space(10.0);
                        if ui
                            .add_sized(
                                [ui.available_width(), 32.0],
                                gold_button(tr(
                                    lang,
                                    "Dalej: Generuj ścieżki CAM →",
                                    "Next: CAM Toolpaths →",
                                )),
                            )
                            .clicked()
                        {
                            self.switch_workflow_tab(AppTab::Manufacturing);
                        }
                    }
                });
            });
    }

    // ═════════════════════════════════════════════════════════════════════════
    // ④ CAM WORKSPACE (Left: Tree & Features | Right: Inspector)
    // ═════════════════════════════════════════════════════════════════════════

    pub(super) fn show_cam_workspace(&mut self, ctx: &egui::Context) {
        let lang = self.lang;

        // Left: Operations Browser + Features + Global Generate
        egui::SidePanel::left("cam_operations_browser")
            .resizable(true)
            .default_width(295.0)
            .frame(panel_frame())
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(tr(lang, "Operacje CAM", "CAM operations"))
                            .heading()
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);

                    self.ui_operations_tree_card(ui);
                    ui.add_space(8.0);
                    self.section_features(ui);
                    ui.add_space(8.0);
                    self.section_settings(ui);
                });
            });

        // Right: Selected Operation Inspector
        if let Some(idx) = self.selected_op {
            if idx < self.job.operations.len() {
                egui::SidePanel::right("cam_op_inspector")
                    .resizable(true)
                    .default_width(325.0)
                    .frame(panel_frame())
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            self.ui_operation_inspector(ui, idx);
                        });
                    });
            }
        }
        self.sync_projection_face();
    }

    // ── Shared Card: Stock & Material ────────────────────────────────────────

    fn ui_stock_and_material_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let mut stock_changed = false;
        let units = self.stock_units;
        let to_mm = units.to_mm();
        let drag_speed = if units == StockUnits::Mm { 0.5 } else { 0.025 };

        card_frame().show(ui, |ui| {
            // Material preset
            let mats = openmill_core::MaterialLibrary::default();
            let current_mat_name = self
                .job
                .material_id
                .as_deref()
                .and_then(|id| mats.materials.iter().find(|m| m.id == id))
                .map(|m| m.name.as_str())
                .unwrap_or("Custom");
            ui.horizontal(|ui| {
                setting_label_with_tier(
                    ui,
                    UiMode::Standard,
                    lang,
                    tr(lang, "Materiał:", "Material:"),
                    tip_for("stock_material", lang),
                );
                egui::ComboBox::from_id_salt("stock_material_sel")
                    .selected_text(current_mat_name)
                    .show_ui(ui, |ui| {
                        for m in &mats.materials {
                            let selected = self.job.material_id.as_deref() == Some(m.id.as_str());
                            if ui.selectable_label(selected, &m.name).clicked() {
                                self.job.material_id = Some(m.id.clone());
                            }
                        }
                    })
                    .response
                    .on_hover_text(tip_for("stock_material", lang));
            });

            // Quick visual Material Color Swatches (updates live 3D procedural stock texture)
            ui.horizontal_wrapped(|ui| {
                let swatches = [
                    ("hardwood", Color32::from_rgb(156, 102, 52), tr(lang, "Dąb", "Oak")),
                    ("softwood", Color32::from_rgb(212, 168, 100), tr(lang, "Sosna", "Pine")),
                    ("al-6061", Color32::from_rgb(178, 184, 194), "Alu"),
                    ("steel-1018", Color32::from_rgb(98, 105, 116), tr(lang, "Stal", "Steel")),
                    ("brass-360", Color32::from_rgb(208, 158, 56), tr(lang, "Mosiądz", "Brass")),
                    ("hdpe", Color32::from_rgb(220, 222, 226), "HDPE"),
                    ("wax", Color32::from_rgb(225, 168, 48), tr(lang, "Wosk", "Wax")),
                ];
                for (id, swatch, label) in swatches {
                    let active = self.job.material_id.as_deref() == Some(id);
                    let btn = egui::Button::new(
                        egui::RichText::new(format!("■ {label}"))
                            .size(11.0)
                            .color(if active { ACCENT_YELLOW } else { TEXT_PRIMARY }),
                    )
                    .fill(if active { BG_CARD } else { BG_ELEVATED })
                    .stroke(Stroke::new(
                        if active { 1.4_f32 } else { 1.0_f32 },
                        if active { ACCENT_ORANGE } else { swatch },
                    ));
                    if ui.add(btn).clicked() {
                        self.job.material_id = Some(id.to_string());
                    }
                }
            });

            // Display Units
            ui.horizontal(|ui| {
                ui.label(tr(lang, "Jednostki:", "Units:"));
                ui.selectable_value(&mut self.stock_units, StockUnits::Mm, "mm");
                ui.selectable_value(&mut self.stock_units, StockUnits::Inch, "inch");
            });

            let part_dims_mm: Option<[f64; 3]> = self.model.as_ref().map(|m| {
                let s = m.aabb.maxs - m.aabb.mins;
                [s.x as f64, s.y as f64, s.z as f64]
            });

            ui.add_space(4.0);
            ui.label(tr(lang, "Kształt półfabrykatu:", "Stock Shape:"));

            let current_type = match self.job.stock {
                StockDef::FixedBox { .. } => 0,
                StockDef::BoundingBox { .. } => 1,
                StockDef::Cylinder { .. } => 2,
                StockDef::ImportedModel => 3,
                StockDef::MeshFile { .. } => 4,
            };

            let shapes = [
                (0, tr(lang, "Kostka W×D×H", "Fixed Box"), tip_for("stock_fixed_box", lang)),
                (1, tr(lang, "Margines 3D", "Model + Margin"), tip_for("stock_bounding_box", lang)),
                (2, tr(lang, "Walec Ø×H", "Cylinder"), tip_for("stock_cylinder", lang)),
                (3, tr(lang, "Bryła 3D", "Solid Model"), tip_for("stock_imported_model", lang)),
            ];

            ui.horizontal_wrapped(|ui| {
                for (id, label, tip) in shapes {
                    let active = current_type == id;
                    let btn = egui::Button::new(
                        egui::RichText::new(label)
                            .size(12.0)
                            .color(if active { INK_DARK } else { TEXT_PRIMARY }),
                    )
                    .fill(if active { ACCENT_ORANGE } else { BG_ELEVATED })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active { ACCENT_ORANGE_HOVER } else { BORDER_SUBTLE },
                    ));
                    if ui.add(btn).on_hover_text(tip).clicked() && !active {
                        match id {
                            0 => {
                                let (w, d, h) = part_dims_mm
                                    .map(|s| {
                                        (
                                            (s[0] + 10.0).max(20.0),
                                            (s[1] + 10.0).max(20.0),
                                            (s[2] + 5.0).max(10.0),
                                        )
                                    })
                                    .unwrap_or((150.0, 100.0, 20.0));
                                self.job.stock = StockDef::FixedBox {
                                    width: w,
                                    depth: d,
                                    height: h,
                                };
                                stock_changed = true;
                            }
                            1 => {
                                self.job.stock = StockDef::BoundingBox {
                                    margin: [5.0, 5.0, 5.0],
                                };
                                stock_changed = true;
                            }
                            2 => {
                                self.job.stock = StockDef::Cylinder {
                                    diameter: 80.0,
                                    height: 25.0,
                                };
                                stock_changed = true;
                            }
                            _ => {
                                match self
                                    .model
                                    .as_ref()
                                    .ok_or_else(|| anyhow::anyhow!(tr(lang, "Najpierw zaimportuj zamknięty model 3D.", "Import a closed model first")))
                                    .and_then(|model| {
                                        openmill_core::stock_grid::ValidatedSolid::from_mesh(
                                            &model.mesh,
                                        )
                                        .map(|_| ())
                                    }) {
                                    Ok(()) => {
                                        self.job.stock = StockDef::ImportedModel;
                                        stock_changed = true;
                                    }
                                    Err(error) => {
                                        self.log.push(format!(
                                            "{}: {error:#}",
                                            tr(lang, "Nie można użyć modelu jako półfabrykatu", "Cannot use model stock")
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            });
            if should_show_setting(self.ui_mode, UiMode::Advanced, current_type == 4) {
                let active = current_type == 4;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    tier_badge(ui, UiMode::Advanced, lang);
                    let btn = egui::Button::new(
                        egui::RichText::new(tr(lang, "Siatka z pliku", "Mesh File"))
                            .size(12.0)
                            .color(if active { INK_DARK } else { TEXT_PRIMARY }),
                    )
                    .fill(if active { ACCENT_ORANGE } else { BG_ELEVATED })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active { ACCENT_ORANGE_HOVER } else { BORDER_SUBTLE },
                    ));
                    if ui
                        .add(btn)
                        .on_hover_text(tip_for("stock_mesh_file", lang))
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter(tr(lang, "Siatka półfabrykatu (STL/3MF)", "Stock Mesh (STL/3MF)"), &["stl", "3mf"])
                            .set_title(tr(lang, "Wybierz siatkę półfabrykatu", "Select Stock Mesh"))
                            .pick_file()
                        {
                            match crate::import_task::load_stock_mesh_blob(&path) {
                                Ok((blob, mesh)) => {
                                    let b = mesh.local_aabb();
                                    let s = b.maxs - b.mins;
                                    self.job.stock = StockDef::MeshFile {
                                        path: path.to_string_lossy().into_owned(),
                                    };
                                    self.job.stock_source_id = None;
                                    self.model_sources.remember_stock(&mut self.job, &blob, mesh.clone());
                                    self.stock_blob = Some(blob);
                                    self.stock_mesh = Some(mesh.clone());
                                    self.stock_mesh_error = None;
                                    stock_changed = true;
                                    self.log.push(format!(
                                        "{}: {} ({:.1} × {:.1} × {:.1} mm, {} Δ)",
                                        tr(lang, "Wczytano siatkę półfabrykatu", "Loaded stock mesh"),
                                        path.display(),
                                        s.x,
                                        s.y,
                                        s.z,
                                        mesh.indices().len()
                                    ));
                                }
                                Err(err) => {
                                    let msg = tr(
                                        lang,
                                        "Błąd siatki półfabrykatu (wymagana szczelna, zamknięta bryła STL/3MF)",
                                        "Stock mesh error (requires a closed, watertight STL/3MF solid)",
                                    );
                                    self.stock_mesh_error = Some(format!("{msg}: {err:#}"));
                                    self.log.push(format!("{msg}: {err:#}"));
                                }
                            }
                        }
                    }
                });
            }
            if let Some(err) = &self.stock_mesh_error {
                ui.colored_label(ACCENT_DANGER, err);
            }

            ui.add_space(4.0);
            match &mut self.job.stock {
                StockDef::FixedBox {
                    width,
                    depth,
                    height,
                } => {
                    let mut w_disp = *width / to_mm;
                    let mut d_disp = *depth / to_mm;
                    let mut h_disp = *height / to_mm;
                    ui.horizontal(|ui| {
                        ui.label("W:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut w_disp)
                                    .speed(drag_speed)
                                    .range(0.1..=10000.0)
                                    .suffix(units.suffix()),
                            )
                            .changed()
                        {
                            *width = (w_disp * to_mm).max(0.1);
                            stock_changed = true;
                        }
                        ui.label("D:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut d_disp)
                                    .speed(drag_speed)
                                    .range(0.1..=10000.0)
                                    .suffix(units.suffix()),
                            )
                            .changed()
                        {
                            *depth = (d_disp * to_mm).max(0.1);
                            stock_changed = true;
                        }
                        ui.label("H:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut h_disp)
                                    .speed(drag_speed)
                                    .range(0.1..=10000.0)
                                    .suffix(units.suffix()),
                            )
                            .changed()
                        {
                            *height = (h_disp * to_mm).max(0.1);
                            stock_changed = true;
                        }
                    });
                }
                StockDef::BoundingBox { margin } => {
                    if let Some(part_mm) = part_dims_mm {
                        let mut size_disp = [
                            (part_mm[0] + 2.0 * margin[0]) / to_mm,
                            (part_mm[1] + 2.0 * margin[1]) / to_mm,
                            (part_mm[2] + 2.0 * margin[2]) / to_mm,
                        ];
                        ui.horizontal(|ui| {
                            ui.label("W:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut size_disp[0])
                                        .speed(drag_speed)
                                        .suffix(units.suffix()),
                                )
                                .changed()
                            {
                                margin[0] =
                                    (((size_disp[0] * to_mm) - part_mm[0]) * 0.5).max(0.0);
                                stock_changed = true;
                            }
                            ui.label("D:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut size_disp[1])
                                        .speed(drag_speed)
                                        .suffix(units.suffix()),
                                )
                                .changed()
                            {
                                margin[1] =
                                    (((size_disp[1] * to_mm) - part_mm[1]) * 0.5).max(0.0);
                                stock_changed = true;
                            }
                            ui.label("H:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut size_disp[2])
                                        .speed(drag_speed)
                                        .suffix(units.suffix()),
                                )
                                .changed()
                            {
                                margin[2] =
                                    (((size_disp[2] * to_mm) - part_mm[2]) * 0.5).max(0.0);
                                stock_changed = true;
                            }
                        });
                    } else {
                        let mut m_disp =
                            [margin[0] / to_mm, margin[1] / to_mm, margin[2] / to_mm];
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "Margines:", "Margin:"));
                            for i in 0..3 {
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut m_disp[i])
                                            .speed(drag_speed)
                                            .range(0.0..=5000.0)
                                            .suffix(units.suffix()),
                                    )
                                    .changed()
                                {
                                    margin[i] = (m_disp[i] * to_mm).max(0.0);
                                    stock_changed = true;
                                }
                            }
                        });
                    }
                }
                StockDef::Cylinder { diameter, height } => {
                    let mut diameter_disp = *diameter / to_mm;
                    let mut height_disp = *height / to_mm;
                    ui.horizontal(|ui| {
                        ui.label("Ø:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut diameter_disp)
                                    .speed(drag_speed)
                                    .range(0.1..=10000.0)
                                    .suffix(units.suffix()),
                            )
                            .changed()
                        {
                            *diameter = (diameter_disp * to_mm).max(0.1);
                            stock_changed = true;
                        }
                        ui.label("H:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut height_disp)
                                    .speed(drag_speed)
                                    .range(0.1..=10000.0)
                                    .suffix(units.suffix()),
                            )
                            .changed()
                        {
                            *height = (height_disp * to_mm).max(0.1);
                            stock_changed = true;
                        }
                    });
                }
                StockDef::MeshFile { path } => {
                    ui.horizontal(|ui| {
                        tier_badge(ui, UiMode::Advanced, lang);
                        ui.label(format!("{}: {path}", tr(lang, "Plik", "File")));
                    });
                    if let Some(mesh) = &self.stock_mesh {
                        let b = mesh.local_aabb();
                        let s = b.maxs - b.mins;
                        ui.weak(format!(
                            "{:.1} × {:.1} × {:.1} mm · {} Δ",
                            s.x,
                            s.y,
                            s.z,
                            mesh.indices().len()
                        ));
                    } else {
                        ui.colored_label(
                            ACCENT_AMBER,
                            tr(
                                lang,
                                "Brak załadowanej siatki w pamięci — wybierz plik STL/3MF.",
                                "No stock mesh loaded in memory — select an STL/3MF file.",
                            ),
                        );
                    }
                }
                StockDef::ImportedModel => {}
            }

            // Quick Stock Blank Presets + Auto-Fit
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(tr(lang, "Formatki:", "Presets:")).size(11.5).color(TEXT_MUTED));
                for (w, d, h) in [
                    (100.0, 100.0, 18.0),
                    (200.0, 150.0, 24.0),
                    (300.0, 200.0, 18.0),
                    (600.0, 400.0, 18.0),
                ] {
                    if ui.small_button(format!("{w:.0}×{d:.0}×{h:.0}")).clicked() {
                        self.job.stock = StockDef::FixedBox {
                            width: w,
                            depth: d,
                            height: h,
                        };
                        stock_changed = true;
                    }
                }
                if let Some(part_mm) = part_dims_mm {
                    if ui
                        .small_button(tr(lang, "Dopasuj do 3D", "Fit to 3D"))
                        .clicked()
                    {
                        self.job.stock = StockDef::FixedBox {
                            width: (part_mm[0] + 10.0).ceil().max(10.0),
                            depth: (part_mm[1] + 10.0).ceil().max(10.0),
                            height: (part_mm[2] + 4.0).ceil().max(4.0),
                        };
                        stock_changed = true;
                    }
                }
            });

            // Work origin selection
            ui.separator();
            ui.horizontal(|ui| {
                setting_label_with_tier(
                    ui,
                    UiMode::Standard,
                    lang,
                    &format!("{} {}", tr(lang, "Punkt zerowy", "Work zero"), self.job.machine.post_config.work_offset),
                    tip_for("work_origin", lang),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_model_o = self.job.work_origin == WorkOriginPreset::ModelOrigin;
                    if ui
                        .selectable_label(is_model_o, tr(lang, "Origin 3D", "Model (0,0)"))
                        .on_hover_text(tip_for("work_origin", lang))
                        .clicked()
                    {
                        self.job.work_origin = WorkOriginPreset::ModelOrigin;
                        self.job.program_uses_work_origin = true;
                        stock_changed = true;
                    }
                });
            });

            ui.horizontal(|ui| {
                // Visual 3D-isometric-like stock card with clickable corner/center G54 dots
                let (box_rect, _) =
                    ui.allocate_exact_size(egui::vec2(104.0, 56.0), egui::Sense::hover());
                let p = ui.painter();
                let top_face = box_rect.shrink2(egui::vec2(8.0, 6.0));
                p.rect_filled(top_face, Rounding::same(4.0), BG_ELEVATED);
                p.rect_stroke(top_face, Rounding::same(4.0), Stroke::new(1.2_f32, ACCENT_ORANGE));
                p.text(
                    top_face.center() + egui::vec2(0.0, 12.0),
                    egui::Align2::CENTER_CENTER,
                    "STOCK",
                    egui::FontId::proportional(9.0),
                    TEXT_MUTED,
                );

                let dots = [
                    (
                        WorkOriginPreset::TopFrontLeft,
                        egui::pos2(top_face.left() + 6.0, top_face.bottom() - 6.0),
                        tr(lang, "Góra-Lewy-Przód (standard CNC)", "Top-Front-Left (CNC standard)"),
                    ),
                    (
                        WorkOriginPreset::TopCenter,
                        top_face.center(),
                        tr(lang, "Góra-Środek (częste w grawerce)", "Top-Center"),
                    ),
                    (
                        WorkOriginPreset::BottomFrontLeft,
                        egui::pos2(top_face.left() + 6.0, top_face.top() + 8.0),
                        tr(lang, "Dół-Lewy-Przód (stół Z=0)", "Bottom-Front-Left (Spoilboard Z=0)"),
                    ),
                    (
                        WorkOriginPreset::BottomCenter,
                        egui::pos2(top_face.right() - 8.0, top_face.top() + 8.0),
                        tr(lang, "Dół-Środek (stół Z=0)", "Bottom-Center (Spoilboard Z=0)"),
                    ),
                ];
                for (preset, pos, tip) in dots {
                    let active = self.job.work_origin == preset;
                    let r = egui::Rect::from_center_size(pos, egui::vec2(14.0, 14.0));
                    let resp = ui
                        .interact(r, ui.id().with(("g54_dot", preset as u8)), egui::Sense::click())
                        .on_hover_text(tip);
                    p.circle_filled(
                        pos,
                        if active { 5.5 } else { 4.2 },
                        if active { ACCENT_YELLOW } else { BG_CARD },
                    );
                    p.circle_stroke(
                        pos,
                        if active { 5.5 } else { 4.2 },
                        Stroke::new(1.4_f32, if active { ACCENT_ORANGE } else { TEXT_MUTED }),
                    );
                    if resp.clicked() {
                        self.job.work_origin = preset;
                        self.job.program_uses_work_origin = true;
                        stock_changed = true;
                    }
                }

                ui.vertical(|ui| {
                    for (preset, pl, en) in [
                        (WorkOriginPreset::TopFrontLeft, "Góra-Przód-L", "Top-Front-L"),
                        (WorkOriginPreset::TopCenter, "Góra-Środek", "Top-Center"),
                        (WorkOriginPreset::BottomFrontLeft, "Dół-Przód-L", "Bot-Front-L"),
                        (WorkOriginPreset::BottomCenter, "Dół-Środek", "Bot-Center"),
                    ] {
                        if ui
                            .selectable_label(self.job.work_origin == preset, tr(lang, pl, en))
                            .clicked()
                        {
                            self.job.work_origin = preset;
                        self.job.program_uses_work_origin = true;
                            stock_changed = true;
                        }
                    }
                });
            });

            if !self.job.program_uses_work_origin {
                ui.weak(tr(
                    lang,
                    "Ten projekt używa zera modelu w NC. Wybierz punkt, aby zmienić zero programu.",
                    "This project uses the model origin for NC. Select a point to change the program origin.",
                ));
            }

            // Stock Visual Appearance (Solid / Translucent / Wireframe + Opacity)
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(tr(lang, "Widok bryły:", "Render:"));
                for (mode, pl, en) in [
                    (StockRenderMode::Auto, "Auto", "Auto"),
                    (StockRenderMode::Solid, "Bryła", "Solid"),
                    (StockRenderMode::Translucent, "Przeźr.", "Glass"),
                    (StockRenderMode::Wireframe, "Siatka", "Wire"),
                ] {
                    if ui
                        .selectable_label(self.stock_render_mode == mode, tr(lang, pl, en))
                        .clicked()
                    {
                        self.stock_render_mode = mode;
                    }
                }
            });
            if matches!(
                self.stock_render_mode,
                StockRenderMode::Translucent | StockRenderMode::Auto
            ) {
                ui.add(
                    egui::Slider::new(&mut self.stock_opacity, 0.12..=0.92)
                        .text(tr(lang, "Przezroczystość", "Stock Opacity")),
                );
            }
        });

        if stock_changed {
            if !matches!(self.job.stock, StockDef::MeshFile { .. }) {
                self.stock_mesh_error = None;
                self.stock_blob = None;
                self.stock_mesh = None;
                self.job.stock_source_id = None;
            }
            let shape = self.resolved_stock_shape();
            if let Some(model) = &mut self.model {
                model.stock = shape;
            }
            self.refresh_viewport_stock();
        }
    }

    fn ui_quick_machine_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(tr(lang, "Maszyna & Kontroler", "Machine & Controller"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr(lang, "Edytuj...", "Edit...")).clicked() {
                        self.switch_workflow_tab(AppTab::Machine);
                    }
                });
            });
            ui.horizontal(|ui| {
                setting_label_with_tier(
                    ui,
                    UiMode::Standard,
                    lang,
                    tr(lang, "Kontroler:", "Controller:"),
                    tip_for("machine_controller", lang),
                );
                egui::ComboBox::from_id_salt("setup_controller_combo")
                    .selected_text(&self.job.machine.post_processor)
                    .show_ui(ui, |ui| {
                        for &name in POST_PROCESSOR_NAMES {
                            if ui.selectable_value(
                                &mut self.job.machine.post_processor,
                                name.to_string(),
                                name,
                            ).changed() {
                                self.job.machine.post_config.rigid_tapping_enabled = false;
                            }
                        }
                    })
                    .response
                    .on_hover_text(tip_for("machine_controller", lang));
            });
            if !self.machine_library.machines.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "Preset:", "Preset:"));
                    let presets: Vec<MachineConfig> = self.machine_library.machines.clone();
                    let mut picked_machine: Option<MachineConfig> = None;
                    egui::ComboBox::from_id_salt("setup_machine_preset")
                        .selected_text(&self.job.machine.name)
                        .show_ui(ui, |ui| {
                            for m in presets {
                                if ui
                                    .selectable_label(self.job.machine.name == m.name, &m.name)
                                    .clicked()
                                {
                                    picked_machine = Some(m);
                                }
                            }
                        });
                    if let Some(m) = picked_machine {
                        if self.job.machine.name != m.name {
                            self.job.machine_travel_reference = None;
                        }
                        self.job.machine = m;
                        self.on_active_machine_changed();
                    }
                });
            }
            if should_show_setting(
                self.ui_mode,
                UiMode::Advanced,
                self.job.machine_travel_reference.is_some(),
            ) {
                self.ui_machine_travel_reference(ui);
            }
            if should_show_setting(
                self.ui_mode,
                UiMode::Expert,
                !self.job.machine.geometry.is_empty(),
            ) {
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Expert, lang);
                    ui.collapsing(tr(lang, "Geometria maszyny", "Machine geometry"), |ui| {
                        if super::machine_geometry::edit_geometry(ui, &mut self.job.machine.geometry, self.stock_units, lang) {
                            self.show_machine_bodies = true;
                        }
                        if !self.job.machine.geometry.is_empty() {
                            ui.checkbox(&mut self.show_machine_bodies, tr(lang, "Pokaż bryły maszyny", "Show machine bodies"));
                        }
                    })
                    .header_response
                    .on_hover_text(tip_for("machine_geometry_bodies", lang));
                });
            }
        });
    }

    fn ui_machine_travel_reference(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            tier_badge(ui, UiMode::Advanced, lang);
            ui.collapsing(tr(lang, "Limity przejazdu G53", "G53 travel limits"), |ui| {
                let reference = &mut self.job.machine_travel_reference;
                let mut enabled = reference.is_some();
                if ui.checkbox(&mut enabled, tr(lang, "Sprawdzaj limity liniowe w NC", "Check linear travel in NC")).changed() {
                    *reference = enabled.then(MachineTravelReference::default);
                }
                let Some(reference) = reference else { return };
                ui.small(tr(lang,
                    "Wpisz odczyty G53 w mm dla zera modelu, przy A i C na 0°. Dla każdego narzędzia podaj Z, gdy jego czubek jest na Z=0 modelu.",
                    "Enter the G53 readings in mm at model zero with A and C at 0°. For each tool, enter the Z reading with its tip at model Z=0.",
                ));
                egui::Grid::new("machine_travel_reference_inputs").show(ui, |ui| {
                    for (axis, coordinate) in ["X", "Y"].into_iter().zip(&mut reference.project_zero_machine_xy) {
                        ui.label(axis);
                        ui.add(egui::DragValue::new(coordinate).speed(0.1).suffix(" mm"));
                        ui.end_row();
                    }
                    for tool in &self.job.tools {
                        ui.push_id(tool.id, |ui| {
                            ui.label(format!("Z · T{}", tool.id)).on_hover_text(&tool.name);
                            if let Some(z) = reference.tool_machine_z.get_mut(&tool.id) {
                                let remove = ui.horizontal(|ui| {
                                    ui.add(egui::DragValue::new(z).speed(0.1).suffix(" mm"));
                                    ui.small_button("×").on_hover_text(tr(lang, "Usuń odczyt", "Remove reading")).clicked()
                                }).inner;
                                if remove {
                                    reference.tool_machine_z.remove(&tool.id);
                                }
                            } else if ui.small_button(tr(lang, "Dodaj odczyt", "Add reading")).clicked() {
                                reference.tool_machine_z.insert(tool.id, 0.);
                            }
                        });
                        ui.end_row();
                    }
                });
            })
            .header_response
            .on_hover_text(tip_for("machine_g53_travel", lang));
        });
    }

    fn ui_model_transform_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let units = self.stock_units;
        let to_mm = units.to_mm();
        let drag_speed = if units == StockUnits::Mm { 0.5 } else { 0.025 };

        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr(lang, "Nazwa:", "Job:"));
                ui.text_edit_singleline(&mut self.job.name);
            });
            if ui
                .add_sized(
                    [ui.available_width(), 32.0],
                    primary_button(tr(
                        lang,
                        "Importuj STL, 3MF lub STEP",
                        "Import STL, 3MF or STEP",
                    )),
                )
                .clicked()
            {
                self.action_import_model();
            }

            if let Some(task) = self.model_import.as_ref() {
                use crate::import_task::ImportPhase;
                ui.horizontal(|ui| {
                    ui.spinner();
                    let name = task
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "model".into());
                    let status = if task.is_cancelling() {
                        tr(lang, "Anulowanie", "Cancelling")
                    } else {
                        match task.phase() {
                            ImportPhase::Read => tr(lang, "Odczyt pliku", "Reading file"),
                            ImportPhase::Mesh => tr(lang, "Tworzenie siatki", "Building mesh"),
                            ImportPhase::Validate => tr(lang, "Sprawdzanie modelu", "Checking model"),
                        }
                    };
                    ui.label(format!("{status} · {name} · {} s", task.started_at.elapsed().as_secs()));
                    if !task.is_cancelling() && ui.button(tr(lang, "Anuluj", "Cancel")).clicked() {
                        task.request_cancel();
                    }
                });
            }
            if let Some(task) = self.stock_mask_task.as_ref() {
                ui.add(
                    egui::ProgressBar::new(task.progress()).text(if task.is_cancelling() {
                        tr(lang, "Anulowanie maski", "Cancelling stock mask").into()
                    } else {
                        format!("{} · {:.0}%", tr(lang, "Maska półfabrykatu", "Stock mask"), task.progress() * 100.0)
                    }),
                );
            }

            if let Some(model) = self.model.as_ref() {
                ui.separator();
                let size = model.aabb.maxs - model.aabb.mins;
                ui.label(
                    egui::RichText::new(format!(
                        "{:.1} × {:.1} × {:.1} mm",
                        size.x, size.y, size.z
                    ))
                    .strong()
                    .color(ACCENT_YELLOW),
                );
                if let Some((smin, smax)) = self.viewport.as_ref().and_then(|v| v.stock_bounds) {
                    let fits = model.aabb.mins.x >= smin[0] - 0.05
                        && model.aabb.mins.y >= smin[1] - 0.05
                        && model.aabb.mins.z >= smin[2] - 0.05
                        && model.aabb.maxs.x <= smax[0] + 0.05
                        && model.aabb.maxs.y <= smax[1] + 0.05
                        && model.aabb.maxs.z <= smax[2] + 0.05;
                    if fits {
                        ui.label(
                            egui::RichText::new(tr(
                                lang,
                                "✓ Mieści się w półfabrykacie",
                                "✓ Fits inside stock bounds",
                            ))
                            .size(11.5)
                            .color(ACCENT_AMBER),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(tr(
                                lang,
                                "⚠ Model wystaje poza półfabrykat!",
                                "⚠ Model exceeds stock bounds!",
                            ))
                            .size(11.5)
                            .color(ACCENT_DANGER),
                        );
                    }
                }

                ui.add_space(4.0);
                setting_label_with_tier(
                    ui,
                    UiMode::Standard,
                    lang,
                    tr(lang, "Orientacja (Euler °):", "Orientation (Euler °):"),
                    tip_for("model_transform", lang),
                );
                let mut rot_deg = model.rotation_deg;
                let mut xform_changed = false;
                ui.horizontal(|ui| {
                    ui.label("X:");
                    xform_changed |= ui
                        .add(egui::DragValue::new(&mut rot_deg[0]).speed(1.0).suffix("°"))
                        .changed();
                    ui.label("Y:");
                    xform_changed |= ui
                        .add(egui::DragValue::new(&mut rot_deg[1]).speed(1.0).suffix("°"))
                        .changed();
                    ui.label("Z:");
                    xform_changed |= ui
                        .add(egui::DragValue::new(&mut rot_deg[2]).speed(1.0).suffix("°"))
                        .changed();
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("X +90°").clicked() {
                        rot_deg[0] = (rot_deg[0] + 90.0) % 360.0;
                        xform_changed = true;
                    }
                    if ui.button("Y +90°").clicked() {
                        rot_deg[1] = (rot_deg[1] + 90.0) % 360.0;
                        xform_changed = true;
                    }
                    if ui.button("Z +90°").clicked() {
                        rot_deg[2] = (rot_deg[2] + 90.0) % 360.0;
                        xform_changed = true;
                    }
                    if ui.button("Reset").clicked() {
                        rot_deg = [0.0, 0.0, 0.0];
                        xform_changed = true;
                    }
                });

                ui.separator();
                ui.label(tr(lang, "Pozycja (WCS):", "Position (Origin):"));
                let mut pos_disp = [
                    model.position.x / to_mm,
                    model.position.y / to_mm,
                    model.position.z / to_mm,
                ];
                ui.horizontal(|ui| {
                    ui.label("X:");
                    xform_changed |= ui
                        .add(
                            egui::DragValue::new(&mut pos_disp[0])
                                .speed(drag_speed)
                                .suffix(units.suffix()),
                        )
                        .changed();
                    ui.label("Y:");
                    xform_changed |= ui
                        .add(
                            egui::DragValue::new(&mut pos_disp[1])
                                .speed(drag_speed)
                                .suffix(units.suffix()),
                        )
                        .changed();
                    ui.label("Z:");
                    xform_changed |= ui
                        .add(
                            egui::DragValue::new(&mut pos_disp[2])
                                .speed(drag_speed)
                                .suffix(units.suffix()),
                        )
                        .changed();
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr(lang, "Dół Z=0", "Bottom Z=0")).clicked() {
                        let shift_z = -(model.aabb.mins.z as f64);
                        pos_disp[2] = (model.position.z + shift_z) / to_mm;
                        xform_changed = true;
                    }
                    if ui.button(tr(lang, "Góra Z=0", "Top Z=0")).clicked() {
                        let shift_z = -(model.aabb.maxs.z as f64);
                        pos_disp[2] = (model.position.z + shift_z) / to_mm;
                        xform_changed = true;
                    }
                    if ui.button(tr(lang, "Środek XY", "Centre XY")).clicked() {
                        let s = model.aabb.maxs - model.aabb.mins;
                        let cx =
                            (model.aabb.mins.x as f64 + s.x as f64 * 0.5) - model.position.x;
                        let cy =
                            (model.aabb.mins.y as f64 + s.y as f64 * 0.5) - model.position.y;
                        pos_disp[0] = -cx / to_mm;
                        pos_disp[1] = -cy / to_mm;
                        xform_changed = true;
                    }
                    if ui.button(tr(lang, "Środek XYZ", "Centre XYZ")).clicked() {
                        let s = model.aabb.maxs - model.aabb.mins;
                        let cx =
                            (model.aabb.mins.x as f64 + s.x as f64 * 0.5) - model.position.x;
                        let cy =
                            (model.aabb.mins.y as f64 + s.y as f64 * 0.5) - model.position.y;
                        let cz =
                            (model.aabb.mins.z as f64 + s.z as f64 * 0.5) - model.position.z;
                        pos_disp = [-cx / to_mm, -cy / to_mm, -cz / to_mm];
                        xform_changed = true;
                    }
                    if ui.button(tr(lang, "Wyśrodkuj w Stocku", "Center in Stock")).clicked() {
                        let s = model.aabb.maxs - model.aabb.mins;
                        let cx = (model.aabb.mins.x as f64 + s.x as f64 * 0.5) - model.position.x;
                        let cy = (model.aabb.mins.y as f64 + s.y as f64 * 0.5) - model.position.y;
                        let shift_z = -(model.aabb.mins.z as f64);
                        pos_disp = [
                            -cx / to_mm,
                            -cy / to_mm,
                            (model.position.z + shift_z) / to_mm,
                        ];
                        xform_changed = true;
                    }
                    if ui.button("Reset").clicked() {
                        pos_disp = [0.0, 0.0, 0.0];
                        xform_changed = true;
                    }
                });

                let mut scale = model.scale;
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "Skala (%):", "Scale (%):"));
                    ui.checkbox(
                        &mut self.manip3d.uniform_scale,
                        tr(lang, "Równomiernie", "Uniform"),
                    );
                });
                let mut pct = [scale[0] * 100.0, scale[1] * 100.0, scale[2] * 100.0];
                let old_pct = pct;
                let mut scale_axis_changed = None;
                ui.horizontal(|ui| {
                    ui.label("X:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut pct[0])
                                .range(0.1..=100000.0)
                                .speed(1.0)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        scale_axis_changed = Some(0);
                    }
                    ui.label("Y:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut pct[1])
                                .range(0.1..=100000.0)
                                .speed(1.0)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        scale_axis_changed = Some(1);
                    }
                    ui.label("Z:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut pct[2])
                                .range(0.1..=100000.0)
                                .speed(1.0)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        scale_axis_changed = Some(2);
                    }
                });
                if let Some(axis) = scale_axis_changed {
                    if self.manip3d.uniform_scale && old_pct[axis] > 1e-6 {
                        let factor = pct[axis] / old_pct[axis];
                        scale = old_pct.map(|p| (p * factor / 100.0).clamp(0.001, 1000.0));
                    } else {
                        scale = pct.map(|p| (p / 100.0).clamp(0.001, 1000.0));
                    }
                    xform_changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    for factor in [0.5, 1.0, 2.0] {
                        if ui.button(format!("{}%", (factor * 100.0) as i32)).clicked() {
                            scale = [factor, factor, factor];
                            xform_changed = true;
                        }
                    }
                    if ui.button(tr(lang, "Reset 100%", "Reset 100%")).clicked() {
                        scale = [1.0, 1.0, 1.0];
                        xform_changed = true;
                    }
                });

                if xform_changed {
                    let new_pos = [
                        pos_disp[0] * to_mm,
                        pos_disp[1] * to_mm,
                        pos_disp[2] * to_mm,
                    ];
                    self.apply_model_transform(new_pos, rot_deg, scale);
                }
                ui.separator();
                if let Some(m) = self.model.as_ref() {
                    let diag = openmill_core::diagnose_mesh(&m.mesh);
                    if diag.is_watertight {
                        ui.small(format!(
                            "{} ({:.1} mm³)",
                            tr(lang, "Siatka: szczelna", "Mesh: watertight"),
                            diag.signed_volume_mm3
                        ));
                    } else {
                        ui.colored_label(
                            ACCENT_AMBER,
                            format!(
                                "{} {} / {} {}",
                                tr(lang, "Otwarte krawędzie:", "Boundary edges:"),
                                diag.boundary_edges,
                                diag.inverted_winding_edges,
                                tr(lang, "odwrócone", "inverted")
                            ),
                        );
                    }
                    ui.horizontal(|ui| {
                        tier_badge(ui, UiMode::Standard, lang);
                        if ui
                            .add_enabled(!self.job.repair_imported_mesh, egui::Button::new(tr(lang, "Napraw siatkę 3D", "Repair 3D Mesh")))
                            .on_hover_text(tip_for("model_mesh_repair", lang))
                            .clicked()
                        {
                            if let Err(err) = self.action_repair_model_mesh() {
                                self.log.push(format!(
                                    "{}: {err:#}",
                                    tr(lang, "Naprawa siatki nie powiodła się", "Mesh repair failed")
                                ));
                            }
                        }
                    });
                }
            } else {
                ui.add_space(4.0);
                ui.weak(tr(
                    lang,
                    "Zaimportuj bryłę STL, 3MF lub STEP, aby ustawić orientację na stole.",
                    "Import STL, 3MF or STEP to orient and position on stock.",
                ));
            }
        });
    }

    // ── Shared CAM Operations Tree Card ──────────────────────────────────────

    fn ui_operations_tree_card(&mut self, ui: &mut egui::Ui) {
        use crate::setup_sheet::{fmt_minutes, OperationTiming};
        let lang = self.lang;
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(tr(lang, "Lista operacji", "Operations"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(primary_button(tr(lang, "+ Dodaj", "+ Add")))
                        .clicked()
                    {
                        self.show_add_op_modal = true;
                    }
                });
            });
            if let Some(job_total) = self.job_timing.total() {
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {} ({:.0} mm)",
                        tr(lang, "Szacowany czas", "Estimated time"),
                        fmt_minutes(job_total.total_minutes()),
                        job_total.cut_distance_mm
                    ))
                    .size(12.0)
                    .color(ACCENT_YELLOW),
                );
                super::panels::show_pass_counts(ui, lang, &job_total);
            }
            self.show_verified_contact(ui);
            ui.separator();

            let mut selection_changed = false;
            let mut move_up: Option<usize> = None;
            let mut move_down: Option<usize> = None;
            let mut dup_idx: Option<usize> = None;
            let mut remove_idx: Option<usize> = None;
            let n_ops = self.job.operations.len();

            if n_ops == 0 {
                ui.weak(tr(
                    lang,
                    "Brak operacji — kliknij '+ Dodaj', aby wybrać strategię.",
                    "No operations yet — click '+ Add' to pick a strategy.",
                ));
                if self.model.is_some()
                    && ui
                        .button(tr(
                            lang,
                            "Auto 3-Axis (Zgrubna + Wykańczająca)",
                            "Auto 3-Axis (Rough + Finish)",
                        ))
                        .clicked()
                {
                    self.add_operation_with_strategy("Adaptive Clearing");
                    if let Some(op) = self.job.operations.last_mut() {
                        op.name = tr(lang, "Zgrubna Adaptive", "Adaptive Rough").into();
                        op.stock_to_leave = 0.4;
                    }
                    self.add_operation_with_strategy("Contour Parallel");
                    if let Some(op) = self.job.operations.last_mut() {
                        op.name = tr(lang, "Wykańczająca Contour", "Contour Finish").into();
                        if let Some(ball) = self
                            .job
                            .tools
                            .iter()
                            .find(|t| matches!(t.shape, ToolShape::BallEnd { .. }))
                        {
                            op.tool_id = ball.id;
                        }
                    }
                    self.selected_op = Some(0);
                    selection_changed = true;
                }
            }

            for i in 0..self.job.operations.len() {
                let cur_n = self.job.operations.len();
                let selected = self.selected_op == Some(i);
                let timing = self.job_timing.operation(i);
                let has_tp = i < self.toolpaths.len() && !self.toolpaths[i].is_empty();

                let op = &mut self.job.operations[i];
                let op_tier = strategy_tier(&op.strategy);
                let tool_badge = format!("T{}", op.tool_id);
                let row_fill = if selected {
                    Color32::from_rgb(48, 36, 28)
                } else {
                    BG_CARD
                };
                egui::Frame::none()
                    .fill(row_fill)
                    .stroke(Stroke::new(
                        if selected { 1.4_f32 } else { 1.0_f32 },
                        if selected {
                            ACCENT_ORANGE
                        } else if op_tier > self.ui_mode {
                            tier_color(op_tier)
                        } else {
                            BORDER_SUBTLE
                        },
                    ))
                    .rounding(Rounding::same(7.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut op.enabled, "");
                            tier_badge(ui, op_tier, lang);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.menu_button(tr(lang, "Opcje", "Options"), |ui| {
                                    if ui.button(tr(lang, "Utwórz kopię", "Duplicate")).clicked() {
                                        dup_idx = Some(i);
                                        ui.close_menu();
                                    }
                                    if ui.add_enabled(i > 0, egui::Button::new(tr(lang, "Przesuń w górę", "Move up"))).clicked() {
                                        move_up = Some(i);
                                        ui.close_menu();
                                    }
                                    if ui.add_enabled(i + 1 < cur_n, egui::Button::new(tr(lang, "Przesuń w dół", "Move down"))).clicked() {
                                        move_down = Some(i);
                                        ui.close_menu();
                                    }
                                    if ui.button(tr(lang, "Usuń operację", "Delete operation")).clicked() {
                                        remove_idx = Some(i);
                                        ui.close_menu();
                                    }
                                });
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    let title = format!("{} · {}", op.name, tool_badge);
                                    let label = egui::Label::new(egui::RichText::new(&title).strong()
                                        .color(if op.enabled { TEXT_PRIMARY } else { TEXT_MUTED }))
                                        .truncate().sense(egui::Sense::click());
                                    if ui.add(label).on_hover_text(title).clicked() {
                                        self.selected_op = if selected { None } else { Some(i) };
                                        selection_changed = true;
                                    }
                                });
                            });
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(strategy_label(op, lang))
                                .on_hover_text(strategy_tip(&op.strategy).tip(lang));
                            if op_tier > self.ui_mode {
                                ui.label(
                                    egui::RichText::new(format!("[{}]", op_tier.label(lang)))
                                        .size(11.0)
                                        .color(tier_color(op_tier)),
                                )
                                .on_hover_text(tr(
                                    lang,
                                    "Operacja pochodzi z wyższej kategorii widoczności i została zachowana z wczytanego projektu.",
                                    "This operation belongs to a higher visibility tier and is preserved from the loaded project.",
                                ));
                            }
                            if op.enabled && has_tp {
                                match timing {
                                    OperationTiming::Ready(metrics) => {
                                        ui.label(egui::RichText::new(fmt_minutes(metrics.total_minutes()))
                                            .size(11.5).color(ACCENT_YELLOW));
                                    }
                                    OperationTiming::Unavailable(error) => {
                                        ui.weak(tr(lang, "Czas NC niedostępny", "NC time unavailable"))
                                            .on_hover_text(error);
                                    }
                                    _ => { ui.weak("✓"); }
                                }
                            }
                        });
                        if let (true, OperationTiming::Ready(metrics)) = (op.enabled, timing) {
                            super::panels::show_pass_counts(ui, lang, metrics);
                        }
                    });
            }

            if let Some(i) = dup_idx {
                let mut cloned = self.job.operations[i].clone();
                cloned.id = openmill_core::job::new_entity_id();
                cloned.name = format!("{} (copy)", cloned.name);
                self.job.operations.insert(i + 1, cloned);
                self.toolpaths.insert((i + 1).min(self.toolpaths.len()), Vec::new());
                self.selected_op = Some(i + 1);
                selection_changed = true;
            }
            if let Some(i) = remove_idx {
                self.job.operations.remove(i);
                if i < self.toolpaths.len() {
                    self.toolpaths.remove(i);
                }
                self.selected_op = None;
                selection_changed = true;
            }
            let apply_swap = |a: usize, b: usize, this: &mut Self| {
                this.job.operations.swap(a, b);
                if a < this.toolpaths.len() && b < this.toolpaths.len() {
                    this.toolpaths.swap(a, b);
                }
                this.selected_op = match this.selected_op {
                    Some(x) if x == a => Some(b),
                    Some(x) if x == b => Some(a),
                    other => other,
                };
                this.sim_op_idx = None;
                this.sim_progress = 0.0;
                this.sim_prev_progress = 0.0;
            };
            if let Some(i) = move_up {
                apply_swap(i, i - 1, self);
                selection_changed = true;
            }
            if let Some(i) = move_down {
                apply_swap(i, i + 1, self);
                selection_changed = true;
            }
            if selection_changed {
                self.reset_playback();
                self.update_sim_gcode();
                self.update_sim_viewport();
            }

            ui.add_space(6.0);
            if let Some(task) = self.generation.as_ref() {
                let frac = if task.total == 0 {
                    0.0
                } else {
                    task.completed as f32 / task.total as f32
                };
                ui.add(
                    egui::ProgressBar::new(frac.clamp(0.0, 1.0))
                        .text(format!("{}/{}", task.completed, task.total)),
                );
                if ui.add_enabled(!task.is_cancelling(), egui::Button::new(if task.is_cancelling() {
                    tr(lang, "Anulowanie", "Cancelling")
                } else {
                    tr(lang, "Anuluj", "Cancel")
                })).clicked() {
                    task.request_cancel();
                }
            } else {
                if ui
                    .add_sized(
                        [ui.available_width(), 32.0],
                        primary_button(tr(
                            lang,
                            "Generuj wszystkie ścieżki",
                            "Generate all toolpaths",
                        )),
                    )
                    .clicked()
                {
                    self.action_generate_all();
                }
                if self.toolpaths.iter().any(|v| !v.is_empty()) {
                    ui.add_space(4.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 28.0],
                            gold_button(tr(
                                lang,
                                "Pokaż wynik obróbki",
                                "Preview machined stock",
                            )),
                        )
                        .clicked()
                    {
                        self.switch_workflow_tab(AppTab::Simulate);
                        self.sim_show_path = false;
                        self.sim_progress = 1.0;
                    }
                    ui.horizontal(|ui| {
                        tier_badge(ui, UiMode::Standard, lang);
                        if ui
                            .add_sized(
                                [ui.available_width(), 24.0],
                                egui::Button::new(tr(
                                    lang,
                                    "Optymalizuj przejazdy (Z + NN)",
                                    "Optimize rapids (Z + NN)",
                                )),
                            )
                            .on_hover_text(tip_for("cam_optimize_rapids", lang))
                            .clicked()
                        {
                            self.action_optimize_selected_toolpaths();
                        }
                    });
                    if self.ui_mode >= UiMode::Advanced {
                        ui.horizontal(|ui| {
                            tier_badge(ui, UiMode::Advanced, lang);
                            ui.collapsing(tr(lang, "Kafelkowanie (Tiling)", "Tiling (Large Stock)"), |ui| {
                                ui.horizontal(|ui| {
                                    ui.selectable_value(&mut self.tile_axis, openmill_core::TileAxis::AlongX, "X");
                                    ui.selectable_value(&mut self.tile_axis, openmill_core::TileAxis::AlongY, "Y");
                                    ui.add(
                                        egui::DragValue::new(&mut self.tile_size_mm)
                                            .speed(5.0)
                                            .range(10.0..=5000.0)
                                            .suffix(" mm"),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut self.tile_overlap_mm)
                                            .speed(0.5)
                                            .range(0.0..=50.0)
                                            .prefix("+"),
                                    );
                                });
                                if ui.button(tr(lang, "Podziel na kafle", "Tile selected toolpath")).clicked() {
                                    if let Err(err) = self.action_tile_selected_toolpath() {
                                        self.log.push(format!(
                                            "{}: {err:#}",
                                            tr(lang, "Kafelkowanie nie powiodło się", "Tiling failed")
                                        ));
                                    }
                                }
                            })
                            .header_response
                            .on_hover_text(tip_for("cam_tiling", lang));
                        });
                        ui.horizontal(|ui| {
                            tier_badge(ui, UiMode::Advanced, lang);
                            ui.collapsing(tr(lang, "Mapowanie 3D / Walec (E14)", "3D Surface & Rotary Wrap (E14)"), |ui| {
                                if self.ui_mode >= UiMode::Expert {
                                    ui.horizontal(|ui| {
                                        tier_badge(ui, UiMode::Expert, lang);
                                        if ui
                                            .add_enabled(self.model.is_some(), egui::Button::new(tr(lang, "Rzut po normalnej 5-osiowej", "Project along surface normal")))
                                            .on_hover_text(tip_for("cam_e14_normal", lang))
                                            .clicked()
                                        {
                                            if let Err(err) = self.action_project_normal_selected() {
                                                self.log.push(format!(
                                                    "{}: {err:#}",
                                                    tr(
                                                        lang,
                                                        "Rzutowanie po normalnej nie powiodło się",
                                                        "Normal projection failed",
                                                    )
                                                ));
                                            }
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    tier_badge(ui, UiMode::Advanced, lang);
                                    ui.selectable_value(&mut self.wrap_axis, openmill_core::WrapAxis::AroundX, tr(lang, "Wokół X", "Around X"));
                                    ui.selectable_value(&mut self.wrap_axis, openmill_core::WrapAxis::AroundY, tr(lang, "Wokół Y", "Around Y"));
                                    ui.add(
                                        egui::DragValue::new(&mut self.wrap_radius_mm)
                                            .speed(0.5)
                                            .range(1.0..=500.0)
                                            .prefix("R:")
                                            .suffix(" mm"),
                                    );
                                });
                                if ui
                                    .button(tr(lang, "Owiń na walec", "Wrap onto cylinder"))
                                    .on_hover_text(tip_for("cam_e14_wrap", lang))
                                    .clicked()
                                {
                                    if let openmill_core::StockDef::Cylinder { diameter, .. } = self.job.stock {
                                        if (self.wrap_radius_mm - 30.0).abs() < 1e-6 {
                                            self.wrap_radius_mm = diameter * 0.5;
                                        }
                                    }
                                    if let Err(err) = self.action_wrap_cylinder_selected(self.wrap_radius_mm, self.wrap_axis) {
                                        self.log.push(format!(
                                            "{}: {err:#}",
                                            tr(
                                                lang,
                                                "Owinięcie na walec nie powiodło się",
                                                "Cylinder wrap failed",
                                            )
                                        ));
                                    }
                                }
                                if self.ui_mode >= UiMode::Expert {
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        tier_badge(ui, UiMode::Expert, lang);
                                        ui.checkbox(
                                            &mut self.uv_align_normal,
                                            tr(lang, "Wyrównaj oś do normalnej UV", "Align axis to UV normal"),
                                        )
                                        .on_hover_text(tip_for("cam_e14_uv_map", lang));
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(tr(lang, "Maks. rozciągnięcie:", "Max stretch:"));
                                        ui.add(
                                            egui::DragValue::new(&mut self.uv_max_stretch)
                                                .speed(0.1)
                                                .range(1.1..=20.0)
                                                .suffix("x"),
                                        );
                                    });
                                    if ui
                                        .add_enabled(
                                            self.model.is_some(),
                                            egui::Button::new(tr(
                                                lang,
                                                "Mapuj UV na model 3D",
                                                "UV-map onto 3D model",
                                            )),
                                        )
                                        .on_hover_text(tip_for("cam_e14_uv_map", lang))
                                        .clicked()
                                    {
                                        if let Err(err) = self.action_map_uv_selected() {
                                            self.log.push(format!(
                                                "{}: {err:#}",
                                                tr(
                                                    lang,
                                                    "Mapowanie UV nie powiodło się",
                                                    "UV mapping failed",
                                                )
                                            ));
                                        }
                                    }
                                }
                            });
                        });
                    }
                }
            }
            if let Some(problem) = &self.generation_problem {
                ui.colored_label(ACCENT_DANGER, problem);
            }
            self.show_partial_outlines(ui);
        });
    }

    pub(super) fn show_partial_outlines(&self, ui: &mut egui::Ui) {
        for (index, (op, paths)) in self.job.operations.iter().zip(&self.toolpaths).enumerate() {
            if op.enabled {
                if let Some(check) = paths.iter().find_map(|path| path.projection_residual) {
                    let text = format!("#{}  {}", index + 1, super::projection_residual_label(self.lang, check));
                    if matches!(check, openmill_core::surface::residual_finish::ProjectionResidual::Covered { .. }) {
                        ui.small(text);
                    } else {
                        ui.colored_label(ACCENT_AMBER, text);
                    }
                    ui.small(tr(self.lang, "Kolejność operacji z listy, przed zaokrągleniem NC. Kontrola dotyczy tylko resztek.",
                        "In operation list order, before NC rounding. Residuals only."));
                }
                if let Some(area) = paths.iter().find_map(|path| path.partial_outline) {
                    ui.colored_label(ACCENT_AMBER,
                        format!("#{}  {}", index + 1, super::partial_outline_label(self.lang, area)))
                        .on_hover_text(&op.name);
                }
            }
        }
    }

    // ── Contextual Right Inspector for Selected Operation ────────────────────

    fn ui_operation_inspector(&mut self, ui: &mut egui::Ui, idx: usize) {
        let lang = self.lang;
        let mut generate_requested = false;
        let mut remove_requested = false;

        ui.label(
            egui::RichText::new(tr(lang, "Inspektor operacji", "Operation Inspector"))
                .heading()
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.add_space(6.0);

        let mut preset_applied_log: Option<String> = None;
        card_frame().show(ui, |ui| {
            let op = &mut self.job.operations[idx];
            let op_tier = strategy_tier(&op.strategy);
            if op_tier > self.ui_mode {
                egui::Frame::none()
                    .fill(tier_bg(op_tier))
                    .stroke(Stroke::new(1.0_f32, tier_color(op_tier)))
                    .rounding(Rounding::same(5.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            tier_badge(ui, op_tier, lang);
                            ui.label(
                                egui::RichText::new(tr(
                                    lang,
                                    "Operacja z wyższego trybu — zachowana do edycji bez utraty danych.",
                                    "Higher-tier operation preserved for editing without data loss.",
                                ))
                                .size(11.5)
                                .color(tier_color(op_tier)),
                            );
                        });
                    });
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                setting_label_with_tier(
                    ui,
                    UiMode::Standard,
                    lang,
                    tr(lang, "Nazwa:", "Name:"),
                    tip_for("op_name", lang),
                );
                ui.text_edit_singleline(&mut op.name);
            });
            ui.horizontal(|ui| {
                setting_label_with_tier(
                    ui,
                    op_tier,
                    lang,
                    tr(lang, "Strategia:", "Strategy:"),
                    tip_for("op_strategy", lang),
                );
                egui::ComboBox::from_id_salt("op_strategy")
                    .selected_text(strategy_label(op, lang))
                    .show_ui(ui, |ui| {
                        for &s in STRATEGIES.iter().filter(|&&s| strategy_tier(s) <= self.ui_mode) {
                            let s_tier = strategy_tier(s);
                            let label = if s == "Projected V-Carve" { "Raster V-Carve · 2D / 3D" } else { s };
                            let resp = ui.horizontal(|ui| {
                                tier_badge(ui, s_tier, lang);
                                ui.selectable_label(op.strategy == s, label)
                            }).inner.on_hover_text(strategy_tip(s).tip(lang));
                            if resp.clicked() && op.strategy != s {
                                op.strategy = s.to_string();
                                op.params = default_params_for(s);
                                if s == "Projected V-Carve" {
                                    op.params["project_on_model"] = self.model.is_some().into();
                                }
                            }
                        }
                    })
                    .response
                    .on_hover_text(strategy_tip(&op.strategy).tip(lang));
            });

            // Tool selector
            ui.horizontal(|ui| {
                setting_label_with_tier(
                    ui,
                    UiMode::Standard,
                    lang,
                    tr(lang, "Narzędzie:", "Tool:"),
                    tip_for("op_tool", lang),
                );
                egui::ComboBox::from_id_salt("op_tool")
                    .selected_text(
                        self.job
                            .tools
                            .iter()
                            .find(|t| t.id == op.tool_id)
                            .map(|t| format!("T{} {}", t.id, t.name))
                            .unwrap_or_else(|| format!("T{}", op.tool_id)),
                    )
                    .show_ui(ui, |ui| {
                        for t in &self.job.tools {
                            let lbl = format!("T{} — {}", t.id, t.name);
                            if ui.selectable_label(op.tool_id == t.id, &lbl).clicked() {
                                op.tool_id = t.id;
                            }
                        }
                    })
                    .response
                    .on_hover_text(tip_for("op_tool", lang));
            });

            // Presets & Feeds
            let tool_for_op = self.job.tools.iter().find(|t| t.id == op.tool_id).cloned();
            if let Some(tool) = &tool_for_op {
                let matching_presets: Vec<&FeedSpeedPreset> = tool
                    .presets
                    .iter()
                    .filter(|p| p.applies_to(&self.job.machine.name))
                    .collect();
                if !matching_presets.is_empty() {
                    ui.horizontal(|ui| {
                        setting_label_with_tier(
                            ui,
                            UiMode::Standard,
                            lang,
                            tr(lang, "Preset skrawania:", "Preset:"),
                            tip_for("op_preset", lang),
                        );
                        egui::ComboBox::from_id_salt("op_preset")
                            .selected_text(tr(lang, "(zastosuj…)", "(apply preset…)"))
                            .show_ui(ui, |ui| {
                                for p in &matching_presets {
                                    if ui
                                        .selectable_label(
                                            false,
                                            format!(
                                                "{} — S{:.0} F{:.0}",
                                                p.name, p.spindle_rpm, p.feed_rate
                                            ),
                                        )
                                        .clicked()
                                    {
                                        op.spindle_speed = p.spindle_rpm;
                                        op.feed_rate = p.feed_rate;
                                        op.plunge_rate = p.plunge_rate;
                                        op.coolant = p.coolant;
                                        if let Some(cut) = &p.cutting {
                                            if let Some(obj) = op.params.as_object_mut() {
                                                if obj.contains_key("step_down_mm") {
                                                    obj.insert("step_down_mm".into(), serde_json::json!(cut.step_down_mm));
                                                }
                                            }
                                        }
                                    }
                                }
                            });
                    });
                    if ui
                        .button(tr(
                            lang,
                            "Zastosuj preset do operacji",
                            "Apply active preset to selected ops",
                        ))
                        .on_hover_text(tip_for("op_preset", lang))
                        .clicked()
                    {
                        let mat_id = self.job.material_id.as_deref().unwrap_or("");
                        let active_preset = tool
                            .default_preset
                            .and_then(|di| tool.presets.get(di))
                            .filter(|p| p.applies_to(&self.job.machine.name))
                            .or_else(|| {
                                matching_presets
                                    .iter()
                                    .copied()
                                    .find(|p| {
                                        !mat_id.is_empty()
                                            && (p.material.eq_ignore_ascii_case(mat_id)
                                                || p.name.eq_ignore_ascii_case(mat_id))
                                    })
                            })
                            .or_else(|| matching_presets.first().copied());
                        if let Some(p) = active_preset {
                            op.spindle_speed = p.spindle_rpm;
                            op.feed_rate = p.feed_rate;
                            op.plunge_rate = p.plunge_rate;
                            op.coolant = p.coolant;
                            if let Some(cut) = &p.cutting {
                                if let Some(obj) = op.params.as_object_mut() {
                                    if obj.contains_key("step_down_mm") {
                                        obj.insert("step_down_mm".into(), serde_json::json!(cut.step_down_mm));
                                    }
                                }
                            }
                            preset_applied_log = Some(format!(
                                "{} \"{}\" → {} (S{:.0} F{:.0})",
                                tr(lang, "Zastosowano preset", "Applied preset"),
                                p.name,
                                op.name,
                                p.spindle_rpm,
                                p.feed_rate
                            ));
                        }
                    }
                }
            }

            let dedicated = matches!(op.strategy.as_str(),
                "Outline V-Carve" | "Projected V-Carve" | "Photo V-Carve" | "Sketch Carve");
            ui.horizontal(|ui| {
                setting_label_with_tier(ui, UiMode::Standard, lang, "RPM:", tip_for("op_rpm", lang));
                ui.add(egui::DragValue::new(&mut op.spindle_speed).speed(25.0))
                    .on_hover_text(tip_for("op_rpm", lang));
                if dedicated { return; }
                setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Posuw", "Feed"), tip_for("op_feed", lang));
                ui.add(
                    egui::DragValue::new(&mut op.feed_rate)
                        .speed(10.0)
                        .suffix(" mm/min"),
                )
                .on_hover_text(tip_for("op_feed", lang));
            });
            if !dedicated {
                ui.horizontal_wrapped(|ui| {
                    setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Wgłębny", "Plunge"), tip_for("op_plunge", lang));
                    ui.add(egui::DragValue::new(&mut op.plunge_rate)
                        .speed(10.0).suffix(" mm/min"))
                        .on_hover_text(tip_for("op_plunge", lang));
                    setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Naddatek", "Stock"), tip_for("op_stock_to_leave", lang));
                    ui.add(egui::DragValue::new(&mut op.stock_to_leave)
                        .speed(0.05).range(0.0..=10.0).suffix(" mm"))
                        .on_hover_text(tip_for("op_stock_to_leave", lang));
                });
            }

            ui.horizontal(|ui| {
                setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Chłodzenie:", "Coolant:"), tip_for("op_coolant", lang));
                egui::ComboBox::from_id_salt("op_coolant")
                    .selected_text(op.coolant.label())
                    .show_ui(ui, |ui| {
                        for c in [
                            Coolant::None,
                            Coolant::Mist,
                            Coolant::Flood,
                            Coolant::MistFlood,
                            Coolant::Through,
                        ] {
                            ui.selectable_value(&mut op.coolant, c, c.label());
                        }
                    })
                    .response
                    .on_hover_text(tip_for("op_coolant", lang));
            });

            if should_show_setting(self.ui_mode, UiMode::Expert, !op.gcode_command.trim().is_empty()) {
                setting_label_with_tier(
                    ui,
                    UiMode::Expert,
                    lang,
                    tr(lang, "Własny G-code operacji:", "Raw operation G-code:"),
                    tip_for("op_gcode_command", lang),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut op.gcode_command)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr(lang, "np. G38.2 Z-10 F100", "e.g. G38.2 Z-10 F100")),
                )
                .on_hover_text(tip_for("op_gcode_command", lang));
            }

            if dedicated {
                if op.leads.is_active() {
                    ui.colored_label(ACCENT_AMBER, tr(lang,
                        "Ta strategia wymaga własnych wejść.", "This strategy requires dedicated entries."));
                    if ui.button(tr(lang, "Przywróć wejścia strategii", "Restore strategy entries")).clicked() {
                        op.leads = LeadConfig::default();
                    }
                }
                return;
            }
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.collapsing(tr(lang, "Wejście / Wyjście (Leads)", "Lead In / Out"), |ui| {
                    egui::ComboBox::from_id_salt("lead_kind")
                        .selected_text(match op.leads.kind {
                            LeadKind::None => tr(lang, "Zagłębienie pionowe", "Vertical Plunge"),
                            LeadKind::Ramp => tr(lang, "Rampa", "Ramp"),
                            LeadKind::Arc => tr(lang, "Łuk", "Arc"),
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut op.leads.kind, LeadKind::None, tr(lang, "Zagłębienie pionowe", "Vertical Plunge"));
                            ui.selectable_value(&mut op.leads.kind, LeadKind::Ramp, tr(lang, "Rampa", "Ramp"));
                            ui.selectable_value(&mut op.leads.kind, LeadKind::Arc, tr(lang, "Łuk", "Arc"));
                        })
                        .response
                        .on_hover_text(tip_for("op_leads_basic", lang));
                    if op.leads.kind != LeadKind::None {
                        let has_adv_leads = op.leads.limit_to_stock_xy
                            || op.leads.check_cutter_radius
                            || op.leads.max_chord_error_mm.is_some();
                        if should_show_setting(self.ui_mode, UiMode::Advanced, has_adv_leads) {
                            ui.horizontal(|ui| {
                                tier_badge(ui, UiMode::Advanced, lang);
                                ui.checkbox(&mut op.leads.limit_to_stock_xy, tr(lang,
                                    "Ogranicz oś najazdu i odjazdu do prostokąta XY półfabrykatu",
                                    "Keep lead centreline inside stock XY bounding box"))
                                    .on_hover_text(tip_for("op_leads_advanced", lang));
                            });
                            ui.horizontal(|ui| {
                                tier_badge(ui, UiMode::Advanced, lang);
                                ui.add_enabled(
                                    op.leads.limit_to_stock_xy,
                                    egui::Checkbox::new(
                                        &mut op.leads.check_cutter_radius,
                                        tr(
                                            lang,
                                            "Uwzględnij promień frezu przy kontroli najazdu",
                                            "Include cutter radius in lead bounds",
                                        ),
                                    ),
                                )
                                .on_hover_text(tip_for("op_leads_advanced", lang));
                            });
                        }
                        let len_prefix = if op.leads.kind == LeadKind::Arc { "R: " } else { "Len: " };
                        ui.add(
                            egui::DragValue::new(&mut op.leads.length_mm)
                                .speed(0.1)
                                .range(0.1..=50.0)
                                .prefix(len_prefix)
                                .suffix(" mm"),
                        )
                        .on_hover_text(tip_for("op_leads_basic", lang));
                        if op.leads.kind == LeadKind::Ramp {
                            ui.add(
                                egui::DragValue::new(&mut op.leads.angle_deg)
                                    .speed(0.2)
                                    .range(1.0..=85.0)
                                    .prefix("∠: ")
                                    .suffix("°"),
                            )
                            .on_hover_text(tip_for("op_leads_basic", lang));
                            ui.small(format!("ΔZ: {:.2} mm", op.leads.ramp_height_mm()));
                        } else if op.leads.kind == LeadKind::Arc {
                            ui.add(
                                egui::DragValue::new(&mut op.leads.arc_steps)
                                    .speed(1.0)
                                    .range(2..=256)
                                    .prefix(tr(lang, "Kroki: ", "Steps: ")),
                            )
                            .on_hover_text(tip_for("op_leads_basic", lang));
                            if should_show_setting(self.ui_mode, UiMode::Advanced, op.leads.max_chord_error_mm.is_some()) {
                                let mut auto_tol = op.leads.max_chord_error_mm.is_some();
                                ui.horizontal(|ui| {
                                    tier_badge(ui, UiMode::Advanced, lang);
                                    if ui
                                        .checkbox(
                                            &mut auto_tol,
                                            tr(lang, "Limit błędu cięciwy", "Cap chord error"),
                                        )
                                        .on_hover_text(tip_for("op_leads_advanced", lang))
                                        .changed()
                                    {
                                        op.leads.max_chord_error_mm = auto_tol.then_some(0.01);
                                    }
                                });
                                if let Some(tol) = op.leads.max_chord_error_mm.as_mut() {
                                    ui.add(
                                        egui::DragValue::new(tol)
                                            .speed(0.001)
                                            .range(0.001..=1.0)
                                            .fixed_decimals(3)
                                            .prefix("Tol: ")
                                            .suffix(" mm"),
                                    )
                                    .on_hover_text(tip_for("op_leads_advanced", lang));
                                }
                            }
                            let effective_steps = op
                                .leads
                                .max_chord_error_mm
                                .and_then(|tol| {
                                    LeadConfig::min_arc_steps_for_tolerance(op.leads.length_mm, tol)
                                        .ok()
                                })
                                .map_or(op.leads.arc_steps, |req| req.max(op.leads.arc_steps));
                            let preview = LeadConfig {
                                arc_steps: effective_steps,
                                ..op.leads
                            };
                            ui.small(format!(
                                "{}: {:.4} mm ({} {})",
                                tr(lang, "Błąd cięciwy", "Chord error"),
                                preview.arc_chord_error_mm(),
                                effective_steps,
                                tr(lang, "pkt", "pts"),
                            ));
                        }
                    }
                })
                .header_response
                .on_hover_text(tip_for("op_leads_basic", lang));
            });
        });
        if let Some(msg) = preset_applied_log {
            self.log.push(msg);
        }

        ui.add_space(6.0);
        card_frame().show(ui, |ui| {
            ui.strong(tr(lang, "Parametry strategii", "Strategy Parameters"));
            ui.add_space(4.0);
            self.projection_controls(ui, idx);
            let op = &mut self.job.operations[idx];
            if matches!(
                op.strategy.as_str(),
                "Outline V-Carve" | "Chamfer 2D" | "Quick Engrave" | "Profile Inlay" | "Texture" | "Relief Roughing" | "Relief Finishing"
            ) {
                let selection_count = self.design.selected.len();
                let is_relief_boundary = matches!(op.strategy.as_str(), "Relief Roughing" | "Relief Finishing");
                let needs_region = matches!(op.strategy.as_str(), "Outline V-Carve" | "Profile Inlay" | "Texture") || is_relief_boundary;
                if ui.add_enabled(selection_count > 0, egui::Button::new(tr(
                    lang, "Użyj zaznaczonych konturów", "Use selected outlines",
                ))).clicked() {
                    let check = if op.strategy == "Quick Engrave" {
                        decode_params::<QuickEngraveParams>(&op.params).and_then(|params| {
                            crate::generate::quick_engrave_source(
                                &self.job.vectors, &self.design.selected, params.pattern,
                            ).map(|_| ())
                        })
                    } else if needs_region {
                        self.job.vectors.region(&self.design.selected).map(|_| ())
                    } else {
                        self.job.vectors.profile_paths(&self.design.selected).map(|_| ())
                    };
                    if let Err(error) = check {
                        self.generation_problem = Some(error.to_string());
                    } else if let Some(params) = op.params.as_object_mut() {
                        if is_relief_boundary {
                            params.insert("boundary_vector_ids".into(), serde_json::json!(&self.design.selected));
                            params.insert("boundary_mode".into(), serde_json::json!("selected_vectors"));
                        } else {
                            params.insert("vector_ids".into(), serde_json::json!(&self.design.selected));
                        }
                        self.generation_problem = None;
                    }
                }
                if ui.button(tr(lang, "Otwórz projekt 2D", "Open 2D design")).clicked() {
                    self.active_tab = AppTab::Design;
                    self.sim_playing = false;
                }
                if self.model.is_none() && crate::generate::blank_stock_reference(&self.job.stock).is_some() {
                    ui.weak(tr(
                        lang,
                        "Góra prostokątnego półfabrykatu ma Z = 0.",
                        "The top of the rectangular blank is Z = 0.",
                    ));
                }
                if op.strategy == "Outline V-Carve"
                    && !self.job.tools.iter().any(|tool| tool.id == op.tool_id && matches!(tool.shape, ToolShape::ChamferMill { .. }))
                {
                    ui.colored_label(ACCENT_AMBER, tr(
                        lang, "Wybierz frez V w polu Narzędzie.", "Select a V-bit in the Tool field.",
                    ));
                }
            }
            let model_aabb = self.model.as_ref().map(|m| m.aabb).or_else(|| {
                let mut bottom = crate::generate::blank_stock_reference(&self.job.stock)?.mins;
                let mut top = nalgebra::Point3::origin();
                if let StockDef::FixedBox { width, depth, .. } = self.job.stock {
                    top.x = width as f32 * 0.5;
                    top.y = depth as f32 * 0.5;
                    bottom.x = -top.x;
                    bottom.y = -top.y;
                }
                Some(parry3d::bounding_volume::Aabb::new(bottom, top))
            });
            show_strategy_params(
                ui,
                op,
                model_aabb.as_ref(),
                &mut self.job.assets,
                &self.job.tools,
                lang,
                self.ui_mode,
            );
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui
                .add_sized(
                    [ui.available_width() - 90.0, 32.0],
                    primary_button(tr(lang, "▶ Generuj tę operację", "▶ Generate Op")),
                )
                .clicked()
            {
                generate_requested = true;
            }
            if ui.button(tr(lang, "Usuń", "Delete")).clicked() {
                remove_requested = true;
            }
        });

        if remove_requested {
            self.job.operations.remove(idx);
            if idx < self.toolpaths.len() {
                self.toolpaths.remove(idx);
            }
            self.selected_op = None;
        } else if generate_requested {
            self.generate_selected_toolpath();
        }
    }

    // ── Categorized "+ Add Operation" Modal Window ───────────────────────────

    pub(super) fn show_strategy_picker_modal(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut open = self.show_add_op_modal;
        let mut picked: Option<&'static str> = None;

        egui::Window::new(tr(
            lang,
            "Wybierz strategię obróbki",
            "Choose Machining Strategy",
        ))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .max_size([920.0, 780.0])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(540.0);
            ui.set_max_width(880.0);
            let mode = self.ui_mode;
            let visible = |strategy: &str| mode >= strategy_tier(strategy);
            egui::ScrollArea::vertical()
                .max_height(700.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for &(cat_pl, cat_en, list) in STRATEGY_CATEGORIES {
                        let visible_strats: Vec<&'static str> = list
                            .iter()
                            .copied()
                            .filter(|strategy| visible(strategy))
                            .collect();
                        if visible_strats.is_empty() {
                            continue;
                        }
                        ui.label(
                            egui::RichText::new(tr(lang, cat_pl, cat_en))
                                .strong()
                                .size(13.5)
                                .color(ACCENT_YELLOW),
                        );
                        egui::Grid::new(("strategy_picker_grid", cat_en))
                            .num_columns(3)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                for (idx, &strat) in visible_strats.iter().enumerate() {
                                    let tier = strategy_tier(strat);
                                    let label = if strat == "Projected V-Carve" {
                                        "Raster V-Carve · 2D / 3D"
                                    } else {
                                        strat
                                    };
                                    let st = strategy_tip(strat);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        tier_badge(ui, tier, lang);
                                        let btn = egui::Button::new(label)
                                            .fill(BG_ELEVATED)
                                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                            .rounding(Rounding::same(6.0));
                                        if ui.add(btn).on_hover_text(st.tip(lang)).clicked() {
                                            picked = Some(strat);
                                        }
                                    });
                                    if idx % 3 == 2 {
                                        ui.end_row();
                                    }
                                }
                            });
                        ui.add_space(6.0);
                    }
                    if mode == UiMode::Standard {
                        ui.weak(tr(
                            lang,
                            "Przełącz w prawym górnym rogu na Zaawansowany (4 osie) lub Ekspert (5 osi), aby zobaczyć więcej strategii.",
                            "Switch to Advanced (4-axis) or Expert (5-axis) in the top-right menu to reveal more strategies.",
                        ));
                    } else if mode == UiMode::Advanced {
                        ui.weak(tr(
                            lang,
                            "Przełącz na Ekspert w prawym górnym rogu, aby zobaczyć strategie 5-osiowe.",
                            "Switch to Expert in the top-right menu to reveal 5-axis strategies.",
                        ));
                    }
                });
        });

        self.show_add_op_modal = open;
        if let Some(strat) = picked {
            self.add_operation_with_strategy(strat);
            self.show_add_op_modal = false;
        }
    }

    pub(super) fn add_operation_with_strategy(&mut self, strategy: &str) {
        let tool = self.job.tools.iter().find(|t| {
            matches!(strategy, "Outline V-Carve" | "Projected V-Carve" | "Photo V-Carve" | "Sketch Carve") && matches!(t.shape, ToolShape::ChamferMill { .. })
        }).or_else(|| self.job.tools.first());
        let next_tool = tool.as_ref().map(|t| t.id).unwrap_or(1);
        let (rpm, feed, plunge, coolant) = tool
            .and_then(|t| t.default_preset.and_then(|i| t.presets.get(i)))
            .map(|p| (p.spindle_rpm, p.feed_rate, p.plunge_rate, p.coolant))
            .unwrap_or((10000.0, 0.0, 0.0, Coolant::None));
        let params = if strategy == "Outline V-Carve" {
            let vector_ids = if self.job.vectors.region(&self.design.selected).is_ok() {
                self.design.selected.clone()
            } else {
                Vec::new()
            };
            serde_json::json!(OutlineVCarveParams {
                vector_ids,
                reference_z: self.model.as_ref().map_or(0.0, |model| f64::from(model.stock_aabb().maxs.z)),
                ..Default::default()
            })
        } else {
            let surface = self.model.as_ref().map_or(0.0, |model| f64::from(model.stock_aabb().maxs.z));
            let mut params = default_params_for(strategy);
            match strategy {
                "Projected V-Carve" => {
                    params["project_on_model"] = self.model.is_some().into();
                    params["reference_z"] = surface.into();
                }
                "Photo V-Carve" => params["start_z"] = surface.into(),
                "Sketch Carve" => params["surface_z"] = surface.into(),
                _ => {}
            }
            params
        };
        let op = Operation {
            id: openmill_core::job::new_entity_id(),
            name: if strategy == "Projected V-Carve" { "Raster V-Carve" } else { strategy }.to_string(),
            tool_id: next_tool,
            strategy: strategy.into(),
            params,
            spindle_speed: rpm,
            feed_rate: feed,
            plunge_rate: plunge,
            coolant,
            gcode_command: String::new(),
            stock_to_leave: 0.0,
            leads: LeadConfig::default(),
            enabled: true,
        };
        self.job.operations.push(op);
        self.toolpaths.push(Vec::new());
        self.selected_op = Some(self.job.operations.len() - 1);
        self.log.push(format!(
            "{}: {strategy}",
            tr(self.lang, "Dodano operację", "Added operation")
        ));
    }

    // ── Features & Helpers (preserved + themed) ──────────────────────────────

    fn section_features(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.collapsing(format!("{} ({})", tr(lang, "Cechy 3D", "Features"), self.features.len()), |ui| {
            let has_step_holes = self.features.iter().any(|f| f.label.starts_with("STEP "));
            let show_step_actions = should_show_setting(self.ui_mode, UiMode::Advanced, has_step_holes);
            let mut step_hole_batches: Vec<Vec<Feature>> = Vec::new();
            let mut step_face_pick_id: Option<u32> = None;
            if let Some(model) = self.model.as_ref().filter(|m| !m.step_faces.is_empty()) {
                ui.weak(format!("STEP · {} · {}", model.step_faces.len(), tr(lang,
                    "ścian. Włącz „Wskaż ścianę” i użyj Shift + klik, aby sprawdzić ścianę i bryłę w dzienniku.",
                    "faces. Enable Pick Face and Shift + click to inspect the face and solid in the log.")));
                if !model.step_solids.is_empty() {
                    let mut focus_target: Option<(String, u32, parry3d::bounding_volume::Aabb)> = None;
                    ui.collapsing(tr(lang, "Drzewo STEP", "STEP Model Tree"), |ui| {
                        if show_step_actions {
                            ui.horizontal(|ui| {
                                tier_badge(ui, UiMode::Advanced, lang);
                                if ui
                                    .small_button(tr(
                                        lang,
                                        "Wykryj otwory CAD (STEP)",
                                        "Detect CAD Holes (STEP)",
                                    ))
                                    .on_hover_text(tip_for("cam_step_features", lang))
                                    .clicked()
                                {
                                    step_hole_batches.push(model.detect_step_holes());
                                }
                            });
                        }
                        for solid in model.step_solids.iter() {
                            let mut counts = std::collections::BTreeMap::<&str, usize>::new();
                            for f in model.step_faces.iter().filter(|f| f.solid == Some(solid.id)) {
                                *counts.entry(f.surface).or_default() += 1;
                            }
                            let kinds = counts
                                .into_iter()
                                .map(|(k, n)| format!("{k}:{n}"))
                                .collect::<Vec<_>>()
                                .join(", ");
                            let solid_aabb = model.step_solid_aabb(solid.id);
                            ui.horizontal_wrapped(|ui| {
                                if let Some([r, g, b]) = solid.color_rgb {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(10.0, 10.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        2.0,
                                        egui::Color32::from_rgb(r, g, b),
                                    );
                                }
                                let dims_txt = if let Some(b) = solid_aabb {
                                    let e = b.maxs - b.mins;
                                    format!(" · {:.1}×{:.1}×{:.1} mm", e.x, e.y, e.z)
                                } else {
                                    String::new()
                                };
                                ui.label(format!(
                                    "#{} {} ({} / {} Δ{}){dims_txt}",
                                    solid.id,
                                    solid.name,
                                    solid.face_count,
                                    kinds,
                                    solid.triangle_count
                                ));
                                if let Some(b) = solid_aabb {
                                    if ui
                                        .small_button(tr(lang, "Wyśr.", "Focus"))
                                        .on_hover_text(tr(
                                            lang,
                                            "Zbliż kamerę na tę bryłę STEP",
                                            "Focus camera on this STEP solid",
                                        ))
                                        .clicked()
                                    {
                                        focus_target = Some((solid.name.clone(), solid.id, b));
                                    }
                                }
                            });
                            if show_step_actions {
                                let cyl_faces: Vec<_> = model
                                    .step_faces
                                    .iter()
                                    .filter(|f| {
                                        f.solid == Some(solid.id)
                                            && (f.surface == "Cylinder"
                                                || f.surface == "Cone"
                                                || f.radius_mm.is_some())
                                    })
                                    .collect();
                                if !cyl_faces.is_empty() {
                                    ui.indent(("step_faces", solid.id), |ui| {
                                        for f in cyl_faces.into_iter().take(24) {
                                            let mut meta_parts = Vec::new();
                                            if let Some(r) = f.radius_mm {
                                                meta_parts.push(format!("Ø{:.2} mm", r * 2.0));
                                            }
                                            if let Some(a) = f.area_mm2 {
                                                meta_parts.push(format!("{a:.1} mm²"));
                                            }
                                            let meta_str = if meta_parts.is_empty() {
                                                String::new()
                                            } else {
                                                format!(" ({})", meta_parts.join(" · "))
                                            };
                                            ui.horizontal(|ui| {
                                                ui.small(format!(
                                                    "{} #{}: {}{meta_str}",
                                                    tr(lang, "Ściana", "Face"),
                                                    f.id,
                                                    f.surface
                                                ));
                                                if f.surface == "Cylinder" && f.radius_mm.is_some() {
                                                    if ui
                                                        .small_button(tr(lang, "+ Otwór", "+ Hole"))
                                                        .on_hover_text(tip_for("cam_step_features", lang))
                                                        .clicked()
                                                    {
                                                        step_face_pick_id = Some(f.id);
                                                    }
                                                }
                                            });
                                        }
                                    });
                                }
                            }
                        }
                    });
                    if let Some((name, id, b)) = focus_target {
                        let e = b.maxs - b.mins;
                        self.camera.focus_on_aabb(
                            [b.mins.x, b.mins.y, b.mins.z],
                            [b.maxs.x, b.maxs.y, b.maxs.z],
                        );
                        self.log.push(format!(
                            "{} #{id} {name}: {:.1}×{:.1}×{:.1} mm",
                            tr(lang, "Zbliżenie STEP", "STEP focus"),
                            e.x, e.y, e.z
                        ));
                    }
                }
            }
            for batch in step_hole_batches {
                let count = batch.len();
                self.merge_detected_features(batch);
                self.log.push(format!(
                    "{}: {count}",
                    tr(lang, "Wykryto otworów CAD (STEP)", "Detected STEP CAD holes")
                ));
            }
            if let Some(face_id) = step_face_pick_id {
                let next_id = self.features.iter().map(|f| f.id).max().unwrap_or(0) + 1;
                if let Some(feat) = self
                    .model
                    .as_ref()
                    .and_then(|m| m.step_face_to_hole_feature(face_id, next_id))
                {
                    self.merge_detected_features(vec![feat]);
                    self.log.push(format!(
                        "{} #{face_id}",
                        tr(lang, "Dodano otwór CAD ze ściany STEP", "Added CAD hole from STEP face")
                    ));
                }
            }
            ui.horizontal(|ui| {
                let was_on = self.pick_face_mode;
                if ui
                    .toggle_value(&mut self.pick_face_mode, tr(lang, "Wskaż ścianę", "Pick Face"))
                    .changed()
                    && !self.pick_face_mode
                    && was_on
                {
                    if let Some(vp) = &mut self.viewport {
                        vp.clear_pick();
                    }
                }
                ui.add_enabled_ui(self.model.is_some(), |ui| {
                    if ui.small_button(tr(lang, "Wykryj otwory", "Holes")).clicked() {
                        if let Some(model) = &self.model {
                            self.merge_detected_features(detect_holes(&model.mesh));
                        }
                    }
                    if ui.small_button(tr(lang, "Wykryj kieszenie", "Pockets")).clicked() {
                        if let Some(model) = &self.model {
                            self.merge_detected_features(detect_pockets(&model.mesh));
                        }
                    }
                });
            });

            if let Some(op) = self.selected_op.and_then(|index| self.job.operations.get_mut(index)) {
                let target = [
                    FeatureAssignTarget::Drilling,
                    FeatureAssignTarget::Tapping,
                    FeatureAssignTarget::ThreadMill,
                    FeatureAssignTarget::PocketClearing,
                ].into_iter().find(|target| target.expected_strategy() == op.strategy);
                if let Some(target) = target {
                    let is_pocket = target == FeatureAssignTarget::PocketClearing;
                    let compatible = self.features.iter().any(|feature| match feature.kind {
                        FeatureKind::Hole { .. } => !is_pocket,
                        FeatureKind::Pocket { .. } => is_pocket,
                        FeatureKind::FlatFace { .. } => false,
                    });
                    if compatible && ui.button(tr(lang, "Zastąp listę wykrytymi cechami", "Use all detected features")).clicked() {
                        let count = target.replace_all(op, &self.features);
                        self.log.push(match lang {
                            super::theme::Lang::Pl => {
                                format!("Przypisano {count} cech(y) do {}.", op.name)
                            }
                            super::theme::Lang::En => {
                                format!("Assigned {count} feature(s) to {}.", op.name)
                            }
                        });
                    }
                }
            }

            let mut to_delete: Option<usize> = None;
            let mut assign_action: Option<(usize, FeatureAssignTarget)> = None;
            for (idx, f) in self.features.iter().enumerate() {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("[{}] #{}", f.type_label(), f.id));
                        if ui.small_button("×").clicked() {
                            to_delete = Some(idx);
                        }
                    });
                    ui.label(&f.label);
                    ui.horizontal_wrapped(|ui| match f.kind {
                        FeatureKind::Hole { .. } => {
                            if ui.small_button("→ Drilling").clicked() {
                                assign_action = Some((idx, FeatureAssignTarget::Drilling));
                            }
                            if ui.small_button("→ Tapping").clicked() {
                                assign_action = Some((idx, FeatureAssignTarget::Tapping));
                            }
                            if ui.small_button("→ Thread Mill").clicked() {
                                assign_action = Some((idx, FeatureAssignTarget::ThreadMill));
                            }
                        }
                        FeatureKind::Pocket { .. } => {
                            if ui.small_button("→ Pocket Clearing").clicked() {
                                assign_action = Some((idx, FeatureAssignTarget::PocketClearing));
                            }
                        }
                        FeatureKind::FlatFace { .. } => {}
                    });
                });
            }
            if let Some(i) = to_delete {
                self.features.remove(i);
            }
            if let Some((i, target)) = assign_action {
                self.assign_feature_to_op(i, target);
            }
        });
    }

    fn merge_detected_features(&mut self, found: Vec<Feature>) {
        let mut next_id = self.features.iter().map(|feature| feature.id).max().unwrap_or(0) + 1;
        for mut feature in found {
            if self.features.iter().any(|existing| existing.kind == feature.kind) {
                continue;
            }
            feature.id = next_id;
            next_id += 1;
            self.features.push(feature);
        }
    }

    fn assign_feature_to_op(&mut self, feature_idx: usize, target: FeatureAssignTarget) {
        let lang = self.lang;
        let Some(op_idx) = self.selected_op else {
            self.log.push(match lang {
                super::theme::Lang::Pl => {
                    format!("Najpierw wybierz operację typu {}.", target.expected_strategy())
                }
                super::theme::Lang::En => {
                    format!("Select a {} op first.", target.expected_strategy())
                }
            });
            return;
        };
        let Some(feature) = self.features.get(feature_idx).cloned() else {
            return;
        };
        let op = &mut self.job.operations[op_idx];
        if op.strategy != target.expected_strategy() {
            self.log.push(match lang {
                super::theme::Lang::Pl => format!(
                    "Wybrana operacja \"{}\" to {} — przełącz na operację {}.",
                    op.name,
                    op.strategy,
                    target.expected_strategy()
                ),
                super::theme::Lang::En => format!(
                    "Selected op \"{}\" is a {} — switch to a {} op.",
                    op.name,
                    op.strategy,
                    target.expected_strategy()
                ),
            });
            return;
        }
        if let Some(n) = target.append_one(op, &feature) {
            self.log.push(match lang {
                super::theme::Lang::Pl => format!(
                    "Dodano cechę #{} do operacji \"{}\" (łącznie {n}).",
                    feature.id, op.name
                ),
                super::theme::Lang::En => format!(
                    "Added feature #{} to op \"{}\" ({n} total).",
                    feature.id, op.name
                ),
            });
        }
    }

    pub(super) fn handle_sculpt_stroke(&mut self, pointer_pos: egui::Pos2, rect: egui::Rect) {
        let Some(model) = &self.model else { return };
        let Some(hf) = &mut self.active_heightfield else {
            return;
        };
        let px = pointer_pos.x - rect.left();
        let py = pointer_pos.y - rect.top();
        let (origin, dir) = self
            .camera
            .ray_from_screen(px, py, rect.width(), rect.height());
        let ray = parry3d::query::Ray::new(origin, dir);
        let iso = parry3d::math::Isometry::identity();
        let Some(toi) = parry3d::query::RayCast::cast_ray(&model.mesh, &iso, &ray, f32::MAX, true)
        else {
            return;
        };
        let hit = ray.point_at(toi);
        let hit_xy = [f64::from(hit.x), f64::from(hit.y)];
        let prev_xy = self.sculpt_last_xy.replace(hit_xy);
        let before = hf.clone();
        if let Ok(changed) = openmill_core::sculpt_brush_ex(
            hf,
            self.sculpt_kind,
            hit_xy,
            prev_xy,
            self.sculpt_radius_mm,
            self.sculpt_strength,
            self.sculpt_preserve_zero,
        ) {
            if changed > 0 {
                if let Ok(delta) = openmill_core::diff_heightfields(&before, hf) {
                    self.relief_history.record(delta);
                }
                self.sculpt_pending = true;
            }
            // Keep the brush surface pickable while dragging. Commit one
            // model revision after release, so a stroke is one undo step.
            let (min_z, _) = hf.z_range();
            let base_z = f64::from(model.aabb.mins.z).min(min_z - 0.001);
            if let Ok(mesh) = hf.to_tri_mesh(base_z) {
                let updated = WorkpieceModel::new(mesh, self.resolved_stock_shape());
                if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
                    vp.upload_mesh(&rs.device, &updated.mesh);
                }
                self.model = Some(updated);
            }
        }
    }

    pub(super) fn finish_sculpt_stroke(&mut self) {
        self.sculpt_last_xy = None;
        if !std::mem::take(&mut self.sculpt_pending) {
            return;
        }
        if let Some(hf) = self.active_heightfield.take() {
            if let Err(error) = self.apply_relief_model(hf, true) {
                self.on_job_replaced();
                self.log.push(format!(
                    "{}: {error:#}",
                    tr(
                        self.lang,
                        "Nie można zapisać zmian rzeźbienia",
                        "Cannot save sculpt changes",
                    )
                ));
            }
        }
    }

    pub(super) fn bake_relief_model(&mut self) -> anyhow::Result<()> {
        let hf = self.job.relief.bake(&self.job.vectors, &self.job.assets)?;
        self.apply_relief_model(hf, false)
    }

    pub(super) fn action_relief_undo(&mut self) -> anyhow::Result<bool> {
        let Some(mut hf) = self.active_heightfield.clone() else {
            return Ok(false);
        };
        if !self.relief_history.undo(&mut hf)? {
            return Ok(false);
        }
        let was_sculpting = self.sculpt_mode;
        self.apply_relief_model(hf, true)?;
        self.sculpt_mode = was_sculpting;
        Ok(true)
    }

    pub(super) fn action_relief_redo(&mut self) -> anyhow::Result<bool> {
        let Some(mut hf) = self.active_heightfield.clone() else {
            return Ok(false);
        };
        if !self.relief_history.redo(&mut hf)? {
            return Ok(false);
        }
        let was_sculpting = self.sculpt_mode;
        self.apply_relief_model(hf, true)?;
        self.sculpt_mode = was_sculpting;
        Ok(true)
    }

    fn ui_setups_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        card_frame().show(ui, |ui| {
            setting_label_with_tier(
                ui,
                UiMode::Standard,
                lang,
                tr(lang, "Ustawienia / strony obróbki (WCS)", "Setups / Machining Sides (WCS)"),
                tip_for("wcs_setups", lang),
            );
            self.job.ensure_default_setup();
            let mut activate_idx: Option<usize> = None;
            let mut remove_idx: Option<usize> = None;
            let count = self.job.setups.len();
            for (idx, setup) in self.job.setups.iter().enumerate() {
                let selected = idx == self.job.active_setup;
                let side_lbl = match setup.side {
                    openmill_core::WorkSide::Top => tr(lang, "Góra", "Top"),
                    openmill_core::WorkSide::Bottom => tr(lang, "Spód", "Bottom"),
                    openmill_core::WorkSide::Indexed => tr(lang, "Indeks", "Indexed"),
                };
                ui.horizontal(|ui| {
                    if setup.side == openmill_core::WorkSide::Indexed {
                        tier_badge(ui, UiMode::Expert, lang);
                    }
                    if ui
                        .selectable_label(
                            selected,
                            format!("#{} {} [{} · {}]", idx + 1, setup.name, side_lbl, setup.wcs_offset),
                        )
                        .clicked()
                    {
                        activate_idx = Some(idx);
                    }
                    if count > 1 && ui.small_button("×").clicked() {
                        remove_idx = Some(idx);
                    }
                });
            }
            if let Some(idx) = activate_idx {
                if let Err(err) = self.job.activate_setup(idx) {
                    self.log.push(format!(
                        "{}: {err:#}",
                        tr(
                            lang,
                            "Nie udało się przełączyć ustawienia",
                            "Setup switch failed",
                        )
                    ));
                } else {
                    self.verified_contact = None;
                    self.log.push(format!(
                        "{} #{} ({})",
                        tr(lang, "Aktywowano ustawienie", "Activated setup"),
                        idx + 1,
                        self.job.machine.post_config.work_offset
                    ));
                }
            } else if let Some(idx) = remove_idx {
                self.job.setups.remove(idx);
                let next = self.job.active_setup.min(self.job.setups.len() - 1);
                let _ = self.job.activate_setup(next);
            }
            let next_wcs = ["G54", "G55", "G56", "G57", "G58", "G59"]
                .into_iter()
                .find(|w| !self.job.setups.iter().any(|s| s.wcs_offset == *w))
                .unwrap_or("G59");
            let has_indexed = self
                .job
                .setups
                .iter()
                .any(|s| s.side == openmill_core::WorkSide::Indexed);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button(format!("+ {} ({next_wcs})", tr(lang, "Góra", "Top")))
                    .on_hover_text(tip_for("wcs_top_bottom", lang))
                    .clicked()
                {
                    if let Ok(idx) = self.job.add_setup(
                        format!("{} ({next_wcs})", tr(lang, "Strona górna", "Top side")),
                        openmill_core::WorkSide::Top,
                        next_wcs,
                        openmill_core::WorkOriginPreset::TopFrontLeft,
                        None,
                    ) {
                        let _ = self.job.activate_setup(idx);
                    }
                }
                if ui
                    .small_button(format!("+ {} ({next_wcs})", tr(lang, "Spód", "Bottom")))
                    .on_hover_text(tip_for("wcs_top_bottom", lang))
                    .clicked()
                {
                    if let Ok(idx) = self.job.add_setup(
                        format!("{} ({next_wcs})", tr(lang, "Strona dolna", "Bottom side")),
                        openmill_core::WorkSide::Bottom,
                        next_wcs,
                        openmill_core::WorkOriginPreset::BottomFrontLeft,
                        Some(openmill_core::FlipAxis::FlipAroundX),
                    ) {
                        let _ = self.job.activate_setup(idx);
                    }
                }
            });
            if should_show_setting(self.ui_mode, UiMode::Expert, has_indexed) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    tier_badge(ui, UiMode::Expert, lang);
                    if ui
                        .small_button(format!("+ {} ({next_wcs})", tr(lang, "Indeks", "Indexed")))
                        .on_hover_text(tip_for("wcs_indexed", lang))
                        .clicked()
                    {
                        if let Ok(idx) = self.job.add_setup(
                            format!("{} ({next_wcs})", tr(lang, "Indeksowane", "Indexed")),
                            openmill_core::WorkSide::Indexed,
                            next_wcs,
                            openmill_core::WorkOriginPreset::TopCenter,
                            None,
                        ) {
                            let _ = self.job.activate_setup(idx);
                        }
                    }
                });
            }
        });
    }

    fn apply_relief_model(&mut self, hf: Heightfield, sculpted: bool) -> anyhow::Result<()> {
        if !sculpted {
            self.relief_history.clear();
        }
        let (min_z, _) = hf.z_range();
        let base_z = if sculpted {
            self.model.as_ref().map_or(min_z - 5.0, |model| {
                f64::from(model.aabb.mins.z).min(min_z - 0.001)
            })
        } else {
            min_z - 5.0
        };
        let mesh = hf.to_tri_mesh(base_z)?;
        let bytes = crate::stl_export::mesh_to_binary_stl(&mesh)?;
        let blob = crate::bundle::ModelBlob {
            filename: "relief.stl".into(),
            ext: "stl".into(),
            bytes,
        };
        let model = WorkpieceModel::new(mesh, self.resolved_stock_shape());
        self.install_model(blob, model, std::path::Path::new("relief.stl"), !sculpted)?;
        self.job.model_is_sculpted = sculpted;
        self.active_heightfield = Some(hf);
        self.sculpt_mode = self.active_tab == AppTab::Sculpt;
        Ok(())
    }

    pub(super) fn handle_face_pick(&mut self, click_pos: egui::Pos2, rect: egui::Rect, inspect: bool) {
        let Some(model) = self.model.as_ref() else {
            self.log.push(tr(self.lang, "Wskazanie ściany: brak załadowanego modelu.", "Pick face: no model loaded.").into());
            return;
        };
        let px = click_pos.x - rect.left();
        let py = click_pos.y - rect.top();
        let (origin, dir) = self
            .camera
            .ray_from_screen(px, py, rect.width(), rect.height());
        if inspect && !model.step_faces.is_empty() {
            let Some(face) = model.pick_step_face(origin, dir) else {
                if let Some(vp) = &mut self.viewport { vp.clear_pick(); }
                self.log.push(tr(self.lang, "Nie wskazano ściany STEP.", "No STEP face hit.").into());
                return;
            };
            let solid = face.solid.map_or_else(|| "—".into(), |id| id.to_string());
            let mut extra = String::new();
            if let Some(r) = face.radius_mm {
                extra.push_str(&format!(" · Ø{:.2} mm", r * 2.0));
            }
            if let Some(a) = face.area_mm2 {
                extra.push_str(&format!(" · {a:.2} mm²"));
            }
            self.log.push(format!("STEP · {} {solid} · {} {} · {} · {} {}{extra}",
                tr(self.lang, "Bryła", "Solid"), tr(self.lang, "Ściana", "Face"), face.id,
                face.surface, face.triangles.len(), tr(self.lang, "trójkątów", "triangles")));
            if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
                let tris: Vec<_> = model.mesh.indices()[face.triangles.clone()].iter()
                    .map(|tri| tri.map(|i| model.mesh.vertices()[i as usize])).collect();
                vp.upload_pick_triangles(&rs.device, &tris);
            }
            return;
        }
        let Some(pick) = pick_face(&model.mesh, origin, dir, 5.0) else {
            self.log.push(tr(self.lang, "Wskazanie ściany: promień nie trafił w siatkę.", "Pick face: ray missed the mesh.").into());
            return;
        };
        let next_id = self.features.iter().map(|f| f.id).max().unwrap_or(0) + 1;
        let feature = pick.to_feature(&model.mesh, next_id);
        self.features.push(feature);

        let tris: Vec<[nalgebra::Point3<f32>; 3]> = pick
            .cluster_tris
            .iter()
            .map(|&t| {
                let tri = model.mesh.indices()[t];
                [
                    model.mesh.vertices()[tri[0] as usize],
                    model.mesh.vertices()[tri[1] as usize],
                    model.mesh.vertices()[tri[2] as usize],
                ]
            })
            .collect();
        if let (Some(_rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
            vp.upload_pick_triangles(&_rs.device, &tris);
        }
    }

    fn section_settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.collapsing(tr(lang, "Ustawienia CAM / STEP", "Settings & STEP"), |ui| {
            let s = &mut self.job.settings;
            ui.horizontal(|ui| {
                setting_label_with_tier(ui, UiMode::Standard, lang, "Safe Z:", tip_for("settings_safe_z", lang));
                ui.add(egui::DragValue::new(&mut s.safe_z).speed(0.5).suffix(" mm"))
                    .on_hover_text(tip_for("settings_safe_z", lang));
                setting_label_with_tier(ui, UiMode::Standard, lang, "Clear:", tip_for("settings_clearance_z", lang));
                ui.add(
                    egui::DragValue::new(&mut s.clearance_z)
                        .speed(0.1)
                        .suffix(" mm"),
                )
                .on_hover_text(tip_for("settings_clearance_z", lang));
            });
            ui.horizontal(|ui| {
                setting_label_with_tier(ui, UiMode::Standard, lang, "Tol:", tip_for("settings_tolerance", lang));
                ui.add(
                    egui::DragValue::new(&mut s.tolerance)
                        .speed(0.001)
                        .suffix(" mm"),
                )
                .on_hover_text(tip_for("settings_tolerance", lang));
                setting_label_with_tier(ui, UiMode::Standard, lang, "STEP:", tip_for("settings_step_deflection", lang));
                ui.add(
                    egui::DragValue::new(&mut s.step_import.linear_deflection)
                        .speed(0.002)
                        .range(0.0005..=2.0)
                        .suffix(" mm"),
                )
                .on_hover_text(tip_for("settings_step_deflection", lang));
            });
            ui.horizontal(|ui| {
                setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Kąt STEP", "STEP angle"), tip_for("settings_step_deflection", lang));
                ui.add(egui::DragValue::new(&mut s.step_import.angular_deflection)
                    .speed(0.005).range(0.001..=std::f64::consts::PI).suffix(" rad"))
                    .on_hover_text(tip_for("settings_step_deflection", lang));
            });
            if should_show_setting(self.ui_mode, UiMode::Advanced, s.step_import.heal_geometry) {
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Advanced, lang);
                    ui.checkbox(
                        &mut s.step_import.heal_geometry,
                        tr(
                            lang,
                            "Napraw geometrię STEP (ShapeFix)",
                            "Heal STEP B-Rep geometry (ShapeFix)",
                        ),
                    )
                    .on_hover_text(tip_for("settings_step_heal_geometry", lang));
                });
            }
            if s.step_import.linear_deflection > s.tolerance {
                ui.label(tr(lang, "Odchyłka siatki STEP przekracza tolerancję CAM. Zmiany dotyczą następnego importu.",
                    "STEP deflection exceeds CAM tolerance. Changes apply to the next import."));
            }
        });
    }
}
