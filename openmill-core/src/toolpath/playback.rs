//! Point-index playback shared by tool display and material-removal replay.
//! Adjacent paths are separate motions: there is never a cutting chord across
//! a path boundary, a skipped rapid or a change of tool.
use super::{MoveType, Toolpath, ToolpathPoint};
use nalgebra::{Isometry3, UnitQuaternion, Vector3};

#[derive(Debug, Clone)]
pub struct PlaybackSample {
    pub pose: Isometry3<f64>,
    pub tool_id: u32,
}
#[derive(Debug, Clone)]
pub struct CuttingSlice {
    pub start: Isometry3<f64>,
    pub end: Isometry3<f64>,
    pub tool_id: u32,
}
#[derive(Debug, Clone)]
pub struct PlaybackBatch {
    pub segments: Vec<CuttingSlice>,
    pub completed_progress: f64,
}

/// Timing for stationary events on the same point-index axis as the slider.
#[derive(Debug, Default)]
pub struct PlaybackDwells {
    end_index: usize,
    stops: Vec<(usize, f64)>,
}

impl PlaybackDwells {
    pub fn from_paths(paths: &[Toolpath]) -> Self {
        let mut count = 0;
        let mut stops = Vec::new();
        for path in paths {
            for (index, point) in path.points.iter().enumerate().skip(1) {
                if let MoveType::Dwell { milliseconds } = point.move_type {
                    if milliseconds > 0 {
                        stops.push((count + index, f64::from(milliseconds) / 1000.));
                    }
                }
            }
            count += path.points.len();
        }
        Self {
            end_index: count.saturating_sub(1),
            stops,
        }
    }

    pub fn advance(&self, progress: f64, mut elapsed_seconds: f64, travel_seconds: f64) -> f64 {
        if self.stops.is_empty() {
            return (progress + elapsed_seconds / travel_seconds).min(1.);
        }
        let scale = self.end_index as f64;
        let seconds_per_step = travel_seconds / scale;
        let mut index = progress * scale;
        let next_stop = self.stops.partition_point(|(end, _)| *end as f64 <= index);
        for &(end, dwell) in &self.stops[next_stop..] {
            let end = end as f64;
            let before = end - 1.;
            let travel = (before - index).max(0.) * seconds_per_step;
            if elapsed_seconds < travel {
                break;
            }
            elapsed_seconds -= travel;
            index = index.max(before);
            let remaining_dwell = (end - index) * dwell;
            if elapsed_seconds < remaining_dwell {
                return (index + elapsed_seconds / dwell) / scale;
            }
            elapsed_seconds -= remaining_dwell;
            index = end;
        }
        ((index + elapsed_seconds / seconds_per_step) / scale).min(1.)
    }
}

pub fn point_pose(point: &ToolpathPoint) -> Isometry3<f64> {
    let direction = point.orientation.into_inner();
    let rotation =
        UnitQuaternion::rotation_between(&Vector3::z(), &direction).unwrap_or_else(|| {
            UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
        });
    Isometry3::from_parts(point.position.coords.into(), rotation)
}
fn interpolated_pose(a: &ToolpathPoint, b: &ToolpathPoint, t: f64) -> Isometry3<f64> {
    let start = point_pose(a);
    let end = point_pose(b);
    Isometry3::from_parts(
        a.position.coords.lerp(&b.position.coords, t).into(),
        start.rotation.slerp(&end.rotation, t),
    )
}

pub fn playback_sample(paths: &[Toolpath], progress: f64) -> Option<PlaybackSample> {
    if !progress.is_finite() {
        return None;
    }
    let count: usize = paths.iter().map(|p| p.points.len()).sum();
    if count == 0 {
        return None;
    }
    let coordinate = progress.clamp(0., 1.) * (count - 1) as f64;
    let index = coordinate.floor() as usize;
    let mut offset = 0;
    for path in paths {
        if index < offset + path.points.len() {
            let local = index - offset;
            let a = &path.points[local];
            let b = path.points.get(local + 1).unwrap_or(a);
            return Some(PlaybackSample {
                pose: interpolated_pose(a, b, coordinate - index as f64),
                tool_id: path.tool_id,
            });
        }
        offset += path.points.len();
    }
    None
}

/// Return at most `budget` actual cutting segments. The completion cursor lets
/// the caller resume a long seek over multiple frames without dropping cuts.
pub fn cutting_slices(paths: &[Toolpath], from: f64, to: f64, budget: usize) -> PlaybackBatch {
    if !from.is_finite() || !to.is_finite() || to <= from || budget == 0 {
        return PlaybackBatch {
            segments: vec![],
            completed_progress: from,
        };
    }
    let (from, to) = (from.clamp(0., 1.), to.clamp(0., 1.));
    let count: usize = paths.iter().map(|p| p.points.len()).sum();
    let mut batch = PlaybackBatch {
        segments: Vec::new(),
        completed_progress: to,
    };
    if count < 2 {
        return batch;
    }
    let scale = (count - 1) as f64;
    let (low, high) = (from * scale, to * scale);
    let mut offset = 0;
    for path in paths {
        for (index, pair) in path.points.windows(2).enumerate() {
            let edge = (offset + index) as f64;
            if edge + 1. <= low || edge >= high || !pair[1].move_type.is_cutting() {
                continue;
            }
            if batch.segments.len() == budget {
                batch.completed_progress = edge.max(low) / scale;
                return batch;
            }
            let (t0, t1) = ((low - edge).clamp(0., 1.), (high - edge).clamp(0., 1.));
            batch.segments.push(CuttingSlice {
                start: interpolated_pose(&pair[0], &pair[1], t0),
                end: interpolated_pose(&pair[0], &pair[1], t1),
                tool_id: path.tool_id,
            });
        }
        offset += path.points.len();
    }
    batch
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OperationType, ToolpathPoint};
    use nalgebra::Point3;

    #[test]
    fn timed_dwell_stays_at_the_last_pose_and_does_not_repeat_the_cut() {
        let mut path = path(2, 0.);
        path.points.truncate(3);
        let mut hold = path.points[1].clone();
        hold.feed_rate = 0.;
        hold.move_type = MoveType::Dwell { milliseconds: 1250 };
        path.points.insert(2, hold);
        let paths = [path];
        let timing = PlaybackDwells::from_paths(&paths);
        let started = timing.advance(0., 1., 3.);
        let during = timing.advance(started, 0.75, 3.);
        let resumed = timing.advance(during, 0.5, 3.);
        assert!((started - 1. / 3.).abs() < 1e-10);
        assert!((resumed - 2. / 3.).abs() < 1e-10);
        assert_eq!(
            playback_sample(&paths, during)
                .unwrap()
                .pose
                .translation
                .vector,
            Vector3::new(0., 1., 0.),
        );
        assert!(cutting_slices(&paths, started, resumed, 10)
            .segments
            .is_empty());
        assert_eq!(timing.advance(resumed, 1., 3.), 1.);
    }

    fn path(tool: u32, origin: f64) -> Toolpath {
        let mut path = Toolpath::new(tool, OperationType::Contour, "turn");
        for (x, y, kind) in [
            (0., 0., MoveType::Rapid),
            (0., 1., MoveType::LeadIn),
            (1., 1., MoveType::Linear),
            (1., 2., MoveType::Linear),
            (1., 3., MoveType::Retract),
            (100., 100., MoveType::Rapid),
        ] {
            path.points.push(ToolpathPoint {
                position: Point3::new(origin + x, y, 0.),
                orientation: Vector3::z_axis(),
                feed_rate: 100.,
                move_type: kind,
            });
        }
        path
    }
    #[test]
    fn a_frame_jump_replays_turns_without_rapid_chords_and_uses_each_tools_identity() {
        let paths = [path(2, 0.), path(9, 1000.)];
        let batch = cutting_slices(&paths, 0., 1., 100);
        assert_eq!(batch.segments.len(), 6);
        assert_eq!(batch.completed_progress, 1.);
        for (index, slice) in batch.segments.iter().enumerate() {
            assert_eq!(slice.tool_id, if index < 3 { 2 } else { 9 });
            assert!(
                (slice.end.translation.vector - slice.start.translation.vector).norm() <= 1.0000001
            );
        }
        assert_eq!(playback_sample(&paths, 7. / 11.).unwrap().tool_id, 9);
        // The interval between paths is held at the last pose of the old
        // tool, rather than sweeping or morphing one cutter into the other.
        let sample = playback_sample(&paths, 5.5 / 11.).unwrap();
        assert_eq!(sample.tool_id, 2);
        assert!((sample.pose.translation.vector - Vector3::new(100., 100., 0.)).norm() < 1e-10);
    }
    #[test]
    fn bounded_replay_and_partial_endpoints_cover_exactly_the_requested_cut() {
        let paths = [path(2, 0.), path(9, 1000.)];
        let mut progress = 0.5 / 11.;
        let target = 8.25 / 11.;
        let mut length = 0.;
        let mut batches = 0;
        while progress < target {
            let batch = cutting_slices(&paths, progress, target, 1);
            assert!(batch.completed_progress > progress);
            length += batch
                .segments
                .iter()
                .map(|s| (s.end.translation.vector - s.start.translation.vector).norm())
                .sum::<f64>();
            progress = batch.completed_progress;
            batches += 1;
            assert!(batches < 10);
        }
        assert!((length - 4.75).abs() < 1e-10);
        assert_eq!(batches, 6);
    }
    #[test]
    fn opposite_axes_interpolate_finitely_and_downward_pose_is_not_identity() {
        let mut paths = [path(3, 0.)];
        paths[0].points[0].orientation = -Vector3::z_axis();
        let pose = playback_sample(&paths, 0.).unwrap().pose;
        assert!((pose.rotation * Vector3::z() + Vector3::z()).norm() < 1e-10);
        let midpoint = playback_sample(&paths, 0.1).unwrap().pose;
        assert!(midpoint.to_homogeneous().iter().all(|v| v.is_finite()));
    }
}
