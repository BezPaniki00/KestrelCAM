//! Whole-segment fixed-axis cutter validation against a vertical depth field.
//!
//! Every cell encloses a triangle subdomain and an interval of the linear tip
//! motion. A support-plane radial distance lower bound and depth-field bounds
//! enclose the largest target violation over that whole space-time cell.
//! Samples can prove a gouge, but never prove clearance by themselves.
use super::{
    contact::{BottomProfile, DepthField},
    SurfaceEnvelope,
};
use anyhow::{ensure, Result};
use nalgebra::Point3;
use std::{cmp::Ordering, collections::BinaryHeap};

#[derive(Debug, Clone, Copy)]
pub struct SweepContactSettings {
    /// Actual permitted material violation, independent of solver tolerance.
    pub allowed_gouge_mm: f64,
    /// Width at which an interval still crossing the gouge threshold is
    /// declared inconclusive. This is never extra permitted gouge.
    pub tolerance_mm: f64,
    pub max_cells: usize,
    pub max_triangles: usize,
}
impl Default for SweepContactSettings {
    fn default() -> Self {
        Self {
            allowed_gouge_mm: 0.001,
            tolerance_mm: 0.0001,
            max_cells: 400_000,
            max_triangles: 100_000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SweepContactWitness {
    /// Parameter of the original complete motion, in [0,1].
    pub time: f64,
    pub tip_position: Point3<f64>,
    pub surface_point: Point3<f64>,
    pub triangle_index: usize,
    pub target_z: f64,
    pub violation_mm: f64,
    pub certified_lower_mm: f64,
}

#[derive(Debug, Clone)]
pub enum CutterSweepCheck {
    Clear {
        maximum_violation_upper_mm: f64,
        examined_cells: usize,
    },
    Gouge {
        witness: SweepContactWitness,
        examined_cells: usize,
    },
}

/// Enclose max_(time,p) [p.z-depth(p.xy)-tip.z(time)-bottom(radial)] over the
/// complete linear tip motion and every raw mesh triangle in its footprint.
/// Axis is fixed +Z. Vertical/degenerate triangles remain collision obstacles.
/// A budget, arithmetic or threshold ambiguity returns an error, never Clear.
pub fn check_cutter_sweep(
    surface: &SurfaceEnvelope,
    field: &dyn DepthField,
    profile: BottomProfile,
    start: Point3<f64>,
    end: Point3<f64>,
    settings: SweepContactSettings,
) -> Result<CutterSweepCheck> {
    ensure!(
        start
            .iter()
            .chain(end.iter())
            .all(|v| v.is_finite() && v.abs() <= 1e8),
        "Invalid cutter sweep coordinates"
    );
    ensure!(
        settings.allowed_gouge_mm.is_finite()
            && settings.allowed_gouge_mm >= 0.
            && settings.tolerance_mm.is_finite()
            && settings.tolerance_mm >= 1e-7
            && settings.max_cells > 0
            && settings.max_triangles > 0,
        "Invalid cutter sweep accuracy or work budget"
    );
    ensure!(
        profile.radius.is_finite()
            && profile.radius > 0.
            && profile.flute_length.is_finite()
            && profile.flute_length > 0.,
        "Invalid cutter sweep footprint"
    );
    let scale = start
        .coords
        .amax()
        .max(end.coords.amax())
        .max(profile.radius)
        .max(profile.flute_length)
        .max(surface.coordinate_scale())
        .max(1.);
    let numeric = scale * f64::EPSILON * 512.;
    ensure!(
        numeric < settings.tolerance_mm * 0.025,
        "Coordinate precision exceeds cutter sweep tolerance"
    );
    let radius = profile.radius + numeric;
    let triangles = surface.triangles_in_box(
        [start.x.min(end.x) - radius, start.y.min(end.y) - radius],
        [start.x.max(end.x) + radius, start.y.max(end.y) + radius],
    )?;
    ensure!(
        triangles.len() <= settings.max_triangles,
        "Cutter sweep exceeds triangle budget"
    );
    let checker = Checker {
        field,
        profile,
        start,
        end,
        settings,
        numeric,
    };
    let mut heap = BinaryHeap::new();
    let mut examined = 0;
    let mut serial = 0;
    let mut best: Option<SweepContactWitness> = None;
    let mut proved_upper = f64::NEG_INFINITY;
    // For a purely axial move, radial contact never changes and the lowest
    // tip endpoint maximises the violation exactly, so no time sampling is
    // necessary even for an arbitrarily long plunge.
    let interval = if start.x == end.x && start.y == end.y {
        let time = if start.z <= end.z { 0. } else { 1. };
        [time, time]
    } else {
        [0., 1.]
    };
    for triangle in triangles {
        let cell = Cell {
            vertices: triangle.vertices,
            time: interval,
            triangle_index: triangle.triangle_index,
            upper: 0.,
            serial,
        };
        serial += 1;
        checker.assess_and_queue(cell, &mut heap, &mut examined, &mut best, &mut proved_upper)?;
        if let Some(witness) = &best {
            if witness.certified_lower_mm > settings.allowed_gouge_mm {
                return Ok(CutterSweepCheck::Gouge {
                    witness: witness.clone(),
                    examined_cells: examined,
                });
            }
        }
    }
    while let Some(cell) = heap.pop() {
        if let Some(witness) = &best {
            ensure!(
                cell.upper - witness.certified_lower_mm > settings.tolerance_mm,
                "Cutter sweep violation interval [{:.9},{:.9}] mm straddles the allowed gouge threshold {:.9} mm",
                witness.certified_lower_mm, cell.upper, settings.allowed_gouge_mm
            );
        }
        let mut longest = 0.;
        let mut edge = 0;
        for i in 0..3 {
            let length = (cell.vertices[(i + 1) % 3] - cell.vertices[i]).norm_squared();
            if length > longest {
                longest = length;
                edge = i;
            }
        }
        let motion_span = (end - start).norm() * (cell.time[1] - cell.time[0]);
        let children = if motion_span > longest.sqrt() && motion_span > numeric {
            let middle = cell.time[0] + (cell.time[1] - cell.time[0]) * 0.5;
            ensure!(
                middle > cell.time[0] && middle < cell.time[1],
                "Cutter sweep time cannot be resolved at this precision"
            );
            [
                Cell {
                    time: [cell.time[0], middle],
                    ..cell.clone()
                },
                Cell {
                    time: [middle, cell.time[1]],
                    ..cell
                },
            ]
        } else {
            ensure!(
                longest > numeric * numeric,
                "Cutter sweep cannot resolve the requested accuracy"
            );
            let a = cell.vertices[edge];
            let b = cell.vertices[(edge + 1) % 3];
            let c = cell.vertices[(edge + 2) % 3];
            let middle = a + (b - a) * 0.5;
            [
                Cell {
                    vertices: [a, middle, c],
                    ..cell.clone()
                },
                Cell {
                    vertices: [middle, b, c],
                    ..cell
                },
            ]
        };
        for mut child in children {
            child.serial = serial;
            serial += 1;
            checker.assess_and_queue(
                child,
                &mut heap,
                &mut examined,
                &mut best,
                &mut proved_upper,
            )?;
            if let Some(witness) = &best {
                if witness.certified_lower_mm > settings.allowed_gouge_mm {
                    return Ok(CutterSweepCheck::Gouge {
                        witness: witness.clone(),
                        examined_cells: examined,
                    });
                }
            }
        }
    }
    Ok(CutterSweepCheck::Clear {
        maximum_violation_upper_mm: if proved_upper.is_finite() {
            proved_upper
        } else {
            0.
        },
        examined_cells: examined,
    })
}

struct Checker<'a> {
    field: &'a dyn DepthField,
    profile: BottomProfile,
    start: Point3<f64>,
    end: Point3<f64>,
    settings: SweepContactSettings,
    numeric: f64,
}
impl Checker<'_> {
    fn tip(&self, time: f64) -> Point3<f64> {
        self.start + (self.end - self.start) * time
    }

    fn assess_and_queue(
        &self,
        mut cell: Cell,
        heap: &mut BinaryHeap<Cell>,
        examined: &mut usize,
        best: &mut Option<SweepContactWitness>,
        proved_upper: &mut f64,
    ) -> Result<()> {
        ensure!(
            *examined < self.settings.max_cells,
            "Cutter sweep exceeds subdivision budget before proving clearance"
        );
        *examined += 1;
        let q0 = self.tip(cell.time[0]);
        let q1 = self.tip(cell.time[1]);
        let samples = contact_candidates(cell.vertices, q0, q1, cell.time);
        let radial_lower = radial_support_lower(cell.vertices, q0, q1, &samples, self.numeric);
        if radial_lower > self.profile.radius + self.numeric {
            return Ok(());
        }
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let mut zmax = f64::NEG_INFINITY;
        for point in cell.vertices {
            zmax = zmax.max(point.z);
            for axis in 0..2 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        let (depth_low, depth_high) = self.field.bounds(low, high);
        ensure!(
            depth_low.is_finite()
                && depth_high.is_finite()
                && depth_low >= 0.
                && depth_high >= depth_low,
            "Depth field returned invalid cutter sweep bounds"
        );
        let bottom_lower = self.profile.bottom((radial_lower - self.numeric).max(0.));
        let tip_min = q0.z.min(q1.z);
        let arithmetic = self.numeric
            + (zmax.abs() + depth_low.abs() + tip_min.abs() + bottom_lower.abs())
                * f64::EPSILON
                * 512.;
        ensure!(
            arithmetic < self.settings.tolerance_mm * 0.05,
            "Cutter sweep height precision exceeds tolerance"
        );
        cell.upper = zmax - depth_low - tip_min - bottom_lower + arithmetic;
        ensure!(
            cell.upper.is_finite(),
            "Non-finite cutter sweep upper bound"
        );
        if cell.upper <= self.settings.allowed_gouge_mm {
            *proved_upper = proved_upper.max(cell.upper);
            return Ok(());
        }
        for (point, time) in samples {
            let tip = self.tip(time);
            let radial = (point.x - tip.x).hypot(point.y - tip.y);
            if radial + self.numeric > self.profile.radius {
                continue;
            }
            let depth = self.field.depth([point.x, point.y]);
            let (point_low, point_high) = self.field.point_bounds([point.x, point.y]);
            ensure!(
                depth.is_finite()
                    && depth >= 0.
                    && point_low.is_finite()
                    && point_high.is_finite()
                    && point_low >= 0.
                    && point_high >= point_low,
                "Depth field returned invalid cutter sweep point bounds"
            );
            ensure!(
                point_high - point_low < self.settings.tolerance_mm * 0.1,
                "Depth field precision exceeds cutter sweep tolerance"
            );
            let bottom_upper = self.profile.bottom(radial + self.numeric);
            let error = self.numeric
                + (point.z.abs() + point_high.abs() + tip.z.abs() + bottom_upper.abs())
                    * f64::EPSILON
                    * 512.;
            ensure!(
                error < self.settings.tolerance_mm * 0.05,
                "Cutter sweep witness precision exceeds tolerance"
            );
            let lower = point.z - point_high - tip.z - bottom_upper - error;
            if best
                .as_ref()
                .is_none_or(|old| lower > old.certified_lower_mm)
            {
                *best = Some(SweepContactWitness {
                    time,
                    tip_position: tip,
                    surface_point: point,
                    triangle_index: cell.triangle_index,
                    target_z: point.z - depth,
                    violation_mm: point.z - depth - tip.z - self.profile.bottom(radial),
                    certified_lower_mm: lower,
                });
                if lower > self.settings.allowed_gouge_mm {
                    return Ok(());
                }
            }
        }
        heap.push(cell);
        Ok(())
    }
}

// Candidate closest pairs are only used to CHOOSE a direction. The returned
// distance lower bound itself is a support-plane inequality, so even a
// numerically uncertain triangle-interior classification cannot overstate it.
fn radial_support_lower(
    triangle: [Point3<f64>; 3],
    q0: Point3<f64>,
    q1: Point3<f64>,
    candidates: &[(Point3<f64>, f64)],
    numeric: f64,
) -> f64 {
    // Candidate times are original-segment times; use each candidate's XY
    // closest position on this local tip segment, independently of that time.
    let mut best = f64::INFINITY;
    let mut direction = [0.; 2];
    for (point, _) in candidates {
        let s = closest_parameter([point.x, point.y], [q0.x, q0.y], [q1.x, q1.y]);
        let q = q0 + (q1 - q0) * s;
        let delta = [point.x - q.x, point.y - q.y];
        let length = delta[0].hypot(delta[1]);
        if length < best {
            best = length;
            direction = delta;
        }
    }
    if best <= numeric || !best.is_finite() {
        return 0.;
    }
    let n = [direction[0] / best, direction[1] / best];
    let triangle_min = triangle
        .iter()
        .map(|p| n[0] * p.x + n[1] * p.y)
        .fold(f64::INFINITY, f64::min);
    let segment_max = (n[0] * q0.x + n[1] * q0.y).max(n[0] * q1.x + n[1] * q1.y);
    (triangle_min - segment_max - numeric * 4.).max(0.)
}

fn closest_parameter(point: [f64; 2], start: [f64; 2], end: [f64; 2]) -> f64 {
    let velocity = [end[0] - start[0], end[1] - start[1]];
    let length = velocity[0] * velocity[0] + velocity[1] * velocity[1];
    if length == 0. {
        return 0.;
    }
    (((point[0] - start[0]) * velocity[0] + (point[1] - start[1]) * velocity[1]) / length)
        .clamp(0., 1.)
}

fn contact_candidates(
    triangle: [Point3<f64>; 3],
    q0: Point3<f64>,
    q1: Point3<f64>,
    time: [f64; 2],
) -> Vec<(Point3<f64>, f64)> {
    let times = [time[0], time[0] + (time[1] - time[0]) * 0.5, time[1]];
    let mut output = Vec::new();
    let mut push = |point: Point3<f64>, t: f64| {
        if !output
            .iter()
            .any(|(old, old_time)| *old == point && *old_time == t)
        {
            output.push((point, t));
        }
    };
    for point in triangle.into_iter().chain(std::iter::once(Point3::from(
        (triangle[0].coords + triangle[1].coords + triangle[2].coords) / 3.,
    ))) {
        let s = closest_parameter([point.x, point.y], [q0.x, q0.y], [q1.x, q1.y]);
        push(point, time[0] + (time[1] - time[0]) * s);
        for t in times {
            push(point, t);
        }
    }
    for t in times {
        let s = if time[1] > time[0] {
            (t - time[0]) / (time[1] - time[0])
        } else {
            0.
        };
        let q = q0 + (q1 - q0) * s;
        for i in 0..3 {
            let a = triangle[i];
            let b = triangle[(i + 1) % 3];
            let u = closest_parameter([q.x, q.y], [a.x, a.y], [b.x, b.y]);
            push(a + (b - a) * u, t);
        }
        let a = triangle[0];
        let b = triangle[1];
        let c = triangle[2];
        let determinant = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if determinant != 0. {
            let u = ((q.x - a.x) * (c.y - a.y) - (q.y - a.y) * (c.x - a.x)) / determinant;
            let v = ((b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x)) / determinant;
            if u >= 0. && v >= 0. && u + v <= 1. {
                push(a + (b - a) * u + (c - a) * v, t);
            }
        }
    }
    let velocity = [q1.x - q0.x, q1.y - q0.y];
    for i in 0..3 {
        let a = triangle[i];
        let b = triangle[(i + 1) % 3];
        let edge = [b.x - a.x, b.y - a.y];
        let determinant = velocity[0] * edge[1] - velocity[1] * edge[0];
        if determinant == 0. {
            continue;
        }
        let offset = [a.x - q0.x, a.y - q0.y];
        let s = (offset[0] * edge[1] - offset[1] * edge[0]) / determinant;
        let u = (offset[0] * velocity[1] - offset[1] * velocity[0]) / determinant;
        if (0. ..=1.).contains(&s) && (0. ..=1.).contains(&u) {
            push(a + (b - a) * u, time[0] + (time[1] - time[0]) * s);
        }
    }
    output
}

#[derive(Debug, Clone)]
struct Cell {
    vertices: [Point3<f64>; 3],
    time: [f64; 2],
    triangle_index: usize,
    upper: f64,
    serial: usize,
}
impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
    }
}
impl Eq for Cell {}
impl PartialOrd for Cell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Cell {
    fn cmp(&self, other: &Self) -> Ordering {
        self.upper
            .total_cmp(&other.upper)
            .then(self.serial.cmp(&other.serial))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry2d::{Affine2, Path2, Region2},
        surface::contact::VCarveDepthField,
        Tool, ToolShape, WorkpieceModel,
    };
    use parry3d::shape::TriMesh;
    struct Constant(f64);
    impl DepthField for Constant {
        fn depth(&self, _: [f64; 2]) -> f64 {
            self.0
        }
        fn bounds(&self, _: [f64; 2], _: [f64; 2]) -> (f64, f64) {
            (self.0, self.0)
        }
    }
    fn surface(vertices: Vec<Point3<f32>>, triangles: Vec<[u32; 3]>) -> SurfaceEnvelope {
        SurfaceEnvelope::from_model(&WorkpieceModel::with_uniform_stock(
            TriMesh::new(vertices, triangles),
            0.,
        ))
        .unwrap()
    }
    fn plane(slope: f32) -> SurfaceEnvelope {
        surface(
            vec![
                Point3::new(-3., -3., -3. * slope),
                Point3::new(3., -3., 3. * slope),
                Point3::new(3., 3., 3. * slope),
                Point3::new(-3., 3., -3. * slope),
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        )
    }
    fn vbit() -> BottomProfile {
        let mut tool = Tool::flat_end(1, "V90", 2., 10.);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 2.,
            taper_angle: 90.,
            flute_length: 10.,
        };
        BottomProfile::from_tool(&tool).unwrap()
    }
    fn is_clear(result: CutterSweepCheck, allowed: f64) {
        match result {
            CutterSweepCheck::Clear {
                maximum_violation_upper_mm,
                ..
            } => assert!(maximum_violation_upper_mm <= allowed),
            other => panic!("Expected clearance: {other:?}"),
        }
    }
    #[test]
    fn detects_an_isolated_vertical_fin_between_clear_endpoint_poses() {
        let surface = surface(
            vec![
                Point3::new(0., -10., 0.),
                Point3::new(0., 10., 0.),
                Point3::new(0., 0., 2.),
            ],
            vec![[0, 1, 2]],
        );
        let field = Constant(0.);
        let (start, end) = (Point3::new(-3., 0., 0.3), Point3::new(3., 0., 0.3));
        for point in [start, end] {
            is_clear(
                check_cutter_sweep(&surface, &field, vbit(), point, point, Default::default())
                    .unwrap(),
                0.001,
            );
        }
        match check_cutter_sweep(&surface, &field, vbit(), start, end, Default::default()).unwrap()
        {
            CutterSweepCheck::Gouge { witness, .. } => {
                assert!(witness.time > 0. && witness.time < 1.);
                assert!(witness.certified_lower_mm > 1.5);
                assert_eq!(witness.triangle_index, 0);
            }
            other => panic!("Missed between-pose fin: {other:?}"),
        }
    }
    #[test]
    fn pure_axial_motion_uses_the_lowest_endpoint_and_does_not_skip_the_plunge() {
        let surface = plane(0.);
        let field = Constant(0.);
        is_clear(
            check_cutter_sweep(
                &surface,
                &field,
                vbit(),
                Point3::new(0., 0., 20.),
                Point3::new(0., 0., 0.1),
                Default::default(),
            )
            .unwrap(),
            0.001,
        );
        match check_cutter_sweep(
            &surface,
            &field,
            vbit(),
            Point3::new(0., 0., 20.),
            Point3::new(0., 0., -0.2),
            Default::default(),
        )
        .unwrap()
        {
            CutterSweepCheck::Gouge { witness, .. } => {
                assert_eq!(witness.time, 1.);
                assert!(witness.certified_lower_mm > 0.19);
            }
            other => panic!("Missed plunge: {other:?}"),
        }
    }
    #[test]
    fn depth_varying_flat_cutter_motion_is_certified_over_its_entire_footprint() {
        let surface = plane(0.2);
        let field = Constant(0.);
        let profile = BottomProfile::from_tool(&Tool::flat_end(2, "flat", 2., 10.)).unwrap();
        is_clear(
            check_cutter_sweep(
                &surface,
                &field,
                profile,
                Point3::new(-1., 0., 0.05),
                Point3::new(1., 0., 0.45),
                Default::default(),
            )
            .unwrap(),
            0.001,
        );
    }
    #[test]
    fn forbidden_material_outside_the_artwork_is_not_removed_by_the_xy_mask() {
        let surface = plane(0.);
        let region = Region2::new(
            vec![Path2::rectangle(-1., -1., 2., 2.)
                .unwrap()
                .flatten(0.001, Affine2::default())
                .unwrap()],
            0.001,
        )
        .unwrap();
        let field = VCarveDepthField::new(&region, 90., Some(0.2)).unwrap();
        let profile = BottomProfile::from_tool(&Tool::flat_end(2, "flat", 1., 10.)).unwrap();
        match check_cutter_sweep(
            &surface,
            &field,
            profile,
            Point3::new(0.8, -0.2, -0.2),
            Point3::new(0.8, 0.2, -0.2),
            Default::default(),
        )
        .unwrap()
        {
            CutterSweepCheck::Gouge { witness, .. } => {
                assert!(witness.certified_lower_mm > 0.001);
                assert!(witness.surface_point.x > 0.8);
            }
            other => panic!("Missing boundary compensation: {other:?}"),
        }
    }
    #[test]
    fn actual_flute_radius_can_exclude_a_fin_inside_the_nominal_diameter() {
        let surface = surface(
            vec![
                Point3::new(0.5, -1., 0.),
                Point3::new(0.5, 1., 0.),
                Point3::new(0.5, 0., 2.),
            ],
            vec![[0, 1, 2]],
        );
        let mut tool = Tool::flat_end(1, "short V", 20., 0.25);
        tool.shape = ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 20.,
            taper_angle: 90.,
            flute_length: 0.25,
        };
        let profile = BottomProfile::from_tool(&tool).unwrap();
        assert!((profile.radius - 0.25).abs() < 1e-12);
        is_clear(
            check_cutter_sweep(
                &surface,
                &Constant(0.),
                profile,
                Point3::origin(),
                Point3::origin(),
                Default::default(),
            )
            .unwrap(),
            0.001,
        );
    }
    #[test]
    fn threshold_uncertainty_and_budget_exhaustion_never_mean_clear() {
        let surface = plane(0.);
        let profile = BottomProfile::from_tool(&Tool::flat_end(1, "flat", 2., 10.)).unwrap();
        let zero_allowance = SweepContactSettings {
            allowed_gouge_mm: 0.,
            ..Default::default()
        };
        assert!(check_cutter_sweep(
            &surface,
            &Constant(0.),
            profile,
            Point3::origin(),
            Point3::new(1., 0., 0.),
            zero_allowance
        )
        .is_err());
        let sloped = plane(0.2);
        let budget = SweepContactSettings {
            allowed_gouge_mm: 1e-5,
            tolerance_mm: 1e-7,
            max_cells: 1,
            ..Default::default()
        };
        let error = check_cutter_sweep(
            &sloped,
            &Constant(0.),
            profile,
            Point3::new(-1., 0., 0.0001),
            Point3::new(1., 0., 0.4001),
            budget,
        )
        .unwrap_err();
        assert!(error.to_string().contains("budget"), "{error:#}");
    }
}
