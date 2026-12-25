//! Machine + Tool library tabs.
//!
//! Top-tab content for the `Machine` and `Tools` selections. Both render a
//! full-window panel with their own sub-layouts.

use std::path::PathBuf;

use eframe::egui;
use openmill_core::*;
use openmill_post::POST_PROCESSOR_NAMES;

use super::{
    theme::{
        primary_button, setting_label_with_tier, should_show_setting, tier_badge, tr, UiMode,
        ACCENT_AMBER, ACCENT_DANGER, ACCENT_YELLOW,
    },
    tooltips::{tip_for, tool_shape_tip},
    OpenMillApp,
};

fn tool_reference(job: &Job, id: u32) -> Option<&str> {
    for op in &job.operations {
        if op.tool_id == id || ["/flat_bottom/clearing/tool_id", "/surface_projection/finish/tool_id"]
            .iter().any(|key| op.params.pointer(key).and_then(|v| v.as_u64()) == Some(u64::from(id)))
        {
            return Some(&op.name);
        }
    }
    job.machine_travel_reference.as_ref()
        .filter(|reference| reference.tool_machine_z.contains_key(&id))
        .map(|_| "Z")
}

/// Import the active magazine only. Resolve and verify every change before
/// replacing the project list, keeping unrelated project slots and local feeds.
pub(super) fn import_assigned_tools(job: &mut Job, doc: &ToolLibraryDocument) -> anyhow::Result<usize> {
    let imported = doc.assigned_tools(&job.machine.name, job.material_id.as_deref())?;
    let count = imported.len();
    let mut next = job.tools.clone();
    for tool in imported {
        if let Some(slot) = next.iter_mut().find(|t| t.id == tool.id) {
            if let Some(owner) = tool_reference(job, tool.id) {
                anyhow::ensure!(
                    slot.shape == tool.shape && slot.flutes == tool.flutes
                        && slot.shank_diameter == tool.shank_diameter
                        && slot.overall_length == tool.overall_length && slot.holder == tool.holder
                        && slot.tool_change_gcode == tool.tool_change_gcode
                        && slot.library.as_ref().is_none_or(|a| tool.library.as_ref().is_some_and(|b| a.tool_uid == b.tool_uid)),
                    "T{} · {}. Choose a different slot or reassign this tool before import.",
                    tool.id, owner
                );
            }
            *slot = tool;
        } else {
            next.push(tool);
        }
    }
    let mut seen = std::collections::HashSet::new();
    for link in next.iter().filter_map(|tool| tool.library.as_ref()) {
        anyhow::ensure!(seen.insert(&link.tool_uid),
            "Tool '{}' already has another T number. Resolve its assignment before import.", link.tool_uid);
    }
    job.tools = next;
    Ok(count)
}

fn free_slot(job: &Job, id: u32) -> bool {
    id > 0 && !job.tools.iter().any(|tool| tool.id == id) && tool_reference(job, id).is_none()
}

#[test]
fn import_assigned_tools_keeps_operation_feeds_and_omp_sources() {
    let mut job = Job { material_id: Some("hardwood".into()), ..Job::default() };
    let mut doc = ToolLibraryDocument::from_legacy_tools(
        &job.tools, &job.machine.name, &MaterialLibrary::default());
    let recipe = doc.cutting_data.iter_mut().find(|row| row.tool_uid == "legacy-tool-1"
        && row.material_id == "hardwood").unwrap();
    recipe.feed_rate = 1234.5;
    recipe.step_down_mm = 0.75;
    recipe.machine_id = Some(job.machine.name.clone());
    job.operations.push(serde_json::from_value(serde_json::json!({
        "name":"Medalion","tool_id":1,"strategy":"Outline V-Carve",
        "params":{"flat_bottom":{"clearing":{"tool_id":2}}},
        "feed_rate":456., "spindle_speed":10000., "enabled":true
    })).unwrap());
    let before = job.state_snapshot().unwrap();
    let mut bad = doc.clone();
    bad.tools[1].shape = bad.tools[0].shape.clone();
    assert!(import_assigned_tools(&mut job, &bad).unwrap_err().to_string().contains("Medalion"));
    assert_eq!(job.state_snapshot().unwrap(), before);
    bad.assignments.clear();
    assert!(import_assigned_tools(&mut job, &bad).is_err());
    assert_eq!(job.state_snapshot().unwrap(), before);
    assert_eq!(import_assigned_tools(&mut job, &doc).unwrap(), 2);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tools.omp");
    crate::bundle::save_bundle(&file, &job, None).unwrap();
    let saved = crate::bundle::load_bundle(&file).unwrap().job;
    let tool = &saved.tools[0];
    let preset = &tool.presets[tool.default_preset.unwrap()];
    assert_eq!(preset.feed_rate, 1234.5);
    assert_eq!(preset.cutting.as_ref().unwrap().step_down_mm, 0.75);
    assert_eq!(saved.operations[0].feed_rate, 456.);
    assert_eq!(saved.tools, job.tools);
    assert!(preset.applies_to(&job.machine.name));
    assert!(!preset.applies_to("other machine"));
    assert!(!free_slot(&job, 0));
    assert!(!free_slot(&job, 1));
    assert!(free_slot(&job, 3));
    job.tools.clear();
    assert!(!free_slot(&job, 2)); // Clearing tool, even if its definition is missing.
}

fn set_shape_diameter(shape: &mut ToolShape, d: f64) {
    match shape {
        ToolShape::FlatEnd { diameter, .. }
        | ToolShape::BallEnd { diameter, .. }
        | ToolShape::BullNose { diameter, .. }
        | ToolShape::ChamferMill { diameter, .. }
        | ToolShape::Drill { diameter, .. }
        | ToolShape::Lollipop { diameter, .. }
        | ToolShape::Dovetail { diameter, .. }
        | ToolShape::ThreadMill { diameter, .. } => *diameter = d,
        ToolShape::TaperedMill { .. } | ToolShape::TaperedBallNose { .. } => {} // Derived from tip and angle.
        ToolShape::DiamondDrag { tip_radius_mm, .. } => *tip_radius_mm = (d * 0.5).max(0.05),
        ToolShape::FormTool { profile, .. } => {
            let max_r = profile.iter().map(|&(_, r)| r).fold(0.0f64, f64::max).max(0.05);
            let factor = (d * 0.5).max(0.05) / max_r;
            for (_, r) in profile.iter_mut() {
                *r = (*r * factor).max(0.05);
            }
        }
    }
}

fn set_shape_flute_length(shape: &mut ToolShape, fl: f64) {
    match shape {
        ToolShape::FlatEnd { flute_length, .. }
        | ToolShape::BallEnd { flute_length, .. }
        | ToolShape::BullNose { flute_length, .. }
        | ToolShape::ChamferMill { flute_length, .. }
        | ToolShape::Drill { flute_length, .. }
        | ToolShape::TaperedMill { flute_length, .. }
        | ToolShape::TaperedBallNose { flute_length, .. }
        | ToolShape::Lollipop { flute_length, .. }
        | ToolShape::Dovetail { flute_length, .. }
        | ToolShape::ThreadMill { flute_length, .. }
        | ToolShape::DiamondDrag { flute_length, .. }
        | ToolShape::FormTool { flute_length, .. } => *flute_length = fl,
    }
}

impl OpenMillApp {
    pub(super) fn show_machine_tab(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(tr(lang, "Biblioteka maszyn", "Machine library"));
            ui.separator();

            ui.horizontal(|ui| {
                if ui.add(primary_button(tr(lang, "Dodaj maszynę", "Add machine"))).clicked() {
                    let mut machine = openmill_core::kinematics::default_machines::default_trunnion_config();
                    let base = machine.name.clone();
                    for number in 2.. {
                        if !self.machine_library.machines.iter().any(|m| m.name.eq_ignore_ascii_case(&machine.name)) {
                            break;
                        }
                        machine.name = format!("{base} {number}");
                    }
                    machine.id.clear();
                    machine.id = machine.stable_id();
                    self.machine_library.add(machine);
                }
                if ui.button(tr(lang, "Zapisz bibliotekę", "Save library")).clicked() {
                    match self.machine_library.save_all("machines") {
                        Ok(()) => self.log.push(
                            tr(lang, "Zapisano bibliotekę maszyn.", "Machine library saved.").into(),
                        ),
                        Err(error) => self.log.push(format!(
                            "{}: {error:#}",
                            tr(lang, "Błąd zapisu biblioteki maszyn", "Machine library save failed")
                        )),
                    }
                }
                if ui.button(tr(lang, "Wczytaj ponownie", "Reload from disk")).clicked() {
                    match MachineLibrary::load("machines") {
                        Ok(library) => {
                            self.machine_library = library;
                            self.log.push(
                                tr(lang, "Wczytano ponownie bibliotekę maszyn.", "Machine library reloaded.").into(),
                            );
                        }
                        Err(error) => self.log.push(format!(
                            "{}: {error:#}",
                            tr(lang, "Błąd odczytu biblioteki maszyn", "Machine library reload failed")
                        )),
                    }
                }
            });

            ui.separator();

            let show_streamer = should_show_setting(
                self.ui_mode,
                UiMode::Advanced,
                self.streamer_ui.use_tcp_bridge || self.streamer_ui.last_report.is_some(),
            );
            if show_streamer {
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Advanced, lang);
                    ui.collapsing(
                        tr(
                            lang,
                            "Transmisja CNC (GRBL / FluidNC · E15F)",
                            "CNC Streamer (GRBL / FluidNC · E15F)",
                        ),
                        |ui| {
                            ui.colored_label(
                                ACCENT_AMBER,
                                tr(
                                    lang,
                                    "⚠ Nie uruchamiaj na fizycznej maszynie bez próby na sucho (air-cut).",
                                    "⚠ Never run on a physical machine without an air-cut test.",
                                ),
                            );
                            ui.horizontal(|ui| {
                                ui.radio_value(
                                    &mut self.streamer_ui.use_tcp_bridge,
                                    false,
                                    tr(lang, "Loopback (test)", "Loopback (dry-run)"),
                                );
                                ui.radio_value(
                                    &mut self.streamer_ui.use_tcp_bridge,
                                    true,
                                    "TCP Bridge (FluidNC / Wi-Fi)",
                                );
                            });
                            if self.streamer_ui.use_tcp_bridge {
                                ui.horizontal(|ui| {
                                    ui.label(tr(lang, "Adres TCP:", "TCP address:"));
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.streamer_ui.tcp_addr)
                                            .desired_width(180.0)
                                            .hint_text("192.168.4.1:23"),
                                    );
                                });
                            }
                            ui.checkbox(
                                &mut self.streamer_ui.check_work_offset,
                                tr(
                                    lang,
                                    "Sprawdź offset WCS (G54–G59)",
                                    "Verify WCS offset (G54–G59)",
                                ),
                            );
                            ui.horizontal_wrapped(|ui| {
                                let send_label = if self.streamer_ui.use_tcp_bridge {
                                    tr(lang, "Wyślij NC (TCP)", "Stream NC (TCP)")
                                } else {
                                    tr(lang, "Test Loopback NC", "Test Loopback NC")
                                };
                                if ui.add(primary_button(send_label)).clicked() {
                                    if let Err(err) = self.action_stream_current_nc() {
                                        self.streamer_ui.last_error = Some(format!("{err:#}"));
                                        self.log.push(format!(
                                            "{}: {err:#}",
                                            tr(lang, "Błąd transmisji CNC", "CNC Streamer error")
                                        ));
                                    }
                                }
                                for (label, byte) in [
                                    (tr(lang, "Status ?", "Status ?"), b'?'),
                                    (tr(lang, "Pauza !", "Hold !"), b'!'),
                                    (tr(lang, "Wznów ~", "Resume ~"), b'~'),
                                    ("Reset Ctrl-X", 0x18),
                                ] {
                                    if ui.button(label).clicked() {
                                        if let Err(err) = self.action_streamer_realtime(byte) {
                                            self.streamer_ui.last_error = Some(format!("{err:#}"));
                                            self.log.push(format!(
                                                "{}: {err:#}",
                                                tr(lang, "Błąd transmisji CNC", "CNC Streamer error")
                                            ));
                                        }
                                    }
                                }
                            });
                            if let Some(ref rep) = self.streamer_ui.last_report {
                                ui.label(egui::RichText::new(rep).color(ACCENT_YELLOW));
                            }
                            if let Some(ref st) = self.streamer_ui.last_status {
                                ui.small(format!("{}: {st}", tr(lang, "Status", "Status")));
                            }
                            if let Some(ref err) = self.streamer_ui.last_error {
                                ui.colored_label(ACCENT_DANGER, err);
                            }
                        },
                    )
                    .header_response
                    .on_hover_text(tip_for("machine_streamer", lang));
                });
                ui.separator();
            }

            let mut to_delete = None;
            let mut activate_machine: Option<MachineConfig> = None;
            let ui_mode = self.ui_mode;
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (idx, machine) in self.machine_library.machines.iter_mut().enumerate() {
                    let _id = ui.make_persistent_id(format!("machine_{idx}"));
                    ui.group(|ui| {
                        // ── Header row ──────────────────────────────────
                        ui.horizontal(|ui| {
                            ui.heading(&machine.name);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(tr(lang, "Usuń", "Delete")).clicked() {
                                        to_delete = Some(idx);
                                    }
                                    if ui
                                        .button(tr(lang, "Użyj w projekcie", "Use in job"))
                                        .on_hover_text(tr(
                                            lang,
                                            "Ustawia tę maszynę jako aktywną i aktualizuje powiązane narzędzia E2.",
                                            "Sets this machine active for the job and resolves linked E2 tools.",
                                        ))
                                        .clicked()
                                    {
                                        activate_machine = Some(machine.clone());
                                    }
                                },
                            );
                        });

                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "Nazwa:", "Name:"));
                            ui.text_edit_singleline(&mut machine.name);
                        });
                        ui.horizontal(|ui| {
                            let hint = machine.stable_id();
                            ui.label("ID:");
                            ui.add(
                                egui::TextEdit::singleline(&mut machine.id)
                                    .desired_width(200.0)
                                    .hint_text(hint),
                            );
                        });

                        ui.separator();

                        // ── Post-Processor Selection ────────────────────
                        ui.group(|ui| {
                            ui.strong(tr(lang, "Postprocesor", "Post-Processor"));

                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Kontroler:", "Controller:"),
                                    tip_for("machine_controller", lang),
                                );
                                egui::ComboBox::from_id_salt(format!("post_sel_{idx}"))
                                    .selected_text(&machine.post_processor)
                                    .show_ui(ui, |ui| {
                                        for &name in POST_PROCESSOR_NAMES {
                                            if ui.selectable_value(
                                                &mut machine.post_processor,
                                                name.to_string(),
                                                name,
                                            ).changed() {
                                                machine.post_config.rigid_tapping_enabled = false;
                                            }
                                        }
                                    })
                                    .response
                                    .on_hover_text(tip_for("machine_controller", lang));
                            });

                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Numer programu:", "Program Number:"),
                                    tip_for("machine_program_number", lang),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut machine.post_config.program_number)
                                        .speed(1.0),
                                )
                                .on_hover_text(tip_for("machine_program_number", lang));
                            });

                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Układ WCS:", "Work Offset:"),
                                    tip_for("machine_work_offset", lang),
                                );
                                egui::ComboBox::from_id_salt(format!("wcs_{idx}"))
                                    .selected_text(&machine.post_config.work_offset)
                                    .show_ui(ui, |ui| {
                                        for wcs in &["G54", "G55", "G56", "G57", "G58", "G59"] {
                                            ui.selectable_value(
                                                &mut machine.post_config.work_offset,
                                                wcs.to_string(),
                                                *wcs,
                                            );
                                        }
                                    })
                                    .response
                                    .on_hover_text(tip_for("machine_work_offset", lang));
                            });

                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Jednostki:", "Units:"),
                                    tip_for("machine_units", lang),
                                );
                                let is_metric = machine.post_config.units == Units::Metric;
                                if ui
                                    .selectable_label(is_metric, tr(lang, "Metryczne (G21)", "Metric (G21)"))
                                    .on_hover_text(tip_for("machine_units", lang))
                                    .clicked()
                                {
                                    machine.post_config.units = Units::Metric;
                                }
                                if ui
                                    .selectable_label(!is_metric, tr(lang, "Calowe (G20)", "Imperial (G20)"))
                                    .on_hover_text(tip_for("machine_units", lang))
                                    .clicked()
                                {
                                    machine.post_config.units = Units::Imperial;
                                }
                            });
                            ui.horizontal(|ui| {
                                tier_badge(ui, UiMode::Standard, lang);
                                ui.checkbox(
                                    &mut machine.post_config.xy_arcs,
                                    tr(lang, "Łuki XY G02/G03 (0,01 mm)", "XY arcs G02/G03 (0.01 mm)"),
                                )
                                .on_hover_text(tip_for("machine_xy_arcs", lang));
                            });
                            if machine.post_processor == "Mach3" {
                                if should_show_setting(ui_mode, UiMode::Advanced, machine.post_config.mach3_dwell_in_ms) {
                                    ui.horizontal(|ui| {
                                        tier_badge(ui, UiMode::Advanced, lang);
                                        ui.checkbox(
                                            &mut machine.post_config.mach3_dwell_in_ms,
                                            tr(lang, "Czas postoju G4 w milisekundach", "G4 dwell in milliseconds"),
                                        )
                                        .on_hover_text(tip_for("machine_mach3_dwell_ms", lang));
                                    });
                                }
                                if should_show_setting(ui_mode, UiMode::Advanced, machine.post_config.mach3_inverse_time) {
                                    ui.horizontal(|ui| {
                                        tier_badge(ui, UiMode::Advanced, lang);
                                        ui.checkbox(
                                            &mut machine.post_config.mach3_inverse_time,
                                            tr(lang, "Użyj G93 do ruchów ciągłych", "Use G93 for continuous moves"),
                                        )
                                        .on_hover_text(tip_for("machine_mach3_inverse_time", lang));
                                    });
                                }
                            }
                            if machine.post_processor == "Centroid"
                                && should_show_setting(ui_mode, UiMode::Advanced, machine.post_config.centroid_inverse_seconds)
                            {
                                ui.horizontal(|ui| {
                                    tier_badge(ui, UiMode::Advanced, lang);
                                    ui.checkbox(
                                        &mut machine.post_config.centroid_inverse_seconds,
                                        tr(lang, "G93 w odwrotności sekund", "G93 in inverse seconds"),
                                    )
                                    .on_hover_text(tip_for("machine_centroid_inverse_seconds", lang));
                                });
                            }
                            if matches!(machine.post_processor.as_str(), "GRBL" | "FluidNC")
                                && should_show_setting(
                                    ui_mode,
                                    UiMode::Advanced,
                                    (machine.post_config.planner_min_feed - 1.0).abs() > 1e-6,
                                )
                            {
                                ui.horizontal(|ui| {
                                    setting_label_with_tier(
                                        ui,
                                        UiMode::Advanced,
                                        lang,
                                        tr(lang, "Minimalny posuw planera", "Planner minimum feed"),
                                        tip_for("machine_planner_min_feed", lang),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut machine.post_config.planner_min_feed)
                                            .speed(0.05)
                                            .range(0.0..=f64::INFINITY)
                                            .suffix(" mm/min"),
                                    )
                                    .on_hover_text(tip_for("machine_planner_min_feed", lang));
                                });
                            }
                            if matches!(machine.post_processor.as_str(), "LinuxCNC" | "Mach4" | "Fanuc" | "Centroid")
                                && should_show_setting(ui_mode, UiMode::Advanced, machine.post_config.rigid_tapping_enabled)
                            {
                                ui.horizontal(|ui| {
                                    tier_badge(ui, UiMode::Advanced, lang);
                                    ui.checkbox(
                                        &mut machine.post_config.rigid_tapping_enabled,
                                        tr(
                                            lang,
                                            "Sterownik ma skonfigurowane gwintowanie sztywne",
                                            "Controller configured for rigid tapping",
                                        ),
                                    )
                                    .on_hover_text(tip_for("machine_rigid_tapping", lang));
                                });
                            }
                        });

                        ui.separator();

                        // ── Axis Limits & Kinematics ────────────────────
                        let default_rot_feed = openmill_core::kinematics::types::DEFAULT_ROTARY_FEED_DEG_MIN;
                        let (has_a_custom, has_c_custom) = match &machine.axes {
                            KinematicType::TableTable { a_axis, c_axis } => (
                                (machine.rotary_feed_limits[0] - default_rot_feed).abs() > 1e-4
                                    || (a_axis.min_angle.to_degrees() + 120.0).abs() > 1e-2
                                    || (a_axis.max_angle.to_degrees() - 120.0).abs() > 1e-2
                                    || a_axis.home_angle.abs() > 1e-4,
                                (machine.rotary_feed_limits[1] - default_rot_feed).abs() > 1e-4
                                    || (c_axis.min_angle.to_degrees() + 360.0).abs() > 1e-2
                                    || (c_axis.max_angle.to_degrees() - 360.0).abs() > 1e-2
                                    || c_axis.home_angle.abs() > 1e-4,
                            ),
                        };
                        let show_a = should_show_setting(ui_mode, UiMode::Advanced, has_a_custom);
                        let show_c = should_show_setting(ui_mode, UiMode::Expert, has_c_custom);
                        let show_rotary = show_a || show_c;

                        let mut draw_linear_limits = |ui: &mut egui::Ui| {
                            ui.group(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Limity osi liniowych (mm)", "Linear Axis Limits (mm)"),
                                    tip_for("machine_linear_limits", lang),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(tr(lang, "Posuw szybki do estymacji", "Rapid feed for estimates"));
                                    ui.add(
                                        egui::DragValue::new(&mut machine.rapid_feed_mm_min)
                                            .speed(10.0)
                                            .range(0.000_001..=f64::INFINITY)
                                            .suffix(" mm/min"),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label(tr(lang, "Czas zmiany narzędzia", "Tool change time"));
                                    ui.add(
                                        egui::DragValue::new(&mut machine.tool_change_seconds)
                                            .speed(0.1)
                                            .range(0.0..=f64::INFINITY)
                                            .suffix(" s"),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("X:");
                                    ui.add(
                                        egui::DragValue::new(&mut machine.travel_limits.x.0)
                                            .speed(1.0)
                                            .suffix(" min"),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut machine.travel_limits.x.1)
                                            .speed(1.0)
                                            .suffix(" max"),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Y:");
                                    ui.add(
                                        egui::DragValue::new(&mut machine.travel_limits.y.0)
                                            .speed(1.0)
                                            .suffix(" min"),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut machine.travel_limits.y.1)
                                            .speed(1.0)
                                            .suffix(" max"),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Z:");
                                    ui.add(
                                        egui::DragValue::new(&mut machine.travel_limits.z.0)
                                            .speed(1.0)
                                            .suffix(" min"),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut machine.travel_limits.z.1)
                                            .speed(1.0)
                                            .suffix(" max"),
                                    );
                                });
                            });
                        };

                        let mut draw_rotary_kinematics = |ui: &mut egui::Ui| {
                            ui.group(|ui| {
                                ui.strong(tr(lang, "Kinematyka obrotowa", "Rotary Kinematics"));
                                if show_a {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(
                                            ui,
                                            UiMode::Advanced,
                                            lang,
                                            &format!("A {}", tr(lang, "maks. posuw", "max feed")),
                                            tip_for("machine_rotary_a", lang),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut machine.rotary_feed_limits[0])
                                                .speed(10.0)
                                                .range(0.000_001..=f64::INFINITY)
                                                .suffix(" °/min"),
                                        );
                                    });
                                }
                                if show_c {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(
                                            ui,
                                            UiMode::Expert,
                                            lang,
                                            &format!("C {}", tr(lang, "maks. posuw", "max feed")),
                                            tip_for("machine_rotary_c", lang),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut machine.rotary_feed_limits[1])
                                                .speed(10.0)
                                                .range(0.000_001..=f64::INFINITY)
                                                .suffix(" °/min"),
                                        );
                                    });
                                }
                                match &mut machine.axes {
                                    KinematicType::TableTable { a_axis, c_axis } => {
                                        ui.label(tr(
                                            lang,
                                            "Stół-Stół (kołyska A-C)",
                                            "Table-Table (A-C Trunnion)",
                                        ));
                                        if show_a {
                                            ui.horizontal(|ui| {
                                                tier_badge(ui, UiMode::Advanced, lang);
                                                ui.collapsing(
                                                    tr(lang, "Oś A (Przechył)", "A Axis (Tilt)"),
                                                    |ui| {
                                                        let mut min = a_axis.min_angle.to_degrees();
                                                        let mut max = a_axis.max_angle.to_degrees();
                                                        let mut home = a_axis.home_angle.to_degrees();
                                                        ui.horizontal(|ui| {
                                                            ui.label(tr(lang, "Zakres:", "Range:"));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut min)
                                                                        .speed(1.0)
                                                                        .suffix("°"),
                                                                )
                                                                .changed()
                                                            {
                                                                a_axis.min_angle = min.to_radians();
                                                            }
                                                            ui.label(tr(lang, "do", "to"));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut max)
                                                                        .speed(1.0)
                                                                        .suffix("°"),
                                                                )
                                                                .changed()
                                                            {
                                                                a_axis.max_angle = max.to_radians();
                                                            }
                                                        });
                                                        ui.horizontal(|ui| {
                                                            ui.label(tr(lang, "Baza:", "Home:"));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut home)
                                                                        .speed(1.0)
                                                                        .suffix("°"),
                                                                )
                                                                .changed()
                                                            {
                                                                a_axis.home_angle = home.to_radians();
                                                            }
                                                        });
                                                    },
                                                )
                                                .header_response
                                                .on_hover_text(tip_for("machine_rotary_a", lang));
                                            });
                                        }
                                        if show_c {
                                            ui.horizontal(|ui| {
                                                tier_badge(ui, UiMode::Expert, lang);
                                                ui.collapsing(
                                                    tr(lang, "Oś C (Obrót)", "C Axis (Rotate)"),
                                                    |ui| {
                                                        let mut min = c_axis.min_angle.to_degrees();
                                                        let mut max = c_axis.max_angle.to_degrees();
                                                        let mut home = c_axis.home_angle.to_degrees();
                                                        ui.horizontal(|ui| {
                                                            ui.label(tr(lang, "Zakres:", "Range:"));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut min)
                                                                        .speed(1.0)
                                                                        .suffix("°"),
                                                                )
                                                                .changed()
                                                            {
                                                                c_axis.min_angle = min.to_radians();
                                                            }
                                                            ui.label(tr(lang, "do", "to"));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut max)
                                                                        .speed(1.0)
                                                                        .suffix("°"),
                                                                )
                                                                .changed()
                                                            {
                                                                c_axis.max_angle = max.to_radians();
                                                            }
                                                        });
                                                        ui.horizontal(|ui| {
                                                            ui.label(tr(lang, "Baza:", "Home:"));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut home)
                                                                        .speed(1.0)
                                                                        .suffix("°"),
                                                                )
                                                                .changed()
                                                            {
                                                                c_axis.home_angle = home.to_radians();
                                                            }
                                                        });
                                                    },
                                                )
                                                .header_response
                                                .on_hover_text(tip_for("machine_rotary_c", lang));
                                            });
                                        }
                                    }
                                }
                            });
                        };

                        if show_rotary {
                            ui.columns(2, |cols| {
                                draw_linear_limits(&mut cols[0]);
                                draw_rotary_kinematics(&mut cols[1]);
                            });
                        } else {
                            draw_linear_limits(ui);
                        }

                        let has_custom_pivot = machine.pivot_offset.norm() > 1e-4
                            && (machine.pivot_offset - nalgebra::Vector3::new(0.0, 0.0, -50.0))
                                .norm()
                                > 1e-4;
                        if should_show_setting(ui_mode, UiMode::Expert, has_custom_pivot) {
                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Expert,
                                    lang,
                                    tr(lang, "Odsunięcie punktu obrotu (mm):", "Pivot Offset (mm):"),
                                    tip_for("machine_pivot_offset", lang),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut machine.pivot_offset.x)
                                        .speed(0.1)
                                        .suffix(" X"),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut machine.pivot_offset.y)
                                        .speed(0.1)
                                        .suffix(" Y"),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut machine.pivot_offset.z)
                                        .speed(0.1)
                                        .suffix(" Z"),
                                );
                            });
                        }
                        if should_show_setting(ui_mode, UiMode::Expert, !machine.geometry.is_empty()) {
                            ui.push_id(("machine_geometry", idx), |ui| {
                                ui.horizontal(|ui| {
                                    tier_badge(ui, UiMode::Expert, lang);
                                    ui.collapsing(tr(lang, "Geometria maszyny", "Machine geometry"), |ui| {
                                        super::machine_geometry::edit_geometry(
                                            ui,
                                            &mut machine.geometry,
                                            super::StockUnits::Mm,
                                            lang,
                                        );
                                    })
                                    .header_response
                                    .on_hover_text(tip_for("machine_geometry_bodies", lang));
                                });
                            });
                        }
                    });
                    ui.add_space(10.0);
                }
            });

            if let Some(machine) = activate_machine {
                if self.job.machine.name != machine.name {
                    self.job.machine_travel_reference = None;
                }
                self.job.machine = machine;
                self.log.push(format!(
                    "{} \"{}\".",
                    tr(lang, "Aktywna maszyna projektu:", "Active machine for this job:"),
                    self.job.machine.name
                ));
                self.on_active_machine_changed();
            }

            if let Some(idx) = to_delete {
                if let Err(error) = self.machine_library.remove("machines", idx) {
                    self.log.push(format!(
                        "{}: {error:#}",
                        tr(lang, "Nie można usunąć maszyny", "Cannot delete machine")
                    ));
                }
            }
        });
    }

    pub(super) fn show_tools_tab(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        egui::SidePanel::left("tool_list_panel")
            .width_range(200.0..=300.0)
            .show(ctx, |ui| {
                ui.heading(tr(lang, "Biblioteka narzędzi", "Tool library"));
                ui.separator();

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (i, tool) in self.job.tools.iter().enumerate() {
                        let selected = self.selected_tool == Some(i);
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(selected, format!("T{} — {}", tool.id, tool.name))
                                .clicked()
                            {
                                self.selected_tool = Some(i);
                            }
                        });
                    }
                });

                ui.separator();
                if ui.add(primary_button(tr(lang, "Dodaj narzędzie", "Add tool"))).clicked() {
                    let mut next_id = self.job.tools.iter().map(|t| t.id).max().unwrap_or(0).wrapping_add(1).max(1);
                    while !free_slot(&self.job, next_id) || PathBuf::from("tools").join(format!("tool_{next_id}.json")).exists() {
                        next_id = next_id.wrapping_add(1).max(1);
                    }
                    let tool = Tool::flat_end(next_id, tr(lang, "Nowe narzędzie", "New Tool"), 6.0, 20.0);
                    if let Err(error) = Self::save_tool_to_dir(&tool) {
                        self.log.push(format!(
                            "{}: {error:#}",
                            tr(lang, "Nie można zapisać narzędzia w bibliotece", "Cannot save new tool to library")
                        ));
                    }
                    self.job.tools.push(tool);
                    self.selected_tool = Some(self.job.tools.len() - 1);
                }
                let show_tool_lib_v1 = should_show_setting(
                    self.ui_mode,
                    UiMode::Advanced,
                    self.tool_library_doc.is_some()
                        || self.job.tools.iter().any(|t| t.library.is_some()),
                );
                if show_tool_lib_v1 {
                    ui.horizontal(|ui| {
                        tier_badge(ui, UiMode::Advanced, lang);
                        if ui
                            .button(tr(lang, "Eksport v1", "Export v1"))
                            .on_hover_text(tip_for("tool_library_export_v1", lang))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("OpenMill Tool Library v1", &["json"])
                                .set_file_name("tool_library_v1.json")
                                .save_file()
                            {
                                let mat_lib = MaterialLibrary::default();
                                let doc = self.tool_library_doc.clone().unwrap_or_else(|| {
                                    ToolLibraryDocument::from_legacy_tools(
                                        &self.job.tools,
                                        &self.job.machine.name,
                                        &mat_lib,
                                    )
                                });
                                match doc
                                    .export_json()
                                    .and_then(|j| persistence::write_atomic(&path, j.as_bytes()))
                                {
                                    Ok(()) => self.log.push(format!(
                                        "{} {}",
                                        tr(lang, "Wyeksportowano bibliotekę v1 do", "Exported ToolLibrary v1 to"),
                                        path.display()
                                    )),
                                    Err(e) => self.log.push(format!(
                                        "{}: {e}",
                                        tr(lang, "Błąd eksportu biblioteki narzędzi", "ToolLibrary export failed")
                                    )),
                                }
                            }
                        }
                        if ui
                            .button(tr(lang, "Import v1", "Import v1"))
                            .on_hover_text(tip_for("tool_library_import_v1", lang))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("OpenMill Tool Library v1", &["json"])
                                .pick_file()
                            {
                                let result = std::fs::read_to_string(&path)
                                    .map_err(anyhow::Error::from)
                                    .and_then(|s| ToolLibraryDocument::import_json(&s))
                                    .and_then(|doc| {
                                        let count = import_assigned_tools(&mut self.job, &doc)?;
                                        Ok((doc, count))
                                    });
                                match result {
                                    Ok((doc, count)) => {
                                        self.tool_library_doc = Some(doc);
                                        self.selected_tool =
                                            self.job.tools.iter().position(|t| t.library.is_some());
                                        self.log.push(format!(
                                            "{} · {} · {}",
                                            self.job.machine.name,
                                            tr(lang, "Wczytane narzędzia", "Imported tools"),
                                            count
                                        ));
                                    }
                                    Err(e) => self.log.push(format!(
                                        "{}: {e:#}",
                                        tr(lang, "Błąd importu biblioteki narzędzi", "ToolLibrary import failed")
                                    )),
                                }
                            }
                        }
                    });
                }
                if should_show_setting(
                    self.ui_mode,
                    UiMode::Advanced,
                    self.shared_lib_status.is_some(),
                ) {
                    ui.separator();
                    setting_label_with_tier(
                        ui,
                        UiMode::Advanced,
                        lang,
                        tr(lang, "Pakiet zespołu (E15C)", "Team Package (E15C)"),
                        tip_for("tool_shared_library", lang),
                    );
                    ui.checkbox(
                        &mut self.shared_lib_read_only,
                        tr(lang, "Tylko do odczytu (ReadOnly)", "Read-only package"),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .button(tr(lang, "Eksportuj FNV", "Export FNV"))
                            .on_hover_text(tr(
                                lang,
                                "Zapisz współdzielony pakiet JSON z sumą kontrolną FNV-1a.",
                                "Export checksummed SharedLibraryPackage JSON (FNV-1a).",
                            ))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("KestrelCAM Shared Library", &["json"])
                                .set_file_name("shared_library.json")
                                .save_file()
                            {
                                if let Err(err) = self.action_export_shared_library(
                                    &path,
                                    "team-catalog",
                                    "1.0",
                                    self.shared_lib_read_only,
                                ) {
                                    self.shared_lib_status = Some(format!("{err:#}"));
                                    self.log.push(format!(
                                        "{}: {err:#}",
                                        tr(
                                            lang,
                                            "Błąd eksportu pakietu współdzielonego",
                                            "SharedLibrary export failed",
                                        )
                                    ));
                                }
                            }
                        }
                        if ui
                            .button(tr(lang, "Importuj / Scal", "Import / Merge"))
                            .on_hover_text(tr(
                                lang,
                                "Weryfikuje FNV-1a, tworzy fork dla ReadOnly i scala narzędzia bez nadpisywania.",
                                "Verifies FNV-1a, forks ReadOnly packages, and merges non-destructively.",
                            ))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("KestrelCAM Shared Library", &["json"])
                                .pick_file()
                            {
                                if let Err(err) = self.action_import_shared_library(&path) {
                                    self.shared_lib_status = Some(format!("{err:#}"));
                                    self.log.push(format!(
                                        "{}: {err:#}",
                                        tr(
                                            lang,
                                            "Błąd importu pakietu współdzielonego",
                                            "SharedLibrary import failed",
                                        )
                                    ));
                                }
                            }
                        }
                    });
                    if let Some(ref st) = self.shared_lib_status {
                        ui.small(st);
                    }
                }
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let mut save_requested = false;
            let mut delete_requested = false;
            let mut apply_tool_lib_requested = false;
            let mut init_e2_doc_requested = false;
            if let Some(idx) = self.selected_tool {
                if idx < self.job.tools.len() {
                    let current_id = self.job.tools[idx].id;
                    let owner = tool_reference(&self.job, current_id).map(str::to_owned);
                    let mut requested_id = current_id;
                    let selected_profile = self
                        .design
                        .selected
                        .first()
                        .and_then(|id| self.job.vectors.entities.iter().find(|e| &e.id == id))
                        .and_then(|e| e.paths.first().map(|p| (e.transform, p.clone())));
                    let mut form_import_log: Option<String> = None;
                    let mut imported_form_shape: Option<ToolShape> = None;
                    let active_machine_name = self.job.machine.name.clone();
                    let active_material_id = self
                        .job
                        .material_id
                        .clone()
                        .unwrap_or_else(|| "hardwood".into());
                    let machine_names: Vec<String> = {
                        let mut names = vec![active_machine_name.clone()];
                        for m in &self.machine_library.machines {
                            if !names.iter().any(|n| n == &m.name) {
                                names.push(m.name.clone());
                            }
                        }
                        names
                    };
                    let ui_mode = self.ui_mode;
                    ui.columns(2, |cols| {
                        // Left Column: Parameters
                        cols[0].group(|ui| {
                            egui::ScrollArea::vertical().id_salt("tool_params_scroll").show(ui, |ui| {
                            ui.heading(tr(lang, "Parametry narzędzia", "Tool Parameters"));
                            ui.separator();
                            let tool = &mut self.job.tools[idx];

                            let mut ge_changed = false;
                            if let Some(link) = &mut tool.library {
                                ui.label(format!("UID · {}", link.tool_uid));
                                ui.horizontal(|ui| {
                                    ui.label(tr(lang, "Grupa:", "Group:"));
                                    ge_changed |= ui.text_edit_singleline(&mut link.group).changed();
                                });
                                ui.weak(tr(lang, "Zmiany zachowasz w OMP lub przez Export v1.",
                                    "Save changes in OMP or use Export v1."));
                            }
                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Nazwa:", "Name:"),
                                    tip_for("tool_name", lang),
                                );
                                ge_changed |= ui.text_edit_singleline(&mut tool.name).changed();
                            });
                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Numer T:", "ID / T-Number:"),
                                    tip_for("tool_id", lang),
                                );
                                ui.add_enabled(
                                    owner.is_none(),
                                    egui::DragValue::new(&mut requested_id).range(1..=u32::MAX),
                                )
                                .on_hover_text(tip_for("tool_id", lang));
                                if let Some(name) = &owner {
                                    ui.weak(format!("{} · {name}", tr(lang, "W użyciu", "In use")));
                                }
                            });

                            ui.separator();
                            setting_label_with_tier(
                                ui,
                                UiMode::Standard,
                                lang,
                                tr(lang, "Geometria:", "Geometry:"),
                                tool_shape_tip(&tool.shape).tip(lang),
                            );
                            egui::ComboBox::from_id_salt("edit_tool_type")
                                .selected_text(tool_shape_tip(&tool.shape).label(lang))
                                .show_ui(ui, |ui| {
                                    let d = tool.shape.diameter();
                                    let fl = tool.shape.flute_length();
                                    let shapes: [(&str, bool, ToolShape); 12] = [
                                        ("tool_shape_flat_end", matches!(tool.shape, ToolShape::FlatEnd { .. }), ToolShape::FlatEnd { diameter: d, flute_length: fl }),
                                        ("tool_shape_ball_end", matches!(tool.shape, ToolShape::BallEnd { .. }), ToolShape::BallEnd { diameter: d, flute_length: fl }),
                                        ("tool_shape_bull_nose", matches!(tool.shape, ToolShape::BullNose { .. }), ToolShape::BullNose { diameter: d, corner_radius: 1.0, flute_length: fl }),
                                        ("tool_shape_chamfer_mill", matches!(tool.shape, ToolShape::ChamferMill { .. }), ToolShape::ChamferMill { tip_diameter: 0.1, diameter: d, taper_angle: 90.0, flute_length: fl }),
                                        ("tool_shape_drill", matches!(tool.shape, ToolShape::Drill { .. }), ToolShape::Drill { diameter: d, point_angle: 118.0, flute_length: fl }),
                                        ("tool_shape_tapered_mill", matches!(tool.shape, ToolShape::TaperedMill { .. }), ToolShape::TaperedMill { tip_diameter: 1.0, taper_angle: 3.0, flute_length: fl }),
                                        ("tool_shape_tapered_ball_nose", matches!(tool.shape, ToolShape::TaperedBallNose { .. }), ToolShape::TaperedBallNose { tip_radius: 0.5, side_angle_deg: 5.0, flute_length: fl }),
                                        ("tool_shape_lollipop", matches!(tool.shape, ToolShape::Lollipop { .. }), ToolShape::Lollipop { diameter: d, neck_diameter: d * 0.7, flute_length: fl }),
                                        ("tool_shape_dovetail", matches!(tool.shape, ToolShape::Dovetail { .. }), ToolShape::Dovetail { diameter: d, width: (d * 0.5).min(fl), angle: 30.0, flute_length: fl }),
                                        ("tool_shape_thread_mill", matches!(tool.shape, ToolShape::ThreadMill { .. }), ToolShape::ThreadMill { diameter: d, pitch: 1.5, num_teeth: 1, flute_length: fl }),
                                        ("tool_shape_diamond_drag", matches!(tool.shape, ToolShape::DiamondDrag { .. }), ToolShape::DiamondDrag { included_angle_deg: 120.0, tip_radius_mm: 0.1, spring_preload_mm: 1.0, flute_length: fl }),
                                        ("tool_shape_form_tool", matches!(tool.shape, ToolShape::FormTool { .. }), ToolShape::FormTool { name: "Roundover".into(), profile: vec![(0.0, 1.0), (fl * 0.5, (d * 0.5).max(3.0)), (fl, (d * 0.5).max(3.0))], flute_length: fl }),
                                    ];
                                    for (tip_key, is_sel, candidate) in shapes {
                                        let entry = super::tooltips::lookup(tip_key).expect("registered tool shape");
                                        if ui
                                            .selectable_label(is_sel, entry.label(lang))
                                            .on_hover_text(entry.tip(lang))
                                            .clicked()
                                        {
                                            tool.shape = candidate;
                                            ge_changed = true;
                                        }
                                    }
                                })
                                .response
                                .on_hover_text(tool_shape_tip(&tool.shape).tip(lang));

                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Średnica:", "Diameter:"),
                                    tip_for("tool_diameter", lang),
                                );
                                let mut d = tool.shape.diameter();
                                if matches!(tool.shape, ToolShape::TaperedMill { .. } | ToolShape::TaperedBallNose { .. }) {
                                    ui.label(format!("{d:.3} mm"));
                                } else if ui
                                    .add(egui::DragValue::new(&mut d).speed(0.1).range(0.001..=10000.).suffix(" mm"))
                                    .on_hover_text(tip_for("tool_diameter", lang))
                                    .changed()
                                {
                                    set_shape_diameter(&mut tool.shape, d);
                                    ge_changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Standard,
                                    lang,
                                    tr(lang, "Długość robocza:", "Flute length:"),
                                    tip_for("tool_flute_length", lang),
                                );
                                let mut fl = tool.shape.flute_length();
                                if ui
                                    .add(egui::DragValue::new(&mut fl).speed(0.1).suffix(" mm"))
                                    .on_hover_text(tip_for("tool_flute_length", lang))
                                    .changed()
                                {
                                    set_shape_flute_length(&mut tool.shape, fl);
                                    ge_changed = true;
                                }
                            });

                            match &mut tool.shape {
                                ToolShape::BullNose { corner_radius, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Promień naroża:", "Corner radius:"), tip_for("tool_corner_radius", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(corner_radius).speed(0.1).suffix(" mm")).on_hover_text(tip_for("tool_corner_radius", lang)).changed();
                                    });
                                }
                                ToolShape::ChamferMill { tip_diameter, taper_angle, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Śr. wierzchołka:", "Tip diameter:"), tip_for("tool_tip_diameter", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(tip_diameter).speed(0.1).suffix(" mm")).on_hover_text(tip_for("tool_tip_diameter", lang)).changed();
                                    });
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Kąt pełny:", "Included angle:"), tip_for("tool_taper_angle", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(taper_angle).speed(1.0).range(0.01..=179.99).suffix("°")).on_hover_text(tip_for("tool_taper_angle", lang)).changed();
                                    });
                                }
                                ToolShape::Drill { point_angle, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Kąt wierzchołka:", "Point angle:"), tip_for("tool_point_angle", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(point_angle).speed(1.0).suffix("°")).on_hover_text(tip_for("tool_point_angle", lang)).changed();
                                    });
                                }
                                ToolShape::TaperedMill { tip_diameter, taper_angle, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Śr. wierzchołka:", "Tip diameter:"), tip_for("tool_tip_diameter", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(tip_diameter).speed(0.1).suffix(" mm")).on_hover_text(tip_for("tool_tip_diameter", lang)).changed();
                                    });
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Kąt na stronę:", "Side angle:"), tip_for("tool_taper_angle", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(taper_angle).speed(0.1).range(0.0..=89.99).suffix("°")).on_hover_text(tip_for("tool_taper_angle", lang)).changed();
                                    });
                                }
                                ToolShape::TaperedBallNose { tip_radius, side_angle_deg, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Promień końcówki:", "Tip radius:"), tip_for("tool_tip_radius", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(tip_radius).speed(0.05).range(0.05..=50.0).suffix(" mm")).on_hover_text(tip_for("tool_tip_radius", lang)).changed();
                                    });
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Kąt boku:", "Side angle:"), tip_for("tool_side_angle_deg", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(side_angle_deg).speed(0.2).range(0.1..=45.0).suffix("°")).on_hover_text(tip_for("tool_side_angle_deg", lang)).changed();
                                    });
                                }
                                ToolShape::Lollipop { neck_diameter, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Średnica szyjki:", "Neck diameter:"), tip_for("tool_neck_diameter", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(neck_diameter).speed(0.1).suffix(" mm")).on_hover_text(tip_for("tool_neck_diameter", lang)).changed();
                                    });
                                }
                                ToolShape::Dovetail { width, angle, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Wysokość podcięcia:", "Axial slot width:"), tip_for("tool_width", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(width).speed(0.1).suffix(" mm")).on_hover_text(tip_for("tool_width", lang)).changed();
                                    });
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Kąt od osi:", "Angle from axis:"), tip_for("tool_angle", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(angle).speed(1.0).range(0.0..=89.99).suffix("°")).on_hover_text(tip_for("tool_angle", lang)).changed();
                                    });
                                }
                                ToolShape::ThreadMill { pitch, num_teeth, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Skok gwintu:", "Pitch:"), tip_for("tool_pitch", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(pitch).speed(0.01).suffix(" mm")).on_hover_text(tip_for("tool_pitch", lang)).changed();
                                    });
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Liczba zębów:", "Teeth:"), tip_for("tool_num_teeth", lang));
                                        let mut nt = *num_teeth as f64;
                                        if ui.add(egui::DragValue::new(&mut nt).speed(1.0)).on_hover_text(tip_for("tool_num_teeth", lang)).changed() {
                                            *num_teeth = nt.max(1.0) as usize;
                                            ge_changed = true;
                                        }
                                    });
                                }
                                ToolShape::DiamondDrag { included_angle_deg, tip_radius_mm, spring_preload_mm, .. } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Kąt pełny:", "Included angle:"), tip_for("tool_taper_angle", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(included_angle_deg).speed(1.0).range(30.0..=150.0).suffix("°")).on_hover_text(tip_for("tool_taper_angle", lang)).changed();
                                    });
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Promień końcówki:", "Tip radius:"), tip_for("tool_tip_radius", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(tip_radius_mm).speed(0.01).range(0.02..=2.0).suffix(" mm")).on_hover_text(tip_for("tool_tip_radius", lang)).changed();
                                    });
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Ugięcie sprężyny:", "Spring preload:"), tip_for("tool_spring_preload_mm", lang));
                                        ge_changed |= ui.add(egui::DragValue::new(spring_preload_mm).speed(0.05).range(0.1..=5.0).suffix(" mm")).on_hover_text(tip_for("tool_spring_preload_mm", lang)).changed();
                                    });
                                }
                                ToolShape::FormTool { name, profile, flute_length } => {
                                    ui.horizontal(|ui| {
                                        setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Profil:", "Profile:"), tip_for("tool_form_profile", lang));
                                        ge_changed |= ui.text_edit_singleline(name).changed();
                                    });
                                    let mut remove_pt = None;
                                    let can_remove = profile.len() > 2;
                                    for (pi, (h, r)) in profile.iter_mut().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.label(format!("#{pi}"));
                                            ge_changed |= ui
                                                .add(
                                                    egui::DragValue::new(h)
                                                        .speed(0.1)
                                                        .range(0.0..=500.0)
                                                        .prefix("H: ")
                                                        .suffix(" mm"),
                                                )
                                                .changed();
                                            ge_changed |= ui
                                                .add(
                                                    egui::DragValue::new(r)
                                                        .speed(0.1)
                                                        .range(0.0..=250.0)
                                                        .prefix("R: ")
                                                        .suffix(" mm"),
                                                )
                                                .changed();
                                            if can_remove && ui.small_button("×").clicked() {
                                                remove_pt = Some(pi);
                                            }
                                        });
                                    }
                                    if let Some(pi) = remove_pt {
                                        profile.remove(pi);
                                        ge_changed = true;
                                    }
                                    ui.horizontal(|ui| {
                                        if ui.small_button(tr(lang, "+ Punkt", "+ Point")).clicked() {
                                            let (last_h, last_r) = profile.last().copied().unwrap_or((0.0, 2.0));
                                            profile.push((last_h + 2.0, last_r));
                                            ge_changed = true;
                                        }
                                        if ui
                                            .add_enabled(
                                                selected_profile.is_some(),
                                                egui::Button::new(tr(
                                                    lang,
                                                    "Importuj profil z wektora 2D",
                                                    "Import profile from 2D vector",
                                                ))
                                                .small(),
                                            )
                                            .clicked()
                                        {
                                            if let Some((xform, path)) = &selected_profile {
                                                let imported = path
                                                    .flatten(0.05, *xform)
                                                    .and_then(|pts| {
                                                        ToolShape::form_tool_from_polyline(name.clone(), &pts)
                                                    });
                                                match imported {
                                                    Ok(new_shape) => {
                                                        imported_form_shape = Some(new_shape);
                                                        ge_changed = true;
                                                        form_import_log = Some(tr(
                                                            lang,
                                                            "Zaimportowano profil narzędzia kształtowego.",
                                                            "Imported form tool profile.",
                                                        ).into());
                                                    }
                                                    Err(err) => {
                                                        form_import_log = Some(format!(
                                                            "{}: {err}",
                                                            tr(lang, "Błąd importu profilu", "Profile import error")
                                                        ));
                                                    }
                                                }
                                            }
                                        }
                                    });
                                    if let Some(&(max_h, _)) = profile.last() {
                                        if max_h > 1e-6 {
                                            *flute_length = max_h;
                                        }
                                    }
                                }
                                _ => {}
                            }

                            ge_changed |= ui.horizontal(|ui| {
                                setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Długość całkowita:", "Overall length:"), tip_for("tool_overall_length", lang));
                                ui.add(egui::DragValue::new(&mut tool.overall_length).speed(1.0).suffix(" mm")).on_hover_text(tip_for("tool_overall_length", lang)).changed()
                            }).inner;
                            ge_changed |= ui.horizontal(|ui| {
                                setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Średnica chwytu:", "Shank diameter:"), tip_for("tool_shank_diameter", lang));
                                ui.add(egui::DragValue::new(&mut tool.shank_diameter).speed(0.1).suffix(" mm")).on_hover_text(tip_for("tool_shank_diameter", lang)).changed()
                            }).inner;
                            ge_changed |= ui.horizontal(|ui| {
                                setting_label_with_tier(ui, UiMode::Standard, lang, tr(lang, "Liczba ostrzy:", "Flutes:"), tip_for("tool_flutes", lang));
                                let mut f = tool.flutes as f64;
                                let r = ui.add(egui::DragValue::new(&mut f).speed(1.0).range(1.0..=12.0)).on_hover_text(tip_for("tool_flutes", lang));
                                if r.changed() { tool.flutes = f.max(1.0) as u32; }
                                r.changed()
                            }).inner;

                            // ── Feed-and-speed presets ────────────────────────
                            ui.separator();
                            ui.horizontal(|ui| {
                                tier_badge(ui, UiMode::Standard, lang);
                                ui.collapsing(
                                    format!(
                                        "{} ({})",
                                        tr(lang, "Presety skrawania", "Feed/Speed Presets"),
                                        tool.presets.len()
                                    ),
                                    |ui| {
                                        ui.horizontal(|ui| {
                                            if ui.button(tr(lang, "➕ Dodaj pusty", "➕ Add Empty")).clicked() {
                                                tool.presets.push(FeedSpeedPreset {
                                                    name: tr(lang, "Nowy preset", "New Preset").into(),
                                                    material: String::new(),
                                                    spindle_rpm: 10000.0,
                                                    feed_rate: 0.05 * tool.flutes as f64 * 10000.0,
                                                    plunge_rate: 200.0,
                                                    coolant: Coolant::None,
                                                    notes: String::new(),
                                                    cutting: None,
                                                });
                                                if tool.default_preset.is_none() {
                                                    tool.default_preset = Some(tool.presets.len() - 1);
                                                }
                                                ge_changed = true;
                                            }
                                            if ui
                                                .button(tr(lang, "✨ Zestaw startowy", "✨ Load Starter Set"))
                                                .on_hover_text(tr(
                                                    lang,
                                                    "Zastępuje presety zestawem wyliczonym ze średnicy i liczby ostrzy.",
                                                    "Replace presets with a starter set computed from this tool's diameter and flute count.",
                                                ))
                                                .clicked()
                                            {
                                                tool.presets = starter_presets_for(tool.shape.diameter(), tool.flutes);
                                                tool.default_preset = if tool.presets.is_empty() { None } else { Some(0) };
                                                ge_changed = true;
                                            }
                                            if !tool.presets.is_empty()
                                                && ui.button(tr(lang, "🗑 Wyczyść", "🗑 Clear All")).clicked()
                                            {
                                                tool.presets.clear();
                                                tool.default_preset = None;
                                                ge_changed = true;
                                            }
                                        });

                                        let mut to_remove: Option<usize> = None;
                                        let mut new_default: Option<usize> = None;
                                        for (p_idx, preset) in tool.presets.iter_mut().enumerate() {
                                            let is_default = tool.default_preset == Some(p_idx);
                                            ui.group(|ui| {
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .selectable_label(is_default, "★")
                                                        .on_hover_text(tr(lang, "Ustaw jako domyślny preset", "Set as default preset"))
                                                        .clicked()
                                                    {
                                                        new_default = Some(p_idx);
                                                        ge_changed = true;
                                                    }
                                                    ge_changed |= ui.text_edit_singleline(&mut preset.name).changed();
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        if ui.small_button("🗑").clicked() {
                                                            to_remove = Some(p_idx);
                                                        }
                                                    });
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(lang, "Materiał:", "Material:"));
                                                    ge_changed |= ui.text_edit_singleline(&mut preset.material).changed();
                                                });
                                                if let Some(cut) = &preset.cutting {
                                                    ui.weak(format!(
                                                        "{} · {} {:.3} mm · {} {:.1}%",
                                                        cut.machine_id.as_deref().unwrap_or("*"),
                                                        tr(lang, "Zejście", "Step down"),
                                                        cut.step_down_mm,
                                                        tr(lang, "Krok boczny", "Stepover"),
                                                        cut.stepover_ratio * 100.0
                                                    ));
                                                }
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(lang, "Obroty:", "Spindle:"));
                                                    ge_changed |= ui.add(egui::DragValue::new(&mut preset.spindle_rpm).speed(10.0).suffix(" RPM")).changed();
                                                    ui.label(tr(lang, "Posuw:", "Feed:"));
                                                    ge_changed |= ui.add(egui::DragValue::new(&mut preset.feed_rate).speed(10.0).suffix(" mm/min")).changed();
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(lang, "Wgłębny:", "Plunge:"));
                                                    ge_changed |= ui.add(egui::DragValue::new(&mut preset.plunge_rate).speed(10.0).suffix(" mm/min")).changed();
                                                    ui.label(tr(lang, "Chłodzenie:", "Coolant:"));
                                                    egui::ComboBox::from_id_salt(format!("preset_coolant_{p_idx}"))
                                                        .selected_text(preset.coolant.label())
                                                        .show_ui(ui, |ui| {
                                                            for c in [Coolant::None, Coolant::Mist, Coolant::Flood, Coolant::MistFlood, Coolant::Through] {
                                                                if ui.selectable_value(&mut preset.coolant, c, c.label()).changed() {
                                                                    ge_changed = true;
                                                                }
                                                            }
                                                        });
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(lang, "Notatki:", "Notes:"));
                                                    ge_changed |= ui.text_edit_singleline(&mut preset.notes).changed();
                                                });
                                                let chip_load = if tool.flutes > 0 && preset.spindle_rpm > 0.0 {
                                                    preset.feed_rate / (tool.flutes as f64 * preset.spindle_rpm)
                                                } else {
                                                    0.0
                                                };
                                                let vc = std::f64::consts::PI * tool.shape.diameter() * preset.spindle_rpm / 1000.0;
                                                ui.weak(format!(
                                                    "{}: {chip_load:.4} {} | Vc: {vc:.1} m/min",
                                                    tr(lang, "Posuw/ząb", "Chip load"),
                                                    tr(lang, "mm/ząb", "mm/tooth")
                                                ));
                                            });
                                        }
                                        if let Some(i) = to_remove {
                                            tool.presets.remove(i);
                                            // Fix up default index after removal.
                                            tool.default_preset = match tool.default_preset {
                                                Some(d) if d == i => if tool.presets.is_empty() { None } else { Some(0) },
                                                Some(d) if d > i => Some(d - 1),
                                                other => other,
                                            };
                                            ge_changed = true;
                                        }
                                        if let Some(i) = new_default {
                                            tool.default_preset = Some(i);
                                        }
                                    },
                                )
                                .header_response
                                .on_hover_text(tip_for("tool_presets", lang));
                            });

                            // ── Material & Machine Cutting Data (E2) ──────────
                            let has_cutting_data = tool.library.is_some()
                                || tool.presets.iter().any(|p| p.cutting.is_some())
                                || self.tool_library_doc.is_some();
                            if should_show_setting(ui_mode, UiMode::Advanced, has_cutting_data) {
                                ui.separator();
                                ui.horizontal(|ui| {
                                    tier_badge(ui, UiMode::Advanced, lang);
                                    ui.collapsing(
                                        tr(
                                            lang,
                                            "Dane skrawania (materiał × maszyna)",
                                            "Material & Machine Cutting Data (E2)",
                                        ),
                                        |ui| {
                                            let uid = tool
                                                .library
                                                .as_ref()
                                                .map(|l| l.tool_uid.clone())
                                                .unwrap_or_else(|| format!("legacy-tool-{}", tool.id));
                                            if self.tool_library_doc.is_none() {
                                                ui.weak(tr(
                                                    lang,
                                                    "Zainicjuj strukturę biblioteki E2 z bieżących narzędzi, aby edytować fz, Vc i numery T dla maszyn.",
                                                    "Initialize the E2 library document from job tools to edit chip load, Vc, and per-machine T-numbers.",
                                                ));
                                                if ui
                                                    .button(tr(lang, "Inicjalizuj dane E2", "Initialize E2 Data"))
                                                    .on_hover_text(tip_for("tool_cutting_data", lang))
                                                    .clicked()
                                                {
                                                    init_e2_doc_requested = true;
                                                }
                                            }
                                            if let Some(doc) = self.tool_library_doc.as_mut() {
                                                let flutes = tool.flutes.max(1) as f64;
                                                let diam = tool.shape.diameter().max(0.01);
                                                ui.strong(tr(lang, "Przypisania numeru T dla maszyn:", "Per-machine T assignments:"));
                                                for m_name in &machine_names {
                                                    if let Some(assign) = doc.assignments.iter_mut().find(|a| a.tool_uid == uid && &a.machine_id == m_name) {
                                                        ui.horizontal(|ui| {
                                                            setting_label_with_tier(
                                                                ui,
                                                                UiMode::Advanced,
                                                                lang,
                                                                m_name,
                                                                tip_for("tool_machine_assignment_t", lang),
                                                            );
                                                            ui.add(
                                                                egui::DragValue::new(&mut assign.t_number)
                                                                    .range(1..=9999)
                                                                    .prefix("T"),
                                                            )
                                                            .on_hover_text(tip_for("tool_machine_assignment_t", lang));
                                                        });
                                                    } else {
                                                        ui.horizontal(|ui| {
                                                            ui.label(m_name);
                                                            if ui
                                                                .small_button(tr(lang, "+ Przypisz T", "+ Assign T"))
                                                                .on_hover_text(tip_for("tool_machine_assignment_t", lang))
                                                                .clicked()
                                                            {
                                                                if doc.tools.iter().all(|d| d.tool_uid != uid) {
                                                                    doc.tools.push(ToolDefinition {
                                                                        tool_uid: uid.clone(),
                                                                        name: tool.name.clone(),
                                                                        group: "Custom".into(),
                                                                        shape: tool.shape.clone(),
                                                                        flutes: tool.flutes,
                                                                        shank_diameter: tool.shank_diameter,
                                                                        overall_length: tool.overall_length,
                                                                        notes: String::new(),
                                                                    });
                                                                }
                                                                let next_t = doc
                                                                    .assignments
                                                                    .iter()
                                                                    .filter(|a| &a.machine_id == m_name)
                                                                    .map(|a| a.t_number)
                                                                    .max()
                                                                    .unwrap_or(0)
                                                                    + 1;
                                                                doc.assignments.push(MachineToolAssignment {
                                                                    machine_id: m_name.clone(),
                                                                    tool_uid: uid.clone(),
                                                                    assembly_id: None,
                                                                    t_number: next_t.max(tool.id),
                                                                    tool_change_gcode: tool.tool_change_gcode.clone(),
                                                                });
                                                            }
                                                        });
                                                    }
                                                }
                                                ui.add_space(4.0);
                                                ui.strong(tr(lang, "Reguły skrawania (materiał × maszyna):", "Cutting rules (material × machine):"));
                                                let mut any_rule = false;
                                                for cd in doc.cutting_data.iter_mut().filter(|c| c.tool_uid == uid) {
                                                    any_rule = true;
                                                    ui.group(|ui| {
                                                        ui.horizontal(|ui| {
                                                            ui.strong(format!(
                                                                "{} · {}",
                                                                cd.material_id,
                                                                cd.machine_id.as_deref().unwrap_or("*")
                                                            ));
                                                        });
                                                        let mut fz = if cd.spindle_rpm > 0.0 {
                                                            cd.feed_rate / (flutes * cd.spindle_rpm)
                                                        } else {
                                                            0.0
                                                        };
                                                        let mut vc = std::f64::consts::PI * diam * cd.spindle_rpm / 1000.0;
                                                        ui.horizontal(|ui| {
                                                            setting_label_with_tier(ui, UiMode::Advanced, lang, "fz:", tip_for("tool_chip_load", lang));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut fz)
                                                                        .speed(0.002)
                                                                        .range(0.001..=2.0)
                                                                        .fixed_decimals(4)
                                                                        .suffix(tr(lang, " mm/ząb", " mm/tooth")),
                                                                )
                                                                .on_hover_text(tip_for("tool_chip_load", lang))
                                                                .changed()
                                                            {
                                                                cd.feed_rate = (fz * flutes * cd.spindle_rpm).max(1.0);
                                                            }
                                                            setting_label_with_tier(ui, UiMode::Advanced, lang, "Vc:", tip_for("tool_cutting_speed_vc", lang));
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut vc)
                                                                        .speed(1.0)
                                                                        .range(1.0..=2000.0)
                                                                        .fixed_decimals(1)
                                                                        .suffix(" m/min"),
                                                                )
                                                                .on_hover_text(tip_for("tool_cutting_speed_vc", lang))
                                                                .changed()
                                                            {
                                                                let rpm = (vc * 1000.0 / (std::f64::consts::PI * diam)).clamp(100.0, 100_000.0);
                                                                cd.spindle_rpm = rpm;
                                                                cd.feed_rate = (fz * flutes * rpm).max(1.0);
                                                            }
                                                        });
                                                        ui.horizontal(|ui| {
                                                            ui.label(tr(lang, "Zejście ap:", "Step down:"));
                                                            ui.add(
                                                                egui::DragValue::new(&mut cd.step_down_mm)
                                                                    .speed(0.05)
                                                                    .range(0.05..=200.0)
                                                                    .suffix(" mm"),
                                                            );
                                                            ui.label(tr(lang, "Krok ae:", "Stepover:"));
                                                            let mut pct = cd.stepover_ratio * 100.0;
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut pct)
                                                                        .speed(1.0)
                                                                        .range(1.0..=100.0)
                                                                        .suffix("%"),
                                                                )
                                                                .changed()
                                                            {
                                                                cd.stepover_ratio = (pct / 100.0).clamp(0.01, 1.0);
                                                            }
                                                        });
                                                        ui.horizontal(|ui| {
                                                            ui.label(tr(lang, "Obroty:", "RPM:"));
                                                            ui.add(egui::DragValue::new(&mut cd.spindle_rpm).speed(50.0).range(100.0..=100_000.0));
                                                            ui.label(tr(lang, "Posuw:", "Feed:"));
                                                            ui.add(egui::DragValue::new(&mut cd.feed_rate).speed(10.0).range(1.0..=50_000.0).suffix(" mm/min"));
                                                            ui.label(tr(lang, "Wgł.:", "Plunge:"));
                                                            ui.add(egui::DragValue::new(&mut cd.plunge_rate).speed(10.0).range(1.0..=20_000.0).suffix(" mm/min"));
                                                        });
                                                    });
                                                }
                                                if !any_rule {
                                                    ui.weak(tr(lang, "Brak reguł dla tego narzędzia.", "No cutting rules for this tool."));
                                                }
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .small_button(tr(lang, "+ Reguła dla materiału/maszyny", "+ Add Rule (material × machine)"))
                                                        .clicked()
                                                    {
                                                        if doc.tools.iter().all(|d| d.tool_uid != uid) {
                                                            doc.tools.push(ToolDefinition {
                                                                tool_uid: uid.clone(),
                                                                name: tool.name.clone(),
                                                                group: "Custom".into(),
                                                                shape: tool.shape.clone(),
                                                                flutes: tool.flutes,
                                                                shank_diameter: tool.shank_diameter,
                                                                overall_length: tool.overall_length,
                                                                notes: String::new(),
                                                            });
                                                        }
                                                        let exists = doc.cutting_data.iter().any(|c| {
                                                            c.tool_uid == uid
                                                                && c.material_id == active_material_id
                                                                && c.machine_id.as_deref() == Some(active_machine_name.as_str())
                                                        });
                                                        if !exists {
                                                            doc.cutting_data.push(CuttingData {
                                                                tool_uid: uid.clone(),
                                                                material_id: active_material_id.clone(),
                                                                machine_id: Some(active_machine_name.clone()),
                                                                spindle_rpm: 12000.0,
                                                                feed_rate: 1200.0,
                                                                plunge_rate: 300.0,
                                                                step_down_mm: (diam * 0.5).max(0.25),
                                                                stepover_ratio: 0.4,
                                                                coolant: Coolant::None,
                                                            });
                                                        }
                                                    }
                                                    if ui
                                                        .button(tr(lang, "Zastosuj do projektu", "Apply to job"))
                                                        .on_hover_text(tr(
                                                            lang,
                                                            "Aktualizuje narzędzia projektu, numery T w operacjach oraz presety skrawania.",
                                                            "Resolves project tools, remaps operation T-numbers, and updates cutting presets.",
                                                        ))
                                                        .clicked()
                                                    {
                                                        apply_tool_lib_requested = true;
                                                    }
                                                });
                                            }
                                        },
                                    )
                                    .header_response
                                    .on_hover_text(tip_for("tool_cutting_data", lang));
                                });
                            }

                            // ── Tool-change G-code ─────────────────────────────
                            let has_tc_gcode = tool
                                .tool_change_gcode
                                .as_deref()
                                .is_some_and(|s| !s.trim().is_empty());
                            if should_show_setting(ui_mode, UiMode::Advanced, has_tc_gcode) {
                                ui.separator();
                                setting_label_with_tier(
                                    ui,
                                    UiMode::Advanced,
                                    lang,
                                    tr(
                                        lang,
                                        "Własny G-code wymiany narzędzia (po M6):",
                                        "Tool-change G-code (runs after M6):",
                                    ),
                                    tip_for("tool_change_gcode", lang),
                                );
                                let mut tc_text = tool.tool_change_gcode.clone().unwrap_or_default();
                                if ui
                                    .add(
                                        egui::TextEdit::multiline(&mut tc_text)
                                            .desired_rows(2)
                                            .desired_width(f32::INFINITY)
                                            .hint_text(tr(
                                                lang,
                                                "np. G43 H1   (kompensacja długości narzędzia)",
                                                "e.g. G43 H1   (apply tool-length offset)",
                                            )),
                                    )
                                    .on_hover_text(tip_for("tool_change_gcode", lang))
                                    .changed()
                                {
                                    tool.tool_change_gcode = if tc_text.trim().is_empty() {
                                        None
                                    } else {
                                        Some(tc_text)
                                    };
                                    ge_changed = true;
                                }
                            }

                            if tool.shape.validate_profile().is_err() {
                                ui.colored_label(egui::Color32::LIGHT_RED, tr(lang,
                                    "Sprawdź wymiary, kąty i promienie narzędzia.",
                                    "Check cutter dimensions, angles and radii."));
                            } else if ge_changed {
                                save_requested = true;
                            }

                            ui.add_space(20.0);
                            if ui.add_enabled(owner.is_none(), egui::Button::new(tr(lang, "Usuń narzędzie", "Delete Tool"))).clicked() {
                                // Defer the removal until after both columns
                                // have finished borrowing `self.job.tools[idx]`
                                // — otherwise the right-column profile preview
                                // panics with index-out-of-bounds.
                                delete_requested = true;
                            }
                            });
                        });

                        // Right Column: Profile Visualization
                        cols[1].group(|ui| {
                            ui.heading(tr(lang, "Podgląd profilu narzędzia", "Tool Profile Preview"));
                            ui.separator();
                            let tool = &self.job.tools[idx];

                            let (rect, _response) = ui.allocate_at_least(
                                egui::vec2(ui.available_width(), 400.0),
                                egui::Sense::hover(),
                            );
                            let painter = ui.painter_at(rect);

                            let d  = tool.shape.diameter()    as f32;
                            let fl = tool.shape.flute_length() as f32;
                            let ol = tool.overall_length      as f32;
                            let shank_d = tool.shank_diameter as f32;

                            // ── Auto-scale: fit overall length and the widest
                            // radial dimension into the rect with margin so the
                            // preview always reflects parameter edits even when
                            // the tool is very small or very tall. ────────────
                            let max_radius = (d * 0.5)
                                .max(shank_d * 0.5)
                                .max(match &tool.shape {
                                    ToolShape::Lollipop { diameter, .. } => *diameter as f32 * 0.5,
                                    ToolShape::Dovetail { diameter, .. } => *diameter as f32 * 0.5,
                                    ToolShape::ChamferMill { diameter, .. } => *diameter as f32 * 0.5,
                                    ToolShape::TaperedMill { .. } => d * 0.5,
                                    ToolShape::TaperedBallNose { .. } => d * 0.5,
                                    _ => 0.0,
                                })
                                .max(0.5);
                            let total_h = ol.max(fl + 1.0);

                            let avail_w = rect.width() - 24.0;
                            let avail_h = rect.height() - 24.0;
                            let scale_x = avail_w / (max_radius * 2.0);
                            let scale_y = avail_h / total_h;
                            let scale   = scale_x.min(scale_y).max(0.1);

                            // Anchor the cutting tip near the bottom of the rect
                            // so the shank grows upward into the available area.
                            let center = egui::pos2(rect.center().x, rect.bottom() - 12.0);

                            let cutter_color = super::theme::ACCENT_ORANGE;
                            let dark = super::theme::BG_ELEVATED;

                            // Shank: from the top of the cutting flutes up to overall length.
                            let shank_top = center + egui::vec2(0.0, -ol * scale);
                            let flute_top = center + egui::vec2(0.0, -fl * scale);
                            painter.rect_filled(
                                egui::Rect::from_min_max(
                                    shank_top + egui::vec2(-shank_d * 0.5 * scale, 0.0),
                                    flute_top + egui::vec2( shank_d * 0.5 * scale, 0.0),
                                ),
                                0.0,
                                dark,
                            );

                            // Cutter shape
                            match &tool.shape {
                                ToolShape::FlatEnd { diameter, .. } => {
                                    let r = *diameter as f32 * 0.5 * scale;
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            center + egui::vec2(-r, -fl * scale),
                                            center + egui::vec2( r, 0.0),
                                        ),
                                        0.0,
                                        cutter_color,
                                    );
                                }
                                ToolShape::BullNose { diameter, corner_radius, .. } => {
                                    let r  = *diameter as f32 * 0.5 * scale;
                                    let cr = (*corner_radius as f32 * scale).min(r);
                                    // Shaft above the corner
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            center + egui::vec2(-r, -fl * scale),
                                            center + egui::vec2( r, -cr),
                                        ),
                                        0.0,
                                        cutter_color,
                                    );
                                    // Flat between the two corner radii
                                    let inner = r - cr;
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            center + egui::vec2(-inner, -cr),
                                            center + egui::vec2( inner, 0.0),
                                        ),
                                        0.0,
                                        cutter_color,
                                    );
                                    // Corner-radius circles
                                    painter.circle_filled(center + egui::vec2(-inner, -cr), cr, cutter_color);
                                    painter.circle_filled(center + egui::vec2( inner, -cr), cr, cutter_color);
                                }
                                ToolShape::BallEnd { diameter, .. } => {
                                    let r = *diameter as f32 * 0.5 * scale;
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            center + egui::vec2(-r, -fl * scale),
                                            center + egui::vec2( r, -r),
                                        ),
                                        0.0,
                                        cutter_color,
                                    );
                                    painter.circle_filled(center + egui::vec2(0.0, -r), r, cutter_color);
                                }
                                ToolShape::Drill { .. } => {
                                    let tip_h = tool.shape.drill_point().map_or(0.0, |point| point.height());
                                    let r = tool.shape.cutter_radius_at(tip_h) as f32 * scale;
                                    let tip_h = tip_h as f32 * scale;
                                    if fl * scale > tip_h {
                                        painter.rect_filled(
                                            egui::Rect::from_min_max(
                                                center + egui::vec2(-r, -fl * scale),
                                                center + egui::vec2(r, -tip_h),
                                            ),
                                            0.0,
                                            cutter_color,
                                        );
                                    }
                                    if tip_h > 0.0 {
                                        painter.add(egui::Shape::convex_polygon(
                                            vec![
                                                center + egui::vec2(-r, -tip_h),
                                                center + egui::vec2(r, -tip_h),
                                                center,
                                            ],
                                            cutter_color,
                                            egui::Stroke::NONE,
                                        ));
                                    }
                                }
                                ToolShape::ChamferMill { tip_diameter, diameter, taper_angle, .. } => {
                                    let r_tip   = *tip_diameter as f32 * 0.5 * scale;
                                    let r_major = *diameter     as f32 * 0.5 * scale;
                                    let cone_h = ((r_major-r_tip)/(*taper_angle as f32*0.5).to_radians().tan().max(0.001)).min(fl*scale);
                                    if fl*scale > cone_h {
                                        painter.rect_filled(egui::Rect::from_min_max(center+egui::vec2(-r_major,-fl*scale),center+egui::vec2(r_major,-cone_h)),0.,cutter_color);
                                    }
                                    painter.add(egui::Shape::convex_polygon(
                                        vec![
                                            center + egui::vec2(-r_major, -cone_h),
                                            center + egui::vec2( r_major, -cone_h),
                                            center + egui::vec2( r_tip,    0.0),
                                            center + egui::vec2(-r_tip,    0.0),
                                        ],
                                        cutter_color,
                                        egui::Stroke::NONE,
                                    ));
                                }
                                ToolShape::TaperedMill { tip_diameter, .. } => {
                                    let r_tip   = *tip_diameter as f32 * 0.5 * scale;
                                    let r_major = d * 0.5 * scale;
                                    painter.add(egui::Shape::convex_polygon(
                                        vec![
                                            center + egui::vec2(-r_major, -fl * scale),
                                            center + egui::vec2( r_major, -fl * scale),
                                            center + egui::vec2( r_tip,    0.0),
                                            center + egui::vec2(-r_tip,    0.0),
                                        ],
                                        cutter_color,
                                        egui::Stroke::NONE,
                                    ));
                                }
                                ToolShape::TaperedBallNose { tip_radius, side_angle_deg, .. } => {
                                    let r_tip = (*tip_radius as f32 * scale).max(0.5);
                                    let alpha = (*side_angle_deg as f32).to_radians();
                                    let h_tan = r_tip * (1.0 - alpha.sin());
                                    let r_tan = r_tip * alpha.cos();
                                    let r_major = d * 0.5 * scale;
                                    painter.circle_filled(center + egui::vec2(0.0, -r_tip), r_tip, cutter_color);
                                    painter.add(egui::Shape::convex_polygon(
                                        vec![
                                            center + egui::vec2(-r_major, -fl * scale),
                                            center + egui::vec2( r_major, -fl * scale),
                                            center + egui::vec2( r_tan,   -h_tan),
                                            center + egui::vec2(-r_tan,   -h_tan),
                                        ],
                                        cutter_color,
                                        egui::Stroke::NONE,
                                    ));
                                }
                                ToolShape::Lollipop { diameter, neck_diameter, .. } => {
                                    let r_head = *diameter as f32 * 0.5 * scale;
                                    let r_neck = *neck_diameter as f32 * 0.5 * scale;
                                    // Neck rises from the equator of the head to the top of the flutes.
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            center + egui::vec2(-r_neck, -fl * scale),
                                            center + egui::vec2( r_neck, -r_head),
                                        ),
                                        0.0,
                                        egui::Color32::from_gray(100),
                                    );
                                    painter.circle_filled(center + egui::vec2(0.0, -r_head), r_head, cutter_color);
                                }
                                ToolShape::Dovetail { diameter, width, .. } => {
                                    // Slot width = axial cutter height; angle = side undercut.
                                    let r_major = *diameter as f32 * 0.5 * scale;
                                    let h       = (*width   as f32 * scale).min(fl * scale);
                                    let r_neck = tool.shape.cutter_radius_at(width.min(tool.shape.flute_length())) as f32 * scale;
                                    // Neck (above the flare)
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            center + egui::vec2(-r_neck, -fl * scale),
                                            center + egui::vec2( r_neck, -h),
                                        ),
                                        0.0,
                                        egui::Color32::from_gray(100),
                                    );
                                    // Flared cutter — wider at the bottom (classic dovetail T-slot profile).
                                    painter.add(egui::Shape::convex_polygon(
                                        vec![
                                            center + egui::vec2(-r_neck, -h),
                                            center + egui::vec2( r_neck, -h),
                                            center + egui::vec2( r_major, 0.0),
                                            center + egui::vec2(-r_major, 0.0),
                                        ],
                                        cutter_color,
                                        egui::Stroke::NONE,
                                    ));
                                }
                                ToolShape::ThreadMill { diameter, pitch, num_teeth, .. } => {
                                    let r = *diameter as f32 * 0.5 * scale;
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(
                                            center + egui::vec2(-r, -fl * scale),
                                            center + egui::vec2( r, 0.0),
                                        ),
                                        0.0,
                                        cutter_color,
                                    );
                                    // Draw `num_teeth` triangular thread crests at `pitch` spacing.
                                    let pitch_px = (*pitch as f32 * scale).max(2.0);
                                    let crest    = pitch_px * 0.5;
                                    for i in 0..(*num_teeth).max(1) {
                                        let y = -(i as f32 + 0.5) * pitch_px;
                                        if -y > fl * scale { break; }
                                        painter.add(egui::Shape::convex_polygon(
                                            vec![
                                                center + egui::vec2(-r, y),
                                                center + egui::vec2( r, y),
                                                center + egui::vec2( r + crest, y - crest),
                                                center + egui::vec2(-r - crest, y - crest),
                                            ],
                                            egui::Color32::from_gray(220),
                                            egui::Stroke::NONE,
                                        ));
                                    }
                                }
                                ToolShape::DiamondDrag { included_angle_deg, tip_radius_mm, .. } => {
                                    let r_tip = (*tip_radius_mm as f32 * scale).max(1.0);
                                    let half_rad = (*included_angle_deg as f32 * 0.5).clamp(5.0, 85.0).to_radians();
                                    let cone_h = (fl * scale).min(rect.height() * 0.4);
                                    let r_top = (r_tip + cone_h * half_rad.tan()).min(max_radius * scale * 1.5);
                                    painter.add(egui::Shape::convex_polygon(
                                        vec![
                                            center + egui::vec2(-r_tip, 0.0),
                                            center + egui::vec2(r_tip, 0.0),
                                            center + egui::vec2(r_top, -cone_h),
                                            center + egui::vec2(-r_top, -cone_h),
                                        ],
                                        super::theme::ACCENT_ORANGE_HOVER,
                                        egui::Stroke::new(1.0_f32, ACCENT_YELLOW),
                                    ));
                                }
                                ToolShape::FormTool { profile, .. } => {
                                    if profile.len() >= 2 {
                                        let mut poly = Vec::with_capacity(profile.len() * 2);
                                        for &(h, r) in profile.iter().rev() {
                                            poly.push(center + egui::vec2(-(r as f32) * scale, -(h as f32) * scale));
                                        }
                                        for &(h, r) in profile.iter() {
                                            poly.push(center + egui::vec2((r as f32) * scale, -(h as f32) * scale));
                                        }
                                        painter.add(egui::Shape::convex_polygon(
                                            poly,
                                            cutter_color,
                                            egui::Stroke::NONE,
                                        ));
                                    }
                                }
                            }

                            // Tip indicator (red baseline at Z=0)
                            let tip_half = max_radius * scale + 6.0;
                            painter.line_segment(
                                [
                                    center + egui::vec2(-tip_half, 0.0),
                                    center + egui::vec2( tip_half, 0.0),
                                ],
                                egui::Stroke::new(1.0_f32, egui::Color32::RED),
                            );

                            // Scale label so the user knows the current zoom.
                            painter.text(
                                rect.left_top() + egui::vec2(8.0, 4.0),
                                egui::Align2::LEFT_TOP,
                                format!("⌀{:.2}mm  ⇣{:.1}mm  scale {:.1} px/mm", d, ol, scale),
                                egui::FontId::proportional(11.0),
                                egui::Color32::from_gray(160),
                            );
                        });
                    });

                    if delete_requested {
                        let removed = self.job.tools.remove(idx);
                        self.selected_tool = None;
                        if removed.library.is_some() {
                            self.log.push(format!("{} T{}", tr(lang, "Usunięto z projektu", "Removed from project"), removed.id));
                            return;
                        }
                        // Best-effort: unlink the on-disk preset so the tool
                        // doesn't resurrect itself on the next launch.
                        let path = PathBuf::from("tools").join(format!("tool_{}.json", removed.id));
                        match std::fs::remove_file(&path) {
                            Ok(()) => self.log.push(format!(
                                "{} T{} \"{}\" ({}).",
                                tr(lang, "Usunięto narzędzie", "Deleted tool"),
                                removed.id,
                                removed.name,
                                path.display()
                            )),
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                self.log.push(format!(
                                    "{} T{} \"{}\".",
                                    tr(lang, "Usunięto narzędzie", "Deleted tool"),
                                    removed.id,
                                    removed.name
                                ));
                            }
                            Err(e) => self.log.push(format!(
                                "{} T{} \"{}\" — {} {}: {e}",
                                tr(lang, "Usunięto narzędzie", "Deleted tool"),
                                removed.id,
                                removed.name,
                                tr(lang, "nie można usunąć pliku", "couldn't remove"),
                                path.display()
                            )),
                        }
                    }
                    if let Some(new_shape) = imported_form_shape {
                        self.job.tools[idx].shape = new_shape;
                    }
                    if let Some(msg) = form_import_log {
                        self.log.push(msg);
                    }
                    if !delete_requested && requested_id != current_id {
                        let local = self.job.tools[idx].library.is_none();
                        if free_slot(&self.job, requested_id) && !(local &&
                            PathBuf::from("tools").join(format!("tool_{requested_id}.json")).exists()) {
                            self.job.tools[idx].id = requested_id;
                            // A drag can pass through several numbers. Do not write a file at each step.
                        } else {
                            self.log.push(format!("T{requested_id} · {}", tr(lang,
                                "Numer zajęty lub używany w projekcie", "Number reserved or in use")));
                        }
                    }
                    if init_e2_doc_requested {
                        let mat_lib = MaterialLibrary::default();
                        let doc = ToolLibraryDocument::from_legacy_tools(
                            &self.job.tools,
                            &self.job.machine.name,
                            &mat_lib,
                        );
                        for (tool, (def, assign)) in self
                            .job
                            .tools
                            .iter_mut()
                            .zip(doc.tools.iter().zip(doc.assignments.iter()))
                        {
                            if tool.library.is_none() {
                                tool.library = Some(openmill_core::tool_library::ToolLink {
                                    tool_uid: def.tool_uid.clone(),
                                    group: def.group.clone(),
                                    notes: def.notes.clone(),
                                    assembly_id: assign.assembly_id.clone(),
                                    original_length_mm: def.overall_length,
                                });
                            }
                        }
                        self.tool_library_doc = Some(doc);
                    }
                    if apply_tool_lib_requested {
                        if let Some(doc) = self.tool_library_doc.as_ref() {
                            let stable_id = self.job.machine.stable_id();
                            let mut used_uids: std::collections::HashSet<String> = self
                                .job
                                .tools
                                .iter()
                                .filter_map(|t| t.library.as_ref().map(|l| l.tool_uid.clone()))
                                .collect();
                            for tool in &mut self.job.tools {
                                if tool.library.is_none() {
                                    let candidate_uid = format!("legacy-tool-{}", tool.id);
                                    if !used_uids.contains(&candidate_uid) {
                                        if let Some(def) =
                                            doc.tools.iter().find(|d| d.tool_uid == candidate_uid)
                                        {
                                            let assign_asm = doc
                                                .assignments
                                                .iter()
                                                .find(|a| {
                                                    a.tool_uid == def.tool_uid
                                                        && (a.machine_id == self.job.machine.name
                                                            || (!self.job.machine.id.is_empty()
                                                                && a.machine_id == self.job.machine.id)
                                                            || a.machine_id == stable_id)
                                                })
                                                .and_then(|a| a.assembly_id.clone());
                                            tool.library = Some(openmill_core::tool_library::ToolLink {
                                                tool_uid: def.tool_uid.clone(),
                                                group: def.group.clone(),
                                                notes: def.notes.clone(),
                                                assembly_id: assign_asm,
                                                original_length_mm: def.overall_length,
                                            });
                                            used_uids.insert(candidate_uid);
                                        }
                                    }
                                }
                            }
                            match doc.apply_to_job(&mut self.job) {
                                Ok(updated) => {
                                    self.log.push(format!(
                                        "{}: {updated}",
                                        tr(
                                            lang,
                                            "Zastosowano bibliotekę E2 do projektu (zaktualizowanych narzędzi)",
                                            "Applied E2 tool library to job (tools updated)"
                                        )
                                    ));
                                }
                                Err(err) => {
                                    self.log.push(format!(
                                        "{}: {err:#}",
                                        tr(lang, "Błąd zastosowania biblioteki E2", "Failed to apply E2 tool library")
                                    ));
                                }
                            }
                        }
                    }
                    if !delete_requested && save_requested && self.job.tools[idx].library.is_none() {
                        match Self::save_tool_to_dir(&self.job.tools[idx]) {
                            Ok(()) => self.log.push(format!(
                                "{} T{}.",
                                tr(lang, "Zapisano narzędzie", "Saved tool"),
                                self.job.tools[idx].id
                            )),
                            Err(error) => self.log.push(format!(
                                "{}: {error:#}",
                                tr(lang, "Nie można zapisać narzędzia", "Cannot save tool")
                            )),
                        }
                    }
                }
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(tr(
                        lang,
                        "Wybierz narzędzie z listy, aby je edytować.",
                        "Select a tool from the list to edit.",
                    ));
                });
            }
        });
    }
}
