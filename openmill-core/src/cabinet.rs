//! Furniture/cabinet cutlist importers (CSV/JSON), System-32 drill-bank gang planner,
//! and vector nesting converters (Etap E12).

use crate::geometry2d::{Affine2, Path2, VectorEntity, VectorFillRule};
use crate::{MachineConfig, MoveType, OperationType, Tool, Toolpath, ToolpathPoint};
use anyhow::{bail, ensure, Context, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

/// A single drilled shelf-pin or hinge cup hole on a cabinet panel face.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CabinetBore {
    pub x_mm: f64,
    pub y_mm: f64,
    pub diameter_mm: f64,
    pub depth_mm: f64,
}

/// A dado / rabbet / back-panel groove milled across a panel face.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CabinetGroove {
    pub name: String,
    pub x_mm: f64,
    pub y_mm: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    pub depth_mm: f64,
}

/// One dimensioned panel entry in a cabinet cutlist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CabinetPanel {
    pub name: String,
    pub width_mm: f64,
    pub height_mm: f64,
    pub thickness_mm: f64,
    #[serde(default = "default_qty")]
    pub quantity: usize,
    #[serde(default)]
    pub grain_along_x: bool,
    #[serde(default)]
    pub bores: Vec<CabinetBore>,
    #[serde(default)]
    pub grooves: Vec<CabinetGroove>,
}

fn default_qty() -> usize {
    1
}

/// Complete furniture/cabinet cutting order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CabinetOrder {
    pub order_name: String,
    pub panels: Vec<CabinetPanel>,
}

/// Parse a JSON cabinet cutlist (`CabinetOrder`).
pub fn import_cabinet_json(json: &str) -> Result<CabinetOrder> {
    let order: CabinetOrder =
        serde_json::from_str(json).context("Failed to parse cabinet cutlist JSON")?;
    validate_order(&order)?;
    Ok(order)
}

/// Parse a CSV cabinet cutlist (`name,width_mm,height_mm,thickness_mm,quantity,grain_along_x`).
pub fn import_cabinet_csv(csv: &str, order_name: impl Into<String>) -> Result<CabinetOrder> {
    let mut panels = Vec::new();
    for (line_idx, raw_line) in csv.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let delim = if line.contains(';') { ';' } else { ',' };
        let cols: Vec<&str> = line
            .split(delim)
            .map(|c| c.trim().trim_matches('"'))
            .collect();
        if line_idx == 0
            && cols
                .first()
                .is_some_and(|h| h.eq_ignore_ascii_case("name") || h.eq_ignore_ascii_case("panel"))
        {
            continue;
        }
        ensure!(
            cols.len() >= 4,
            "Cabinet CSV row {} expected at least 4 columns (name,width,height,thickness)",
            line_idx + 1
        );
        let name = cols[0].to_string();
        let width_mm: f64 = cols[1]
            .parse()
            .with_context(|| format!("Invalid width on CSV row {}", line_idx + 1))?;
        let height_mm: f64 = cols[2]
            .parse()
            .with_context(|| format!("Invalid height on CSV row {}", line_idx + 1))?;
        let thickness_mm: f64 = cols[3]
            .parse()
            .with_context(|| format!("Invalid thickness on CSV row {}", line_idx + 1))?;
        let quantity: usize = cols
            .get(4)
            .filter(|s| !s.is_empty())
            .map(|s| s.parse())
            .transpose()
            .with_context(|| format!("Invalid quantity on CSV row {}", line_idx + 1))?
            .unwrap_or(1);
        let grain_along_x = cols
            .get(5)
            .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "x"));

        panels.push(CabinetPanel {
            name,
            width_mm,
            height_mm,
            thickness_mm,
            quantity,
            grain_along_x,
            bores: Vec::new(),
            grooves: Vec::new(),
        });
    }
    let order = CabinetOrder {
        order_name: order_name.into(),
        panels,
    };
    validate_order(&order)?;
    Ok(order)
}

fn validate_order(order: &CabinetOrder) -> Result<()> {
    ensure!(!order.panels.is_empty(), "Cabinet cutlist contains zero panels");
    for panel in &order.panels {
        ensure!(!panel.name.trim().is_empty(), "Panel name cannot be empty");
        ensure!(
            panel.width_mm.is_finite()
                && panel.width_mm > 0.0
                && panel.height_mm.is_finite()
                && panel.height_mm > 0.0
                && panel.thickness_mm.is_finite()
                && panel.thickness_mm > 0.0,
            "Panel '{}' must have positive finite dimensions",
            panel.name
        );
        ensure!(panel.quantity > 0, "Panel '{}' quantity must be >= 1", panel.name);
        for b in &panel.bores {
            ensure!(
                b.diameter_mm > 0.0 && b.depth_mm > 0.0 && b.x_mm.is_finite() && b.y_mm.is_finite(),
                "Invalid bore in panel '{}'",
                panel.name
            );
        }
        for g in &panel.grooves {
            ensure!(
                g.width_mm > 0.0 && g.height_mm > 0.0 && g.depth_mm > 0.0,
                "Invalid groove '{}' in panel '{}'",
                g.name,
                panel.name
            );
        }
    }
    Ok(())
}

/// Convert all panels (expanded by `quantity`) into nestable [`VectorEntity`] items
/// containing the outer perimeter, shelf-pin bores, and dado grooves.
pub fn cabinet_order_to_vector_entities(
    order: &CabinetOrder,
    layer_id: &str,
) -> Result<Vec<VectorEntity>> {
    validate_order(order)?;
    let mut entities = Vec::new();
    for (p_idx, panel) in order.panels.iter().enumerate() {
        for copy in 0..panel.quantity {
            let mut paths = Vec::new();
            paths.push(Path2::rectangle(0.0, 0.0, panel.width_mm, panel.height_mm)?);
            for bore in &panel.bores {
                let r = bore.diameter_mm * 0.5;
                paths.push(Path2::ellipse([bore.x_mm, bore.y_mm], [r, r]));
            }
            for groove in &panel.grooves {
                paths.push(Path2::rectangle(
                    groove.x_mm,
                    groove.y_mm,
                    groove.width_mm,
                    groove.height_mm,
                )?);
            }
            entities.push(VectorEntity {
                id: format!("panel_{}_{}", p_idx + 1, copy + 1),
                name: if panel.quantity > 1 {
                    format!("{} #{}", panel.name, copy + 1)
                } else {
                    panel.name.clone()
                },
                layer_id: layer_id.to_string(),
                paths,
                transform: Affine2::default(),
                revision: 1,
                fill_rule: VectorFillRule::EvenOdd,
                source_image_id: None,
                source_trace: None,
                source_text: None,
            });
        }
    }
    Ok(entities)
}

/// Axis along which a multi-spindle boring head (e.g. System 32) is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrillBankAxis {
    X,
    Y,
}

/// Multi-spindle gang-drilling configuration (classic 32 mm cabinet system).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrillBankConfig {
    pub spindle_count: usize,
    pub pitch_mm: f64,
    pub axis: DrillBankAxis,
    pub align_tolerance_mm: f64,
    pub surface_z: f64,
    pub safe_z: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
}

impl Default for DrillBankConfig {
    fn default() -> Self {
        Self {
            spindle_count: 5,
            pitch_mm: 32.0,
            axis: DrillBankAxis::Y,
            align_tolerance_mm: 0.15,
            surface_z: 0.0,
            safe_z: 15.0,
            feed_rate: 3000.0,
            plunge_rate: 600.0,
        }
    }
}

/// One synchronized gang-drilling stroke firing one or more bank spindles simultaneously.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrillBankStroke {
    /// Reference position of spindle #0 in XY [mm].
    pub head_xy: [f64; 2],
    /// Plunge depth below `surface_z` [mm].
    pub depth_mm: f64,
    /// Bitmask / list of active spindle indices `0..spindle_count`.
    pub active_spindles: Vec<usize>,
}

/// Planned gang-drilling schedule + equivalent master-spindle toolpath.
#[derive(Debug, Clone)]
pub struct DrillBankPlan {
    pub strokes: Vec<DrillBankStroke>,
    pub toolpath: Toolpath,
}

/// Group collinear panel bores spaced by multiples of `config.pitch_mm` into synchronized
/// multi-spindle strokes for a CNC drill bank (System 32).
pub fn plan_drill_bank(
    bores: &[CabinetBore],
    tool: &Tool,
    _machine: &MachineConfig,
    config: &DrillBankConfig,
) -> Result<DrillBankPlan> {
    ensure!(!bores.is_empty(), "Drill bank planner received zero bores");
    ensure!(
        config.spindle_count >= 1
            && config.pitch_mm.is_finite()
            && config.pitch_mm > 1.0
            && config.align_tolerance_mm.is_finite()
            && config.align_tolerance_mm >= 0.0
            && config.surface_z.is_finite()
            && config.safe_z.is_finite()
            && config.feed_rate.is_finite()
            && config.feed_rate > 0.0
            && config.plunge_rate.is_finite()
            && config.plunge_rate > 0.0,
        "Invalid DrillBankConfig"
    );
    for bore in bores {
        ensure!(
            bore.x_mm.is_finite()
                && bore.y_mm.is_finite()
                && bore.diameter_mm.is_finite()
                && bore.diameter_mm > 0.0
                && bore.depth_mm.is_finite()
                && bore.depth_mm > 0.0,
            "Invalid bore dimensions in drill bank input"
        );
    }

    let mut remaining: Vec<(usize, &CabinetBore)> = bores.iter().enumerate().collect();
    remaining.sort_by(|(_, a), (_, b)| match config.axis {
        DrillBankAxis::Y => a
            .x_mm
            .total_cmp(&b.x_mm)
            .then_with(|| a.y_mm.total_cmp(&b.y_mm)),
        DrillBankAxis::X => a
            .y_mm
            .total_cmp(&b.y_mm)
            .then_with(|| a.x_mm.total_cmp(&b.x_mm)),
    });

    let mut used = vec![false; bores.len()];
    let mut strokes = Vec::new();

    for i in 0..remaining.len() {
        let (orig_idx, base) = remaining[i];
        if used[orig_idx] {
            continue;
        }
        used[orig_idx] = true;
        let mut active = vec![0usize];
        let mut max_depth = base.depth_mm;

        for j in (i + 1)..remaining.len() {
            let (cand_idx, cand) = remaining[j];
            if used[cand_idx]
                || (cand.depth_mm - base.depth_mm).abs() > 0.5
                || (cand.diameter_mm - base.diameter_mm).abs() > 0.1
            {
                continue;
            }
            let (cross, along) = match config.axis {
                DrillBankAxis::Y => ((cand.x_mm - base.x_mm).abs(), cand.y_mm - base.y_mm),
                DrillBankAxis::X => ((cand.y_mm - base.y_mm).abs(), cand.x_mm - base.x_mm),
            };
            if cross > config.align_tolerance_mm || along < -config.align_tolerance_mm {
                continue;
            }
            let slot = (along / config.pitch_mm).round();
            if slot >= 1.0 && (slot as usize) < config.spindle_count {
                let residual = (along - slot * config.pitch_mm).abs();
                let s_idx = slot as usize;
                if residual <= config.align_tolerance_mm && !active.contains(&s_idx) {
                    used[cand_idx] = true;
                    active.push(s_idx);
                    max_depth = max_depth.max(cand.depth_mm);
                }
            }
        }
        active.sort_unstable();
        strokes.push(DrillBankStroke {
            head_xy: [base.x_mm, base.y_mm],
            depth_mm: max_depth,
            active_spindles: active,
        });
    }

    if strokes.is_empty() {
        bail!("Drill bank planner failed to schedule any strokes");
    }

    let safe_z = config.safe_z.max(config.surface_z + 2.0);
    let mut tp = Toolpath::new(tool.id, OperationType::Drilling, "System-32 Drill Bank");
    for s in &strokes {
        tp.points
            .push(ToolpathPoint::rapid(Point3::new(s.head_xy[0], s.head_xy[1], safe_z)));
        let pass_start = tp.points.len();
        tp.points.push(ToolpathPoint {
            position: Point3::new(s.head_xy[0], s.head_xy[1], config.surface_z - s.depth_mm),
            orientation: Vector3::z_axis(),
            feed_rate: config.plunge_rate,
            move_type: MoveType::LeadIn,
        });
        tp.finish_pass(pass_start);
        tp.points
            .push(ToolpathPoint::retract(Point3::new(s.head_xy[0], s.head_xy[1], safe_z)));
    }

    Ok(DrillBankPlan {
        strokes,
        toolpath: tp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinematics::default_machines::default_trunnion_config;
    use crate::production::{nest_entities_on_sheets, NestingSettings};

    #[test]
    fn cabinet_csv_import_expands_panels_with_bores_and_nests_on_sheets() {
        let csv = "\
name,width_mm,height_mm,thickness_mm,quantity,grain_along_x
Left Side,600,720,18,2,true
Bottom Shelf,764,580,18,1,true";
        let mut order = import_cabinet_csv(csv, "Kitchen Base").expect("valid CSV");
        order.panels[0].bores.push(CabinetBore {
            x_mm: 37.0,
            y_mm: 128.0,
            diameter_mm: 5.0,
            depth_mm: 12.0,
        });
        order.panels[0].grooves.push(CabinetGroove {
            name: "Back Dado".into(),
            x_mm: 570.0,
            y_mm: 20.0,
            width_mm: 10.0,
            height_mm: 680.0,
            depth_mm: 8.0,
        });

        let entities = cabinet_order_to_vector_entities(&order, "cutlist").expect("entities");
        // quantity 2 + 1 = 3 distinct panel entities
        assert_eq!(entities.len(), 3);
        assert_eq!(entities[0].paths.len(), 3); // perimeter + 1 bore + 1 groove

        let report = nest_entities_on_sheets(
            &entities,
            &NestingSettings {
                sheet_width_mm: 2440.0,
                sheet_height_mm: 1220.0,
                margin_mm: 10.0,
                part_clearance_mm: 8.0,
                allow_rotations_deg: vec![0.0],
                tolerance_mm: 0.1,
            },
        )
        .expect("nesting cabinet panels");
        assert_eq!(report.sheet_count, 1);
        assert_eq!(report.placements.len(), 3);
    }

    #[test]
    fn system32_drill_bank_groups_collinear_32mm_bores_into_gang_strokes() {
        // Vertical shelf-pin line along X=37 mm at Y = 100, 132, 164, 196 mm (pitch 32 mm)
        let bores = vec![
            CabinetBore { x_mm: 37.0, y_mm: 100.0, diameter_mm: 5.0, depth_mm: 12.0 },
            CabinetBore { x_mm: 37.0, y_mm: 132.0, diameter_mm: 5.0, depth_mm: 12.0 },
            CabinetBore { x_mm: 37.0, y_mm: 164.0, diameter_mm: 5.0, depth_mm: 12.0 },
            CabinetBore { x_mm: 37.0, y_mm: 196.0, diameter_mm: 5.0, depth_mm: 12.0 },
            // Off-grid hinge hole
            CabinetBore { x_mm: 22.5, y_mm: 550.0, diameter_mm: 35.0, depth_mm: 13.0 },
        ];
        let tool = Tool::flat_end(3, "5mm Dowel Bit", 5.0, 25.0);
        let machine = default_trunnion_config();
        let plan = plan_drill_bank(&bores, &tool, &machine, &DrillBankConfig::default())
            .expect("drill bank plan");

        // Expect 2 gang strokes instead of 5 individual plunges:
        // Stroke 0 (X=22.5, Y=550): 1 spindle; Stroke 1 (X=37, Y=100): spindles [0, 1, 2, 3] simultaneously!
        assert_eq!(plan.strokes.len(), 2);
        let line_stroke = plan
            .strokes
            .iter()
            .find(|s| (s.head_xy[0] - 37.0).abs() < 1e-6)
            .unwrap();
        assert_eq!(line_stroke.active_spindles, vec![0, 1, 2, 3]);
    }

    #[test]
    fn system32_drill_bank_never_merges_mismatched_bore_diameters() {
        let bores = vec![
            CabinetBore { x_mm: 37.0, y_mm: 100.0, diameter_mm: 5.0, depth_mm: 12.0 },
            CabinetBore { x_mm: 37.0, y_mm: 132.0, diameter_mm: 5.0, depth_mm: 12.0 },
            // Exactly 32 mm away and same depth, but Ø35 mm hinge cup -> MUST be separate stroke!
            CabinetBore { x_mm: 37.0, y_mm: 164.0, diameter_mm: 35.0, depth_mm: 12.0 },
        ];
        let tool = Tool::flat_end(3, "5mm Dowel Bit", 5.0, 25.0);
        let machine = default_trunnion_config();
        let plan = plan_drill_bank(&bores, &tool, &machine, &DrillBankConfig::default()).unwrap();
        assert_eq!(plan.strokes.len(), 2);
        assert_eq!(plan.toolpath.machining_passes().unwrap().len(), 2);
    }
}
