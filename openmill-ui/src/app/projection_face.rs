//! Surface targeting for one Outline operation. This is separate from
//! recognition of drilling and pocket features in the CAM browser.
use super::{
    generation_error_text,
    theme::{should_show_setting, tier_badge, tr, UiMode, ACCENT_AMBER},
    tooltips::tip_for,
    AppTab, OpenMillApp,
};
use eframe::egui;
use openmill_core::{surface::selection::ProjectionFace, Operation};

#[derive(Default)]
pub(super) struct FacePicker {
    pub(super) pending: Option<String>,
    displayed: Option<(ProjectionFace, [f64; 3], [f64; 3])>,
    count: usize,
    error: Option<String>,
}

fn enabled(op: &Operation) -> bool {
    op.strategy == "Outline V-Carve" && op.params["surface_projection"]["enabled"] == true
}

fn target(op: &Operation) -> Option<ProjectionFace> {
    serde_json::from_value(op.params["surface_projection"]["face"].clone()).ok()
}

impl FacePicker {
    pub(super) fn active(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn showing(&self) -> bool {
        self.displayed.is_some() && self.count > 0
    }
}

impl OpenMillApp {
    pub(super) fn projection_controls(&mut self, ui: &mut egui::Ui, idx: usize) {
        let op = &mut self.job.operations[idx];
        if op.strategy != "Outline V-Carve" {
            return;
        }
        let lang = self.lang;
        let mut project = enabled(op);
        let proj_changed = ui
            .horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.checkbox(
                    &mut project,
                    tr(
                        lang,
                        "Rzutuj na powierzchnię 3D z kompensacją",
                        "Project and compensate on a 3D surface",
                    ),
                )
                .on_hover_text(tip_for("strategy_outline_projection", lang))
                .changed()
            })
            .inner;
        if proj_changed {
            if let Ok(mut p) =
                openmill_core::decode_params::<openmill_core::OutlineVCarveParams>(&op.params)
            {
                let sp = p.surface_projection.get_or_insert_with(Default::default);
                sp.enabled = project;
                op.params["surface_projection"] = serde_json::to_value(sp).unwrap();
                if project {
                    op.params["allow_partial_outline"] = false.into();
                }
            }
        }
        if !enabled(op) {
            return;
        }
        let picker = &mut self.projection_picker;
        let pending = picker.pending.as_ref() == Some(&op.id);
        let face = target(op);
        if self.model.is_none() {
            ui.colored_label(
                ACCENT_AMBER,
                tr(
                    lang,
                    "Wczytaj model lub wyłącz projekcję 3D.",
                    "Load a model or disable 3D projection.",
                ),
            );
            return;
        }
        if pending {
            ui.label(tr(
                lang,
                "Kliknij powierzchnię na modelu. Esc anuluje wybór.",
                "Click the model surface. Esc cancels the pick.",
            ));
        } else if face.is_some() {
            if picker.showing() {
                ui.label(tr(
                    lang,
                    "Wybrana powierzchnia jest zaznaczona na niebiesko.",
                    "The selected surface is highlighted in blue.",
                ));
                if should_show_setting(self.ui_mode, UiMode::Advanced, false) {
                    ui.weak(format!(
                        "{}  {}",
                        tr(lang, "Trójkąty", "Triangles"),
                        picker.count
                    ));
                }
            }
        } else {
            ui.weak(tr(
                lang,
                "Automatycznie na najwyższej powierzchni pod wzorem.",
                "Automatically use the highest surface under the design.",
            ));
        }
        if let Some(message) = &picker.error {
            ui.colored_label(ACCENT_AMBER, message);
        }
        ui.horizontal_wrapped(|ui| {
            let label = if pending {
                tr(lang, "Anuluj wybór", "Cancel pick")
            } else if face.is_some() {
                tr(lang, "Zmień powierzchnię", "Change surface")
            } else {
                tr(lang, "Wskaż powierzchnię", "Pick surface")
            };
            if ui.button(label).clicked() {
                picker.pending = (!pending).then(|| op.id.clone());
                picker.error = None;
                self.pick_face_mode = false;
                if !pending {
                    if let Some(vp) = &mut self.viewport {
                        vp.clear_pick();
                    }
                    picker.displayed = None;
                }
            }
            if face.is_some() && ui.button(tr(lang, "Automatycznie", "Automatic")).clicked() {
                op.params["surface_projection"]
                    .as_object_mut()
                    .unwrap()
                    .remove("face");
                picker.pending = None;
                picker.error = None;
            }
        });
        if let Some(face) = target(op).filter(|face| {
            !pending
                && should_show_setting(
                    self.ui_mode,
                    UiMode::Advanced,
                    (face.join_deg - 10.0).abs() > 1e-6,
                )
        }) {
            let mut degrees = face.join_deg;
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Advanced, lang);
                if ui.add(egui::Slider::new(&mut degrees,0.0..=45.0).suffix("°")
                    .text(tr(lang,"Łączenie ścian","Join angle"))).on_hover_text(tr(lang,
                       "Maksymalny kąt między sąsiednimi trójkątami. Zmniejsz, by oddzielić sąsiednie skosy.",
                       "Maximum angle between neighbouring triangles. Decrease to separate adjacent slopes.")).changed() {
                    op.params["surface_projection"]["face"]["join_deg"] = degrees.into();
                }
            });
        }
        ui.separator();
    }

    pub(super) fn sync_projection_face(&mut self) {
        let picker = &mut self.projection_picker;
        let op = self
            .selected_op
            .and_then(|i| self.job.operations.get(i))
            .filter(|op| {
                self.active_tab == AppTab::Manufacturing && enabled(op) && !self.pick_face_mode
            });
        if picker.pending.is_some() && picker.pending.as_ref() != op.map(|o| &o.id) {
            picker.pending = None;
            picker.error = None;
        }
        let key = op
            .and_then(target)
            .zip(self.model.as_ref())
            .map(|(face, m)| (face, m.position.into(), m.rotation_deg));
        if key == picker.displayed {
            return;
        }
        picker.displayed = key;
        picker.count = 0;
        picker.error = None;
        let (Some(vp), Some(rs)) = (&mut self.viewport, &self.render_state) else {
            return;
        };
        vp.clear_pick();
        let (Some((face, _, _)), Some(model)) = (key, &self.model) else {
            return;
        };
        match face.resolve(model) {
            Ok(mask) => {
                let tris: Vec<_> = model
                    .mesh
                    .indices()
                    .iter()
                    .zip(mask)
                    .filter(|(_, picked)| *picked)
                    .map(|(tri, _)| tri.map(|i| model.mesh.vertices()[i as usize]))
                    .collect();
                picker.count = tris.len();
                vp.upload_projection_triangles(&rs.device, &tris);
            }
            Err(error) => picker.error = Some(generation_error_text(self.lang, &error)),
        }
    }

    pub(super) fn pick_projection_face(
        &mut self,
        click: egui::Pos2,
        rect: egui::Rect,
    ) -> anyhow::Result<()> {
        let model = self
            .model
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No model"))?;
        let op = self
            .selected_op
            .and_then(|i| self.job.operations.get_mut(i))
            .filter(|op| enabled(op) && self.projection_picker.pending.as_ref() == Some(&op.id))
            .ok_or_else(|| anyhow::anyhow!("Projection operation changed"))?;
        let (origin, dir) = self.camera.ray_from_screen(
            click.x - rect.left(),
            click.y - rect.top(),
            rect.width(),
            rect.height(),
        );
        let join = target(op).map_or(10., |f| f.join_deg);
        let face = ProjectionFace::pick(model, origin, dir, join)?;
        op.params["surface_projection"]["face"] = serde_json::to_value(face)?;
        self.projection_picker.pending = None;
        self.projection_picker.error = None;
        self.sync_projection_face();
        Ok(())
    }

    pub(super) fn projection_pointer(&mut self, response: &egui::Response, rect: egui::Rect) {
        if response.ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.projection_picker.pending = None;
            self.projection_picker.error = None;
            return;
        }
        if response.hovered() {
            response.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if let Some(click) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
        {
            if let Err(error) = self.pick_projection_face(click, rect) {
                self.projection_picker.error = Some(generation_error_text(self.lang, &error));
            }
            response.ctx.request_repaint();
        }
    }
}
