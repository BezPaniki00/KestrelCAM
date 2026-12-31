//! Keyboard shortcuts for global actions, 2D Design mode, and 3D Viewport modes.
//!
//! Global Undo/Redo runs first (routing to relief delta history while sculpting).
//! All other shortcuts are strictly skipped when `ctx.wants_keyboard_input()` so
//! typing, copy/paste, select-all, and backspace inside `TextEdit`/`DragValue` work normally.

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use openmill_core::{Fixture, Operation};

use super::theme::tr;
use super::{AppTab, OpenMillApp, ViewMode};

#[derive(Debug, Clone)]
pub(super) enum Clipboard3D {
    ModelTransform {
        position: [f64; 3],
        rotation_deg: [f64; 3],
        scale: [f64; 3],
    },
    Fixture(Fixture),
    Operation(Operation),
}

fn shortcut(modifiers: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(modifiers, key)
}

fn ctrl(key: Key) -> KeyboardShortcut {
    shortcut(Modifiers::CTRL, key)
}

fn ctrl_shift(key: Key) -> KeyboardShortcut {
    shortcut(Modifiers::CTRL | Modifiers::SHIFT, key)
}

impl OpenMillApp {
    pub(super) fn fit_3d_camera(&mut self) {
        if let Some(m) = self.model.as_ref() {
            self.camera.focus_on_aabb(
                [m.aabb.mins.x, m.aabb.mins.y, m.aabb.mins.z],
                [m.aabb.maxs.x, m.aabb.maxs.y, m.aabb.maxs.z],
            );
        } else if let Some((bmin, bmax)) = self.viewport.as_ref().and_then(|vp| vp.stock_bounds) {
            self.camera.focus_on_aabb(bmin, bmax);
        } else if let Some(mesh) = self.stock_mesh.as_ref() {
            let b = mesh.local_aabb();
            self.camera.focus_on_aabb(
                [b.mins.x, b.mins.y, b.mins.z],
                [b.maxs.x, b.maxs.y, b.maxs.z],
            );
        } else {
            let (dx, dy, dz) = match self.job.stock {
                openmill_core::StockDef::FixedBox {
                    width,
                    depth,
                    height,
                } => (width as f32, depth as f32, height as f32),
                openmill_core::StockDef::Cylinder { diameter, height } => {
                    (diameter as f32, diameter as f32, height as f32)
                }
                _ => (100.0, 100.0, 24.0),
            };
            self.camera
                .focus_on_aabb([-dx * 0.5, -dy * 0.5, 0.0], [dx * 0.5, dy * 0.5, dz]);
        }
    }

    pub(super) fn copy_3d_selection(&mut self) {
        if self.active_tab == AppTab::Setup {
            if let Some(idx) = self.selected_fixture {
                if let Some(f) = self.job.fixtures.get(idx) {
                    self.clipboard_3d = Some(Clipboard3D::Fixture(f.clone()));
                    self.log.push(format!(
                        "{}: {}",
                        tr(self.lang, "Skopiowano mocowanie", "Copied fixture"),
                        f.name
                    ));
                    return;
                }
            }
        }
        if self.active_tab == AppTab::Manufacturing {
            if let Some(idx) = self.selected_op {
                if let Some(op) = self.job.operations.get(idx) {
                    self.clipboard_3d = Some(Clipboard3D::Operation(op.clone()));
                    self.log.push(format!(
                        "{}: {}",
                        tr(self.lang, "Skopiowano operację", "Copied operation"),
                        op.name
                    ));
                    return;
                }
            }
        }
        if let Some(m) = self.model.as_ref() {
            self.clipboard_3d = Some(Clipboard3D::ModelTransform {
                position: [m.position.x, m.position.y, m.position.z],
                rotation_deg: m.rotation_deg,
                scale: m.scale,
            });
            self.log.push(
                tr(
                    self.lang,
                    "Skopiowano transformację modelu 3D (Ctrl+C).",
                    "Copied 3D model transform (Ctrl+C).",
                )
                .into(),
            );
        }
    }

    pub(super) fn cut_3d_selection(&mut self) {
        if self.active_tab == AppTab::Setup {
            if let Some(idx) = self.selected_fixture {
                if idx < self.job.fixtures.len() {
                    let removed = self.job.fixtures.remove(idx);
                    self.clipboard_3d = Some(Clipboard3D::Fixture(removed.clone()));
                    self.selected_fixture = None;
                    self.verified_contact = None;
                    self.log.push(format!(
                        "{}: {}",
                        tr(self.lang, "Wycięto mocowanie", "Cut fixture"),
                        removed.name
                    ));
                    return;
                }
            }
        }
        if self.active_tab == AppTab::Manufacturing {
            if let Some(idx) = self.selected_op {
                if idx < self.job.operations.len() {
                    let removed = self.job.operations.remove(idx);
                    if idx < self.toolpaths.len() {
                        self.toolpaths.remove(idx);
                    }
                    self.toolpaths_job = None;
                    self.clipboard_3d = Some(Clipboard3D::Operation(removed.clone()));
                    self.selected_op = (!self.job.operations.is_empty())
                        .then(|| idx.min(self.job.operations.len() - 1));
                    self.verified_contact = None;
                    self.log.push(format!(
                        "{}: {}",
                        tr(self.lang, "Wycięto operację", "Cut operation"),
                        removed.name
                    ));
                }
            }
        }
    }

    pub(super) fn paste_3d_clipboard(&mut self) {
        let Some(item) = self.clipboard_3d.clone() else {
            return;
        };
        match item {
            Clipboard3D::Fixture(mut f) => {
                f.position[0] += 10.0;
                let name = f.name.clone();
                self.job.fixtures.push(f);
                self.selected_fixture = Some(self.job.fixtures.len() - 1);
                self.verified_contact = None;
                self.log.push(format!(
                    "{}: {name}",
                    tr(self.lang, "Wklejono mocowanie", "Pasted fixture")
                ));
            }
            Clipboard3D::Operation(mut op) => {
                op.id = openmill_core::job::new_entity_id();
                let name = op.name.clone();
                self.job.operations.push(op);
                self.toolpaths.push(Vec::new());
                self.toolpaths_job = None;
                self.selected_op = Some(self.job.operations.len() - 1);
                self.verified_contact = None;
                self.log.push(format!(
                    "{}: {name}",
                    tr(self.lang, "Wklejono operację", "Pasted operation")
                ));
            }
            Clipboard3D::ModelTransform {
                position,
                rotation_deg,
                scale,
            } => {
                if self.model.is_some() {
                    self.apply_model_transform(position, rotation_deg, scale);
                    self.log.push(
                        tr(
                            self.lang,
                            "Wklejono transformację modelu 3D (Ctrl+V).",
                            "Pasted 3D model transform (Ctrl+V).",
                        )
                        .into(),
                    );
                }
            }
        }
    }

    pub(super) fn duplicate_3d_selection(&mut self) {
        if self.active_tab == AppTab::Setup {
            if let Some(idx) = self.selected_fixture {
                if let Some(mut f) = self.job.fixtures.get(idx).cloned() {
                    f.position[0] += 10.0;
                    let name = f.name.clone();
                    self.job.fixtures.push(f);
                    self.selected_fixture = Some(self.job.fixtures.len() - 1);
                    self.verified_contact = None;
                    self.log.push(format!(
                        "{}: {name}",
                        tr(self.lang, "Zduplikowano mocowanie", "Duplicated fixture")
                    ));
                    return;
                }
            }
        }
        if self.active_tab == AppTab::Manufacturing {
            if let Some(idx) = self.selected_op {
                if let Some(mut op) = self.job.operations.get(idx).cloned() {
                    op.id = openmill_core::job::new_entity_id();
                    let name = op.name.clone();
                    self.job.operations.push(op);
                    self.toolpaths.push(Vec::new());
                    self.toolpaths_job = None;
                    self.selected_op = Some(self.job.operations.len() - 1);
                    self.verified_contact = None;
                    self.log.push(format!(
                        "{}: {name}",
                        tr(self.lang, "Zduplikowano operację", "Duplicated operation")
                    ));
                }
            }
        }
    }

    pub(super) fn delete_3d_selection(&mut self) {
        if self.active_tab == AppTab::Setup {
            if let Some(idx) = self.selected_fixture {
                if idx < self.job.fixtures.len() {
                    let removed = self.job.fixtures.remove(idx);
                    self.selected_fixture = None;
                    self.verified_contact = None;
                    self.log.push(format!(
                        "{}: {}",
                        tr(self.lang, "Usunięto mocowanie", "Deleted fixture"),
                        removed.name
                    ));
                    return;
                }
            }
        }
        if self.active_tab == AppTab::Manufacturing {
            if let Some(idx) = self.selected_op {
                if idx < self.job.operations.len() {
                    let removed = self.job.operations.remove(idx);
                    if idx < self.toolpaths.len() {
                        self.toolpaths.remove(idx);
                    }
                    self.toolpaths_job = None;
                    self.selected_op = (!self.job.operations.is_empty())
                        .then(|| idx.min(self.job.operations.len() - 1));
                    self.verified_contact = None;
                    self.log.push(format!(
                        "{}: {}",
                        tr(self.lang, "Usunięto operację", "Deleted operation"),
                        removed.name
                    ));
                }
            }
        }
    }

    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.wizard.open {
            return;
        }
        // 1. Global Undo / Redo (works even inside numeric fields, routes to relief delta while sculpting)
        let (do_redo, do_undo) = ctx.input_mut(|i| {
            let redo =
                i.consume_shortcut(&ctrl(Key::Y)) || i.consume_shortcut(&ctrl_shift(Key::Z));
            let undo = i.consume_shortcut(&ctrl(Key::Z));
            (redo, undo)
        });
        if do_undo {
            if self.sculpt_mode
                && self.active_heightfield.is_some()
                && self.relief_history.undo_len() > 0
            {
                let _ = self.action_relief_undo();
            } else {
                self.step_history(false);
            }
        }
        if do_redo {
            if self.sculpt_mode
                && self.active_heightfield.is_some()
                && self.relief_history.redo_len() > 0
            {
                let _ = self.action_relief_redo();
            } else {
                self.step_history(true);
            }
        }

        // Never hijack typing, selection, clipboard, or backspace inside text/numeric widgets.
        if ctx.wants_keyboard_input() {
            return;
        }

        // 2. Global File shortcuts
        let (save_json, save_omp, open_json, open_omp) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&ctrl_shift(Key::S)),
                i.consume_shortcut(&ctrl(Key::S)),
                i.consume_shortcut(&ctrl_shift(Key::O)),
                i.consume_shortcut(&ctrl(Key::O)),
            )
        });
        if save_json {
            self.action_save_job();
            return;
        }
        if save_omp {
            self.action_save_bundle();
            return;
        }
        if open_json {
            self.action_open_job();
            return;
        }
        if open_omp {
            self.action_open_bundle();
            return;
        }

        // 3. 2D Mode shortcuts
        if self.active_tab == AppTab::Design {
            let (deselect_all, select_all, copy, cut, paste, duplicate, ungroup, group, del, fit) =
                ctx.input_mut(|i| {
                    let deselect_all = i.consume_shortcut(&ctrl_shift(Key::A));
                    let select_all = i.consume_shortcut(&ctrl(Key::A));
                    let copy = i.consume_shortcut(&ctrl(Key::C));
                    let cut = i.consume_shortcut(&ctrl(Key::X));
                    let paste = i.consume_shortcut(&ctrl(Key::V));
                    let duplicate = i.consume_shortcut(&ctrl(Key::D));
                    let ungroup = i.consume_shortcut(&ctrl_shift(Key::G));
                    let group = i.consume_shortcut(&ctrl(Key::G));
                    let no_mod = !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.command;
                    let del = no_mod
                        && (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace));
                    let fit = no_mod
                        && !i.modifiers.shift
                        && (i.key_pressed(Key::F) || i.key_pressed(Key::Home));
                    (
                        deselect_all,
                        select_all,
                        copy,
                        cut,
                        paste,
                        duplicate,
                        ungroup,
                        group,
                        del,
                        fit,
                    )
                });
            if deselect_all {
                self.design.selected.clear();
            } else if select_all {
                self.select_all_visible_2d();
            }
            if copy {
                let r = self.copy_objects();
                self.design_result(r);
            }
            if cut {
                let r = self.remove_objects(true);
                self.design_result(r);
            }
            if paste {
                let r = self.paste_objects();
                self.design_result(r);
            }
            if duplicate {
                let r = self.duplicate_objects();
                self.design_result(r);
            }
            if ungroup {
                self.ungroup_selected_2d();
            } else if group {
                self.group_selected_2d();
            }
            if del
                && !self.design.edit_nodes
                && self.design.drawing.is_none()
                && self.design.measure.is_none()
                && !self.design.selected.is_empty()
            {
                let r = self.remove_objects(false);
                self.design_result(r);
            }
            if fit {
                self.design.fit = true;
            }
            return;
        }

        // 4. 3D Mode shortcuts (Setup, Sculpt, Manufacturing, Simulate)
        if matches!(
            self.active_tab,
            AppTab::Setup | AppTab::Sculpt | AppTab::Manufacturing | AppTab::Simulate
        ) {
            let (select_all, copy, cut, paste, duplicate, reset_xform, del, fit, v_iso, v_top, v_front, v_right, toggle_play) =
                ctx.input_mut(|i| {
                    let select_all = i.consume_shortcut(&ctrl(Key::A));
                    let copy = i.consume_shortcut(&ctrl(Key::C));
                    let cut = i.consume_shortcut(&ctrl(Key::X));
                    let paste = i.consume_shortcut(&ctrl(Key::V));
                    let duplicate = i.consume_shortcut(&ctrl(Key::D));
                    let reset_xform = i.consume_shortcut(&ctrl(Key::Num0));
                    let no_mod = !i.modifiers.ctrl
                        && !i.modifiers.alt
                        && !i.modifiers.command
                        && !i.modifiers.shift;
                    let del = !i.modifiers.ctrl
                        && !i.modifiers.alt
                        && !i.modifiers.command
                        && (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace));
                    let fit = no_mod && (i.key_pressed(Key::F) || i.key_pressed(Key::Home));
                    let v_iso = no_mod && i.key_pressed(Key::Num1);
                    let v_top = no_mod && i.key_pressed(Key::Num7);
                    let v_front = no_mod && i.key_pressed(Key::Num3);
                    let v_right = no_mod && i.key_pressed(Key::Num5);
                    let toggle_play = no_mod && i.key_pressed(Key::Space);
                    (
                        select_all,
                        copy,
                        cut,
                        paste,
                        duplicate,
                        reset_xform,
                        del,
                        fit,
                        v_iso,
                        v_top,
                        v_front,
                        v_right,
                        toggle_play,
                    )
                });
            if select_all {
                if self.model.is_some() {
                    self.fit_3d_camera();
                } else if self.active_tab == AppTab::Setup && !self.job.fixtures.is_empty() {
                    self.selected_fixture = Some(0);
                }
            }
            if copy {
                self.copy_3d_selection();
            }
            if cut {
                self.cut_3d_selection();
            }
            if paste {
                self.paste_3d_clipboard();
            }
            if duplicate {
                self.duplicate_3d_selection();
            }
            if reset_xform && self.model.is_some() {
                self.reset_model_transform();
            }
            if del {
                self.delete_3d_selection();
            }
            if fit {
                self.fit_3d_camera();
            }
            if v_iso {
                self.camera.view_iso();
            } else if v_top {
                self.camera.view_top();
            } else if v_front {
                self.camera.view_front();
            } else if v_right {
                self.camera.view_right();
            }
            if toggle_play && self.view_mode == ViewMode::Simulation {
                self.sim_playing = !self.sim_playing;
            }
        }
    }
}
