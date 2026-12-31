//! Studio visual theme ("Industrial Graphite, Safety Orange & Warm Yellow"),
//! card helpers, and live Polish / English UI localization (`Lang`).
//!
//! Strictly avoids purple/violet and teal/mint/cyan accents: uses industrial
//! charcoal graphite surfaces, safety orange primary actions, warm amber/yellow
//! highlights, and neutral slate borders.

use eframe::egui::{self, Color32, FontId, Rounding, Stroke, TextStyle, Vec2};

pub const BG_VIEWPORT: Color32 = Color32::from_rgb(19, 21, 26); // #13151A
pub const BG_HEADER_TOP: Color32 = Color32::from_rgb(22, 25, 31); // #16191F
pub const BG_PANEL: Color32 = Color32::from_rgb(27, 30, 36); // #1B1E24
pub const BG_CARD: Color32 = Color32::from_rgb(35, 39, 48); // #232730
pub const BG_ELEVATED: Color32 = Color32::from_rgb(45, 51, 64); // #2D3340
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(56, 63, 77); // #383F4D
pub const BORDER_STRONG: Color32 = Color32::from_rgb(76, 85, 102); // #4C5566

pub const ACCENT_ORANGE: Color32 = Color32::from_rgb(249, 115, 22); // #F97316
pub const ACCENT_ORANGE_HOVER: Color32 = Color32::from_rgb(251, 146, 60); // #FB923C
pub const ACCENT_ORANGE_DEEP: Color32 = Color32::from_rgb(194, 65, 12); // #C2410C
pub const ACCENT_YELLOW: Color32 = Color32::from_rgb(250, 204, 21); // #FACC15
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11); // #F59E0B
pub const ACCENT_DANGER: Color32 = Color32::from_rgb(239, 68, 68); // #EF4444

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(243, 244, 246); // #F3F4F6
pub const TEXT_MUTED: Color32 = Color32::from_rgb(156, 163, 175); // #9CA3AF
pub const INK_DARK: Color32 = Color32::from_rgb(18, 20, 24); // #121418

// Category badge palette: Standard (slate gray), Advanced (warm gold), Expert (safety orange).
pub const TIER_STANDARD_COLOR: Color32 = Color32::from_rgb(138, 146, 158); // #8A929E
pub const TIER_STANDARD_BG: Color32 = Color32::from_rgb(64, 70, 80); // #404650
pub const TIER_ADVANCED_COLOR: Color32 = Color32::from_rgb(250, 204, 21); // #FACC15
pub const TIER_ADVANCED_BG: Color32 = Color32::from_rgb(88, 70, 18); // #584612
pub const TIER_EXPERT_COLOR: Color32 = Color32::from_rgb(249, 115, 22); // #F97316
pub const TIER_EXPERT_BG: Color32 = Color32::from_rgb(102, 46, 14); // #662E0E

/// Live UI language setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Pl,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) enum UiMode {
    #[default]
    Standard,
    Advanced,
    Expert,
}

impl UiMode {
    pub(super) const ALL: [Self; 3] = [Self::Standard, Self::Advanced, Self::Expert];

    pub(super) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Standard => tr(lang, "Standard", "Standard"),
            Self::Advanced => tr(lang, "Zaawansowany", "Advanced"),
            Self::Expert => tr(lang, "Ekspert", "Expert"),
        }
    }

    pub(super) fn description(self, lang: Lang) -> &'static str {
        match self {
            Self::Standard => tr(
                lang,
                "Obróbka 3-osiowa i dwustronna (flip) oraz podstawowe ustawienia",
                "3-axis and two-sided flip machining with essential settings",
            ),
            Self::Advanced => tr(
                lang,
                "Obróbka 4-osiowa symultaniczna i zaawansowane narzędzia CAM/CAD",
                "Simultaneous 4-axis machining and advanced CAM/CAD tools",
            ),
            Self::Expert => tr(
                lang,
                "Obróbka 5-osiowa symultaniczna, geometria maszyny i opcje eksperckie",
                "Simultaneous 5-axis machining, machine geometry and expert controls",
            ),
        }
    }
}

#[inline]
pub(super) fn tier_color(tier: UiMode) -> Color32 {
    match tier {
        UiMode::Standard => TIER_STANDARD_COLOR,
        UiMode::Advanced => TIER_ADVANCED_COLOR,
        UiMode::Expert => TIER_EXPERT_COLOR,
    }
}

#[inline]
pub(super) fn tier_bg(tier: UiMode) -> Color32 {
    match tier {
        UiMode::Standard => TIER_STANDARD_BG,
        UiMode::Advanced => TIER_ADVANCED_BG,
        UiMode::Expert => TIER_EXPERT_BG,
    }
}

#[inline]
pub(super) fn tier_short_tag(tier: UiMode, lang: Lang) -> &'static str {
    match tier {
        UiMode::Standard => "STD",
        UiMode::Advanced => tr(lang, "ZAAW", "ADV"),
        UiMode::Expert => tr(lang, "EKSP", "EXP"),
    }
}

pub(super) fn tier_hover_hint(tier: UiMode, lang: Lang) -> &'static str {
    match tier {
        UiMode::Standard => tr(
            lang,
            "Kategoria: Standard (obróbka 3-osiowa i dwustronna flip)",
            "Tier: Standard (3-axis & two-sided flip machining)",
        ),
        UiMode::Advanced => tr(
            lang,
            "Kategoria: Zaawansowany (obróbka 4-osiowa symultaniczna i zaawansowane opcje)",
            "Tier: Advanced (simultaneous 4-axis & advanced CAM/CAD)",
        ),
        UiMode::Expert => tr(
            lang,
            "Kategoria: Ekspert (obróbka 5-osiowa, geometria maszyny i opcje eksperckie)",
            "Tier: Expert (5-axis machining, machine geometry & expert overrides)",
        ),
    }
}

/// Renders a crisp colored tier indicator pill with a localized category tooltip.
pub(super) fn tier_badge(ui: &mut egui::Ui, tier: UiMode, lang: Lang) -> egui::Response {
    let fg = tier_color(tier);
    let bg = tier_bg(tier);
    let tag = tier_short_tag(tier, lang);
    let resp = egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg))
        .rounding(Rounding::same(4.0))
        .inner_margin(egui::Margin::symmetric(5.0, 1.5))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(tag).color(fg).size(9.5).strong());
        })
        .response;
    resp.on_hover_text(tier_hover_hint(tier, lang))
}

/// Renders a sleek PrusaSlicer-style vertical colored tier accent bar beside a setting label.
pub(super) fn tier_bar(ui: &mut egui::Ui, tier: UiMode, lang: Lang) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(4.0, 14.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, Rounding::same(2.0), tier_color(tier));
    }
    resp.on_hover_text(tier_hover_hint(tier, lang))
}

/// Renders `[tier bar] + [label]` with a bilingual hover tooltip.
pub(super) fn setting_label_with_tier(
    ui: &mut egui::Ui,
    tier: UiMode,
    lang: Lang,
    label: &str,
    tip: &str,
) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        tier_bar(ui, tier, lang);
        let resp = ui.label(label);
        if tip.is_empty() {
            resp
        } else {
            resp.on_hover_text(tip)
        }
    })
    .inner
}

/// Maps each of the 32 CAM strategy identifiers to its visibility tier.
#[allow(dead_code)]
pub(super) fn strategy_tier(strategy: &str) -> UiMode {
    match strategy {
        "4+1 Indexed" | "Simultaneous 4-Axis" => UiMode::Advanced,
        "3+2 Indexed"
        | "Surface Normal 5-Axis"
        | "Swarf 5-Axis"
        | "Geodesic Parallel"
        | "5-Axis Pencil Tracing"
        | "Simultaneous 5-Axis Roughing" => UiMode::Expert,
        _ => UiMode::Standard,
    }
}

/// Visibility gate with downgrade preservation: higher-tier settings remain visible
/// when a loaded project already holds a non-default value.
#[inline]
pub(super) fn should_show_setting(active: UiMode, tier: UiMode, has_existing_value: bool) -> bool {
    active >= tier || has_existing_value
}

/// Returns `true` if the normalized `(r, g, b)` color falls into any forbidden hue band
/// (mint, greenish, turquoise/teal, or purple/violet).
#[allow(dead_code)]
pub fn is_forbidden_ui_color(r: f32, g: f32, b: f32) -> bool {
    let r = r.clamp(0.0, 1.0);
    let g = g.clamp(0.0, 1.0);
    let b = b.clamp(0.0, 1.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let v = max;
    if v < 0.12 {
        return false;
    }
    let d = max - min;
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    let h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let is_green_or_mint = (65.0..=165.0).contains(&h) && s >= 0.18;
    let is_turquoise = (165.0..=198.0).contains(&h) && s >= 0.22;
    let is_purple = (250.0..=335.0).contains(&h) && s >= 0.18;
    is_green_or_mint || is_turquoise || is_purple
}

#[allow(dead_code)]
#[inline]
pub fn is_forbidden_color32(c: Color32) -> bool {
    is_forbidden_ui_color(c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0)
}

/// Inline translation helper.
#[inline]
pub fn tr<'a>(lang: Lang, pl: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::Pl => pl,
        Lang::En => en,
    }
}

/// Install the Industrial Graphite + Safety Orange studio theme into an egui context.
pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut style = egui::Style::default();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.5);
    style.spacing.window_margin = egui::Margin::same(10.0);
    style.spacing.indent = 14.0;
    style.spacing.slider_width = 140.0;

    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(18.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.5));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.5));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(11.5));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(12.5));

    let mut vis = egui::Visuals::dark();
    vis.panel_fill = BG_PANEL;
    vis.window_fill = BG_CARD;
    vis.extreme_bg_color = BG_VIEWPORT;
    vis.faint_bg_color = BG_CARD;
    vis.code_bg_color = BG_ELEVATED;

    vis.window_rounding = Rounding::same(9.0);
    vis.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    vis.menu_rounding = Rounding::same(7.0);
    vis.popup_shadow = egui::Shadow {
        offset: [0.0, 6.0].into(),
        blur: 16.0,
        spread: 0.0,
        color: Color32::from_black_alpha(150),
    };

    vis.selection.bg_fill = Color32::from_rgb(112, 58, 22);
    vis.selection.stroke = Stroke::new(1.2_f32, ACCENT_ORANGE);
    vis.hyperlink_color = ACCENT_ORANGE_HOVER;
    vis.warn_fg_color = ACCENT_YELLOW;
    vis.error_fg_color = ACCENT_DANGER;

    vis.widgets.noninteractive.bg_fill = BG_CARD;
    vis.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    vis.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    vis.widgets.noninteractive.rounding = Rounding::same(6.0);

    vis.widgets.inactive.bg_fill = BG_ELEVATED;
    vis.widgets.inactive.weak_bg_fill = BG_CARD;
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    vis.widgets.inactive.rounding = Rounding::same(6.0);

    vis.widgets.hovered.bg_fill = Color32::from_rgb(56, 63, 78);
    vis.widgets.hovered.weak_bg_fill = Color32::from_rgb(48, 54, 66);
    vis.widgets.hovered.bg_stroke = Stroke::new(1.1_f32, ACCENT_ORANGE_HOVER);
    vis.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, TEXT_PRIMARY);
    vis.widgets.hovered.rounding = Rounding::same(6.0);

    vis.widgets.active.bg_fill = ACCENT_ORANGE_DEEP;
    vis.widgets.active.weak_bg_fill = ACCENT_ORANGE_DEEP;
    vis.widgets.active.bg_stroke = Stroke::new(1.5_f32, ACCENT_YELLOW);
    vis.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    vis.widgets.active.rounding = Rounding::same(6.0);

    vis.widgets.open.bg_fill = BG_ELEVATED;
    vis.widgets.open.bg_stroke = Stroke::new(1.2_f32, ACCENT_ORANGE);
    vis.widgets.open.rounding = Rounding::same(6.0);

    style.visuals = vis;
    ctx.set_style_of(egui::Theme::Dark, style);
}

/// Framed card surface for grouped controls.
pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
}

/// Translucent floating HUD panel over 3D viewport.
pub fn hud_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(20, 23, 29, 238))
        .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
        .shadow(egui::Shadow {
            offset: [0.0, 4.0].into(),
            blur: 14.0,
            spread: 0.0,
            color: Color32::from_black_alpha(120),
        })
}

/// Primary safety-orange action button.
pub fn primary_button<'a>(text: impl Into<egui::WidgetText>) -> egui::Button<'a> {
    egui::Button::new(text.into().color(INK_DARK).strong())
        .fill(ACCENT_ORANGE)
        .stroke(Stroke::new(1.0_f32, ACCENT_ORANGE_HOVER))
        .rounding(Rounding::same(6.0))
}

/// Secondary highlighted warm-yellow action button.
pub fn gold_button<'a>(text: impl Into<egui::WidgetText>) -> egui::Button<'a> {
    egui::Button::new(text.into().color(INK_DARK).strong())
        .fill(ACCENT_YELLOW)
        .stroke(Stroke::new(1.0_f32, ACCENT_AMBER))
        .rounding(Rounding::same(6.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_mode_ordering_and_strategy_tiers() {
        assert_eq!(UiMode::default(), UiMode::Standard);
        assert!(UiMode::Standard < UiMode::Advanced);
        assert!(UiMode::Advanced < UiMode::Expert);

        assert!(should_show_setting(UiMode::Standard, UiMode::Standard, false));
        assert!(!should_show_setting(UiMode::Standard, UiMode::Advanced, false));
        assert!(should_show_setting(UiMode::Standard, UiMode::Advanced, true));
        assert!(!should_show_setting(UiMode::Advanced, UiMode::Expert, false));
        assert!(should_show_setting(UiMode::Advanced, UiMode::Expert, true));
        assert!(should_show_setting(UiMode::Expert, UiMode::Expert, false));

        let mut counts = [0usize; 3];
        for s in super::super::STRATEGIES {
            match strategy_tier(s) {
                UiMode::Standard => counts[0] += 1,
                UiMode::Advanced => counts[1] += 1,
                UiMode::Expert => counts[2] += 1,
            }
        }
        assert_eq!(counts, [24, 2, 6]);
    }

    #[test]
    fn tier_colors_are_distinct_and_compliant() {
        let colors = [
            TIER_STANDARD_COLOR,
            TIER_STANDARD_BG,
            TIER_ADVANCED_COLOR,
            TIER_ADVANCED_BG,
            TIER_EXPERT_COLOR,
            TIER_EXPERT_BG,
        ];
        for c in colors {
            assert!(!is_forbidden_color32(c), "Forbidden tier color: {c:?}");
        }
        assert_ne!(TIER_STANDARD_COLOR, TIER_ADVANCED_COLOR);
        assert_ne!(TIER_ADVANCED_COLOR, TIER_EXPERT_COLOR);
        assert_ne!(TIER_STANDARD_COLOR, TIER_EXPERT_COLOR);
    }

    #[test]
    fn is_forbidden_ui_color_rejects_mint_green_turquoise_purple_and_allows_palette() {
        // Forbidden: green, mint, turquoise, purple
        assert!(is_forbidden_ui_color(0.20, 0.80, 0.30));
        assert!(is_forbidden_ui_color(0.55, 0.85, 0.45));
        assert!(is_forbidden_ui_color(0.03, 0.81, 0.69));
        assert!(is_forbidden_ui_color(0.21, 0.64, 0.79));
        assert!(is_forbidden_ui_color(0.56, 0.38, 1.00));
        assert!(is_forbidden_ui_color(0.75, 0.55, 0.95));

        // Allowed: gray, gold/yellow, orange, red, steel blue
        assert!(!is_forbidden_color32(BG_PANEL));
        assert!(!is_forbidden_color32(ACCENT_ORANGE));
        assert!(!is_forbidden_color32(ACCENT_YELLOW));
        assert!(!is_forbidden_color32(ACCENT_DANGER));
        assert!(!is_forbidden_ui_color(0.29, 0.58, 0.96));
        assert!(!is_forbidden_ui_color(0.85, 0.87, 0.89));
        assert!(!is_forbidden_ui_color(0.96, 0.73, 0.15));
    }

    #[test]
    fn m3_files_have_zero_forbidden_color_literals() {
        for slot in 0..8 {
            let [r, g, b] = crate::viewport::plan_tool_color(slot);
            assert!(
                !is_forbidden_ui_color(r, g, b),
                "plan_tool_color({slot}) produced forbidden color [{r}, {g}, {b}]"
            );
        }

        let m3_sources: &[(&str, &str)] = &[
            ("theme.rs", include_str!("theme.rs")),
            ("menu.rs", include_str!("menu.rs")),
            ("deviation.rs", include_str!("deviation.rs")),
            ("fixtures.rs", include_str!("fixtures.rs")),
            ("gizmo.rs", include_str!("gizmo.rs")),
            ("design/manip.rs", include_str!("design/manip.rs")),
            ("viewcube.rs", include_str!("viewcube.rs")),
            ("contacts.rs", include_str!("contacts.rs")),
            ("projection_face.rs", include_str!("projection_face.rs")),
            ("machine_geometry.rs", include_str!("machine_geometry.rs")),
            ("smoke.rs", include_str!("smoke.rs")),
            ("tooltips.rs", include_str!("tooltips.rs")),
            ("workflow_wizard.rs", include_str!("workflow_wizard.rs")),
            ("viewport.rs", include_str!("../viewport.rs")),
            ("marching_cubes.rs", include_str!("../marching_cubes.rs")),
            ("voxel_render.wgsl", include_str!("../voxel_render.wgsl")),
        ];

        for (name, src) in m3_sources {
            let body = if *name == "theme.rs" {
                src.split("#[cfg(test)]").next().unwrap_or(src)
            } else {
                *src
            };
            for token in [
                concat!("Color32::", "GREEN"),
                concat!("Color32::", "LIGHT_GREEN"),
                concat!("Color32::", "DARK_GREEN"),
            ] {
                assert!(!body.contains(token), "{name} contains forbidden {token}");
            }
            // Scan all literal `Color32::from_rgb(r, g, b)` calls.
            let mut rest = body;
            while let Some(pos) = rest.find("Color32::from_rgb(") {
                rest = &rest[pos + "Color32::from_rgb(".len()..];
                if let Some(end) = rest.find(')') {
                    let inside = &rest[..end];
                    let parts: Vec<f32> = inside
                        .split(',')
                        .filter_map(|p| p.trim().parse::<u8>().ok().map(|v| v as f32 / 255.0))
                        .collect();
                    if parts.len() == 3 {
                        assert!(
                            !is_forbidden_ui_color(parts[0], parts[1], parts[2]),
                            "{name}: forbidden Color32::from_rgb({inside})"
                        );
                    }
                }
            }
        }

        // Verify WGSL shader color palettes in voxel_render.wgsl and marching_cubes.rs.
        let wgsl = include_str!("../voxel_render.wgsl");
        for fn_name in ["fn operation_color", "fn deviation_color"] {
            let start = wgsl.find(fn_name).unwrap();
            let block = &wgsl[start..start + 600.min(wgsl.len() - start)];
            let mut rest = block;
            while let Some(pos) = rest.find("vec3(") {
                rest = &rest[pos + 5..];
                if let Some(end) = rest.find(')') {
                    let inside = &rest[..end];
                    let parts: Vec<f32> = inside
                        .split(',')
                        .filter_map(|p| p.trim().parse::<f32>().ok())
                        .collect();
                    if parts.len() == 3 {
                        assert!(
                            !is_forbidden_ui_color(parts[0], parts[1], parts[2]),
                            "voxel_render.wgsl {fn_name}: forbidden vec3({inside})"
                        );
                    }
                }
            }
        }

        let mc = include_str!("../marching_cubes.rs");
        let start = mc.find("fn op_color").unwrap();
        let block = &mc[start..start + 900.min(mc.len() - start)];
        let mut rest = block;
        while let Some(pos) = rest.find("vec3<f32>(") {
            rest = &rest[pos + "vec3<f32>(".len()..];
            if let Some(end) = rest.find(')') {
                let inside = &rest[..end];
                let parts: Vec<f32> = inside
                    .split(',')
                    .filter_map(|p| p.trim().parse::<f32>().ok())
                    .collect();
                if parts.len() == 3 {
                    assert!(
                        !is_forbidden_ui_color(parts[0], parts[1], parts[2]),
                        "marching_cubes.rs fn op_color: forbidden vec3<f32>({inside})"
                    );
                }
            }
        }
    }
}
