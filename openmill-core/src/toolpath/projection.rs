//! Vertical tip projection using the complete upper triangle envelope.
//! This legacy mode preserves Z depth but does not compensate cutter volume.
use super::{MoveType, Toolpath, ToolpathPoint};
use crate::surface::envelope::ExcessSlope;
use crate::{model::WorkpieceModel, surface::SurfaceEnvelope};
use anyhow::{ensure, Result};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectionParams {
    pub reference_z: f64,
    /// Absolute rapid plane in WCS, above both part and stock.
    pub safe_z: f64,
    pub max_segment_mm: f64,
    pub max_slope_deg: f64,
}
impl Default for ProjectionParams {
    fn default() -> Self {
        Self {
            reference_z: 0.,
            safe_z: 25.,
            max_segment_mm: 0.25,
            max_slope_deg: 70.,
        }
    }
}
const MAX_POINTS: usize = 2_000_000;

#[derive(Debug, thiserror::Error)]
pub enum ProjectionError {
    #[error("No model surface below engraving at X{x:.6} Y{y:.6}")]
    Missing { x: f64, y: f64 },
    #[error("No model surface between X{x:.6} Y{y:.6} and X{end_x:.6} Y{end_y:.6}")]
    Gap {
        x: f64,
        y: f64,
        end_x: f64,
        end_y: f64,
    },
    #[error("Surface height discontinuity at X{x:.6} Y{y:.6}. Split the engraving geometry or select a continuous surface.")]
    Jump { x: f64, y: f64 },
    #[error("Projected engraving at X{x:.6} Y{y:.6} would cut to Z{z:.6}, below the model floor Z{floor:.6}")]
    Below { x: f64, y: f64, z: f64, floor: f64 },
}

/// Reusable mesh index. Rebuild after a model/position change; one strategy
/// generation can project thousands of paths through the same index.
pub struct SurfaceProjector<'a> {
    model: &'a WorkpieceModel,
    surface: SurfaceEnvelope,
    selected: Option<Vec<bool>>,
}
impl<'a> SurfaceProjector<'a> {
    pub fn new(model: &'a WorkpieceModel) -> Result<Self> {
        Ok(Self {
            model,
            surface: SurfaceEnvelope::from_model(model)?,
            selected: None,
        })
    }
    pub(crate) fn envelope(&self) -> &SurfaceEnvelope {
        &self.surface
    }
    pub(crate) fn restrict_to_face(
        &mut self,
        face: crate::surface::selection::ProjectionFace,
        region: &crate::geometry2d::Region2,
        max_slope: f64,
    ) -> Result<()> {
        let selected = face.resolve(self.model)?;
        crate::surface::selection::check_region(&self.surface, &selected, region, max_slope)?;
        self.selected = Some(selected);
        Ok(())
    }
    pub fn project_path(&self, path: &Toolpath, params: &ProjectionParams) -> Result<Toolpath> {
        validate_params(self.model, params)?;
        let mut output = Toolpath::new(
            path.tool_id,
            path.operation,
            format!("{} (projected Z)", path.name),
        );
        output.process = path.process;
        let mut block = Vec::new();
        for point in &path.points {
            if matches!(point.move_type, MoveType::Rapid | MoveType::Retract) {
                self.append_block(&block, &mut output, params)?;
                block.clear();
            } else {
                ensure!(
                    point.position.coords.iter().all(|v| v.is_finite())
                        && point.feed_rate.is_finite()
                        && point.feed_rate > 0.,
                    "Projection requires finite coordinates and positive feeds"
                );
                ensure!(
                    point.position.x.abs() <= 1e8 && point.position.y.abs() <= 1e8,
                    "Projection XY exceeds the supported coordinate range"
                );
                ensure!(
                    point.orientation.dot(&Vector3::z()) > 1. - 1e-8,
                    "Vertical projection requires a +Z tool axis"
                );
                ensure!(
                    point.position.z <= params.reference_z + 1e-8,
                    "Cut is above the projection reference plane"
                );
                block.push(point);
            }
        }
        self.append_block(&block, &mut output, params)?;
        Ok(output)
    }
    fn project_point(
        &self,
        point: &ToolpathPoint,
        params: &ProjectionParams,
    ) -> Result<ToolpathPoint> {
        let (x, y) = (point.position.x, point.position.y);
        let hit = self
            .surface
            .height([x, y])
            .ok_or(ProjectionError::Missing { x, y })?;
        ensure!(
            self.selected.as_ref().is_none_or(|m| m[hit.triangle_index]),
            crate::surface::selection::SelectionError::Outside { x, y }
        );
        ensure!(
            hit.normal.z + 1e-12 >= params.max_slope_deg.to_radians().cos(),
            ExcessSlope {
                x,
                y,
                actual: hit.normal.z.clamp(-1., 1.).acos().to_degrees(),
                limit: params.max_slope_deg,
            }
        );
        self.at_height(point, hit.z, params)
    }
    fn at_height(
        &self,
        point: &ToolpathPoint,
        height: f64,
        params: &ProjectionParams,
    ) -> Result<ToolpathPoint> {
        let z = height - (params.reference_z - point.position.z);
        ensure!(
            z >= self.model.aabb.mins.z as f64 - 1e-8,
            ProjectionError::Below {
                x: point.position.x,
                y: point.position.y,
                z,
                floor: self.model.aabb.mins.z as f64
            }
        );
        Ok(ToolpathPoint {
            position: Point3::new(point.position.x, point.position.y, z),
            orientation: Vector3::z_axis(),
            ..point.clone()
        })
    }
    fn append_block(
        &self,
        block: &[&ToolpathPoint],
        output: &mut Toolpath,
        params: &ProjectionParams,
    ) -> Result<()> {
        let Some(first) = block.first() else {
            return Ok(());
        };
        let mut entry = self.project_point(first, params)?;
        entry.move_type = MoveType::LeadIn;
        ensure!(
            output.points.len() + 3 <= MAX_POINTS,
            "Projection exceeds point limit"
        );
        output.points.push(ToolpathPoint::rapid(Point3::new(
            entry.position.x,
            entry.position.y,
            params.safe_z,
        )));
        output.points.push(entry);
        for pair in block.windows(2) {
            let a = pair[0];
            let b = pair[1];
            let spans = self.surface.trace_segment(
                [a.position.x, a.position.y],
                [b.position.x, b.position.y],
                params.max_slope_deg,
            )?;
            let position = |t: f64| a.position + (b.position - a.position) * t;
            let gap = |start, end| {
                let p = position(start);
                let q = position(end);
                ProjectionError::Gap {
                    x: p.x,
                    y: p.y,
                    end_x: q.x,
                    end_y: q.y,
                }
            };
            let jump = |t| {
                let p = position(t);
                ProjectionError::Jump { x: p.x, y: p.y }
            };
            ensure!(!spans.is_empty(), gap(0., 1.));
            if let Some(mask) = &self.selected {
                if let Some(span) = spans.iter().find(|span| !mask[span.triangle_index]) {
                    let p = position((span.t0 + span.t1) * 0.5);
                    return Err(crate::surface::selection::SelectionError::Outside {
                        x: p.x,
                        y: p.y,
                    }
                    .into());
                }
            }
            let roundoff = spans
                .iter()
                .flat_map(|s| [s.z0.abs(), s.z1.abs()])
                .fold(1., f64::max)
                * f64::EPSILON
                * 512.
                + 1e-10;
            // A point-only upper sheet must not disappear between samples.
            // Reject real isolated height jumps before constructing any chord.
            for span in spans.iter().filter(|s| s.t0 == s.t1) {
                let adjacent = spans
                    .iter()
                    .filter(|s| s.t0 < s.t1 && s.t0 <= span.t0 && s.t1 >= span.t0)
                    .map(|s| s.z0 + (s.z1 - s.z0) * (span.t0 - s.t0) / (s.t1 - s.t0))
                    .reduce(f64::max);
                ensure!(
                    adjacent.is_some_and(|z| (z - span.z0).abs() <= roundoff),
                    jump(span.t0)
                );
            }
            let mut covered = 0.;
            let mut previous_height = None;
            for span in spans.iter().filter(|s| s.t1 > s.t0) {
                ensure!(span.t0 <= covered, gap(covered, span.t0));
                ensure!(span.t0 >= covered, "Overlapping upper-surface spans");
                if let Some(previous) = previous_height {
                    ensure!(f64::abs(span.z0 - previous) <= roundoff, jump(span.t0));
                }
                let source = |t: f64| ToolpathPoint {
                    position: position(t),
                    orientation: Vector3::z_axis(),
                    feed_rate: b.feed_rate,
                    move_type: b.move_type,
                };
                let start = self.at_height(&source(span.t0), span.z0, params)?;
                let end = self.at_height(&source(span.t1), span.z1, params)?;
                let count_f = ((end.position - start.position).norm() / params.max_segment_mm)
                    .ceil()
                    .max(1.);
                ensure!(
                    count_f < MAX_POINTS as f64
                        && output.points.len() + count_f as usize + 1 <= MAX_POINTS,
                    "Projection exceeds point limit; increase sampling step"
                );
                let count = count_f as usize;
                for i in 1..=count {
                    crate::toolpath::cancellation::checkpoint()?;
                    let ratio = i as f64 / count as f64;
                    let mut point = end.clone();
                    point.position = start.position + (end.position - start.position) * ratio;
                    output.points.push(point);
                }
                covered = span.t1;
                previous_height = Some(span.z1);
            }
            ensure!(covered == 1., gap(covered, 1.));
        }
        let last = output.points.last().unwrap().position;
        output.points.push(ToolpathPoint::retract(Point3::new(
            last.x,
            last.y,
            params.safe_z,
        )));
        Ok(())
    }
}
fn validate_params(model: &WorkpieceModel, p: &ProjectionParams) -> Result<()> {
    ensure!(
        p.reference_z.is_finite()
            && p.safe_z.is_finite()
            && p.reference_z.abs() <= 1e8
            && p.safe_z.abs() <= 1e8,
        "Projection heights must be finite and within the supported coordinate range"
    );
    ensure!(
        p.max_segment_mm.is_finite() && p.max_segment_mm >= 0.001,
        "Projection sampling step must be >= 0.001 mm"
    );
    ensure!(
        p.max_slope_deg.is_finite() && (0.0..89.0).contains(&p.max_slope_deg),
        "Projection slope limit must be in [0,89) degrees"
    );
    let top = (model.stock_aabb().maxs.z as f64).max(model.aabb.maxs.z as f64);
    ensure!(
        p.safe_z > top,
        "Projection safe Z must be above stock and model (>{top:.3} mm)"
    );
    Ok(())
}

/// Backward-compatible tip projection. Exact support coverage is checked on
/// every segment; cutter/holder compensation belongs to the surface planner.
pub fn project_toolpath_z(
    model: &WorkpieceModel,
    path: &Toolpath,
    params: &ProjectionParams,
) -> Result<Toolpath> {
    SurfaceProjector::new(model)?.project_path(path, params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolpath::OperationType;
    use parry3d::shape::TriMesh;
    fn ramp() -> WorkpieceModel {
        WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    Point3::new(0., 0., 5.),
                    Point3::new(10., 0., 10.),
                    Point3::new(10., 10., 10.),
                    Point3::new(0., 10., 5.),
                    Point3::new(0., 0., 0.),
                    Point3::new(10., 0., 0.),
                    Point3::new(10., 10., 0.),
                ],
                vec![[0, 1, 2], [0, 2, 3], [4, 6, 5]],
            ),
            1.,
        )
    }
    fn path() -> Toolpath {
        let mut path = Toolpath::new(1, OperationType::Finishing, "engraving");
        path.points = vec![
            ToolpathPoint::rapid(Point3::new(1., 5., 25.)),
            ToolpathPoint {
                position: Point3::new(1., 5., -0.5),
                orientation: Vector3::z_axis(),
                feed_rate: 100.,
                move_type: MoveType::LeadIn,
            },
            ToolpathPoint {
                position: Point3::new(9., 5., -0.5),
                orientation: Vector3::z_axis(),
                feed_rate: 300.,
                move_type: MoveType::Linear,
            },
        ];
        path
    }
    #[test]
    fn projection_preserves_depth_and_samples_ramp() {
        let projected = project_toolpath_z(&ramp(), &path(), &ProjectionParams::default()).unwrap();
        assert!(projected.points.len() > 20);
        for p in projected
            .points
            .iter()
            .filter(|p| matches!(p.move_type, MoveType::Linear | MoveType::LeadIn))
        {
            assert!((p.position.z - (5. + 0.5 * p.position.x - 0.5)).abs() < 1e-4);
        }
        assert_eq!(projected.points[0].position.z, 25.);
        assert_eq!(
            projected.points.last().unwrap().move_type,
            MoveType::Retract
        );
        assert_eq!(projected.points[1].feed_rate, 100.);
    }
    #[test]
    fn rejects_missing_surface_unsafe_plane_and_slope() {
        let mut p = path();
        p.points[2].position.x = 20.;
        assert!(project_toolpath_z(&ramp(), &p, &ProjectionParams::default()).is_err());
        assert!(project_toolpath_z(
            &ramp(),
            &path(),
            &ProjectionParams {
                safe_z: 5.,
                ..Default::default()
            }
        )
        .is_err());
        assert!(project_toolpath_z(
            &ramp(),
            &path(),
            &ProjectionParams {
                max_slope_deg: 10.,
                ..Default::default()
            }
        )
        .is_err());
    }
    #[test]
    fn rejects_nonfinite_and_below_floor() {
        let mut p = path();
        p.points[1].feed_rate = f64::NAN;
        assert!(project_toolpath_z(&ramp(), &p, &ProjectionParams::default()).is_err());
        let mut p = path();
        p.points[1].position.z = -20.;
        assert!(project_toolpath_z(&ramp(), &p, &ProjectionParams::default()).is_err());
    }

    #[test]
    fn curved_surface_follows_cylinder_between_endpoints() {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for i in 0..=160 {
            let x = -8. + i as f32 * 0.1;
            let z = 10. + (100. - x * x).sqrt();
            vertices.push(Point3::new(x, -5., z));
            vertices.push(Point3::new(x, 5., z));
            if i > 0 {
                let a = (2 * i - 2) as u32;
                indices.extend([[a, a + 2, a + 3], [a, a + 3, a + 1]]);
            }
        }
        vertices.push(Point3::new(0., 0., 0.));
        let model = WorkpieceModel::with_uniform_stock(TriMesh::new(vertices, indices), 1.);
        let mut p = path();
        p.points[1].position = Point3::new(-6., 0., -0.2);
        p.points[2].position = Point3::new(6., 0., -0.2);
        let result = project_toolpath_z(&model, &p, &ProjectionParams::default()).unwrap();
        for point in result
            .points
            .iter()
            .filter(|p| matches!(p.move_type, MoveType::LeadIn | MoveType::Linear))
        {
            let expected = 10. + (100. - point.position.x.powi(2)).sqrt() - 0.2;
            assert!((point.position.z - expected).abs() < 0.005);
        }
        assert!(result
            .points
            .iter()
            .any(|p| p.move_type == MoveType::Linear && p.position.z > 19.79));
    }

    #[test]
    fn catches_gap_between_valid_endpoints() {
        let model = WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    Point3::new(0., 0., 10.),
                    Point3::new(4., 0., 10.),
                    Point3::new(4., 10., 10.),
                    Point3::new(0., 10., 10.),
                    Point3::new(6., 0., 10.),
                    Point3::new(10., 0., 10.),
                    Point3::new(10., 10., 10.),
                    Point3::new(6., 10., 10.),
                    Point3::origin(),
                    Point3::new(4., 0., 0.),
                    Point3::new(4., 10., 0.),
                ],
                vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7], [8, 10, 9]],
            ),
            1.,
        );
        let error = project_toolpath_z(&model, &path(), &ProjectionParams::default())
            .err()
            .unwrap();
        assert!(error.to_string().contains("No model surface"));
    }

    #[test]
    fn sub_sampling_gap_and_unsampled_height_step_are_never_bridged() {
        for (right_x, right_z) in [(4.051, 10.), (4.05, 9.)] {
            let model = WorkpieceModel::with_uniform_stock(
                TriMesh::new(
                    vec![
                        Point3::new(0., 0., 10.),
                        Point3::new(4.05, 0., 10.),
                        Point3::new(4.05, 10., 10.),
                        Point3::new(0., 10., 10.),
                        Point3::new(right_x, 0., right_z),
                        Point3::new(10., 0., right_z),
                        Point3::new(10., 10., right_z),
                        Point3::new(right_x, 10., right_z),
                        Point3::origin(),
                        Point3::new(4., 0., 0.),
                        Point3::new(4., 4., 0.),
                    ],
                    vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7], [8, 9, 10]],
                ),
                0.,
            );
            let error = project_toolpath_z(
                &model,
                &path(),
                &ProjectionParams {
                    max_segment_mm: 1.,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(
                error.to_string().contains(if right_x > 4.05 {
                    "No model surface"
                } else {
                    "height discontinuity"
                }),
                "{error:#}"
            );
        }
    }
    #[test]
    fn narrow_ridge_between_samples_is_retained_and_cutting_process_survives() {
        let model = WorkpieceModel::with_uniform_stock(
            TriMesh::new(
                vec![
                    Point3::new(0., 0., 10.),
                    Point3::new(4.05, 0., 10.),
                    Point3::new(4.05, 10., 10.),
                    Point3::new(0., 10., 10.),
                    Point3::new(4.051, 0., 10.0005),
                    Point3::new(4.051, 10., 10.0005),
                    Point3::new(4.052, 0., 10.),
                    Point3::new(4.052, 10., 10.),
                    Point3::new(10., 0., 10.),
                    Point3::new(10., 10., 10.),
                    Point3::origin(),
                    Point3::new(4., 0., 0.),
                    Point3::new(4., 4., 0.),
                ],
                vec![
                    [0, 1, 2],
                    [0, 2, 3],
                    [1, 4, 5],
                    [1, 5, 2],
                    [4, 6, 7],
                    [4, 7, 5],
                    [6, 8, 9],
                    [6, 9, 7],
                    [10, 11, 12],
                ],
            ),
            0.,
        );
        let mut source = path();
        source.process = Some(crate::ToolpathProcess {
            spindle_speed: 9000.,
            coolant: crate::Coolant::Flood,
        });
        let result = project_toolpath_z(
            &model,
            &source,
            &ProjectionParams {
                max_segment_mm: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.process, source.process);
        assert!(result
            .points
            .iter()
            .any(|p| (p.position.x - 4.051_f32 as f64).abs() < 1e-9 && p.position.z > 9.5004));
    }
}
