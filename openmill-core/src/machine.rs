use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use crate::kinematics::MachineConfig;

/// A persistent library of machine configurations.
#[derive(Debug, Default)]
pub struct MachineLibrary {
    pub machines: Vec<MachineConfig>,
    files: Vec<Option<OsString>>,
}

impl MachineLibrary {
    /// Load all machine configurations from the specified directory.
    pub fn load(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        if !dir.exists() {
            fs::create_dir_all(dir)?;
            return Ok(MachineLibrary::default());
        }

        let mut machines = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|ext| ext == "json") {
                let json = fs::read_to_string(&path)?;
                if let Ok(machine) = serde_json::from_str::<MachineConfig>(&json) {
                    machines.push((machine, Some(entry.file_name())));
                }
            }
        }

        machines.sort_by(|a, b| a.0.name.cmp(&b.0.name).then_with(|| a.1.cmp(&b.1)));
        let (machines, files) = machines.into_iter().unzip();
        Ok(MachineLibrary { machines, files })
    }

    pub fn add(&mut self, machine: MachineConfig) {
        self.machines.push(machine);
        self.files.push(None);
    }

    /// Look up a machine by explicit `id`, derived `stable_id()`, or case-insensitive `name`.
    pub fn find_by_id_or_name(&self, query: &str) -> Option<&MachineConfig> {
        let q = query.trim();
        if q.is_empty() {
            return None;
        }
        self.machines
            .iter()
            .find(|m| !m.id.trim().is_empty() && m.id.trim() == q)
            .or_else(|| self.machines.iter().find(|m| m.stable_id() == q))
            .or_else(|| {
                self.machines
                    .iter()
                    .find(|m| m.name.eq_ignore_ascii_case(q))
            })
    }

    /// Reject empty names, duplicate non-empty IDs, and duplicate case-insensitive names.
    pub fn validate_identities(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for m in &self.machines {
            let name = m.name.trim();
            anyhow::ensure!(!name.is_empty(), "Machine name cannot be empty");
            anyhow::ensure!(
                names.insert(name.to_ascii_lowercase()),
                "Duplicate machine name: {name}"
            );
            let id = m.id.trim();
            if !id.is_empty() {
                anyhow::ensure!(
                    ids.insert(id.to_string()),
                    "Duplicate machine ID: {id}"
                );
            }
        }
        Ok(())
    }

    pub fn save_all(&mut self, dir: impl AsRef<Path>) -> Result<()> {
        self.validate_identities()?;
        let dir = dir.as_ref();
        let mut names = BTreeSet::new();
        let mut files = Vec::new();
        for (index, machine) in self.machines.iter().enumerate() {
            let filename = Self::configuration_filename(&machine.name)?;
            anyhow::ensure!(
                names.insert(filename.clone()),
                "Duplicate machine name: {}",
                machine.name
            );
            let file = if let Some(Some(saved)) = self.files.get(index) {
                saved.clone()
            } else {
                anyhow::ensure!(
                    !dir.join(&filename).try_exists()?,
                    "Machine file already exists: {filename}"
                );
                OsString::from(filename)
            };
            files.push(file);
        }
        fs::create_dir_all(dir)?;
        self.files.resize(self.machines.len(), None);
        for (index, (machine, file)) in self.machines.iter().zip(files).enumerate() {
            crate::persistence::write_atomic(
                &dir.join(&file),
                &serde_json::to_vec_pretty(machine)?,
            )
            .with_context(|| format!("Cannot save machine {}", machine.name))?;
            self.files[index] = Some(file);
        }
        Ok(())
    }

    pub fn remove(&mut self, dir: impl AsRef<Path>, index: usize) -> Result<()> {
        anyhow::ensure!(index < self.machines.len(), "Unknown machine index");
        if let Some(Some(file)) = self.files.get(index) {
            remove_file_if_present(&dir.as_ref().join(file))?;
        }
        self.files.resize(self.machines.len(), None);
        self.files.remove(index);
        self.machines.remove(index);
        Ok(())
    }

    fn configuration_filename(name: &str) -> Result<String> {
        let name = name.trim();
        anyhow::ensure!(
            !name.is_empty()
                && !name.ends_with('.')
                && !name
                    .chars()
                    .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c)),
            "Invalid machine name: {name:?}"
        );
        let stem = name.to_lowercase().replace(' ', "_");
        let base = stem.split('.').next().unwrap_or_default();
        anyhow::ensure!(
            !matches!(base, "con" | "prn" | "aux" | "nul")
                && !(base.len() == 4
                    && (base.starts_with("com") || base.starts_with("lpt"))
                    && base.as_bytes()[3].is_ascii_digit()),
            "Reserved machine name: {name:?}"
        );
        Ok(format!("{stem}.json"))
    }

    /// Save a machine configuration to the specified directory.
    pub fn save_machine(dir: impl AsRef<Path>, machine: &MachineConfig) -> Result<()> {
        let dir = dir.as_ref();
        if !dir.exists() {
            fs::create_dir_all(dir)?;
        }

        let path = dir.join(Self::configuration_filename(&machine.name)?);
        crate::persistence::write_atomic(&path, &serde_json::to_vec_pretty(machine)?)
    }

    /// Delete a machine configuration from the specified directory.
    pub fn delete_machine(dir: impl AsRef<Path>, name: &str) -> Result<()> {
        let dir = dir.as_ref();
        let path = dir.join(Self::configuration_filename(name)?);
        remove_file_if_present(&path)
    }
}

fn remove_file_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_a_machine_updates_its_original_file_and_removes_the_correct_entry() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("shop-router.json");
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        fs::write(&original, serde_json::to_vec(&machine).unwrap()).unwrap();

        let mut library = MachineLibrary::load(dir.path()).unwrap();
        library.machines[0].name = "Router in workshop".into();
        library.machines[0].geometry.bodies.push(crate::MachineBody {
            mount: crate::MachineMount::RotaryTable,
            solid: crate::Fixture::new_cylinder("Rotary table", 20., 8., [0., 0., 12.]),
            check_tool: true,
            check_workpiece: false,
        });
        library.save_all(dir.path()).unwrap();
        let mut reopened = MachineLibrary::load(dir.path()).unwrap();
        assert_eq!(reopened.machines.len(), 1);
        assert_eq!(reopened.machines[0].name, "Router in workshop");
        assert_eq!(reopened.machines[0].geometry, library.machines[0].geometry);
        reopened.remove(dir.path(), 0).unwrap();
        assert!(!original.exists());
    }

    #[test]
    fn machine_identity_lookup_slug_fallback_and_duplicate_rejection() {
        let mut m = crate::kinematics::default_machines::default_trunnion_config();
        assert_eq!(m.stable_id(), "hobby-ac-trunnion");
        m.id.clear();
        assert_eq!(m.stable_id(), "hobby-a-c-trunnion");

        let mut lib = MachineLibrary::default();
        lib.add(m);
        let mut m2 = crate::kinematics::default_machines::default_trunnion_config();
        m2.name = "Second Router".into();
        m2.id = "router-2".into();
        lib.add(m2);
        lib.validate_identities().unwrap();
        assert_eq!(lib.find_by_id_or_name("router-2").unwrap().name, "Second Router");
        assert_eq!(
            lib.find_by_id_or_name("hobby-a-c-trunnion").unwrap().name,
            "Hobby A-C Trunnion"
        );
        assert_eq!(
            lib.find_by_id_or_name("second router").unwrap().id,
            "router-2"
        );
        assert!(lib.find_by_id_or_name("missing").is_none());

        // Duplicate explicit ID must fail validation
        lib.machines[0].id = "router-2".into();
        assert!(lib.validate_identities().is_err());

        // Legacy JSON without `id` field deserializes cleanly
        let mut v = serde_json::to_value(crate::kinematics::default_machines::default_trunnion_config()).unwrap();
        v.as_object_mut().unwrap().remove("id");
        let parsed: MachineConfig = serde_json::from_value(v).unwrap();
        assert!(parsed.id.is_empty());
        assert_eq!(parsed.stable_id(), "hobby-a-c-trunnion");
    }
}
