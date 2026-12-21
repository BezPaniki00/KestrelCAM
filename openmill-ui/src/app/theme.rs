//! Studio visual theme ("Industrial Graphite, Safety Orange & Warm Yellow"),
//! card helpers, and live Polish / English UI localization (`Lang`).
//!
//! Strictly avoids purple/violet and teal/mint/cyan accents: uses industrial
//! charcoal graphite surfaces, safety orange primary actions, warm amber/yellow
//! highlights, and neutral slate borders.

use eframe::egui::{self, Color32, FontId, Rounding, Stroke, TextStyle, Vec2};

pub const BG_VIEWPORT: Color32 = Color32::from_rgb(20, 22, 26); // #14161A
pub const BG_PANEL: Color32 = Color32::from_rgb(28, 31, 36); // #1C1F24
pub const BG_CARD: Color32 = Color32::from_rgb(36, 40, 47); // #24282F
pub const BG_ELEVATED: Color32 = Color32::from_rgb(46, 51, 60); // #2E333C
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(62, 68, 79); // #3E444F

pub const ACCENT_ORANGE: Color32 = Color32::from_rgb(249, 115, 22); // #F97316
pub const ACCENT_ORANGE_HOVER: Color32 = Color32::from_rgb(251, 146, 60); // #FB923C
pub const ACCENT_ORANGE_DEEP: Color32 = Color32::from_rgb(194, 65, 12); // #C2410C
pub const ACCENT_YELLOW: Color32 = Color32::from_rgb(250, 204, 21); // #FACC15
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11); // #F59E0B
pub const ACCENT_DANGER: Color32 = Color32::from_rgb(239, 68, 68); // #EF4444

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(243, 244, 246); // #F3F4F6
pub const TEXT_MUTED: Color32 = Color32::from_rgb(156, 163, 175); // #9CA3AF
pub const INK_DARK: Color32 = Color32::from_rgb(18, 20, 24); // #121418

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
    Beginner,
    Advanced,
    Expert,
}

impl UiMode {
    pub(super) const ALL: [Self; 3] = [Self::Beginner, Self::Advanced, Self::Expert];

    pub(super) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Beginner => tr(lang, "Początkujący", "Beginner"),
            Self::Advanced => tr(lang, "Zaawansowany", "Advanced"),
            Self::Expert => tr(lang, "Ekspert", "Expert"),
        }
    }

    pub(super) fn description(self, lang: Lang) -> &'static str {
        match self {
            Self::Beginner => tr(lang, "Podstawowe narzędzia i automatyczne ustawienia", "Common tools and automatic settings"),
            Self::Advanced => tr(lang, "Ręczna korekta i dodatkowe operacje", "Manual adjustments and additional operations"),
            Self::Expert => tr(lang, "Pełny zestaw opcji i strategii CAM", "Full controls and CAM strategy list"),
        }
    }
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
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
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

    vis.window_rounding = Rounding::same(8.0);
    vis.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    vis.menu_rounding = Rounding::same(6.0);
    vis.popup_shadow = egui::Shadow {
        offset: [0.0, 6.0].into(),
        blur: 16.0,
        spread: 0.0,
        color: Color32::from_black_alpha(150),
    };

    vis.selection.bg_fill = Color32::from_rgb(89, 54, 35);
    vis.selection.stroke = Stroke::new(1.2_f32, TEXT_PRIMARY);
    vis.hyperlink_color = ACCENT_ORANGE_HOVER;
    vis.warn_fg_color = ACCENT_YELLOW;
    vis.error_fg_color = ACCENT_DANGER;

    vis.widgets.noninteractive.bg_fill = BG_CARD;
    vis.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    vis.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    vis.widgets.noninteractive.rounding = Rounding::same(5.0);

    vis.widgets.inactive.bg_fill = BG_ELEVATED;
    vis.widgets.inactive.weak_bg_fill = BG_CARD;
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    vis.widgets.inactive.rounding = Rounding::same(5.0);

    vis.widgets.hovered.bg_fill = Color32::from_rgb(56, 62, 74);
    vis.widgets.hovered.weak_bg_fill = Color32::from_rgb(48, 53, 63);
    vis.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, ACCENT_ORANGE_HOVER);
    vis.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, TEXT_PRIMARY);
    vis.widgets.hovered.rounding = Rounding::same(5.0);

    vis.widgets.active.bg_fill = ACCENT_ORANGE_DEEP;
    vis.widgets.active.weak_bg_fill = ACCENT_ORANGE_DEEP;
    vis.widgets.active.bg_stroke = Stroke::new(1.5_f32, ACCENT_YELLOW);
    vis.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    vis.widgets.active.rounding = Rounding::same(5.0);

    vis.widgets.open.bg_fill = BG_ELEVATED;
    vis.widgets.open.bg_stroke = Stroke::new(1.2_f32, ACCENT_ORANGE);
    vis.widgets.open.rounding = Rounding::same(5.0);

    style.visuals = vis;
    ctx.set_style_of(egui::Theme::Dark, style);
}

/// Framed card surface for grouped controls.
pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
}

/// Translucent floating HUD panel over 3D viewport.
pub fn hud_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(24, 27, 32, 232))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
}

/// Primary safety-orange action button.
pub fn primary_button<'a>(text: impl Into<egui::WidgetText>) -> egui::Button<'a> {
    egui::Button::new(text.into().color(INK_DARK).strong())
        .fill(ACCENT_ORANGE)
        .stroke(Stroke::new(1.0_f32, ACCENT_ORANGE_HOVER))
        .rounding(Rounding::same(5.0))
}

/// Secondary highlighted warm-yellow action button.
pub fn gold_button<'a>(text: impl Into<egui::WidgetText>) -> egui::Button<'a> {
    egui::Button::new(text.into().color(INK_DARK).strong())
        .fill(ACCENT_YELLOW)
        .stroke(Stroke::new(1.0_f32, ACCENT_AMBER))
        .rounding(Rounding::same(5.0))
}
