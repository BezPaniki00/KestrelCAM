use serde::{Deserialize, Serialize};

/// A material entry with recommended cutting parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Material {
    /// Stable material identifier (e.g. `"al-6061"`).
    #[serde(default)]
    pub id: String,
    /// Display name (e.g. "6061 Aluminum", "HDPE Plastic").
    pub name: String,
    /// Material category for grouping in the UI.
    pub category: MaterialCategory,
    /// Recommended surface speed [m/min] for carbide tooling.
    pub surface_speed: f64,
    /// Recommended chip load per tooth [mm/tooth] for a typical end mill.
    pub chip_load: f64,
    /// Maximum recommended depth of cut as fraction of tool diameter.
    pub max_doc_ratio: f64,
    /// Maximum recommended width of cut as fraction of tool diameter.
    pub max_woc_ratio: f64,
}

/// Broad material category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialCategory {
    Aluminum,
    Steel,
    Plastic,
    Wood,
    Foam,
    Brass,
    Composite,
}

impl Material {
    /// Compute spindle RPM for a given tool diameter [mm].
    ///
    /// `RPM = (surface_speed × 1000) / (π × diameter)`
    pub fn rpm_for_diameter(&self, diameter: f64) -> f64 {
        (self.surface_speed * 1000.0) / (std::f64::consts::PI * diameter)
    }

    /// Compute feed rate [mm/min] given tool diameter, flute count, and RPM.
    ///
    /// `feed = chip_load × flutes × RPM`
    pub fn feed_rate(&self, flutes: u32, rpm: f64) -> f64 {
        self.chip_load * flutes as f64 * rpm
    }
}

/// A library of materials with default entries for common hobbyist materials.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialLibrary {
    pub materials: Vec<Material>,
}

impl Default for MaterialLibrary {
    fn default() -> Self {
        MaterialLibrary {
            materials: vec![
                Material {
                    id: "al-6061".into(),
                    name: "6061 Aluminum".into(),
                    category: MaterialCategory::Aluminum,
                    surface_speed: 200.0,
                    chip_load: 0.05,
                    max_doc_ratio: 1.0,
                    max_woc_ratio: 0.4,
                },
                Material {
                    id: "al-7075".into(),
                    name: "7075 Aluminum".into(),
                    category: MaterialCategory::Aluminum,
                    surface_speed: 180.0,
                    chip_load: 0.04,
                    max_doc_ratio: 0.8,
                    max_woc_ratio: 0.35,
                },
                Material {
                    id: "steel-1018".into(),
                    name: "Mild Steel (1018)".into(),
                    category: MaterialCategory::Steel,
                    surface_speed: 80.0,
                    chip_load: 0.03,
                    max_doc_ratio: 0.5,
                    max_woc_ratio: 0.25,
                },
                Material {
                    id: "hdpe".into(),
                    name: "HDPE Plastic".into(),
                    category: MaterialCategory::Plastic,
                    surface_speed: 300.0,
                    chip_load: 0.10,
                    max_doc_ratio: 2.0,
                    max_woc_ratio: 0.5,
                },
                Material {
                    id: "acetal".into(),
                    name: "Acetal (Delrin)".into(),
                    category: MaterialCategory::Plastic,
                    surface_speed: 250.0,
                    chip_load: 0.08,
                    max_doc_ratio: 1.5,
                    max_woc_ratio: 0.5,
                },
                Material {
                    id: "hardwood".into(),
                    name: "Hardwood (Maple/Oak)".into(),
                    category: MaterialCategory::Wood,
                    surface_speed: 350.0,
                    chip_load: 0.12,
                    max_doc_ratio: 2.0,
                    max_woc_ratio: 0.5,
                },
                Material {
                    id: "softwood".into(),
                    name: "Softwood (Pine)".into(),
                    category: MaterialCategory::Wood,
                    surface_speed: 450.0,
                    chip_load: 0.15,
                    max_doc_ratio: 3.0,
                    max_woc_ratio: 0.6,
                },
                Material {
                    id: "wax".into(),
                    name: "Machinable Wax".into(),
                    category: MaterialCategory::Foam,
                    surface_speed: 500.0,
                    chip_load: 0.20,
                    max_doc_ratio: 3.0,
                    max_woc_ratio: 0.8,
                },
                Material {
                    id: "brass-360".into(),
                    name: "Brass (360)".into(),
                    category: MaterialCategory::Brass,
                    surface_speed: 120.0,
                    chip_load: 0.04,
                    max_doc_ratio: 0.8,
                    max_woc_ratio: 0.3,
                },
            ],
        }
    }
}

impl MaterialLibrary {
    /// Look up a material by exact stable `id` first, then case-insensitive name.
    pub fn find_by_id_or_name(&self, query: &str) -> Option<&Material> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.materials
            .iter()
            .find(|m| !m.id.is_empty() && m.id == trimmed)
            .or_else(|| {
                self.materials
                    .iter()
                    .find(|m| m.name.eq_ignore_ascii_case(trimmed))
            })
    }

    /// Reject empty names, duplicate non-empty IDs, and duplicate case-insensitive names.
    pub fn validate_identities(&self) -> anyhow::Result<()> {
        let mut ids = std::collections::BTreeSet::new();
        let mut names = std::collections::BTreeSet::new();
        for m in &self.materials {
            let name = m.name.trim();
            anyhow::ensure!(!name.is_empty(), "Material name cannot be empty");
            anyhow::ensure!(
                names.insert(name.to_ascii_lowercase()),
                "Duplicate material name: {name}"
            );
            let id = m.id.trim();
            if !id.is_empty() {
                anyhow::ensure!(
                    ids.insert(id.to_string()),
                    "Duplicate material ID: {id}"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpm_calculation() {
        let al = &MaterialLibrary::default().materials[0]; // 6061 Aluminum
        let rpm = al.rpm_for_diameter(6.0);
        // 200*1000 / (π*6) ≈ 10610
        assert!((rpm - 10610.0).abs() < 100.0);
    }

    #[test]
    fn feed_calculation() {
        let al = &MaterialLibrary::default().materials[0];
        let rpm = 10000.0;
        let feed = al.feed_rate(2, rpm);
        // 0.05 * 2 * 10000 = 1000
        assert!((feed - 1000.0).abs() < 0.01);
    }

    #[test]
    fn material_library_serde_roundtrip() {
        let lib = MaterialLibrary::default();
        let json = serde_json::to_string(&lib).unwrap();
        let decoded: MaterialLibrary = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.materials.len(), lib.materials.len());
        assert_eq!(decoded.materials[0].name, "6061 Aluminum");
        assert_eq!(decoded.materials[0].id, "al-6061");
    }

    #[test]
    fn find_by_id_or_name_supports_legacy_json_and_slug_ids() {
        let lib = MaterialLibrary::default();
        assert_eq!(lib.find_by_id_or_name("al-6061").unwrap().name, "6061 Aluminum");
        assert_eq!(lib.find_by_id_or_name("6061 aluminum").unwrap().id, "al-6061");
        assert!(lib.find_by_id_or_name("unknown").is_none());

        let legacy = r#"{"name":"Custom Wood","category":"Wood","surface_speed":300.0,"chip_load":0.1,"max_doc_ratio":1.0,"max_woc_ratio":0.5}"#;
        let parsed: Material = serde_json::from_str(legacy).unwrap();
        assert!(parsed.id.is_empty());

        lib.validate_identities().unwrap();
        let mut dup = lib.clone();
        dup.materials[1].id = dup.materials[0].id.clone();
        assert!(dup.validate_identities().is_err());
    }
}
