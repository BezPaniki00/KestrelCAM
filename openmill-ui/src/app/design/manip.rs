//! PrusaSlicer-style floating 2D manipulation toolbar, contextual numeric popover,
//! and interactive 2D canvas gizmo (Move, Scale, Rotate + Center / Flip X / Flip Y).

use eframe::egui::{self, Color32, FontId, Pos2, Rounding, Stroke, Vec2};
use openmill_core::geometry2d::{entity_bounds, Affine2, Point2};

use super::super::gizmo::{
    hud_tool_button_icon, paint_drag_badge, HudIcon, ManipTool, AXIS_X_COLOR, AXIS_Y_COLOR,
};
use super::super::theme::{
    hud_frame, tr, ACCENT_ORANGE, ACCENT_YELLOW, INK_DARK, TEXT_MUTED,
};
use super::OpenMillApp;

const HANDLE_RADIUS_PX: f32 = 5.5;
const HANDLE_HIT_PX: f32 = 11.0;
const ROTATE_STEM_PX: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handle2D {
    MoveFree,
    MoveX,
    MoveY,
    ScaleCorner(i8, i8), // sign_x, sign_y in {-1, +1}
    ScaleEdgeX(i8),      // -1 left, +1 right
    ScaleEdgeY(i8),      // -1 bottom, +1 top
    Rotate,
}

#[derive(Debug, Clone)]
struct Drag2D {
    handle: Handle2D,
    start_pointer_world: Point2,
    anchor_world: Point2,
    start_bounds: ([f64; 2], [f64; 2]),
    start_transforms: Vec<(usize, Affine2)>,
    start_angle_rad: f64,
    readout: String,
}

#[derive(Debug, Clone)]
pub(super) struct Manip2DState {
    pub tool: ManipTool,
    pub uniform_scale: bool,
    drag: Option<Drag2D>,
    hover: Option<Handle2D>,
}

impl Default for Manip2DState {
    fn default() -> Self {
        Self {
            tool: ManipTool::Select,
            uniform_scale: true,
            drag: None,
            hover: None,
        }
    }
}

fn affine_around(pivot: Point2, inner: Affine2) -> Affine2 {
    Affine2::translate(-pivot[0], -pivot[1])
        .then(inner)
        .then(Affine2::translate(pivot[0], pivot[1]))
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn draw_arrow(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32, width: f32) {
    painter.line_segment([from, to], Stroke::new(width, color));
    let dir = to - from;
    if dir.length() > 6.0 {
        let n = dir.normalized();
        let perp = egui::vec2(-n.y, n.x);
        let size = 10.0;
        let base = to - n * size;
        painter.add(egui::Shape::convex_polygon(
            vec![to, base + perp * 4.5, base - perp * 4.5],
            color,
            Stroke::NONE,
        ));
    }
}

impl OpenMillApp {
    pub(super) fn editable_selected_indices(&self) -> Vec<usize> {
        self.job
            .vectors
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                self.design.selected.contains(&e.id)
                    && !self
                        .job
                        .vectors
                        .layers
                        .iter()
                        .any(|l| l.id == e.layer_id && (!l.visible || l.locked))
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub(super) fn selection_world_bounds(&self, indices: &[usize]) -> Option<([f64; 2], [f64; 2])> {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let tol = self.job.vectors.tolerance_mm;
        for &i in indices {
            let e = &self.job.vectors.entities[i];
            if let Ok((a, b)) = entity_bounds(e, tol) {
                lo[0] = lo[0].min(a[0]);
                lo[1] = lo[1].min(a[1]);
                hi[0] = hi[0].max(b[0]);
                hi[1] = hi[1].max(b[1]);
            }
        }
        (lo[0].is_finite() && lo[1].is_finite()).then_some((lo, hi))
    }

    pub(super) fn apply_2d_delta(&mut self, indices: &[usize], delta: Affine2) {
        for &i in indices {
            let e = &mut self.job.vectors.entities[i];
            e.transform = e.transform.then(delta);
        }
        self.design.error = None;
    }

    pub(super) fn handle_2d_manip_hotkeys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let (m, s, r, esc) = ctx.input(|i| {
            let md = i.modifiers;
            if md.ctrl || md.alt || md.command {
                return (false, false, false, false);
            }
            (
                i.key_pressed(egui::Key::M),
                i.key_pressed(egui::Key::S),
                i.key_pressed(egui::Key::R),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if m {
            self.set_2d_manip_tool(ManipTool::Move);
        } else if s {
            self.set_2d_manip_tool(ManipTool::Scale);
        } else if r {
            self.set_2d_manip_tool(ManipTool::Rotate);
        } else if esc && (self.design.manip.tool != ManipTool::Select || self.design.manip.drag.is_some()) {
            self.design.manip.tool = ManipTool::Select;
            self.design.manip.drag = None;
            self.design.manip.hover = None;
        }
    }

    pub(super) fn set_2d_manip_tool(&mut self, tool: ManipTool) {
        self.design.manip.tool = tool;
        self.design.manip.drag = None;
        self.design.manip.hover = None;
        if tool != ManipTool::Select {
            self.design.edit_nodes = false;
            self.design.drawing = None;
            self.design.measure = None;
            self.design.strokes.trimming = false;
            self.design.box_start = None;
        }
    }

    fn center_selected_2d(&mut self) {
        let indices = self.editable_selected_indices();
        let Some((lo, hi)) = self.selection_world_bounds(&indices) else {
            return;
        };
        let cx = (lo[0] + hi[0]) * 0.5;
        let cy = (lo[1] + hi[1]) * 0.5;
        self.apply_2d_delta(&indices, Affine2::translate(-cx, -cy));
    }

    fn flip_selected_2d(&mut self, horizontal: bool) {
        let indices = self.editable_selected_indices();
        let Some((lo, hi)) = self.selection_world_bounds(&indices) else {
            return;
        };
        let pivot = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
        let flip = if horizontal {
            Affine2::scale(-1.0, 1.0)
        } else {
            Affine2::scale(1.0, -1.0)
        };
        self.apply_2d_delta(&indices, affine_around(pivot, flip));
    }

    /// Interactive 2D gizmo input + painting. Returns `true` when the gizmo captures the pointer
    /// so `design_canvas` skips box-selection and click-deselection.
    pub(super) fn interact_and_paint_2d_gizmo(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        rect: egui::Rect,
        screen: &impl Fn(Point2) -> Pos2,
        world: &impl Fn(Pos2) -> Point2,
    ) -> bool {
        let tool = self.design.manip.tool;
        if tool == ManipTool::Select
            || self.design.edit_nodes
            || self.design.drawing.is_some()
            || self.design.measure.is_some()
            || self.design.strokes.trimming
        {
            self.design.manip.drag = None;
            self.design.manip.hover = None;
            return false;
        }
        let indices = self.editable_selected_indices();
        if indices.is_empty() {
            self.design.manip.drag = None;
            self.design.manip.hover = None;
            return false;
        }
        let Some((lo, hi)) = self.selection_world_bounds(&indices) else {
            self.design.manip.drag = None;
            self.design.manip.hover = None;
            return false;
        };

        let center_w = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
        let p_tl = screen([lo[0], hi[1]]);
        let p_tr = screen([hi[0], hi[1]]);
        let p_bl = screen([lo[0], lo[1]]);
        let p_br = screen([hi[0], lo[1]]);
        let bbox_px = egui::Rect::from_two_pos(p_tl, p_br);
        let c_px = bbox_px.center();

        let move_arrow_len = 46.0_f32;
        let x_tip = c_px + egui::vec2(move_arrow_len, 0.0);
        let y_tip = c_px - egui::vec2(0.0, move_arrow_len);
        let rot_knob = egui::pos2(c_px.x, bbox_px.top() - ROTATE_STEM_PX);

        let scale_handles = [
            (Handle2D::ScaleCorner(-1, 1), p_tl),
            (Handle2D::ScaleCorner(1, 1), p_tr),
            (Handle2D::ScaleCorner(-1, -1), p_bl),
            (Handle2D::ScaleCorner(1, -1), p_br),
            (Handle2D::ScaleEdgeX(-1), egui::pos2(bbox_px.left(), c_px.y)),
            (Handle2D::ScaleEdgeX(1), egui::pos2(bbox_px.right(), c_px.y)),
            (Handle2D::ScaleEdgeY(1), egui::pos2(c_px.x, bbox_px.top())),
            (Handle2D::ScaleEdgeY(-1), egui::pos2(c_px.x, bbox_px.bottom())),
        ];

        let (pointer, primary_down, primary_pressed, primary_released, shift, alt) = ui.input(|i| {
            (
                i.pointer.interact_pos().or(i.pointer.hover_pos()),
                i.pointer.primary_down(),
                i.pointer.button_pressed(egui::PointerButton::Primary),
                i.pointer.button_released(egui::PointerButton::Primary),
                i.modifiers.shift,
                i.modifiers.alt,
            )
        });

        let mut consumed = false;

        if let Some(mut drag) = self.design.manip.drag.take() {
            consumed = true;
            if let Some(p) = pointer {
                let cur_w = world(p);
                match drag.handle {
                    Handle2D::MoveFree | Handle2D::MoveX | Handle2D::MoveY => {
                        let mut dx = cur_w[0] - drag.start_pointer_world[0];
                        let mut dy = cur_w[1] - drag.start_pointer_world[1];
                        match drag.handle {
                            Handle2D::MoveX => dy = 0.0,
                            Handle2D::MoveY => dx = 0.0,
                            Handle2D::MoveFree if shift => {
                                if dx.abs() >= dy.abs() {
                                    dy = 0.0;
                                } else {
                                    dx = 0.0;
                                }
                            }
                            _ => {}
                        }
                        let delta = Affine2::translate(dx, dy);
                        for &(idx, start_xf) in &drag.start_transforms {
                            if let Some(e) = self.job.vectors.entities.get_mut(idx) {
                                e.transform = start_xf.then(delta);
                            }
                        }
                        drag.readout = format!("ΔX {dx:+.2}   ΔY {dy:+.2} mm");
                    }
                    Handle2D::ScaleCorner(sx_dir, sy_dir) => {
                        let anchor = if alt {
                            [
                                (drag.start_bounds.0[0] + drag.start_bounds.1[0]) * 0.5,
                                (drag.start_bounds.0[1] + drag.start_bounds.1[1]) * 0.5,
                            ]
                        } else {
                            drag.anchor_world
                        };
                        let orig_dx = drag.start_pointer_world[0] - anchor[0];
                        let orig_dy = drag.start_pointer_world[1] - anchor[1];
                        let cur_dx = cur_w[0] - anchor[0];
                        let cur_dy = cur_w[1] - anchor[1];
                        let mut fx = if orig_dx.abs() > 1e-4 {
                            (cur_dx / orig_dx).max(0.01)
                        } else {
                            1.0
                        };
                        let mut fy = if orig_dy.abs() > 1e-4 {
                            (cur_dy / orig_dy).max(0.01)
                        } else {
                            1.0
                        };
                        let uniform = self.design.manip.uniform_scale ^ shift;
                        if uniform {
                            let f = if (fx - 1.0).abs() >= (fy - 1.0).abs() {
                                fx
                            } else {
                                fy
                            };
                            fx = f;
                            fy = f;
                        }
                        let _ = (sx_dir, sy_dir);
                        let delta = affine_around(anchor, Affine2::scale(fx, fy));
                        for &(idx, start_xf) in &drag.start_transforms {
                            if let Some(e) = self.job.vectors.entities.get_mut(idx) {
                                e.transform = start_xf.then(delta);
                            }
                        }
                        let w_mm = (drag.start_bounds.1[0] - drag.start_bounds.0[0]) * fx;
                        let h_mm = (drag.start_bounds.1[1] - drag.start_bounds.0[1]) * fy;
                        drag.readout = format!("{w_mm:.1} × {h_mm:.1} mm ({:.0}% × {:.0}%)", fx * 100.0, fy * 100.0);
                    }
                    Handle2D::ScaleEdgeX(_) => {
                        let anchor = if alt {
                            [
                                (drag.start_bounds.0[0] + drag.start_bounds.1[0]) * 0.5,
                                (drag.start_bounds.0[1] + drag.start_bounds.1[1]) * 0.5,
                            ]
                        } else {
                            drag.anchor_world
                        };
                        let orig_dx = drag.start_pointer_world[0] - anchor[0];
                        let cur_dx = cur_w[0] - anchor[0];
                        let fx = if orig_dx.abs() > 1e-4 {
                            (cur_dx / orig_dx).max(0.01)
                        } else {
                            1.0
                        };
                        let fy = if shift { fx } else { 1.0 };
                        let delta = affine_around(anchor, Affine2::scale(fx, fy));
                        for &(idx, start_xf) in &drag.start_transforms {
                            if let Some(e) = self.job.vectors.entities.get_mut(idx) {
                                e.transform = start_xf.then(delta);
                            }
                        }
                        let w_mm = (drag.start_bounds.1[0] - drag.start_bounds.0[0]) * fx;
                        drag.readout = format!("W {w_mm:.1} mm ({:.0}%)", fx * 100.0);
                    }
                    Handle2D::ScaleEdgeY(_) => {
                        let anchor = if alt {
                            [
                                (drag.start_bounds.0[0] + drag.start_bounds.1[0]) * 0.5,
                                (drag.start_bounds.0[1] + drag.start_bounds.1[1]) * 0.5,
                            ]
                        } else {
                            drag.anchor_world
                        };
                        let orig_dy = drag.start_pointer_world[1] - anchor[1];
                        let cur_dy = cur_w[1] - anchor[1];
                        let fy = if orig_dy.abs() > 1e-4 {
                            (cur_dy / orig_dy).max(0.01)
                        } else {
                            1.0
                        };
                        let fx = if shift { fy } else { 1.0 };
                        let delta = affine_around(anchor, Affine2::scale(fx, fy));
                        for &(idx, start_xf) in &drag.start_transforms {
                            if let Some(e) = self.job.vectors.entities.get_mut(idx) {
                                e.transform = start_xf.then(delta);
                            }
                        }
                        let h_mm = (drag.start_bounds.1[1] - drag.start_bounds.0[1]) * fy;
                        drag.readout = format!("H {h_mm:.1} mm ({:.0}%)", fy * 100.0);
                    }
                    Handle2D::Rotate => {
                        let a_cur = (cur_w[1] - drag.anchor_world[1])
                            .atan2(cur_w[0] - drag.anchor_world[0]);
                        let mut deg = (a_cur - drag.start_angle_rad).to_degrees();
                        if deg > 180.0 {
                            deg -= 360.0;
                        } else if deg < -180.0 {
                            deg += 360.0;
                        }
                        if shift {
                            deg = (deg / 15.0).round() * 15.0;
                        }
                        let delta = affine_around(drag.anchor_world, Affine2::rotate(deg));
                        for &(idx, start_xf) in &drag.start_transforms {
                            if let Some(e) = self.job.vectors.entities.get_mut(idx) {
                                e.transform = start_xf.then(delta);
                            }
                        }
                        drag.readout = format!("↻ {deg:+.1}°");
                    }
                }
            }
            if primary_down && !primary_released {
                self.design.manip.drag = Some(drag);
            }
        } else {
            let hit = pointer.filter(|p| rect.contains(*p)).and_then(|p| match tool {
                ManipTool::Select => None,
                ManipTool::Move => {
                    if p.distance(c_px) <= HANDLE_HIT_PX {
                        Some(Handle2D::MoveFree)
                    } else if dist_to_segment(p, c_px, x_tip) <= HANDLE_HIT_PX {
                        Some(Handle2D::MoveX)
                    } else if dist_to_segment(p, c_px, y_tip) <= HANDLE_HIT_PX {
                        Some(Handle2D::MoveY)
                    } else {
                        None
                    }
                }
                ManipTool::Scale => scale_handles
                    .iter()
                    .find(|(_, hp)| p.distance(*hp) <= HANDLE_HIT_PX)
                    .map(|(h, _)| *h),
                ManipTool::Rotate => (p.distance(rot_knob) <= HANDLE_HIT_PX + 2.0)
                    .then_some(Handle2D::Rotate),
            });
            self.design.manip.hover = hit;
            if primary_pressed {
                if let (Some(p), Some(handle)) = (pointer, hit) {
                    let pw = world(p);
                    let anchor_world = match handle {
                        Handle2D::ScaleCorner(sx, sy) => [
                            if sx > 0 { lo[0] } else { hi[0] },
                            if sy > 0 { lo[1] } else { hi[1] },
                        ],
                        Handle2D::ScaleEdgeX(sx) => [
                            if sx > 0 { lo[0] } else { hi[0] },
                            center_w[1],
                        ],
                        Handle2D::ScaleEdgeY(sy) => [
                            center_w[0],
                            if sy > 0 { lo[1] } else { hi[1] },
                        ],
                        Handle2D::Rotate | Handle2D::MoveFree | Handle2D::MoveX | Handle2D::MoveY => {
                            center_w
                        }
                    };
                    let start_transforms = indices
                        .iter()
                        .map(|&i| (i, self.job.vectors.entities[i].transform))
                        .collect();
                    let start_angle_rad = (pw[1] - anchor_world[1]).atan2(pw[0] - anchor_world[0]);
                    self.design.manip.drag = Some(Drag2D {
                        handle,
                        start_pointer_world: pw,
                        anchor_world,
                        start_bounds: (lo, hi),
                        start_transforms,
                        start_angle_rad,
                        readout: String::new(),
                    });
                    consumed = true;
                }
            }
        }

        // Paint selection box + active tool gizmo handles
        painter.rect_stroke(
            bbox_px,
            Rounding::ZERO,
            Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(249, 115, 22, 190)),
        );
        let active_h = self
            .design
            .manip
            .drag
            .as_ref()
            .map(|d| d.handle)
            .or(self.design.manip.hover);

        match tool {
            ManipTool::Select => {}
            ManipTool::Move => {
                let x_hot = active_h == Some(Handle2D::MoveX);
                let y_hot = active_h == Some(Handle2D::MoveY);
                let c_hot = active_h == Some(Handle2D::MoveFree);
                draw_arrow(
                    painter,
                    c_px,
                    x_tip,
                    if x_hot { ACCENT_YELLOW } else { AXIS_X_COLOR },
                    if x_hot { 3.6 } else { 2.5 },
                );
                draw_arrow(
                    painter,
                    c_px,
                    y_tip,
                    if y_hot { ACCENT_YELLOW } else { AXIS_Y_COLOR },
                    if y_hot { 3.6 } else { 2.5 },
                );
                let box_c = egui::Rect::from_center_size(c_px, Vec2::splat(if c_hot { 15.0 } else { 12.0 }));
                painter.rect_filled(box_c, Rounding::same(2.0), if c_hot { ACCENT_YELLOW } else { ACCENT_ORANGE });
                painter.rect_stroke(box_c, Rounding::same(2.0), Stroke::new(1.2_f32, INK_DARK));
                painter.text(x_tip + egui::vec2(10.0, 0.0), egui::Align2::CENTER_CENTER, "X", FontId::proportional(11.0), AXIS_X_COLOR);
                painter.text(y_tip + egui::vec2(0.0, -10.0), egui::Align2::CENTER_CENTER, "Y", FontId::proportional(11.0), AXIS_Y_COLOR);
            }
            ManipTool::Scale => {
                for (h, hp) in scale_handles {
                    let hot = active_h == Some(h);
                    let size = if hot { 12.0 } else { HANDLE_RADIUS_PX * 2.0 };
                    let hr = egui::Rect::from_center_size(hp, Vec2::splat(size));
                    painter.rect_filled(
                        hr,
                        Rounding::same(2.0),
                        if hot { ACCENT_YELLOW } else { ACCENT_ORANGE },
                    );
                    painter.rect_stroke(hr, Rounding::same(2.0), Stroke::new(1.2_f32, INK_DARK));
                }
            }
            ManipTool::Rotate => {
                let hot = active_h == Some(Handle2D::Rotate);
                // Center pivot crosshair
                let arm = 7.0;
                painter.line_segment([c_px - egui::vec2(arm, 0.0), c_px + egui::vec2(arm, 0.0)], Stroke::new(1.4_f32, ACCENT_YELLOW));
                painter.line_segment([c_px - egui::vec2(0.0, arm), c_px + egui::vec2(0.0, arm)], Stroke::new(1.4_f32, ACCENT_YELLOW));
                // Stem + knob
                let top_mid = egui::pos2(c_px.x, bbox_px.top());
                painter.line_segment([top_mid, rot_knob], Stroke::new(1.8_f32, ACCENT_ORANGE));
                painter.circle_filled(
                    rot_knob,
                    if hot { 8.0 } else { 6.5 },
                    if hot { ACCENT_YELLOW } else { ACCENT_ORANGE },
                );
                painter.circle_stroke(rot_knob, if hot { 8.0 } else { 6.5 }, Stroke::new(1.2_f32, INK_DARK));
            }
        }

        if let Some(drag) = &self.design.manip.drag {
            if !drag.readout.is_empty() {
                if let Some(p) = pointer {
                    paint_drag_badge(painter, p, &drag.readout);
                }
            }
        }

        consumed
    }

    pub(super) fn show_2d_manip_hud(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        if self.design.measure.is_some() {
            return;
        }
        let lang = self.lang;
        let has_editable = !self.editable_selected_indices().is_empty();

        // Matching PrusaSlicer-style vertical icon toolbar on the left edge of the 2D canvas
        egui::Area::new(egui::Id::new("manip_2d_toolbar"))
            .pivot(egui::Align2::LEFT_TOP)
            .fixed_pos(rect.left_top() + egui::vec2(12.0, 12.0))
            .constrain_to(rect)
            .show(ctx, |ui| {
                hud_frame().show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Select,
                            self.design.manip.tool == ManipTool::Select,
                            super::super::tooltips::tip_for("design_select", lang),
                        )
                        .clicked()
                        {
                            self.set_2d_manip_tool(ManipTool::Select);
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Move,
                            self.design.manip.tool == ManipTool::Move,
                            tr(lang, "Przesuń zaznaczenie 2D (M)", "Move 2D selection (M)"),
                        )
                        .on_hover_text(super::super::tooltips::tip_for("design_gizmo", lang))
                        .clicked()
                        {
                            self.set_2d_manip_tool(ManipTool::Move);
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Scale,
                            self.design.manip.tool == ManipTool::Scale,
                            tr(lang, "Skaluj zaznaczenie 2D (S)", "Scale 2D selection (S)"),
                        )
                        .on_hover_text(super::super::tooltips::tip_for("design_gizmo", lang))
                        .clicked()
                        {
                            self.set_2d_manip_tool(ManipTool::Scale);
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Rotate,
                            self.design.manip.tool == ManipTool::Rotate,
                            tr(lang, "Obróć zaznaczenie 2D (R)", "Rotate 2D selection (R)"),
                        )
                        .on_hover_text(super::super::tooltips::tip_for("design_gizmo", lang))
                        .clicked()
                        {
                            self.set_2d_manip_tool(ManipTool::Rotate);
                        }
                        ui.separator();
                        if ui
                            .add_enabled_ui(has_editable, |ui| {
                                hud_tool_button_icon(
                                    ui,
                                    HudIcon::Center,
                                    false,
                                    tr(lang, "Wyśrodkuj na (0, 0)", "Center at (0, 0)"),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            self.center_selected_2d();
                        }
                        if ui
                            .add_enabled_ui(has_editable, |ui| {
                                hud_tool_button_icon(
                                    ui,
                                    HudIcon::FlipH,
                                    false,
                                    tr(lang, "Odbij poziomo (X)", "Flip horizontally (X)"),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            self.flip_selected_2d(true);
                        }
                        if ui
                            .add_enabled_ui(has_editable, |ui| {
                                hud_tool_button_icon(
                                    ui,
                                    HudIcon::FlipV,
                                    false,
                                    tr(lang, "Odbij pionowo (Y)", "Flip vertically (Y)"),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            self.flip_selected_2d(false);
                        }
                    });
                });
            });

        if self.design.manip.tool == ManipTool::Select {
            return;
        }
        let indices = self.editable_selected_indices();
        let bounds = self.selection_world_bounds(&indices);

        egui::Area::new(egui::Id::new("manip_2d_popover"))
            .pivot(egui::Align2::LEFT_TOP)
            .fixed_pos(rect.left_top() + egui::vec2(66.0, 12.0))
            .constrain_to(rect)
            .show(ctx, |ui| {
                hud_frame().show(ui, |ui| {
                    ui.set_min_width(236.0);
                    let Some((lo, hi)) = bounds else {
                        ui.strong(match self.design.manip.tool {
                            ManipTool::Move => tr(lang, "Przesuń 2D", "Move 2D"),
                            ManipTool::Scale => tr(lang, "Skaluj 2D", "Scale 2D"),
                            ManipTool::Rotate => tr(lang, "Obróć 2D", "Rotate 2D"),
                            ManipTool::Select => "",
                        });
                        ui.small(
                            egui::RichText::new(tr(
                                lang,
                                "Zaznacz odblokowany obiekt 2D.",
                                "Select an unlocked 2D object.",
                            ))
                            .color(TEXT_MUTED),
                        );
                        return;
                    };
                    let cx = (lo[0] + hi[0]) * 0.5;
                    let cy = (lo[1] + hi[1]) * 0.5;
                    let w = (hi[0] - lo[0]).max(1e-4);
                    let h = (hi[1] - lo[1]).max(1e-4);

                    match self.design.manip.tool {
                        ManipTool::Select => {}
                        ManipTool::Move => {
                            ui.strong(tr(lang, "Przesuń 2D", "Move 2D"));
                            ui.small(
                                egui::RichText::new(tr(
                                    lang,
                                    "Środek zaznaczenia · Shift = jedna oś",
                                    "Selection center · Shift = axis lock",
                                ))
                                .color(TEXT_MUTED),
                            );
                            let mut nx = cx;
                            let mut ny = cy;
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                ui.colored_label(AXIS_X_COLOR, egui::RichText::new("X").strong());
                                changed |= ui
                                    .add(egui::DragValue::new(&mut nx).speed(0.5).suffix(" mm"))
                                    .changed();
                                ui.colored_label(AXIS_Y_COLOR, egui::RichText::new("Y").strong());
                                changed |= ui
                                    .add(egui::DragValue::new(&mut ny).speed(0.5).suffix(" mm"))
                                    .changed();
                            });
                            if changed {
                                self.apply_2d_delta(&indices, Affine2::translate(nx - cx, ny - cy));
                            }
                            ui.horizontal(|ui| {
                                if ui.small_button(tr(lang, "Środek (0,0)", "Center (0,0)")).clicked() {
                                    self.apply_2d_delta(&indices, Affine2::translate(-cx, -cy));
                                }
                            });
                        }
                        ManipTool::Scale => {
                            ui.horizontal(|ui| {
                                ui.strong(tr(lang, "Skaluj 2D", "Scale 2D"));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let lock_label = if self.design.manip.uniform_scale {
                                        tr(lang, "🔒 Proporcja", "🔒 Lock")
                                    } else {
                                        tr(lang, "🔓 Swobodna", "🔓 Free")
                                    };
                                    if ui
                                        .selectable_label(self.design.manip.uniform_scale, lock_label)
                                        .clicked()
                                    {
                                        self.design.manip.uniform_scale = !self.design.manip.uniform_scale;
                                    }
                                });
                            });
                            let mut nw = w;
                            let mut nh = h;
                            let mut dw = false;
                            let mut dh = false;
                            ui.horizontal(|ui| {
                                ui.colored_label(AXIS_X_COLOR, egui::RichText::new("W").strong());
                                dw = ui
                                    .add(
                                        egui::DragValue::new(&mut nw)
                                            .range(0.01..=1e6)
                                            .speed(0.5)
                                            .suffix(" mm"),
                                    )
                                    .changed();
                                ui.colored_label(AXIS_Y_COLOR, egui::RichText::new("H").strong());
                                dh = ui
                                    .add(
                                        egui::DragValue::new(&mut nh)
                                            .range(0.01..=1e6)
                                            .speed(0.5)
                                            .suffix(" mm"),
                                    )
                                    .changed();
                            });
                            if dw || dh {
                                let mut fx = (nw / w).max(0.01);
                                let mut fy = (nh / h).max(0.01);
                                if self.design.manip.uniform_scale {
                                    let f = if dw { fx } else { fy };
                                    fx = f;
                                    fy = f;
                                }
                                self.apply_2d_delta(
                                    &indices,
                                    affine_around([cx, cy], Affine2::scale(fx, fy)),
                                );
                            }
                            ui.horizontal(|ui| {
                                for f in [0.5, 0.75, 1.5, 2.0] {
                                    if ui.small_button(format!("{}%", (f * 100.0) as i32)).clicked() {
                                        self.apply_2d_delta(
                                            &indices,
                                            affine_around([cx, cy], Affine2::scale(f, f)),
                                        );
                                    }
                                }
                            });
                        }
                        ManipTool::Rotate => {
                            ui.strong(tr(lang, "Obróć 2D", "Rotate 2D"));
                            ui.small(
                                egui::RichText::new(tr(
                                    lang,
                                    "Przeciągnij uchwyt · Shift = 15°",
                                    "Drag knob · Shift = 15°",
                                ))
                                .color(TEXT_MUTED),
                            );
                            ui.horizontal_wrapped(|ui| {
                                for deg in [-90.0, -45.0, -15.0, 15.0, 45.0, 90.0] {
                                    let label = if deg > 0.0 {
                                        format!("+{deg:.0}°")
                                    } else {
                                        format!("{deg:.0}°")
                                    };
                                    if ui.small_button(label).clicked() {
                                        self.apply_2d_delta(
                                            &indices,
                                            affine_around([cx, cy], Affine2::rotate(deg)),
                                        );
                                    }
                                }
                            });
                        }
                    }
                });
            });
    }
}
