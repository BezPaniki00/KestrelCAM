//! Interactive 3D ViewCube + ISO / Fit gizmo (inspired by FreeCAD / Fusion / gSender).

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rounding, Shape, Stroke};

use crate::viewport::OrbitCamera;

use super::theme::{
    tr, Lang, ACCENT_ORANGE, ACCENT_YELLOW, BG_CARD, BG_ELEVATED, BORDER_SUBTLE, INK_DARK,
    TEXT_MUTED, TEXT_PRIMARY,
};

#[derive(Clone, Copy)]
enum CubeFace {
    Top,
    Bottom,
    Front,
    Back,
    Right,
    Left,
}

impl CubeFace {
    fn normal(self) -> [f32; 3] {
        match self {
            CubeFace::Top => [0.0, 0.0, 1.0],
            CubeFace::Bottom => [0.0, 0.0, -1.0],
            CubeFace::Front => [0.0, -1.0, 0.0],
            CubeFace::Back => [0.0, 1.0, 0.0],
            CubeFace::Right => [1.0, 0.0, 0.0],
            CubeFace::Left => [-1.0, 0.0, 0.0],
        }
    }

    fn corners(self) -> [[f32; 3]; 4] {
        match self {
            CubeFace::Top => [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]],
            CubeFace::Bottom => [[-1.0, 1.0, -1.0], [1.0, 1.0, -1.0], [1.0, -1.0, -1.0], [-1.0, -1.0, -1.0]],
            CubeFace::Front => [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]],
            CubeFace::Back => [[1.0, 1.0, -1.0], [-1.0, 1.0, -1.0], [-1.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
            CubeFace::Right => [[1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0], [1.0, -1.0, 1.0]],
            CubeFace::Left => [[-1.0, 1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0]],
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        match self {
            CubeFace::Top => tr(lang, "GÓRA", "TOP"),
            CubeFace::Bottom => tr(lang, "DÓŁ", "BOT"),
            CubeFace::Front => tr(lang, "PRZÓD", "FRONT"),
            CubeFace::Back => tr(lang, "TYŁ", "BACK"),
            CubeFace::Right => tr(lang, "PRAWO", "RIGHT"),
            CubeFace::Left => tr(lang, "LEWO", "LEFT"),
        }
    }

    fn apply(self, camera: &mut OrbitCamera) {
        match self {
            CubeFace::Top => camera.view_top(),
            CubeFace::Bottom => camera.view_bottom(),
            CubeFace::Front => camera.view_front(),
            CubeFace::Back => camera.view_back(),
            CubeFace::Right => camera.view_right(),
            CubeFace::Left => camera.view_left(),
        }
    }
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn point_in_poly(p: egui::Pos2, poly: &[egui::Pos2; 4]) -> bool {
    let mut pos = false;
    let mut neg = false;
    for i in 0..4 {
        let a = poly[i];
        let b = poly[(i + 1) % 4];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross > 0.0 {
            pos = true;
        } else if cross < 0.0 {
            neg = true;
        }
    }
    !(pos && neg)
}

/// Renders an interactive 3D ViewCube + compact ISO/Fit controls and returns updated camera state.
pub fn show_viewcube(
    ui: &mut egui::Ui,
    camera: &mut OrbitCamera,
    lang: Lang,
    fit_clicked: &mut bool,
) {
    let cube_size = 96.0_f32;
    let (rect, response) =
        ui.allocate_exact_size(vec2(cube_size, cube_size), egui::Sense::click_and_drag());

    // Dragging directly on the ViewCube orbits the 3D scene
    if response.dragged_by(egui::PointerButton::Primary) {
        let d = response.drag_delta();
        camera.azimuth -= d.x * 0.012;
        camera.elevation = (camera.elevation + d.y * 0.012).clamp(-1.5, 1.5);
    }

    // Orthonormal view basis matching OrbitCamera::look_at (Z-up)
    let ce = camera.elevation.cos();
    let se = camera.elevation.sin();
    let ca = camera.azimuth.cos();
    let sa = camera.azimuth.sin();

    // Unit vector from target to camera eye
    let to_eye = [ce * ca, ce * sa, se];
    let forward = [-to_eye[0], -to_eye[1], -to_eye[2]];
    let s_raw = [-sa, ca, 0.0];
    let u = cross3(s_raw, forward);

    let center = rect.center();
    let half = cube_size * 0.255;
    let project = |p: [f32; 3]| -> egui::Pos2 {
        let sx = dot3(p, s_raw);
        let sy = dot3(p, u);
        pos2(center.x + sx * half, center.y - sy * half)
    };

    let faces = [
        CubeFace::Top,
        CubeFace::Bottom,
        CubeFace::Front,
        CubeFace::Back,
        CubeFace::Right,
        CubeFace::Left,
    ];

    let mut visible: Vec<(f32, CubeFace, [egui::Pos2; 4])> = Vec::with_capacity(6);
    for face in faces {
        let n = face.normal();
        let facing = dot3(n, to_eye);
        if facing > 0.02 {
            let corners = face.corners();
            let pts = [
                project(corners[0]),
                project(corners[1]),
                project(corners[2]),
                project(corners[3]),
            ];
            visible.push((facing, face, pts));
        }
    }
    visible.sort_by(|a, b| a.0.total_cmp(&b.0));

    let hover_pos = response.hover_pos();
    let mut hovered_face = None;
    if let Some(hp) = hover_pos {
        for &(_, face, pts) in visible.iter().rev() {
            if point_in_poly(hp, &pts) {
                hovered_face = Some(face);
                break;
            }
        }
    }

    if response.clicked() {
        if let Some(face) = hovered_face {
            face.apply(camera);
        }
    }

    let p = ui.painter();
    p.rect_filled(
        rect,
        Rounding::same(9.0),
        Color32::from_rgba_unmultiplied(20, 23, 29, 225),
    );
    p.rect_stroke(rect, Rounding::same(9.0), Stroke::new(1.0_f32, BORDER_SUBTLE));

    for (facing, face, pts) in visible {
        let is_hover = hovered_face.map(|h| matches_face(h, face)).unwrap_or(false);
        let shade = (0.38 + facing * 0.62).clamp(0.38, 1.0);
        let fill = if is_hover {
            ACCENT_ORANGE
        } else {
            Color32::from_rgb(
                (44.0 * shade + 14.0) as u8,
                (50.0 * shade + 16.0) as u8,
                (60.0 * shade + 19.0) as u8,
            )
        };
        let border = if is_hover {
            ACCENT_YELLOW
        } else {
            BORDER_SUBTLE
        };
        p.add(Shape::convex_polygon(
            pts.to_vec(),
            fill,
            Stroke::new(1.2_f32, border),
        ));

        let min_x = pts.iter().map(|q| q.x).fold(f32::INFINITY, f32::min);
        let max_x = pts.iter().map(|q| q.x).fold(f32::NEG_INFINITY, f32::max);
        let min_y = pts.iter().map(|q| q.y).fold(f32::INFINITY, f32::min);
        let max_y = pts.iter().map(|q| q.y).fold(f32::NEG_INFINITY, f32::max);
        let span_x = max_x - min_x;
        let span_y = max_y - min_y;

        let label_col = if is_hover { INK_DARK } else { TEXT_PRIMARY };
        let galley = p.layout_no_wrap(
            face.label(lang).to_owned(),
            FontId::proportional(9.5),
            label_col,
        );
        if facing > 0.36
            && galley.size().x + 6.0 <= span_x
            && galley.size().y + 4.0 <= span_y
        {
            let fc = pos2(
                (pts[0].x + pts[1].x + pts[2].x + pts[3].x) * 0.25,
                (pts[0].y + pts[1].y + pts[2].y + pts[3].y) * 0.25,
            );
            p.galley(
                pos2(fc.x - galley.size().x * 0.5, fc.y - galley.size().y * 0.5),
                galley,
                label_col,
            );
        }
    }

    // Small XYZ orientation triad at bottom-left of cube badge
    let tri_o = rect.left_bottom() + vec2(12.0, -10.0);
    for (axis, col) in [
        ([1.0, 0.0, 0.0], Color32::from_rgb(242, 76, 61)),
        ([0.0, 1.0, 0.0], Color32::from_rgb(245, 185, 38)),
        ([0.0, 0.0, 1.0], Color32::from_rgb(82, 148, 245)),
    ] {
        let end = pos2(
            tri_o.x + dot3(axis, s_raw) * 10.0,
            tri_o.y - dot3(axis, u) * 10.0,
        );
        p.line_segment([tri_o, end], Stroke::new(1.5_f32, col));
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let iso_btn = egui::Button::new(egui::RichText::new("ISO").size(11.0).strong().color(TEXT_PRIMARY))
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(5.0));
        if ui.add_sized([46.0, 24.0], iso_btn).clicked() {
            camera.view_iso();
        }
        let fit_btn = egui::Button::new(
            egui::RichText::new("Fit")
                .size(11.0)
                .strong()
                .color(ACCENT_YELLOW),
        )
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(5.0));
        if ui.add_sized([46.0, 24.0], fit_btn).clicked() {
            *fit_clicked = true;
        }
    });
    let _ = (TEXT_MUTED, Align2::CENTER_CENTER);
}

fn matches_face(a: CubeFace, b: CubeFace) -> bool {
    matches!(
        (a, b),
        (CubeFace::Top, CubeFace::Top)
            | (CubeFace::Bottom, CubeFace::Bottom)
            | (CubeFace::Front, CubeFace::Front)
            | (CubeFace::Back, CubeFace::Back)
            | (CubeFace::Right, CubeFace::Right)
            | (CubeFace::Left, CubeFace::Left)
    )
}
