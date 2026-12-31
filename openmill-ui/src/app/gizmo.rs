//! PrusaSlicer-style floating manipulation toolbar, contextual numeric popover,
//! and interactive 3D viewport gizmo (Move, Scale, Rotate + Drop to Bed / Center / Reset).

use eframe::egui::{self, Color32, FontId, Pos2, Rounding, Stroke, Vec2};

use super::theme::{
    hud_frame, tr, ACCENT_ORANGE, ACCENT_ORANGE_HOVER, ACCENT_YELLOW, BG_ELEVATED, BORDER_SUBTLE,
    INK_DARK, TEXT_MUTED, TEXT_PRIMARY,
};
use super::{AppTab, OpenMillApp, ViewMode};

pub(super) const AXIS_X_COLOR: Color32 = Color32::from_rgb(232, 85, 69); // #E85545
pub(super) const AXIS_Y_COLOR: Color32 = Color32::from_rgb(245, 185, 38); // #F5B926
pub(super) const AXIS_Z_COLOR: Color32 = Color32::from_rgb(74, 158, 255); // #4A9EFF

const HANDLE_HIT_PX: f32 = 11.0;
const RING_SEGMENTS: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ManipTool {
    #[default]
    Select,
    Move,
    Scale,
    Rotate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GizmoAxis {
    X,
    Y,
    Z,
    Uniform,
}

impl GizmoAxis {
    fn color(self) -> Color32 {
        match self {
            Self::X => AXIS_X_COLOR,
            Self::Y => AXIS_Y_COLOR,
            Self::Z => AXIS_Z_COLOR,
            Self::Uniform => ACCENT_YELLOW,
        }
    }

    fn unit(self) -> [f32; 3] {
        match self {
            Self::X => [1.0, 0.0, 0.0],
            Self::Y => [0.0, 1.0, 0.0],
            Self::Z => [0.0, 0.0, 1.0],
            Self::Uniform => [0.0, 0.0, 0.0],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Uniform => "XYZ",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Gizmo3DDrag {
    tool: ManipTool,
    axis: GizmoAxis,
    start_pointer: Pos2,
    start_center_px: Pos2,
    start_pos: [f64; 3],
    start_rot_deg: [f64; 3],
    start_scale: [f64; 3],
    axis_dir_px: Vec2,
    axis_len_px: f32,
    handle_len_mm: f64,
    rot_sign: f64,
    last_readout: [f64; 3],
    active_angle_delta: f64,
}

#[derive(Debug, Clone)]
pub(super) struct Gizmo3DState {
    pub tool: ManipTool,
    pub uniform_scale: bool,
    hover_axis: Option<GizmoAxis>,
    drag: Option<Gizmo3DDrag>,
}

impl Default for Gizmo3DState {
    fn default() -> Self {
        Self {
            tool: ManipTool::Select,
            uniform_scale: true,
            hover_axis: None,
            drag: None,
        }
    }
}

/// Crisp vector icons drawn directly via egui painter (zero font-glyph / tofu risk).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HudIcon {
    Select,
    Move,
    Scale,
    Rotate,
    DropToBed,
    Center,
    Reset,
    FlipH,
    FlipV,
}

fn paint_hud_icon(painter: &egui::Painter, rect: egui::Rect, icon: HudIcon, color: Color32) {
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.30).max(6.0);
    let stroke = Stroke::new(1.6_f32, color);
    match icon {
        HudIcon::Select => {
            let pts = vec![
                c + egui::vec2(-r * 0.55, -r * 0.85),
                c + egui::vec2(-r * 0.55, r * 0.72),
                c + egui::vec2(-r * 0.12, r * 0.32),
                c + egui::vec2(r * 0.25, r * 0.85),
                c + egui::vec2(r * 0.48, r * 0.72),
                c + egui::vec2(r * 0.12, r * 0.20),
                c + egui::vec2(r * 0.65, r * 0.12),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        HudIcon::Move => {
            let arm = r * 0.90;
            let tip = r * 0.32;
            painter.line_segment([c - egui::vec2(arm, 0.0), c + egui::vec2(arm, 0.0)], stroke);
            painter.line_segment([c - egui::vec2(0.0, arm), c + egui::vec2(0.0, arm)], stroke);
            draw_arrowhead(painter, c + egui::vec2(arm, 0.0), egui::vec2(1.0, 0.0), color, tip);
            draw_arrowhead(painter, c - egui::vec2(arm, 0.0), egui::vec2(-1.0, 0.0), color, tip);
            draw_arrowhead(painter, c + egui::vec2(0.0, arm), egui::vec2(0.0, 1.0), color, tip);
            draw_arrowhead(painter, c - egui::vec2(0.0, arm), egui::vec2(0.0, -1.0), color, tip);
        }
        HudIcon::Scale => {
            let a = c + egui::vec2(-r * 0.78, r * 0.78);
            let b = c + egui::vec2(r * 0.78, -r * 0.78);
            painter.line_segment([a, b], stroke);
            draw_arrowhead(painter, b, egui::vec2(1.0, -1.0), color, r * 0.46);
            draw_arrowhead(painter, a, egui::vec2(-1.0, 1.0), color, r * 0.46);
            let box_r = egui::Rect::from_center_size(
                c + egui::vec2(-r * 0.32, r * 0.32),
                egui::vec2(r * 0.55, r * 0.55),
            );
            painter.rect_stroke(box_r, Rounding::same(1.5), Stroke::new(1.1_f32, color));
        }
        HudIcon::Rotate => {
            let rr = r * 0.76;
            let start = -std::f32::consts::FRAC_PI_4;
            let sweep = std::f32::consts::PI * 1.5;
            let segs = 18;
            let pts: Vec<Pos2> = (0..=segs)
                .map(|i| {
                    let t = start + sweep * (i as f32 / segs as f32);
                    c + egui::vec2(t.cos() * rr, t.sin() * rr)
                })
                .collect();
            painter.add(egui::Shape::line(pts.clone(), stroke));
            let last = pts[segs];
            let prev = pts[segs - 1];
            draw_arrowhead(painter, last, last - prev, color, r * 0.52);
        }
        HudIcon::DropToBed => {
            let bed_y = c.y + r * 0.72;
            painter.line_segment(
                [egui::pos2(c.x - r * 0.85, bed_y), egui::pos2(c.x + r * 0.85, bed_y)],
                Stroke::new(2.0_f32, color),
            );
            let top = egui::pos2(c.x, c.y - r * 0.85);
            let tip = egui::pos2(c.x, bed_y - r * 0.24);
            painter.line_segment([top, tip], stroke);
            draw_arrowhead(painter, tip, egui::vec2(0.0, 1.0), color, r * 0.56);
        }
        HudIcon::Center => {
            let rr = r * 0.58;
            painter.circle_stroke(c, rr, stroke);
            painter.circle_filled(c, 1.8, color);
            for dir in [
                egui::vec2(1.0, 0.0),
                egui::vec2(-1.0, 0.0),
                egui::vec2(0.0, 1.0),
                egui::vec2(0.0, -1.0),
            ] {
                painter.line_segment([c + dir * (rr * 0.70), c + dir * (r * 0.96)], stroke);
            }
        }
        HudIcon::Reset => {
            let rr = r * 0.76;
            let start = std::f32::consts::PI * 1.25;
            let sweep = -std::f32::consts::PI * 1.5;
            let segs = 18;
            let pts: Vec<Pos2> = (0..=segs)
                .map(|i| {
                    let t = start + sweep * (i as f32 / segs as f32);
                    c + egui::vec2(t.cos() * rr, t.sin() * rr)
                })
                .collect();
            painter.add(egui::Shape::line(pts.clone(), stroke));
            let last = pts[segs];
            let prev = pts[segs - 1];
            draw_arrowhead(painter, last, last - prev, color, r * 0.52);
        }
        HudIcon::FlipH => {
            let y0 = c.y - r * 0.82;
            let y1 = c.y + r * 0.82;
            for k in 0..4 {
                let ya = y0 + (y1 - y0) * (k as f32 / 4.0);
                let yb = ya + (y1 - y0) * 0.14;
                painter.line_segment([egui::pos2(c.x, ya), egui::pos2(c.x, yb)], Stroke::new(1.3_f32, color));
            }
            let left = vec![
                egui::pos2(c.x - r * 0.24, c.y - r * 0.62),
                egui::pos2(c.x - r * 0.86, c.y + r * 0.62),
                egui::pos2(c.x - r * 0.24, c.y + r * 0.62),
            ];
            let right = vec![
                egui::pos2(c.x + r * 0.24, c.y - r * 0.62),
                egui::pos2(c.x + r * 0.86, c.y + r * 0.62),
                egui::pos2(c.x + r * 0.24, c.y + r * 0.62),
            ];
            painter.add(egui::Shape::convex_polygon(left, color, Stroke::NONE));
            painter.add(egui::Shape::closed_line(right, Stroke::new(1.3_f32, color)));
        }
        HudIcon::FlipV => {
            let x0 = c.x - r * 0.82;
            let x1 = c.x + r * 0.82;
            for k in 0..4 {
                let xa = x0 + (x1 - x0) * (k as f32 / 4.0);
                let xb = xa + (x1 - x0) * 0.14;
                painter.line_segment([egui::pos2(xa, c.y), egui::pos2(xb, c.y)], Stroke::new(1.3_f32, color));
            }
            let top = vec![
                egui::pos2(c.x - r * 0.62, c.y - r * 0.24),
                egui::pos2(c.x + r * 0.62, c.y - r * 0.24),
                egui::pos2(c.x + r * 0.62, c.y - r * 0.84),
            ];
            let bot = vec![
                egui::pos2(c.x - r * 0.62, c.y + r * 0.24),
                egui::pos2(c.x + r * 0.62, c.y + r * 0.24),
                egui::pos2(c.x + r * 0.62, c.y + r * 0.84),
            ];
            painter.add(egui::Shape::convex_polygon(top, color, Stroke::NONE));
            painter.add(egui::Shape::closed_line(bot, Stroke::new(1.3_f32, color)));
        }
    }
}

/// Draw a compact PrusaSlicer-style square vector-icon button inside a floating HUD bar.
pub(super) fn hud_tool_button_icon(
    ui: &mut egui::Ui,
    icon: HudIcon,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let size = Vec2::splat(34.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if active {
            if response.hovered() {
                ACCENT_ORANGE_HOVER
            } else {
                ACCENT_ORANGE
            }
        } else if response.hovered() {
            BG_ELEVATED
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if active {
            Stroke::new(1.0_f32, ACCENT_YELLOW)
        } else if response.hovered() {
            Stroke::new(1.0_f32, BORDER_SUBTLE)
        } else {
            Stroke::NONE
        };
        let icon_col = if active {
            INK_DARK
        } else if ui.is_enabled() {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::same(6.0), fill);
        if stroke != Stroke::NONE {
            painter.rect_stroke(rect, Rounding::same(6.0), stroke);
        }
        paint_hud_icon(painter, rect, icon, icon_col);
    }
    response.on_hover_text(tooltip)
}

/// Draw a small floating numeric badge next to the active gizmo drag handle.
pub(super) fn paint_drag_badge(painter: &egui::Painter, pos: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::monospace(11.5), ACCENT_YELLOW);
    let badge = egui::Rect::from_min_size(
        pos + egui::vec2(14.0, -24.0),
        galley.size() + egui::vec2(10.0, 6.0),
    );
    painter.rect_filled(
        badge,
        Rounding::same(4.0),
        Color32::from_rgba_unmultiplied(18, 20, 24, 235),
    );
    painter.rect_stroke(badge, Rounding::same(4.0), Stroke::new(1.0_f32, ACCENT_ORANGE));
    painter.galley(badge.min + egui::vec2(5.0, 3.0), galley, ACCENT_YELLOW);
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

fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn ring_basis(axis: GizmoAxis) -> ([f32; 3], [f32; 3]) {
    match axis {
        GizmoAxis::X => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        GizmoAxis::Y => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        GizmoAxis::Z | GizmoAxis::Uniform => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    }
}

fn draw_arrowhead(painter: &egui::Painter, tip: Pos2, dir: Vec2, color: Color32, size: f32) {
    let n = dir.normalized();
    let perp = egui::vec2(-n.y, n.x);
    let base = tip - n * size;
    let left = base + perp * (size * 0.45);
    let right = base - perp * (size * 0.45);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        Stroke::NONE,
    ));
}

impl OpenMillApp {
    fn gizmo_3d_allowed(&self) -> bool {
        self.view_mode == ViewMode::Plan
            && self.model.is_some()
            && !self.sculpt_mode
            && !self.placing_fixture
            && !self.projection_picker.active()
            && self.active_tab != AppTab::Design
    }

    fn gizmo_3d_frame_geometry(&self) -> Option<([f32; 3], f32)> {
        let model = self.model.as_ref()?;
        let c = model.aabb.center();
        let ext = model.aabb.maxs - model.aabb.mins;
        let diag = (ext.x * ext.x + ext.y * ext.y + ext.z * ext.z).sqrt();
        let len = (diag * 0.48).max(self.camera.distance * 0.2).max(8.0);
        Some(([c.x, c.y, c.z], len))
    }

    pub(super) fn handle_3d_gizmo_hotkeys(&mut self, ctx: &egui::Context) {
        if !self.gizmo_3d_allowed() || ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            let m = i.modifiers;
            if m.ctrl || m.alt || m.command {
                return;
            }
            if i.key_pressed(egui::Key::M) {
                self.manip3d.tool = ManipTool::Move;
                self.manip3d.drag = None;
            } else if i.key_pressed(egui::Key::S) {
                self.manip3d.tool = ManipTool::Scale;
                self.manip3d.drag = None;
            } else if i.key_pressed(egui::Key::R) {
                self.manip3d.tool = ManipTool::Rotate;
                self.manip3d.drag = None;
            } else if i.key_pressed(egui::Key::Escape) {
                self.manip3d.tool = ManipTool::Select;
                self.manip3d.drag = None;
            }
        });
    }

    fn hit_test_3d_gizmo(
        &self,
        pointer: Pos2,
        rect: egui::Rect,
    ) -> Option<(GizmoAxis, Pos2, Vec2, f32, f32, f64)> {
        let (center, len) = self.gizmo_3d_frame_geometry()?;
        let c_px = self.camera.project_to_screen(center, rect)?;
        let eye = self.camera.eye();
        let to_eye = [eye[0] - center[0], eye[1] - center[1], eye[2] - center[2]];

        match self.manip3d.tool {
            ManipTool::Select => None,
            ManipTool::Move | ManipTool::Scale => {
                if self.manip3d.tool == ManipTool::Scale && pointer.distance(c_px) <= 12.0 {
                    return Some((
                        GizmoAxis::Uniform,
                        c_px,
                        egui::vec2(1.0, -1.0).normalized(),
                        (len * 0.55).max(32.0),
                        len,
                        1.0,
                    ));
                }
                let mut best: Option<(f32, GizmoAxis, Pos2, Vec2, f32, f32, f64)> = None;
                for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let tip3 = add3(center, scale3(axis.unit(), len));
                    let Some(tip_px) = self.camera.project_to_screen(tip3, rect) else {
                        continue;
                    };
                    let seg = tip_px - c_px;
                    let seg_len = seg.length();
                    if seg_len < 4.0 {
                        continue;
                    }
                    let d = if self.manip3d.tool == ManipTool::Scale {
                        pointer.distance(tip_px).min(dist_to_segment(pointer, c_px, tip_px))
                    } else {
                        dist_to_segment(pointer, c_px, tip_px)
                    };
                    if d <= HANDLE_HIT_PX && best.is_none_or(|b| d < b.0) {
                        best = Some((d, axis, c_px, seg / seg_len, seg_len, len, 1.0));
                    }
                }
                best.map(|(_, a, c, dir, sl, wl, rs)| (a, c, dir, sl, wl, rs))
            }
            ManipTool::Rotate => {
                let radius = len * 0.85;
                let mut best: Option<(f32, GizmoAxis, Pos2, Vec2, f32, f32, f64)> = None;
                for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let (u, v) = ring_basis(axis);
                    let mut prev: Option<Pos2> = None;
                    let mut min_d = f32::INFINITY;
                    for s in 0..=RING_SEGMENTS {
                        let a = (s as f32 / RING_SEGMENTS as f32) * std::f32::consts::TAU;
                        let p3 = add3(
                            center,
                            add3(scale3(u, a.cos() * radius), scale3(v, a.sin() * radius)),
                        );
                        let cur = self.camera.project_to_screen(p3, rect);
                        if let (Some(p0), Some(p1)) = (prev, cur) {
                            min_d = min_d.min(dist_to_segment(pointer, p0, p1));
                        }
                        prev = cur;
                    }
                    if min_d <= HANDLE_HIT_PX && best.is_none_or(|b| min_d < b.0) {
                        // Match screen clockwise/counter-clockwise rotation sign to camera side.
                        let facing = dot3(axis.unit(), to_eye);
                        let sign = if facing >= 0.0 { -1.0 } else { 1.0 };
                        best = Some((
                            min_d,
                            axis,
                            c_px,
                            egui::vec2(1.0, 0.0),
                            radius,
                            len,
                            sign,
                        ));
                    }
                }
                best.map(|(_, a, c, dir, sl, wl, rs)| (a, c, dir, sl, wl, rs))
            }
        }
    }

    /// Run pointer hit-testing and live dragging BEFORE `OrbitCamera::handle_input_with_orbit`.
    /// Returns `true` when the gizmo owns the pointer so camera orbit & face-picking stay paused.
    pub(super) fn update_3d_gizmo_input(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
    ) -> bool {
        if !self.gizmo_3d_allowed() || self.manip3d.tool == ManipTool::Select {
            self.manip3d.drag = None;
            self.manip3d.hover_axis = None;
            return false;
        }

        let (pointer_pos, primary_down, primary_pressed, shift) = ui.input(|i| {
            (
                i.pointer.interact_pos().or(i.pointer.hover_pos()),
                i.pointer.primary_down(),
                i.pointer.button_pressed(egui::PointerButton::Primary),
                i.modifiers.shift,
            )
        });

        if let Some(mut drag) = self.manip3d.drag {
            if !primary_down {
                self.manip3d.drag = None;
                return true;
            }
            if let Some(cur) = pointer_pos {
                match drag.tool {
                    ManipTool::Move => {
                        let proj_px = (cur - drag.start_pointer).dot(drag.axis_dir_px);
                        let world_delta = (proj_px as f64) * (drag.handle_len_mm / drag.axis_len_px.max(1.0) as f64);
                        let mut pos = drag.start_pos;
                        match drag.axis {
                            GizmoAxis::X => pos[0] += world_delta,
                            GizmoAxis::Y => pos[1] += world_delta,
                            GizmoAxis::Z => pos[2] += world_delta,
                            GizmoAxis::Uniform => {}
                        }
                        drag.last_readout = pos;
                        self.manip3d.drag = Some(drag);
                        self.apply_model_transform(pos, drag.start_rot_deg, drag.start_scale);
                    }
                    ManipTool::Scale => {
                        let proj_px = (cur - drag.start_pointer).dot(drag.axis_dir_px);
                        let factor = (1.0 + proj_px as f64 / drag.axis_len_px.max(24.0) as f64)
                            .clamp(0.05, 50.0);
                        let mut scale = drag.start_scale;
                        let uniform = self.manip3d.uniform_scale || drag.axis == GizmoAxis::Uniform || shift;
                        if uniform {
                            scale = drag.start_scale.map(|s| (s * factor).clamp(0.001, 1000.0));
                        } else {
                            match drag.axis {
                                GizmoAxis::X => scale[0] = (scale[0] * factor).clamp(0.001, 1000.0),
                                GizmoAxis::Y => scale[1] = (scale[1] * factor).clamp(0.001, 1000.0),
                                GizmoAxis::Z => scale[2] = (scale[2] * factor).clamp(0.001, 1000.0),
                                GizmoAxis::Uniform => {
                                    scale = drag.start_scale.map(|s| (s * factor).clamp(0.001, 1000.0));
                                }
                            }
                        }
                        drag.last_readout = scale;
                        self.manip3d.drag = Some(drag);
                        self.apply_model_transform(drag.start_pos, drag.start_rot_deg, scale);
                    }
                    ManipTool::Rotate => {
                        let v0 = drag.start_pointer - drag.start_center_px;
                        let v1 = cur - drag.start_center_px;
                        if v0.length() > 2.0 && v1.length() > 2.0 {
                            let a0 = v0.y.atan2(v0.x) as f64;
                            let a1 = v1.y.atan2(v1.x) as f64;
                            let mut delta_deg = (a1 - a0).to_degrees() * drag.rot_sign;
                            if delta_deg > 180.0 {
                                delta_deg -= 360.0;
                            } else if delta_deg < -180.0 {
                                delta_deg += 360.0;
                            }
                            if shift {
                                delta_deg = (delta_deg / 15.0).round() * 15.0;
                            }
                            let mut rot = drag.start_rot_deg;
                            match drag.axis {
                                GizmoAxis::X => rot[0] += delta_deg,
                                GizmoAxis::Y => rot[1] += delta_deg,
                                GizmoAxis::Z => rot[2] += delta_deg,
                                GizmoAxis::Uniform => {}
                            }
                            drag.active_angle_delta = delta_deg;
                            drag.last_readout = rot;
                            self.manip3d.drag = Some(drag);
                            self.apply_model_transform(drag.start_pos, rot, drag.start_scale);
                        }
                    }
                    ManipTool::Select => {}
                }
            }
            return true;
        }

        let hover_hit = pointer_pos
            .filter(|p| rect.contains(*p) && (response.hovered() || primary_pressed))
            .and_then(|p| self.hit_test_3d_gizmo(p, rect));
        self.manip3d.hover_axis = hover_hit.map(|h| h.0);

        if primary_pressed {
            if let (Some(p), Some((axis, c_px, axis_dir_px, axis_len_px, handle_len_mm, rot_sign))) =
                (pointer_pos, hover_hit)
            {
                if let Some(m) = self.model.as_ref() {
                    self.manip3d.drag = Some(Gizmo3DDrag {
                        tool: self.manip3d.tool,
                        axis,
                        start_pointer: p,
                        start_center_px: c_px,
                        start_pos: [m.position.x, m.position.y, m.position.z],
                        start_rot_deg: m.rotation_deg,
                        start_scale: m.scale,
                        axis_dir_px,
                        axis_len_px,
                        handle_len_mm: handle_len_mm as f64,
                        rot_sign,
                        last_readout: [0.0; 3],
                        active_angle_delta: 0.0,
                    });
                    return true;
                }
            }
        }

        false
    }

    pub(super) fn paint_3d_gizmo(&self, painter: &egui::Painter, rect: egui::Rect) {
        if !self.gizmo_3d_allowed() || self.manip3d.tool == ManipTool::Select {
            return;
        }
        let Some((center, len)) = self.gizmo_3d_frame_geometry() else {
            return;
        };
        let Some(c_px) = self.camera.project_to_screen(center, rect) else {
            return;
        };
        let active_axis = self
            .manip3d
            .drag
            .map(|d| d.axis)
            .or(self.manip3d.hover_axis);

        match self.manip3d.tool {
            ManipTool::Select => {}
            ManipTool::Move => {
                for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let tip3 = add3(center, scale3(axis.unit(), len));
                    let Some(tip_px) = self.camera.project_to_screen(tip3, rect) else {
                        continue;
                    };
                    let hot = active_axis == Some(axis);
                    let color = if hot { ACCENT_YELLOW } else { axis.color() };
                    let width = if hot { 4.0_f32 } else { 2.8_f32 };
                    painter.line_segment([c_px, tip_px], Stroke::new(width, color));
                    let dir = tip_px - c_px;
                    if dir.length() > 8.0 {
                        draw_arrowhead(painter, tip_px, dir, color, if hot { 13.0 } else { 11.0 });
                        let label_pos = tip_px + dir.normalized() * 11.0;
                        painter.text(
                            label_pos,
                            egui::Align2::CENTER_CENTER,
                            axis.label(),
                            FontId::proportional(11.0),
                            color,
                        );
                    }
                }
                painter.circle_filled(c_px, 4.5, ACCENT_ORANGE);
            }
            ManipTool::Scale => {
                for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let tip3 = add3(center, scale3(axis.unit(), len));
                    let Some(tip_px) = self.camera.project_to_screen(tip3, rect) else {
                        continue;
                    };
                    let hot = active_axis == Some(axis) || active_axis == Some(GizmoAxis::Uniform);
                    let color = if hot { ACCENT_YELLOW } else { axis.color() };
                    painter.line_segment([c_px, tip_px], Stroke::new(if hot { 3.5_f32 } else { 2.4_f32 }, color));
                    let cube = egui::Rect::from_center_size(tip_px, Vec2::splat(if hot { 11.0 } else { 9.0 }));
                    painter.rect_filled(cube, Rounding::same(2.0), color);
                    painter.rect_stroke(cube, Rounding::same(2.0), Stroke::new(1.0_f32, INK_DARK));
                }
                let center_hot = active_axis == Some(GizmoAxis::Uniform);
                let center_box = egui::Rect::from_center_size(c_px, Vec2::splat(if center_hot { 14.0 } else { 11.0 }));
                painter.rect_filled(
                    center_box,
                    Rounding::same(2.0),
                    if center_hot { ACCENT_YELLOW } else { ACCENT_ORANGE },
                );
                painter.rect_stroke(center_box, Rounding::same(2.0), Stroke::new(1.2_f32, INK_DARK));
            }
            ManipTool::Rotate => {
                let radius = len * 0.85;
                for axis in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let hot = active_axis == Some(axis);
                    let color = if hot { ACCENT_YELLOW } else { axis.color() };
                    let stroke = Stroke::new(if hot { 3.8_f32 } else { 2.2_f32 }, color);
                    let (u, v) = ring_basis(axis);
                    let mut pts = Vec::with_capacity(RING_SEGMENTS + 1);
                    for s in 0..=RING_SEGMENTS {
                        let a = (s as f32 / RING_SEGMENTS as f32) * std::f32::consts::TAU;
                        let p3 = add3(
                            center,
                            add3(scale3(u, a.cos() * radius), scale3(v, a.sin() * radius)),
                        );
                        if let Some(sp) = self.camera.project_to_screen(p3, rect) {
                            pts.push(sp);
                        } else if pts.len() >= 2 {
                            painter.add(egui::Shape::line(std::mem::take(&mut pts), stroke));
                        } else {
                            pts.clear();
                        }
                    }
                    if pts.len() >= 2 {
                        painter.add(egui::Shape::line(pts, stroke));
                    }
                }
                painter.circle_filled(c_px, 4.0, ACCENT_ORANGE);
            }
        }

        if let Some(drag) = self.manip3d.drag {
            let text = match drag.tool {
                ManipTool::Move => {
                    let axis_i = match drag.axis {
                        GizmoAxis::X => 0,
                        GizmoAxis::Y => 1,
                        _ => 2,
                    };
                    let delta = drag.last_readout[axis_i] - drag.start_pos[axis_i];
                    format!("Δ{} {:+.2} mm", drag.axis.label(), delta)
                }
                ManipTool::Scale => format!(
                    "{:.0}% × {:.0}% × {:.0}%",
                    drag.last_readout[0] * 100.0,
                    drag.last_readout[1] * 100.0,
                    drag.last_readout[2] * 100.0
                ),
                ManipTool::Rotate => format!("↻{} {:+.1}°", drag.axis.label(), drag.active_angle_delta),
                ManipTool::Select => String::new(),
            };
            if !text.is_empty() {
                paint_drag_badge(painter, c_px, &text);
            }
        }
    }

    pub(super) fn show_3d_manip_hud(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        if !self.gizmo_3d_allowed() {
            return;
        }
        let lang = self.lang;
        let units = self.stock_units;
        let to_mm = units.to_mm();
        let drag_speed = if to_mm > 1.0 { 0.05 } else { 0.5 };

        // Left vertical PrusaSlicer-style icon toolbar
        egui::Area::new(egui::Id::new("manip_3d_toolbar"))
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
                            self.manip3d.tool == ManipTool::Select,
                            tr(lang, "Obrót kamery / Wybór (Esc)", "Orbit / Select (Esc)"),
                        )
                        .clicked()
                        {
                            self.manip3d.tool = ManipTool::Select;
                            self.manip3d.drag = None;
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Move,
                            self.manip3d.tool == ManipTool::Move,
                            tr(lang, "Przesuń obiekt 3D (M)", "Move 3D object (M)"),
                        )
                        .clicked()
                        {
                            self.manip3d.tool = ManipTool::Move;
                            self.manip3d.drag = None;
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Scale,
                            self.manip3d.tool == ManipTool::Scale,
                            tr(lang, "Skaluj obiekt 3D (S)", "Scale 3D object (S)"),
                        )
                        .clicked()
                        {
                            self.manip3d.tool = ManipTool::Scale;
                            self.manip3d.drag = None;
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Rotate,
                            self.manip3d.tool == ManipTool::Rotate,
                            tr(lang, "Obróć obiekt 3D (R)", "Rotate 3D object (R)"),
                        )
                        .clicked()
                        {
                            self.manip3d.tool = ManipTool::Rotate;
                            self.manip3d.drag = None;
                        }
                        ui.separator();
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::DropToBed,
                            false,
                            tr(lang, "Połóż na stole (Z = 0)", "Drop to bed (Z = 0)"),
                        )
                        .clicked()
                        {
                            self.drop_model_to_bed();
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Center,
                            false,
                            tr(lang, "Wyśrodkuj na XY (0, 0)", "Center on XY (0, 0)"),
                        )
                        .clicked()
                        {
                            self.center_model_xy();
                        }
                        if hud_tool_button_icon(
                            ui,
                            HudIcon::Reset,
                            false,
                            tr(lang, "Resetuj transformację", "Reset transform"),
                        )
                        .clicked()
                        {
                            self.reset_model_transform();
                        }
                    });
                });
            });

        // Contextual floating popover to the right of the vertical bar
        if self.manip3d.tool == ManipTool::Select {
            return;
        }
        let Some(model) = self.model.as_ref() else {
            return;
        };
        let orig_ext = model.mesh_orig.local_aabb().maxs - model.mesh_orig.local_aabb().mins;
        let orig_dims = [
            (orig_ext.x as f64).max(1e-4),
            (orig_ext.y as f64).max(1e-4),
            (orig_ext.z as f64).max(1e-4),
        ];
        let mut pos = [model.position.x, model.position.y, model.position.z];
        let mut rot = model.rotation_deg;
        let mut scale = model.scale;
        let mut changed = false;

        egui::Area::new(egui::Id::new("manip_3d_popover"))
            .pivot(egui::Align2::LEFT_TOP)
            .fixed_pos(rect.left_top() + egui::vec2(66.0, 12.0))
            .constrain_to(rect)
            .show(ctx, |ui| {
                hud_frame().show(ui, |ui| {
                    ui.set_min_width(248.0);
                    match self.manip3d.tool {
                        ManipTool::Select => {}
                        ManipTool::Move => {
                            ui.strong(tr(lang, "Przesuń 3D", "Move 3D"));
                            ui.small(
                                egui::RichText::new(tr(
                                    lang,
                                    "Przeciągnij strzałkę osi lub wpisz wartość",
                                    "Drag axis arrow or enter value",
                                ))
                                .color(TEXT_MUTED),
                            );
                            ui.add_space(4.0);
                            for (axis, color, label) in [
                                (0usize, AXIS_X_COLOR, "X"),
                                (1usize, AXIS_Y_COLOR, "Y"),
                                (2usize, AXIS_Z_COLOR, "Z"),
                            ] {
                                let mut disp = pos[axis] / to_mm;
                                ui.horizontal(|ui| {
                                    ui.colored_label(color, egui::RichText::new(label).strong());
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut disp)
                                                .speed(drag_speed)
                                                .suffix(units.suffix()),
                                        )
                                        .changed()
                                    {
                                        pos[axis] = disp * to_mm;
                                        changed = true;
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                if ui.small_button(tr(lang, "Środek XY", "Center XY")).clicked() {
                                    let s = model.aabb.maxs - model.aabb.mins;
                                    let cx = (model.aabb.mins.x as f64 + s.x as f64 * 0.5)
                                        - model.position.x;
                                    let cy = (model.aabb.mins.y as f64 + s.y as f64 * 0.5)
                                        - model.position.y;
                                    pos[0] = -cx;
                                    pos[1] = -cy;
                                    changed = true;
                                }
                                if ui.small_button(tr(lang, "Dół Z=0", "Bed Z=0")).clicked() {
                                    pos[2] = model.position.z - model.aabb.mins.z as f64;
                                    changed = true;
                                }
                                if ui.small_button("Reset").clicked() {
                                    pos = [0.0; 3];
                                    changed = true;
                                }
                            });
                        }
                        ManipTool::Scale => {
                            ui.horizontal(|ui| {
                                ui.strong(tr(lang, "Skaluj 3D", "Scale 3D"));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let lock_label = if self.manip3d.uniform_scale {
                                        tr(lang, "Proporcja [Zabl.]", "Ratio [Locked]")
                                    } else {
                                        tr(lang, "Skala swobodna", "Free Scale")
                                    };
                                    if ui
                                        .selectable_label(self.manip3d.uniform_scale, lock_label)
                                        .clicked()
                                    {
                                        self.manip3d.uniform_scale = !self.manip3d.uniform_scale;
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            let old_scale = scale;
                            let mut changed_axis: Option<(usize, f64)> = None;
                            for (axis, color, label) in [
                                (0usize, AXIS_X_COLOR, "X"),
                                (1usize, AXIS_Y_COLOR, "Y"),
                                (2usize, AXIS_Z_COLOR, "Z"),
                            ] {
                                let mut pct = scale[axis] * 100.0;
                                let mut dim_disp = orig_dims[axis] * scale[axis] / to_mm;
                                ui.horizontal(|ui| {
                                    ui.colored_label(color, egui::RichText::new(label).strong());
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut pct)
                                                .range(0.1..=100000.0)
                                                .speed(1.0)
                                                .suffix("%"),
                                        )
                                        .changed()
                                    {
                                        changed_axis = Some((axis, (pct / 100.0).clamp(0.001, 1000.0)));
                                    }
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut dim_disp)
                                                .range(0.01..=100000.0)
                                                .speed(drag_speed)
                                                .suffix(units.suffix()),
                                        )
                                        .changed()
                                    {
                                        let new_s = (dim_disp * to_mm / orig_dims[axis])
                                            .clamp(0.001, 1000.0);
                                        changed_axis = Some((axis, new_s));
                                    }
                                });
                            }
                            if let Some((axis, new_s)) = changed_axis {
                                if self.manip3d.uniform_scale && old_scale[axis] > 1e-6 {
                                    let ratio = new_s / old_scale[axis];
                                    scale = old_scale.map(|s| (s * ratio).clamp(0.001, 1000.0));
                                } else {
                                    scale[axis] = new_s;
                                }
                                changed = true;
                            }
                            ui.horizontal(|ui| {
                                for f in [0.5, 1.0, 1.5, 2.0] {
                                    if ui.small_button(format!("{}%", (f * 100.0) as i32)).clicked() {
                                        scale = [f, f, f];
                                        changed = true;
                                    }
                                }
                            });
                        }
                        ManipTool::Rotate => {
                            ui.strong(tr(lang, "Obróć 3D", "Rotate 3D"));
                            ui.small(
                                egui::RichText::new(tr(
                                    lang,
                                    "Shift = skok co 15°",
                                    "Shift = snap 15°",
                                ))
                                .color(TEXT_MUTED),
                            );
                            ui.add_space(4.0);
                            for (axis, color, label) in [
                                (0usize, AXIS_X_COLOR, "X"),
                                (1usize, AXIS_Y_COLOR, "Y"),
                                (2usize, AXIS_Z_COLOR, "Z"),
                            ] {
                                ui.horizontal(|ui| {
                                    ui.colored_label(color, egui::RichText::new(label).strong());
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut rot[axis])
                                                .speed(1.0)
                                                .suffix("°"),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                    if ui.small_button("-90°").clicked() {
                                        rot[axis] = (rot[axis] - 90.0) % 360.0;
                                        changed = true;
                                    }
                                    if ui.small_button("-45°").clicked() {
                                        rot[axis] = (rot[axis] - 45.0) % 360.0;
                                        changed = true;
                                    }
                                    if ui.small_button("+45°").clicked() {
                                        rot[axis] = (rot[axis] + 45.0) % 360.0;
                                        changed = true;
                                    }
                                    if ui.small_button("+90°").clicked() {
                                        rot[axis] = (rot[axis] + 90.0) % 360.0;
                                        changed = true;
                                    }
                                });
                            }
                            if ui.small_button(tr(lang, "Reset 0°", "Reset 0°")).clicked() {
                                rot = [0.0; 3];
                                changed = true;
                            }
                        }
                    }
                });
            });

        if changed {
            self.apply_model_transform(pos, rot, scale);
        }
    }

    pub(super) fn drop_model_to_bed(&mut self) {
        let Some(m) = self.model.as_ref() else {
            return;
        };
        let shift_z = -(m.aabb.mins.z as f64);
        let pos = [m.position.x, m.position.y, m.position.z + shift_z];
        let rot = m.rotation_deg;
        let scale = m.scale;
        self.apply_model_transform(pos, rot, scale);
    }

    pub(super) fn center_model_xy(&mut self) {
        let Some(m) = self.model.as_ref() else {
            return;
        };
        let s = m.aabb.maxs - m.aabb.mins;
        let cx = (m.aabb.mins.x as f64 + s.x as f64 * 0.5) - m.position.x;
        let cy = (m.aabb.mins.y as f64 + s.y as f64 * 0.5) - m.position.y;
        let pos = [-cx, -cy, m.position.z];
        let rot = m.rotation_deg;
        let scale = m.scale;
        self.apply_model_transform(pos, rot, scale);
    }

    pub(super) fn reset_model_transform(&mut self) {
        self.apply_model_transform([0.0; 3], [0.0; 3], [1.0; 3]);
    }
}
