//! Structured Tool Library separating cutter geometry, tool assembly/holder,
//! material×machine cutting data, and per-machine T-number assignments (Etap E2).

use std::collections::{HashMap, HashSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::{Coolant, MaterialLibrary, Tool, ToolHolder, ToolShape};

pub const TOOL_LIBRARY_SCHEMA_VERSION: u32 = 1;

/// Metadata retained by a project tool after resolving one machine slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolLink {
    pub tool_uid: String,
    pub group: String,
    pub notes: String,
    pub assembly_id: Option<String>,
    pub original_length_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetCut {
    pub machine_id: Option<String>,
    pub step_down_mm: f64,
    pub stepover_ratio: f64,
}

fn read_schema<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(deserializer)?;
    if version > TOOL_LIBRARY_SCHEMA_VERSION {
        return Err(serde::de::Error::custom(format!(
            "Unsupported tool library schema {version}; supported: {TOOL_LIBRARY_SCHEMA_VERSION}"
        )));
    }
    Ok(TOOL_LIBRARY_SCHEMA_VERSION)
}

fn default_schema() -> u32 {
    TOOL_LIBRARY_SCHEMA_VERSION
}

/// Physical cutter geometry independent of holder stickout, machine T-number,
/// or cutting feeds/speeds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub tool_uid: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub shape: ToolShape,
    pub flutes: u32,
    pub shank_diameter: f64,
    pub overall_length: f64,
    #[serde(default)]
    pub notes: String,
}

/// Physical assembly combining a [`ToolDefinition`] with stickout and holder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolAssembly {
    pub assembly_id: String,
    pub tool_uid: String,
    pub stickout_mm: f64,
    #[serde(default)]
    pub holder: Option<ToolHolder>,
}

/// Material- and optionally machine-specific cutting recipe for a tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuttingData {
    pub tool_uid: String,
    pub material_id: String,
    #[serde(default)]
    pub machine_id: Option<String>,
    pub spindle_rpm: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub step_down_mm: f64,
    pub stepover_ratio: f64,
    #[serde(default)]
    pub coolant: Coolant,
}

impl CuttingData {
    /// Chip load per tooth in millimetres (`feed_rate / (flutes * spindle_rpm)`).
    pub fn chip_load_mm(&self, def: &ToolDefinition) -> f64 {
        if def.flutes == 0 || self.spindle_rpm <= 0.0 {
            return 0.0;
        }
        self.feed_rate / (def.flutes as f64 * self.spindle_rpm)
    }

    /// Peripheral surface speed in m/min (`pi * D * RPM / 1000`).
    pub fn surface_speed_m_min(&self, def: &ToolDefinition) -> f64 {
        std::f64::consts::PI * def.shape.diameter() * self.spindle_rpm / 1000.0
    }
}

/// Per-machine magazine / T-number assignment for a tool (and optional assembly).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineToolAssignment {
    pub machine_id: String,
    pub tool_uid: String,
    #[serde(default)]
    pub assembly_id: Option<String>,
    pub t_number: u32,
    #[serde(default)]
    pub tool_change_gcode: Option<String>,
}

/// Concrete resolved tool ready for an operation on a specific machine/material.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTool {
    pub tool: Tool,
    pub cutting: Option<CuttingData>,
    pub assembly_id: Option<String>,
}

/// Versioned, portable structured tool library document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolLibraryDocument {
    #[serde(default = "default_schema", deserialize_with = "read_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub tools: Vec<ToolDefinition>,
    #[serde(default)]
    pub assemblies: Vec<ToolAssembly>,
    #[serde(default)]
    pub cutting_data: Vec<CuttingData>,
    #[serde(default)]
    pub assignments: Vec<MachineToolAssignment>,
}

impl Default for ToolLibraryDocument {
    fn default() -> Self {
        Self {
            schema_version: TOOL_LIBRARY_SCHEMA_VERSION,
            tools: Vec::new(),
            assemblies: Vec::new(),
            cutting_data: Vec::new(),
            assignments: Vec::new(),
        }
    }
}

impl ToolLibraryDocument {
    /// Validate uniqueness, positive finite geometry/cutting bounds, and
    /// referential integrity across tools, assemblies, cutting data, and assignments.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version <= TOOL_LIBRARY_SCHEMA_VERSION,
            "Unsupported tool library schema version {}",
            self.schema_version
        );
        let mut tool_map: HashMap<&str, &ToolDefinition> = HashMap::new();
        for def in &self.tools {
            ensure!(!def.tool_uid.trim().is_empty(), "Tool UID cannot be empty");
            ensure!(
                tool_map.insert(def.tool_uid.as_str(), def).is_none(),
                "Duplicate tool_uid '{}'",
                def.tool_uid
            );
            ensure!(
                def.flutes >= 1 || matches!(def.shape, ToolShape::DiamondDrag { .. }),
                "Tool '{}' must have at least 1 flute",
                def.tool_uid
            );
            ensure!(
                !def.name.trim().is_empty(),
                "Tool '{}' needs a name",
                def.tool_uid
            );
            def.shape
                .validate_profile()
                .with_context(|| format!("Tool '{}'", def.tool_uid))?;
            let fl = def.shape.flute_length();
            ensure!(
                def.shank_diameter.is_finite()
                    && def.shank_diameter > 0.0
                    && def.overall_length.is_finite()
                    && def.overall_length >= fl,
                "Tool '{}' has invalid shank diameter or overall length",
                def.tool_uid
            );
        }

        let mut assembly_map: HashMap<&str, &ToolAssembly> = HashMap::new();
        for asm in &self.assemblies {
            ensure!(
                !asm.assembly_id.trim().is_empty(),
                "Assembly ID cannot be empty"
            );
            ensure!(
                assembly_map.insert(asm.assembly_id.as_str(), asm).is_none(),
                "Duplicate assembly_id '{}'",
                asm.assembly_id
            );
            let def = tool_map.get(asm.tool_uid.as_str()).with_context(|| {
                format!(
                    "Assembly '{}' references missing tool_uid '{}'",
                    asm.assembly_id, asm.tool_uid
                )
            })?;
            if let Some(holder) = &asm.holder {
                holder
                    .validate_profile()
                    .with_context(|| format!("Assembly '{}'", asm.assembly_id))?;
            }
            ensure!(
                asm.stickout_mm <= def.overall_length,
                "Assembly '{}' exceeds tool length",
                asm.assembly_id
            );
            ensure!(
                asm.stickout_mm.is_finite() && asm.stickout_mm >= def.shape.flute_length(),
                "Assembly '{}' stickout ({:.3} mm) is shorter than flute length ({:.3} mm)",
                asm.assembly_id,
                asm.stickout_mm,
                def.shape.flute_length()
            );
        }

        let mut recipes = HashSet::new();
        for cd in &self.cutting_data {
            ensure!(
                cd.machine_id
                    .as_deref()
                    .is_none_or(|id| !id.trim().is_empty()),
                "Empty machine ID in cutting data for '{}'",
                cd.tool_uid
            );
            ensure!(
                recipes.insert((&cd.tool_uid, &cd.material_id, &cd.machine_id)),
                "Duplicate cutting data for '{}' / '{}' / '{}'. Keep one recipe per machine and material.",
                cd.tool_uid, cd.material_id, cd.machine_id.as_deref().unwrap_or("*")
            );
            ensure!(
                tool_map.contains_key(cd.tool_uid.as_str()),
                "CuttingData references missing tool_uid '{}'",
                cd.tool_uid
            );
            ensure!(
                !cd.material_id.trim().is_empty(),
                "CuttingData for '{}' has empty material_id",
                cd.tool_uid
            );
            let drag = matches!(
                tool_map[cd.tool_uid.as_str()].shape,
                ToolShape::DiamondDrag { .. }
            );
            let rpm_ok = if drag {
                cd.spindle_rpm == 0.
            } else {
                cd.spindle_rpm > 0.
            };
            ensure!(
                cd.spindle_rpm.is_finite()
                    && rpm_ok
                    && cd.feed_rate.is_finite()
                    && cd.feed_rate > 0.0
                    && cd.plunge_rate.is_finite()
                    && cd.plunge_rate > 0.0
                    && cd.step_down_mm.is_finite()
                    && cd.step_down_mm > 0.0
                    && cd.stepover_ratio.is_finite()
                    && cd.stepover_ratio > 0.0
                    && cd.stepover_ratio <= 1.0,
                "CuttingData for '{}' / '{}' contains invalid feeds, RPM, or step parameters",
                cd.tool_uid,
                cd.material_id
            );
        }

        let mut machine_t: HashSet<(&str, u32)> = HashSet::new();
        let mut machine_tool = HashSet::new();
        for assign in &self.assignments {
            ensure!(
                machine_tool.insert((&assign.machine_id, &assign.tool_uid)),
                "Multiple T assignments for '{}' on '{}'. Select one slot.",
                assign.tool_uid,
                assign.machine_id
            );
            ensure!(
                !assign.machine_id.trim().is_empty(),
                "MachineToolAssignment has empty machine_id"
            );
            ensure!(
                tool_map.contains_key(assign.tool_uid.as_str()),
                "Assignment on '{}' references missing tool_uid '{}'",
                assign.machine_id,
                assign.tool_uid
            );
            ensure!(
                machine_t.insert((assign.machine_id.as_str(), assign.t_number)),
                "Duplicate T{} assignment on machine '{}'",
                assign.t_number,
                assign.machine_id
            );
            if let Some(asm_id) = &assign.assembly_id {
                let asm = assembly_map.get(asm_id.as_str()).with_context(|| {
                    format!(
                        "Assignment on '{}' references missing assembly_id '{}'",
                        assign.machine_id, asm_id
                    )
                })?;
                ensure!(
                    asm.tool_uid == assign.tool_uid,
                    "Assignment assembly '{}' belongs to tool '{}', not '{}'",
                    asm_id,
                    asm.tool_uid,
                    assign.tool_uid
                );
            }
        }
        Ok(())
    }

    /// Resolve a concrete [`Tool`] and optional [`CuttingData`] for `(tool_uid, material_id, machine_id)`
    /// without mutating the library. Prefers machine-specific cutting data over generic entries.
    pub fn resolve_for_machine(
        &self,
        tool_uid: &str,
        material_id: &str,
        machine_id: &str,
    ) -> Result<ResolvedTool> {
        self.validate()?;
        self.resolve_validated(tool_uid, material_id, machine_id)
    }

    /// Resolve only explicitly assigned slots, without guessing T numbers.
    pub fn assigned_tools(&self, machine: &str, material: Option<&str>) -> Result<Vec<Tool>> {
        self.validate()?;
        let mut tools = Vec::new();
        for slot in self.assignments.iter().filter(|a| a.machine_id == machine) {
            let resolved =
                self.resolve_validated(&slot.tool_uid, material.unwrap_or(""), machine)?;
            tools.push(resolved.tool);
        }
        ensure!(
            !tools.is_empty(),
            "No T assignments for '{machine}'. Choose a matching machine or library."
        );
        Ok(tools)
    }

    /// Resolve every project tool with a matching [`ToolLink::tool_uid`] for
    /// `job.machine` (matching `name`, `id`, or `stable_id()`) and `job.material_id`,
    /// remapping `Operation::tool_id` when `T`-numbers change.
    ///
    /// Rejects duplicate `T`-number collisions before mutating `job` and
    /// preserves custom operation `feed_rate` / `plunge_rate` / `spindle_speed`
    /// overrides.
    pub fn apply_to_job(&self, job: &mut crate::Job) -> Result<usize> {
        self.validate()?;
        let stable_id = job.machine.stable_id();
        let machine_keys = [
            job.machine.name.trim(),
            job.machine.id.trim(),
            stable_id.as_str(),
        ];
        let pick_machine_id = |uid: &str| -> Option<&str> {
            machine_keys.iter().copied().find(|key| {
                !key.is_empty()
                    && self
                        .assignments
                        .iter()
                        .any(|a| a.machine_id == *key && a.tool_uid == uid)
            })
        };
        let material_id = job.material_id.as_deref().unwrap_or("");

        let mut next_tools = Vec::with_capacity(job.tools.len());
        let mut t_remap: HashMap<u32, u32> = HashMap::new();
        let mut updated = 0usize;

        for tool in &job.tools {
            if let Some(link) = &tool.library {
                if let Some(machine_id) = pick_machine_id(&link.tool_uid) {
                    let resolved =
                        self.resolve_validated(&link.tool_uid, material_id, machine_id)?;
                    if resolved.tool.id != tool.id {
                        ensure!(
                            t_remap.insert(tool.id, resolved.tool.id).is_none(),
                            "Ambiguous T{} remap in job tools",
                            tool.id
                        );
                    }
                    next_tools.push(resolved.tool);
                    updated += 1;
                    continue;
                }
            }
            next_tools.push(tool.clone());
        }

        let mut seen_t = HashSet::new();
        let mut seen_uid = HashSet::new();
        for tool in &next_tools {
            ensure!(
                seen_t.insert(tool.id),
                "Duplicate T{} collision when applying tool library for machine '{}'",
                tool.id,
                job.machine.name
            );
            if let Some(link) = &tool.library {
                ensure!(
                    seen_uid.insert(link.tool_uid.as_str()),
                    "Duplicate tool_uid '{}' in job tools",
                    link.tool_uid
                );
            }
        }

        let mut next_ops = job.operations.clone();
        if !t_remap.is_empty() {
            for op in &mut next_ops {
                if let Some(&new_id) = t_remap.get(&op.tool_id) {
                    op.tool_id = new_id;
                }
                for ptr in [
                    "/flat_bottom/clearing/tool_id",
                    "/surface_projection/finish/tool_id",
                ] {
                    if let Some(val) = op.params.pointer_mut(ptr) {
                        if let Some(old_id) = val.as_u64().and_then(|v| u32::try_from(v).ok()) {
                            if let Some(&new_id) = t_remap.get(&old_id) {
                                *val = serde_json::json!(new_id);
                            }
                        }
                    }
                }
            }
        }

        let mut next_travel = job.machine_travel_reference.clone();
        if !t_remap.is_empty() {
            if let Some(ref mut travel) = next_travel {
                let mut remapped = std::collections::BTreeMap::new();
                for (&old_id, &z) in &travel.tool_machine_z {
                    let target_id = t_remap.get(&old_id).copied().unwrap_or(old_id);
                    remapped.insert(target_id, z);
                }
                travel.tool_machine_z = remapped;
            }
        }

        job.tools = next_tools;
        job.operations = next_ops;
        job.machine_travel_reference = next_travel;
        Ok(updated)
    }

    fn resolve_validated(
        &self,
        tool_uid: &str,
        material_id: &str,
        machine_id: &str,
    ) -> Result<ResolvedTool> {
        let def = self
            .tools
            .iter()
            .find(|t| t.tool_uid == tool_uid)
            .with_context(|| format!("Unknown tool_uid '{tool_uid}'"))?;
        let assign = self
            .assignments
            .iter()
            .find(|a| a.machine_id == machine_id && a.tool_uid == tool_uid)
            .with_context(|| {
                format!("Tool '{tool_uid}' is not assigned a T-number on machine '{machine_id}'")
            })?;
        let assembly = assign
            .assembly_id
            .as_deref()
            .and_then(|id| self.assemblies.iter().find(|a| a.assembly_id == id));

        // Stable ordering, with a machine-specific recipe shadowing the
        // generic one regardless of how the input file was ordered.
        let mut effective = std::collections::BTreeMap::new();
        for row in self.cutting_data.iter().filter(|r| r.tool_uid == tool_uid) {
            match row.machine_id.as_deref() {
                Some(id) if id == machine_id => {
                    effective.insert(row.material_id.as_str(), row);
                }
                None => {
                    effective.entry(row.material_id.as_str()).or_insert(row);
                }
                _ => {}
            }
        }
        let cutting = effective.get(material_id).copied().cloned();
        let default_preset = effective.keys().position(|&id| id == material_id);
        let presets = effective
            .values()
            .map(|row| crate::FeedSpeedPreset {
                name: row.material_id.clone(),
                material: row.material_id.clone(),
                spindle_rpm: row.spindle_rpm,
                feed_rate: row.feed_rate,
                plunge_rate: row.plunge_rate,
                coolant: row.coolant,
                notes: String::new(),
                cutting: Some(PresetCut {
                    machine_id: row.machine_id.clone(),
                    step_down_mm: row.step_down_mm,
                    stepover_ratio: row.stepover_ratio,
                }),
            })
            .collect();

        let tool = Tool {
            id: assign.t_number,
            name: def.name.clone(),
            shape: def.shape.clone(),
            overall_length: assembly
                .map(|a| a.stickout_mm)
                .unwrap_or(def.overall_length),
            shank_diameter: def.shank_diameter,
            holder: assembly.and_then(|a| a.holder.clone()),
            flutes: def.flutes,
            presets,
            default_preset,
            tool_change_gcode: assign.tool_change_gcode.clone(),
            library: Some(ToolLink {
                tool_uid: def.tool_uid.clone(),
                group: def.group.clone(),
                notes: def.notes.clone(),
                assembly_id: assign.assembly_id.clone(),
                original_length_mm: def.overall_length,
            }),
        };

        Ok(ResolvedTool {
            tool,
            cutting,
            assembly_id: assembly.map(|a| a.assembly_id.clone()),
        })
    }

    /// Migrate legacy [`Tool`] entries and free-text preset material names into
    /// separated definitions, assemblies, cutting recipes, and machine assignments.
    pub fn from_legacy_tools(
        tools: &[Tool],
        machine_id: &str,
        materials: &MaterialLibrary,
    ) -> Self {
        let mut doc = Self::default();
        for tool in tools {
            let link = tool.library.as_ref();
            let uid = link
                .map(|s| s.tool_uid.clone())
                .unwrap_or_else(|| format!("legacy-tool-{}", tool.id));
            doc.tools.push(ToolDefinition {
                tool_uid: uid.clone(),
                name: tool.name.clone(),
                group: link
                    .map(|s| s.group.clone())
                    .unwrap_or_else(|| "Migrated".into()),
                shape: tool.shape.clone(),
                flutes: tool.flutes,
                shank_diameter: tool.shank_diameter,
                overall_length: link
                    .filter(|s| s.assembly_id.is_some())
                    .map_or(tool.overall_length, |s| s.original_length_mm),
                notes: link.map(|s| s.notes.clone()).unwrap_or_default(),
            });
            let original_assembly = link.and_then(|s| s.assembly_id.clone());
            let asm_id = if tool.holder.is_some() || original_assembly.is_some() {
                let id = original_assembly.unwrap_or_else(|| format!("legacy-asm-{}", tool.id));
                doc.assemblies.push(ToolAssembly {
                    assembly_id: id.clone(),
                    tool_uid: uid.clone(),
                    stickout_mm: tool.overall_length,
                    holder: tool.holder.clone(),
                });
                Some(id)
            } else {
                None
            };
            doc.assignments.push(MachineToolAssignment {
                machine_id: machine_id.to_owned(),
                tool_uid: uid.clone(),
                assembly_id: asm_id,
                t_number: tool.id,
                tool_change_gcode: tool.tool_change_gcode.clone(),
            });
            for preset in &tool.presets {
                let raw_mat = if preset.material.trim().is_empty() {
                    preset.name.trim()
                } else {
                    preset.material.trim()
                };
                let mat_id = if preset.cutting.is_some() {
                    raw_mat.to_owned()
                } else {
                    materials
                        .find_by_id_or_name(raw_mat)
                        .map(|m| m.id.clone())
                        .filter(|id| !id.is_empty())
                        .unwrap_or_else(|| {
                            if raw_mat.is_empty() {
                                "unspecified".into()
                            } else {
                                raw_mat.to_ascii_lowercase().replace(' ', "-")
                            }
                        })
                };
                let cut = preset.cutting.as_ref();
                doc.cutting_data.push(CuttingData {
                    tool_uid: uid.clone(),
                    material_id: mat_id,
                    machine_id: cut.and_then(|r| r.machine_id.clone()),
                    spindle_rpm: preset.spindle_rpm,
                    feed_rate: preset.feed_rate,
                    plunge_rate: preset.plunge_rate,
                    step_down_mm: cut.map_or_else(
                        || (tool.shape.diameter() * 0.5).max(0.1),
                        |r| r.step_down_mm,
                    ),
                    stepover_ratio: cut.map_or(0.4, |r| r.stepover_ratio),
                    coolant: preset.coolant,
                });
            }
        }
        doc
    }

    pub fn export_json(&self) -> Result<String> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn import_json(json: &str) -> Result<Self> {
        let doc: Self = serde_json::from_str(json).context("Parse tool library JSON")?;
        doc.validate()?;
        Ok(doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HolderOrigin;

    #[test]
    fn same_tool_uid_resolves_different_t_numbers_on_two_machines_and_materials() {
        let def = ToolDefinition {
            tool_uid: "em-6mm-3f".into(),
            name: "6mm 3-Flute Carbide".into(),
            group: "End Mills".into(),
            shape: ToolShape::FlatEnd {
                diameter: 6.0,
                flute_length: 18.0,
            },
            flutes: 3,
            shank_diameter: 6.0,
            overall_length: 50.0,
            notes: "Alu & Hardwood".into(),
        };
        let doc = ToolLibraryDocument {
            schema_version: TOOL_LIBRARY_SCHEMA_VERSION,
            tools: vec![def.clone()],
            assemblies: vec![ToolAssembly {
                assembly_id: "er20-short".into(),
                tool_uid: "em-6mm-3f".into(),
                stickout_mm: 32.0,
                holder: Some(ToolHolder {
                    name: "ER20".into(),
                    profile: vec![(0.0, 16.0), (25.0, 16.0)],
                    origin: HolderOrigin::HolderFaceAtOverallLength,
                }),
            }],
            cutting_data: vec![
                CuttingData {
                    tool_uid: "em-6mm-3f".into(),
                    material_id: "al-6061".into(),
                    machine_id: None,
                    spindle_rpm: 12000.0,
                    feed_rate: 1800.0,
                    plunge_rate: 450.0,
                    step_down_mm: 2.0,
                    stepover_ratio: 0.35,
                    coolant: Coolant::Mist,
                },
                CuttingData {
                    tool_uid: "em-6mm-3f".into(),
                    material_id: "hardwood".into(),
                    machine_id: Some("router-b".into()),
                    spindle_rpm: 18000.0,
                    feed_rate: 3600.0,
                    plunge_rate: 900.0,
                    step_down_mm: 4.0,
                    stepover_ratio: 0.45,
                    coolant: Coolant::None,
                },
            ],
            assignments: vec![
                MachineToolAssignment {
                    machine_id: "mill-a".into(),
                    tool_uid: "em-6mm-3f".into(),
                    assembly_id: Some("er20-short".into()),
                    t_number: 4,
                    tool_change_gcode: Some("G43 H4".into()),
                },
                MachineToolAssignment {
                    machine_id: "router-b".into(),
                    tool_uid: "em-6mm-3f".into(),
                    assembly_id: None,
                    t_number: 12,
                    tool_change_gcode: None,
                },
            ],
        };

        let on_mill = doc
            .resolve_for_machine("em-6mm-3f", "al-6061", "mill-a")
            .unwrap();
        assert_eq!(on_mill.tool.id, 4);
        assert_eq!(on_mill.tool.overall_length, 32.0);
        assert!(on_mill.tool.holder.is_some());
        let c1 = on_mill.cutting.unwrap();
        assert_eq!(c1.feed_rate, 1800.0);
        assert!((c1.chip_load_mm(&def) - 0.05).abs() < 1e-9);

        let on_router = doc
            .resolve_for_machine("em-6mm-3f", "hardwood", "router-b")
            .unwrap();
        assert_eq!(on_router.tool.id, 12);
        assert_eq!(on_router.tool.overall_length, 50.0);
        assert!(on_router.tool.holder.is_none());
        let c2 = on_router.cutting.unwrap();
        assert_eq!(c2.feed_rate, 3600.0);
        assert!((c2.surface_speed_m_min(&def) - (std::f64::consts::PI * 6.0 * 18.0)).abs() < 1e-6);

        // JSON export/import roundtrip preserves full structure
        let json = doc.export_json().unwrap();
        let reloaded = ToolLibraryDocument::import_json(&json).unwrap();
        assert_eq!(reloaded, doc);
    }

    #[test]
    fn ambiguous_recipes_and_magazine_slots_are_rejected() {
        let legacy = Tool::flat_end(7, "End mill", 6., 18.);
        let doc =
            ToolLibraryDocument::from_legacy_tools(&[legacy], "A", &MaterialLibrary::default());
        let mut bad = doc.clone();
        let mut conflicting = bad.cutting_data[0].clone();
        conflicting.feed_rate *= 2.;
        bad.cutting_data.push(conflicting);
        assert!(bad.validate().is_err(), "ambiguous feed for one material");
        let mut bad = doc.clone();
        let mut conflicting = bad.assignments[0].clone();
        conflicting.t_number = 8;
        bad.assignments.push(conflicting);
        assert!(bad.validate().is_err(), "ambiguous slot for one tool");
        let mut bad = doc;
        bad.cutting_data[0].machine_id = Some(" ".into());
        assert!(bad.validate().is_err());
    }

    #[test]
    fn machine_recipes_override_generic_feeds_and_select_project_material() {
        let tool = Tool::flat_end(7, "End mill", 6., 18.);
        let mut doc =
            ToolLibraryDocument::from_legacy_tools(&[tool], "A", &MaterialLibrary::default());
        let mut other = doc.assignments[0].clone();
        other.machine_id = "B".into();
        other.t_number = 12;
        doc.assignments.push(other);
        let mut local = doc
            .cutting_data
            .iter()
            .find(|c| c.material_id == "hardwood")
            .unwrap()
            .clone();
        let original = local.feed_rate;
        local.machine_id = Some("B".into());
        local.feed_rate = 1234.5;
        doc.cutting_data.push(local);
        for (machine, number, feed) in [("A", 7, original), ("B", 12, 1234.5)] {
            for material in ["hardwood", "al-6061"] {
                let resolved = doc
                    .resolve_for_machine("legacy-tool-7", material, machine)
                    .unwrap();
                let t = resolved.tool;
                assert_eq!(t.id, number);
                assert_eq!(t.presets.len(), 5);
                let selected = &t.presets[t.default_preset.unwrap()];
                assert_eq!(selected.material, material);
                assert_eq!(selected.feed_rate, resolved.cutting.unwrap().feed_rate);
                assert_eq!(
                    t.presets
                        .iter()
                        .find(|p| p.material == "hardwood")
                        .unwrap()
                        .feed_rate,
                    feed
                );
            }
        }
        let unknown = doc
            .resolve_for_machine("legacy-tool-7", "unknown", "A")
            .unwrap();
        assert!(unknown.cutting.is_none() && unknown.tool.default_preset.is_none());
    }

    #[test]
    fn project_preserves_resolved_machine_data_through_json_and_export() {
        let mut tool = Tool::flat_end(7, "End mill", 6., 18.);
        tool.presets.truncate(1);
        let materials = MaterialLibrary::default();
        let mut doc = ToolLibraryDocument::from_legacy_tools(&[tool], "router", &materials);
        let def = &mut doc.tools[0];
        def.tool_uid = "mill-001".into();
        def.group = "Wood".into();
        def.notes = "Keep this identity".into();
        doc.assignments[0].tool_uid = def.tool_uid.clone();
        doc.assignments[0].assembly_id = Some("short".into());
        doc.assemblies.push(ToolAssembly {
            assembly_id: "short".into(),
            tool_uid: def.tool_uid.clone(),
            stickout_mm: 24.,
            holder: None,
        });
        let preset = &mut doc.cutting_data[0];
        preset.tool_uid = def.tool_uid.clone();
        preset.machine_id = Some("router".into());
        preset.material_id = "custom-POM".into();
        preset.step_down_mm = 0.7;
        preset.stepover_ratio = 0.27;
        let project = doc.assigned_tools("router", Some("custom-POM")).unwrap();
        let mut tools: Vec<Tool> =
            serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
        assert_eq!(tools[0].overall_length, 24.);
        tools[0].id = 15;
        doc.assignments[0].t_number = 15;
        assert_eq!(
            ToolLibraryDocument::from_legacy_tools(&tools, "router", &materials),
            doc
        );
        let drag = Tool::diamond_drag(8, "Drag", 90., 0.1, 0.5);
        let lib = ToolLibraryDocument::from_legacy_tools(&[drag], "router", &materials);
        let tools = lib.assigned_tools("router", None).unwrap();
        assert_eq!(tools[0].flutes, 0);
        assert_eq!(tools[0].presets[0].spindle_rpm, 0.);
    }

    #[test]
    fn cutting_profiles_round_trip_with_explicit_angle_conventions() {
        use ToolShape::*;
        // (profile, height above tip, expected radius in mm)
        let cases = [
            (
                FlatEnd {
                    diameter: 6.,
                    flute_length: 10.,
                },
                0.,
                3.,
            ),
            (
                BallEnd {
                    diameter: 10.,
                    flute_length: 10.,
                },
                2.,
                4.,
            ),
            (
                BullNose {
                    diameter: 6.,
                    corner_radius: 1.,
                    flute_length: 10.,
                },
                0.,
                2.,
            ),
            (
                ChamferMill {
                    tip_diameter: 0.,
                    diameter: 6.,
                    taper_angle: 90.,
                    flute_length: 10.,
                },
                2.,
                2.,
            ),
            (
                ChamferMill {
                    tip_diameter: 0.2,
                    diameter: 6.,
                    taper_angle: 60.,
                    flute_length: 10.,
                },
                3f64.sqrt(),
                1.1,
            ),
            (
                TaperedMill {
                    tip_diameter: 1.,
                    taper_angle: 30.,
                    flute_length: 10.,
                },
                3f64.sqrt(),
                1.5,
            ),
            (
                TaperedBallNose {
                    tip_radius: 2.,
                    side_angle_deg: 30.,
                    flute_length: 10.,
                },
                1.,
                3f64.sqrt(),
            ),
            (
                Lollipop {
                    diameter: 10.,
                    neck_diameter: 4.,
                    flute_length: 12.,
                },
                0.,
                0.,
            ),
            (
                Lollipop {
                    diameter: 10.,
                    neck_diameter: 4.,
                    flute_length: 12.,
                },
                10.,
                2.,
            ),
            (
                Dovetail {
                    diameter: 10.,
                    width: 2.,
                    angle: 30.,
                    flute_length: 10.,
                },
                3f64.sqrt(),
                4.,
            ),
            (
                Dovetail {
                    diameter: 10.,
                    width: 2.,
                    angle: 30.,
                    flute_length: 10.,
                },
                8.,
                5. - 2. / 3f64.sqrt(),
            ),
        ];
        let mut tool = Tool::flat_end(1, "Profil", 10., 12.);
        for (shape, h, r) in cases {
            tool.shape = shape.clone();
            let doc = ToolLibraryDocument::from_legacy_tools(
                std::slice::from_ref(&tool),
                "A",
                &MaterialLibrary::default(),
            );
            let decoded = ToolLibraryDocument::import_json(&doc.export_json().unwrap()).unwrap();
            assert_eq!(decoded.tools[0].shape, shape);
            assert!(
                (decoded.tools[0].shape.cutter_radius_at(h) - r).abs() < 1e-10,
                "{shape:?}"
            );
        }
    }

    #[test]
    fn invalid_angles_tips_and_holders_are_rejected_on_import() {
        use ToolShape::*;
        let mut tool = Tool::flat_end(1, "Frez", 6., 12.);
        tool.holder = Some(ToolHolder {
            name: "H".into(),
            origin: HolderOrigin::default(),
            profile: vec![(2., 3.), (1., 4.)],
        });
        let mut doc =
            ToolLibraryDocument::from_legacy_tools(&[tool], "A", &MaterialLibrary::default());
        assert!(doc.validate().is_err());
        doc.assemblies[0].holder = None;
        assert!(doc.validate().is_ok());
        for shape in [
            BullNose {
                diameter: 6.,
                corner_radius: 4.,
                flute_length: 10.,
            },
            ChamferMill {
                tip_diameter: 8.,
                diameter: 6.,
                taper_angle: 90.,
                flute_length: 10.,
            },
            ChamferMill {
                tip_diameter: 0.,
                diameter: 6.,
                taper_angle: 180.,
                flute_length: 10.,
            },
            TaperedMill {
                tip_diameter: 1.,
                taper_angle: 90.,
                flute_length: 10.,
            },
            TaperedBallNose {
                tip_radius: -1.,
                side_angle_deg: 5.,
                flute_length: 10.,
            },
            Lollipop {
                diameter: 10.,
                neck_diameter: 11.,
                flute_length: 10.,
            },
            Dovetail {
                diameter: 6.,
                width: 5.,
                angle: 60.,
                flute_length: 10.,
            },
        ] {
            doc.tools[0].shape = shape;
            assert!(
                ToolLibraryDocument::import_json(&serde_json::to_string(&doc).unwrap()).is_err()
            );
        }
    }

    #[test]
    fn legacy_migration_maps_materials_and_rejects_bad_library_entries() {
        let mut legacy = Tool::flat_end(7, "Legacy 6mm", 6.0, 20.0);
        legacy.holder = Some(ToolHolder {
            name: "collet".into(),
            profile: vec![(0.0, 12.0), (20.0, 12.0)],
            origin: HolderOrigin::LegacyHolderAtFluteEnd,
        });
        let mats = MaterialLibrary::default();
        let doc = ToolLibraryDocument::from_legacy_tools(&[legacy], "default-mill", &mats);
        doc.validate().unwrap();
        let resolved = doc
            .resolve_for_machine("legacy-tool-7", "al-6061", "default-mill")
            .unwrap();
        assert_eq!(resolved.tool.id, 7);
        assert!(resolved.cutting.is_some());

        // Duplicate T-number on same machine is rejected
        let mut bad = doc.clone();
        bad.assignments.push(MachineToolAssignment {
            machine_id: "default-mill".into(),
            tool_uid: "legacy-tool-7".into(),
            assembly_id: None,
            t_number: 7,
            tool_change_gcode: None,
        });
        assert!(bad.validate().is_err());

        // Unknown future schema version is rejected on JSON import
        let future = format!(
            r#"{{"schema_version":{}}}"#,
            TOOL_LIBRARY_SCHEMA_VERSION + 1
        );
        assert!(ToolLibraryDocument::import_json(&future).is_err());
    }

    #[test]
    fn apply_to_job_remaps_t_numbers_across_machines_preserves_overrides_and_rolls_back_on_conflict()
    {
        let def1 = ToolDefinition {
            tool_uid: "em-6mm".into(),
            name: "6mm End Mill".into(),
            group: "End Mills".into(),
            shape: ToolShape::FlatEnd {
                diameter: 6.0,
                flute_length: 18.0,
            },
            flutes: 3,
            shank_diameter: 6.0,
            overall_length: 50.0,
            notes: String::new(),
        };
        let def2 = ToolDefinition {
            tool_uid: "ball-4mm".into(),
            name: "4mm Ball End".into(),
            group: "Ball".into(),
            shape: ToolShape::BallEnd {
                diameter: 4.0,
                flute_length: 12.0,
            },
            flutes: 2,
            shank_diameter: 4.0,
            overall_length: 45.0,
            notes: String::new(),
        };
        let doc = ToolLibraryDocument {
            schema_version: TOOL_LIBRARY_SCHEMA_VERSION,
            tools: vec![def1, def2],
            assemblies: Vec::new(),
            cutting_data: vec![
                CuttingData {
                    tool_uid: "em-6mm".into(),
                    material_id: "al-6061".into(),
                    machine_id: None,
                    spindle_rpm: 12000.0,
                    feed_rate: 1500.0,
                    plunge_rate: 400.0,
                    step_down_mm: 2.0,
                    stepover_ratio: 0.4,
                    coolant: Coolant::Mist,
                },
                CuttingData {
                    tool_uid: "em-6mm".into(),
                    material_id: "al-6061".into(),
                    machine_id: Some("router-b".into()),
                    spindle_rpm: 18000.0,
                    feed_rate: 2800.0,
                    plunge_rate: 700.0,
                    step_down_mm: 1.5,
                    stepover_ratio: 0.35,
                    coolant: Coolant::None,
                },
            ],
            assignments: vec![
                MachineToolAssignment {
                    machine_id: "mill-a".into(),
                    tool_uid: "em-6mm".into(),
                    assembly_id: None,
                    t_number: 1,
                    tool_change_gcode: None,
                },
                MachineToolAssignment {
                    machine_id: "mill-a".into(),
                    tool_uid: "ball-4mm".into(),
                    assembly_id: None,
                    t_number: 2,
                    tool_change_gcode: None,
                },
                MachineToolAssignment {
                    machine_id: "router-b".into(),
                    tool_uid: "em-6mm".into(),
                    assembly_id: None,
                    t_number: 11,
                    tool_change_gcode: None,
                },
                MachineToolAssignment {
                    machine_id: "router-b".into(),
                    tool_uid: "ball-4mm".into(),
                    assembly_id: None,
                    t_number: 12,
                    tool_change_gcode: None,
                },
            ],
        };

        let mut job = crate::Job {
            material_id: Some("al-6061".into()),
            tools: doc.assigned_tools("mill-a", Some("al-6061")).unwrap(),
            ..crate::Job::default()
        };
        job.machine.name = "Router B".into();
        job.machine.id = "router-b".into();
        job.operations.push(crate::Operation {
            id: "op-1".into(),
            name: "Rough".into(),
            tool_id: 1,
            strategy: "Adaptive Clearing".into(),
            params: serde_json::json!({}),
            spindle_speed: 14000.0,
            feed_rate: 999.0, // local custom override
            plunge_rate: 222.0,
            coolant: Coolant::Flood,
            gcode_command: String::new(),
            stock_to_leave: 0.2,
            leads: Default::default(),
            enabled: true,
        });
        job.operations.push(crate::Operation {
            id: "op-2".into(),
            name: "Finish".into(),
            tool_id: 2,
            strategy: "Outline V-Carve".into(),
            params: serde_json::json!({"flat_bottom":{"clearing":{"tool_id":1}}}),
            spindle_speed: 16000.0,
            feed_rate: 777.0,
            plunge_rate: 150.0,
            coolant: Coolant::None,
            gcode_command: String::new(),
            stock_to_leave: 0.0,
            leads: Default::default(),
            enabled: true,
        });

        let updated = doc.apply_to_job(&mut job).unwrap();
        assert_eq!(updated, 2);
        assert_eq!(job.tools[0].id, 11);
        assert_eq!(job.tools[1].id, 12);
        assert_eq!(job.operations[0].tool_id, 11);
        assert_eq!(job.operations[1].tool_id, 12);
        assert_eq!(
            job.operations[1].params.pointer("/flat_bottom/clearing/tool_id"),
            Some(&serde_json::json!(11))
        );
        // Local operation feed/plunge overrides preserved
        assert_eq!(job.operations[0].feed_rate, 999.0);
        assert_eq!(job.operations[0].plunge_rate, 222.0);
        assert_eq!(job.operations[1].feed_rate, 777.0);
        // Resolved machine-specific cutting preset updated on tool
        let preset_idx = job.tools[0].default_preset.unwrap();
        assert_eq!(job.tools[0].presets[preset_idx].feed_rate, 2800.0);

        // Collision rollback: add an unlinked project tool already sitting at T1 on mill-a
        job.machine.name = "mill-a".into();
        job.machine.id.clear();
        job.tools.push(Tool::flat_end(1, "Unlinked T1", 3.0, 10.0));
        let snapshot_before = job.state_snapshot().unwrap();
        let err = doc.apply_to_job(&mut job).unwrap_err();
        assert!(err.to_string().contains("T1"), "unexpected err: {err}");
        assert_eq!(
            job.state_snapshot().unwrap(),
            snapshot_before,
            "job must remain untouched on T-number collision"
        );
    }
}
