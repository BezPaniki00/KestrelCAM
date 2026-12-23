//! Built-in CNC project templates and parametric vector clipart library (E8.4).
//! Every clipart produces clean closed `Path2` contours verified against `Region2`.

use crate::geometry2d::{Path2, Point2, VectorLayer};
use crate::job::{Job, StockDef};
use crate::tool::{Tool, ToolShape};
use anyhow::{bail, ensure, Result};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipartItem {
    pub id: &'static str,
    pub name_pl: &'static str,
    pub name_en: &'static str,
    pub category_pl: &'static str,
    pub category_en: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectTemplate {
    pub id: &'static str,
    pub name_pl: &'static str,
    pub name_en: &'static str,
    pub description_pl: &'static str,
    pub description_en: &'static str,
}

const CLIPARTS: &[ClipartItem] = &[
    ClipartItem {
        id: "star_5",
        name_pl: "Gwiazda 5-ramienna",
        name_en: "5-Point Star",
        category_pl: "Symbole",
        category_en: "Symbols",
    },
    ClipartItem {
        id: "shield",
        name_pl: "Herb / tarcza",
        name_en: "Shield",
        category_pl: "Ramki",
        category_en: "Frames",
    },
    ClipartItem {
        id: "badge_frame",
        name_pl: "Ramka tabliczki",
        name_en: "Plaque Frame",
        category_pl: "Ramki",
        category_en: "Frames",
    },
    ClipartItem {
        id: "gear_12",
        name_pl: "Koło zębate 12Z",
        name_en: "12-Tooth Gear",
        category_pl: "Techniczne",
        category_en: "Mechanical",
    },
    ClipartItem {
        id: "arrow_sign",
        name_pl: "Strzałka",
        name_en: "Sign Arrow",
        category_pl: "Symbole",
        category_en: "Symbols",
    },
    ClipartItem {
        id: "keyhole_slot",
        name_pl: "Wieszak kluczowy",
        name_en: "Keyhole Slot",
        category_pl: "Techniczne",
        category_en: "Mechanical",
    },
    ClipartItem {
        id: "heart",
        name_pl: "Serce",
        name_en: "Heart",
        category_pl: "Symbole",
        category_en: "Symbols",
    },
    ClipartItem {
        id: "corner_rosette",
        name_pl: "Rozeta 8-ramienna",
        name_en: "8-Petal Rosette",
        category_pl: "Ozdoby",
        category_en: "Ornaments",
    },
];

const TEMPLATES: &[ProjectTemplate] = &[
    ProjectTemplate {
        id: "signboard_vcarve",
        name_pl: "Tabliczka V-Carve (300×150×18)",
        name_en: "V-Carve Signboard (300×150×18)",
        description_pl: "Deska z ramką ozdobną, warstwami Ramka/Napis oraz frezem V90 i płaskim Ø6.",
        description_en: "Sign blank with plaque frame, Frame/Text layers, V90 and Ø6 flat starter tools.",
    },
    ProjectTemplate {
        id: "coaster_set",
        name_pl: "Podkładka okrągła (100×100×10)",
        name_en: "Round Coaster (100×100×10)",
        description_pl: "Zewnętrzny okrąg Ø90 mm i kieszeń wewnętrzna Ø78 mm na osobnych warstwach.",
        description_en: "Outer Ø90 mm profile and inner Ø78 mm pocket on separate layers.",
    },
    ProjectTemplate {
        id: "inlay_blank",
        name_pl: "Intarsja / Inlay (120×120×16)",
        name_en: "Inlay Blank (120×120×16)",
        description_pl: "Płyta pod wkładkę z gwiazdą 5-ramienną 70 mm i warstwami Gniazdo/Wkładka.",
        description_en: "Blank with a 70 mm 5-point star centerpiece and Socket/Plug layers.",
    },
    ProjectTemplate {
        id: "rotary_cylinder",
        name_pl: "Wałek obrotowy (Ø60×150)",
        name_en: "Rotary Cylinder (Ø60×150)",
        description_pl: "Półfabrykat walcowy Ø60×150 mm gotowy do obróbki indeksowanej / 4-osiowej.",
        description_en: "Cylindrical stock Ø60×150 mm ready for indexed or 4-axis machining.",
    },
    ProjectTemplate {
        id: "laser_plaque",
        name_pl: "Tabliczka laserowa (150×100×4)",
        name_en: "Laser Plaque (150×100×4)",
        description_pl: "Czerwona warstwa cięcia (ramka 135 mm) i niebieska warstwa graweru (gwiazda).",
        description_en: "Red cut layer (135 mm frame) and blue engrave layer (star emblem).",
    },
];

pub fn builtin_cliparts() -> &'static [ClipartItem] {
    CLIPARTS
}

pub fn builtin_templates() -> &'static [ProjectTemplate] {
    TEMPLATES
}

fn normalize_and_place(rings: Vec<Vec<Point2>>, width_mm: f64, center: [f64; 2]) -> Result<Vec<Path2>> {
    ensure!(!rings.is_empty(), "Clipart produced no geometry");
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in rings.iter().flatten() {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let span_x = max_x - min_x;
    ensure!(span_x.is_finite() && span_x > 1e-6, "Degenerate clipart width");
    let scale = width_mm / span_x;
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let mut out = Vec::with_capacity(rings.len());
    for ring in rings {
        let placed: Vec<Point2> = ring
            .into_iter()
            .map(|p| [center[0] + (p[0] - cx) * scale, center[1] + (p[1] - cy) * scale])
            .collect();
        out.push(Path2::polyline(placed, true)?);
    }
    Ok(out)
}

fn regular_star(points: usize, r_outer: f64, r_inner: f64) -> Vec<Point2> {
    let total = points * 2;
    (0..total)
        .map(|i| {
            let a = PI * 0.5 + (i as f64) * 2.0 * PI / (total as f64);
            let r = if i % 2 == 0 { r_outer } else { r_inner };
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

/// Instantiate a built-in closed CNC clipart scaled to exact X width `width_mm`.
pub fn instantiate_clipart(id: &str, width_mm: f64, center: [f64; 2]) -> Result<Vec<Path2>> {
    ensure!(
        width_mm.is_finite() && (1.0..=10_000.0).contains(&width_mm),
        "Clipart width must be between 1 and 10000 mm"
    );
    ensure!(
        center[0].is_finite() && center[1].is_finite(),
        "Clipart center must be finite"
    );

    let rings: Vec<Vec<Point2>> = match id {
        "star_5" => vec![regular_star(5, 1.0, 0.4)],
        "shield" => {
            let mut pts = vec![[-0.8, 1.0], [0.8, 1.0], [0.8, 0.1]];
            for i in 1..=8 {
                let t = i as f64 / 8.0;
                let y = 0.1 - 1.1 * t;
                let x = 0.8 * (1.0 - t.powf(1.65));
                pts.push([x, y]);
            }
            for i in (1..8).rev() {
                let t = i as f64 / 8.0;
                let y = 0.1 - 1.1 * t;
                let x = -0.8 * (1.0 - t.powf(1.65));
                pts.push([x, y]);
            }
            pts.push([-0.8, 0.1]);
            vec![pts]
        }
        "badge_frame" => {
            let (hx, hy, c) = (1.5, 0.85, 0.22);
            let mut pts = Vec::new();
            // Four concave corner notches for a classic plaque sign border.
            let corners = [
                (hx - c, hy, 1.0, 1.0, PI, 1.5 * PI),
                (hx, -hy + c, 1.0, -1.0, 0.5 * PI, PI),
                (-hx + c, -hy, -1.0, -1.0, 0.0, 0.5 * PI),
                (-hx, hy - c, -1.0, 1.0, 1.5 * PI, 2.0 * PI),
            ];
            let centers = [(hx, hy), (hx, -hy), (-hx, -hy), (-hx, hy)];
            let _ = corners;
            for (idx, &(cx, cy)) in centers.iter().enumerate() {
                let (a0, a1) = match idx {
                    0 => (PI, 1.5 * PI),
                    1 => (0.5 * PI, PI),
                    2 => (0.0, 0.5 * PI),
                    _ => (1.5 * PI, 2.0 * PI),
                };
                for s in 0..=6 {
                    let t = s as f64 / 6.0;
                    let a = a0 + (a1 - a0) * t;
                    pts.push([cx + c * a.cos(), cy + c * a.sin()]);
                }
            }
            vec![pts]
        }
        "gear_12" => {
            let teeth = 12usize;
            let r_root = 0.78;
            let r_tip = 1.0;
            let step = 2.0 * PI / teeth as f64;
            let mut outer = Vec::with_capacity(teeth * 4);
            for i in 0..teeth {
                let base = i as f64 * step;
                for (frac, r) in [(0.08, r_root), (0.24, r_tip), (0.56, r_tip), (0.72, r_root)] {
                    let a = base + frac * step;
                    outer.push([r * a.cos(), r * a.sin()]);
                }
            }
            let r_bore = 0.30;
            let bore: Vec<Point2> = (0..24)
                .rev()
                .map(|i| {
                    let a = (i as f64) * 2.0 * PI / 24.0;
                    [r_bore * a.cos(), r_bore * a.sin()]
                })
                .collect();
            vec![outer, bore]
        }
        "arrow_sign" => vec![vec![
            [-1.2, 0.32],
            [0.35, 0.32],
            [0.35, 0.72],
            [1.2, 0.0],
            [0.35, -0.72],
            [0.35, -0.32],
            [-1.2, -0.32],
        ]],
        "keyhole_slot" => {
            // Circular head at bottom + narrow vertical slot going upward.
            let r_head: f64 = 0.42;
            let r_slot: f64 = 0.18;
            let slot_top: f64 = 0.92;
            let join_y = (r_head * r_head - r_slot * r_slot).sqrt();
            let join_angle = join_y.atan2(r_slot);
            let mut pts = Vec::new();
            // Upper semicircular cap (left -> right).
            for i in 0..=10 {
                let a = PI - (i as f64) * PI / 10.0;
                pts.push([r_slot * a.cos(), slot_top + r_slot * a.sin()]);
            }
            // Right edge down to head circle, then arc around bottom to left side.
            let start_a = join_angle;
            let end_a = -PI - join_angle;
            for i in 0..=24 {
                let t = i as f64 / 24.0;
                let a = start_a + (end_a - start_a) * t;
                pts.push([r_head * a.cos(), r_head * a.sin()]);
            }
            vec![pts]
        }
        "heart" => {
            let n = 64usize;
            let pts = (0..n)
                .map(|i| {
                    let t = (i as f64) * 2.0 * PI / (n as f64);
                    let x = 16.0 * t.sin().powi(3);
                    let y = 13.0 * t.cos()
                        - 5.0 * (2.0 * t).cos()
                        - 2.0 * (3.0 * t).cos()
                        - (4.0 * t).cos();
                    [x / 16.0, y / 16.0]
                })
                .collect();
            vec![pts]
        }
        "corner_rosette" => {
            let n = 96usize;
            let pts = (0..n)
                .map(|i| {
                    let a = (i as f64) * 2.0 * PI / (n as f64);
                    let r = 0.72 + 0.28 * (8.0 * a).cos();
                    [r * a.cos(), r * a.sin()]
                })
                .collect();
            vec![pts]
        }
        other => bail!("Unknown clipart ID: {other}"),
    };

    normalize_and_place(rings, width_mm, center)
}

fn starter_v90_tool(id: u32) -> Tool {
    let mut t = Tool::flat_end(id, "V-Bit 90° Ø12", 12.0, 10.0);
    t.shape = ToolShape::ChamferMill {
        tip_diameter: 0.0,
        diameter: 12.0,
        taper_angle: 90.0,
        flute_length: 6.0,
    };
    t
}

/// Construct a validated starter `Job` from one of the built-in templates.
pub fn create_job_from_template(id: &str) -> Result<Job> {
    let mut job = Job::default();
    match id {
        "signboard_vcarve" => {
            job.name = "Tabliczka V-Carve".into();
            job.stock = StockDef::FixedBox {
                width: 300.0,
                depth: 150.0,
                height: 18.0,
            };
            job.tools = vec![
                starter_v90_tool(1),
                Tool::flat_end(2, "Flat Ø6", 6.0, 18.0),
            ];
            job.vectors.layers = vec![
                VectorLayer {
                    id: "frame".into(),
                    name: "Ramka".into(),
                    visible: true,
                    locked: false,
                    color: Some([235, 130, 35]),
                },
                VectorLayer {
                    id: "text".into(),
                    name: "Napis".into(),
                    visible: true,
                    locked: false,
                    color: Some([235, 195, 50]),
                },
            ];
            let frame_id = job
                .vectors
                .add("Ramka tabliczki", instantiate_clipart("badge_frame", 260.0, [0.0, 0.0])?);
            if let Some(e) = job.vectors.entities.iter_mut().find(|e| e.id == frame_id) {
                e.layer_id = "frame".into();
            }
        }
        "coaster_set" => {
            job.name = "Podkładka okrągła".into();
            job.stock = StockDef::FixedBox {
                width: 100.0,
                depth: 100.0,
                height: 10.0,
            };
            job.tools = vec![Tool::flat_end(1, "Flat Ø6", 6.0, 16.0)];
            job.vectors.layers = vec![
                VectorLayer {
                    id: "cut".into(),
                    name: "Wycięcie".into(),
                    visible: true,
                    locked: false,
                    color: Some([225, 70, 50]),
                },
                VectorLayer {
                    id: "pocket".into(),
                    name: "Kieszeń".into(),
                    visible: true,
                    locked: false,
                    color: Some([245, 175, 45]),
                },
            ];
            let outer = job.vectors.add("Obrys Ø90", vec![Path2::ellipse([0.0, 0.0], [45.0, 45.0])]);
            let inner = job.vectors.add("Kieszeń Ø78", vec![Path2::ellipse([0.0, 0.0], [39.0, 39.0])]);
            for e in &mut job.vectors.entities {
                if e.id == outer {
                    e.layer_id = "cut".into();
                } else if e.id == inner {
                    e.layer_id = "pocket".into();
                }
            }
        }
        "inlay_blank" => {
            job.name = "Intarsja (Inlay)".into();
            job.stock = StockDef::FixedBox {
                width: 120.0,
                depth: 120.0,
                height: 16.0,
            };
            job.tools = vec![
                starter_v90_tool(1),
                Tool::flat_end(2, "Flat Ø3.175", 3.175, 12.0),
            ];
            job.vectors.layers = vec![
                VectorLayer {
                    id: "socket".into(),
                    name: "Gniazdo".into(),
                    visible: true,
                    locked: false,
                    color: Some([235, 130, 35]),
                },
                VectorLayer {
                    id: "plug".into(),
                    name: "Wkładka".into(),
                    visible: true,
                    locked: false,
                    color: Some([235, 195, 50]),
                },
            ];
            let star_id = job
                .vectors
                .add("Gwiazda 5-ramienna", instantiate_clipart("star_5", 70.0, [0.0, 0.0])?);
            if let Some(e) = job.vectors.entities.iter_mut().find(|e| e.id == star_id) {
                e.layer_id = "socket".into();
            }
        }
        "rotary_cylinder" => {
            job.name = "Wałek obrotowy Ø60".into();
            job.stock = StockDef::Cylinder {
                diameter: 60.0,
                height: 150.0,
            };
            job.tools = vec![
                Tool::flat_end(1, "Flat Ø6", 6.0, 20.0),
                Tool::ball_end(2, "Ball Ø4", 4.0, 16.0),
            ];
        }
        "laser_plaque" => {
            job.name = "Tabliczka laserowa".into();
            job.stock = StockDef::FixedBox {
                width: 150.0,
                depth: 100.0,
                height: 4.0,
            };
            job.vectors.layers = vec![
                VectorLayer {
                    id: "laser_cut".into(),
                    name: "Cięcie (Laser)".into(),
                    visible: true,
                    locked: false,
                    color: Some([220, 40, 40]),
                },
                VectorLayer {
                    id: "laser_engrave".into(),
                    name: "Grawer (Laser)".into(),
                    visible: true,
                    locked: false,
                    color: Some([40, 120, 230]),
                },
            ];
            let frame_id = job
                .vectors
                .add("Ramka cięcia", instantiate_clipart("badge_frame", 135.0, [0.0, 0.0])?);
            let emblem_id = job
                .vectors
                .add("Gwiazda grawer", instantiate_clipart("star_5", 40.0, [0.0, 0.0])?);
            for e in &mut job.vectors.entities {
                if e.id == frame_id {
                    e.layer_id = "laser_cut".into();
                } else if e.id == emblem_id {
                    e.layer_id = "laser_engrave".into();
                }
            }
        }
        other => bail!("Unknown project template ID: {other}"),
    }
    job.stock.validate()?;
    job.vectors.validate()?;
    job.relief.validate()?;
    job.machine.geometry.validate()?;
    job.settings.step_import.validate()?;
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{Affine2, Region2};

    #[test]
    fn all_builtin_cliparts_produce_valid_closed_regions_with_exact_width() {
        for item in builtin_cliparts() {
            let paths = instantiate_clipart(item.id, 60.0, [10.0, -5.0]).unwrap();
            assert!(!paths.is_empty(), "{} empty", item.id);
            let mut rings = Vec::new();
            for p in &paths {
                assert!(p.closed, "{} path not closed", item.id);
                rings.push(p.flatten(0.05, Affine2::default()).unwrap());
            }
            let region = Region2::new(rings, 0.01)
                .unwrap_or_else(|e| panic!("{} failed Region2: {e}", item.id));
            let (lo, hi) = region.bounds().unwrap();
            let width = hi[0] - lo[0];
            assert!(
                (width - 60.0).abs() < 1e-3,
                "{} width {width} != 60.0",
                item.id
            );
            let cx = (lo[0] + hi[0]) * 0.5;
            let cy = (lo[1] + hi[1]) * 0.5;
            assert!((cx - 10.0).abs() < 1e-3 && (cy + 5.0).abs() < 1e-3);
        }
        assert!(instantiate_clipart("nonexistent", 50.0, [0.0, 0.0]).is_err());
        assert!(instantiate_clipart("star_5", 0.0, [0.0, 0.0]).is_err());
    }

    #[test]
    fn all_builtin_project_templates_produce_valid_jobs() {
        for tpl in builtin_templates() {
            let job = create_job_from_template(tpl.id)
                .unwrap_or_else(|e| panic!("template {} failed: {e}", tpl.id));
            job.stock.validate().unwrap();
            job.vectors.validate().unwrap();
            let json = serde_json::to_string(&job).unwrap();
            let back: Job = serde_json::from_str(&json).unwrap();
            back.stock.validate().unwrap();
            back.vectors.validate().unwrap();
            assert_eq!(back.name, job.name);
        }
        assert!(create_job_from_template("unknown_tpl").is_err());
    }
}
