//! Central 3D viewport with Industrial Graphite + Orange floating HUD, interactive 3D ViewCube,
//! projected 3D stock dimensions, sleek collapsible bottom Status Bar, Simulation player, and NC Export.

use eframe::egui::{self, Color32, FontId, Rounding, Stroke};
use openmill_core::{StockDef, ToolpathMetrics};

use crate::viewport::{material_kind_from_id, StockRenderMode, ViewportRenderParams};

use super::theme::{
    card_frame, hud_frame, primary_button, strategy_tier, tier_badge, tr, Lang, ACCENT_ORANGE,
    ACCENT_ORANGE_HOVER, ACCENT_YELLOW, BG_ELEVATED, BG_PANEL, BORDER_SUBTLE, INK_DARK,
    TEXT_MUTED, TEXT_PRIMARY,
};
use super::viewcube::show_viewcube;
use super::{AppTab, OpenMillApp, ViewMode};

// ── Central panel ───────────────────────────────────────────────────────────

impl OpenMillApp {
    pub(super) fn show_central_panel(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(super::theme::BG_VIEWPORT))
            .show(ctx, |ui| {
                let size = ui.available_size();
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());

                let scroll = if response.hovered() {
                    ui.input(|i| i.smooth_scroll_delta.y)
                } else {
                    0.0
                };
                self.handle_3d_gizmo_hotkeys(ctx);
                let gizmo_captured = self.update_3d_gizmo_input(ui, rect, &response);
                let allow_orbit =
                    !(self.sculpt_mode && self.active_heightfield.is_some()) && !gizmo_captured;
                self.camera
                    .handle_input_with_orbit(&response, scroll, allow_orbit);

                // Interactive 3D relief sculpting
                if self.sculpt_mode
                    && self.active_heightfield.is_some()
                    && (response.clicked()
                        || (response.dragged_by(egui::PointerButton::Primary)
                            && response.drag_delta() != egui::Vec2::ZERO))
                {
                    if let Some(pointer_pos) = response.interact_pointer_pos() {
                        self.handle_sculpt_stroke(pointer_pos, rect);
                    }
                }

                if !ui.input(|input| input.pointer.primary_down()) {
                    self.finish_sculpt_stroke();
                }

                if self.active_tab == AppTab::Setup && self.placing_fixture {
                    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                        self.placing_fixture = false;
                    } else {
                        if response.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                        if response.clicked() {
                            if let Some(click_pos) = response.interact_pointer_pos() {
                                self.position_fixture_in_view(click_pos, rect);
                            }
                        }
                    }
                } else if self.active_tab == AppTab::Manufacturing && self.projection_picker.active() {
                    self.projection_pointer(&response, rect);
                } else if !self.sculpt_mode && !gizmo_captured && self.pick_face_mode && response.clicked() {
                    if let Some(click_pos) = response.interact_pointer_pos() {
                        self.handle_face_pick(click_pos, rect, ctx.input(|i| i.modifiers.shift));
                    }
                }

                let show_mesh = self.view_mode == ViewMode::Plan;
                let show_voxel = self.view_mode == ViewMode::Simulation;
                let show_guides = show_mesh || self.sim_show_guides;
                let shown_progress = self.displayed_sim_progress();
                let (machine_angles, highlighted_bodies) = self.focused_machine_contact()
                    .unwrap_or_else(|| {
                        let last = self.sim_rotary_angles.len().saturating_sub(1);
                        let index = (shown_progress * last as f32).floor() as usize;
                        let angles = if show_voxel {
                            self.sim_rotary_angles.get(index).copied().unwrap_or([0.; 2])
                        } else {
                            [0.; 2]
                        };
                        (angles, [None; 2])
                    });
                let travel_envelope = if self.show_envelope && show_guides {
                    self.project_travel_bounds()
                } else {
                    None
                };
                let mut stock_bounds_for_hud = None;
                if let (Some(rs), Some(vp)) = (&self.render_state, &mut self.viewport) {
                    let scale = if show_voxel && !self.sim_playing && !response.dragged() {
                        ctx.pixels_per_point()
                            .min(1.75)
                            .min((2_000_000.0 / (size.x * size.y).max(1.0)).sqrt())
                    } else {
                        1.0
                    };
                    let w = ((size.x * scale) as u32).max(1);
                    let h = ((size.y * scale) as u32).max(1);
                    if let Some(limits) = &travel_envelope {
                        vp.upload_envelope(&rs.device, limits);
                    }
                    if self.show_fixtures {
                        let selected = if self.active_tab == AppTab::Setup {
                            self.selected_fixture
                        } else {
                            self.verified_contact.as_ref().and_then(|contact| contact.fixture_index())
                        };
                        vp.upload_fixtures(&rs.device, &self.job.fixtures, selected);
                    } else {
                        vp.upload_fixtures(&rs.device, &[], None);
                    }
                    vp.upload_machine(
                        &rs.device,
                        self.show_machine_bodies.then_some(&self.job.machine),
                        machine_angles,
                        highlighted_bodies,
                    );
                    vp.set_preview_shading(
                        &rs.queue,
                        self.verify_mode && self.deviation.field.is_some(),
                        self.verify_tolerance_mm,
                        self.sim_color_operations,
                    );
                    let project_material = self.job.material_id.as_deref();
                    let preview_material = if show_voxel {
                        self.sim_material.or(project_material)
                    } else {
                        project_material
                    };
                    let mat_kind = material_kind_from_id(preview_material);
                    vp.render(
                        rs,
                        ViewportRenderParams {
                            camera: &self.camera,
                            width: w,
                            height: h,
                            sim_progress: shown_progress,
                            show_full_path: show_mesh || self.sim_show_full_path,
                            show_toolpath: show_mesh || self.sim_show_path,
                            show_target_ghost: self.sim_show_reference,
                            show_mesh,
                            show_voxel,
                            show_envelope: travel_envelope.is_some(),
                            show_iso_surface: self.show_iso_surface && !(self.verify_mode && self.deviation.field.is_some()),
                            show_guides,
                            show_spoilboard: self.show_spoilboard
                                && show_mesh
                                && self.model.is_some(),
                            stock_render_mode: if self.projection_picker.active() || self.projection_picker.showing() {
                                StockRenderMode::Wireframe
                            } else { self.stock_render_mode },
                            stock_opacity: self.stock_opacity,
                            material_kind: mat_kind,
                        },
                    );
                    stock_bounds_for_hud = vp.stock_bounds;

                    ui.painter().image(
                        vp.texture_id,
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                self.draw_selected_fixture_label(&ui.painter_at(rect), rect);
                self.draw_contact_marker(&ui.painter_at(rect), rect);
                self.paint_3d_gizmo(&ui.painter_at(rect), rect);

                // Projected 3D Stock Dimension callouts + G54 Origin tag
                if self.show_stock_dims && show_guides {
                    if let Some((bmin, bmax)) = stock_bounds_for_hud {
                        let p = ui.painter_at(rect);
                        let dx = (bmax[0] - bmin[0]).abs();
                        let dy = (bmax[1] - bmin[1]).abs();
                        let dz = (bmax[2] - bmin[2]).abs();
                        let draw_tag =
                            |pos3: [f32; 3],
                             txt: String,
                             text_col: Color32,
                             stroke_col: Color32| {
                                if let Some(sp) = self.camera.project_to_screen(pos3, rect) {
                                    let galley =
                                        p.layout_no_wrap(txt, FontId::proportional(11.0), text_col);
                                    let bg = egui::Rect::from_center_size(
                                        sp,
                                        galley.size() + egui::vec2(10.0, 4.0),
                                    );
                                    p.rect_filled(
                                        bg,
                                        Rounding::same(4.0),
                                        Color32::from_rgba_unmultiplied(20, 22, 26, 225),
                                    );
                                    p.rect_stroke(
                                        bg,
                                        Rounding::same(4.0),
                                        Stroke::new(1.0_f32, stroke_col),
                                    );
                                    p.galley(bg.min + egui::vec2(5.0, 2.0), galley, text_col);
                                }
                            };
                        draw_tag(
                            [(bmin[0] + bmax[0]) * 0.5, bmin[1], bmin[2]],
                            format!("X {} mm", dimension(dx as f64, lang)),
                            ACCENT_YELLOW,
                            BORDER_SUBTLE,
                        );
                        draw_tag(
                            [bmax[0], (bmin[1] + bmax[1]) * 0.5, bmin[2]],
                            format!("Y {} mm", dimension(dy as f64, lang)),
                            ACCENT_YELLOW,
                            BORDER_SUBTLE,
                        );
                        draw_tag(
                            [bmax[0], bmin[1], (bmin[2] + bmax[2]) * 0.5],
                            format!("Z {} mm", dimension(dz as f64, lang)),
                            ACCENT_YELLOW,
                            BORDER_SUBTLE,
                        );
                        let g54 = self.job.work_origin.point_on_bounds(bmin, bmax);
                        if let Some(sp) = self
                            .camera
                            .project_to_screen([g54[0], g54[1], g54[2] + 4.0], rect)
                        {
                            let galley = p.layout_no_wrap(
                                if self.job.program_uses_work_origin {
                                    format!("{} · 0,0,0", self.job.machine.post_config.work_offset)
                                } else {
                                    tr(lang, "Punkt odniesienia", "Reference point").into()
                                },
                                FontId::proportional(11.0),
                                INK_DARK,
                            );
                            let bg = egui::Rect::from_center_size(
                                sp,
                                galley.size() + egui::vec2(10.0, 4.0),
                            );
                            p.rect_filled(bg, Rounding::same(4.0), ACCENT_YELLOW);
                            p.rect_stroke(
                                bg,
                                Rounding::same(4.0),
                                Stroke::new(1.0_f32, ACCENT_ORANGE),
                            );
                            p.galley(bg.min + egui::vec2(5.0, 2.0), galley, INK_DARK);
                        }
                    }
                }

                self.show_3d_manip_hud(ctx, rect);

                let mut fit_clicked = false;
                egui::Area::new(egui::Id::new("camera_presets_hud"))
                    .pivot(egui::Align2::RIGHT_TOP)
                    .fixed_pos(rect.right_top() + egui::vec2(-12.0, 12.0))
                    .constrain_to(rect)
                    .show(ctx, |ui| {
                        hud_frame().show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                show_viewcube(ui, &mut self.camera, lang, &mut fit_clicked);
                                ui.add_space(2.0);
                                ui.allocate_ui(egui::vec2(96.0, 22.0), |ui| {
                                    ui.menu_button(tr(lang, "Widok", "View"), |ui| {
                                    if show_voxel {
                                        let choices = [
                                            (
                                                None,
                                                tr(lang, "Materiał projektu", "Project material"),
                                            ),
                                            (
                                                Some("hardwood"),
                                                tr(lang, "Drewno liściaste", "Hardwood"),
                                            ),
                                            (Some("softwood"), tr(lang, "Sosna", "Pine")),
                                            (Some("al-6061"), tr(lang, "Aluminium", "Aluminum")),
                                            (Some("steel-1018"), tr(lang, "Stal", "Steel")),
                                            (Some("brass-360"), tr(lang, "Mosiądz", "Brass")),
                                            (Some("hdpe"), "HDPE"),
                                        ];
                                        let selected = choices
                                            .iter()
                                            .find(|(id, _)| *id == self.sim_material)
                                            .map(|(_, label)| *label)
                                            .unwrap_or(choices[0].1);
                                        egui::ComboBox::from_id_salt("preview_material")
                                            .selected_text(selected)
                                            .show_ui(ui, |ui| {
                                                for (id, label) in choices {
                                                    ui.selectable_value(
                                                        &mut self.sim_material,
                                                        id,
                                                        label,
                                                    );
                                                }
                                            });
                                        ui.separator();
                                        ui.checkbox(
                                            &mut self.sim_show_guides,
                                            tr(lang, "Siatka i pomiary", "Grid and dimensions"),
                                        );
                                        ui.checkbox(
                                            &mut self.sim_show_tool,
                                            tr(lang, "Frez na pauzie", "Show cutter when paused"),
                                        );
                                        ui.add_enabled(
                                            self.model.is_some(),
                                            egui::Checkbox::new(
                                                &mut self.sim_show_reference,
                                                tr(lang, "Model odniesienia", "Reference model"),
                                            ),
                                        );
                                        ui.checkbox(
                                            &mut self.sim_color_operations,
                                            tr(lang, "Kolory operacji", "Color by operation"),
                                        );
                                        if ui
                                            .button(tr(
                                                lang,
                                                "Zbliż miejsce obróbki",
                                                "Focus on the cut",
                                            ))
                                            .clicked()
                                        {
                                            self.focus_selected_toolpath();
                                            ui.close_menu();
                                        }
                                    } else {
                                        for (mode, label) in [
                                            (
                                                StockRenderMode::Auto,
                                                tr(lang, "Półfabrykat: Auto", "Stock: Auto"),
                                            ),
                                            (StockRenderMode::Solid, tr(lang, "Bryła", "Solid")),
                                            (
                                                StockRenderMode::Translucent,
                                                tr(lang, "Przezroczysty", "Translucent"),
                                            ),
                                            (
                                                StockRenderMode::Wireframe,
                                                tr(lang, "Siatka", "Wireframe"),
                                            ),
                                        ] {
                                            if ui
                                                .selectable_value(
                                                    &mut self.stock_render_mode,
                                                    mode,
                                                    label,
                                                )
                                                .clicked()
                                            {
                                                ui.close_menu();
                                            }
                                        }
                                        ui.separator();
                                        ui.checkbox(
                                            &mut self.show_stock_dims,
                                            tr(lang, "Wymiary", "Dimensions"),
                                        );
                                        ui.checkbox(
                                            &mut self.show_spoilboard,
                                            tr(lang, "Stół", "Table"),
                                        );
                                        ui.checkbox(
                                            &mut self.show_envelope,
                                            tr(lang, "Zakres maszyny (A=C=0°)", "Machine envelope (A=C=0°)"),
                                        ).on_hover_text(tr(lang,
                                            "Po ustawieniu odniesienia G53 zakres pokazuje położenie czubka wybranego narzędzia.",
                                            "With a G53 reference, the envelope shows reach of the selected tool tip.",
                                        ));
                                    }
                                    if !self.job.fixtures.is_empty() {
                                        ui.checkbox(&mut self.show_fixtures,
                                            tr(lang, "Pokaż mocowania", "Show fixtures"));
                                    }
                                    if !self.job.machine.geometry.is_empty() {
                                        ui.checkbox(&mut self.show_machine_bodies,
                                            tr(lang, "Pokaż bryły maszyny", "Show machine bodies"));
                                    }
                                    if self.active_tab != AppTab::Simulate
                                        && ui
                                            .button(tr(lang, "Otwórz symulację", "Open simulation"))
                                            .clicked()
                                    {
                                        self.switch_workflow_tab(AppTab::Simulate);
                                        ui.close_menu();
                                    }
                                });
                                });
                            });
                        });
                    });

                if fit_clicked {
                    let bounds = match (self.model.as_ref(), stock_bounds_for_hud) {
                        (Some(m), Some((smin, smax))) => Some((
                            [
                                m.aabb.mins.x.min(smin[0]),
                                m.aabb.mins.y.min(smin[1]),
                                m.aabb.mins.z.min(smin[2]),
                            ],
                            [
                                m.aabb.maxs.x.max(smax[0]),
                                m.aabb.maxs.y.max(smax[1]),
                                m.aabb.maxs.z.max(smax[2]),
                            ],
                        )),
                        (Some(m), None) => Some((m.aabb.mins.into(), m.aabb.maxs.into())),
                        (None, Some((smin, smax))) => Some((smin, smax)),
                        (None, None) => None,
                    };
                    if let Some((bmin, bmax)) = self.include_fixture_bounds(bounds) {
                        self.camera.focus_on_aabb(bmin, bmax);
                    }
                }

                // Bottom-left compact Toolpath Color Legend (shown when toolpaths exist)
                if self.view_mode == ViewMode::Plan
                    && self
                        .selected_op
                        .and_then(|index| self.toolpaths.get(index))
                        .is_some_and(|paths| !paths.is_empty())
                {
                    let leg_anchor = egui::pos2(rect.left() + 12.0, rect.bottom() - 12.0);
                    egui::Area::new(egui::Id::new("toolpath_legend_hud"))
                        .pivot(egui::Align2::LEFT_BOTTOM)
                        .fixed_pos(leg_anchor)
                        .constrain_to(rect)
                        .show(ctx, |ui| {
                            hud_frame().show(ui, |ui| {
                                if let Some(vp) = self.viewport.as_mut().filter(|v| v.plan_tools.len() > 1) {
                                    ui.set_max_width((rect.width() - 48.).clamp(160., 500.));
                                    ui.horizontal_wrapped(|ui| {
                                        ui.selectable_value(&mut vp.plan_only_tool, None, tr(lang, "Wszystkie", "All"));
                                        for (i, &id) in vp.plan_tools.iter().enumerate() {
                                            let [r,g,b] = crate::viewport::plan_tool_color(i);
                                            let color: Color32 = egui::Rgba::from_rgb(r,g,b).into();
                                            let label = egui::RichText::new(format!("T{id}")).color(color).strong();
                                            let button = ui.selectable_value(&mut vp.plan_only_tool, Some(id), label);
                                            if let Some(tool) = self.job.tools.iter().find(|t| t.id == id) {
                                                button.on_hover_text(&tool.name);
                                            }
                                        }
                                        ui.separator();
                                        ui.checkbox(&mut vp.plan_links, tr(lang, "Dojazdy", "Approaches"))
                                            .on_hover_text(tr(lang, "Pokaż szybkie ruchy, pionowe wejścia i wycofania w CAM.",
                                                "Show rapid moves, axial entries and retracts in CAM."));
                                    });
                                    return;
                                }
                                ui.horizontal(|ui| {
                                    for (col, lbl) in [
                                        (ACCENT_ORANGE, tr(lang, "G1 Roboczy", "G1 Cut")),
                                        (
                                            Color32::from_rgb(242, 72, 62),
                                            tr(lang, "G0 Szybki", "G0 Rapid"),
                                        ),
                                        (ACCENT_YELLOW, tr(lang, "Wejście/Wyjście", "Lead")),
                                    ] {
                                        let (mark, _) = ui.allocate_exact_size(
                                            egui::vec2(11.0, 8.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().line_segment(
                                            [mark.left_center(), mark.right_center()],
                                            Stroke::new(2.0_f32, col),
                                        );
                                        ui.label(
                                            egui::RichText::new(lbl).size(11.0).color(TEXT_MUTED),
                                        );
                                    }
                                });
                            });
                        });
                }

                // Bottom-center Floating Simulation Player HUD (shown when simulating or toolpath exists)
                let show_sim_hud =
                    self.active_tab == AppTab::Simulate || self.view_mode == ViewMode::Simulation;
                if show_sim_hud {
                    let sim_anchor = egui::pos2(rect.center().x, rect.bottom() - 14.0);
                    egui::Area::new(egui::Id::new("sim_player_hud"))
                        .pivot(egui::Align2::CENTER_BOTTOM)
                        .fixed_pos(sim_anchor)
                        .constrain_to(rect)
                        .show(ctx, |ui| {
                            hud_frame().show(ui, |ui| {
                                let dock_max = (rect.width() - 48.0).clamp(240.0, 620.0);
                                let dock_w = dock_max.min(560.0);
                                ui.set_min_width(dock_w.min(dock_max));
                                ui.set_max_width(dock_max);
                                let can_play = self
                                    .selected_op
                                    .and_then(|index| self.toolpaths.get(index))
                                    .is_some_and(|paths| paths.iter().any(|path| !path.is_empty()))
                                    && self.stock_mask_task.is_none();
                                ui.add_enabled_ui(can_play, |ui| {
                                    let sim_active = self.view_mode == ViewMode::Simulation;
                                    let mut has_clock = false;

                                    // Row 1: Timeline Scrubber
                                    ui.horizontal(|ui| {
                                        if ui
                                            .small_button("◀")
                                            .on_hover_text(tr(
                                                lang,
                                                "Poprzedni ruch",
                                                "Previous move",
                                            ))
                                            .clicked()
                                        {
                                            self.step_sim_move(-1);
                                        }
                                        let slider_w = (dock_w - 148.0).max(110.0);
                                        ui.spacing_mut().slider_width = slider_w;
                                        if ui
                                            .add(
                                                egui::Slider::new(
                                                    &mut self.sim_progress,
                                                    0.0..=1.0,
                                                )
                                                .show_value(false),
                                            )
                                            .changed()
                                        {
                                            self.sim_playing = false;
                                            self.sim_nc_seconds = None;
                                        }
                                        if ui
                                            .small_button("▶")
                                            .on_hover_text(tr(
                                                lang,
                                                "Następny ruch",
                                                "Next move",
                                            ))
                                            .clicked()
                                        {
                                            self.step_sim_move(1);
                                        }
                                        let shown = self.displayed_sim_progress();
                                        egui::Frame::none()
                                            .fill(BG_ELEVATED)
                                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                            .rounding(Rounding::same(4.0))
                                            .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                            .show(ui, |ui| {
                                                ui.monospace(
                                                    egui::RichText::new(format!("{:.0}%", shown * 100.0))
                                                        .strong()
                                                        .size(12.0)
                                                        .color(ACCENT_YELLOW),
                                                );
                                            });
                                        let clock = self.selected_op.and_then(|i| self.job_timing.playback(i));
                                        has_clock = clock.is_some();
                                        if let Some(clock) = clock.filter(|_| self.sim_use_nc_time) {
                                            let elapsed = self.sim_nc_seconds.unwrap_or_else(|| {
                                                clock.seconds_at(f64::from(self.sim_progress))
                                            });
                                            ui.monospace(format!("{elapsed:.1} / {:.1} s", clock.duration()));
                                        } else if self.sim_use_nc_time {
                                            ui.label(tr(lang, "Brak czasu NC", "No NC time"));
                                        }
                                    });

                                    ui.add_space(3.0);

                                    // Row 2: Transport controls (left) + Speed & Options (right)
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(primary_button(if self.sim_playing {
                                                tr(lang, "Pauza", "Pause")
                                            } else {
                                                tr(lang, "Odtwórz", "Play")
                                            }))
                                            .clicked()
                                        {
                                            if !sim_active {
                                                self.enter_simulation_view();
                                            }
                                            if self.sim_progress >= 1.0 {
                                                self.reset_playback();
                                            }
                                            self.sim_playing = !self.sim_playing;
                                        }
                                        if ui
                                            .button(tr(lang, "Odtwórz wszystkie", "Preview All"))
                                            .on_hover_text(tr(
                                                lang,
                                                "Odtwarza kolejne operacje kumulatywnie na jednym materiale (jak w Aspire).",
                                                "Plays all enabled operations cumulatively on the same stock (Aspire-style).",
                                            ))
                                            .clicked()
                                        {
                                            self.start_preview_all_operations();
                                        }
                                        if ui.button(tr(lang, "Wynik op.", "Preview Op")).clicked() {
                                            if !sim_active {
                                                self.enter_simulation_view();
                                            }
                                            self.sim_playing = false;
                                            self.sim_progress = 1.0;
                                        }
                                        if ui.button(tr(lang, "Reset", "Reset")).clicked() {
                                            self.reset_playback();
                                        }
                                        if self.pending_voxel_replay.is_some() {
                                            ui.colored_label(
                                                ACCENT_YELLOW,
                                                tr(lang, "Nakładanie…", "Applying…"),
                                            );
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.menu_button(tr(lang, "Opcje", "Options"), |ui| {
                                                if ui.add_enabled(
                                                    has_clock || self.sim_use_nc_time,
                                                    egui::Checkbox::new(&mut self.sim_use_nc_time,
                                                        tr(lang, "Czas NC", "NC time")),
                                                ).on_hover_text(tr(lang,
                                                    "Czas nominalny operacji z karty ustawczej. Bez przyspieszeń.",
                                                    "Nominal operation time from the setup sheet. Excludes acceleration.",
                                                )).changed() {
                                                    self.sim_nc_seconds = None;
                                                }
                                                let was_ver = self.verify_mode;
                                                if ui
                                                    .add_enabled(
                                                        self.model.is_some(),
                                                        egui::Checkbox::new(
                                                            &mut self.verify_mode,
                                                            tr(lang, "Mapa odchyłek", "Deviation map"),
                                                        ),
                                                    )
                                                    .changed()
                                                    && self.verify_mode
                                                    && !was_ver
                                                    && self.deviation.field.is_none()
                                                    && !self.deviation.busy()
                                                {
                                                    if let Err(error) = self.begin_stock_comparison(false) {
                                                        self.deviation.error = Some(format!("{error:#}"));
                                                    }
                                                }
                                                let was_smooth = self.show_iso_surface;
                                                if ui
                                                    .checkbox(
                                                        &mut self.show_iso_surface,
                                                        tr(
                                                            lang,
                                                            "Siatka powierzchni (STL)",
                                                            "Surface mesh (STL)",
                                                        ),
                                                    )
                                                    .changed()
                                                    && self.show_iso_surface
                                                    && !was_smooth
                                                {
                                                    self.extract_iso_surface_once();
                                                }
                                                ui.checkbox(
                                                    &mut self.sim_show_full_path,
                                                    tr(lang, "Cała ścieżka", "Full Path"),
                                                );
                                                ui.checkbox(
                                                    &mut self.sim_show_path,
                                                    tr(lang, "Pokaż ścieżki", "Show toolpaths"),
                                                );
                                            });
                                            ui.add(
                                                egui::DragValue::new(&mut self.sim_speed)
                                                    .speed(0.1)
                                                    .range(0.1..=20.0)
                                                    .prefix("×"),
                                            );
                                        });
                                    });
                                });
                            });
                        });
                }
            });
    }

    pub(super) fn enter_simulation_view(&mut self) {
        self.view_mode = ViewMode::Simulation;
        if self.model.is_none() {
            self.refresh_viewport_stock();
        }
        if !self
            .selected_op
            .and_then(|i| self.toolpaths.get(i))
            .is_some_and(|paths| paths.iter().any(|path| !path.is_empty()))
        {
            self.selected_op = self
                .toolpaths
                .iter()
                .position(|paths| paths.iter().any(|path| !path.is_empty()));
        }
        self.reset_playback();
        self.update_sim_gcode();
        self.update_sim_viewport();
        let stock = self.viewport.as_ref().and_then(|vp| vp.stock_bounds);
        if let Some((min, max)) = self.include_fixture_bounds(stock) {
            self.camera.frame_material(min, max);
        }
    }
}

// ── Bottom sleek Status Bar + expandable Log drawer ─────────────────────────

impl OpenMillApp {
    pub(super) fn show_bottom_panel(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        egui::TopBottomPanel::bottom("studio_status_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(12.0, 5.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Active controller pill
                    egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(7.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&self.job.machine.post_processor)
                                    .size(11.5)
                                    .strong()
                                    .color(ACCENT_ORANGE_HOVER),
                            );
                        });

                    // Stock summary pill
                    let bounds = self.viewport.as_ref().and_then(|vp| vp.stock_bounds);
                    let stock_summary = stock_label(&self.job.stock, lang, bounds);
                    let badge = egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(7.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(stock_summary)
                                    .size(11.5)
                                    .color(ACCENT_YELLOW),
                            );
                        })
                        .response;
                    if let StockDef::BoundingBox { margin: [x, y, z] } = self.job.stock {
                        badge.on_hover_text(format!(
                            "{}  X {} · Y {} · Z {} mm",
                            tr(lang, "Marginesy", "Margins"),
                            dimension(x, lang), dimension(y, lang), dimension(z, lang),
                        ));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.show_log_drawer {
                            tr(lang, "Ukryj dziennik", "Hide log")
                        } else {
                            tr(lang, "Dziennik", "Log")
                        };
                        if ui.small_button(label).clicked() {
                            self.show_log_drawer = !self.show_log_drawer;
                        }
                        if self.show_log_drawer
                            && ui.small_button(tr(lang, "Wyczyść", "Clear")).clicked()
                        {
                            self.log.clear();
                        }
                        let last_msg = self
                            .log
                            .last()
                            .map(String::as_str)
                            .unwrap_or(tr(lang, "Gotowe", "Ready"));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(last_msg).size(12.0).color(TEXT_MUTED),
                            )
                            .truncate(),
                        )
                        .on_hover_text(last_msg);
                        let busy = self.generation.is_some()
                            || self.model_import.is_some()
                            || self.stock_mask_task.is_some();
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            3.5,
                            if busy { ACCENT_ORANGE } else { ACCENT_YELLOW },
                        );
                    });
                });

                if self.show_log_drawer {
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(110.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for msg in &self.log {
                                ui.label(egui::RichText::new(msg).size(12.0).color(TEXT_PRIMARY));
                            }
                        });
                }
            });
    }

    pub(super) fn show_right_panel(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        egui::SidePanel::right("simulate_export_panel")
            .resizable(true)
            .default_width(305.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::same(10.0)),
            )
            .show(ctx, |ui| {
                let previous = self.selected_op;
                egui::ComboBox::from_id_salt("simulation_operation")
                    .width(ui.available_width())
                    .selected_text(
                        previous
                            .and_then(|index| self.job.operations.get(index))
                            .map_or(tr(lang, "Wybierz operację", "Choose an operation"), |op| {
                                op.name.as_str()
                            }),
                    )
                    .show_ui(ui, |ui| {
                        for (index, op) in self.job.operations.iter().enumerate() {
                            if op.enabled
                                && self
                                    .toolpaths
                                    .get(index)
                                    .is_some_and(|paths| paths.iter().any(|path| !path.is_empty()))
                            {
                                ui.selectable_value(&mut self.selected_op, Some(index), &op.name);
                            }
                        }
                    });
                if previous != self.selected_op {
                    if let Some(new_op) = self.selected_op {
                        self.select_simulation_operation(new_op);
                    } else {
                        self.reset_playback();
                        self.update_sim_gcode();
                        self.update_sim_viewport();
                    }
                }

                // Aspire-style cumulative operation stages card
                let mut stage_click: Option<usize> = None;
                let active_op = self.selected_op;
                let active_prog = self.displayed_sim_progress();
                let replay_target = self.pending_voxel_replay.map(|p| p.target_op);
                card_frame().show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Etapy symulacji (kumulatywne)",
                            "Simulation Stages (Cumulative)",
                        ))
                        .strong()
                        .size(13.0)
                        .color(TEXT_PRIMARY),
                    );
                    for (index, op) in self.job.operations.iter().enumerate() {
                        if !op.enabled
                            || !self
                                .toolpaths
                                .get(index)
                                .is_some_and(|paths| paths.iter().any(|p| !p.is_empty()))
                        {
                            continue;
                        }
                        let is_active = active_op == Some(index);
                        let is_done = active_op.is_some_and(|sel| index < sel)
                            || (is_active && active_prog >= 1.0 - 1e-4 && replay_target.is_none());
                        let prefix = if is_done {
                            "✓"
                        } else if is_active {
                            "▶"
                        } else {
                            "○"
                        };
                        let label = if is_active {
                            format!("{prefix} {}. {} ({:.0}%)", index + 1, op.name, active_prog * 100.0)
                        } else {
                            format!("{prefix} {}. {}", index + 1, op.name)
                        };
                        ui.horizontal(|ui| {
                            tier_badge(ui, strategy_tier(&op.strategy), lang);
                            if ui.selectable_label(is_active, label).clicked() && !is_active {
                                stage_click = Some(index);
                            }
                        });
                    }
                });
                if let Some(target_idx) = stage_click {
                    if self.view_mode != ViewMode::Simulation {
                        self.enter_simulation_view();
                    }
                    self.select_simulation_operation(target_idx);
                }

                card_frame().show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Eksport i weryfikacja",
                            "Export & Verification",
                        ))
                        .strong()
                        .size(14.5)
                        .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    let post_name = self.job.machine.post_processor.clone();
                    self.show_partial_outlines(ui);
                    if ui
                        .add_sized(
                            [ui.available_width(), 34.0],
                            primary_button(format!(
                                "{} ({post_name})",
                                tr(lang, "Eksportuj G-code", "Export G-code")
                            )),
                        )
                        .clicked()
                    {
                        self.action_export_default_gcode();
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .button(tr(lang, "Sprawdź ścieżki", "Verify toolpaths"))
                            .clicked()
                        {
                            self.action_verify();
                        }
                        if ui.button(tr(lang, "Karta HTML", "Setup Sheet")).clicked() {
                            self.action_export_setup_sheet();
                        }
                    });
                    if ui
                        .button(tr(
                            lang,
                            "Zapisz obrobiony półfabrykat (.stl)",
                            "Export carved stock (.stl)",
                        ))
                        .clicked()
                    {
                        self.action_export_carved_stock_stl();
                    }
                    if let Some(index) = self.selected_op {
                        if let crate::setup_sheet::OperationTiming::Ready(metrics) = self.job_timing.operation(index) {
                            show_pass_counts(ui, lang, metrics);
                        }
                    }
                    self.show_stock_comparison(ui);
                    self.show_verified_contact(ui);
                });

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(tr(lang, "Podgląd G-Code", "G-Code Preview"))
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.separator();

                if self.sim_gcode.is_empty() {
                    ui.weak(tr(
                        lang,
                        "Wygeneruj i wybierz operację w kroku 4. CAM, aby podejrzeć linie G-Code.",
                        "Generate and select an operation in step 4. CAM to inspect G-Code lines.",
                    ));
                } else {
                    let total_points = self
                        .selected_op
                        .and_then(|i| self.toolpaths.get(i))
                        .map_or(0, |paths| {
                            paths.iter().map(|path| path.points.len()).sum::<usize>()
                        });
                    let current = (self.displayed_sim_progress()
                        * total_points.saturating_sub(1) as f32)
                        .round() as usize;
                    let row_height = ui.text_style_height(&egui::TextStyle::Monospace) + 4.0;
                    let focused = self.focused_nc_row(current);
                    let scroll_to_block = self.verified_contact.as_mut()
                        .is_some_and(|contact| std::mem::take(&mut contact.scroll_to_block));
                    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
                    let target = self.nc_follow.seek(current, focused.is_some());
                    if let Some(row) = focused.filter(|_| scroll_to_block).map(|p| p.0).or(target) {
                        area = area.vertical_scroll_offset(row.saturating_sub(3) as f32 * (row_height + ui.spacing().item_spacing.y));
                    }
                    area
                        .show_rows(ui, row_height, self.sim_gcode.len(), |ui, rows| {
                            // The final virtualized row may be only partly visible.
                            self.nc_follow.visible = rows.start..rows.end.saturating_sub(1);
                            for index in rows {
                                let (code, point) = &self.sim_gcode[index];
                                let text = code.trim_end();
                                let color = match focused {
                                    Some((row, color)) if row == index => color,
                                    None if *point == Some(current) || self.nc_follow.rows.get(current) == Some(&index) => ACCENT_YELLOW,
                                    _ => TEXT_PRIMARY,
                                };
                                let response = ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(text).monospace().color(color),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(text);
                                if response.clicked() {
                                    if let Some(point) = point.filter(|_| total_points > 1) {
                                        self.sim_progress =
                                            point as f32 / (total_points - 1) as f32;
                                        self.sim_playing = false;
                                    }
                                }
                            }
                        });
                }
            });
    }

    pub(super) fn get_sim_tool_pose(
        &self,
    ) -> Option<(nalgebra::Isometry3<f32>, openmill_core::Tool)> {
        self.get_tool_pose_at(self.displayed_sim_progress())
    }

    pub(super) fn get_tool_pose_at(
        &self,
        progress: f32,
    ) -> Option<(nalgebra::Isometry3<f32>, openmill_core::Tool)> {
        let paths = self.toolpaths.get(self.selected_op?)?;
        let sample = openmill_core::toolpath::playback::playback_sample(paths, f64::from(progress))?;
        let tool = self.job.tools.iter().find(|t| t.id == sample.tool_id)?.clone();
        Some((sample.pose.cast::<f32>(), tool))
    }

    fn project_travel_bounds(&self) -> Option<openmill_core::AxisLimits> {
        let limits = &self.job.machine.travel_limits;
        let Some(reference) = &self.job.machine_travel_reference else { return Some(limits.clone()) };
        let tool = self.selected_op.and_then(|index| {
            if self.view_mode == ViewMode::Simulation {
                let paths = self.toolpaths.get(index)?;
                openmill_core::toolpath::playback::playback_sample(
                    paths,
                    f64::from(self.displayed_sim_progress()),
                )
                    .map(|sample| sample.tool_id)
            } else {
                self.job.operations.get(index).map(|op| op.tool_id)
            }
        }).or_else(|| {
            self.selected_tool.and_then(|index| self.job.tools.get(index)).map(|tool| tool.id)
        }).or_else(|| {
            (reference.tool_machine_z.len() == 1)
                .then(|| reference.tool_machine_z.keys().next().copied())
                .flatten()
        })?;
        let offset = reference.machine_offset(tool)?;
        let translated = openmill_core::AxisLimits {
            x: (limits.x.0 - offset.x, limits.x.1 - offset.x),
            y: (limits.y.0 - offset.y, limits.y.1 - offset.y),
            z: (limits.z.0 - offset.z, limits.z.1 - offset.z),
        };
        let valid = [translated.x, translated.y, translated.z].into_iter()
            .all(|(min, max)| min.is_finite() && max.is_finite() && min <= max);
        valid.then_some(translated)
    }
}

pub(super) fn show_pass_counts(ui: &mut egui::Ui, lang: Lang, metrics: &ToolpathMetrics) {
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!(
            "{}  {}",
            tr(lang, "Przejścia", "Passes"),
            crate::setup_sheet::pass_count(metrics.machining_passes),
        )).on_hover_text(if metrics.machining_passes.is_some() {
            tr(lang, "Przejścia strategii wykonane w NC", "Strategy passes present in NC")
        } else {
            tr(lang, "Brak granic przejść dla części ścieżek", "Pass boundaries unavailable for some paths")
        });
        ui.weak(format!("{}  {}", tr(lang, "Ciągi posuwu NC", "NC feed runs"), metrics.feed_runs))
            .on_hover_text(tr(
                lang,
                "Grupy ruchów w posuwie rozdzielone przejazdem szybkim, zmianą narzędzia lub granicą operacji. Jeden cykl gwintowania liczy się jako jeden ciąg.",
                "Groups of moving feed blocks separated by rapids, tool changes or operation boundaries. Each tapping cycle counts as one run.",
            ));
    });
}

// Keep the three decimal places used for mm settings without trailing zeros.
fn dimension(value: f64, lang: Lang) -> String {
    let mm = format!("{value:.3}");
    let short = mm.trim_end_matches('0').trim_end_matches('.');
    match lang {
        Lang::Pl => short.replace('.', ","),
        Lang::En => short.to_owned(),
    }
}

fn stock_label(stock: &StockDef, lang: Lang, bounds: Option<([f32; 3], [f32; 3])>) -> String {
    let prefix = tr(lang, "Półfabrykat", "Stock");
    let mm = |v| dimension(v, lang);
    match *stock {
        StockDef::FixedBox { width, depth, height } =>
            format!("{prefix}  {} × {} × {} mm", mm(width), mm(depth), mm(height)),
        StockDef::Cylinder { diameter, height } =>
            format!("{prefix}  Ø{} × {} mm", mm(diameter), mm(height)),
        StockDef::BoundingBox { margin: [x, y, z] } => {
            if let Some((min, max)) = bounds {
                let [w, d, h] = std::array::from_fn(|i| mm(f64::from(max[i] - min[i])));
                format!("{prefix}  {w} × {d} × {h} mm")
            } else {
                format!("{}  {} / {} / {} mm", tr(lang, "Marginesy", "Margins"), mm(x), mm(y), mm(z))
            }
        }
        StockDef::ImportedModel => tr(lang, "Półfabrykat z modelu", "Stock from model").into(),
        StockDef::MeshFile { .. } => {
            if let Some((min, max)) = bounds {
                let [w, d, h] = std::array::from_fn(|i| mm(f64::from(max[i] - min[i])));
                format!("{prefix} ({})  {w} × {d} × {h} mm", tr(lang, "siatka", "mesh"))
            } else {
                tr(lang, "Półfabrykat z pliku", "Stock from file").into()
            }
        }
    }
}

#[test]
fn stock_labels_keep_fractional_millimetres() {
    let stock = StockDef::FixedBox { width: 18.3, depth: 18.1, height: 4.0 };
    assert_eq!(stock_label(&stock, Lang::Pl, None), "Półfabrykat  18,3 × 18,1 × 4 mm");
    let stock = StockDef::BoundingBox { margin: [0.; 3] };
    assert_eq!(stock_label(&stock, Lang::Pl, Some(([-5., -10., -1.], [5., 10., 4.]))),
        "Półfabrykat  10 × 20 × 5 mm");
    assert_eq!(stock_label(&StockDef::Cylinder { diameter: 2.45, height: 3.125 }, Lang::En, None),
        "Stock  Ø2.45 × 3.125 mm");
    assert_eq!(dimension(f64::from(18.3_f32), Lang::Pl), "18,3");
}

/// Map source points to NC rows once per generation. Jump only when the
/// cursor moves out of view, so scrolling by hand works while paused.
#[derive(Default)]
pub(super) struct NcFollow {
    rows: Vec<usize>,
    last: Option<usize>,
    visible: std::ops::Range<usize>,
}

impl NcFollow {
    pub(super) fn new(lines: &[(String, Option<usize>)], count: usize) -> Self {
        let mut rows = vec![usize::MAX; count];
        let mut previous = None;
        for (row, (line, source)) in lines.iter().enumerate() {
            if let (Some(start), Some(end)) = (previous, *source) {
                if end > start && end < count && (line.starts_with("G02 ") || line.starts_with("G03 ")) {
                    rows[start + 1..=end].fill(row);
                }
            }
            if source.is_some() {
                previous = *source;
            }
            if let Some(slot) = source.and_then(|point| rows.get_mut(point)) {
                *slot = (*slot).min(row);
            }
        }
        Self { rows, ..Default::default() }
    }

    fn seek(&mut self, current: usize, contact: bool) -> Option<usize> {
        if self.last.replace(current) == Some(current) || contact {
            return None;
        }
        let row = *self.rows.get(current)?;
        (row != usize::MAX && !self.visible.contains(&row)).then_some(row)
    }
}

#[test]
fn nc_follow_maps_an_arc_to_all_covered_points() {
    let lines = [("G1 X1".into(),Some(0)), ("G17".into(),None), ("G03 X0 Y1 I-1 J0".into(),Some(6))];
    let follow = NcFollow::new(&lines,7);
    assert_eq!(follow.rows, vec![0,2,2,2,2,2,2]);
}

#[test]
fn nc_follow_handles_skipped_points_manual_scroll_and_collision_focus() {
    let lines = [None, Some(0), Some(2), Some(2), None, Some(3)].map(|p| (String::new(), p));
    let mut follow = NcFollow::new(&lines, 4);
    assert_eq!(follow.seek(3, false), Some(5));
    follow.visible = 0..2;
    assert_eq!(follow.seek(3, false), None);
    assert_eq!(follow.seek(1, false), None);
    assert_eq!(follow.seek(2, false), Some(2));
    assert_eq!(follow.seek(0, false), None);
    assert_eq!(follow.seek(3, true), None);
}
