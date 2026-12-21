//! Minimalist geometric bird emblem drawn procedurally in Industrial Graphite + Safety Orange + Warm Yellow.

use eframe::egui::{self, pos2, vec2, Color32, Rounding, Shape, Stroke};

use super::theme::{
    ACCENT_AMBER, ACCENT_ORANGE, ACCENT_ORANGE_DEEP, ACCENT_ORANGE_HOVER, ACCENT_YELLOW,
    BG_ELEVATED, BORDER_SUBTLE, INK_DARK,
};

/// Draws the OpenMill swift/swallow emblem inside a graphite rounded badge and returns its `Response`.
pub fn draw_bird_logo(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), egui::Sense::click());
    let p = ui.painter();

    // Rounded graphite badge background
    p.rect(
        rect,
        Rounding::same(size * 0.22),
        BG_ELEVATED,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
    );

    let s = size;
    let pt = |nx: f32, ny: f32| pos2(rect.left() + nx * s, rect.top() + ny * s);

    // Swept upper wing (safety orange hover)
    p.add(Shape::convex_polygon(
        vec![pt(0.20, 0.56), pt(0.56, 0.16), pt(0.52, 0.46), pt(0.36, 0.62)],
        ACCENT_ORANGE_HOVER,
        Stroke::NONE,
    ));

    // Forked swallow tail (warm amber)
    p.add(Shape::convex_polygon(
        vec![pt(0.14, 0.68), pt(0.34, 0.54), pt(0.42, 0.66), pt(0.22, 0.80)],
        ACCENT_AMBER,
        Stroke::NONE,
    ));

    // Streamlined body & lower wing (safety orange + deep burnt orange shadow)
    p.add(Shape::convex_polygon(
        vec![pt(0.28, 0.58), pt(0.64, 0.36), pt(0.76, 0.44), pt(0.42, 0.68)],
        ACCENT_ORANGE,
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![pt(0.40, 0.64), pt(0.62, 0.48), pt(0.66, 0.72)],
        ACCENT_ORANGE_DEEP,
        Stroke::NONE,
    ));

    // Sharp V-bit inspired beak (signal yellow) + crisp dark eye dot
    p.add(Shape::convex_polygon(
        vec![pt(0.74, 0.40), pt(0.90, 0.43), pt(0.74, 0.48)],
        ACCENT_YELLOW,
        Stroke::NONE,
    ));
    p.circle_filled(pt(0.70, 0.42), (s * 0.036).max(1.2), INK_DARK);
    let _ = Color32::WHITE;

    response
}
