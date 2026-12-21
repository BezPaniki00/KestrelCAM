//! Transactional data-only Document Command & Script Automation API (Etap E15B).
//!
//! Commands run atomically on a cloned [`Job`] working copy so failed steps
//! leave the active document completely untouched. Project files can embed
//! declarative command arrays without ever executing arbitrary host scripts.

use crate::geometry2d::{
    apply_polygon_corner_relief, array_rectangular, create_text_entity, CornerReliefKind, Path2,
    TextOptions,
};
use crate::cabinet::{cabinet_order_to_vector_entities, import_cabinet_csv};
use crate::production::{apply_nesting_to_entities, nest_entities_on_sheets, NestingSettings};
use crate::relief::{CombineMode, ReliefComponent, ReliefProfile, ReliefSource};
use crate::relief_ops::{apply_draft_angle, offset_heightfield, smooth_heightfield};
use crate::verify::verify_error_budget;
use crate::{Job, Operation};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReliefTransformKind {
    Draft { angle_deg: f64, passes: usize },
    Offset { offset_mm: f64 },
    Smooth { passes: usize, strength: f64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum DocumentCommand {
    AddRectangle {
        name: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    AddCircle {
        name: String,
        cx: f64,
        cy: f64,
        radius: f64,
    },
    AddText {
        options: TextOptions,
    },
    ApplyCornerRelief {
        entity_name: String,
        radius_mm: f64,
        kind: CornerReliefKind,
    },
    ArrayRectangular {
        entity_name: String,
        cols: usize,
        rows: usize,
        dx_mm: f64,
        dy_mm: f64,
    },
    NestAll {
        settings: NestingSettings,
        sheet_gap_mm: f64,
    },
    AddReliefVectorComponent {
        name: String,
        entity_names: Vec<String>,
        profile: ReliefProfile,
        height_mm: f64,
        base_height_mm: f64,
        combine: CombineMode,
    },
    AddOperation {
        name: String,
        strategy: String,
        tool_id: u32,
        spindle_speed: f64,
        params: serde_json::Value,
    },
    SetJobTolerance {
        tolerance_mm: f64,
        step_linear_deflection_mm: Option<f64>,
    },
    ApplyReliefTransform {
        kind: ReliefTransformKind,
    },
    ImportCabinetCsv {
        order_name: String,
        csv: String,
        layer_id: String,
    },
}

impl DocumentCommand {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::AddRectangle { .. } => "add_rectangle",
            Self::AddCircle { .. } => "add_circle",
            Self::AddText { .. } => "add_text",
            Self::ApplyCornerRelief { .. } => "apply_corner_relief",
            Self::ArrayRectangular { .. } => "array_rectangular",
            Self::NestAll { .. } => "nest_all",
            Self::AddReliefVectorComponent { .. } => "add_relief_vector_component",
            Self::AddOperation { .. } => "add_operation",
            Self::SetJobTolerance { .. } => "set_job_tolerance",
            Self::ApplyReliefTransform { .. } => "apply_relief_transform",
            Self::ImportCabinetCsv { .. } => "import_cabinet_csv",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandStepLog {
    pub index: usize,
    pub command: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandBatchReport {
    pub steps: Vec<CommandStepLog>,
    pub error_budget_ok: bool,
}

/// Execute a single [`DocumentCommand`] against `job`, returning a human-readable summary.
pub fn execute_command(job: &mut Job, cmd: &DocumentCommand) -> Result<String> {
    match cmd {
        DocumentCommand::AddRectangle {
            name,
            x,
            y,
            width,
            height,
        } => {
            ensure!(!name.trim().is_empty(), "Rectangle name cannot be empty");
            let path = Path2::rectangle(*x, *y, *width, *height)?;
            let id = job.vectors.add(name.clone(), vec![path]);
            Ok(format!("Added rectangle \"{name}\" (id={id})"))
        }
        DocumentCommand::AddCircle {
            name,
            cx,
            cy,
            radius,
        } => {
            ensure!(!name.trim().is_empty(), "Circle name cannot be empty");
            ensure!(
                cx.is_finite() && cy.is_finite() && radius.is_finite() && *radius > 0.0,
                "Invalid circle center or radius"
            );
            let path = Path2::ellipse([*cx, *cy], [*radius, *radius]);
            let id = job.vectors.add(name.clone(), vec![path]);
            Ok(format!("Added circle \"{name}\" (id={id})"))
        }
        DocumentCommand::AddText { options } => {
            let layer_id = job
                .vectors
                .layers
                .first()
                .map(|l| l.id.clone())
                .unwrap_or_else(|| "default".to_string());
            let entity = create_text_entity(options, &layer_id, job.vectors.tolerance_mm)?;
            let id = entity.id.clone();
            job.vectors.entities.push(entity);
            Ok(format!("Added text \"{}\" (id={id})", options.text.trim()))
        }
        DocumentCommand::ApplyCornerRelief {
            entity_name,
            radius_mm,
            kind,
        } => {
            let tol = job.vectors.tolerance_mm;
            let ent = job
                .vectors
                .entities
                .iter_mut()
                .find(|e| e.name == *entity_name || e.id == *entity_name)
                .ok_or_else(|| anyhow::anyhow!("Entity \"{entity_name}\" not found"))?;
            let mut new_paths = Vec::with_capacity(ent.paths.len());
            for path in &ent.paths {
                ensure!(path.closed, "Corner relief requires closed paths");
                let ring = path.flatten(tol, ent.transform)?;
                new_paths.push(apply_polygon_corner_relief(&ring, *radius_mm, *kind, None)?);
            }
            ent.paths = new_paths;
            ent.transform = Default::default();
            ent.revision = ent.revision.wrapping_add(1);
            Ok(format!("Applied {:?} corner relief ({radius_mm} mm) to \"{entity_name}\"", kind))
        }
        DocumentCommand::ArrayRectangular {
            entity_name,
            cols,
            rows,
            dx_mm,
            dy_mm,
        } => {
            let source = job
                .vectors
                .entities
                .iter()
                .find(|e| e.name == *entity_name || e.id == *entity_name)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("Entity \"{entity_name}\" not found"))?;
            let copies = array_rectangular(&source, *cols, *rows, *dx_mm, *dy_mm)?;
            let n = copies.len();
            job.vectors.entities.extend(copies);
            Ok(format!("Created {n} rectangular array copies of \"{entity_name}\""))
        }
        DocumentCommand::NestAll {
            settings,
            sheet_gap_mm,
        } => {
            ensure!(
                sheet_gap_mm.is_finite() && *sheet_gap_mm >= 0.0,
                "sheet_gap_mm must be non-negative"
            );
            let report = nest_entities_on_sheets(&job.vectors.entities, settings)?;
            apply_nesting_to_entities(
                &mut job.vectors.entities,
                &report,
                settings.sheet_width_mm,
                *sheet_gap_mm,
            );
            Ok(format!(
                "Nested {} entities across {} sheet(s) (unplaced: {})",
                report.placements.len(),
                report.sheet_count,
                report.unplaced_ids.len()
            ))
        }
        DocumentCommand::AddReliefVectorComponent {
            name,
            entity_names,
            profile,
            height_mm,
            base_height_mm,
            combine,
        } => {
            ensure!(!entity_names.is_empty(), "Relief component requires at least one entity");
            let mut ids = Vec::with_capacity(entity_names.len());
            for key in entity_names {
                let ent = job
                    .vectors
                    .entities
                    .iter()
                    .find(|e| &e.name == key || &e.id == key)
                    .ok_or_else(|| anyhow::anyhow!("Relief entity \"{key}\" not found"))?;
                ids.push(ent.id.clone());
            }
            job.relief.components.push(ReliefComponent {
                id: crate::job::new_entity_id(),
                name: name.clone(),
                enabled: true,
                combine: *combine,
                source: ReliefSource::VectorShape {
                    vector_ids: ids,
                    profile: *profile,
                    height_mm: *height_mm,
                    base_height_mm: *base_height_mm,
                    smooth_radius_mm: 0.0,
                },
                tilt_fade: Default::default(),
                z_scale: 1.0,
            });
            job.relief.validate()?;
            Ok(format!("Added relief component \"{name}\""))
        }
        DocumentCommand::AddOperation {
            name,
            strategy,
            tool_id,
            spindle_speed,
            params,
        } => {
            ensure!(!name.trim().is_empty(), "Operation name cannot be empty");
            ensure!(
                job.tools.iter().any(|t| t.id == *tool_id),
                "Tool T{tool_id} does not exist in job"
            );
            ensure!(
                spindle_speed.is_finite() && *spindle_speed >= 0.0,
                "Invalid spindle speed"
            );
            let mut final_params = params.clone();
            if let Some(obj) = final_params.as_object_mut() {
                if let Some(names) = obj.get("vector_ids").and_then(|v| v.as_array()).cloned() {
                    let mut resolved = Vec::with_capacity(names.len());
                    for entry in names {
                        if let Some(s) = entry.as_str() {
                            if let Some(ent) = job
                                .vectors
                                .entities
                                .iter()
                                .find(|e| e.id == s || e.name == s)
                            {
                                resolved.push(serde_json::Value::String(ent.id.clone()));
                            } else {
                                resolved.push(serde_json::Value::String(s.to_string()));
                            }
                        }
                    }
                    obj.insert("vector_ids".into(), serde_json::Value::Array(resolved));
                }
            }
            let op: Operation = serde_json::from_value(serde_json::json!({
                "name": name,
                "tool_id": tool_id,
                "strategy": strategy,
                "params": final_params,
                "spindle_speed": spindle_speed,
                "enabled": true
            }))?;
            job.operations.push(op);
            Ok(format!("Added operation \"{name}\" ({strategy})"))
        }
        DocumentCommand::SetJobTolerance {
            tolerance_mm,
            step_linear_deflection_mm,
        } => {
            ensure!(
                tolerance_mm.is_finite() && *tolerance_mm > 0.0 && *tolerance_mm <= 5.0,
                "Job tolerance_mm must be within (0, 5.0]"
            );
            job.settings.tolerance = *tolerance_mm;
            if let Some(def) = step_linear_deflection_mm {
                job.settings.step_import.linear_deflection = *def;
                job.settings.step_import.validate()?;
            }
            Ok(format!("Set job tolerance to {tolerance_mm:.4} mm"))
        }
        DocumentCommand::ApplyReliefTransform { kind } => {
            ensure!(
                !job.relief.components.is_empty(),
                "Cannot transform an empty relief document"
            );
            let mut hf = job.relief.bake(&job.vectors, &job.assets)?;
            let label = match *kind {
                ReliefTransformKind::Draft { angle_deg, passes } => {
                    apply_draft_angle(&mut hf, angle_deg, passes)?;
                    format!("draft {angle_deg:.1}°")
                }
                ReliefTransformKind::Offset { offset_mm } => {
                    offset_heightfield(&mut hf, offset_mm)?;
                    format!("offset {offset_mm:+.3} mm")
                }
                ReliefTransformKind::Smooth { passes, strength } => {
                    smooth_heightfield(&mut hf, passes, strength)?;
                    format!("smooth ({passes}x)")
                }
            };
            job.relief.components = vec![ReliefComponent {
                id: crate::job::new_entity_id(),
                name: format!("Baked ({label})"),
                enabled: true,
                combine: CombineMode::MergeHigh,
                source: ReliefSource::BakedGrid {
                    heightfield: hf,
                    base_height_mm: 0.0,
                },
                tilt_fade: Default::default(),
                z_scale: 1.0,
            }];
            job.relief.validate()?;
            Ok(format!("Applied relief transform: {label}"))
        }
        DocumentCommand::ImportCabinetCsv {
            order_name,
            csv,
            layer_id,
        } => {
            let order = import_cabinet_csv(csv, order_name.clone())?;
            let entities = cabinet_order_to_vector_entities(&order, layer_id)?;
            let count = entities.len();
            job.vectors.entities.extend(entities);
            Ok(format!("Imported cabinet order \"{order_name}\" ({count} panel entities)"))
        }
    }
}

/// Strictly parse a JSON array of [`DocumentCommand`]s (declarative data only).
pub fn parse_command_script_json(json: &str) -> Result<Vec<DocumentCommand>> {
    let cmds: Vec<DocumentCommand> = serde_json::from_str(json)?;
    if cmds.is_empty() {
        bail!("Command script cannot be empty");
    }
    Ok(cmds)
}

/// Execute `commands` transactionally against `job`: all commands run on a
/// cloned working copy, validated with [`Job::validate_document`], and committed
/// only if every command succeeds.
pub fn run_command_script(job: &mut Job, commands: &[DocumentCommand]) -> Result<CommandBatchReport> {
    ensure!(!commands.is_empty(), "Command script cannot be empty");
    let mut staged = job.clone();
    let mut steps = Vec::with_capacity(commands.len());
    for (idx, cmd) in commands.iter().enumerate() {
        let summary = execute_command(&mut staged, cmd)?;
        steps.push(CommandStepLog {
            index: idx,
            command: cmd.kind_name().to_string(),
            summary,
        });
    }
    staged.validate_document()?;
    let budget_report = verify_error_budget(&staged, None)?;
    *job = staged;
    Ok(CommandBatchReport {
        steps,
        error_budget_ok: budget_report.within_budget,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_script_automates_cad_nesting_relief_and_operation_setup() {
        let script = r#"[
            {"cmd":"set_job_tolerance","tolerance_mm":0.05,"step_linear_deflection_mm":0.01},
            {"cmd":"add_rectangle","name":"plate","x":0,"y":0,"width":40,"height":30},
            {"cmd":"apply_corner_relief","entity_name":"plate","radius_mm":1.5,"kind":"dog_bone"},
            {"cmd":"array_rectangular","entity_name":"plate","cols":2,"rows":1,"dx_mm":50,"dy_mm":0},
            {"cmd":"nest_all","settings":{"sheet_width_mm":200,"sheet_height_mm":150,"margin_mm":5,"part_clearance_mm":4,"allow_rotations_deg":[0.0,90.0],"tolerance_mm":0.05},"sheet_gap_mm":20},
            {"cmd":"add_operation","name":"Cut Plates","strategy":"2D Profile","tool_id":1,"spindle_speed":12000,"params":{"vector_ids":["plate"],"side":"outside","cut_depth_mm":3.0,"step_down_mm":1.5}}
        ]"#;
        let cmds = parse_command_script_json(script).unwrap();
        let mut job = Job::default();
        let report = run_command_script(&mut job, &cmds).unwrap();
        assert_eq!(report.steps.len(), 6);
        assert!(report.error_budget_ok);
        assert_eq!(job.vectors.entities.len(), 2);
        assert_eq!(job.operations.len(), 1);
        assert_eq!(job.operations[0].name, "Cut Plates");
    }

    #[test]
    fn failed_command_script_rolls_back_job_atomically() {
        let mut job = Job::default();
        let cmds = vec![
            DocumentCommand::AddRectangle {
                name: "ok_rect".into(),
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            DocumentCommand::AddOperation {
                name: "Bad Tool".into(),
                strategy: "2D Profile".into(),
                tool_id: 999,
                spindle_speed: 10000.0,
                params: serde_json::json!({}),
            },
        ];
        assert!(run_command_script(&mut job, &cmds).is_err());
        assert!(
            job.vectors.entities.is_empty(),
            "failed script must roll back prior entities cleanly"
        );
        assert!(job.operations.is_empty());
    }

    #[test]
    fn command_script_imports_cabinet_csv_and_applies_relief_transform() {
        let mut job = Job::default();
        job.relief.width_mm = 30.0;
        job.relief.height_mm = 30.0;
        job.relief.pixel_size_mm = 2.0;
        let cmds = vec![
            DocumentCommand::ImportCabinetCsv {
                order_name: "Wardrobe".into(),
                csv: "name,width_mm,height_mm,thickness_mm,quantity,grain_along_x\nSide,20,20,18,1,true".into(),
                layer_id: "default".into(),
            },
            DocumentCommand::AddReliefVectorComponent {
                name: "SideDome".into(),
                entity_names: vec!["Side".into()],
                profile: ReliefProfile::Flat,
                height_mm: 4.0,
                base_height_mm: 0.0,
                combine: CombineMode::Add,
            },
            DocumentCommand::ApplyReliefTransform {
                kind: ReliefTransformKind::Offset { offset_mm: 0.5 },
            },
        ];
        let report = run_command_script(&mut job, &cmds).unwrap();
        assert_eq!(report.steps.len(), 3);
        assert_eq!(job.vectors.entities.len(), 1);
        assert_eq!(job.relief.components.len(), 1);
        assert!(matches!(
            job.relief.components[0].source,
            ReliefSource::BakedGrid { .. }
        ));
    }
}
