use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::kinematics::MachineConfig;
use crate::model::WorkpieceModel;
use crate::tool::Tool;
use crate::toolpath::{MoveType, OperationType, TappingProcess, Toolpath, ToolpathPoint};

use super::drilling::{dwell_at, peck_end, Hole, HoleClearance};
use super::traits::ToolpathStrategy;

/// Rigid and floating tapping strategy.
///
/// Plans the feed in and withdrawal at pitch × RPM for preview. The post
/// emits a controller-owned cycle with spindle reversal and feed out.
///
/// Holes are populated from detected `FeatureKind::Hole` features (see the
/// Features panel) or entered manually like 5-axis Drilling.
pub struct Tapping;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TappingParams {
    /// Holes to tap.
    pub holes: Vec<Hole>,
    /// Thread pitch [mm/rev].
    pub thread_pitch: f64,
    /// Spindle speed [rpm]. The job dispatcher resolves zero to the
    /// operation spindle speed before generation.
    pub spindle_rpm: f64,
    /// Optional peck depth [mm]. `0` means a single full-depth pass.
    pub peck_depth: f64,
    /// Dwell at the bottom of each engagement [s].
    pub dwell: f64,
    /// Thread hand. Posts flip the spindle direction (M3 vs M4) and
    /// retract direction so the tap unthreads cleanly.
    #[serde(default)]
    pub thread_direction: crate::strategies::ThreadDirection,
    /// Rigid vs floating-tap-holder mode.
    /// Rigid requires the controller to synchronise spindle rotation
    /// with Z feed.
    #[serde(default)]
    pub tap_mode: crate::strategies::TapMode,
}

impl Default for TappingParams {
    fn default() -> Self {
        Self {
            holes: Vec::new(),
            thread_pitch: 1.0, // M6 × 1.0 default
            spindle_rpm: 600.0,
            peck_depth: 0.0,
            dwell: 0.0,
            thread_direction: crate::strategies::ThreadDirection::RightHand,
            tap_mode: crate::strategies::TapMode::Rigid,
        }
    }
}

impl ToolpathStrategy for Tapping {
    type Params = TappingParams;

    fn name(&self) -> &str {
        "Tapping"
    }

    fn generate(
        &self,
        model: &WorkpieceModel,
        tool: &Tool,
        machine: &MachineConfig,
        params: &TappingParams,
    ) -> Result<Vec<Toolpath>> {
        ensure!(
            params.thread_pitch.is_finite() && params.thread_pitch > 0.,
            "Thread pitch must be positive"
        );
        let rpm = params.spindle_rpm.round();
        ensure!(
            (1. ..=f64::from(u32::MAX)).contains(&rpm),
            "Tapping requires a positive spindle RPM"
        );
        ensure!(
            params.peck_depth.is_finite() && params.peck_depth >= 0.,
            "Tapping peck depth must be non-negative"
        );
        let dwell_ms = (params.dwell * 1000.).round();
        ensure!(
            params.dwell == 0. || (1. ..=f64::from(u32::MAX)).contains(&dwell_ms),
            "Tapping dwell must be zero or a positive duration representable in milliseconds"
        );
        let tapping = TappingProcess {
            pitch_mm: params.thread_pitch,
            spindle_rpm: rpm as u32,
            direction: params.thread_direction,
            mode: params.tap_mode,
            dwell_ms: dwell_ms as u32,
        };
        let feed = tapping.feed_mm_min();
        ensure!(
            feed.is_finite() && feed > 0.,
            "Tapping feed must be finite and positive"
        );
        let clearance = HoleClearance::new(model, machine)?;
        let mut paths = Vec::new();
        let mut remaining = 2_000_000;
        for (index, hole) in params.holes.iter().enumerate() {
            crate::toolpath::cancellation::checkpoint()?;
            ensure!(
                hole.depth.is_finite() && hole.depth > 0.,
                "Tapping depth must be finite and positive"
            );
            let peck = if params.peck_depth > 0. {
                params.peck_depth
            } else {
                hole.depth
            };
            let count = (hole.depth / peck).ceil().max(1.);
            ensure!(
                1. + 3. * count <= remaining as f64,
                "Tapping path exceeds the two-million-point limit"
            );
            let (axis, safe_start) = clearance.approach(hole, index + 1)?;
            let mut path = Toolpath::new(
                tool.id,
                OperationType::Tapping,
                format!("Tapping — hole {}", index + 1),
            );
            path.tapping = Some(tapping);
            path.rotary_clearance_z = Some(clearance.rotary_clearance_z);
            path.points.push(ToolpathPoint {
                position: safe_start,
                orientation: axis,
                feed_rate: 0.0,
                move_type: MoveType::Rapid,
            });

            for step in 1..=count as usize {
                let depth = peck_end(step, peck, hole.depth);
                let target = hole.position - axis.into_inner() * depth;
                let pass_start = path.points.len();
                path.points.push(ToolpathPoint {
                    position: target,
                    orientation: axis,
                    feed_rate: feed,
                    move_type: MoveType::LeadIn,
                });
                dwell_at(&mut path, target, axis, tapping.dwell_ms);
                path.points.push(ToolpathPoint {
                    position: safe_start,
                    orientation: axis,
                    feed_rate: feed,
                    move_type: MoveType::LeadOut,
                });
                path.finish_pass(pass_start);
                if depth == hole.depth {
                    break;
                }
            }
            remaining -= path.points.len();
            paths.push(path);
        }

        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StockShape, WorkpieceModel};
    use nalgebra::{Point3, Vector3};
    use parry3d::math::Point as PPoint;
    use parry3d::shape::TriMesh;

    fn empty_model() -> WorkpieceModel {
        let verts = vec![
            PPoint::<f32>::new(0.0, 0.0, 0.0),
            PPoint::<f32>::new(10.0, 0.0, 0.0),
            PPoint::<f32>::new(5.0, 10.0, 0.0),
        ];
        let tris = vec![[0u32, 1, 2]];
        WorkpieceModel::new(
            TriMesh::new(verts, tris),
            StockShape::BoundingBox {
                margin: nalgebra::Vector3::new(2.0, 2.0, 2.0),
            },
        )
    }

    #[test]
    fn produces_three_points_per_hole() {
        let mut params = TappingParams::default();
        params.holes.push(Hole {
            position: Point3::new(0.0, 0.0, 10.0),
            axis: Vector3::z(),
            depth: 8.0,
        });
        let tool = Tool::flat_end(1, "M6 tap", 6.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = Tapping
            .generate(&empty_model(), &tool, &machine, &params)
            .unwrap();
        // safe-rapid + plunge + retract = 3 points per hole.
        assert_eq!(paths[0].points.len(), 3);
    }

    #[test]
    fn synced_feed_equals_rpm_times_pitch() {
        let params = TappingParams {
            holes: vec![Hole {
                position: Point3::new(0.0, 0.0, 5.0),
                axis: Vector3::z(),
                depth: 5.0,
            }],
            thread_pitch: 1.5,
            spindle_rpm: 600.0,
            ..Default::default()
        };
        let tool = Tool::flat_end(1, "M8 tap", 8.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = Tapping
            .generate(&empty_model(), &tool, &machine, &params)
            .unwrap();
        // The plunge move should be at 600 × 1.5 = 900 mm/min.
        let plunge = paths[0]
            .points
            .iter()
            .find(|p| p.move_type == MoveType::LeadIn)
            .unwrap();
        assert!(
            (plunge.feed_rate - 900.0).abs() < 1e-6,
            "feed = {}",
            plunge.feed_rate
        );
    }

    #[test]
    fn legacy_tapping_json_deserializes_with_safe_defaults() {
        let json = r#"{"holes":[{"position":[0.0,0.0,5.0],"axis":[0.0,0.0,1.0],"depth":5.0}],"thread_pitch":1.25,"spindle_rpm":500.0,"peck_depth":0.0,"dwell":0.0}"#;
        let params: TappingParams = serde_json::from_str(json).unwrap();
        assert_eq!(params.thread_direction, crate::strategies::ThreadDirection::RightHand);
        assert_eq!(params.tap_mode, crate::strategies::TapMode::Rigid);
        let tool = Tool::flat_end(1, "M8 tap", 8.0, 20.0);
        let machine = crate::kinematics::default_machines::default_trunnion_config();
        let paths = Tapping.generate(&empty_model(), &tool, &machine, &params).unwrap();
        assert_eq!(paths.len(), 1);
    }
}
