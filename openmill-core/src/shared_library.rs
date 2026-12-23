//! Team-shared tool library packages with integrity checksum, read-only guard,
//! editable fork, and non-destructive merge (Etap E15C).

use crate::{Material, MaterialLibrary, ToolLibraryDocument};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryAccessMode {
    ReadOnly,
    Editable,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeReport {
    pub added_tools: usize,
    pub added_assemblies: usize,
    pub added_cutting_data: usize,
    pub added_assignments: usize,
    pub added_materials: usize,
    pub preserved_existing: usize,
}

/// Checksummed portable team package wrapping a [`ToolLibraryDocument`]
/// and optional custom [`Material`] presets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedLibraryPackage {
    pub package_id: String,
    pub version: String,
    pub access_mode: LibraryAccessMode,
    pub source_origin: String,
    pub library: ToolLibraryDocument,
    #[serde(default)]
    pub materials: Vec<Material>,
    /// 64-bit FNV-1a integrity digest hex (`16` chars) sealed over serialized payload fields.
    pub fnv1a64_checksum: String,
}

// Legacy documents may omit the stable ID. Keep the first entry for a
// given display name or explicit ID, including within a single batch.
fn new_materials<'a>(
    existing: &[Material],
    incoming: &'a [Material],
) -> impl Iterator<Item = &'a Material> {
    let mut names: HashSet<_> = existing.iter().map(|m| m.name.to_ascii_lowercase()).collect();
    let mut ids: HashSet<_> = existing.iter().map(|m| m.id.clone()).collect();
    incoming.iter().filter(move |m| {
        let name = m.name.to_ascii_lowercase();
        if names.contains(&name) || (!m.id.is_empty() && ids.contains(&m.id)) {
            return false;
        }
        names.insert(name);
        ids.insert(m.id.clone());
        true
    })
}

fn fnv1a64_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[derive(Serialize)]
struct DigestView<'a> {
    package_id: &'a str,
    version: &'a str,
    source_origin: &'a str,
    library: &'a ToolLibraryDocument,
    materials: &'a [Material],
}

impl SharedLibraryPackage {
    /// Construct and seal a new shared library package with FNV-1a checksum.
    pub fn new(
        package_id: impl Into<String>,
        version: impl Into<String>,
        access_mode: LibraryAccessMode,
        source_origin: impl Into<String>,
        library: ToolLibraryDocument,
        materials: Vec<Material>,
    ) -> Result<Self> {
        library.validate()?;
        let mut pkg = Self {
            package_id: package_id.into(),
            version: version.into(),
            access_mode,
            source_origin: source_origin.into(),
            library,
            materials,
            fnv1a64_checksum: String::new(),
        };
        ensure!(!pkg.package_id.trim().is_empty(), "package_id cannot be empty");
        ensure!(!pkg.version.trim().is_empty(), "version cannot be empty");
        pkg.seal()?;
        Ok(pkg)
    }

    pub fn compute_checksum(&self) -> Result<String> {
        let view = DigestView {
            package_id: &self.package_id,
            version: &self.version,
            source_origin: &self.source_origin,
            library: &self.library,
            materials: &self.materials,
        };
        let canonical = serde_json::to_vec(&view).context("Serialize package payload")?;
        Ok(fnv1a64_hex(&canonical))
    }

    /// Recompute and lock the FNV-1a digest.
    pub fn seal(&mut self) -> Result<()> {
        self.library.validate()?;
        self.fnv1a64_checksum = self.compute_checksum()?;
        Ok(())
    }

    /// Verify package digest & internal referential integrity.
    pub fn verify_integrity(&self) -> Result<()> {
        let expected = self.compute_checksum()?;
        if self.fnv1a64_checksum != expected {
            bail!(
                "SharedLibraryPackage '{}' integrity check failed (expected {expected}, got {})",
                self.package_id,
                self.fnv1a64_checksum
            );
        }
        self.library.validate()
    }

    /// Create an editable local fork derived from a read-only vendor/team catalog.
    pub fn fork_editable(
        &self,
        new_package_id: impl Into<String>,
        new_version: impl Into<String>,
    ) -> Result<Self> {
        self.verify_integrity()?;
        Self::new(
            new_package_id,
            new_version,
            LibraryAccessMode::Editable,
            format!("fork:{}:{}", self.package_id, self.version),
            self.library.clone(),
            self.materials.clone(),
        )
    }

    /// Non-destructively merge incoming tools, assemblies, cutting recipes, assignments,
    /// and materials into an `Editable` package without overwriting existing local entries.
    pub fn merge_non_destructive(
        &mut self,
        incoming_lib: &ToolLibraryDocument,
        incoming_materials: &[Material],
    ) -> Result<MergeReport> {
        ensure!(
            self.access_mode == LibraryAccessMode::Editable,
            "Cannot merge into ReadOnly package '{}'; call fork_editable() first",
            self.package_id
        );
        incoming_lib.validate()?;
        self.verify_integrity()?;
        // A conflict between two valid magazines may surface only at seal time.
        let mut candidate = self.clone();
        let report = candidate.merge_entries(incoming_lib, incoming_materials)?;
        *self = candidate;
        Ok(report)
    }

    fn merge_entries(&mut self, incoming_lib: &ToolLibraryDocument, incoming_materials: &[Material]) -> Result<MergeReport> {
        let mut report = MergeReport::default();

        let existing_tools: HashSet<String> = self
            .library
            .tools
            .iter()
            .map(|t| t.tool_uid.clone())
            .collect();
        for t in &incoming_lib.tools {
            if existing_tools.contains(&t.tool_uid) {
                report.preserved_existing += 1;
            } else {
                self.library.tools.push(t.clone());
                report.added_tools += 1;
            }
        }

        let existing_assemblies: HashSet<String> = self
            .library
            .assemblies
            .iter()
            .map(|a| a.assembly_id.clone())
            .collect();
        for a in &incoming_lib.assemblies {
            if existing_assemblies.contains(&a.assembly_id) {
                report.preserved_existing += 1;
            } else {
                self.library.assemblies.push(a.clone());
                report.added_assemblies += 1;
            }
        }

        let existing_recipes: HashSet<(String, String, Option<String>)> = self
            .library
            .cutting_data
            .iter()
            .map(|c| (c.tool_uid.clone(), c.material_id.clone(), c.machine_id.clone()))
            .collect();
        for c in &incoming_lib.cutting_data {
            let key = (c.tool_uid.clone(), c.material_id.clone(), c.machine_id.clone());
            if existing_recipes.contains(&key) {
                report.preserved_existing += 1;
            } else {
                self.library.cutting_data.push(c.clone());
                report.added_cutting_data += 1;
            }
        }

        let existing_assign: HashSet<(String, u32)> = self
            .library
            .assignments
            .iter()
            .map(|a| (a.machine_id.clone(), a.t_number))
            .collect();
        for a in &incoming_lib.assignments {
            if existing_assign.contains(&(a.machine_id.clone(), a.t_number)) {
                report.preserved_existing += 1;
            } else {
                self.library.assignments.push(a.clone());
                report.added_assignments += 1;
            }
        }

        let additions = new_materials(&self.materials, incoming_materials);
        let before = self.materials.len();
        self.materials.extend(additions.cloned());
        report.added_materials = self.materials.len() - before;
        report.preserved_existing += incoming_materials.len() - report.added_materials;

        self.seal()?;
        Ok(report)
    }

    /// Parse and immediately integrity-verify a JSON shared library package.
    pub fn from_json_verified(json: &str) -> Result<Self> {
        let pkg: Self =
            serde_json::from_str(json).context("Parse SharedLibraryPackage JSON")?;
        pkg.verify_integrity()?;
        Ok(pkg)
    }

    /// Export package materials alongside built-in defaults into a combined [`MaterialLibrary`].
    pub fn merged_material_library(&self) -> MaterialLibrary {
        let mut lib = MaterialLibrary::default();
        let additions = new_materials(&lib.materials, &self.materials);
        lib.materials.extend(additions.cloned());
        lib
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ToolDefinition, ToolShape};

    fn sample_doc(uid: &str, name: &str) -> ToolLibraryDocument {
        ToolLibraryDocument {
            tools: vec![ToolDefinition {
                tool_uid: uid.into(),
                name: name.into(),
                group: "Endmills".into(),
                shape: ToolShape::FlatEnd {
                    diameter: 6.0,
                    flute_length: 18.0,
                },
                flutes: 3,
                shank_diameter: 6.0,
                overall_length: 55.0,
                notes: String::new(),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn shared_package_verifies_checksum_and_detects_tampering() {
        let mut pkg = SharedLibraryPackage::new(
            "vendor-alu-pack",
            "1.0.0",
            LibraryAccessMode::ReadOnly,
            "https://tools.openmill.local/alu.json",
            sample_doc("em6", "6mm ZrN 3F"),
            vec![],
        )
        .expect("seal valid");
        let json = serde_json::to_string(&pkg).unwrap();
        let parsed = SharedLibraryPackage::from_json_verified(&json).expect("verified roundtrip");
        assert_eq!(parsed.package_id, "vendor-alu-pack");

        // Mutating a field without re-sealing must break verify_integrity
        pkg.library.tools[0].name = "Tampered Name".into();
        assert!(pkg.verify_integrity().is_err());
    }

    #[test]
    fn material_merge_keeps_first_id_and_distinct_legacy_names() {
        let mut local = SharedLibraryPackage::new(
            "local", "1", LibraryAccessMode::Editable, "shop",
            sample_doc("t1", "Local"), vec![],
        ).unwrap();
        let material = |id: &str, name: &str| Material {
            id: id.into(),
            name: name.into(),
            ..MaterialLibrary::default().materials[0].clone()
        };
        let batch = [
            material("custom-1", "First"),
            material("custom-1", "Renamed"),
            material("", "Legacy A"),
            material("", "legacy a"),
            material("", "Legacy B"),
        ];
        let report = local.merge_non_destructive(&ToolLibraryDocument::default(), &batch).unwrap();
        assert_eq!((report.added_materials, report.preserved_existing), (3, 2));
        assert_eq!(local.materials[0].name, "First");
        let combined = local.merged_material_library();
        assert!(combined.find_by_id_or_name("Legacy A").is_some());
        assert!(combined.find_by_id_or_name("Legacy B").is_some());
        assert_eq!(combined.find_by_id_or_name("custom-1").unwrap().name, "First");
        let repeat = local.merge_non_destructive(&ToolLibraryDocument::default(), &batch).unwrap();
        assert_eq!((repeat.added_materials, repeat.preserved_existing), (0, 5));
        local.verify_integrity().unwrap();
    }

    #[test]
    fn rejected_assignment_merge_preserves_all_local_data() {
        let mut original = sample_doc("t1", "Local");
        original.assignments.push(crate::MachineToolAssignment {
            machine_id: "router".into(), tool_uid: "t1".into(), t_number: 1,
            assembly_id: None, tool_change_gcode: None,
        });
        let mut incoming = original.clone();
        incoming.assignments[0].t_number = 2;
        incoming.tools.extend(sample_doc("t2", "New").tools);
        let mut local = SharedLibraryPackage::new("local", "1", LibraryAccessMode::Editable,
            "shop", original, vec![]).unwrap();
        let before = serde_json::to_vec(&local).unwrap();
        assert!(local.merge_non_destructive(&incoming, &[]).is_err());
        assert_eq!(local.library.tools.len(), 1);
        assert_eq!(serde_json::to_vec(&local).unwrap(), before);
        local.verify_integrity().unwrap();
    }

    #[test]
    fn read_only_guard_and_editable_fork_non_destructive_merge() {
        let readonly = SharedLibraryPackage::new(
            "shop-master",
            "2.1.0",
            LibraryAccessMode::ReadOnly,
            "master",
            sample_doc("t1", "Shop T1 Local"),
            vec![],
        )
        .unwrap();

        let mut ro_clone = readonly.clone();
        let incoming = ToolLibraryDocument {
            tools: vec![
                sample_doc("t1", "Incoming T1 Should Not Overwrite").tools.pop().unwrap(),
                sample_doc("t2", "New 3mm Ball").tools.pop().unwrap(),
            ],
            ..Default::default()
        };
        assert!(ro_clone.merge_non_destructive(&incoming, &[]).is_err());

        let mut local_fork = readonly
            .fork_editable("shop-local", "2.1.0-local")
            .expect("fork succeeds");
        let report = local_fork
            .merge_non_destructive(&incoming, &[])
            .expect("editable merge succeeds");
        assert_eq!(report.preserved_existing, 1);
        assert_eq!(report.added_tools, 1);
        assert_eq!(local_fork.library.tools.len(), 2);
        // Existing local entry stayed untouched
        assert_eq!(local_fork.library.tools[0].name, "Shop T1 Local");
        local_fork.verify_integrity().expect("re-sealed after merge");
    }
}
