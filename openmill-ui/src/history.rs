//! Undo / redo for `Job` state.
//!
//! Snapshot-based: every frame we serialise the current `Job` and compare
//! against the last committed snapshot. A diff opens a quiet-window — when
//! the job stops changing for [`COMMIT_DEBOUNCE_MS`] the diff is pushed as a
//! single undo step. This coalesces continuous edits (dragging a slider) into
//! one entry while still capturing every discrete change.

use std::collections::VecDeque;
use std::time::Instant;

use openmill_core::Job;

/// Maximum number of past states kept in memory. Each entry is ~a few KB of
/// JSON, so 100 entries ≈ <1 MB.
const MAX_STACK: usize = 100;

/// How long the job must stop changing before the diff is committed as one
/// undo step. Long enough to swallow a slider drag, short enough that a
/// quick discrete edit lands before the user hits Ctrl+Z.
const COMMIT_DEBOUNCE_MS: u128 = 400;

pub struct History {
    past: VecDeque<Vec<u8>>,
    future: Vec<Vec<u8>>,
    /// Bytes of the most-recently committed `Job`. Compared against the live
    /// job each frame to detect changes.
    last_committed: Vec<u8>,
    /// First time we observed an uncommitted diff. `None` while in sync.
    dirty_since: Option<Instant>,
    pending: Option<Vec<u8>>,
}

impl History {
    pub fn new(job: &Job) -> Self {
        Self {
            past: VecDeque::new(),
            future: Vec::new(),
            last_committed: serialize(job),
            dirty_since: None,
            pending: None,
        }
    }

    /// Replace the baseline with `job` and clear all history. Call after
    /// `New Job` / `Open Job` so the prior session isn't reachable via undo.
    pub fn reset(&mut self, job: &Job) {
        self.past.clear();
        self.future.clear();
        self.last_committed = serialize(job);
        self.dirty_since = None;
        self.pending = None;
    }

    /// Call once per frame after the UI has run. Commits any diff that's been
    /// stable for at least `COMMIT_DEBOUNCE_MS`.
    pub fn frame(&mut self, job: &Job) -> &[u8] {
        self.frame_at(job, Instant::now());
        self.pending.as_deref().unwrap_or(&self.last_committed)
    }

    fn frame_at(&mut self, job: &Job, now: Instant) {
        let cur = serialize(job);
        if cur == self.last_committed {
            self.dirty_since = None;
            self.pending = None;
            return;
        }
        self.future.clear();
        if self.pending.as_ref() != Some(&cur) {
            self.pending = Some(cur.clone());
            self.dirty_since = Some(now);
        }
        let started = *self.dirty_since.get_or_insert(now);
        if now.duration_since(started).as_millis() >= COMMIT_DEBOUNCE_MS {
            self.commit(cur);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty() || self.dirty_since.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Prepare the target (e.g. immutable model and stock) before committing
    /// either stack change. A missing dependency leaves the step retryable.
    pub fn try_step<T>(
        &mut self,
        job: &mut Job,
        redo: bool,
        prepare: impl FnOnce(&Job) -> anyhow::Result<T>,
    ) -> anyhow::Result<Option<T>> {
        let cur = job.state_snapshot()?;
        if cur != self.last_committed {
            self.commit(cur);
            if redo {
                return Ok(None);
            }
        }
        let target = if redo { self.future.last() } else { self.past.back() };
        let Some(target) = target else {
            return Ok(None);
        };
        let mut candidate = deserialize(target)?;
        candidate.assets = job.assets.clone();
        let prepared = prepare(&candidate)?;
        if redo {
            let next = self.future.pop().unwrap();
            self.past.push_back(std::mem::replace(&mut self.last_committed, next));
        } else {
            let prev = self.past.pop_back().unwrap();
            self.future.push(std::mem::replace(&mut self.last_committed, prev));
        }
        *job = candidate;
        self.dirty_since = None;
        self.pending = None;
        Ok(Some(prepared))
    }

    pub fn undo(&mut self, job: &mut Job) -> bool {
        matches!(self.try_step(job, false, |_| Ok(())), Ok(Some(())))
    }

    pub fn redo(&mut self, job: &mut Job) -> bool {
        matches!(self.try_step(job, true, |_| Ok(())), Ok(Some(())))
    }

    fn commit(&mut self, new_bytes: Vec<u8>) {
        let prev = std::mem::replace(&mut self.last_committed, new_bytes);
        self.past.push_back(prev);
        if self.past.len() > MAX_STACK {
            self.past.pop_front();
        }
        self.future.clear();
        self.dirty_since = None;
        self.pending = None;
    }
}

fn serialize(job: &Job) -> Vec<u8> {
    job.state_snapshot().unwrap_or_default()
}

fn deserialize(bytes: &[u8]) -> Result<Job, serde_json::Error> {
    serde_json::from_slice(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn continuous_edit_is_one_step_after_a_real_quiet_window() {
        let mut job = Job::default();
        let mut history = History::new(&job);
        let start = Instant::now();
        for index in 0..10 {
            job.name = format!("drag {index}");
            history.frame_at(&job, start + Duration::from_millis(index * 100));
        }
        assert!(history.past.is_empty());
        history.frame_at(&job, start + Duration::from_millis(1400));
        assert_eq!(history.past.len(), 1);
        assert!(history.undo(&mut job));
        assert_eq!(job.name, "Untitled Job");
        assert!(!history.can_undo());
        assert!(history.redo(&mut job));
        assert_eq!(job.name, "drag 9");
    }
    #[test]
    fn an_edit_after_undo_starts_a_new_branch_and_cannot_be_overwritten_by_redo() {
        let mut job = Job::default();
        let mut history = History::new(&job);
        job.name = "first edit".into();
        assert!(history.undo(&mut job));
        assert!(history.can_redo());
        job.name = "new branch".into();
        assert!(!history.redo(&mut job));
        assert_eq!(job.name, "new branch");
        assert!(!history.can_redo());
        assert!(history.undo(&mut job));
        assert_eq!(job.name, "Untitled Job");
    }
    #[test]
    fn undo_keeps_both_immutable_image_revisions_available() {
        let mut job = Job::default();
        let first = job
            .assets
            .insert(openmill_core::RasterImage {
                width: 1,
                height: 1,
                pixels: vec![0],
            })
            .unwrap();
        job.operations.push(serde_json::from_value(serde_json::json!({"name":"image","tool_id":1,"strategy":"Projected V-Carve","params":{"image_asset_id":first},"spindle_speed":10000.,"enabled":true})).unwrap());
        let mut history = History::new(&job);
        let second = job
            .assets
            .insert(openmill_core::RasterImage {
                width: 1,
                height: 1,
                pixels: vec![255],
            })
            .unwrap();
        job.operations[0].params["image_asset_id"] = serde_json::json!(second);
        assert!(history.undo(&mut job));
        assert_eq!(job.operations[0].params["image_asset_id"], first);
        assert_eq!(job.assets.get(&second).unwrap().pixels, [255]);
        assert!(history.redo(&mut job));
        assert_eq!(job.operations[0].params["image_asset_id"], second);
    }
    #[test]
    fn vector_node_transform_and_layer_edits_are_restored_together() {
        let mut job = Job::default();
        let id = job.vectors.add(
            "source",
            vec![openmill_core::geometry2d::Path2::rectangle(0., 0., 4., 2.).unwrap()],
        );
        let original = job.vectors.entities[0].paths.clone();
        let mut history = History::new(&job);
        job.vectors.layers[0].visible = false;
        job.vectors.entities[0].transform.0[4] = 12.;
        job.vectors.entities[0].paths[0].start = [1., 1.];
        job.vectors.entities[0].revision += 1;
        assert!(history.undo(&mut job));
        assert!(job.vectors.layers[0].visible);
        assert_eq!(job.vectors.entities[0].id, id);
        assert_eq!(job.vectors.entities[0].paths, original);
        assert_eq!(job.vectors.entities[0].transform.0[4], 0.);
        assert!(history.redo(&mut job));
        assert!(!job.vectors.layers[0].visible);
        assert_eq!(job.vectors.entities[0].paths[0].start, [1., 1.]);
        assert_eq!(job.vectors.entities[0].transform.0[4], 12.);
    }
}
