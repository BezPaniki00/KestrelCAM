//! Built-in CNC single-line and outlined vector font engine with Text-on-Arc support (Etap E8).

use super::{distance, BooleanOp, Path2, Point2, Region2, VectorEntity};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TextStyle {
    /// Open/closed single-line centerline strokes (ideal for engraving / quick etching).
    SingleLine,
    /// Closed outer contours with inner holes via exact boolean union of stroked capsules
    /// (ideal for `Outline V-Carve`, `2D Pocket`, `2D Profile`).
    Outlined { stroke_width_mm: f64 },
}

impl Default for TextStyle {
    fn default() -> Self {
        Self::SingleLine
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextOnArc {
    pub center: Point2,
    pub radius_mm: f64,
    /// Starting angle on circle in degrees (`90°` = top 12 o'clock).
    pub start_angle_deg: f64,
    pub clockwise: bool,
    /// When `true`, glyphs on the lower half are flipped right-side up.
    pub invert_bottom: bool,
}

impl Default for TextOnArc {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            radius_mm: 40.0,
            start_angle_deg: 90.0,
            clockwise: true,
            invert_bottom: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextOptions {
    pub text: String,
    pub origin: Point2,
    pub height_mm: f64,
    pub letter_spacing: f64,
    pub line_spacing: f64,
    pub align: TextAlign,
    pub style: TextStyle,
    pub arc: Option<TextOnArc>,
}

impl Default for TextOptions {
    fn default() -> Self {
        Self {
            text: "OpenMill".into(),
            origin: [0.0, 0.0],
            height_mm: 12.0,
            letter_spacing: 0.22,
            line_spacing: 1.45,
            align: TextAlign::Left,
            style: TextStyle::SingleLine,
            arc: None,
        }
    }
}

struct Glyph {
    advance: f64,
    strokes: &'static [&'static [(f64, f64)]],
}

const fn g(advance: f64, strokes: &'static [&'static [(f64, f64)]]) -> Glyph {
    Glyph { advance, strokes }
}

fn glyph_for(ch: char) -> Glyph {
    known_glyph(ch).unwrap_or_else(|| g(0.54, &[&[(0.06, 0.0), (0.06, 1.0), (0.48, 1.0), (0.48, 0.0), (0.06, 0.0)]]))
}

fn known_glyph(ch: char) -> Option<Glyph> {
    Some(match ch {
        ' ' => g(0.45, &[]),
        'A' => g(0.68, &[&[(0.0, 0.0), (0.34, 1.0), (0.68, 0.0)], &[(0.12, 0.36), (0.56, 0.36)]]),
        'Ą' => g(
            0.68,
            &[
                &[(0.0, 0.0), (0.34, 1.0), (0.68, 0.0)],
                &[(0.12, 0.36), (0.56, 0.36)],
                &[(0.60, 0.0), (0.55, -0.14), (0.67, -0.22)],
            ],
        ),
        'B' => g(
            0.62,
            &[
                &[(0.0, 0.0), (0.0, 1.0), (0.42, 1.0), (0.56, 0.88), (0.56, 0.64), (0.42, 0.52), (0.0, 0.52)],
                &[(0.42, 0.52), (0.60, 0.40), (0.60, 0.14), (0.44, 0.0), (0.0, 0.0)],
            ],
        ),
        'C' => g(0.60, &[&[(0.58, 0.82), (0.44, 1.0), (0.20, 1.0), (0.04, 0.80), (0.04, 0.20), (0.20, 0.0), (0.44, 0.0), (0.58, 0.18)]]),
        'Ć' => g(
            0.60,
            &[
                &[(0.58, 0.82), (0.44, 1.0), (0.20, 1.0), (0.04, 0.80), (0.04, 0.20), (0.20, 0.0), (0.44, 0.0), (0.58, 0.18)],
                &[(0.28, 1.12), (0.42, 1.24)],
            ],
        ),
        'D' => g(0.62, &[&[(0.0, 0.0), (0.0, 1.0), (0.38, 1.0), (0.58, 0.80), (0.58, 0.20), (0.38, 0.0), (0.0, 0.0)]]),
        'E' => g(0.56, &[&[(0.54, 1.0), (0.0, 1.0), (0.0, 0.0), (0.54, 0.0)], &[(0.0, 0.52), (0.42, 0.52)]]),
        'Ę' => g(
            0.56,
            &[
                &[(0.54, 1.0), (0.0, 1.0), (0.0, 0.0), (0.54, 0.0)],
                &[(0.0, 0.52), (0.42, 0.52)],
                &[(0.42, 0.0), (0.36, -0.14), (0.48, -0.22)],
            ],
        ),
        'F' => g(0.54, &[&[(0.52, 1.0), (0.0, 1.0), (0.0, 0.0)], &[(0.0, 0.52), (0.40, 0.52)]]),
        'G' => g(0.62, &[&[(0.58, 0.82), (0.44, 1.0), (0.20, 1.0), (0.04, 0.80), (0.04, 0.20), (0.20, 0.0), (0.46, 0.0), (0.58, 0.16), (0.58, 0.48), (0.36, 0.48)]]),
        'H' => g(0.62, &[&[(0.0, 0.0), (0.0, 1.0)], &[(0.60, 0.0), (0.60, 1.0)], &[(0.0, 0.52), (0.60, 0.52)]]),
        'I' => g(0.32, &[&[(0.16, 0.0), (0.16, 1.0)], &[(0.04, 1.0), (0.28, 1.0)], &[(0.04, 0.0), (0.28, 0.0)]]),
        'J' => g(0.52, &[&[(0.48, 1.0), (0.48, 0.22), (0.34, 0.0), (0.16, 0.0), (0.04, 0.16)]]),
        'K' => g(0.60, &[&[(0.0, 0.0), (0.0, 1.0)], &[(0.56, 1.0), (0.0, 0.46), (0.58, 0.0)]]),
        'L' => g(0.54, &[&[(0.0, 1.0), (0.0, 0.0), (0.52, 0.0)]]),
        'Ł' => g(0.54, &[&[(0.0, 1.0), (0.0, 0.0), (0.52, 0.0)], &[(-0.08, 0.44), (0.24, 0.62)]]),
        'M' => g(0.74, &[&[(0.0, 0.0), (0.0, 1.0), (0.36, 0.34), (0.72, 1.0), (0.72, 0.0)]]),
        'N' => g(0.62, &[&[(0.0, 0.0), (0.0, 1.0), (0.60, 0.0), (0.60, 1.0)]]),
        'Ń' => g(0.62, &[&[(0.0, 0.0), (0.0, 1.0), (0.60, 0.0), (0.60, 1.0)], &[(0.26, 1.12), (0.40, 1.24)]]),
        'O' => g(0.64, &[&[(0.20, 1.0), (0.44, 1.0), (0.60, 0.80), (0.60, 0.20), (0.44, 0.0), (0.20, 0.0), (0.04, 0.20), (0.04, 0.80), (0.20, 1.0)]]),
        'Ó' => g(
            0.64,
            &[
                &[(0.20, 1.0), (0.44, 1.0), (0.60, 0.80), (0.60, 0.20), (0.44, 0.0), (0.20, 0.0), (0.04, 0.20), (0.04, 0.80), (0.20, 1.0)],
                &[(0.28, 1.12), (0.42, 1.24)],
            ],
        ),
        'P' => g(0.58, &[&[(0.0, 0.0), (0.0, 1.0), (0.40, 1.0), (0.56, 0.86), (0.56, 0.62), (0.40, 0.48), (0.0, 0.48)]]),
        'Q' => g(
            0.64,
            &[
                &[(0.20, 1.0), (0.44, 1.0), (0.60, 0.80), (0.60, 0.20), (0.44, 0.0), (0.20, 0.0), (0.04, 0.20), (0.04, 0.80), (0.20, 1.0)],
                &[(0.38, 0.22), (0.64, -0.06)],
            ],
        ),
        'R' => g(
            0.60,
            &[
                &[(0.0, 0.0), (0.0, 1.0), (0.40, 1.0), (0.56, 0.86), (0.56, 0.62), (0.40, 0.48), (0.0, 0.48)],
                &[(0.32, 0.48), (0.58, 0.0)],
            ],
        ),
        'S' => g(0.58, &[&[(0.54, 0.84), (0.40, 1.0), (0.16, 1.0), (0.04, 0.84), (0.04, 0.64), (0.18, 0.52), (0.42, 0.48), (0.56, 0.34), (0.56, 0.14), (0.42, 0.0), (0.16, 0.0), (0.02, 0.16)]]),
        'Ś' => g(
            0.58,
            &[
                &[(0.54, 0.84), (0.40, 1.0), (0.16, 1.0), (0.04, 0.84), (0.04, 0.64), (0.18, 0.52), (0.42, 0.48), (0.56, 0.34), (0.56, 0.14), (0.42, 0.0), (0.16, 0.0), (0.02, 0.16)],
                &[(0.26, 1.12), (0.40, 1.24)],
            ],
        ),
        'T' => g(0.58, &[&[(0.0, 1.0), (0.58, 1.0)], &[(0.29, 1.0), (0.29, 0.0)]]),
        'U' => g(0.62, &[&[(0.02, 1.0), (0.02, 0.22), (0.18, 0.0), (0.44, 0.0), (0.60, 0.22), (0.60, 1.0)]]),
        'V' => g(0.62, &[&[(0.0, 1.0), (0.31, 0.0), (0.62, 1.0)]]),
        'W' => g(0.80, &[&[(0.0, 1.0), (0.20, 0.0), (0.40, 0.62), (0.60, 0.0), (0.80, 1.0)]]),
        'X' => g(0.60, &[&[(0.0, 1.0), (0.58, 0.0)], &[(0.58, 1.0), (0.0, 0.0)]]),
        'Y' => g(0.60, &[&[(0.0, 1.0), (0.29, 0.48), (0.58, 1.0)], &[(0.29, 0.48), (0.29, 0.0)]]),
        'Z' => g(0.58, &[&[(0.0, 1.0), (0.56, 1.0), (0.0, 0.0), (0.56, 0.0)]]),
        'Ź' => g(0.58, &[&[(0.0, 1.0), (0.56, 1.0), (0.0, 0.0), (0.56, 0.0)], &[(0.24, 1.12), (0.38, 1.24)]]),
        'Ż' => g(0.58, &[&[(0.0, 1.0), (0.56, 1.0), (0.0, 0.0), (0.56, 0.0)], &[(0.26, 1.16), (0.32, 1.16)]]),

        'a' => g(0.54, &[&[(0.08, 0.56), (0.22, 0.68), (0.42, 0.68), (0.50, 0.54), (0.50, 0.0)], &[(0.50, 0.36), (0.16, 0.36), (0.04, 0.24), (0.04, 0.10), (0.16, 0.0), (0.38, 0.0), (0.50, 0.12)]]),
        'ą' => g(
            0.54,
            &[
                &[(0.08, 0.56), (0.22, 0.68), (0.42, 0.68), (0.50, 0.54), (0.50, 0.0)],
                &[(0.50, 0.36), (0.16, 0.36), (0.04, 0.24), (0.04, 0.10), (0.16, 0.0), (0.38, 0.0), (0.50, 0.12)],
                &[(0.48, 0.0), (0.42, -0.14), (0.54, -0.22)],
            ],
        ),
        'b' => g(0.54, &[&[(0.04, 1.0), (0.04, 0.0)], &[(0.04, 0.54), (0.20, 0.68), (0.40, 0.68), (0.52, 0.52), (0.52, 0.16), (0.40, 0.0), (0.20, 0.0), (0.04, 0.14)]]),
        'c' => g(0.50, &[&[(0.48, 0.54), (0.36, 0.68), (0.16, 0.68), (0.04, 0.52), (0.04, 0.16), (0.16, 0.0), (0.36, 0.0), (0.48, 0.14)]]),
        'ć' => g(
            0.50,
            &[
                &[(0.48, 0.54), (0.36, 0.68), (0.16, 0.68), (0.04, 0.52), (0.04, 0.16), (0.16, 0.0), (0.36, 0.0), (0.48, 0.14)],
                &[(0.22, 0.80), (0.36, 0.94)],
            ],
        ),
        'd' => g(0.54, &[&[(0.50, 1.0), (0.50, 0.0)], &[(0.50, 0.54), (0.36, 0.68), (0.16, 0.68), (0.04, 0.52), (0.04, 0.16), (0.16, 0.0), (0.36, 0.0), (0.50, 0.14)]]),
        'e' => g(0.52, &[&[(0.04, 0.36), (0.50, 0.36), (0.50, 0.52), (0.36, 0.68), (0.18, 0.68), (0.04, 0.52), (0.04, 0.16), (0.18, 0.0), (0.40, 0.0), (0.50, 0.12)]]),
        'ę' => g(
            0.52,
            &[
                &[(0.04, 0.36), (0.50, 0.36), (0.50, 0.52), (0.36, 0.68), (0.18, 0.68), (0.04, 0.52), (0.04, 0.16), (0.18, 0.0), (0.40, 0.0), (0.50, 0.12)],
                &[(0.38, 0.0), (0.32, -0.14), (0.44, -0.22)],
            ],
        ),
        'f' => g(0.38, &[&[(0.34, 0.94), (0.24, 1.0), (0.14, 0.90), (0.14, 0.0)], &[(0.04, 0.62), (0.32, 0.62)]]),
        'g' => g(0.54, &[&[(0.50, 0.68), (0.50, -0.18), (0.36, -0.28), (0.12, -0.28)], &[(0.50, 0.54), (0.36, 0.68), (0.16, 0.68), (0.04, 0.52), (0.04, 0.16), (0.16, 0.0), (0.36, 0.0), (0.50, 0.14)]]),
        'h' => g(0.54, &[&[(0.04, 1.0), (0.04, 0.0)], &[(0.04, 0.52), (0.20, 0.68), (0.38, 0.68), (0.50, 0.52), (0.50, 0.0)]]),
        'i' => g(0.24, &[&[(0.12, 0.0), (0.12, 0.66)], &[(0.12, 0.84), (0.12, 0.92)]]),
        'j' => g(0.28, &[&[(0.18, 0.66), (0.18, -0.18), (0.06, -0.28), (-0.02, -0.24)], &[(0.18, 0.84), (0.18, 0.92)]]),
        'k' => g(0.50, &[&[(0.04, 1.0), (0.04, 0.0)], &[(0.46, 0.68), (0.04, 0.30), (0.48, 0.0)]]),
        'l' => g(0.24, &[&[(0.12, 1.0), (0.12, 0.08), (0.20, 0.0)]]),
        'ł' => g(0.28, &[&[(0.14, 1.0), (0.14, 0.08), (0.22, 0.0)], &[(0.02, 0.44), (0.26, 0.62)]]),
        'm' => g(0.76, &[&[(0.04, 0.68), (0.04, 0.0)], &[(0.04, 0.52), (0.16, 0.68), (0.30, 0.68), (0.40, 0.52), (0.40, 0.0)], &[(0.40, 0.52), (0.52, 0.68), (0.64, 0.68), (0.74, 0.52), (0.74, 0.0)]]),
        'n' => g(0.54, &[&[(0.04, 0.68), (0.04, 0.0)], &[(0.04, 0.52), (0.18, 0.68), (0.38, 0.68), (0.50, 0.52), (0.50, 0.0)]]),
        'ń' => g(0.54, &[&[(0.04, 0.68), (0.04, 0.0)], &[(0.04, 0.52), (0.18, 0.68), (0.38, 0.68), (0.50, 0.52), (0.50, 0.0)], &[(0.22, 0.80), (0.36, 0.94)]]),
        'o' => g(0.54, &[&[(0.18, 0.68), (0.36, 0.68), (0.50, 0.52), (0.50, 0.16), (0.36, 0.0), (0.18, 0.0), (0.04, 0.16), (0.04, 0.52), (0.18, 0.68)]]),
        'ó' => g(0.54, &[&[(0.18, 0.68), (0.36, 0.68), (0.50, 0.52), (0.50, 0.16), (0.36, 0.0), (0.18, 0.0), (0.04, 0.16), (0.04, 0.52), (0.18, 0.68)], &[(0.22, 0.80), (0.36, 0.94)]]),
        'p' => g(0.54, &[&[(0.04, 0.68), (0.04, -0.28)], &[(0.04, 0.54), (0.18, 0.68), (0.38, 0.68), (0.50, 0.52), (0.50, 0.16), (0.38, 0.0), (0.18, 0.0), (0.04, 0.14)]]),
        'q' => g(0.54, &[&[(0.50, 0.68), (0.50, -0.28)], &[(0.50, 0.54), (0.36, 0.68), (0.16, 0.68), (0.04, 0.52), (0.04, 0.16), (0.16, 0.0), (0.36, 0.0), (0.50, 0.14)]]),
        'r' => g(0.42, &[&[(0.04, 0.68), (0.04, 0.0)], &[(0.04, 0.48), (0.18, 0.68), (0.34, 0.68), (0.40, 0.58)]]),
        's' => g(0.48, &[&[(0.44, 0.56), (0.34, 0.68), (0.14, 0.68), (0.04, 0.56), (0.06, 0.42), (0.42, 0.28), (0.44, 0.12), (0.32, 0.0), (0.12, 0.0), (0.02, 0.12)]]),
        'ś' => g(0.48, &[&[(0.44, 0.56), (0.34, 0.68), (0.14, 0.68), (0.04, 0.56), (0.06, 0.42), (0.42, 0.28), (0.44, 0.12), (0.32, 0.0), (0.12, 0.0), (0.02, 0.12)], &[(0.20, 0.80), (0.34, 0.94)]]),
        't' => g(0.36, &[&[(0.16, 0.94), (0.16, 0.10), (0.24, 0.0), (0.34, 0.02)], &[(0.04, 0.64), (0.32, 0.64)]]),
        'u' => g(0.54, &[&[(0.04, 0.68), (0.04, 0.14), (0.16, 0.0), (0.36, 0.0), (0.50, 0.14)], &[(0.50, 0.68), (0.50, 0.0)]]),
        'v' => g(0.50, &[&[(0.02, 0.68), (0.25, 0.0), (0.48, 0.68)]]),
        'w' => g(0.68, &[&[(0.02, 0.68), (0.18, 0.0), (0.34, 0.46), (0.50, 0.0), (0.66, 0.68)]]),
        'x' => g(0.48, &[&[(0.02, 0.68), (0.46, 0.0)], &[(0.46, 0.68), (0.02, 0.0)]]),
        'y' => g(0.50, &[&[(0.02, 0.68), (0.25, 0.0)], &[(0.48, 0.68), (0.20, -0.18), (0.08, -0.28)]]),
        'z' => g(0.48, &[&[(0.02, 0.68), (0.46, 0.68), (0.02, 0.0), (0.46, 0.0)]]),
        'ź' => g(0.48, &[&[(0.02, 0.68), (0.46, 0.68), (0.02, 0.0), (0.46, 0.0)], &[(0.20, 0.80), (0.34, 0.94)]]),
        'ż' => g(0.48, &[&[(0.02, 0.68), (0.46, 0.68), (0.02, 0.0), (0.46, 0.0)], &[(0.22, 0.86), (0.26, 0.86)]]),

        '0' => g(0.56, &[&[(0.18, 1.0), (0.38, 1.0), (0.52, 0.80), (0.52, 0.20), (0.38, 0.0), (0.18, 0.0), (0.04, 0.20), (0.04, 0.80), (0.18, 1.0)], &[(0.08, 0.16), (0.48, 0.84)]]),
        '1' => g(0.44, &[&[(0.08, 0.80), (0.26, 1.0), (0.26, 0.0)], &[(0.10, 0.0), (0.40, 0.0)]]),
        '2' => g(0.56, &[&[(0.04, 0.80), (0.18, 1.0), (0.40, 1.0), (0.52, 0.82), (0.52, 0.62), (0.04, 0.0), (0.54, 0.0)]]),
        '3' => g(0.56, &[&[(0.06, 0.84), (0.20, 1.0), (0.40, 1.0), (0.52, 0.82), (0.52, 0.64), (0.36, 0.52), (0.22, 0.52)], &[(0.36, 0.52), (0.54, 0.38), (0.54, 0.16), (0.40, 0.0), (0.18, 0.0), (0.04, 0.16)]]),
        '4' => g(0.58, &[&[(0.42, 0.0), (0.42, 1.0), (0.02, 0.30), (0.56, 0.30)]]),
        '5' => g(0.56, &[&[(0.50, 1.0), (0.08, 1.0), (0.06, 0.54), (0.38, 0.58), (0.52, 0.42), (0.52, 0.16), (0.38, 0.0), (0.16, 0.0), (0.04, 0.14)]]),
        '6' => g(0.56, &[&[(0.48, 0.86), (0.34, 1.0), (0.18, 1.0), (0.04, 0.76), (0.04, 0.20), (0.18, 0.0), (0.38, 0.0), (0.52, 0.16), (0.52, 0.38), (0.38, 0.52), (0.16, 0.52), (0.04, 0.38)]]),
        '7' => g(0.54, &[&[(0.02, 1.0), (0.52, 1.0), (0.18, 0.0)]]),
        '8' => g(0.56, &[&[(0.18, 0.52), (0.06, 0.66), (0.06, 0.86), (0.18, 1.0), (0.38, 1.0), (0.50, 0.86), (0.50, 0.66), (0.38, 0.52), (0.18, 0.52), (0.04, 0.36), (0.04, 0.16), (0.18, 0.0), (0.38, 0.0), (0.52, 0.16), (0.52, 0.36), (0.38, 0.52)]]),
        '9' => g(0.56, &[&[(0.08, 0.14), (0.20, 0.0), (0.38, 0.0), (0.52, 0.24), (0.52, 0.80), (0.38, 1.0), (0.18, 1.0), (0.04, 0.84), (0.04, 0.62), (0.18, 0.48), (0.38, 0.48), (0.52, 0.62)]]),

        '.' => g(0.22, &[&[(0.08, 0.0), (0.14, 0.0), (0.14, 0.08), (0.08, 0.08), (0.08, 0.0)]]),
        ',' => g(0.24, &[&[(0.14, 0.08), (0.14, -0.02), (0.06, -0.14)]]),
        ':' => g(0.22, &[&[(0.08, 0.0), (0.14, 0.0), (0.14, 0.08), (0.08, 0.08), (0.08, 0.0)], &[(0.08, 0.52), (0.14, 0.52), (0.14, 0.60), (0.08, 0.60), (0.08, 0.52)]]),
        ';' => g(0.24, &[&[(0.14, 0.08), (0.14, -0.02), (0.06, -0.14)], &[(0.10, 0.52), (0.16, 0.52), (0.16, 0.60), (0.10, 0.60), (0.10, 0.52)]]),
        '!' => g(0.24, &[&[(0.12, 1.0), (0.12, 0.24)], &[(0.10, 0.0), (0.14, 0.0), (0.14, 0.08), (0.10, 0.08), (0.10, 0.0)]]),
        '?' => g(0.52, &[&[(0.06, 0.82), (0.18, 1.0), (0.36, 1.0), (0.48, 0.84), (0.48, 0.64), (0.26, 0.44), (0.26, 0.24)], &[(0.24, 0.0), (0.28, 0.0), (0.28, 0.08), (0.24, 0.08), (0.24, 0.0)]]),
        '-' => g(0.42, &[&[(0.06, 0.46), (0.36, 0.46)]]),
        '+' => g(0.52, &[&[(0.06, 0.46), (0.46, 0.46)], &[(0.26, 0.22), (0.26, 0.70)]]),
        '*' => g(0.48, &[&[(0.24, 0.28), (0.24, 0.76)], &[(0.04, 0.64), (0.44, 0.40)], &[(0.04, 0.40), (0.44, 0.64)]]),
        '/' => g(0.46, &[&[(0.04, 0.0), (0.42, 1.0)]]),
        '=' => g(0.52, &[&[(0.06, 0.60), (0.46, 0.60)], &[(0.06, 0.34), (0.46, 0.34)]]),
        '(' => g(0.32, &[&[(0.26, 1.06), (0.10, 0.74), (0.10, 0.24), (0.26, -0.10)]]),
        ')' => g(0.32, &[&[(0.06, 1.06), (0.22, 0.74), (0.22, 0.24), (0.06, -0.10)]]),
        '[' => g(0.32, &[&[(0.26, 1.04), (0.08, 1.04), (0.08, -0.08), (0.26, -0.08)]]),
        ']' => g(0.32, &[&[(0.06, 1.04), (0.24, 1.04), (0.24, -0.08), (0.06, -0.08)]]),
        '_' => g(0.54, &[&[(0.0, -0.08), (0.54, -0.08)]]),
        '\'' => g(0.22, &[&[(0.11, 1.0), (0.11, 0.74)]]),
        '"' => g(0.34, &[&[(0.10, 1.0), (0.10, 0.74)], &[(0.24, 1.0), (0.24, 0.74)]]),
        '°' => g(0.36, &[&[(0.18, 1.0), (0.28, 0.90), (0.18, 0.80), (0.08, 0.90), (0.18, 1.0)]]),
        _ => return None,
    })
}

pub(super) fn builtin_advance(ch: char) -> Result<f64> {
    known_glyph(ch).map(|g|g.advance)
        .ok_or_else(||anyhow::anyhow!("Brak znaku „{ch}” w foncie wbudowanym. Wybierz inny font."))
}

fn measure_line_width(line: &str, height_mm: f64, letter_spacing: f64) -> f64 {
    let mut x = 0.0;
    let mut prev = false;
    for ch in line.chars() {
        if prev {
            x += letter_spacing * height_mm;
        }
        x += glyph_for(ch).advance * height_mm;
        prev = true;
    }
    x
}

fn map_point(
    local_x: f64,
    local_y: f64,
    line_y: f64,
    opts: &TextOptions,
) -> Point2 {
    if let Some(arc) = opts.arc {
        let dir = if arc.clockwise { -1.0 } else { 1.0 };
        let theta = arc.start_angle_deg.to_radians() + dir * (local_x / arc.radius_mm);
        let r = if arc.clockwise {
            arc.radius_mm + line_y + local_y
        } else {
            arc.radius_mm - line_y - local_y
        };
        [arc.center[0] + r * theta.cos(), arc.center[1] + r * theta.sin()]
    } else {
        [opts.origin[0] + local_x, opts.origin[1] + line_y + local_y]
    }
}

fn segment_capsule(a: Point2, b: Point2, radius: f64, tol: f64) -> Result<Vec<Point2>> {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.hypot(dy);
    let angle_err = (2.0 * tol / radius.max(1e-6)).clamp(1e-4, 0.5);
    let step_angle = 2.0 * (1.0 - angle_err).acos().max(0.05);
    let n_arc = (PI / step_angle).ceil().clamp(6.0, 24.0) as usize;
    let mut ring = Vec::with_capacity(n_arc * 2 + 2);
    if len < 1e-9 {
        let n_circle = (n_arc * 2).max(12);
        for i in 0..n_circle {
            let theta = (i as f64 / n_circle as f64) * 2.0 * PI;
            ring.push([a[0] + radius * theta.cos(), a[1] + radius * theta.sin()]);
        }
        return Ok(ring);
    }
    let base_angle = dy.atan2(dx);
    // Semicircle around `b`: [base_angle - pi/2, base_angle + pi/2]
    for i in 0..=n_arc {
        let t = i as f64 / n_arc as f64;
        let theta = base_angle - PI * 0.5 + PI * t;
        ring.push([b[0] + radius * theta.cos(), b[1] + radius * theta.sin()]);
    }
    // Semicircle around `a`: [base_angle + pi/2, base_angle + 3*pi/2]
    for i in 0..=n_arc {
        let t = i as f64 / n_arc as f64;
        let theta = base_angle + PI * 0.5 + PI * t;
        ring.push([a[0] + radius * theta.cos(), a[1] + radius * theta.sin()]);
    }
    Ok(ring)
}

fn stroke_to_region(strokes: &[Vec<Point2>], stroke_width_mm: f64, tol: f64) -> Result<Option<Region2>> {
    let radius = stroke_width_mm * 0.5;
    let mut union: Option<Region2> = None;
    for pts in strokes {
        if pts.is_empty() {
            continue;
        }
        let seg_count = pts.len().saturating_sub(1).max(1);
        for s in 0..seg_count {
            let a = pts[s];
            let b = if pts.len() > 1 { pts[s + 1] } else { a };
            if pts.len() > 1 && distance(a, b) < 1e-7 && seg_count > 1 {
                continue;
            }
            let cap = segment_capsule(a, b, radius, tol)?;
            let r = Region2::new(vec![cap], tol)?;
            union = Some(match union {
                None => r,
                Some(acc) => acc.boolean(&r, BooleanOp::Union)?,
            });
        }
    }
    Ok(union)
}

/// Lay out vector text into [`Path2`] geometry according to [`TextOptions`].
pub fn layout_text_paths(opts: &TextOptions, tolerance_mm: f64) -> Result<Vec<Path2>> {
    ensure!(
        opts.text.chars().any(|c| !c.is_whitespace()),
        "Text cannot be empty"
    );
    ensure!(
        opts.origin.iter().all(|v| v.is_finite() && v.abs() <= 1e7),
        "Text origin must be finite"
    );
    ensure!(
        opts.height_mm.is_finite() && opts.height_mm > 0.05 && opts.height_mm <= 10_000.0,
        "Text height must be positive and finite"
    );
    ensure!(
        opts.letter_spacing.is_finite() && opts.letter_spacing >= -0.2 && opts.letter_spacing <= 10.0,
        "Invalid letter spacing"
    );
    ensure!(
        opts.line_spacing.is_finite() && opts.line_spacing >= 0.8 && opts.line_spacing <= 10.0,
        "Invalid line spacing"
    );
    ensure!(
        tolerance_mm.is_finite() && tolerance_mm >= 1e-5,
        "Text flattening tolerance must be at least 0.00001 mm"
    );
    if let TextStyle::Outlined { stroke_width_mm } = opts.style {
        ensure!(
            stroke_width_mm.is_finite() && stroke_width_mm > 0.01 && stroke_width_mm <= opts.height_mm,
            "Outlined text stroke width must be within (0.01, height_mm]"
        );
    }
    if let Some(arc) = opts.arc {
        ensure!(
            arc.center.iter().all(|v| v.is_finite() && v.abs() <= 1e7)
                && arc.radius_mm.is_finite()
                && arc.radius_mm > 0.5
                && arc.start_angle_deg.is_finite(),
            "Invalid text-on-arc parameters"
        );
    }

    let mut out = Vec::new();
    let lines: Vec<&str> = opts.text.lines().collect();

    for (line_idx, line) in lines.iter().enumerate() {
        let line_w = measure_line_width(line, opts.height_mm, opts.letter_spacing);
        let x_start = match opts.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => -0.5 * line_w,
            TextAlign::Right => -line_w,
        };
        let line_y = -(line_idx as f64) * opts.line_spacing * opts.height_mm;
        let mut cursor_x = x_start;

        for ch in line.chars() {
            let glyph = glyph_for(ch);
            if glyph.strokes.is_empty() {
                cursor_x += (glyph.advance + opts.letter_spacing) * opts.height_mm;
                continue;
            }

            let mut mapped_strokes = Vec::with_capacity(glyph.strokes.len());
            for stroke in glyph.strokes {
                let mut pts = Vec::with_capacity(stroke.len());
                for &(gx, gy) in *stroke {
                    let (lx, ly) = if opts.arc.is_some_and(|a| a.invert_bottom) {
                        (
                            cursor_x + (glyph.advance - gx) * opts.height_mm,
                            (1.0 - gy) * opts.height_mm,
                        )
                    } else {
                        (cursor_x + gx * opts.height_mm, gy * opts.height_mm)
                    };
                    pts.push(map_point(lx, ly, line_y, opts));
                }
                mapped_strokes.push(pts);
            }

            match opts.style {
                TextStyle::SingleLine => {
                    for mut pts in mapped_strokes {
                        let closed = pts.len() >= 3 && distance(pts[0], *pts.last().unwrap()) < 1e-6;
                        if closed {
                            pts.pop();
                        }
                        if pts.len() >= 2 {
                            out.push(Path2::polyline(pts, closed)?);
                        }
                    }
                }
                TextStyle::Outlined { stroke_width_mm } => {
                    if let Some(region) = stroke_to_region(&mapped_strokes, stroke_width_mm, tolerance_mm)? {
                        for ring in region.rings {
                            out.push(Path2::polyline(ring, true)?);
                        }
                    }
                }
            }

            cursor_x += (glyph.advance + opts.letter_spacing) * opts.height_mm;
        }
    }

    if out.is_empty() {
        bail!("Text produced no drawable geometry");
    }
    Ok(out)
}

/// Lay out text directly into a [`VectorEntity`] ready for a [`VectorDocument`](super::VectorDocument).
pub fn create_text_entity(
    opts: &TextOptions,
    layer_id: &str,
    tolerance_mm: f64,
) -> Result<VectorEntity> {
    let paths = layout_text_paths(opts, tolerance_mm)?;
    Ok(VectorEntity {
        id: crate::job::new_entity_id(),
        name: format!("Text: {}", opts.text.trim()),
        layer_id: layer_id.to_string(),
        paths,
        transform: Default::default(),
        revision: 0,
        fill_rule: Default::default(),
        source_image_id: None,
        source_trace: None,
        source_text: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        kinematics::default_machines::default_trunnion_config,
        strategies::{OutlineVCarve, OutlineVCarveParams},
        Tool, ToolShape, ToolpathStrategy, WorkpieceModel,
    };

    fn vbit_tool() -> Tool {
        let mut t = Tool::flat_end(1, "60deg V", 12.0, 20.0);
        t.shape = ToolShape::ChamferMill {
            diameter: 12.0,
            tip_diameter: 0.0,
            taper_angle: 60.0,
            flute_length: 20.0,
        };
        t
    }

    #[test]
    fn single_line_text_supports_ascii_and_polish_diacritics() {
        let opts = TextOptions {
            text: "Zażółć 12!".into(),
            origin: [10.0, 20.0],
            height_mm: 15.0,
            style: TextStyle::SingleLine,
            ..Default::default()
        };
        let paths = layout_text_paths(&opts, 0.02).unwrap();
        assert!(paths.len() >= 10);
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        for p in &paths {
            let pts = p.flatten(0.02, Default::default()).unwrap();
            for pt in pts {
                min_x = min_x.min(pt[0]);
                min_y = min_y.min(pt[1]);
            }
        }
        assert!(min_x >= 9.9 && min_y >= 15.0);
    }

    #[test]
    fn outlined_text_preserves_holes_in_letter_o_and_a_for_vcarve() {
        let opts = TextOptions {
            text: "OA".into(),
            origin: [0.0, 0.0],
            height_mm: 24.0,
            style: TextStyle::Outlined {
                stroke_width_mm: 2.8,
            },
            ..Default::default()
        };
        let paths = layout_text_paths(&opts, 0.02).unwrap();
        assert_eq!(paths.len(), 4, "O and A each produce 1 outer + 1 hole contour");
        let rings: Vec<_> = paths
            .iter()
            .map(|p| p.flatten(0.02, Default::default()).unwrap())
            .collect();
        let region = Region2::new(rings, 0.02).unwrap();
        assert_eq!(region.rings.len(), 4);
        assert!(region.area() > 0.0);

        let tool = vbit_tool();
        let model = WorkpieceModel::with_uniform_stock(
            parry3d::shape::TriMesh::new(
                vec![
                    nalgebra::Point3::new(-10.0, -10.0, 0.0),
                    nalgebra::Point3::new(60.0, -10.0, 0.0),
                    nalgebra::Point3::new(60.0, 40.0, 0.0),
                ],
                vec![[0, 1, 2]],
            ),
            5.0,
        );
        let machine = default_trunnion_config();
        let tp = OutlineVCarve { region }
            .generate(&model, &tool, &machine, &OutlineVCarveParams::default())
            .unwrap();
        assert!(!tp.is_empty());
        let total_pts: usize = tp.iter().map(|t| t.points.len()).sum();
        assert!(total_pts > 20, "expected >20 V-carve points across branches, got {total_pts}");
    }

    #[test]
    fn text_on_arc_places_glyphs_around_requested_radius() {
        let opts = TextOptions {
            text: "ABCD".into(),
            origin: [0.0, 0.0],
            height_mm: 8.0,
            align: TextAlign::Center,
            style: TextStyle::SingleLine,
            arc: Some(TextOnArc {
                center: [50.0, 50.0],
                radius_mm: 30.0,
                start_angle_deg: 90.0,
                clockwise: true,
                invert_bottom: false,
            }),
            ..Default::default()
        };
        let paths = layout_text_paths(&opts, 0.02).unwrap();
        for p in &paths {
            let pts = p.flatten(0.02, Default::default()).unwrap();
            for pt in pts {
                let r = (pt[0] - 50.0).hypot(pt[1] - 50.0);
                assert!(
                    (29.0..=39.0).contains(&r),
                    "expected radial distance near [30, 38], got {r:.3}"
                );
            }
        }
    }
}
