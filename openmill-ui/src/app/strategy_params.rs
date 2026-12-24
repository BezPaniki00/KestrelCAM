//! Per-strategy parameter editors.
//!
//! `show_strategy_params` renders the right-hand-side controls in the
//! operations panel for whichever strategy the selected op is using.
//! `default_params_for` returns a sensible starting `params` JSON when the
//! user changes an op's strategy from the picker.

use eframe::egui;
use openmill_core::*;
use super::theme::{tr, Lang, UiMode, ACCENT_AMBER};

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
    // Deserialize, show editors, serialize back on change.
    match op.strategy.as_str() {
        "2D Profile" => {
            let Some(mut p) = read_params::<Profile2DParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Selected vector objects: {}", p.vector_ids.len()));
            ui.weak("Select or edit 2D contours in the 2D Design tab.");
            let mut changed = false;
            egui::ComboBox::from_label("Profile side")
                .selected_text(match p.side {
                    ProfileSide::Outside => "Outside",
                    ProfileSide::Inside => "Inside",
                    ProfileSide::OnLine => "On-Line (open or closed)",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.side, ProfileSide::Outside, "Outside")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut p.side, ProfileSide::Inside, "Inside")
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.side,
                            ProfileSide::OnLine,
                            "On-Line (open or closed)",
                        )
                        .changed();
                });
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, "Cut depth", &mut p.cut_depth_mm, 0.1, "mm");
            changed |= drag(ui, "Step-down", &mut p.step_down_mm, 0.1, "mm");
            changed |= drag(ui, "Ramp length (0 = plunge)", &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10., "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10., "mm/min");
            changed |= drag(ui, "Clearance above stock", &mut p.clearance_mm, 0.5, "mm");
            changed |= drag(ui, "Tolerance", &mut p.tolerance_mm, 0.001, "mm");
            egui::ComboBox::from_label("Cut direction")
                .selected_text(format!("{:?}", p.cut_direction))
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.cut_direction, CutDirection::Climb, "Climb")
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.cut_direction,
                            CutDirection::Conventional,
                            "Conventional",
                        )
                        .changed();
                });
            let mut tabs_enabled = p.tabs.is_some();
            if ui.checkbox(&mut tabs_enabled, "Holding tabs (bridges)").changed() {
                p.tabs = tabs_enabled.then(TabConfig::default);
                changed = true;
            }
            if let Some(tabs) = &mut p.tabs {
                let mut count_f = tabs.count as f64;
                if drag(ui, "Tab count", &mut count_f, 1.0, "") {
                    tabs.count = count_f.round().clamp(1.0, 200.0) as usize;
                    changed = true;
                }
                changed |= drag(ui, "Tab width", &mut tabs.width_mm, 0.2, "mm");
                changed |= drag(ui, "Tab height", &mut tabs.height_mm, 0.1, "mm");
            }
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "2D Pocket" => {
            let Some(mut p) = read_params::<Pocket2DParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Selected vector objects: {}", p.vector_ids.len()));
            ui.weak("Clears closed 2D regions while protecting islands.");
            let mut changed = false;
            egui::ComboBox::from_label("Clearing pattern")
                .selected_text(match p.pattern {
                    Pocket2DPattern::Offset => "Offset (concentric)",
                    Pocket2DPattern::Raster => "Raster (parallel)",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(
                            &mut p.pattern,
                            Pocket2DPattern::Offset,
                            "Offset (concentric)",
                        )
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.pattern,
                            Pocket2DPattern::Raster,
                            "Raster (parallel)",
                        )
                        .changed();
                });
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, "Cut depth", &mut p.cut_depth_mm, 0.1, "mm");
            changed |= drag(ui, "Step-down", &mut p.step_down_mm, 0.1, "mm");
            changed |= drag(ui, "Ramp length (0 = plunge)", &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag(ui, "Stepover / diameter", &mut p.stepover_ratio, 0.02, "");
            if p.pattern == Pocket2DPattern::Raster {
                changed |= drag(ui, "Raster angle", &mut p.raster_angle_deg, 1.0, "deg");
            }
            changed |= ui
                .checkbox(&mut p.final_profile_pass, "Final profile cleanup pass")
                .changed();
            egui::ComboBox::from_label("Loop direction")
                .selected_text(format!("{:?}", p.cut_direction))
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.cut_direction, CutDirection::Climb, "Climb")
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.cut_direction,
                            CutDirection::Conventional,
                            "Conventional",
                        )
                        .changed();
                });
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10., "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10., "mm/min");
            changed |= drag(ui, "Clearance above stock", &mut p.clearance_mm, 0.5, "mm");
            changed |= drag(ui, "Tolerance", &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Outline V-Carve" => {
            let Some(mut p) = read_params::<OutlineVCarveParams>(ui, &op.params) else {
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
                changed |= ui.checkbox(&mut p.allow_partial_outline, tr(lang,
                    "Obrabiaj tylko dostępne miejsca", "Cut reachable areas only")).changed();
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
            changed |= drag(ui, tr(lang, "Powierzchnia Z", "Reference plane Z"), &mut p.reference_z, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Maks. głębokość", "Maximum depth"), &mut p.max_depth, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Zejście na przejście", "Step-down"), &mut p.step_down, 0.1, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            changed |= drag(ui, tr(lang, "Prześwit nad materiałem", "Clearance above stock"), &mut p.clearance_mm, 0.5, "mm");
            let mut accuracy = |ui: &mut egui::Ui| {
                changed |= drag(ui, tr(lang, "Tolerancja", "Tolerance"), &mut p.tolerance, 0.001, "mm");
                changed |= drag(ui, tr(lang, "Maks. odstęp próbek", "Maximum sample spacing"),
                    &mut p.sample_step_mm, 0.05, "mm");
            };
            if mode == UiMode::Beginner {
                ui.collapsing(tr(lang, "Dokładność obrysu", "Outline accuracy"), accuracy);
            } else {
                accuracy(ui);
            }
            let mut flat_enabled = p.flat_bottom.is_some();
            if ui.checkbox(&mut flat_enabled, tr(lang, "Płaskie dno", "Flat bottom")).changed() {
                p.flat_bottom = flat_enabled.then(FlatBottomParams::default);
                changed = true;
            }
            if let Some(flat) = &mut p.flat_bottom {
                changed |= drag(ui, tr(lang, "Głębokość dna", "Flat depth"), &mut flat.depth_mm, 0.1, "mm");
                changed |= drag(
                    ui,
                    tr(lang, "Tolerancja dna", "Floor height tolerance"),
                    &mut flat.floor_tolerance_mm,
                    0.001,
                    "mm",
                );
                let eligible: Vec<_> = tools
                    .iter()
                    .filter(|t| t.id != op.tool_id && matches!(t.shape, ToolShape::FlatEnd { .. }))
                    .collect();
                let mut clearing_enabled = flat.clearing.is_some();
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
                if let Some(clearing) = &mut flat.clearing {
                    egui::ComboBox::from_id_salt("floor_clearing_tool")
                        .selected_text(
                            tools
                                .iter()
                                .find(|t| t.id == clearing.tool_id)
                                .map(|t| format!("T{} {}", t.id, t.name))
                                .unwrap_or_else(|| format!("Missing T{}", clearing.tool_id)),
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
                    changed |= drag(
                        ui,
                        tr(lang, "Zejście frezu płaskiego", "Clearing step-down"),
                        &mut clearing.step_down_mm,
                        0.1,
                        "mm",
                    );
                    changed |= drag(
                        ui,
                        tr(lang, "Krok / średnica", "Clearing stepover / diameter"),
                        &mut clearing.stepover_ratio,
                        0.01,
                        "",
                    );
                    changed |= drag(ui, tr(lang, "Posuw frezu płaskiego", "Clearing feed"), &mut clearing.feed_rate, 10., "mm/min");
                    changed |= drag(
                        ui,
                        tr(lang, "Posuw wgłębny", "Clearing plunge"),
                        &mut clearing.plunge_rate,
                        10.,
                        "mm/min",
                    );
                    changed |= drag(
                        ui,
                        tr(lang, "Obroty frezu płaskiego", "Clearing spindle"),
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
                changed |= drag(ui, tr(lang, "Maks. nachylenie", "Max surface slope"), &mut sp.max_slope_deg, 1.0, "°");
                let angle = |t: &Tool| match t.shape {
                    ToolShape::ChamferMill { taper_angle, .. } => taper_angle,
                    _ => 0.,
                };
                let main_angle = tools.iter().find(|t| t.id == op.tool_id).map_or(0., angle);
                let eligible: Vec<_> = tools.iter().filter(|t| t.id != op.tool_id
                    && matches!(t.shape, ToolShape::ChamferMill { tip_diameter: 0., .. })
                    && angle(t) < main_angle).collect();
                let mut enabled = sp.finish.is_some();
                if ui.add_enabled(enabled || !eligible.is_empty(), egui::Checkbox::new(&mut enabled, tr(lang,
                    "Wykończ resztki drugim frezem V", "Finish residuals with a second V-bit"))).changed() {
                    sp.finish = if enabled {
                        eligible.first().map(|t| openmill_core::surface::outline_finish::FinishParams {
                            tool_id: t.id, ..Default::default()
                        })
                    } else { None };
                    changed = true;
                }
                if eligible.is_empty() {
                    ui.weak(tr(lang, "Do wykańczania dodaj ostry frez V o mniejszym kącie.",
                        "Add a narrower sharp V-bit to enable finishing."));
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
                    changed |= drag(ui, tr(lang, "Maks. resztka", "Residual limit"), &mut sp.residual_warning_mm, 0.005, "mm");
                    changed |= drag(ui, tr(lang, "Odstęp ścieżek", "Finishing stepover"), &mut f.stepover_mm, 0.005, "mm");
                    changed |= drag(ui, tr(lang, "Zejście wykańczające", "Finishing step-down"), &mut f.step_down_mm, 0.05, "mm");
                    changed |= drag(ui, tr(lang, "Posuw wykańczający", "Finish feed"), &mut f.feed_rate, 10., "mm/min");
                    changed |= drag(ui, tr(lang, "Posuw wgłębny", "Finish plunge"), &mut f.plunge_rate, 10., "mm/min");
                    changed |= drag(ui, tr(lang, "Obroty wykańczające", "Finish spindle"), &mut f.spindle_speed, 100., "RPM");
                    egui::ComboBox::from_id_salt("projection_finish_coolant")
                        .selected_text(f.coolant.label()).show_ui(ui, |ui| {
                            for coolant in [Coolant::None, Coolant::Mist, Coolant::Flood, Coolant::MistFlood, Coolant::Through] {
                                changed |= ui.selectable_value(&mut f.coolant, coolant, coolant.label()).changed();
                            }
                        });
                    ui.weak(tr(lang, "Drugi frez pracuje tylko w razie potrzeby. Brak potwierdzenia limitu zatrzyma operację.",
                        "The second bit runs only if needed. Unverified residuals stop the operation."));
                }
                let mut compensation = |ui: &mut egui::Ui| {
                changed |= drag(ui, tr(lang, "Dopuszczalne podcięcie", "Allowed gouge"), &mut sp.allowed_gouge_mm, 0.002, "mm");
                changed |= drag(
                    ui,
                    tr(lang, "Tolerancja styku", "Contact tolerance"),
                    &mut sp.contact_tolerance_mm,
                    0.001,
                    "mm",
                );
                changed |= drag(ui, tr(lang, "Zapas uniesienia", "Lift margin"), &mut sp.lift_margin_mm, 0.002, "mm");
                if sp.finish.is_none() {
                    changed |= drag(ui, tr(lang, "Ostrzegaj o resztkach powyżej", "Warn of residual above"), &mut sp.residual_warning_mm, 0.005, "mm");
                }
                };
                if mode == UiMode::Beginner {
                    ui.collapsing(tr(lang,"Dokładność kompensacji","Compensation accuracy"), compensation);
                } else {
                    compensation(ui);
                }
            }
            if changed {
                op.params = serde_json::to_value(p).unwrap();
            }
        }
        "Chamfer 2D" => {
            let Some(mut p) = read_params::<Chamfer2DParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane kontury", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            egui::ComboBox::from_label(tr(lang, "Strona fazowania", "Chamfer side"))
                .selected_text(match p.side {
                    ProfileSide::Outside => "Outside",
                    ProfileSide::Inside => "Inside",
                    ProfileSide::OnLine => "On-Line",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.side, ProfileSide::Outside, "Outside")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut p.side, ProfileSide::Inside, "Inside")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut p.side, ProfileSide::OnLine, "On-Line")
                        .changed();
                });
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Szerokość fazy", "Chamfer width"), &mut p.chamfer_width_mm, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Odsunięcie od czubka", "Tip clearance"), &mut p.tip_clearance_mm, 0.05, "mm");
            egui::ComboBox::from_label(tr(lang, "Kierunek", "Cut direction"))
                .selected_text(format!("{:?}", p.cut_direction))
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.cut_direction, CutDirection::Climb, "Climb")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut p.cut_direction, CutDirection::Conventional, "Conventional")
                        .changed();
                });
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10., "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10., "mm/min");
            changed |= drag(ui, "Clearance above stock", &mut p.clearance_mm, 0.5, "mm");
            changed |= drag(ui, "Tolerance", &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Quick Engrave" => {
            let Some(mut p) = read_params::<QuickEngraveParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane kontury", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            egui::ComboBox::from_label(tr(lang, "Wzór", "Pattern"))
                .selected_text(match p.pattern {
                    QuickEngravePattern::Outline => "Outline",
                    QuickEngravePattern::Fill => "Fill",
                    QuickEngravePattern::CrossHatch => "CrossHatch",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.pattern, QuickEngravePattern::Outline, "Outline")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut p.pattern, QuickEngravePattern::Fill, "Fill")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut p.pattern, QuickEngravePattern::CrossHatch, "CrossHatch")
                        .changed();
                });
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Głębokość", "Depth"), &mut p.depth_mm, 0.05, "mm");
            if p.pattern != QuickEngravePattern::Outline {
                changed |= drag(ui, tr(lang, "Odstęp kreskowania", "Hatch stepover"), &mut p.stepover_mm, 0.05, "mm");
                changed |= drag(ui, tr(lang, "Kąt kreskowania", "Hatch angle"), &mut p.angle_deg, 1.0, "°");
            }
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10., "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10., "mm/min");
            changed |= drag(ui, "Clearance", &mut p.clearance_mm, 0.5, "mm");
            changed |= drag(ui, "Tolerance", &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Profile Inlay" => {
            let Some(mut p) = read_params::<ProfileInlayParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!(
                "{}: {}",
                tr(lang, "Wybrane kontury", "Selected vector objects"),
                p.vector_ids.len()
            ));
            let mut changed = false;
            egui::ComboBox::from_label(tr(lang, "Część inlay", "Inlay part"))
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
                });
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Głębokość", "Cut depth"), &mut p.cut_depth_mm, 0.1, "mm");
            changed |= drag(ui, "Step-down", &mut p.step_down_mm, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Luz pasowania", "Fit clearance"), &mut p.clearance_mm, 0.02, "mm");
            if p.part == InlayPart::FemaleSocket {
                changed |= drag(ui, "Stepover / diameter", &mut p.stepover_ratio, 0.02, "");
            } else {
                let mut use_tabs = p.tabs.is_some();
                if ui.checkbox(&mut use_tabs, tr(lang, "Mostki (Tabs)", "Holding tabs")).changed() {
                    p.tabs = use_tabs.then_some(TabConfig::default());
                    changed = true;
                }
                if let Some(tabs) = &mut p.tabs {
                    let mut count_f = tabs.count as f64;
                    if drag(ui, "Tab count", &mut count_f, 1.0, "") {
                        tabs.count = count_f.round().clamp(1.0, 200.0) as usize;
                        changed = true;
                    }
                    changed |= drag(ui, "Tab width", &mut tabs.width_mm, 0.2, "mm");
                    changed |= drag(ui, "Tab height", &mut tabs.height_mm, 0.1, "mm");
                }
            }
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10., "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10., "mm/min");
            changed |= drag(ui, "Clearance above stock", &mut p.clearance_z_mm, 0.5, "mm");
            changed |= drag(ui, "Tolerance", &mut p.tolerance_mm, 0.001, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Relief Roughing" => {
            let Some(mut p) = read_params::<ReliefRoughingParams>(ui, &op.params) else {
                return;
            };
            ui.weak("Z-level roughing across Job 3D Relief components (or loaded mesh top).");
            let mut changed = false;
            egui::ComboBox::from_id_salt("relief_roughing_pattern")
                .selected_text(match p.pattern {
                    ReliefRoughingPattern::ZLevelOffset => "Z-Level Offset (efficient)",
                    ReliefRoughingPattern::SmartRaster => "Smart Raster (trimmed)",
                    ReliefRoughingPattern::LegacyRaster => "Legacy Raster (zigzag)",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(
                            &mut p.pattern,
                            ReliefRoughingPattern::ZLevelOffset,
                            "Z-Level Offset (efficient)",
                        )
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.pattern,
                            ReliefRoughingPattern::SmartRaster,
                            "Smart Raster (trimmed)",
                        )
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.pattern,
                            ReliefRoughingPattern::LegacyRaster,
                            "Legacy Raster (zigzag)",
                        )
                        .changed();
                });
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.1, "mm");
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Ramp length", &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            changed |= drag(ui, "Raster angle", &mut p.raster_angle_deg, 1.0, "deg");
            changed |= drag(ui, "Sample step", &mut p.sample_step_mm, 0.05, "mm");
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag(ui, "Safe Z", &mut p.safe_z, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Relief Finishing" => {
            let Some(mut p) = read_params::<ReliefFinishingParams>(ui, &op.params) else {
                return;
            };
            ui.weak("Full-cutter contact raster finishing on Job Relief or mesh top.");
            let mut changed = false;
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.05, "mm");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.02, "mm");
            changed |= drag(ui, "Raster angle", &mut p.raster_angle_deg, 1.0, "deg");
            changed |= ui.checkbox(&mut p.cross_hatch, "Cross-hatch second pass").changed();
            changed |= drag(ui, "Sample step", &mut p.sample_step_mm, 0.02, "mm");
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag(ui, "Safe Z", &mut p.safe_z, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Fluting" => {
            let Some(mut p) = read_params::<FlutingParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Selected vector objects: {}", p.vector_ids.len()));
            let mut changed = false;
            egui::ComboBox::from_label("Ramp mode")
                .selected_text(match p.ramp_mode {
                    FluteRampMode::RampAtStart => "Ramp at start",
                    FluteRampMode::RampAtStartAndEnd => "Ramp at start & end",
                    FluteRampMode::FullLengthRamp => "Full-length ramp",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.ramp_mode, FluteRampMode::RampAtStart, "Ramp at start")
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.ramp_mode,
                            FluteRampMode::RampAtStartAndEnd,
                            "Ramp at start & end",
                        )
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.ramp_mode,
                            FluteRampMode::FullLengthRamp,
                            "Full-length ramp",
                        )
                        .changed();
                });
            egui::ComboBox::from_label("Ramp shape")
                .selected_text(match p.ramp_type {
                    FluteRampType::Linear => "Linear",
                    FluteRampType::SmoothCosine => "Smooth cosine",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.ramp_type, FluteRampType::Linear, "Linear")
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.ramp_type,
                            FluteRampType::SmoothCosine,
                            "Smooth cosine",
                        )
                        .changed();
                });
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, "Flute depth", &mut p.flute_depth_mm, 0.1, "mm");
            changed |= drag(ui, "Step-down", &mut p.step_down_mm, 0.1, "mm");
            changed |= drag(ui, "Ramp length", &mut p.ramp_length_mm, 0.5, "mm");
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10.0, "mm/min");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "V-Carve Inlay" => {
            let Some(mut p) = read_params::<VCarveInlayParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Selected vector objects: {}", p.vector_ids.len()));
            let mut changed = false;
            egui::ComboBox::from_label("Inlay part")
                .selected_text(match p.part {
                    InlayPart::FemaleSocket => "Female Socket",
                    InlayPart::MalePlug => "Male Plug (mirrored)",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(
                            &mut p.part,
                            InlayPart::FemaleSocket,
                            "Female Socket",
                        )
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.part,
                            InlayPart::MalePlug,
                            "Male Plug (mirrored)",
                        )
                        .changed();
                });
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, "Inlay engagement depth", &mut p.inlay_depth_mm, 0.1, "mm");
            if p.part == InlayPart::FemaleSocket {
                changed |= drag(ui, "Glue gap", &mut p.glue_gap_mm, 0.1, "mm");
            } else {
                changed |= drag(ui, "Surface clearance gap", &mut p.surface_gap_mm, 0.1, "mm");
                changed |= drag(ui, "Plug carrier margin", &mut p.plug_margin_mm, 0.5, "mm");
            }
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10.0, "mm/min");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Prism Carving" => {
            let Some(mut p) = read_params::<PrismCarvingParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Selected vector objects: {}", p.vector_ids.len()));
            ui.weak("Outward V-bit passes creating raised prism lettering.");
            let mut changed = false;
            changed |= drag(ui, "Start Z", &mut p.start_z, 0.1, "mm");
            changed |= drag(ui, "Prism depth", &mut p.prism_depth_mm, 0.1, "mm");
            changed |= drag(ui, "Step-down", &mut p.step_down_mm, 0.1, "mm");
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag(ui, "Clearance", &mut p.clearance_mm, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Moulding" => {
            let Some(mut p) = read_params::<MouldingParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Drive rails: {} | Profile pts: {}", p.vector_ids.len(), p.profile_rz.len()));
            let mut changed = false;
            changed |= drag(ui, "Step-over", &mut p.step_over_mm, 0.05, "mm");
            changed |= drag(ui, "Sample step", &mut p.sample_step_mm, 0.1, "mm");
            let mut flip = p.side_sign < 0.0;
            if ui.checkbox(&mut flip, "Sweep opposite rail side").changed() {
                p.side_sign = if flip { -1.0 } else { 1.0 };
                changed = true;
            }
            changed |= drag(ui, "Cutting feed", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Plunge feed", &mut p.plunge_rate, 10.0, "mm/min");
            changed |= drag(ui, "Safe Z", &mut p.safe_z, 0.5, "mm");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Photo V-Carve" => {
            let Some(mut p) = read_params::<PhotoVCarveParams>(ui, &op.params) else { return; };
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
            changed |= drag(ui, tr(lang, "Wysokość", "Height"), &mut p.height_mm, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Kąt linii", "Line angle"), &mut p.line_angle_deg, 1., "°");
            changed |= drag(ui, tr(lang, "Odstęp linii", "Line spacing"), &mut p.line_spacing_mm, 0.05, "mm");
            changed |= drag(ui, tr(lang, "Krok próbkowania", "Sample step"), &mut p.sample_step_mm, 0.05, "mm");
            changed |= drag(ui, tr(lang, "Min. głębokość", "Min depth"), &mut p.min_depth_mm, 0.05, "mm");
            changed |= drag(ui, tr(lang, "Maks. głębokość", "Max depth"), &mut p.max_depth_mm, 0.05, "mm");
            changed |= drag(ui, tr(lang, "Powierzchnia Z", "Start Z"), &mut p.start_z, 0.1, "mm");
            changed |= ui.checkbox(&mut p.invert, tr(lang, "Odwróć jasność", "Invert brightness")).changed();
            changed |= drag(ui, tr(lang, "Bezpieczne Z", "Safe Z"), &mut p.safe_z, 0.1, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            if changed { op.params = serde_json::to_value(&p).unwrap(); }
        }
        "Sketch Carve" => {
            let Some(mut p) = read_params::<SketchCarveParams>(ui, &op.params) else { return; };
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
                changed |= drag(ui, tr(lang, "Wysokość", "Height"), h, 0.1, "mm");
            }
            changed |= drag(ui, tr(lang, "Powierzchnia Z", "Surface Z"), &mut p.surface_z, 0.1, "mm");
            changed |= ui.add(egui::Slider::new(&mut p.edge_threshold, 0.05..=0.95)
                .text(tr(lang, "Próg krawędzi", "Edge threshold"))).changed();
            changed |= drag(ui, tr(lang, "Głębokość konturu", "Edge depth"), &mut p.edge_depth_mm, 0.05, "mm");
            changed |= drag(ui, tr(lang, "Odstęp kresek", "Hatch spacing"), &mut p.hatch_spacing_mm, 0.1, "mm");
            changed |= drag(ui, tr(lang, "Głębokość kresek", "Hatch depth"), &mut p.hatch_depth_mm, 0.05, "mm");
            changed |= drag(ui, tr(lang, "Kąt kresek", "Hatch angle"), &mut p.crosshatch_angle_deg, 1., "°");
            changed |= ui.add(egui::Slider::new(&mut p.darkness_threshold, 0.0..=1.0)
                .text(tr(lang, "Próg cieni", "Shadow threshold"))).changed();
            changed |= ui.checkbox(&mut p.crosshatch, tr(lang, "Kreskowanie krzyżowe", "Crosshatch")).changed();
            changed |= drag(ui, tr(lang, "Bezpieczne Z", "Safe Z"), &mut p.safe_z, 0.1, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            if changed { op.params = serde_json::to_value(&p).unwrap(); }
        }
        "Diamond Drag" => {
            let Some(mut p) = read_params::<DiamondDragParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Selected vector objects: {}", p.vector_ids.len()));
            ui.weak("Runs with spindle stopped (S0); depth sets spring preload compression.");
            let mut changed = false;
            changed |= drag(ui, "Surface Z", &mut p.surface_z, 0.1, "mm");
            changed |= drag(ui, "Spring preload", &mut p.spring_compression_mm, 0.05, "mm");
            changed |= drag(ui, "Safe Z", &mut p.safe_z, 0.5, "mm");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 25.0, "mm/min");
            changed |= drag(ui, "Plunge rate", &mut p.plunge_rate, 10.0, "mm/min");
            let mut lift = p.corner_lift_angle_deg.is_some();
            if ui.checkbox(&mut lift, "Corner lift on sharp turns").changed() {
                p.corner_lift_angle_deg = if lift { Some(45.0) } else { None };
                changed = true;
            }
            if let Some(ref mut ang) = p.corner_lift_angle_deg {
                changed |= drag(ui, "Lift angle threshold", ang, 1.0, "deg");
            }
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Laser Cut / Engrave" => {
            let Some(mut p) = read_params::<LaserProcessParams>(ui, &op.params) else {
                return;
            };
            ui.label(format!("Selected vector objects: {}", p.vector_ids.len()));
            ui.weak("Posts to GRBL and LinuxCNC (M4 S0 / S-word / M5).");
            let mut changed = false;
            egui::ComboBox::from_label("Laser mode")
                .selected_text(match p.mode {
                    LaserMode::Cut => "Cut (with optional kerf)",
                    LaserMode::Score => "Score / Line engrave",
                    LaserMode::FillHatch { .. } => "Fill Hatch (raster + overscan)",
                    LaserMode::RasterImage { .. } => "Raster Image (bitmap)",
                })
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut p.mode, LaserMode::Cut, "Cut (with optional kerf)")
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.mode,
                            LaserMode::Score,
                            "Score / Line engrave",
                        )
                        .changed();
                    changed |= ui
                        .selectable_value(
                            &mut p.mode,
                            LaserMode::FillHatch {
                                line_spacing_mm: 0.2,
                                angle_deg: 0.0,
                            },
                            "Fill Hatch (raster + overscan)",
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
                            "Raster Image (bitmap)",
                        )
                        .changed();
                });
            changed |= drag(ui, "Power", &mut p.power_percent, 1.0, "%");
            changed |= drag(ui, "Max S-value ($30)", &mut p.max_s_value, 10.0, "");
            changed |= ui
                .checkbox(&mut p.dynamic_power_m4, "Dynamic laser mode (M4)")
                .changed();
            changed |= drag(ui, "Speed", &mut p.feed_rate, 25.0, "mm/min");
            let mut passes_f = p.passes as f64;
            if drag(ui, "Passes", &mut passes_f, 1.0, "") {
                p.passes = passes_f.round().clamp(1.0, 50.0) as usize;
                changed = true;
            }
            changed |= drag(ui, "Z step per pass", &mut p.z_step_per_pass_mm, 0.1, "mm");
            changed |= drag(ui, "Focus Z", &mut p.focus_z, 0.1, "mm");
            match &mut p.mode {
                LaserMode::Cut => {
                    changed |= drag(ui, "Kerf width", &mut p.kerf_mm, 0.01, "mm");
                }
                LaserMode::Score => {}
                LaserMode::FillHatch {
                    line_spacing_mm,
                    angle_deg,
                } => {
                    changed |= drag(ui, "Hatch spacing", line_spacing_mm, 0.02, "mm");
                    changed |= drag(ui, "Hatch angle", angle_deg, 1.0, "deg");
                    changed |= drag(ui, "Overscan run-in", &mut p.overscan_mm, 0.2, "mm");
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
                        changed |= drag(ui, "Origin X", &mut origin[0], 0.5, "mm");
                        changed |= drag(ui, "Y", &mut origin[1], 0.5, "mm");
                    });
                    changed |= drag(ui, "Width", width_mm, 1.0, "mm");
                    changed |= drag(ui, "Height", height_mm, 1.0, "mm");
                    changed |= ui
                        .add(egui::Slider::new(threshold, 0..=255).text("Threshold"))
                        .changed();
                    changed |= drag(ui, "Overscan run-in", &mut p.overscan_mm, 0.2, "mm");
                }
            }
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Projected V-Carve" => {
            let Some(mut p) = read_params::<ProjectedVCarveParams>(ui, &op.params) else { return; };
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
                changed |= ui.selectable_value(&mut p.project_on_model, false,
                    tr(lang, "Płaszczyzna 2D", "2D plane")).changed();
                changed |= ui.selectable_value(&mut p.project_on_model, true,
                    tr(lang, "Projekcja 3D", "3D projection")).changed();
            });
            let mut origin = [p.origin_x, p.origin_y];
            changed |= bitmap_position(ui, lang, &mut origin, &mut p.width_mm);
            [p.origin_x, p.origin_y] = origin;
            changed |= drag(ui, tr(lang, "Obrót", "Rotation"), &mut p.rotation_deg, 1., "°");
            changed |= ui.add(egui::Slider::new(&mut p.threshold, 0..=255)
                .text(tr(lang, "Próg jasności", "Threshold"))).changed();
            changed |= ui.checkbox(&mut p.invert, tr(lang, "Odwróć obraz", "Invert image")).changed();
            changed |= drag(ui, tr(lang, "Maks. głębokość", "Max depth"), &mut p.max_depth, 0.05, "mm");
            changed |= drag(ui, tr(lang, "Zejście na przejście", "Step down"), &mut p.step_down, 0.05, "mm");
            changed |= engraving_feeds(ui, lang, op, &mut p.feed_rate, &mut p.plunge_rate);
            changed |= drag(ui, tr(lang, "Prześwit nad materiałem", "Clearance"), &mut p.clearance_mm, 0.5, "mm");
            if !p.project_on_model {
                changed |= drag(ui, tr(lang, "Powierzchnia Z", "Reference Z"), &mut p.reference_z, 0.1, "mm");
            }
            let mut accuracy = |ui: &mut egui::Ui| {
                changed |= ui.add(egui::DragValue::new(&mut p.row_step).range(1..=1024)
                    .prefix(tr(lang, "Krok wiersza w pikselach  ", "Row step in pixels  "))).changed();
                if p.project_on_model {
                    changed |= drag(ui, tr(lang, "Krok próbkowania", "Sampling step"), &mut p.sample_step_mm, 0.05, "mm");
                    changed |= drag(ui, tr(lang, "Maks. nachylenie", "Max slope"), &mut p.max_slope_deg, 1., "°");
                }
            };
            if mode == UiMode::Beginner {
                ui.collapsing(tr(lang, "Dokładność rastra", "Raster accuracy"), accuracy);
            } else { accuracy(ui); }
            if changed {
                op.params = serde_json::to_value(p).unwrap();
                if let Some(id) = id {
                    op.params["image_asset_id"] = serde_json::Value::String(id);
                }
            }
        }
        "3+2 Indexed" => {
            let Some(mut p) = read_params::<ThreePlusTwoParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "A angle", &mut p.a_deg, 0.5, "deg");
            changed |= drag(ui, "C angle", &mut p.c_deg, 0.5, "deg");
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.01, "");
            changed |= cusp_height_control(ui, &mut p.step_over_cusp_mm);
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "4+1 Indexed" => {
            let Some(mut p) = read_params::<FourPlusOneParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "A angle (fixed)", &mut p.a_deg, 0.5, "deg");
            ui.separator();
            ui.weak("C axis — stepped between passes:");
            changed |= drag(ui, "C start", &mut p.c_start_deg, 0.5, "deg");
            changed |= drag(ui, "C step", &mut p.c_step_deg, 0.5, "deg");
            changed |= drag(ui, "C range", &mut p.c_range_deg, 1.0, "deg");
            ui.separator();
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.01, "");
            changed |= cusp_height_control(ui, &mut p.step_over_cusp_mm);
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Adaptive Clearing" => {
            let Some(mut p) = read_params::<AdaptiveClearingParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "Max engagement", &mut p.max_engagement_deg, 1.0, "deg");
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= entry_mode_picker(ui, &mut p.entry_mode);
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Contour Parallel" => {
            let Some(mut p) = read_params::<ContourParallelParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Tolerance", &mut p.tolerance, 0.001, "mm");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Surface Normal 5-Axis" => {
            let Some(mut p) = read_params::<SurfaceNormal5AxisParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;

            ui.horizontal(|ui| {
                ui.label("Pattern:");
                egui::ComboBox::from_id_salt("5axis_pattern")
                    .selected_text(match p.pattern {
                        DrivePattern::Parallel => "Parallel",
                        DrivePattern::Rotary => "Rotary",
                        DrivePattern::Scallop => "Scallop",
                        DrivePattern::Spiral => "Spiral",
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Parallel, "Parallel")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Rotary, "Rotary")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Scallop, "Scallop")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut p.pattern, DrivePattern::Spiral, "Spiral")
                            .changed();
                    });
            });

            changed |= drag(ui, "Lead angle", &mut p.lead_angle, 0.5, "deg");
            changed |= drag(ui, "Tilt angle", &mut p.tilt_angle, 0.5, "deg");
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.01, "");
            changed |= cusp_height_control(ui, &mut p.step_over_cusp_mm);
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Tolerance", &mut p.tolerance, 0.001, "mm");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            // Surface Normal has no Z floor of its own — `break_through_mm`
            // is carried in the params for UI parity but ignored by
            // the generator. `wall_stock_mm` is the meaningful override.
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Swarf 5-Axis" => {
            let Some(mut p) = read_params::<Swarf5AxisParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "Z Top", &mut p.z_top, 0.1, "mm");
            changed |= drag(ui, "Z Bottom", &mut p.z_bottom, 0.1, "mm");
            let mut np = p.num_passes as f64;
            if drag(ui, "Passes", &mut np, 1.0, "") {
                p.num_passes = np.max(1.0) as usize;
                changed = true;
            }
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            ui.checkbox(&mut p.overhang_compensation, "Overhang compensation");
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Geodesic Parallel" => {
            let Some(mut p) = read_params::<GeodesicParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.1, "mm");
            changed |= cusp_height_control(ui, &mut p.step_over_cusp_mm);
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Tolerance", &mut p.tolerance, 0.001, "mm");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "5-Axis Pencil Tracing" => {
            let Some(mut p) = read_params::<PencilParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "Concavity Threshold", &mut p.threshold_deg, 1.0, "deg");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "5-Axis Drilling" => {
            let Some(mut p) = read_params::<DrillingParams>(ui, &op.params) else {
                return;
            };
            let mut changed = edit_holes(ui, &mut p.holes, model_aabb, false);

            ui.separator();
            // ── Cycle picker ────────────────────────────────────
            ui.horizontal(|ui| {
                ui.label("Cycle:");
                egui::ComboBox::from_id_salt("drill_cycle")
                    .selected_text(match p.cycle {
                        CycleType::Drill => "Drill (G81)",
                        CycleType::CounterBore => "Counter-bore (G82)",
                        CycleType::Peck => "Peck (G83)",
                        CycleType::ChipBreak => "Chip-break (G73)",
                        CycleType::Bore => "Bore (G85)",
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut p.cycle, CycleType::Drill, "Drill (G81)")
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::CounterBore,
                                "Counter-bore (G82)",
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::Peck,
                                "Peck (G83) — full retract",
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::ChipBreak,
                                "Chip-break (G73) — short retract",
                            )
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut p.cycle,
                                CycleType::Bore,
                                "Bore (G85) — feed both ways",
                            )
                            .changed();
                    });
            });
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");

            // Cycle-specific parameters. Each variant only shows the
            // controls it actually consumes so the UI doesn't drown the
            // user in irrelevant fields.
            match p.cycle {
                CycleType::CounterBore => {
                    changed |= drag(ui, "Dwell at bottom", &mut p.dwell, 0.1, "s");
                }
                CycleType::Peck | CycleType::ChipBreak => {
                    changed |= drag(ui, "Peck depth (0 = ¼ total)", &mut p.peck_depth, 0.1, "mm");
                    changed |= drag(ui, "Dwell after each peck", &mut p.dwell, 0.1, "s");
                    if p.cycle == CycleType::ChipBreak {
                        changed |= drag(
                            ui,
                            "Chip-break retract",
                            &mut p.chipbreak_retract,
                            0.05,
                            "mm",
                        );
                    }
                }
                CycleType::Drill | CycleType::Bore => {}
            }
            changed |= drag(
                ui,
                "Break-through (0 = stop at depth)",
                &mut p.break_through,
                0.1,
                "mm",
            );

            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Tapping" => {
            let Some(mut p) = read_params::<TappingParams>(ui, &op.params) else {
                return;
            };
            let mut changed = edit_holes(ui, &mut p.holes, model_aabb, false);
            ui.separator();
            changed |= drag(ui, "Thread pitch", &mut p.thread_pitch, 0.05, "mm/rev");
            changed |= drag(ui, "Tapping RPM (0 = operation RPM)", &mut p.spindle_rpm, 10.0, "rpm");
            changed |= drag(
                ui,
                "Peck depth (0 = full depth)",
                &mut p.peck_depth,
                0.1,
                "mm",
            );
            changed |= drag(ui, "Dwell at bottom", &mut p.dwell, 0.1, "s");
            ui.horizontal(|ui| {
                ui.label("Hand:");
                changed |= ui
                    .selectable_value(
                        &mut p.thread_direction,
                        ThreadDirection::RightHand,
                        "Right-hand",
                    )
                    .changed();
                changed |= ui
                    .selectable_value(
                        &mut p.thread_direction,
                        ThreadDirection::LeftHand,
                        "Left-hand",
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label("Mode:");
                changed |= ui.selectable_value(&mut p.tap_mode, TapMode::Rigid, "Rigid")
                    .on_hover_text("Requires spindle feedback and a configured rigid tapping cycle in the machine profile.")
                    .changed();
                changed |= ui.selectable_value(&mut p.tap_mode, TapMode::Floating, "Floating")
                    .on_hover_text("Requires a floating tap holder and a corresponding cycle in the selected controller.")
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
            let Some(mut p) = read_params::<ThreadMillingParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label("Thread type");
                changed |= ui.selectable_value(&mut p.internal, true, "Internal (bore)").changed();
                changed |= ui.selectable_value(&mut p.internal, false, "External (boss)").changed();
            });
            changed |= edit_holes(ui, &mut p.holes, model_aabb, true);
            ui.separator();
            if !tools.iter().any(|tool| tool.id == op.tool_id && matches!(tool.shape, ToolShape::ThreadMill { .. })) {
                ui.label("Select a Thread Mill in the Tool field.");
            }
            if p.internal {
                changed |= drag(ui, "Prepared pilot Ø", &mut p.pilot_diameter_mm, 0.05, "mm");
                changed |= drag(ui, "Major thread Ø", &mut p.thread_diameter, 0.05, "mm");
            } else {
                changed |= drag(ui, "Prepared boss Ø (major)", &mut p.thread_diameter, 0.05, "mm");
                changed |= drag(ui, "Minor thread Ø (root)", &mut p.minor_diameter_mm, 0.05, "mm");
                ui.weak("Provide radial clearance around the boss to the full cutting depth.");
            }
            changed |= drag(ui, "Thread pitch", &mut p.thread_pitch, 0.05, "mm/rev");
            changed |= drag(ui, "Thread length", &mut p.thread_depth, 0.1, "mm");
            changed |= drag(ui, "Tip to first tooth", &mut p.tooth_offset_mm, 0.05, "mm");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            let mut seg = p.segments_per_rev as f64;
            if drag(ui, "Minimum segments / rev", &mut seg, 1.0, "") {
                p.segments_per_rev = seg.max(8.0) as usize;
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.label("Cut:");
                if ui.selectable_label(p.climb, "Climb").clicked() && !p.climb {
                    p.climb = true;
                    changed = true;
                }
                if ui.selectable_label(!p.climb, "Conventional").clicked() && p.climb {
                    p.climb = false;
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Hand:");
                changed |= ui
                    .selectable_value(&mut p.thread_direction, ThreadDirection::RightHand, "Right")
                    .changed();
                changed |= ui
                    .selectable_value(&mut p.thread_direction, ThreadDirection::LeftHand, "Left")
                    .changed();
            });
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Pocket Clearing" => {
            let Some(mut p) = read_params::<PocketClearingParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            ui.label(format!(
                "Pockets: {} (use the Features panel to populate)",
                p.pockets.len()
            ));
            if !p.pockets.is_empty() && ui.button("Clear All Pockets").clicked() {
                p.pockets.clear();
                changed = true;
            }
            ui.separator();
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.01, "");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |= entry_mode_picker(ui, &mut p.entry_mode);
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Simultaneous 4-Axis" => {
            let Some(mut p) = read_params::<Simultaneous4AxisParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "Axial step-over", &mut p.step_over_axial, 0.1, "mm");
            changed |= drag(
                ui,
                "Angular resolution",
                &mut p.angular_resolution_deg,
                0.5,
                "deg",
            );
            changed |= drag(ui, "Tolerance", &mut p.tolerance, 0.001, "mm");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        "Simultaneous 5-Axis Roughing" => {
            let Some(mut p) = read_params::<MultiAxisRoughingParams>(ui, &op.params) else {
                return;
            };
            let mut changed = false;
            changed |= drag(ui, "Step-down", &mut p.step_down, 0.1, "mm");
            changed |= drag(ui, "Step-over", &mut p.step_over, 0.01, "");
            changed |= drag(ui, "Feed rate", &mut p.feed_rate, 10.0, "mm/min");
            ui.separator();
            ui.weak("Orientation sampling (uses machine A/C travel limits):");
            // A and C step counts. The strategy samples (A, C) at
            // these many evenly-spaced angles across the machine's
            // rotary travel and runs a 3+2 raster at each — that's
            // what makes the program actually use the full 5-axis
            // envelope instead of just rastering from above.
            ui.horizontal(|ui| {
                ui.label("A samples:");
                let mut a_steps = p.a_steps as f64;
                if ui.add(egui::DragValue::new(&mut a_steps).speed(1.0).range(1.0..=11.0))
                    .on_hover_text("Number of A-axis samples across the machine's full A travel.")
                    .changed()
                {
                    p.a_steps = a_steps.max(1.0) as usize;
                    changed = true;
                }
                ui.label("C samples:");
                let mut c_steps = p.c_steps as f64;
                if ui.add(egui::DragValue::new(&mut c_steps).speed(1.0).range(1.0..=12.0))
                    .on_hover_text("Number of C-axis samples across the machine's full C travel.\nFor a full-circle C trunnion, 4 = top + 3 cardinal sides per A.")
                    .changed()
                {
                    p.c_steps = c_steps.max(1.0) as usize;
                    changed = true;
                }
                ui.weak(format!("→ {} passes", p.a_steps * p.c_steps));
            });
            ui.separator();
            changed |= drag(ui, "Stock to leave", &mut p.stock_to_leave, 0.05, "mm");
            changed |= depth_controls(
                ui,
                p.stock_to_leave,
                &mut p.break_through_mm,
                &mut p.floor_stock_mm,
                &mut p.wall_stock_mm,
            );
            changed |=
                common_strategy_controls(ui, &mut p.direction, &mut p.z_range, &mut p.spring_pass);
            if changed {
                op.params = serde_json::to_value(&p).unwrap();
            }
        }
        _ => {
            ui.weak("(unknown strategy)");
        }
    }
}

/// Shared editor for the three depth-related overrides that almost
/// every roughing / finishing strategy now exposes:
///
/// - `break_through_mm`: how far past the part bottom to cut.
/// - `floor_stock_mm`:   axial skin override (None = use `stock_to_leave`).
/// - `wall_stock_mm`:    radial skin override (None = use `stock_to_leave`).
///
/// Renders in a single collapsible group so the per-strategy editor
/// stays uncluttered when the user doesn't want to touch them.
fn depth_controls(
    ui: &mut egui::Ui,
    base_skin: f64,
    break_through_mm: &mut f64,
    floor_stock_mm: &mut Option<f64>,
    wall_stock_mm: &mut Option<f64>,
) -> bool {
    let mut changed = false;
    ui.separator();
    ui.collapsing("Depth & skin", |ui| {
        changed |= drag(ui, "Break-through", break_through_mm, 0.1, "mm");
        ui.weak(
            "How far past the part floor the cutter dips on its last pass.\n\
             0 = stop at the bottom; >0 clears the burr on through-features.",
        );
        ui.add_space(4.0);

        // Floor skin override
        let mut has_floor = floor_stock_mm.is_some();
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut has_floor, "Floor skin (mm)")
                .on_hover_text(
                    "Axial skin override. Defaults to Stock-to-leave when off.\n\
                     Use 0 here with a non-zero wall skin to clear the floor\n\
                     while leaving extra material on vertical walls for the\n\
                     finishing pass.",
                )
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
                    .changed()
                {
                    changed = true;
                }
            }
        });

        // Wall skin override
        let mut has_wall = wall_stock_mm.is_some();
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut has_wall, "Wall skin (mm)")
                .on_hover_text(
                    "Radial skin override. Defaults to Stock-to-leave when off.\n\
                     Honoured by Contour Parallel / Pocket Clearing / Surface\n\
                     Normal / Geodesic; advisory for raster roughing strategies.",
                )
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
                    .changed()
                {
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Editor for the `EntryMode` enum used by roughing strategies that
/// support ramp / helical entry. Renders a three-button picker plus
/// the parameters relevant to the active mode (ramp angle, helix
/// radius / pitch). Returns `true` if anything changed.
fn entry_mode_picker(ui: &mut egui::Ui, mode: &mut EntryMode) -> bool {
    let mut changed = false;
    ui.separator();
    ui.weak("Entry mode:");
    ui.horizontal(|ui| {
        let is_plunge = matches!(mode, EntryMode::Plunge);
        let is_ramp = matches!(mode, EntryMode::Ramp { .. });
        let is_helix = matches!(mode, EntryMode::Helical { .. });
        if ui.selectable_label(is_plunge, "Plunge")
            .on_hover_text("Vertical descent at the plunge rate. Default. Fine for centre-cutting tools.")
            .clicked() && !is_plunge
        {
            *mode = EntryMode::Plunge;
            changed = true;
        }
        if ui.selectable_label(is_ramp, "Ramp")
            .on_hover_text("Descend at an angle while advancing along the cut direction. Safer for non-centre-cutting end mills.")
            .clicked() && !is_ramp
        {
            *mode = EntryMode::Ramp { angle_deg: 5.0 };
            changed = true;
        }
        if ui.selectable_label(is_helix, "Helical")
            .on_hover_text("Spiral down into the cut. Use inside closed pockets where a ramp can't start from outside material.")
            .clicked() && !is_helix
        {
            *mode = EntryMode::Helical { radius_mm: 2.0, pitch_mm: 0.5 };
            changed = true;
        }
    });
    match mode {
        EntryMode::Plunge => {}
        EntryMode::Ramp { angle_deg } => {
            changed |= drag(ui, "Ramp angle", angle_deg, 0.5, "deg");
        }
        EntryMode::Helical {
            radius_mm,
            pitch_mm,
        } => {
            changed |= drag(ui, "Helix radius", radius_mm, 0.1, "mm");
            changed |= drag(ui, "Helix pitch", pitch_mm, 0.05, "mm/rev");
        }
    }
    changed
}

/// Helper: labeled drag-value row. Returns true if changed.
fn edit_holes(
    ui: &mut egui::Ui,
    holes: &mut Vec<openmill_core::strategies::Hole>,
    model_aabb: Option<&parry3d::bounding_volume::Aabb>,
    inward_axis: bool,
) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label(format!("Holes: {}", holes.len()));
        if ui.button("Add Hole").clicked() {
            // Default the feature centre to the top of the loaded model or stock.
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
        if !holes.is_empty() && ui.button("Clear All").clicked() {
            holes.clear();
            changed = true;
        }
    });

    let mut remove_hole = None;
    for (h_idx, hole) in holes.iter_mut().enumerate() {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Hole {}", h_idx + 1));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("🗑").clicked() {
                        remove_hole = Some(h_idx);
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label("Pos:");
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
            ui.horizontal(|ui| {
                ui.label(if inward_axis { "Inward axis:" } else { "Outward axis:" });
                if ui
                    .add(
                        egui::DragValue::new(&mut hole.axis.x)
                            .speed(0.05)
                            .prefix("X "),
                    )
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
                    .changed()
                {
                    changed = true;
                }
            });
            changed |= drag(ui, "Depth", &mut hole.depth, 0.1, "mm");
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
}

fn drag(ui: &mut egui::Ui, label: &str, value: &mut f64, speed: f64, suffix: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(format!("{label}:"));
        let suffix_str = if suffix.is_empty() {
            String::new()
        } else {
            format!(" {suffix}")
        };
        changed = ui
            .add(egui::DragValue::new(value).speed(speed).suffix(suffix_str))
            .changed();
    });
    changed
}

/// Shared editor for every strategy's `CutDirection` + `ZRange` +
/// `SpringPass` fields. Returns `true` if the user edited anything so
/// the caller can re-serialise the params blob.
fn common_strategy_controls(
    ui: &mut egui::Ui,
    direction: &mut CutDirection,
    z_range: &mut ZRange,
    spring_pass: &mut SpringPass,
) -> bool {
    let mut changed = false;
    ui.separator();
    ui.weak("Cut direction & Z range:");

    // ── Direction picker ────────────────────────────────────────────
    ui.horizontal(|ui| {
        ui.label("Direction:");
        changed |= ui.selectable_value(direction, CutDirection::Climb, "Climb")
            .on_hover_text("Strategy's native direction — climb for every current strategy.")
            .changed();
        changed |= ui.selectable_value(direction, CutDirection::Conventional, "Conventional")
            .on_hover_text("Reverse every cutting pass as a post-pass. Useful on rigid manual machines where climb chatters.")
            .changed();
        changed |= ui.selectable_value(direction, CutDirection::Either, "Either")
            .on_hover_text("Leave the strategy's pattern alone.")
            .changed();
    });

    // ── Z range toggle + values ────────────────────────────────────
    let mut has_top = z_range.top_mm.is_some();
    let mut has_bot = z_range.bottom_mm.is_some();
    ui.horizontal(|ui| {
        if ui.checkbox(&mut has_top, "Top Z").changed() {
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
                .changed()
            {
                z_range.top_mm = Some(v);
                changed = true;
            }
        }
        ui.add_space(8.0);
        if ui.checkbox(&mut has_bot, "Bottom Z").changed() {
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
                .changed()
            {
                z_range.bottom_mm = Some(v);
                changed = true;
            }
        }
    });

    // ── Spring pass ─────────────────────────────────────────────────
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut spring_pass.enabled, "Spring pass")
            .on_hover_text("Re-cut the final pass at reduced feed to clean up cutter deflection.")
            .changed()
        {
            changed = true;
        }
        if spring_pass.enabled {
            ui.label("× feed:");
            if ui
                .add(
                    egui::DragValue::new(&mut spring_pass.feed_fraction)
                        .speed(0.05)
                        .range(0.05..=1.0),
                )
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
fn cusp_height_control(ui: &mut egui::Ui, cusp_mm: &mut Option<f64>) -> bool {
    let mut changed = false;
    let mut enabled = cusp_mm.is_some();
    ui.horizontal(|ui| {
        if ui.checkbox(&mut enabled, "Use cusp height")
            .on_hover_text("Specify the surface scallop height directly. Overrides Step-over for ball/bull tools.")
            .changed()
        {
            *cusp_mm = if enabled { Some(cusp_mm.unwrap_or(0.02)) } else { None };
            changed = true;
        }
        if let Some(v) = cusp_mm.as_mut() {
            if ui.add(egui::DragValue::new(v).speed(0.005).range(0.001..=1.0).suffix(" mm")).changed() {
                changed = true;
            }
        }
    });
    changed
}

fn read_params<T: Default + serde::Serialize + serde::de::DeserializeOwned>(
    ui: &mut egui::Ui,
    value: &serde_json::Value,
) -> Option<T> {
    match openmill_core::decode_params(value) {
        Ok(params) => Some(params),
        Err(error) => {
            ui.colored_label(egui::Color32::RED, format!("Invalid parameters: {error:#}"));
            None
        }
    }
}

fn engraving_feeds(ui: &mut egui::Ui, lang: Lang, op: &mut Operation,
                   feed: &mut f64, plunge: &mut f64) -> bool {
    let (mut f, mut entry) = crate::generate::engraving_feeds(op, *feed, *plunge);
    let cut = drag(ui, tr(lang, "Posuw roboczy", "Cutting feed"), &mut f, 10., "mm/min");
    let down = drag(ui, tr(lang, "Posuw wgłębny", "Plunge feed"), &mut entry, 10., "mm/min");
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
    let mut changed = drag(ui, tr(lang, "Szerokość", "Width"), width, 0.1, "mm");
    changed |= drag(ui, tr(lang, "Początek X", "Origin X"), &mut origin[0], 0.1, "mm");
    changed |= drag(ui, tr(lang, "Początek Y", "Origin Y"), &mut origin[1], 0.1, "mm");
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
