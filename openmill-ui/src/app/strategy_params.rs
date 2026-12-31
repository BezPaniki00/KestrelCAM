//! Per-strategy parameter editors.
//!
//! `show_strategy_params` renders the right-hand-side controls in the
//! operations panel for whichever strategy the selected op is using.
//! `default_params_for` returns a sensible starting `params` JSON when the
//! user changes an op's strategy from the picker.

use eframe::egui;
use openmill_core::*;
use super::theme::{should_show_setting, tier_badge, tier_bar, tier_color, tr, Lang, UiMode, ACCENT_AMBER};
use super::tooltips::{strategy_tip, tip_for};

pub(super) fn default_params_for(strategy: &str) -> serde_json::Value {
    match strategy {
        "2D Profile" => serde_json::to_value(Profile2DParams::default()).unwrap(),
        "2D Pocket" => serde_json::to_value(Pocket2DParams::default()).unwrap(),
        "Outline V-Carve" => serde_json::to_value(OutlineVCarveParams::default()).unwrap(),
        "Projected V-Carve" => serde_json::to_value(ProjectedVCarveParams::default()).unwrap(),
        "Relief Roughing" => serde_json::to_value(ReliefRoughingParams::default()).unwrap(),
        "Relief Finishing" => serde_json::to_value(ReliefFinishingParams::default()).unwrap(),
        "Fluting" => serde_json::to_value(FlutingParams::default()).unwrap(),
        "Chamfer 2D" => serde_json::to_value(Chamfer2DParams::default()).unwrap(),
        "Quick Engrave" => serde_json::to_value(QuickEngraveParams::default()).unwrap(),
        "V-Carve Inlay" => serde_json::to_value(VCarveInlayParams::default()).unwrap(),
        "Profile Inlay" => serde_json::to_value(ProfileInlayParams::default()).unwrap(),
        "Prism Carving" => serde_json::to_value(PrismCarvingParams::default()).unwrap(),
        "Moulding" => serde_json::to_value(MouldingParams::default()).unwrap(),
        "Photo V-Carve" => serde_json::to_value(PhotoVCarveParams::default()).unwrap(),
        "Sketch Carve" => serde_json::to_value(SketchCarveParams::default()).unwrap(),
        "Texture" => serde_json::to_value(TextureParams::default()).unwrap(),
        "Diamond Drag" => serde_json::to_value(DiamondDragParams::default()).unwrap(),
        "Laser Cut / Engrave" => serde_json::to_value(LaserProcessParams::default()).unwrap(),
        "3+2 Indexed" => serde_json::to_value(ThreePlusTwoParams::default()).unwrap(),
        "4+1 Indexed" => serde_json::to_value(FourPlusOneParams::default()).unwrap(),
        "Adaptive Clearing" => serde_json::to_value(AdaptiveClearingParams::default()).unwrap(),
        "Contour Parallel" => serde_json::to_value(ContourParallelParams::default()).unwrap(),
        "Surface Normal 5-Axis" => {
            serde_json::to_value(SurfaceNormal5AxisParams::default()).unwrap()
        }
        "Swarf 5-Axis" => serde_json::to_value(Swarf5AxisParams::default()).unwrap(),
        "Geodesic Parallel" => serde_json::to_value(GeodesicParams::default()).unwrap(),
        "5-Axis Pencil Tracing" => serde_json::to_value(PencilParams::default()).unwrap(),
        "5-Axis Drilling" => serde_json::to_value(DrillingParams::default()).unwrap(),
        "Tapping" => serde_json::to_value(TappingParams::default()).unwrap(),
        "Thread Milling" => serde_json::to_value(ThreadMillingParams::default()).unwrap(),
        "Pocket Clearing" => serde_json::to_value(PocketClearingParams::default()).unwrap(),
        "Simultaneous 4-Axis" => serde_json::to_value(Simultaneous4AxisParams::default()).unwrap(),
        "Simultaneous 5-Axis Roughing" => {
            serde_json::to_value(MultiAxisRoughingParams::default()).unwrap()
        }
        _ => serde_json::Value::Object(Default::default()),
    }
}

pub(super) fn show_strategy_params(
    ui: &mut egui::Ui,
    op: &mut Operation,
    model_aabb: Option<&parry3d::bounding_volume::Aabb>,
    assets: &mut AssetStore,
    tools: &[Tool],
    lang: Lang,
    mode: UiMode,
) {
    let strat_tip = strategy_tip(&op.strategy);
    let strat_tier = strat_tip.tier;
    ui.horizontal_wrapped(|ui| {
        tier_badge(ui, strat_tier, lang);
        ui.strong(strat_tip.label(lang)).on_hover_text(strat_tip.tip(lang));
    });
    if strat_tier > mode {
        ui.colored_label(
            tier_color(strat_tier),
            tr(
                lang,
                "Operacja z wyższej kategorii — zachowana z wczytanego projektu i dostępna do edycji.",
                "Higher-tier operation — preserved from loaded project and editable.",
            ),
        );
    }
    ui.add_space(2.0);

    // Deserialize, show editors, serialize back on change.
    match op.strategy.as_str() {
        "2D Profile" => {
            let Some(mut p) = read_params::<Profile2DParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane obiekty wektorowe", "Selected vector objects"),
                p.vector_ids.len()
            ));
            ui.weak(tr(
                lang,
                "Wybierz lub edytuj kontury w zakładce Projekt 2D.",
                "Select or edit 2D contours in the 2D Design tab.",
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Strona profilu", "Profile side"))
                    .selected_text(match p.side {
                        ProfileSide::Outside => tr(lang, "Na zewnątrz", "Outside"),
                        ProfileSide::Inside => tr(lang, "Wewnątrz", "Inside"),
                        ProfileSide::OnLine => tr(lang, "Po linii (otwarte/zamknięte)", "On-Line (open or closed)"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.side, ProfileSide::Outside, tr(lang, "Na zewnątrz", "Outside"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.side, ProfileSide::Inside, tr(lang, "Wewnątrz", "Inside"))
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.side,
                                ProfileSide::OnLine,
                                tr(lang, "Po linii (otwarte/zamknięte)", "On-Line (open or closed)"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom Z rozpoczęcia skrawania.", "Starting Z height for the first pass."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość cięcia", "Cut depth"), tr(lang, "Całkowita głębokość frezowania poniżej Z początkowego.", "Total cut depth below Start Z."), &mut p.cut_depth_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Maksymalne zagłębienie osiowe na jedno przejście.", "Maximum axial depth per pass."), &mut p.step_down_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Długość rampy (0 = pionowo)", "Ramp length (0 = plunge)"), tr(lang, "Długość łagodnego wejścia ukośnego wzdłuż konturu.", "Ramp entry distance along the contour (0 plunges vertically)."), &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit nad materiałem", "Clearance above stock"), tip_for("settings_clearance_z", lang), &mut p.clearance_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance_mm, 0.001, "mm");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Kierunek frezowania", "Cut direction"))
                    .selected_text(match p.cut_direction {
                        CutDirection::Climb => tr(lang, "Współbieżny (Climb)", "Climb"),
                        CutDirection::Conventional => tr(lang, "Przeciwbieżny (Conventional)", "Conventional"),
                        CutDirection::Either => tr(lang, "Dowolny (Either)", "Either"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.cut_direction, CutDirection::Climb, tr(lang, "Współbieżny (Climb)", "Climb"))
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cut_direction,
                                CutDirection::Conventional,
                                tr(lang, "Przeciwbieżny (Conventional)", "Conventional"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(tip_for("cam_cut_direction", lang));
            });
            let mut tabs_enabled = p.tabs.is_some();
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                if ui
                    .checkbox(&mut tabs_enabled, tr(lang, "Mostki utrzymujące (Tabs)", "Holding tabs (bridges)"))
                    .on_hover_text(tr(lang, "Pozostawia cienkie mostki trzymające wycięty detal w arkuszu.", "Leaves thin bridges holding cut parts inside the sheet."))
                    .changed()
                {
                    p.tabs = tabs_enabled.then(TabConfig::default);
                    changed = true;
                }
            });
            if let Some(tabs) = &mut p.tabs {
                let mut count_f = tabs.count as f64;
                if drag_t(ui, UiMode::Standard, lang, tr(lang, "Liczba mostków", "Tab count"), tr(lang, "Liczba mostków na każdym zamkniętym konturze.", "Number of holding tabs per closed contour."), &mut count_f, 1.0, "") {
                    tabs.count = count_f.round().clamp(1.0, 200.0) as usize;
                    changed = true;
                }
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Szerokość mostka", "Tab width"), tr(lang, "Szerokość każdego mostka [mm].", "Width of each holding tab [mm]."), &mut tabs.width_mm, 0.2, "mm");
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wysokość mostka", "Tab height"), tr(lang, "Grubość pozostawionego mostka nad dnem cięcia [mm].", "Remaining bridge thickness above cut floor [mm]."), &mut tabs.height_mm, 0.1, "mm");
                ui.horizontal(|ui| {
                    tier_bar(ui, UiMode::Standard, lang);
                    changed |= ui
                        .checkbox(
                            &mut tabs.three_d_tabs,
                            tr(lang, "Mostki 3D (rampowe)", "3D Ramped Tabs"),
                        )
                        .on_hover_text(tr(
                            lang,
                            "Płynny najazd Z w górę i w dół nad mostkiem (bez pionowego schodka, jak w Aspire).",
                            "Smooth triangular Z ramp over holding tabs instead of vertical steps (Aspire 3D Tabs).",
                        ))
                        .changed();
                });
            }
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "2D Pocket" => {
            let Some(mut p) = read_params::<Pocket2DParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane obiekty wektorowe", "Selected vector objects"),
                p.vector_ids.len()
            ));
            ui.weak(tr(
                lang,
                "Wybiera zamknięte kieszenie 2D z automatycznym omijaniem wysp.",
                "Clears closed 2D regions while protecting islands.",
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Wzór wybierania", "Clearing pattern"))
                    .selected_text(match p.pattern {
                        Pocket2DPattern::Offset => tr(lang, "Koncentryczny (Offset)", "Offset (concentric)"),
                        Pocket2DPattern::Raster => tr(lang, "Równoległy (Raster)", "Raster (parallel)"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(
                                &mut p.pattern,
                                Pocket2DPattern::Offset,
                                tr(lang, "Koncentryczny (Offset)", "Offset (concentric)"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.pattern,
                                Pocket2DPattern::Raster,
                                tr(lang, "Równoległy (Raster)", "Raster (parallel)"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom Z rozpoczęcia wybierania.", "Starting Z height."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość kieszeni", "Cut depth"), tr(lang, "Całkowita głębokość kieszeni.", "Total pocket depth."), &mut p.cut_depth_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Zagłębienie na jedną warstwę Z.", "Axial depth per pass."), &mut p.step_down_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Długość rampy (0 = pionowo)", "Ramp length (0 = plunge)"), tr(lang, "Długość łagodnego wejścia rampowego.", "Ramp entry length (0 = vertical plunge)."), &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok boczny / średnica", "Stepover / diameter"), tr(lang, "Udział średnicy narzędzia między sąsiednimi przejściami.", "Lateral step-over as a fraction of tool diameter."), &mut p.stepover_ratio, 0.02, "");
            if p.pattern == Pocket2DPattern::Raster {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt rastra", "Raster angle"), tr(lang, "Kierunek równoległych linii rastra w stopniach.", "Raster pass orientation in degrees."), &mut p.raster_angle_deg, 1.0, "deg");
            }
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui
                    .checkbox(&mut p.final_profile_pass, tr(lang, "Końcowe przejście po obrysie", "Final profile cleanup pass"))
                    .on_hover_text(tr(lang, "Wygładza ścianki kieszeni jednym czystym przejściem obrysowym.", "Runs a clean perimeter pass around walls and islands."))
                    .changed();
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Kierunek przejść", "Loop direction"))
                    .selected_text(match p.cut_direction {
                        CutDirection::Climb => tr(lang, "Współbieżny (Climb)", "Climb"),
                        CutDirection::Conventional => tr(lang, "Przeciwbieżny (Conventional)", "Conventional"),
                        CutDirection::Either => tr(lang, "Dowolny (Either)", "Either"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.cut_direction, CutDirection::Climb, tr(lang, "Współbieżny (Climb)", "Climb"))
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cut_direction,
                                CutDirection::Conventional,
                                tr(lang, "Przeciwbieżny (Conventional)", "Conventional"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(tip_for("cam_cut_direction", lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit nad materiałem", "Clearance above stock"), tip_for("settings_clearance_z", lang), &mut p.clearance_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Outline V-Carve" => {
            let Some(mut p) = read_params::<OutlineVCarveParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!("{}  {}", tr(lang, "Wybrane obiekty", "Selected objects"), p.vector_ids.len()));
            let flat_tip = tools.iter().find(|t| t.id == op.tool_id).and_then(|tool| {
                if let ToolShape::ChamferMill { tip_diameter, .. } = tool.shape {
                    (tip_diameter > 0.).then_some(tip_diameter)
                } else { None }
            });
            let projected = p.surface_projection.is_some_and(|sp| sp.enabled);
            let mut changed = false;
            if flat_tip.is_some() && !projected || p.allow_partial_outline {
                ui.horizontal(|ui| {
                    tier_bar(ui, UiMode::Standard, lang);
                    changed |= ui.checkbox(&mut p.allow_partial_outline, tr(lang,
                        "Obrabiaj tylko dostępne miejsca", "Cut reachable areas only")).changed();
                });
                if p.allow_partial_outline {
                    ui.colored_label(ACCENT_AMBER, tr(lang,
                        "Wąskie detale mogą pozostać bez obróbki. Sprawdź symulację.",
                        "Narrow details may remain uncut. Check the simulation."));
                } else if let Some(tip) = flat_tip {
                    ui.weak(format!("Ø{tip} mm · {}", tr(lang,
                        "Jeśli końcówka się nie zmieści, operacja zostanie zatrzymana.",
                        "The operation stops if the tip does not fit.")));
                }
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Powierzchnia Z", "Reference plane Z"), tr(lang, "Płaszczyzna odniesienia grawerowania.", "Reference top Z plane."), &mut p.reference_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. głębokość", "Maximum depth"), tr(lang, "Maksymalne zagłębienie freza V w szerokich strefach.", "Maximum V-bit plunge depth."), &mut p.max_depth, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na przejście", "Step-down"), tr(lang, "Maksymalne zejście osiowe w jednym przejściu.", "Maximum axial depth per pass."), &mut p.step_down, 0.1, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit nad materiałem", "Clearance above stock"), tip_for("settings_clearance_z", lang), &mut p.clearance_mm, 0.5, "mm");
            let has_custom_accuracy = (p.tolerance - 0.01).abs() > 1e-6 || (p.sample_step_mm - 0.5).abs() > 1e-6;
            if should_show_setting(mode, UiMode::Advanced, has_custom_accuracy) {
                let mut accuracy = |ui: &mut egui::Ui| {
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("strategy_outline_accuracy", lang), &mut p.tolerance, 0.001, "mm");
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Maks. odstęp próbek", "Maximum sample spacing"),
                        tip_for("strategy_outline_accuracy", lang), &mut p.sample_step_mm, 0.05, "mm");
                };
                if mode == UiMode::Standard {
                    ui.collapsing(tr(lang, "Dokładność obrysu", "Outline accuracy"), accuracy);
                } else {
                    accuracy(ui);
                }
            }
            let mut flat_enabled = p.flat_bottom.is_some();
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                if ui.checkbox(&mut flat_enabled, tr(lang, "Płaskie dno", "Flat bottom"))
                    .on_hover_text(strat_tip.tip(lang))
                    .changed()
                {
                    p.flat_bottom = flat_enabled.then(FlatBottomParams::default);
                    changed = true;
                }
            });
            if let Some(flat) = &mut p.flat_bottom {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość dna", "Flat depth"), tr(lang, "Docelowa głębokość płaskiego dna kieszeni V-Carve.", "Target flat-bottom pocket depth."), &mut flat.depth_mm, 0.1, "mm");
                changed |= drag_t(
                    ui,
                    UiMode::Standard,
                    lang,
                    tr(lang, "Tolerancja dna", "Floor height tolerance"),
                    tr(lang, "Dopuszczalna odchyłka wysokości dna.", "Allowed floor height tolerance."),
                    &mut flat.floor_tolerance_mm,
                    0.001,
                    "mm",
                );
                let eligible: Vec<_> = tools
                    .iter()
                    .filter(|t| t.id != op.tool_id && matches!(t.shape, ToolShape::FlatEnd { .. }))
                    .collect();
                let mut clearing_enabled = flat.clearing.is_some();
                ui.horizontal(|ui| {
                    tier_bar(ui, UiMode::Standard, lang);
                    if ui
                        .add_enabled(
                            !eligible.is_empty() || clearing_enabled,
                            egui::Checkbox::new(
                                &mut clearing_enabled,
                                tr(lang, "Wybierz dno drugim frezem płaskim", "Clear with a second flat end mill"),
                            ),
                        )
                        .changed()
                    {
                        flat.clearing = if clearing_enabled {
                            Some(FlatClearingParams {
                                tool_id: eligible.first().map(|t| t.id).unwrap_or(1),
                                ..Default::default()
                            })
                        } else {
                            None
                        };
                        changed = true;
                    }
                });
                if let Some(clearing) = &mut flat.clearing {
                    egui::ComboBox::from_id_salt("floor_clearing_tool")
                        .selected_text(
                            tools
                                .iter()
                                .find(|t| t.id == clearing.tool_id)
                                .map(|t| format!("T{} {}", t.id, t.name))
                                .unwrap_or_else(|| format!("{} T{}", tr(lang, "Brak", "Missing"), clearing.tool_id)),
                        )
                        .show_ui(ui, |ui| {
                            for tool in &eligible {
                                changed |= ui
                                    .selectable_value(
                                        &mut clearing.tool_id,
                                        tool.id,
                                        format!(
                                            "T{} {} — {} mm",
                                            tool.id,
                                            tool.name,
                                            tool.shape.diameter()
                                        ),
                                    )
                                    .changed();
                            }
                        });
                    changed |= drag_t(
                        ui,
                        UiMode::Standard,
                        lang,
                        tr(lang, "Zejście frezu płaskiego", "Clearing step-down"),
                        tr(lang, "Zejście na warstwę dla frezu wybierającego dno.", "Axial step-down for the flat clearing tool."),
                        &mut clearing.step_down_mm,
                        0.1,
                        "mm",
                    );
                    changed |= drag_t(
                        ui,
                        UiMode::Standard,
                        lang,
                        tr(lang, "Krok / średnica", "Clearing stepover / diameter"),
                        tr(lang, "Stosunek kroku bocznego do średnicy frezu płaskiego.", "Lateral step-over ratio for the clearing tool."),
                        &mut clearing.stepover_ratio,
                        0.01,
                        "",
                    );
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw frezu płaskiego", "Clearing feed"), tip_for("op_feed", lang), &mut clearing.feed_rate, 10., "mm/min");
                    changed |= drag_t(
                        ui,
                        UiMode::Standard,
                        lang,
                        tr(lang, "Posuw wgłębny", "Clearing plunge"),
                        tip_for("op_plunge", lang),
                        &mut clearing.plunge_rate,
                        10.,
                        "mm/min",
                    );
                    changed |= drag_t(
                        ui,
                        UiMode::Standard,
                        lang,
                        tr(lang, "Obroty frezu płaskiego", "Clearing spindle"),
                        tip_for("op_rpm", lang),
                        &mut clearing.spindle_speed,
                        100.,
                        "RPM",
                    );
                    egui::ComboBox::from_id_salt("floor_clearing_coolant")
                        .selected_text(clearing.coolant.label())
                        .show_ui(ui, |ui| {
                            for coolant in [
                                Coolant::None,
                                Coolant::Mist,
                                Coolant::Flood,
                                Coolant::MistFlood,
                                Coolant::Through,
                            ] {
                                changed |= ui
                                    .selectable_value(
                                        &mut clearing.coolant,
                                        coolant,
                                        coolant.label(),
                                    )
                                    .changed();
                            }
                        });
                }
            }
            if let Some(sp) = p.surface_projection.as_mut().filter(|sp| sp.enabled) {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. nachylenie", "Max surface slope"), tip_for("strategy_outline_projection", lang), &mut sp.max_slope_deg, 1.0, "°");
                let angle = |t: &Tool| match t.shape {
                    ToolShape::ChamferMill { taper_angle, .. } => taper_angle,
                    _ => 0.,
                };
                let main_angle = tools.iter().find(|t| t.id == op.tool_id).map_or(0., angle);
                let eligible: Vec<_> = tools.iter().filter(|t| t.id != op.tool_id
                    && matches!(t.shape, ToolShape::ChamferMill { tip_diameter: 0., .. })
                    && angle(t) < main_angle).collect();
                if should_show_setting(mode, UiMode::Advanced, sp.finish.is_some()) {
                    let mut enabled = sp.finish.is_some();
                    ui.horizontal(|ui| {
                        tier_bar(ui, UiMode::Advanced, lang);
                        if ui.add_enabled(enabled || !eligible.is_empty(), egui::Checkbox::new(&mut enabled, tr(lang,
                            "Wykończ resztki drugim frezem V", "Finish residuals with a second V-bit")))
                            .on_hover_text(tip_for("strategy_outline_accuracy", lang))
                            .changed()
                        {
                            sp.finish = if enabled {
                                eligible.first().map(|t| openmill_core::surface::outline_finish::FinishParams {
                                    tool_id: t.id, ..Default::default()
                                })
                            } else { None };
                            changed = true;
                        }
                    });
                    if eligible.is_empty() {
                        ui.weak(tr(lang, "Do wykańczania dodaj ostry frez V o mniejszym kącie.",
                            "Add a narrower sharp V-bit to enable finishing."));
                    }
                }
                if let Some(f) = &mut sp.finish {
                    egui::ComboBox::from_id_salt("projection_finish_tool")
                        .selected_text(eligible.iter().find(|t| t.id == f.tool_id)
                            .map(|t| format!("T{} · {}° · {}", t.id, angle(t), t.name))
                            .unwrap_or_else(|| tr(lang, "Wybierz frez V", "Choose a V-bit").to_string()))
                        .show_ui(ui, |ui| {
                            for t in eligible {
                                changed |= ui.selectable_value(&mut f.tool_id, t.id,
                                    format!("T{} · {}° · {}", t.id, angle(t), t.name)).changed();
                            }
                        });
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Maks. resztka", "Residual limit"), tip_for("strategy_outline_accuracy", lang), &mut sp.residual_warning_mm, 0.005, "mm");
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Odstęp ścieżek", "Finishing stepover"), tip_for("strategy_outline_accuracy", lang), &mut f.stepover_mm, 0.005, "mm");
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Zejście wykańczające", "Finishing step-down"), tip_for("strategy_outline_accuracy", lang), &mut f.step_down_mm, 0.05, "mm");
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Posuw wykańczający", "Finish feed"), tip_for("op_feed", lang), &mut f.feed_rate, 10., "mm/min");
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Posuw wgłębny", "Finish plunge"), tip_for("op_plunge", lang), &mut f.plunge_rate, 10., "mm/min");
                    changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Obroty wykańczające", "Finish spindle"), tip_for("op_rpm", lang), &mut f.spindle_speed, 100., "RPM");
                    egui::ComboBox::from_id_salt("projection_finish_coolant")
                        .selected_text(f.coolant.label()).show_ui(ui, |ui| {
                            for coolant in [Coolant::None, Coolant::Mist, Coolant::Flood, Coolant::MistFlood, Coolant::Through] {
                                changed |= ui.selectable_value(&mut f.coolant, coolant, coolant.label()).changed();
                            }
                        });
                    ui.weak(tr(lang, "Drugi frez pracuje tylko w razie potrzeby. Brak potwierdzenia limitu zatrzyma operację.",
                        "The second bit runs only if needed. Unverified residuals stop the operation."));
                }
                let has_custom_comp = (sp.allowed_gouge_mm - 0.03).abs() > 1e-6
                    || (sp.contact_tolerance_mm - 0.01).abs() > 1e-6
                    || (sp.lift_margin_mm - 0.05).abs() > 1e-6
                    || (sp.residual_warning_mm - 0.1).abs() > 1e-6;
                if should_show_setting(mode, UiMode::Advanced, has_custom_comp) {
                    let mut compensation = |ui: &mut egui::Ui| {
                        changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Dopuszczalne podcięcie", "Allowed gouge"), tip_for("strategy_outline_accuracy", lang), &mut sp.allowed_gouge_mm, 0.002, "mm");
                        changed |= drag_t(
                            ui,
                            UiMode::Advanced,
                            lang,
                            tr(lang, "Tolerancja styku", "Contact tolerance"),
                            tip_for("strategy_outline_accuracy", lang),
                            &mut sp.contact_tolerance_mm,
                            0.001,
                            "mm",
                        );
                        changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Zapas uniesienia", "Lift margin"), tip_for("strategy_outline_accuracy", lang), &mut sp.lift_margin_mm, 0.002, "mm");
                        if sp.finish.is_none() {
                            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Ostrzegaj o resztkach powyżej", "Warn of residual above"), tip_for("strategy_outline_accuracy", lang), &mut sp.residual_warning_mm, 0.005, "mm");
                        }
                    };
                    if mode == UiMode::Standard {
                        ui.collapsing(tr(lang,"Dokładność kompensacji","Compensation accuracy"), compensation);
                    } else {
                        compensation(ui);
                    }
                }
            }
            if changed {
                op.params = serde_json::to_value(p).unwrap();
            }
        }
        "Chamfer 2D" => {
            let Some(mut p) = read_params::<Chamfer2DParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane kontury", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Strona fazowania", "Chamfer side"))
                    .selected_text(match p.side {
                        ProfileSide::Outside => tr(lang, "Na zewnątrz", "Outside"),
                        ProfileSide::Inside => tr(lang, "Wewnątrz", "Inside"),
                        ProfileSide::OnLine => tr(lang, "Po linii", "On-Line"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.side, ProfileSide::Outside, tr(lang, "Na zewnątrz", "Outside"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.side, ProfileSide::Inside, tr(lang, "Wewnątrz", "Inside"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.side, ProfileSide::OnLine, tr(lang, "Po linii", "On-Line"))
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom górnej krawędzi fazowanej.", "Top Z height of the chamfered edge."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Szerokość fazy", "Chamfer width"), tr(lang, "Szerokość ścięcia fazy mierzona w płaszczyźnie XY.", "Horizontal chamfer width in XY."), &mut p.chamfer_width_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odsunięcie od czubka", "Tip clearance"), tr(lang, "Dodatkowe zagłębienie czubka freza poza krawędź fazy.", "Extra tip clearance below the chamfer edge."), &mut p.tip_clearance_mm, 0.05, "mm");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Kierunek", "Cut direction"))
                    .selected_text(match p.cut_direction {
                        CutDirection::Climb => tr(lang, "Współbieżny (Climb)", "Climb"),
                        CutDirection::Conventional => tr(lang, "Przeciwbieżny (Conventional)", "Conventional"),
                        CutDirection::Either => tr(lang, "Dowolny (Either)", "Either"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.cut_direction, CutDirection::Climb, tr(lang, "Współbieżny (Climb)", "Climb"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.cut_direction, CutDirection::Conventional, tr(lang, "Przeciwbieżny (Conventional)", "Conventional"))
                            .changed();
                    })
                    .response
                    .on_hover_text(tip_for("cam_cut_direction", lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit nad materiałem", "Clearance above stock"), tip_for("settings_clearance_z", lang), &mut p.clearance_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Quick Engrave" => {
            let Some(mut p) = read_params::<QuickEngraveParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane kontury", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Wzór", "Pattern"))
                    .selected_text(match p.pattern {
                        QuickEngravePattern::Outline => tr(lang, "Obrys (Outline)", "Outline"),
                        QuickEngravePattern::Fill => tr(lang, "Wypełnienie (Fill)", "Fill"),
                        QuickEngravePattern::CrossHatch => tr(lang, "Kreskowanie krzyżowe", "CrossHatch"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.pattern, QuickEngravePattern::Outline, tr(lang, "Obrys (Outline)", "Outline"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, QuickEngravePattern::Fill, tr(lang, "Wypełnienie (Fill)", "Fill"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, QuickEngravePattern::CrossHatch, tr(lang, "Kreskowanie krzyżowe", "CrossHatch"))
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom Z grawerowanej powierzchni.", "Engraving surface Z height."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość", "Depth"), tr(lang, "Głębokość trasowania poniżej Z początkowego.", "Engraving depth below Start Z."), &mut p.depth_mm, 0.05, "mm");
            if p.pattern != QuickEngravePattern::Outline {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odstęp kreskowania", "Hatch stepover"), tr(lang, "Odstęp między liniami wypełnienia.", "Spacing between hatch fill lines."), &mut p.stepover_mm, 0.05, "mm");
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt kreskowania", "Hatch angle"), tr(lang, "Kąt kierunkowy linii kreskowania.", "Angle of fill hatch lines."), &mut p.angle_deg, 1.0, "°");
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit", "Clearance"), tip_for("settings_clearance_z", lang), &mut p.clearance_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Profile Inlay" => {
            let Some(mut p) = read_params::<ProfileInlayParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane kontury", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Część intarsji", "Inlay part"))
                    .selected_text(match p.part {
                        InlayPart::FemaleSocket => tr(lang, "Gniazdo (Female)", "Female socket"),
                        InlayPart::MalePlug => tr(lang, "Wkładka (Male)", "Male plug"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(
                                &mut p.part,
                                InlayPart::FemaleSocket,
                                tr(lang, "Gniazdo (Female)", "Female socket"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.part,
                                InlayPart::MalePlug,
                                tr(lang, "Wkładka (Male)", "Male plug"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom powierzchni bazowej.", "Top Z height."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość", "Cut depth"), tr(lang, "Głębokość gniazda lub wysokość wkładki.", "Pocket depth or plug cut depth."), &mut p.cut_depth_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Zagłębienie na jedną warstwę.", "Axial step-down per pass."), &mut p.step_down_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Luz pasowania", "Fit clearance"), tr(lang, "Luz montażowy na klej między gniazdem a wkładką.", "Glue-fit clearance between socket and plug."), &mut p.clearance_mm, 0.02, "mm");
            if p.part == InlayPart::FemaleSocket {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok boczny / średnica", "Stepover / diameter"), tr(lang, "Krok boczny wybierania gniazda.", "Stepover fraction for socket clearing."), &mut p.stepover_ratio, 0.02, "");
            } else {
                let mut use_tabs = p.tabs.is_some();
                ui.horizontal(|ui| {
                    tier_bar(ui, UiMode::Standard, lang);
                    if ui.checkbox(&mut use_tabs, tr(lang, "Mostki (Tabs)", "Holding tabs")).changed() {
                        p.tabs = use_tabs.then_some(TabConfig::default());
                        changed = true;
                    }
                });
                if let Some(tabs) = &mut p.tabs {
                    let mut count_f = tabs.count as f64;
                    if drag_t(ui, UiMode::Standard, lang, tr(lang, "Liczba mostków", "Tab count"), tr(lang, "Liczba mostków trzymających wkładkę.", "Number of holding tabs on plug."), &mut count_f, 1.0, "") {
                        tabs.count = count_f.round().clamp(1.0, 200.0) as usize;
                        changed = true;
                    }
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Szerokość mostka", "Tab width"), tr(lang, "Szerokość mostka [mm].", "Tab width [mm]."), &mut tabs.width_mm, 0.2, "mm");
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wysokość mostka", "Tab height"), tr(lang, "Wysokość mostka [mm].", "Tab height [mm]."), &mut tabs.height_mm, 0.1, "mm");
                }
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10., "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit nad materiałem", "Clearance above stock"), tip_for("settings_clearance_z", lang), &mut p.clearance_z_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Relief Roughing" => {
            let Some(mut p) = read_params::<ReliefRoughingParams>(ui, &op.params, lang) else {
                return;
            };
            ui.weak(tr(
                lang,
                "Zgrubna obróbka warstwowa komponentów reliefu 3D lub górnej powierzchni modelu.",
                "Z-level / 3D Raster roughing across Job 3D Relief components (or loaded mesh top).",
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_id_salt("relief_roughing_pattern")
                    .selected_text(match p.pattern {
                        ReliefRoughingPattern::ZLevelOffset => tr(lang, "Warstwy Z-Offset (wydajny)", "Z-Level Offset (efficient)"),
                        ReliefRoughingPattern::ThreeDRaster => tr(lang, "3D Raster (po modelu)", "3D Raster (model draped)"),
                        ReliefRoughingPattern::SmartRaster => tr(lang, "Inteligentny raster (przycięty)", "Smart Raster (trimmed)"),
                        ReliefRoughingPattern::LegacyRaster => tr(lang, "Klasyczny raster (zygzak)", "Legacy Raster (zigzag)"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(
                                &mut p.pattern,
                                ReliefRoughingPattern::ZLevelOffset,
                                tr(lang, "Warstwy Z-Offset (wydajny)", "Z-Level Offset (efficient)"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.pattern,
                                ReliefRoughingPattern::ThreeDRaster,
                                tr(lang, "3D Raster (po modelu)", "3D Raster (model draped)"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.pattern,
                                ReliefRoughingPattern::SmartRaster,
                                tr(lang, "Inteligentny raster (przycięty)", "Smart Raster (trimmed)"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.pattern,
                                ReliefRoughingPattern::LegacyRaster,
                                tr(lang, "Klasyczny raster (zygzak)", "Legacy Raster (zigzag)"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_id_salt("relief_roughing_boundary")
                    .selected_text(match p.boundary_mode {
                        ReliefBoundaryMode::MaterialBoundary => tr(lang, "Granica: Półfabrykat", "Limit: Material"),
                        ReliefBoundaryMode::ModelBoundary => tr(lang, "Granica: Obrys modelu", "Limit: Model"),
                        ReliefBoundaryMode::SelectedVectors => tr(lang, "Granica: Wektory", "Limit: Vectors"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut p.boundary_mode, ReliefBoundaryMode::MaterialBoundary, tr(lang, "Półfabrykat (Material)", "Material Boundary")).changed();
                        changed |= ui.selectable_value(&mut p.boundary_mode, ReliefBoundaryMode::ModelBoundary, tr(lang, "Obrys modelu (Model)", "Model Boundary")).changed();
                        changed |= ui.selectable_value(&mut p.boundary_mode, ReliefBoundaryMode::SelectedVectors, tr(lang, "Wybrane wektory (Vectors)", "Selected Vectors")).changed();
                    });
            });
            if p.boundary_mode == ReliefBoundaryMode::SelectedVectors {
                ui.weak(format!(
                    "{}: {}",
                    tr(lang, "Kontury granicy", "Boundary vectors"),
                    p.boundary_vector_ids.len()
                ));
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odsunięcie granicy", "Boundary offset"), tr(lang, "Rozszerzenie (+) lub zwężenie (−) granicy obróbki [mm].", "Expand (+) or inset (−) machining limit boundary [mm]."), &mut p.boundary_offset_mm, 0.2, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Odstęp boczny przejść zgrubnych [mm].", "Lateral step-over distance [mm]."), &mut p.step_over, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Grubość warstwy Z.", "Axial depth per level."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Długość rampy", "Ramp length"), tr(lang, "Długość łagodnego zejścia w materiał.", "Ramp entry length."), &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt rastra", "Raster angle"), tr(lang, "Kierunek linii rastra w stopniach.", "Raster pass direction in degrees."), &mut p.raster_angle_deg, 1.0, "deg");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok próbkowania", "Sample step"), tr(lang, "Odstęp próbkowania siatki wysokości.", "Heightfield sampling interval."), &mut p.sample_step_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Bezpieczne Z", "Safe Z"), tip_for("settings_safe_z", lang), &mut p.safe_z, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Relief Finishing" => {
            let Some(mut p) = read_params::<ReliefFinishingParams>(ui, &op.params, lang) else {
                return;
            };
            ui.weak(tr(
                lang,
                "Wykańczanie Raster / Offset / Rest Machining (jak w Vectric Aspire).",
                "Raster / Concentric Offset / Rest Machining finishing (Vectric Aspire parity).",
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_id_salt("relief_finish_strategy")
                    .selected_text(match p.strategy {
                        ReliefFinishStrategy::Raster => tr(lang, "Strategia: Raster", "Strategy: Raster"),
                        ReliefFinishStrategy::OffsetClimb => tr(lang, "Strategia: Offset (Współbieżny)", "Strategy: Offset (Climb)"),
                        ReliefFinishStrategy::OffsetConventional => tr(lang, "Strategia: Offset (Przeciwbieżny)", "Strategy: Offset (Conventional)"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut p.strategy, ReliefFinishStrategy::Raster, tr(lang, "Raster", "Raster")).changed();
                        changed |= ui.selectable_value(&mut p.strategy, ReliefFinishStrategy::OffsetClimb, tr(lang, "Offset (Współbieżny / Climb)", "Offset (Climb)")).changed();
                        changed |= ui.selectable_value(&mut p.strategy, ReliefFinishStrategy::OffsetConventional, tr(lang, "Offset (Przeciwbieżny / Conv.)", "Offset (Conventional)")).changed();
                    });
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_id_salt("relief_finish_boundary")
                    .selected_text(match p.boundary_mode {
                        ReliefBoundaryMode::MaterialBoundary => tr(lang, "Granica: Półfabrykat", "Limit: Material"),
                        ReliefBoundaryMode::ModelBoundary => tr(lang, "Granica: Obrys modelu", "Limit: Model"),
                        ReliefBoundaryMode::SelectedVectors => tr(lang, "Granica: Wektory", "Limit: Vectors"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut p.boundary_mode, ReliefBoundaryMode::MaterialBoundary, tr(lang, "Półfabrykat (Material)", "Material Boundary")).changed();
                        changed |= ui.selectable_value(&mut p.boundary_mode, ReliefBoundaryMode::ModelBoundary, tr(lang, "Obrys modelu (Model)", "Model Boundary")).changed();
                        changed |= ui.selectable_value(&mut p.boundary_mode, ReliefBoundaryMode::SelectedVectors, tr(lang, "Wybrane wektory (Vectors)", "Selected Vectors")).changed();
                    });
            });
            if p.boundary_mode == ReliefBoundaryMode::SelectedVectors {
                ui.weak(format!(
                    "{}: {}",
                    tr(lang, "Kontury granicy", "Boundary vectors"),
                    p.boundary_vector_ids.len()
                ));
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odsunięcie granicy", "Boundary offset"), tr(lang, "Rozszerzenie (+) lub zwężenie (−) granicy obróbki [mm].", "Expand (+) or inset (−) machining limit boundary [mm]."), &mut p.boundary_offset_mm, 0.2, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Odstęp pomiędzy liniami wykańczającymi [mm].", "Lateral finishing step-over [mm]."), &mut p.step_over, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wycofanie na kroku", "Stepover retract"), tr(lang, "Dodatkowe uniesienie Z podczas przejścia bocznego między liniami/pierścieniami.", "Extra Z lift on lateral stepover transitions between rows/rings."), &mut p.stepover_retract_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.02, "mm");
            if p.strategy == ReliefFinishStrategy::Raster {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt rastra", "Raster angle"), tr(lang, "Kierunek głównego rastra.", "Primary raster pass angle."), &mut p.raster_angle_deg, 1.0, "deg");
                ui.horizontal(|ui| {
                    tier_bar(ui, UiMode::Standard, lang);
                    changed |= ui
                        .checkbox(&mut p.one_way_raster, tr(lang, "Raster jednokierunkowy", "One-way raster"))
                        .on_hover_text(tr(lang, "Prowadzi każde przejście w tym samym kierunku z wycofaniem na Safe Z.", "Cuts every raster row in the same direction with rapid retract."))
                        .changed();
                });
                ui.horizontal(|ui| {
                    tier_bar(ui, UiMode::Standard, lang);
                    changed |= ui
                        .checkbox(&mut p.cross_hatch, tr(lang, "Drugie przejście krzyżowe (90°)", "Cross-hatch second pass"))
                        .on_hover_text(tr(lang, "Dodaje drugie przejście wykańczające prostopadle do pierwszego.", "Adds a perpendicular second finishing pass."))
                        .changed();
                });
            }
            ui.separator();
            ui.strong(tr(lang, "Obróbka resztek (Rest Machining)", "Rest Machining"));
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                let prev_label = p
                    .rest_previous_tool_id
                    .and_then(|id| tools.iter().find(|t| t.id == id))
                    .map(|t| format!("T{} {}", t.id, t.name))
                    .unwrap_or_else(|| tr(lang, "(Brak — cały obszar)", "(None — full area)").to_string());
                egui::ComboBox::from_id_salt("relief_rest_prev_tool")
                    .selected_text(prev_label)
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.rest_previous_tool_id, None, tr(lang, "(Brak — cały obszar)", "(None — full area)"))
                            .changed();
                        for t in tools {
                            changed |= ui
                                .selectable_value(&mut p.rest_previous_tool_id, Some(t.id), format!("T{} {}", t.id, t.name))
                                .changed();
                        }
                    });
            });
            if p.rest_previous_tool_id.is_some() {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Próg resztek", "Rest threshold"), tr(lang, "Minimalna grubość pozostawionego materiału przez większy frez [mm].", "Minimum leftover thickness from the larger previous tool [mm]."), &mut p.rest_threshold_mm, 0.01, "mm");
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Margines przejścia", "Rest margin"), tr(lang, "Rozszerzenie obszaru doobróbki wokół wykrytych resztek [mm].", "Overlap margin around detected residual zones [mm]."), &mut p.rest_margin_mm, 0.1, "mm");
            }
            ui.separator();
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok próbkowania", "Sample step"), tr(lang, "Rozdzielczość próbkowania wzdłuż linii.", "Sampling step along each pass."), &mut p.sample_step_mm, 0.02, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Bezpieczne Z", "Safe Z"), tip_for("settings_safe_z", lang), &mut p.safe_z, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Texture" => {
            let Some(mut p) = read_params::<TextureParams>(ui, &op.params, lang) else {
                return;
            };
            ui.weak(tr(
                lang,
                "Proceduralna tekstura ręcznego dłutowania (Aspire Texture Toolpath).",
                "Procedural hand-carved gouge texture (Aspire Texture Toolpath).",
            ));
            ui.label(format!(
                "{}: {}",
                tr(lang, "Kontury granicy (0 = cały stock)", "Boundary vectors (0 = full stock)"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Powierzchnia Z", "Surface Z"), tr(lang, "Poziom górnej powierzchni materiału.", "Top material surface Z."), &mut p.surface_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. głębokość", "Max cut depth"), tr(lang, "Maksymalna głębokość pojedynczego żłobka.", "Maximum depth of each gouge stroke."), &mut p.max_cut_depth_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Min. udział głębokości", "Min depth ratio"), tr(lang, "Minimalny stosunek głębokości (0.1..1.0).", "Minimum depth ratio (0.1..1.0)."), &mut p.min_depth_ratio, 0.05, "");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. długość ruchu", "Max cut length"), tr(lang, "Maksymalna długość pojedynczego śladu.", "Maximum stroke length."), &mut p.max_cut_length_mm, 1.0, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Min. udział długości", "Min length ratio"), tr(lang, "Minimalny stosunek długości (0.2..1.0).", "Minimum length ratio (0.2..1.0)."), &mut p.min_length_ratio, 0.05, "");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. zachodzenie", "Max overlap"), tr(lang, "Maksymalne zachodzenie śladów (%).", "Maximum stroke overlap (%)."), &mut p.max_overlap_pct, 2.0, "%");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Bazowy odstęp między rzędami tekstury.", "Base row spacing."), &mut p.step_over_mm, 0.2, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zmienność kroku", "Step-over variation"), tr(lang, "Losowe odchylenie odstępu rzędów (%).", "Random variation in row spacing (%)."), &mut p.step_over_variation_pct, 2.0, "%");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt tekstury", "Texture angle"), tr(lang, "Obrót kierunku śladów.", "Stroke orientation angle."), &mut p.angle_deg, 1.0, "deg");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odsunięcie granicy", "Boundary offset"), tr(lang, "Rozszerzenie (+) lub zwężenie (−) granicy.", "Expand (+) or inset (−) boundary."), &mut p.boundary_offset_mm, 0.2, "mm");
            let mut seed_f = p.seed as f64;
            if drag_t(ui, UiMode::Standard, lang, tr(lang, "Ziarno losowe (Seed)", "Random seed"), tr(lang, "Zapewnia powtarzalność wzoru.", "Deterministic pattern seed."), &mut seed_f, 1.0, "") {
                p.seed = seed_f.max(0.0).round() as u64;
                changed = true;
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Bezpieczne Z", "Safe Z"), tip_for("settings_safe_z", lang), &mut p.safe_z, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Fluting" => {
            let Some(mut p) = read_params::<FlutingParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane obiekty wektorowe", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Tryb rampy", "Ramp mode"))
                    .selected_text(match p.ramp_mode {
                        FluteRampMode::RampAtStart => tr(lang, "Rampa na początku", "Ramp at start"),
                        FluteRampMode::RampAtStartAndEnd => tr(lang, "Rampa na początku i końcu", "Ramp at start & end"),
                        FluteRampMode::FullLengthRamp => tr(lang, "Rampa na całej długości", "Full-length ramp"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.ramp_mode, FluteRampMode::RampAtStart, tr(lang, "Rampa na początku", "Ramp at start"))
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.ramp_mode,
                                FluteRampMode::RampAtStartAndEnd,
                                tr(lang, "Rampa na początku i końcu", "Ramp at start & end"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.ramp_mode,
                                FluteRampMode::FullLengthRamp,
                                tr(lang, "Rampa na całej długości", "Full-length ramp"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Kształt rampy", "Ramp shape"))
                    .selected_text(match p.ramp_type {
                        FluteRampType::Linear => tr(lang, "Liniowa", "Linear"),
                        FluteRampType::SmoothCosine => tr(lang, "Gładka kosinusowa", "Smooth cosine"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.ramp_type, FluteRampType::Linear, tr(lang, "Liniowa", "Linear"))
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.ramp_type,
                                FluteRampType::SmoothCosine,
                                tr(lang, "Gładka kosinusowa", "Smooth cosine"),
                            )
                            .changed();
                    });
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom powierzchni startowej.", "Starting surface Z."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość żłobka", "Flute depth"), tr(lang, "Maksymalna głębokość rowka.", "Maximum flute depth."), &mut p.flute_depth_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Zejście na przejście.", "Axial step-down."), &mut p.step_down_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Długość rampy", "Ramp length"), tr(lang, "Odcinek przejścia od 0 do pełnej głębokości.", "Distance over which flute ramps down."), &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "V-Carve Inlay" => {
            let Some(mut p) = read_params::<VCarveInlayParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane obiekty wektorowe", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Część intarsji", "Inlay part"))
                    .selected_text(match p.part {
                        InlayPart::FemaleSocket => tr(lang, "Gniazdo (Female)", "Female Socket"),
                        InlayPart::MalePlug => tr(lang, "Wkładka (Male, odbita)", "Male Plug (mirrored)"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(
                                &mut p.part,
                                InlayPart::FemaleSocket,
                                tr(lang, "Gniazdo (Female)", "Female Socket"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.part,
                                InlayPart::MalePlug,
                                tr(lang, "Wkładka (Male, odbita)", "Male Plug (mirrored)"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom górnej powierzchni.", "Starting Z height."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość zazębienia", "Inlay engagement depth"), tr(lang, "Głębokość styku stożkowego między wkładką a gniazdem.", "Tapered mating depth between plug and socket."), &mut p.inlay_depth_mm, 0.1, "mm");
            if p.part == InlayPart::FemaleSocket {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Szczelina na klej", "Glue gap"), tr(lang, "Dodatkowe pogłębienie dna gniazda na nadmiar kleju.", "Extra socket bottom depth for glue reservoir."), &mut p.glue_gap_mm, 0.1, "mm");
            } else {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Szczelina pod płytką bazową", "Surface clearance gap"), tr(lang, "Odstęp między licem gniazda a płytą nośną wkładki.", "Clearance gap under the plug carrier plate."), &mut p.surface_gap_mm, 0.1, "mm");
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Margines nośnika wkładki", "Plug carrier margin"), tr(lang, "Szerokość obwiedni wybieranej wokół wypukłej wkładki.", "Perimeter pocket margin cleared around the male plug."), &mut p.plug_margin_mm, 0.5, "mm");
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na przejście", "Step-down"), tr(lang, "Maksymalne zagłębienie na przejście.", "Axial step-down per pass."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Prism Carving" => {
            let Some(mut p) = read_params::<PrismCarvingParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane obiekty wektorowe", "Selected vector objects"),
                p.vector_ids.len()
            ));
            ui.weak(tr(
                lang,
                "Zewnętrzne przejścia frezem V tworzące wypukłe pryzmatyczne liternictwo.",
                "Outward V-bit passes creating raised prism lettering.",
            ));
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Z początkowe", "Start Z"), tr(lang, "Poziom wierzchołka pryzmatu.", "Top Z of the raised prism."), &mut p.start_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość pryzmatu", "Prism depth"), tr(lang, "Całkowita wysokość wypukłego fazowania.", "Total height of the prism bevel."), &mut p.prism_depth_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Zejście osiowe na jedno przejście.", "Axial step-down per pass."), &mut p.step_down_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit", "Clearance"), tip_for("settings_clearance_z", lang), &mut p.clearance_mm, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Moulding" => {
            let Some(mut p) = read_params::<MouldingParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {} | {}: {}",
                tr(lang, "Prowadnice", "Drive rails"),
                p.vector_ids.len(),
                tr(lang, "Punkty profilu", "Profile pts"),
                p.profile_rz.len()
            ));
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Odstęp przejść wzdłuż profilu przekroju.", "Step-over along the moulding profile."), &mut p.step_over_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok próbkowania", "Sample step"), tr(lang, "Odstęp punktów wzdłuż prowadnicy.", "Sampling step along drive rail."), &mut p.sample_step_mm, 0.1, "mm");
            let mut flip = p.side_sign < 0.0;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                if ui.checkbox(&mut flip, tr(lang, "Przeciągnij po przeciwnej stronie szyny", "Sweep opposite rail side")).changed() {
                    p.side_sign = if flip { -1.0 } else { 1.0 };
                    changed = true;
                }
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge feed"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Bezpieczne Z", "Safe Z"), tip_for("settings_safe_z", lang), &mut p.safe_z, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Photo V-Carve" => {
            let Some(mut p) = read_params::<PhotoVCarveParams>(ui, &op.params, lang) else { return; };
            ui.weak(tr(lang, "Jasność obrazu steruje głębokością równoległych rowków.",
                "Brightness controls the depth of parallel grooves."));
            let (mut changed, fit) = bitmap_source(ui, lang, assets, op, &mut p.image_asset_id,
                &mut p.image, model_aabb, 0.);
            if let Some((origin, w, h)) = fit {
                p.origin = origin;
                p.width_mm = w;
                p.height_mm = h;
            }
            changed |= bitmap_position(ui, lang, &mut p.origin, &mut p.width_mm);
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wysokość", "Height"), tr(lang, "Wysokość obrazu na materiale.", "Image height on workpiece."), &mut p.height_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt linii", "Line angle"), tr(lang, "Kąt ukośnych rowków grawerujących.", "Groove angle in degrees."), &mut p.line_angle_deg, 1., "°");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odstęp linii", "Line spacing"), tr(lang, "Odstęp pomiędzy sąsiednimi rowkami.", "Spacing between parallel grooves."), &mut p.line_spacing_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok próbkowania", "Sample step"), tr(lang, "Rozdzielczość próbkowania jasności wzdłuż linii.", "Luminance sampling step along each groove."), &mut p.sample_step_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Min. głębokość", "Min depth"), tr(lang, "Głębokość cięcia dla najjaśniejszych pikseli.", "Minimum groove depth for brightest pixels."), &mut p.min_depth_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. głębokość", "Max depth"), tr(lang, "Głębokość cięcia dla najciemniejszych pikseli.", "Maximum groove depth for darkest pixels."), &mut p.max_depth_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Powierzchnia Z", "Start Z"), tr(lang, "Poziom powierzchni materiału.", "Material top Z."), &mut p.start_z, 0.1, "mm");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui.checkbox(&mut p.invert, tr(lang, "Odwróć jasność", "Invert brightness")).changed();
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Bezpieczne Z", "Safe Z"), tip_for("settings_safe_z", lang), &mut p.safe_z, 0.1, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            if changed { op.params = serde_json::to_value(&p).unwrap(); }
        }
        "Sketch Carve" => {
            let Some(mut p) = read_params::<SketchCarveParams>(ui, &op.params, lang) else { return; };
            ui.weak(tr(lang, "Kontury powstają na granicach kontrastu. Cienie wypełnia kreskowanie.",
                "Contrast defines edges. Hatching fills shadows."));
            let (mut changed, fit) = bitmap_source(ui, lang, assets, op, &mut p.image_asset_id,
                &mut p.image, model_aabb, 0.);
            if let Some((origin, w, _)) = fit {
                p.origin = origin;
                p.width_mm = w;
                p.height_mm = None;
            }
            changed |= bitmap_position(ui, lang, &mut p.origin, &mut p.width_mm);
            if let Some(h) = &mut p.height_mm {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wysokość", "Height"), tr(lang, "Wysokość obszaru szkicu.", "Sketch height."), h, 0.1, "mm");
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Powierzchnia Z", "Surface Z"), tr(lang, "Poziom powierzchni materiału.", "Surface Z height."), &mut p.surface_z, 0.1, "mm");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui.add(egui::Slider::new(&mut p.edge_threshold, 0.05..=0.95)
                    .text(tr(lang, "Próg krawędzi", "Edge threshold"))).changed();
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość konturu", "Edge depth"), tr(lang, "Głębokość rysowania krawędzi.", "Depth of detected edge strokes."), &mut p.edge_depth_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odstęp kresek", "Hatch spacing"), tr(lang, "Odstęp linii kreskujących cienie.", "Spacing between shadow hatch lines."), &mut p.hatch_spacing_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość kresek", "Hatch depth"), tr(lang, "Głębokość linii wypełnienia cieni.", "Depth of shadow hatch strokes."), &mut p.hatch_depth_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt kresek", "Hatch angle"), tr(lang, "Kąt linii kreskowania.", "Hatch line angle."), &mut p.crosshatch_angle_deg, 1., "°");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui.add(egui::Slider::new(&mut p.darkness_threshold, 0.0..=1.0)
                    .text(tr(lang, "Próg cieni", "Shadow threshold"))).changed();
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui.checkbox(&mut p.crosshatch, tr(lang, "Kreskowanie krzyżowe", "Crosshatch")).changed();
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Bezpieczne Z", "Safe Z"), tip_for("settings_safe_z", lang), &mut p.safe_z, 0.1, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            if changed { op.params = serde_json::to_value(&p).unwrap(); }
        }
        "Diamond Drag" => {
            let Some(mut p) = read_params::<DiamondDragParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane obiekty wektorowe", "Selected vector objects"),
                p.vector_ids.len()
            ));
            ui.weak(tr(
                lang,
                "Pracuje z wyłączonym wrzecionem (S0); głębokość zadaje ugięcie sprężyny.",
                "Runs with spindle stopped (S0); depth sets spring preload compression.",
            ));
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Powierzchnia Z", "Surface Z"), tr(lang, "Poziom grawerowanej powierzchni.", "Engraving surface Z."), &mut p.surface_z, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Docisk sprężyny", "Spring preload"), tip_for("tool_spring_preload_mm", lang), &mut p.spring_compression_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Bezpieczne Z", "Safe Z"), tip_for("settings_safe_z", lang), &mut p.safe_z, 0.5, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 25.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw zagłębiania", "Plunge rate"), tip_for("op_plunge", lang), &mut p.plunge_rate, 10.0, "mm/min");
            let mut lift = p.corner_lift_angle_deg.is_some();
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                if ui.checkbox(&mut lift, tr(lang, "Unieś w ostrych narożach", "Corner lift on sharp turns")).changed() {
                    p.corner_lift_angle_deg = if lift { Some(45.0) } else { None };
                    changed = true;
                }
            });
            if let Some(ref mut ang) = p.corner_lift_angle_deg {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Próg kąta uniesienia", "Lift angle threshold"), tr(lang, "Minimalny kąt załamania wywołujący uniesienie rylca.", "Minimum corner turn angle triggering tool lift."), ang, 1.0, "deg");
            }
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Laser Cut / Engrave" => {
            let Some(mut p) = read_params::<LaserProcessParams>(ui, &op.params, lang) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane obiekty wektorowe", "Selected vector objects"),
                p.vector_ids.len()
            ));
            ui.weak(tr(
                lang,
                "Generuje kod dla GRBL i LinuxCNC (M4 S0 / słowo S / M5).",
                "Posts to GRBL and LinuxCNC (M4 S0 / S-word / M5).",
            ));
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                egui::ComboBox::from_label(tr(lang, "Tryb lasera", "Laser mode"))
                    .selected_text(match p.mode {
                        LaserMode::Cut => tr(lang, "Cięcie (z korekcją kerf)", "Cut (with optional kerf)"),
                        LaserMode::Score => tr(lang, "Trasowanie linii (Score)", "Score / Line engrave"),
                        LaserMode::FillHatch { .. } => tr(lang, "Wypełnienie kreskowe (Fill Hatch)", "Fill Hatch (raster + overscan)"),
                        LaserMode::RasterImage { .. } => tr(lang, "Obraz rastrowy (bitmapa)", "Raster Image (bitmap)"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.mode, LaserMode::Cut, tr(lang, "Cięcie (z korekcją kerf)", "Cut (with optional kerf)"))
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.mode,
                                LaserMode::Score,
                                tr(lang, "Trasowanie linii (Score)", "Score / Line engrave"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.mode,
                                LaserMode::FillHatch {
                                    line_spacing_mm: 0.2,
                                    angle_deg: 0.0,
                                },
                                tr(lang, "Wypełnienie kreskowe (Fill Hatch)", "Fill Hatch (raster + overscan)"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.mode,
                                LaserMode::RasterImage {
                                    origin: [0.0, 0.0],
                                    width_mm: 50.0,
                                    height_mm: 50.0,
                                    threshold: 128,
                                },
                                tr(lang, "Obraz rastrowy (bitmapa)", "Raster Image (bitmap)"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Moc", "Power"), tr(lang, "Moc lasera w procentach skali S.", "Laser power percentage of max S-value."), &mut p.power_percent, 1.0, "%");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. wartość S ($30)", "Max S-value ($30)"), tr(lang, "Maksymalne słowo S skonfigurowane w kontrolerze.", "Maximum S-word value matching controller $30."), &mut p.max_s_value, 10.0, "");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui
                    .checkbox(&mut p.dynamic_power_m4, tr(lang, "Dynamiczna moc lasera (M4)", "Dynamic laser mode (M4)"))
                    .on_hover_text(tr(lang, "Skaluje moc proporcjonalnie do prędkości posuwu w narożach.", "Modulates laser power with instantaneous speed in corners."))
                    .changed();
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prędkość", "Speed"), tip_for("op_feed", lang), &mut p.feed_rate, 25.0, "mm/min");
            let mut passes_f = p.passes as f64;
            if drag_t(ui, UiMode::Standard, lang, tr(lang, "Liczba przejść", "Passes"), tr(lang, "Liczba powtórzeń cięcia z opcjonalnym opuszczeniem Z.", "Number of repeat passes."), &mut passes_f, 1.0, "") {
                p.passes = passes_f.round().clamp(1.0, 50.0) as usize;
                changed = true;
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok Z na przejście", "Z step per pass"), tr(lang, "Obniżenie ogniskowej na każde kolejne przejście.", "Z drop per pass for multi-pass cutting."), &mut p.z_step_per_pass_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Ogniskowa Z", "Focus Z"), tr(lang, "Wysokość Z powierzchni materiału / ogniska.", "Laser focal Z plane."), &mut p.focus_z, 0.1, "mm");
            match &mut p.mode {
                LaserMode::Cut => {
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Szerokość cięcia (Kerf)", "Kerf width"), tr(lang, "Szerokość szczeliny wiązki do kompensacji obrysu.", "Beam kerf width for contour offset compensation."), &mut p.kerf_mm, 0.01, "mm");
                }
                LaserMode::Score => {}
                LaserMode::FillHatch {
                    line_spacing_mm,
                    angle_deg,
                } => {
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odstęp kresek", "Hatch spacing"), tr(lang, "Odstęp pomiędzy liniami wypełnienia.", "Spacing between fill hatch lines."), line_spacing_mm, 0.02, "mm");
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Kąt kresek", "Hatch angle"), tr(lang, "Kąt linii wypełnienia.", "Hatch angle in degrees."), angle_deg, 1.0, "deg");
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wybieg (Overscan)", "Overscan run-in"), tr(lang, "Dodatkowy dobieg poza wzór dla stałej prędkości na brzegach.", "Extra acceleration margin outside raster bounds."), &mut p.overscan_mm, 0.2, "mm");
                }
                LaserMode::RasterImage {
                    origin,
                    width_mm,
                    height_mm,
                    threshold,
                } => {
                    let mut preview_img = None;
                    let (img_changed, fit) = bitmap_source(
                        ui,
                        lang,
                        assets,
                        op,
                        &mut p.image_asset_id,
                        &mut preview_img,
                        model_aabb,
                        0.0,
                    );
                    changed |= img_changed;
                    if let Some((fit_origin, fit_w, fit_h)) = fit {
                        *origin = fit_origin;
                        *width_mm = fit_w;
                        *height_mm = fit_h;
                    }
                    ui.horizontal(|ui| {
                        changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Początek X", "Origin X"), tr(lang, "Współrzędna X lewego dolnego rogu.", "Lower-left X origin."), &mut origin[0], 0.5, "mm");
                        changed |= drag_t(ui, UiMode::Standard, lang, "Y", tr(lang, "Współrzędna Y lewego dolnego rogu.", "Lower-left Y origin."), &mut origin[1], 0.5, "mm");
                    });
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Szerokość", "Width"), tr(lang, "Szerokość grawerowanego obrazu.", "Image width."), width_mm, 1.0, "mm");
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wysokość", "Height"), tr(lang, "Wysokość grawerowanego obrazu.", "Image height."), height_mm, 1.0, "mm");
                    ui.horizontal(|ui| {
                        tier_bar(ui, UiMode::Standard, lang);
                        changed |= ui
                            .add(egui::Slider::new(threshold, 0..=255).text(tr(lang, "Próg", "Threshold")))
                            .changed();
                    });
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Wybieg (Overscan)", "Overscan run-in"), tr(lang, "Dobieg poza krawędź obrazu dla równomiernej prędkości.", "Overscan acceleration margin."), &mut p.overscan_mm, 0.2, "mm");
                }
            }
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Projected V-Carve" => {
            let Some(mut p) = read_params::<ProjectedVCarveParams>(ui, &op.params, lang) else { return; };
            let mut id = op.params["image_asset_id"].as_str().map(str::to_owned);
            ui.weak(tr(lang, "Frez V obrabia ciemne pola wierszami. Próg oddziela wzór od tła.",
                "The V-bit scans dark areas in rows. The threshold separates the design from the background."));
            let (mut changed, fit) = bitmap_source(ui, lang, assets, op, &mut id, &mut p.image,
                model_aabb, p.rotation_deg);
            if let Some((origin, w, _)) = fit {
                [p.origin_x, p.origin_y] = origin;
                p.width_mm = w;
            }
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui.selectable_value(&mut p.project_on_model, false,
                    tr(lang, "Płaszczyzna 2D", "2D plane")).changed();
                changed |= ui.selectable_value(&mut p.project_on_model, true,
                    tr(lang, "Projekcja 3D", "3D projection")).changed();
            });
            let mut origin = [p.origin_x, p.origin_y];
            changed |= bitmap_position(ui, lang, &mut origin, &mut p.width_mm);
            [p.origin_x, p.origin_y] = origin;
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Obrót", "Rotation"), tr(lang, "Obrót bitmapy w płaszczyźnie XY.", "Bitmap rotation angle in XY."), &mut p.rotation_deg, 1., "°");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui.add(egui::Slider::new(&mut p.threshold, 0..=255)
                    .text(tr(lang, "Próg jasności", "Threshold"))).changed();
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                changed |= ui.checkbox(&mut p.invert, tr(lang, "Odwróć obraz", "Invert image")).changed();
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. głębokość", "Max depth"), tr(lang, "Maksymalna głębokość wierszy V-Carve.", "Maximum groove depth."), &mut p.max_depth, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na przejście", "Step down"), tr(lang, "Maksymalne zagłębienie na przejście.", "Axial step-down."), &mut p.step_down, 0.05, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Prześwit nad materiałem", "Clearance"), tip_for("settings_clearance_z", lang), &mut p.clearance_mm, 0.5, "mm");
            if !p.project_on_model {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Powierzchnia Z", "Reference Z"), tr(lang, "Wysokość płaszczyzny 2D.", "2D plane Z reference."), &mut p.reference_z, 0.1, "mm");
            }
            let has_custom_raster = p.row_step != 1
                || (p.sample_step_mm - 0.25).abs() > 1e-6
                || (p.max_slope_deg - 60.0).abs() > 1e-6;
            if should_show_setting(mode, UiMode::Advanced, has_custom_raster) {
                let mut accuracy = |ui: &mut egui::Ui| {
                    ui.horizontal(|ui| {
                        tier_bar(ui, UiMode::Advanced, lang);
                        changed |= ui.add(egui::DragValue::new(&mut p.row_step).range(1..=1024)
                            .prefix(tr(lang, "Krok wiersza w pikselach  ", "Row step in pixels  ")))
                            .on_hover_text(tip_for("strategy_projected_raster", lang))
                            .changed();
                    });
                    if p.project_on_model {
                        changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Krok próbkowania", "Sampling step"), tip_for("strategy_projected_raster", lang), &mut p.sample_step_mm, 0.05, "mm");
                        changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Maks. nachylenie", "Max slope"), tip_for("strategy_projected_raster", lang), &mut p.max_slope_deg, 1., "°");
                    }
                };
                if mode == UiMode::Standard {
                    ui.collapsing(tr(lang, "Dokładność rastra", "Raster accuracy"), accuracy);
                } else { accuracy(ui); }
            }
            if changed {
                op.params = serde_json::to_value(p).unwrap();
                if let Some(id) = id {
                    op.params["image_asset_id"] = serde_json::Value::String(id);
                }
            }
        }
        "3+2 Indexed" => {
            let Some(mut p) = read_params::<ThreePlusTwoParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Kąt osi A", "A angle"), tr(lang, "Kąt pochylenia osi obrotowej A [°] dla indeksowania 3+2.", "Indexed A-axis tilt angle [deg] for 3+2 orientation."), &mut p.a_deg, 0.5, "deg");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Kąt osi C", "C angle"), tr(lang, "Kąt obrotu osi stołu C [°] dla indeksowania 3+2.", "Indexed C-axis rotation angle [deg] for 3+2 orientation."), &mut p.c_deg, 0.5, "deg");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Głębokość skrawania na warstwę w układzie indeksowanym.", "Axial step-down in the indexed frame."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Krok boczny jako ułamek średnicy narzędzia.", "Lateral step-over as a fraction of tool diameter."), &mut p.step_over, 0.01, "");
            changed |= cusp_height_control(ui, lang, mode, &mut p.step_over_cusp_mm);
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "4+1 Indexed" => {
            let Some(mut p) = read_params::<FourPlusOneParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Kąt A (stały)", "A angle (fixed)"), tr(lang, "Stały kąt pochylenia osi A podczas indeksowania.", "Fixed A-axis angle during indexed rotary passes."), &mut p.a_deg, 0.5, "deg");
            ui.separator();
            ui.weak(tr(lang, "Oś C — indeksowana pomiędzy przejściami:", "C axis — stepped between passes:"));
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "C początkowe", "C start"), tr(lang, "Początkowy kąt indeksowania osi obrotowej.", "Starting rotary index angle."), &mut p.c_start_deg, 0.5, "deg");
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Krok kąta C", "C step"), tr(lang, "Przyrost kąta indeksowania pomiędzy stronami.", "Angular step between indexed passes."), &mut p.c_step_deg, 0.5, "deg");
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Zakres kąta C", "C range"), tr(lang, "Całkowity zakres kątowy obróbki indeksowanej.", "Total angular span for indexed machining."), &mut p.c_range_deg, 1.0, "deg");
            ui.separator();
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Głębokość skrawania na warstwę.", "Axial step-down per pass."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Krok boczny jako ułamek średnicy freza.", "Step-over fraction of cutter diameter."), &mut p.step_over, 0.01, "");
            changed |= cusp_height_control(ui, lang, mode, &mut p.step_over_cusp_mm);
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Adaptive Clearing" => {
            let Some(mut p) = read_params::<AdaptiveClearingParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Maks. kąt opasania", "Max engagement"), tr(lang, "Maksymalny kąt styku ostrza ograniczający obciążenie boczne.", "Maximum cutter engagement angle limiting radial load."), &mut p.max_engagement_deg, 1.0, "deg");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Głębokość skrawania na jeden poziom Z.", "Axial depth per level."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= entry_mode_picker(ui, lang, mode, &mut p.entry_mode);
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Contour Parallel" => {
            let Some(mut p) = read_params::<ContourParallelParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Odstęp pionowy pomiędzy warstwicami Z.", "Vertical spacing between Z waterline passes."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance, 0.001, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Surface Normal 5-Axis" => {
            let Some(mut p) = read_params::<SurfaceNormal5AxisParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;

            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Expert, lang);
                ui.label(tr(lang, "Wzór przejść:", "Pattern:"))
                    .on_hover_text(strat_tip.tip(lang));
                egui::ComboBox::from_id_salt("5axis_pattern")
                    .selected_text(match p.pattern {
                        DrivePattern::Parallel => tr(lang, "Równoległy (Parallel)", "Parallel"),
                        DrivePattern::Rotary => tr(lang, "Obrotowy (Rotary)", "Rotary"),
                        DrivePattern::Scallop => tr(lang, "Stały grzebień (Scallop)", "Scallop"),
                        DrivePattern::Spiral => tr(lang, "Spiralny (Spiral)", "Spiral"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Parallel, tr(lang, "Równoległy (Parallel)", "Parallel"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Rotary, tr(lang, "Obrotowy (Rotary)", "Rotary"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Scallop, tr(lang, "Stały grzebień (Scallop)", "Scallop"))
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Spiral, tr(lang, "Spiralny (Spiral)", "Spiral"))
                            .changed();
                    });
            });

            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Kąt wyprzedzenia (Lead)", "Lead angle"), tr(lang, "Pochylenie osi narzędzia w kierunku posuwu względem normalnej.", "Forward tool tilt along feed direction relative to surface normal."), &mut p.lead_angle, 0.5, "deg");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Kąt pochylenia (Tilt)", "Tilt angle"), tr(lang, "Pochylenie boczne osi narzędzia prostopadle do kierunku posuwu.", "Sideways tool tilt perpendicular to feed direction."), &mut p.tilt_angle, 0.5, "deg");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Krok boczny jako ułamek średnicy narzędzia.", "Step-over fraction of cutter diameter."), &mut p.step_over, 0.01, "");
            changed |= cusp_height_control(ui, lang, mode, &mut p.step_over_cusp_mm);
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance, 0.001, "mm");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Swarf 5-Axis" => {
            let Some(mut p) = read_params::<Swarf5AxisParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Z górne", "Z Top"), tr(lang, "Górna granica Z ścianek prostokreślnych.", "Top Z limit of ruled flank walls."), &mut p.z_top, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Z dolne", "Z Bottom"), tr(lang, "Dolna granica Z ścianek prostokreślnych.", "Bottom Z limit of ruled flank walls."), &mut p.z_bottom, 0.1, "mm");
            let mut np = p.num_passes as f64;
            if drag_t(ui, UiMode::Expert, lang, tr(lang, "Liczba przejść", "Passes"), tr(lang, "Liczba warstw wzdłuż wysokości ściany.", "Number of axial flank passes."), &mut np, 1.0, "") {
                p.num_passes = np.max(1.0) as usize;
                changed = true;
            }
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Zejście osiowe na warstwę.", "Axial step-down per pass."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Expert, lang);
                changed |= ui
                    .checkbox(&mut p.overhang_compensation, tr(lang, "Kompensacja nawisów", "Overhang compensation"))
                    .on_hover_text(tr(lang, "Koryguje kontakt na ścianach z nawisem zapobiegając podcięciu.", "Adjusts flank contact on overhanging ruled faces to prevent gouging."))
                    .changed();
            });
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Geodesic Parallel" => {
            let Some(mut p) = read_params::<GeodesicParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Stały odstęp geodezyjny po powierzchni [mm].", "Constant geodesic surface spacing [mm]."), &mut p.step_over, 0.1, "mm");
            changed |= cusp_height_control(ui, lang, mode, &mut p.step_over_cusp_mm);
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance, 0.001, "mm");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "5-Axis Pencil Tracing" => {
            let Some(mut p) = read_params::<PencilParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Próg wklęsłości", "Concavity Threshold"), tr(lang, "Minimalny kąt dwuścienny wklęsłego naroża wykrywany jako bruzda.", "Minimum dihedral angle for concave valley detection."), &mut p.threshold_deg, 1.0, "deg");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "5-Axis Drilling" => {
            let Some(mut p) = read_params::<DrillingParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = edit_holes(ui, lang, mode, &mut p.holes, model_aabb, false);

            ui.separator();
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Cykl:", "Cycle:"));
                egui::ComboBox::from_id_salt("drill_cycle")
                    .selected_text(match p.cycle {
                        CycleType::Drill => tr(lang, "Wiercenie proste (G81)", "Drill (G81)"),
                        CycleType::CounterBore => tr(lang, "Pogłębianie z postojem (G82)", "Counter-bore (G82)"),
                        CycleType::Peck => tr(lang, "Głębokie wiercenie (G83)", "Peck (G83)"),
                        CycleType::ChipBreak => tr(lang, "Łamanie wióra (G73)", "Chip-break (G73)"),
                        CycleType::Bore => tr(lang, "Wytaczanie (G85)", "Bore (G85)"),
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.cycle, CycleType::Drill, tr(lang, "Wiercenie proste (G81)", "Drill (G81)"))
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::CounterBore,
                                tr(lang, "Pogłębianie z postojem (G82)", "Counter-bore (G82)"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::Peck,
                                tr(lang, "Głębokie G83 — pełny wyjazd", "Peck (G83) — full retract"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::ChipBreak,
                                tr(lang, "Łamanie wióra G73 — krótki odskok", "Chip-break (G73) — short retract"),
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::Bore,
                                tr(lang, "Wytaczanie G85 — posuw w obie strony", "Bore (G85) — feed both ways"),
                            )
                            .changed();
                    })
                    .response
                    .on_hover_text(strat_tip.tip(lang));
            });
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw wiercenia", "Feed rate"), tip_for("op_plunge", lang), &mut p.feed_rate, 10.0, "mm/min");

            match p.cycle {
                CycleType::CounterBore => {
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Postój na dnie", "Dwell at bottom"), tr(lang, "Czas postoju na dnie otworu przed wycofaniem.", "Dwell duration at hole bottom before retract."), &mut p.dwell, 0.1, "s");
                }
                CycleType::Peck | CycleType::ChipBreak => {
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Skok wiercenia (0 = ¼ całości)", "Peck depth (0 = ¼ total)"), tr(lang, "Głębokość jednego skoku przed odprowadzeniem wióra.", "Axial peck increment per cycle."), &mut p.peck_depth, 0.1, "mm");
                    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Postój po każdym skoku", "Dwell after each peck"), tr(lang, "Czas postoju w sekundach.", "Dwell time in seconds."), &mut p.dwell, 0.1, "s");
                    if p.cycle == CycleType::ChipBreak {
                        changed |= drag_t(
                            ui,
                            UiMode::Standard,
                            lang,
                            tr(lang, "Odskok łamania wióra", "Chip-break retract"),
                            tr(lang, "Krótkie cofnięcie łamiące wiór.", "Short retract distance for chip breaking."),
                            &mut p.chipbreak_retract,
                            0.05,
                            "mm",
                        );
                    }
                }
                CycleType::Drill | CycleType::Bore => {}
            }
            changed |= drag_t(
                ui,
                UiMode::Standard,
                lang,
                tr(lang, "Przebicie (0 = zatrzymaj na głębokości)", "Break-through (0 = stop at depth)"),
                tip_for("cam_break_through_mm", lang),
                &mut p.break_through,
                0.1,
                "mm",
            );

            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Tapping" => {
            let Some(mut p) = read_params::<TappingParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = edit_holes(ui, lang, mode, &mut p.holes, model_aabb, false);
            ui.separator();
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Skok gwintu", "Thread pitch"), tip_for("tool_pitch", lang), &mut p.thread_pitch, 0.05, "mm/rev");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Obroty gwintowania (0 = z operacji)", "Tapping RPM (0 = operation RPM)"), tip_for("op_rpm", lang), &mut p.spindle_rpm, 10.0, "rpm");
            changed |= drag_t(
                ui,
                UiMode::Standard,
                lang,
                tr(lang, "Głębokość skoku (0 = pełna)", "Peck depth (0 = full depth)"),
                tr(lang, "Opcjonalne gwintowanie ze stopniowym wycofywaniem.", "Optional peck increment for deep tapping."),
                &mut p.peck_depth,
                0.1,
                "mm",
            );
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Postój na dnie", "Dwell at bottom"), tr(lang, "Postój przed zmianą kierunku obrotów.", "Dwell before spindle reversal."), &mut p.dwell, 0.1, "s");
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Kierunek gwintu:", "Hand:"));
                changed |= ui
                    .selectable_value(
                        &mut p.thread_direction,
                        ThreadDirection::RightHand,
                        tr(lang, "Prawy", "Right-hand"),
                    )
                    .changed();
                changed |= ui
                    .selectable_value(
                        &mut p.thread_direction,
                        ThreadDirection::LeftHand,
                        tr(lang, "Lewy", "Left-hand"),
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Tryb:", "Mode:"));
                changed |= ui.selectable_value(&mut p.tap_mode, TapMode::Rigid, tr(lang, "Sztywny (Rigid)", "Rigid"))
                    .on_hover_text(tip_for("machine_rigid_tapping", lang))
                    .changed();
                changed |= ui.selectable_value(&mut p.tap_mode, TapMode::Floating, tr(lang, "Pływający (Floating)", "Floating"))
                    .on_hover_text(tr(lang,
                        "Wymaga oprawki pływającej z kompensacją osiową oraz cyklu w kontrolerze.",
                        "Requires a floating tap holder and a corresponding cycle in the selected controller."))
                    .changed();
            });
            let rpm = if p.spindle_rpm == 0. {
                op.spindle_speed
            } else {
                p.spindle_rpm
            }
            .round();
            ui.weak(format!(
                "{rpm} rpm × {} mm/rev = {:.1} mm/min",
                p.thread_pitch,
                rpm * p.thread_pitch
            ));
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Thread Milling" => {
            let Some(mut p) = read_params::<ThreadMillingParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Typ gwintu:", "Thread type:"));
                changed |= ui.selectable_value(&mut p.internal, true, tr(lang, "Wewnętrzny (otwór)", "Internal (bore)")).changed();
                changed |= ui.selectable_value(&mut p.internal, false, tr(lang, "Zewnętrzny (wałek)", "External (boss)")).changed();
            });
            changed |= edit_holes(ui, lang, mode, &mut p.holes, model_aabb, true);
            ui.separator();
            if !tools.iter().any(|tool| tool.id == op.tool_id && matches!(tool.shape, ToolShape::ThreadMill { .. })) {
                ui.label(tr(lang, "Wybierz frez do gwintów w polu Narzędzie.", "Select a Thread Mill in the Tool field."));
            }
            if p.internal {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Średnica otworu bazowego", "Prepared pilot Ø"), tr(lang, "Średnica wstępnie wywierconego otworu.", "Pre-drilled minor bore diameter."), &mut p.pilot_diameter_mm, 0.05, "mm");
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Średnica nominalna gwintu", "Major thread Ø"), tr(lang, "Docelowa zewnętrzna średnica gwintu.", "Target major thread diameter."), &mut p.thread_diameter, 0.05, "mm");
            } else {
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Średnica wałka (nominalna)", "Prepared boss Ø (major)"), tr(lang, "Średnica przygotowanego wałka.", "Prepared outer boss diameter."), &mut p.thread_diameter, 0.05, "mm");
                changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Średnica rdzenia gwintu", "Minor thread Ø (root)"), tr(lang, "Średnica dna bruzdy gwintu zewnętrznego.", "Target minor root diameter."), &mut p.minor_diameter_mm, 0.05, "mm");
                ui.weak(tr(lang, "Zapewnij luz promieniowy wokół wałka na całą głębokość.", "Provide radial clearance around the boss to the full cutting depth."));
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Skok gwintu", "Thread pitch"), tip_for("tool_pitch", lang), &mut p.thread_pitch, 0.05, "mm/rev");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Długość gwintu", "Thread length"), tr(lang, "Głębokość osiowa gwintowanego odcinka.", "Axial length of the thread."), &mut p.thread_depth, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Odsunięcie pierwszego zęba", "Tip to first tooth"), tr(lang, "Odległość od czubka freza do pierwszego zęba skrawającego.", "Axial offset from tool tip to first cutting tooth."), &mut p.tooth_offset_mm, 0.05, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            let mut seg = p.segments_per_rev as f64;
            if drag_t(ui, UiMode::Standard, lang, tr(lang, "Min. segmentów / obrót", "Minimum segments / rev"), tr(lang, "Rozdzielczość aproksymacji łuku śrubowego.", "Helical interpolation segments per revolution."), &mut seg, 1.0, "") {
                p.segments_per_rev = seg.max(8.0) as usize;
                changed = true;
            }
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Frezowanie:", "Cut:"));
                if ui.selectable_label(p.climb, tr(lang, "Współbieżne", "Climb")).clicked() && !p.climb {
                    p.climb = true;
                    changed = true;
                }
                if ui.selectable_label(!p.climb, tr(lang, "Przeciwbieżne", "Conventional")).clicked() && p.climb {
                    p.climb = false;
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Gwint:", "Hand:"));
                changed |= ui
                    .selectable_value(&mut p.thread_direction, ThreadDirection::RightHand, tr(lang, "Prawy", "Right"))
                    .changed();
                changed |= ui
                    .selectable_value(&mut p.thread_direction, ThreadDirection::LeftHand, tr(lang, "Lewy", "Left"))
                    .changed();
            });
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Pocket Clearing" => {
            let Some(mut p) = read_params::<PocketClearingParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            ui.label(format!(
                "{}: {} ({})",
                tr(lang, "Kieszenie", "Pockets"),
                p.pockets.len(),
                tr(lang, "wypełnij w panelu Cechy 3D", "use the Features panel to populate")
            ));
            if !p.pockets.is_empty() && ui.button(tr(lang, "Wyczyść kieszenie", "Clear All Pockets")).clicked() {
                p.pockets.clear();
                changed = true;
            }
            ui.separator();
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Głębokość skrawania na poziom Z.", "Axial step-down per level."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Ułamek średnicy freza między przejściami.", "Step-over fraction of tool diameter."), &mut p.step_over, 0.01, "");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= entry_mode_picker(ui, lang, mode, &mut p.entry_mode);
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Simultaneous 4-Axis" => {
            let Some(mut p) = read_params::<Simultaneous4AxisParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Krok osiowy", "Axial step-over"), tr(lang, "Przesunięcie wzdłuż osi obrotu na pełny obrót [mm].", "Axial advance along the rotary axis per pass [mm]."), &mut p.step_over_axial, 0.1, "mm");
            changed |= drag_t(
                ui,
                UiMode::Advanced,
                lang,
                tr(lang, "Rozdzielczość kątowa", "Angular resolution"),
                tr(lang, "Krok kątowy próbkowania osi A w stopniach.", "Rotary A-axis angular sampling step [deg]."),
                &mut p.angular_resolution_deg,
                0.5,
                "deg",
            );
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Tolerancja", "Tolerance"), tip_for("settings_tolerance", lang), &mut p.tolerance, 0.001, "mm");
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Simultaneous 5-Axis Roughing" => {
            let Some(mut p) = read_params::<MultiAxisRoughingParams>(ui, &op.params, lang) else {
                return;
            };
            let mut changed = false;
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Zejście na warstwę", "Step-down"), tr(lang, "Głębokość skrawania na warstwę.", "Axial step-down per level."), &mut p.step_down, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Krok boczny", "Step-over"), tr(lang, "Krok boczny jako ułamek średnicy narzędzia.", "Step-over fraction of cutter diameter."), &mut p.step_over, 0.01, "");
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Posuw roboczy", "Feed rate"), tip_for("op_feed", lang), &mut p.feed_rate, 10.0, "mm/min");
            ui.separator();
            ui.weak(tr(lang, "Próbkowanie orientacji (korzysta z limitów osi A/C maszyny):", "Orientation sampling (uses machine A/C travel limits):"));
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Expert, lang);
                ui.label(tr(lang, "Próbki A:", "A samples:"));
                let mut a_steps = p.a_steps as f64;
                if ui.add(egui::DragValue::new(&mut a_steps).speed(1.0).range(1.0..=11.0))
                    .on_hover_text(tr(lang, "Liczba próbek kąta A w pełnym zakresie przejazdu osi A maszyny.", "Number of A-axis samples across the machine's full A travel."))
                    .changed()
                {
                    p.a_steps = a_steps.max(1.0) as usize;
                    changed = true;
                }
                ui.label(tr(lang, "Próbki C:", "C samples:"));
                let mut c_steps = p.c_steps as f64;
                if ui.add(egui::DragValue::new(&mut c_steps).speed(1.0).range(1.0..=12.0))
                    .on_hover_text(tr(lang, "Liczba próbek kąta C w pełnym zakresie przejazdu osi C maszyny.", "Number of C-axis samples across the machine's full C travel.\nFor a full-circle C trunnion, 4 = top + 3 cardinal sides per A."))
                    .changed()
                {
                    p.c_steps = c_steps.max(1.0) as usize;
                    changed = true;
                }
                ui.weak(format!("→ {} {}", p.a_steps * p.c_steps, tr(lang, "przejść", "passes")));
            });
            ui.separator();
            changed |= drag_t(ui, UiMode::Expert, lang, tr(lang, "Naddatek na wykończenie", "Stock to leave"), tip_for("op_stock_to_leave", lang), &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                lang,
                mode,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= common_strategy_controls(
                ui,
                lang,
                mode,
                &mut p.direction,
                &mut p.z_range,
                &mut p.spring_pass,
            );
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        _ => {
            ui.weak(tr(lang, "(nieznana strategia)", "(unknown strategy)"));
        }
    }
}

/// Shared editor for the three depth-related overrides (`break_through_mm`, `floor_stock_mm`, `wall_stock_mm`).
fn depth_controls(
    ui: &mut egui::Ui,
    lang: Lang,
    mode: UiMode,
    base_skin: f64,
    break_through_mm: &mut f64,
    floor_stock_mm: &mut Option<f64>,
    wall_stock_mm: &mut Option<f64>,
) -> bool {
    let has_existing =
        *break_through_mm != 0.0 || floor_stock_mm.is_some() || wall_stock_mm.is_some();
    if !should_show_setting(mode, UiMode::Advanced, has_existing) {
        return false;
    }
    let mut changed = false;
    ui.separator();
    ui.collapsing(tr(lang, "Głębokość i naddatki", "Depth & skin"), |ui| {
        ui.horizontal(|ui| {
            tier_bar(ui, UiMode::Advanced, lang);
            ui.weak(tr(lang, "Naddatki na dno/ściany i przebicie", "Wall/floor skin & break-through"))
                .on_hover_text(tip_for("cam_depth_controls", lang));
        });
        changed |= drag_t(
            ui,
            UiMode::Advanced,
            lang,
            tr(lang, "Przebicie", "Break-through"),
            tip_for("cam_break_through_mm", lang),
            break_through_mm,
            0.1,
            "mm",
        );
        ui.add_space(4.0);

        let mut has_floor = floor_stock_mm.is_some();
        ui.horizontal(|ui| {
            tier_bar(ui, UiMode::Advanced, lang);
            if ui
                .checkbox(&mut has_floor, tr(lang, "Naddatek na dnie (mm)", "Floor skin (mm)"))
                .on_hover_text(tip_for("cam_floor_stock_mm", lang))
                .changed()
            {
                *floor_stock_mm = if has_floor {
                    Some(base_skin.max(0.0))
                } else {
                    None
                };
                changed = true;
            }
            if let Some(v) = floor_stock_mm.as_mut() {
                if ui
                    .add(
                        egui::DragValue::new(v)
                            .speed(0.01)
                            .range(0.0..=50.0)
                            .suffix(" mm"),
                    )
                    .on_hover_text(tip_for("cam_floor_stock_mm", lang))
                    .changed()
                {
                    changed = true;
                }
            }
        });

        let mut has_wall = wall_stock_mm.is_some();
        ui.horizontal(|ui| {
            tier_bar(ui, UiMode::Advanced, lang);
            if ui
                .checkbox(&mut has_wall, tr(lang, "Naddatek na ścianach (mm)", "Wall skin (mm)"))
                .on_hover_text(tip_for("cam_wall_stock_mm", lang))
                .changed()
            {
                *wall_stock_mm = if has_wall {
                    Some(base_skin.max(0.0))
                } else {
                    None
                };
                changed = true;
            }
            if let Some(v) = wall_stock_mm.as_mut() {
                if ui
                    .add(
                        egui::DragValue::new(v)
                            .speed(0.01)
                            .range(0.0..=50.0)
                            .suffix(" mm"),
                    )
                    .on_hover_text(tip_for("cam_wall_stock_mm", lang))
                    .changed()
                {
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Editor for the `EntryMode` enum used by roughing strategies that support ramp / helical entry.
fn entry_mode_picker(
    ui: &mut egui::Ui,
    lang: Lang,
    ui_mode: UiMode,
    mode: &mut EntryMode,
) -> bool {
    let has_existing = !matches!(mode, EntryMode::Plunge);
    if !should_show_setting(ui_mode, UiMode::Advanced, has_existing) {
        return false;
    }
    let mut changed = false;
    ui.separator();
    ui.horizontal(|ui| {
        tier_bar(ui, UiMode::Advanced, lang);
        ui.weak(tr(lang, "Tryb wejścia w materiał:", "Entry mode:"))
            .on_hover_text(tip_for("cam_entry_mode", lang));
    });
    ui.horizontal(|ui| {
        let is_plunge = matches!(mode, EntryMode::Plunge);
        let is_ramp = matches!(mode, EntryMode::Ramp { .. });
        let is_helix = matches!(mode, EntryMode::Helical { .. });
        if ui.selectable_label(is_plunge, tr(lang, "Zagłębienie", "Plunge"))
            .on_hover_text(tr(lang, "Pionowe zagłębienie z posuwem wgłębnym.", "Vertical descent at the plunge rate. Fine for centre-cutting tools."))
            .clicked() && !is_plunge
        {
            *mode = EntryMode::Plunge;
            changed = true;
        }
        if ui.selectable_label(is_ramp, tr(lang, "Rampa", "Ramp"))
            .on_hover_text(tr(lang, "Zejście pod kątem podczas ruchu poziomego.", "Descend at an angle while advancing along the cut direction."))
            .clicked() && !is_ramp
        {
            *mode = EntryMode::Ramp { angle_deg: 5.0 };
            changed = true;
        }
        if ui.selectable_label(is_helix, tr(lang, "Helisa", "Helical"))
            .on_hover_text(tr(lang, "Spiralne zejście w materiał w zamkniętych kieszeniach.", "Spiral down into closed pockets where a straight ramp cannot fit."))
            .clicked() && !is_helix
        {
            *mode = EntryMode::Helical { radius_mm: 2.0, pitch_mm: 0.5 };
            changed = true;
        }
    });
    match mode {
        EntryMode::Plunge => {}
        EntryMode::Ramp { angle_deg } => {
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Kąt rampy", "Ramp angle"), tip_for("cam_entry_mode", lang), angle_deg, 0.5, "deg");
        }
        EntryMode::Helical {
            radius_mm,
            pitch_mm,
        } => {
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Promień helisy", "Helix radius"), tip_for("cam_entry_mode", lang), radius_mm, 0.1, "mm");
            changed |= drag_t(ui, UiMode::Advanced, lang, tr(lang, "Skok helisy", "Helix pitch"), tip_for("cam_entry_mode", lang), pitch_mm, 0.05, "mm/rev");
        }
    }
    changed
}

/// Helper: hole list editor with Standard vertical holes and Expert tilted 5-axis vectors.
fn edit_holes(
    ui: &mut egui::Ui,
    lang: Lang,
    mode: UiMode,
    holes: &mut Vec<openmill_core::strategies::Hole>,
    model_aabb: Option<&parry3d::bounding_volume::Aabb>,
    inward_axis: bool,
) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        tier_bar(ui, UiMode::Standard, lang);
        ui.label(format!("{}: {}", tr(lang, "Otwory", "Holes"), holes.len()))
            .on_hover_text(tip_for("cam_hole_vertical", lang));
        if ui.button(tr(lang, "Dodaj otwór", "Add Hole")).clicked() {
            let (pos, depth) = match model_aabb {
                Some(aabb) => {
                    let cx = (aabb.mins.x + aabb.maxs.x) as f64 * 0.5;
                    let cy = (aabb.mins.y + aabb.maxs.y) as f64 * 0.5;
                    let top_z = aabb.maxs.z as f64;
                    let depth = ((aabb.maxs.z - aabb.mins.z) as f64 * 0.5).clamp(0.001, 5.0);
                    (nalgebra::Point3::new(cx, cy, top_z), depth)
                }
                None => (nalgebra::Point3::new(0.0, 0.0, 10.0), 10.0),
            };
            holes.push(openmill_core::strategies::drilling::Hole {
                position: pos,
                axis: if inward_axis { -nalgebra::Vector3::z() } else { nalgebra::Vector3::z() },
                depth,
            });
            changed = true;
        }
        if !holes.is_empty() && ui.button(tr(lang, "Wyczyść", "Clear All")).clicked() {
            holes.clear();
            changed = true;
        }
    });

    let mut remove_hole = None;
    for (h_idx, hole) in holes.iter_mut().enumerate() {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("{} {}", tr(lang, "Otwór", "Hole"), h_idx + 1));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").clicked() {
                        remove_hole = Some(h_idx);
                    }
                });
            });
            ui.horizontal(|ui| {
                tier_bar(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Poz.:", "Pos:"))
                    .on_hover_text(tip_for("cam_hole_vertical", lang));
                if ui
                    .add(
                        egui::DragValue::new(&mut hole.position.x)
                            .speed(0.5)
                            .prefix("X "),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .add(
                        egui::DragValue::new(&mut hole.position.y)
                            .speed(0.5)
                            .prefix("Y "),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .add(
                        egui::DragValue::new(&mut hole.position.z)
                            .speed(0.5)
                            .prefix("Z "),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
            let is_tilted = hole.axis.x.abs() > 1e-6 || hole.axis.y.abs() > 1e-6;
            if should_show_setting(mode, UiMode::Expert, is_tilted) {
                ui.horizontal(|ui| {
                    tier_bar(ui, UiMode::Expert, lang);
                    ui.label(if inward_axis {
                        tr(lang, "Oś do wewnątrz:", "Inward axis:")
                    } else {
                        tr(lang, "Oś na zewnątrz:", "Outward axis:")
                    })
                    .on_hover_text(tip_for("cam_hole_tilted_axis", lang));
                    if ui
                        .add(
                            egui::DragValue::new(&mut hole.axis.x)
                                .speed(0.05)
                                .prefix("X "),
                        )
                        .on_hover_text(tip_for("cam_hole_tilted_axis", lang))
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut hole.axis.y)
                                .speed(0.05)
                                .prefix("Y "),
                        )
                        .on_hover_text(tip_for("cam_hole_tilted_axis", lang))
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut hole.axis.z)
                                .speed(0.05)
                                .prefix("Z "),
                        )
                        .on_hover_text(tip_for("cam_hole_tilted_axis", lang))
                        .changed()
                    {
                        changed = true;
                    }
                });
            }
            changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Głębokość", "Depth"), tip_for("cam_hole_vertical", lang), &mut hole.depth, 0.1, "mm");
        });
    }
    if let Some(i) = remove_hole {
        holes.remove(i);
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton};

    #[test]
    fn advanced_panels_drag_values_and_keep_selected_vectors() {
        for (strategy, label, key) in [
            ("Chamfer 2D", "Szerokość fazy:", "chamfer_width_mm"),
            ("Quick Engrave", "Głębokość:", "depth_mm"),
            ("Profile Inlay", "Luz pasowania:", "clearance_mm"),
        ] {
            let ctx = egui::Context::default();
            let mut op: Operation = serde_json::from_value(serde_json::json!({
                "name": strategy, "strategy": strategy, "enabled": true,
                "tool_id": 1, "spindle_speed": 0.0, "params": default_params_for(strategy)
            })).unwrap();
            op.params["vector_ids"] = serde_json::json!(["test-contour"]);
            let before = op.params.clone();
            let mut assets = AssetStore::default();
            let mut frame = |events| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO, egui::vec2(640., 800.),
                    )),
                    events,
                    ..Default::default()
                };
                ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show_strategy_params(
                            ui, &mut op, None, &mut assets, &[], Lang::Pl, UiMode::Advanced,
                        );
                    });
                })
            };
            frame(vec![]);
            let labels: Vec<_> = frame(vec![]).shapes.into_iter().filter_map(|s| {
                if let egui::Shape::Text(t) = s.shape {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                } else {
                    None
                }
            }).collect();
            let (_, row) = labels.iter().find(|(text, _)| text == label).expect(label);
            let (_, start) = labels.iter().find(|(text, pos)| {
                text.ends_with(" mm") && (pos.y - row.y).abs() < 3. && pos.x > row.x
            }).expect(strategy);
            let button = |pos, pressed| Event::PointerButton {
                pos, pressed, button: PointerButton::Primary, modifiers: Default::default(),
            };
            frame(vec![Event::PointerMoved(*start), button(*start, true)]);
            let end = *start + egui::vec2(16., 0.);
            frame(vec![Event::PointerMoved(end)]);
            frame(vec![button(end, false)]);
            assert_ne!(op.params[key], before[key], "{strategy}");
            assert_eq!(op.params["vector_ids"], before["vector_ids"]);
        }
    }

    #[test]
    fn tier_gating_hides_higher_settings_and_preserves_loaded_values() {
        let render_texts = |strategy: &str, params: serde_json::Value, lang: Lang, mode: UiMode| {
            let ctx = egui::Context::default();
            let mut op: Operation = serde_json::from_value(serde_json::json!({
                "name": strategy, "strategy": strategy, "enabled": true,
                "tool_id": 1, "spindle_speed": 10000.0, "params": params
            }))
            .unwrap();
            let mut assets = AssetStore::default();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 1200.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show_strategy_params(ui, &mut op, None, &mut assets, &[], lang, mode);
                    });
                },
            );
            output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        // 1. Default Adaptive Clearing in Standard hides Advanced depth/entry/common controls
        let default_ac = default_params_for("Adaptive Clearing");
        let std_texts = render_texts("Adaptive Clearing", default_ac.clone(), Lang::Pl, UiMode::Standard);
        assert!(!std_texts.iter().any(|t| t == "Głębokość i naddatki"));
        assert!(!std_texts.iter().any(|t| t == "Tryb wejścia w materiał:"));

        // Switching to Advanced reveals them
        let adv_texts = render_texts("Adaptive Clearing", default_ac, Lang::Pl, UiMode::Advanced);
        assert!(adv_texts.iter().any(|t| t == "Głębokość i naddatki"));
        assert!(adv_texts.iter().any(|t| t == "Tryb wejścia w materiał:"));

        // 2. Loaded Adaptive Clearing with non-default wall_stock_mm & Helical entry preserves them in Standard
        let mut custom_ac: AdaptiveClearingParams =
            serde_json::from_value(default_params_for("Adaptive Clearing")).unwrap();
        custom_ac.wall_stock_mm = Some(0.25);
        custom_ac.entry_mode = EntryMode::Helical {
            radius_mm: 2.0,
            pitch_mm: 0.5,
        };
        let preserved = render_texts(
            "Adaptive Clearing",
            serde_json::to_value(&custom_ac).unwrap(),
            Lang::En,
            UiMode::Standard,
        );
        assert!(preserved.iter().any(|t| t == "Depth & skin"));
        assert!(preserved.iter().any(|t| t == "Entry mode:"));

        // 3. Drilling vertical holes stay Standard; tilted hole axis is hidden in Standard unless already tilted
        let mut drill_vert = DrillingParams::default();
        drill_vert.holes.push(openmill_core::strategies::Hole {
            position: nalgebra::Point3::new(0.0, 0.0, 10.0),
            axis: nalgebra::Vector3::z(),
            depth: 5.0,
        });
        let vert_std = render_texts(
            "5-Axis Drilling",
            serde_json::to_value(&drill_vert).unwrap(),
            Lang::Pl,
            UiMode::Standard,
        );
        assert!(!vert_std.iter().any(|t| t == "Oś na zewnątrz:"));

        drill_vert.holes[0].axis = nalgebra::Vector3::new(0.2, 0.0, 0.98);
        let tilted_std = render_texts(
            "5-Axis Drilling",
            serde_json::to_value(&drill_vert).unwrap(),
            Lang::Pl,
            UiMode::Standard,
        );
        assert!(tilted_std.iter().any(|t| t == "Oś na zewnątrz:"));
    }
}

fn drag_t(
    ui: &mut egui::Ui,
    tier: UiMode,
    lang: Lang,
    label: &str,
    tip: &str,
    value: &mut f64,
    speed: f64,
    suffix: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        tier_bar(ui, tier, lang);
        let lbl = ui.label(format!("{label}:"));
        if !tip.is_empty() {
            lbl.on_hover_text(tip);
        }
        let suffix_str = if suffix.is_empty() {
            String::new()
        } else {
            format!(" {suffix}")
        };
        let resp = ui.add(egui::DragValue::new(value).speed(speed).suffix(suffix_str));
        changed = if !tip.is_empty() {
            resp.on_hover_text(tip).changed()
        } else {
            resp.changed()
        };
    });
    changed
}

/// Shared editor for every strategy's `CutDirection` + `ZRange` +
/// `SpringPass` fields. Returns `true` if the user edited anything so
/// the caller can re-serialise the params blob.
fn common_strategy_controls(
    ui: &mut egui::Ui,
    lang: Lang,
    mode: UiMode,
    direction: &mut CutDirection,
    z_range: &mut ZRange,
    spring_pass: &mut SpringPass,
) -> bool {
    let has_existing = *direction != CutDirection::Climb
        || z_range.top_mm.is_some()
        || z_range.bottom_mm.is_some()
        || spring_pass.enabled;
    if !should_show_setting(mode, UiMode::Advanced, has_existing) {
        return false;
    }
    let mut changed = false;
    ui.separator();
    ui.horizontal(|ui| {
        tier_badge(ui, UiMode::Advanced, lang);
        ui.weak(tr(lang, "Kierunek skrawania i zakres Z:", "Cut direction & Z range:"));
    });

    ui.horizontal(|ui| {
        ui.label(tr(lang, "Kierunek:", "Direction:"))
            .on_hover_text(tip_for("cam_cut_direction", lang));
        changed |= ui
            .selectable_value(direction, CutDirection::Climb, tr(lang, "Współbieżny", "Climb"))
            .on_hover_text(tr(
                lang,
                "Domyślny kierunek strategii (współbieżny).",
                "Strategy's native direction — climb for every current strategy.",
            ))
            .changed();
        changed |= ui
            .selectable_value(
                direction,
                CutDirection::Conventional,
                tr(lang, "Przeciwbieżny", "Conventional"),
            )
            .on_hover_text(tr(
                lang,
                "Odwraca kolejność punktów w przejściach skrawających.",
                "Reverse every cutting pass as a post-pass. Useful on rigid manual machines where climb chatters.",
            ))
            .changed();
        changed |= ui
            .selectable_value(direction, CutDirection::Either, tr(lang, "Dowolny", "Either"))
            .on_hover_text(tr(
                lang,
                "Pozostawia wzór generowany przez strategię bez zmian.",
                "Leave the strategy's pattern alone.",
            ))
            .changed();
    });

    let mut has_top = z_range.top_mm.is_some();
    let mut has_bot = z_range.bottom_mm.is_some();
    ui.horizontal(|ui| {
        tier_bar(ui, UiMode::Advanced, lang);
        if ui
            .checkbox(&mut has_top, tr(lang, "Górne Z", "Top Z"))
            .on_hover_text(tip_for("cam_z_range", lang))
            .changed()
        {
            z_range.top_mm = if has_top {
                Some(z_range.top_mm.unwrap_or(0.0))
            } else {
                None
            };
            changed = true;
        }
        if has_top {
            let mut v = z_range.top_mm.unwrap_or(0.0);
            if ui
                .add(egui::DragValue::new(&mut v).speed(0.1).suffix(" mm"))
                .on_hover_text(tip_for("cam_z_range", lang))
                .changed()
            {
                z_range.top_mm = Some(v);
                changed = true;
            }
        }
        ui.add_space(8.0);
        if ui
            .checkbox(&mut has_bot, tr(lang, "Dolne Z", "Bottom Z"))
            .on_hover_text(tip_for("cam_z_range", lang))
            .changed()
        {
            z_range.bottom_mm = if has_bot {
                Some(z_range.bottom_mm.unwrap_or(-10.0))
            } else {
                None
            };
            changed = true;
        }
        if has_bot {
            let mut v = z_range.bottom_mm.unwrap_or(-10.0);
            if ui
                .add(egui::DragValue::new(&mut v).speed(0.1).suffix(" mm"))
                .on_hover_text(tip_for("cam_z_range", lang))
                .changed()
            {
                z_range.bottom_mm = Some(v);
                changed = true;
            }
        }
    });

    ui.horizontal(|ui| {
        tier_bar(ui, UiMode::Advanced, lang);
        if ui
            .checkbox(&mut spring_pass.enabled, tr(lang, "Przejście wygładzające", "Spring pass"))
            .on_hover_text(tip_for("cam_spring_pass", lang))
            .changed()
        {
            changed = true;
        }
        if spring_pass.enabled {
            ui.label(tr(lang, "× posuw:", "× feed:"));
            if ui
                .add(
                    egui::DragValue::new(&mut spring_pass.feed_fraction)
                        .speed(0.05)
                        .range(0.05..=1.0),
                )
                .on_hover_text(tip_for("cam_spring_pass", lang))
                .changed()
            {
                changed = true;
            }
        }
    });

    changed
}

/// Renders an optional `Cusp height (mm)` row. When set, this overrides
/// the strategy's step-over fraction. Returns `true` on edit.
fn cusp_height_control(
    ui: &mut egui::Ui,
    lang: Lang,
    mode: UiMode,
    cusp_mm: &mut Option<f64>,
) -> bool {
    if !should_show_setting(mode, UiMode::Advanced, cusp_mm.is_some()) {
        return false;
    }
    let mut changed = false;
    let mut enabled = cusp_mm.is_some();
    ui.horizontal(|ui| {
        tier_bar(ui, UiMode::Advanced, lang);
        if ui
            .checkbox(&mut enabled, tr(lang, "Użyj wysokości grzebienia", "Use cusp height"))
            .on_hover_text(tip_for("cam_cusp_height", lang))
            .changed()
        {
            *cusp_mm = if enabled { Some(cusp_mm.unwrap_or(0.02)) } else { None };
            changed = true;
        }
        if let Some(v) = cusp_mm.as_mut() {
            if ui
                .add(egui::DragValue::new(v).speed(0.005).range(0.001..=1.0).suffix(" mm"))
                .on_hover_text(tip_for("cam_cusp_height", lang))
                .changed()
            {
                changed = true;
            }
        }
    });
    changed
}

fn read_params<T: Default + serde::Serialize + serde::de::DeserializeOwned>(
    ui: &mut egui::Ui,
    value: &serde_json::Value,
    lang: Lang,
) -> Option<T> {
    match openmill_core::decode_params(value) {
        Ok(params) => Some(params),
        Err(error) => {
            ui.colored_label(
                egui::Color32::RED,
                format!("{}: {error:#}", tr(lang, "Nieprawidłowe parametry", "Invalid parameters")),
            );
            None
        }
    }
}

fn engraving_feeds(ui: &mut egui::Ui, lang: Lang, op: &mut Operation,
                   feed: &mut f64, plunge: &mut f64) -> bool {
    let (mut f, mut entry) = crate::generate::engraving_feeds(op, *feed, *plunge);
    let cut = drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw roboczy", "Cutting feed"), tip_for("op_feed", lang), &mut f, 10., "mm/min");
    let down = drag_t(ui, UiMode::Standard, lang, tr(lang, "Posuw wgłębny", "Plunge feed"), tip_for("op_plunge", lang), &mut entry, 10., "mm/min");
    if cut || down {
        crate::generate::set_engraving_feeds(op, feed, plunge, (f, entry));
    }
    cut || down
}

fn bitmap_fit(bounds: &parry3d::bounding_volume::Aabb, aspect: f64, rotation: f64) -> ([f64; 2], f64) {
    // Keep a margin on both sides. The worker also checks the actual cutter.
    let (sin, cos) = rotation.to_radians().sin_cos();
    let w = 0.8 * (f64::from(bounds.maxs.x - bounds.mins.x) / (cos.abs() + aspect * sin.abs()))
        .min(f64::from(bounds.maxs.y - bounds.mins.y) / (sin.abs() + aspect * cos.abs()));
    let center = bounds.center();
    ([f64::from(center.x) - 0.5*w*(cos - aspect*sin),
      f64::from(center.y) - 0.5*w*(sin + aspect*cos)], w)
}

#[test]
fn bitmap_fit_centers_the_rotated_image_and_preserves_proportions() {
    let b = parry3d::bounding_volume::Aabb::new(
        nalgebra::Point3::new(-8., -3., -2.), nalgebra::Point3::new(12., 7., 0.));
    for angle in [0., 90., -30., 133.] {
        let (origin, width) = bitmap_fit(&b, 1.5, angle);
        let (sin, cos) = angle.to_radians().sin_cos();
        let mut mid = [0.; 2];
        for x in [0., width] {
            for y in [0., width*1.5] {
                let u = origin[0] + x*cos - y*sin;
                let v = origin[1] + x*sin + y*cos;
                assert!((u - 2.).abs() <= 8.000001 && (v - 2.).abs() <= 4.000001);
                mid[0] += 0.25*u;
                mid[1] += 0.25*v;
            }
        }
        assert!(mid.iter().all(|v| (v-2.).abs() < 1e-9));
    }
}

fn bitmap_source(
    ui: &mut egui::Ui, lang: Lang, assets: &mut AssetStore, op: &mut Operation,
    id: &mut Option<String>, image: &mut Option<RasterImage>,
    bounds: Option<&parry3d::bounding_volume::Aabb>, rotation: f64,
) -> (bool, Option<([f64; 2], f64, f64)>) {
    let mut imported = false;
    let first = id.is_none() && image.is_none();
    if ui.button(tr(lang, "Wczytaj obraz PNG, JPEG lub BMP", "Load PNG, JPEG or BMP")).clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Image", &["png", "jpg", "jpeg", "bmp"]).pick_file() {
            match RasterImage::from_path(&path).and_then(|img| assets.insert(img)) {
                Ok(key) => {
                    *id = Some(key);
                    *image = None;
                    imported = true;
                }
                Err(error) => op.params["image_import_error"] = serde_json::json!(format!("{error:#}")),
            }
        }
    }
    if !imported {
        if let Some(error) = op.params.get("image_import_error").and_then(|v| v.as_str()) {
            ui.colored_label(egui::Color32::RED, error);
        }
    }
    let stored = id.as_deref().and_then(|key| assets.get(key).ok());
    if let Some(img) = stored.as_deref().or(image.as_ref()) {
        if let Err(error) = img.validate() {
            ui.colored_label(egui::Color32::RED, error.to_string());
            return (imported, None);
        }
        let key = id.as_deref().unwrap_or(&op.id);
        show_cached_raster_preview(ui, "engraving-artwork", key, img);
        ui.weak(format!("{} × {} px", img.width, img.height));
        if let Some(bounds) = bounds {
            if ui.button(tr(lang, "Dopasuj i wyśrodkuj", "Fit and center")).clicked() || (first && imported) {
                let ratio = img.height as f64 / img.width as f64;
                let (origin, width) = bitmap_fit(bounds, ratio, rotation);
                return (true, Some((origin, width, width * ratio)));
            }
        }
    }
    (imported, None)
}

fn bitmap_position(ui: &mut egui::Ui, lang: Lang, origin: &mut [f64; 2], width: &mut f64) -> bool {
    let mut changed = drag_t(ui, UiMode::Standard, lang, tr(lang, "Szerokość", "Width"), tr(lang, "Docelowa szerokość obrazu na materiale.", "Target artwork width on workpiece."), width, 0.1, "mm");
    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Początek X", "Origin X"), tr(lang, "Współrzędna X lewego dolnego narożnika obrazu.", "Lower-left X origin."), &mut origin[0], 0.1, "mm");
    changed |= drag_t(ui, UiMode::Standard, lang, tr(lang, "Początek Y", "Origin Y"), tr(lang, "Współrzędna Y lewego dolnego narożnika obrazu.", "Lower-left Y origin."), &mut origin[1], 0.1, "mm");
    changed
}

/// Keep raster preview `TextureHandle` alive in egui temp data across frames so
/// `egui_wgpu` never frees/destroys the underlying `wgpu::Texture` before `queue.submit()`.
fn show_cached_raster_preview(
    ui: &mut egui::Ui,
    cache_salt: &str,
    asset_key: &str,
    image: &RasterImage,
) {
    if image.width == 0 || image.height == 0 {
        return;
    }
    let cache_id = egui::Id::new(("raster_preview_cache", cache_salt));
    let cached = ui.ctx().data(|d| {
        d.get_temp::<(String, egui::TextureHandle)>(cache_id)
            .filter(|(k, _)| k == asset_key)
            .map(|(_, h)| h)
    });
    let handle = match cached {
        Some(h) => h,
        None => {
            let preview = egui::ColorImage::from_gray([image.width, image.height], &image.pixels);
            let tex = ui
                .ctx()
                .load_texture(cache_salt, preview, egui::TextureOptions::LINEAR);
            ui.ctx()
                .data_mut(|d| d.insert_temp(cache_id, (asset_key.to_string(), tex.clone())));
            tex
        }
    };
    let aspect = image.height as f32 / image.width as f32;
    let width = ui.available_width().min(220.).min(146. / aspect);
    let size = egui::vec2(width, width * aspect);
    ui.image((handle.id(), size));
}
