//! Object clipboard stays within one project so image asset IDs remain valid.
use super::*;
use anyhow::{ensure, Result};
use openmill_core::geometry2d::VectorEntity;

#[derive(Default)]
pub(super) struct ObjectClipboard {
    project: String,
    items: Vec<VectorEntity>,
    groups: Vec<Vec<usize>>,
}

impl OpenMillApp {
    pub(super) fn object_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let selection = &self.design.selected;
        let editable = !selection.is_empty()
            && self
                .job
                .vectors
                .entities
                .iter()
                .filter(|e| selection.contains(&e.id))
                .all(|e| {
                    self.job
                        .vectors
                        .layers
                        .iter()
                        .any(|l| l.id == e.layer_id && l.visible && !l.locked)
                });
        let can_paste = self.active_layer_editable()
            && self.design.clipboard.project == self.job.document_id
            && !self.design.clipboard.items.is_empty();
        let selected = !selection.is_empty();
        if !selected && !can_paste {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let selection = &self.design.selected;
            let groups = &mut self.job.vectors.groups;
            let grouped = groups
                .iter()
                .any(|g| g.iter().any(|m| selection.contains(m)));
            let full = groups
                .iter()
                .filter(|g| g.iter().any(|m| selection.contains(m)))
                .all(|g| g.iter().all(|m| selection.contains(m)));
            if selection.len() >= 2
                && ui
                    .add_enabled(
                        editable && full,
                        egui::Button::new(tr(lang, "Grupuj", "Group")),
                    )
                    .on_hover_text("Ctrl+G")
                    .clicked()
            {
                groups.retain(|g| !g.iter().any(|m| selection.contains(m)));
                groups.push(selection.clone());
            }
            if grouped
                && ui
                    .add_enabled(
                        editable && full,
                        egui::Button::new(tr(lang, "Rozgrupuj", "Ungroup")),
                    )
                    .on_hover_text("Ctrl+Shift+G")
                    .clicked()
            {
                groups.retain(|g| !g.iter().any(|m| selection.contains(m)));
            }
            if ui
                .add_enabled(selected, egui::Button::new(tr(lang, "Kopiuj", "Copy")))
                .on_hover_text("Ctrl+C")
                .clicked()
            {
                let r = self.copy_objects();
                self.design_result(r);
            }
            if ui
                .add_enabled(editable, egui::Button::new(tr(lang, "Wytnij", "Cut")))
                .on_hover_text("Ctrl+X")
                .clicked()
            {
                let r = self.remove_objects(true);
                self.design_result(r);
            }
            if ui
                .add_enabled(can_paste, egui::Button::new(tr(lang, "Wklej", "Paste")))
                .on_hover_text(tr(
                    lang,
                    "Wklej na bieżącej warstwie w tym samym położeniu (Ctrl+V).",
                    "Paste in place on the active layer (Ctrl+V).",
                ))
                .clicked()
            {
                let r = self.paste_objects();
                self.design_result(r);
            }
            if ui
                .add_enabled(
                    editable,
                    egui::Button::new(tr(lang, "Usuń zaznaczone", "Delete selected")),
                )
                .on_hover_text("Del")
                .clicked()
            {
                let r = self.remove_objects(false);
                self.design_result(r);
            }
            if ui
                .add_enabled(
                    editable && self.active_layer_editable(),
                    egui::Button::new(tr(
                        lang,
                        "Przenieś na bieżącą warstwę",
                        "Move to active layer",
                    )),
                )
                .clicked()
            {
                for e in &mut self.job.vectors.entities {
                    if self.design.selected.contains(&e.id) && e.layer_id != self.design.layer {
                        e.layer_id = self.design.layer.clone();
                        e.revision = e.revision.wrapping_add(1);
                    }
                }
            }
        });
    }

    pub(in crate::app) fn select_all_visible_2d(&mut self) {
        self.design.selected = self
            .job
            .vectors
            .entities
            .iter()
            .filter(|e| {
                !self
                    .job
                    .vectors
                    .layers
                    .iter()
                    .any(|l| l.id == e.layer_id && !l.visible)
            })
            .map(|e| e.id.clone())
            .collect();
    }

    pub(in crate::app) fn duplicate_objects(&mut self) -> Result<()> {
        self.copy_objects()?;
        self.paste_objects()
    }

    pub(in crate::app) fn group_selected_2d(&mut self) {
        let selection = &self.design.selected;
        if selection.len() < 2 {
            return;
        }
        let editable = self.job.vectors.entities.iter().filter(|e| selection.contains(&e.id)).all(|e| {
            self.job
                .vectors
                .layers
                .iter()
                .any(|l| l.id == e.layer_id && l.visible && !l.locked)
        });
        let full = self
            .job
            .vectors
            .groups
            .iter()
            .filter(|g| g.iter().any(|m| selection.contains(m)))
            .all(|g| g.iter().all(|m| selection.contains(m)));
        if editable && full {
            self.job
                .vectors
                .groups
                .retain(|g| !g.iter().any(|m| selection.contains(m)));
            self.job.vectors.groups.push(selection.clone());
        }
    }

    pub(in crate::app) fn ungroup_selected_2d(&mut self) {
        let selection = &self.design.selected;
        if selection.is_empty() {
            return;
        }
        let editable = self.job.vectors.entities.iter().filter(|e| selection.contains(&e.id)).all(|e| {
            self.job
                .vectors
                .layers
                .iter()
                .any(|l| l.id == e.layer_id && l.visible && !l.locked)
        });
        let full = self
            .job
            .vectors
            .groups
            .iter()
            .filter(|g| g.iter().any(|m| selection.contains(m)))
            .all(|g| g.iter().all(|m| selection.contains(m)));
        if editable && full {
            self.job
                .vectors
                .groups
                .retain(|g| !g.iter().any(|m| selection.contains(m)));
        }
    }

    pub(in crate::app) fn copy_objects(&mut self) -> Result<()> {
        let items = self
            .job
            .vectors
            .entities
            .iter()
            .filter(|e| self.design.selected.contains(&e.id))
            .cloned()
            .collect::<Vec<_>>();
        ensure!(
            !items.is_empty() && items.len() == self.design.selected.len(),
            tr(self.lang, "Wybierz istniejące obiekty.", "Select existing objects")
        );
        self.design.clipboard = ObjectClipboard {
            project: self.job.document_id.clone(),
            groups: self
                .job
                .vectors
                .groups
                .iter()
                .filter_map(|group| {
                    group
                        .iter()
                        .map(|id| items.iter().position(|e| &e.id == id))
                        .collect::<Option<Vec<_>>>()
                })
                .collect(),
            items,
        };
        Ok(())
    }
    pub(in crate::app) fn paste_objects(&mut self) -> Result<()> {
        let clip = &self.design.clipboard;
        ensure!(
            self.active_layer_editable()
                && self.job.document_id == clip.project
                && !clip.items.is_empty(),
            tr(
                self.lang,
                "Wybierz edytowalną warstwę docelową w tym samym projekcie.",
                "Choose an editable destination in the same project"
            )
        );
        ensure!(
            self.job.vectors.entities.len() + clip.items.len() <= 10_000,
            tr(
                self.lang,
                "Rysunek przekroczyłby limit 10 000 obiektów.",
                "Drawing exceeds 10000 objects"
            )
        );
        for e in &clip.items {
            if let Some(id) = &e.source_image_id {
                self.job.assets.get(id)?;
            }
        }
        let mut ids = Vec::new();
        for mut e in clip.items.iter().cloned() {
            e.id = openmill_core::job::new_entity_id();
            e.layer_id = self.design.layer.clone();
            e.revision = 0;
            ids.push(e.id.clone());
            self.job.vectors.entities.push(e);
        }
        for indices in &clip.groups {
            self.job
                .vectors
                .groups
                .push(indices.iter().map(|&i| ids[i].clone()).collect());
        }
        self.design.selected = ids;
        self.design.fit = true;
        Ok(())
    }
    pub(in crate::app) fn remove_objects(&mut self, cut: bool) -> Result<()> {
        let ids = &self.design.selected;
        for id in ids {
            let doc = &self.job.vectors;
            let entity = doc
                .entities
                .iter()
                .find(|e| e.id == *id)
                .ok_or_else(|| {
                    anyhow::anyhow!(tr(self.lang, "Brak obiektu.", "Missing object"))
                })?;
            ensure!(
                doc.layers
                    .iter()
                    .any(|l| l.id == entity.layer_id && l.visible && !l.locked),
                tr(
                    self.lang,
                    "Warstwa jest zablokowana lub ukryta.",
                    "Layer is locked or hidden"
                )
            );
            for op in &self.job.operations {
                let used = ["vector_ids", "boundary_vector_ids"].iter().any(|key| {
                    op.params
                        .get(*key)
                        .and_then(|v| v.as_array())
                        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(id)))
                });
                ensure!(
                    !used,
                    "{} — {} „{}”",
                    entity.name,
                    tr(
                        self.lang,
                        "obiekt używany przez operację",
                        "used by operation"
                    ),
                    op.name
                );
            }
            for component in &self.job.relief.components {
                if let ReliefSource::VectorShape { vector_ids, .. } = &component.source {
                    ensure!(
                        !vector_ids.contains(id),
                        "{} — {} „{}”",
                        entity.name,
                        tr(self.lang, "obiekt używany przez relief", "used by relief"),
                        component.name
                    );
                }
            }
        }
        if cut {
            self.copy_objects()?;
        }
        self.job.vectors.groups.retain_mut(|g| {
            g.retain(|id| !self.design.selected.contains(id));
            g.len() > 1
        });
        self.job
            .vectors
            .entities
            .retain(|e| !self.design.selected.contains(&e.id));
        self.design.selected.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_roundtrip_without_cam_change_and_paste_has_new_ids() {
        let mut app = OpenMillApp::initial_state(None, None);
        let a = app
            .job
            .vectors
            .add("A", vec![Path2::rectangle(0., 0., 3., 3.).unwrap()]);
        let b = app
            .job
            .vectors
            .add("B", vec![Path2::rectangle(5., 0., 3., 3.).unwrap()]);
        let before = app.job.toolpath_snapshot().unwrap();
        app.job.vectors.groups.push(vec![a.clone(), b.clone()]);
        assert_eq!(before, app.job.toolpath_snapshot().unwrap());
        select(&mut app.design.selected, &app.job.vectors.groups, &b, false);
        assert_eq!(app.design.selected, vec![b.clone(), a.clone()]);
        app.copy_objects().unwrap();
        app.paste_objects().unwrap();
        assert_eq!(app.job.vectors.groups.len(), 2);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("groups.omp");
        crate::bundle::save_bundle(&file, &app.job, None).unwrap();
        let restored = crate::bundle::load_bundle(&file).unwrap().job;
        assert_eq!(restored.vectors.groups, app.job.vectors.groups);
        app.remove_objects(false).unwrap();
        assert_eq!(app.job.vectors.groups, vec![vec![a.clone(), b.clone()]]);
        app.job.vectors.groups.push(vec![a, b]);
        assert!(app.job.validate_document().is_err());
    }

    #[test]
    fn copy_retains_curves_and_cut_respects_references_and_locks() {
        let mut app = OpenMillApp::initial_state(None, None);
        let id = app
            .job
            .vectors
            .add("R", vec![Path2::ellipse([1., 2.], [3., 1.])]);
        app.design.selected = vec![id.clone()];
        app.job.vectors.layers[0].locked = true;
        assert!(app.remove_objects(true).is_err());
        app.copy_objects().unwrap();
        assert!(app.paste_objects().is_err());
        app.job.vectors.layers[0].locked = false;
        app.add_operation_with_strategy("Outline V-Carve");
        app.job.operations.last_mut().unwrap().params = serde_json::json!({"vector_ids":[&id]});
        app.design.selected = vec![id.clone()];
        assert!(app.remove_objects(true).is_err());
        app.paste_objects().unwrap();
        let v = &app.job.vectors.entities;
        assert_ne!(v[0].id, v[1].id);
        assert_eq!(v[0].paths, v[1].paths);
        app.remove_objects(true).unwrap();
        assert_eq!(app.job.vectors.entities[0].id, id);
        assert_eq!(app.job.vectors.entities.len(), 1);
        app.job.document_id = "other".into();
        assert!(app.paste_objects().is_err());
    }
}
