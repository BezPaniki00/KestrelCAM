//! Immutable raster sources. Asset identity changes when pixels change;
//! snapshots and workers share source bytes through Arc.
use crate::RasterImage;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AssetStore(BTreeMap<String, Arc<RasterImage>>);
impl AssetStore {
    pub fn insert(&mut self, image: RasterImage) -> Result<String> {
        image.validate()?;
        if let Some((id, _)) = self
            .0
            .iter()
            .find(|(_, existing)| existing.as_ref() == &image)
        {
            return Ok(id.clone());
        }
        let id = format!("image-{}", crate::job::new_entity_id());
        self.0.insert(id.clone(), Arc::new(image));
        Ok(id)
    }
    pub fn import(&mut self, id: String, image: RasterImage) -> Result<()> {
        image.validate()?;
        validate_id(&id)?;
        if let Some(existing) = self.0.get(&id) {
            ensure!(
                existing.as_ref() == &image,
                "Immutable asset ID refers to different pixels"
            );
            return Ok(());
        }
        self.0.insert(id, Arc::new(image));
        Ok(())
    }
    pub fn get(&self, id: &str) -> Result<Arc<RasterImage>> {
        validate_id(id)?;
        let image = self
            .0
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Image asset {id} is missing"))?;
        image.validate()?;
        Ok(image)
    }
}
fn validate_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "Invalid image asset ID"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_sources_are_immutable_and_references_cannot_be_paths() {
        let mut store = AssetStore::default();
        let image = RasterImage {
            width: 1,
            height: 1,
            pixels: vec![0],
        };
        let id = store.insert(image.clone()).unwrap();
        assert_eq!(store.insert(image.clone()).unwrap(), id);
        assert!(Arc::ptr_eq(
            &store.get(&id).unwrap(),
            &store.clone().get(&id).unwrap()
        ));
        assert!(store
            .import(
                id.clone(),
                RasterImage {
                    pixels: vec![255],
                    ..image.clone()
                }
            )
            .is_err());
        assert!(store.import("../escape".into(), image).is_err());
        assert_eq!(store.get(&id).unwrap().pixels, [0]);
    }
}
