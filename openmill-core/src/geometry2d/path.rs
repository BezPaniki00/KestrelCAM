use super::{distance, lerp, segment_distance};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
pub type Point2 = [f64; 2];
const MAX_POINTS: usize = 100_000;

/// [a,b,c,d,tx,ty]: x'=a*x+c*y+tx, y'=b*x+d*y+ty.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Affine2(pub [f64; 6]);
impl Default for Affine2 {
    fn default() -> Self {
        Self([1., 0., 0., 1., 0., 0.])
    }
}
impl Affine2 {
    pub fn apply(self, p: Point2) -> Point2 {
        let [a, b, c, d, x, y] = self.0;
        [a * p[0] + c * p[1] + x, b * p[0] + d * p[1] + y]
    }
    pub fn then(self, next: Self) -> Self {
        let [a, b, c, d, x, y] = self.0;
        let [e, f, g, h, u, v] = next.0;
        Self([
            e * a + g * b,
            f * a + h * b,
            e * c + g * d,
            f * c + h * d,
            e * x + g * y + u,
            f * x + h * y + v,
        ])
    }
    pub fn translate(x: f64, y: f64) -> Self {
        Self([1., 0., 0., 1., x, y])
    }
    pub fn scale(x: f64, y: f64) -> Self {
        Self([x, 0., 0., y, 0., 0.])
    }
    pub fn rotate(degrees: f64) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self([c, s, -s, c, 0., 0.])
    }
    pub fn inverse(self) -> Result<Self> {
        self.validate()?;
        let [a, b, c, d, x, y] = self.0;
        let det = a * d - b * c;
        Ok(Self([
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * y - d * x) / det,
            (b * x - a * y) / det,
        ]))
    }
    pub fn validate(self) -> Result<()> {
        ensure!(
            self.0.iter().all(|v| v.is_finite()),
            "Vector transform must be finite"
        );
        let [a, b, c, d, _, _] = self.0;
        ensure!(
            (a * d - b * c).abs() > 1e-15,
            "Vector transform is singular"
        );
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Curve2 {
    Line {
        end: Point2,
    },
    Quadratic {
        control: Point2,
        end: Point2,
    },
    Cubic {
        control1: Point2,
        control2: Point2,
        end: Point2,
    },
    /// Parametric ellipse, including circular arcs. Angles are radians.
    Arc {
        center: Point2,
        radii: Point2,
        rotation: f64,
        start: f64,
        sweep: f64,
    },
}
impl Curve2 {
    pub fn end(&self) -> Point2 {
        match *self {
            Self::Line { end } | Self::Quadratic { end, .. } | Self::Cubic { end, .. } => end,
            Self::Arc {
                center,
                radii,
                rotation,
                start,
                sweep,
            } => ellipse(center, radii, rotation, start + sweep),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Path2 {
    pub start: Point2,
    pub segments: Vec<Curve2>,
    pub closed: bool,
}
impl Path2 {
    /// Bake a world transform into the original curves, keeping control nodes
    /// and elliptical arcs editable when paths from different objects join.
    pub fn transformed(&self, transform: Affine2) -> Result<Self> {
        transform.validate()?;
        if transform == Affine2::default() {
            return Ok(self.clone());
        }
        let [a, b, c, d, _, _] = transform.0;
        let mut path = self.clone();
        path.start = transform.apply(self.start);
        for segment in &mut path.segments {
            match segment {
                Curve2::Line { end } => *end = transform.apply(*end),
                Curve2::Quadratic { control, end } => {
                    *control = transform.apply(*control);
                    *end = transform.apply(*end);
                }
                Curve2::Cubic {
                    control1,
                    control2,
                    end,
                } => {
                    *control1 = transform.apply(*control1);
                    *control2 = transform.apply(*control2);
                    *end = transform.apply(*end);
                }
                Curve2::Arc {
                    center,
                    radii,
                    rotation,
                    start,
                    sweep,
                } => {
                    use nalgebra::Matrix2;
                    *center = transform.apply(*center);
                    ensure!(radii.iter().all(|r| *r > 0.), "Invalid arc radii");
                    let (sin, cos) = rotation.sin_cos();
                    let basis = Matrix2::new(a, c, b, d)
                        * Matrix2::new(
                            cos * radii[0],
                            -sin * radii[1],
                            sin * radii[0],
                            cos * radii[1],
                        );
                    ensure!(
                        basis.iter().all(|v| v.is_finite()),
                        "Invalid transformed arc"
                    );
                    // U gives the new axes. Fold a possible reflection of U
                    // into Vt before mapping the start angle and orientation.
                    let svd = basis.svd(true, true);
                    let u = svd.u.unwrap();
                    let vt = svd.v_t.unwrap();
                    let direction = (a * d - b * c).signum();
                    let phase = (u.determinant().signum() * vt[(1, 0)]).atan2(vt[(0, 0)]);
                    *rotation = u[(1, 0)].atan2(u[(0, 0)]);
                    *radii = svd.singular_values.into();
                    *start = phase + direction * *start;
                    *sweep *= direction;
                }
            }
        }
        Ok(path)
    }

    pub fn end(&self) -> Point2 {
        self.segments.last().map_or(self.start, Curve2::end)
    }
    pub fn reversed(&self) -> Self {
        let mut starts = vec![self.start];
        starts.extend(self.segments.iter().map(Curve2::end));
        let segments = self
            .segments
            .iter()
            .enumerate()
            .rev()
            .map(|(index, segment)| match *segment {
                Curve2::Line { .. } => Curve2::Line { end: starts[index] },
                Curve2::Quadratic { control, .. } => Curve2::Quadratic {
                    control,
                    end: starts[index],
                },
                Curve2::Cubic {
                    control1, control2, ..
                } => Curve2::Cubic {
                    control1: control2,
                    control2: control1,
                    end: starts[index],
                },
                Curve2::Arc {
                    center,
                    radii,
                    rotation,
                    start,
                    sweep,
                } => Curve2::Arc {
                    center,
                    radii,
                    rotation,
                    start: start + sweep,
                    sweep: -sweep,
                },
            })
            .collect();
        Self {
            start: self.end(),
            segments,
            closed: self.closed,
        }
    }
    pub fn polyline(mut points: Vec<Point2>, closed: bool) -> Result<Self> {
        ensure!(!points.is_empty(), "Vector path is empty");
        if closed && points.len() > 1 && distance(points[0], *points.last().unwrap()) < 1e-12 {
            points.pop();
        }
        ensure!(
            points.len() >= if closed { 3 } else { 2 },
            "Not enough vector vertices"
        );
        Ok(Self {
            start: points[0],
            segments: points
                .into_iter()
                .skip(1)
                .map(|end| Curve2::Line { end })
                .collect(),
            closed,
        })
    }
    pub fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Result<Self> {
        ensure!(
            width > 0. && height > 0.,
            "Rectangle dimensions must be positive"
        );
        Self::polyline(
            vec![
                [x, y],
                [x + width, y],
                [x + width, y + height],
                [x, y + height],
            ],
            true,
        )
    }
    pub fn ellipse(center: Point2, radii: Point2) -> Self {
        Self {
            start: [center[0] + radii[0], center[1]],
            segments: vec![Curve2::Arc {
                center,
                radii,
                rotation: 0.,
                start: 0.,
                sweep: std::f64::consts::TAU,
            }],
            closed: true,
        }
    }
    pub fn flatten(&self, tolerance: f64, transform: Affine2) -> Result<Vec<Point2>> {
        ensure!(
            tolerance.is_finite() && tolerance > 0.,
            "Vector tolerance must be positive"
        );
        transform.validate()?;
        let gain = transform.0[..4].iter().map(|v| v * v).sum::<f64>().sqrt();
        let local = tolerance / gain;
        let mut points = vec![self.start];
        let mut from = self.start;
        for segment in &self.segments {
            match *segment {
                Curve2::Line { end } => points.push(end),
                Curve2::Quadratic { control, end } => {
                    flatten_bezier(&[from, control, end], local, 0, &mut points)?
                }
                Curve2::Cubic {
                    control1,
                    control2,
                    end,
                } => flatten_bezier(&[from, control1, control2, end], local, 0, &mut points)?,
                Curve2::Arc {
                    center,
                    radii,
                    rotation,
                    start,
                    sweep,
                } => {
                    ensure!(
                        center
                            .into_iter()
                            .chain(radii)
                            .chain([rotation, start, sweep])
                            .all(f64::is_finite),
                        "Arc data must be finite"
                    );
                    ensure!(
                        radii[0] > 0.
                            && radii[1] > 0.
                            && sweep.abs() > 0.
                            && sweep.abs() <= std::f64::consts::TAU + 1e-10,
                        "Invalid ellipse radii or sweep"
                    );
                    ensure!(
                        distance(from, ellipse(center, radii, rotation, start)) <= local.max(1e-9),
                        "Disconnected arc start"
                    );
                    let radius = radii[0].max(radii[1]);
                    let angle = (2. * (1. - (local / radius).min(1.)).acos())
                        .min(std::f64::consts::FRAC_PI_2);
                    let count = (sweep.abs() / angle).ceil().max(1.) as usize;
                    ensure!(
                        count <= MAX_POINTS && points.len() + count <= MAX_POINTS,
                        "Arc exceeds vertex budget at this tolerance"
                    );
                    for k in 1..=count {
                        points.push(ellipse(
                            center,
                            radii,
                            rotation,
                            start + sweep * k as f64 / count as f64,
                        ));
                    }
                }
            }
            ensure!(
                points.len() <= MAX_POINTS,
                "Vector path exceeds vertex budget"
            );
            from = segment.end();
        }
        ensure!(
            points.iter().flatten().all(|v| v.is_finite()),
            "Vector coordinates must be finite"
        );
        let mut output: Vec<Point2> = points.into_iter().map(|p| transform.apply(p)).collect();
        ensure!(
            output.iter().flatten().all(|v| v.is_finite()),
            "Transformed vector coordinates overflow"
        );
        output.dedup_by(|a, b| distance(*a, *b) < 1e-12);
        if self.closed && output.len() > 1 && distance(output[0], *output.last().unwrap()) < 1e-10 {
            output.pop();
        }
        ensure!(
            output.len() >= if self.closed { 3 } else { 2 },
            "Degenerate vector path"
        );
        Ok(output)
    }
}
fn ellipse(center: Point2, radii: Point2, rotation: f64, t: f64) -> Point2 {
    let (s, c) = rotation.sin_cos();
    let x = radii[0] * t.cos();
    let y = radii[1] * t.sin();
    [center[0] + c * x - s * y, center[1] + s * x + c * y]
}
fn flatten_bezier(
    control: &[Point2],
    tol: f64,
    depth: usize,
    output: &mut Vec<Point2>,
) -> Result<()> {
    ensure!(
        control.iter().flatten().all(|v| v.is_finite()),
        "Bezier coordinates must be finite"
    );
    let end = *control.last().unwrap();
    if control[1..control.len() - 1]
        .iter()
        .all(|p| segment_distance(*p, control[0], end) <= tol)
    {
        output.push(end);
        return Ok(());
    }
    ensure!(
        depth < 32 && output.len() < MAX_POINTS,
        "Bezier exceeds subdivision budget"
    );
    let mut row = control.to_vec();
    let mut left = vec![row[0]];
    let mut right = vec![end];
    while row.len() > 1 {
        row = row.windows(2).map(|w| lerp(w[0], w[1], 0.5)).collect();
        left.push(row[0]);
        right.push(*row.last().unwrap());
    }
    right.reverse();
    flatten_bezier(&left, tol, depth + 1, output)?;
    flatten_bezier(&right, tol, depth + 1, output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn circle_chord_error_is_bounded_including_the_closing_move() {
        let circle = Path2::ellipse([0., 0.], [10., 10.]);
        let mut previous = 0;
        for tolerance in [0.1, 0.01, 0.001] {
            let points = circle.flatten(tolerance, Affine2::default()).unwrap();
            let worst = points.iter().zip(points.iter().cycle().skip(1))
                .map(|(&a, &b)| 10. - distance(lerp(a, b, 0.5), [0., 0.]))
                .fold(0.0, f64::max);
            assert!(worst > 0. && worst <= tolerance);
            assert!(points.len() > previous);
            previous = points.len();
            println!("Ø20 mm: tolerance {tolerance}, {} lines, max error {worst:.7} mm", points.len());
        }
    }

    #[test]
    fn ellipse_flattening_preserves_scale_and_chord_error_under_transform() {
        let path = Path2::ellipse([0., 0.], [10., 10.]);
        let transform = Affine2::scale(3., 0.5)
            .then(Affine2::rotate(27.))
            .then(Affine2::translate(5., 7.));
        let points = path.flatten(0.01, transform).unwrap();
        assert_eq!(path.segments.len(), 1);
        for w in points
            .iter()
            .copied()
            .zip(points.iter().copied().cycle().skip(1))
            .take(points.len())
        {
            // Every chord midpoint remains within the requested world error
            // from the corresponding point on the transformed source circle.
            let inverse = |p: Point2| {
                let p = Affine2::translate(-5., -7.)
                    .then(Affine2::rotate(-27.))
                    .then(Affine2::scale(1. / 3., 2.))
                    .apply(p);
                p[1].atan2(p[0])
            };
            let a = inverse(w.0);
            let mut b = inverse(w.1);
            if b < a {
                b += std::f64::consts::TAU;
            }
            let exact = transform.apply([10. * ((a + b) / 2.).cos(), 10. * ((a + b) / 2.).sin()]);
            assert!(distance(lerp(w.0, w.1, 0.5), exact) <= 0.010001);
        }
    }
    #[test]
    fn cubic_flattening_keeps_curve_and_bounds_dense_reference_error() {
        let path = Path2 {
            start: [0., 0.],
            segments: vec![Curve2::Cubic {
                control1: [0., 10.],
                control2: [10., -10.],
                end: [10., 0.],
            }],
            closed: false,
        };
        let points = path.flatten(0.005, Affine2::default()).unwrap();
        for k in 0..=2000 {
            let t = k as f64 / 2000.;
            let u = 1. - t;
            let p = [
                30. * u * t * t + 10. * t * t * t,
                30. * u * u * t - 30. * u * t * t,
            ];
            let distance = points
                .windows(2)
                .map(|w| segment_distance(p, w[0], w[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(distance <= 0.005001);
        }
        assert!(matches!(path.segments[0], Curve2::Cubic { .. }));
        assert!(path.flatten(0., Affine2::default()).is_err());
        assert!(path.flatten(0.01, Affine2::scale(0., 1.)).is_err());
    }
    #[test]
    fn transformed_arcs_match_the_original_even_after_reflection_and_shear() {
        let point = |t| ellipse([1., -2.], [6., 1.5], 0.7, 0.35 - 4.2 * t);
        let arc = Path2 {
            start: point(0.),
            segments: vec![Curve2::Arc {
                center: [1., -2.],
                radii: [6., 1.5],
                rotation: 0.7,
                start: 0.35,
                sweep: -4.2,
            }],
            closed: false,
        };
        for transform in [
            Affine2::scale(-2., 1.3).then(Affine2::rotate(34.)),
            Affine2([2., 1., 0.2, 1., 5., -4.]),
            Affine2::translate(1., -2.),
        ] {
            let baked = arc.transformed(transform).unwrap();
            baked.flatten(0.001, Affine2::default()).unwrap();
            let Curve2::Arc {
                center,
                radii,
                rotation,
                start,
                sweep,
            } = baked.segments[0]
            else {
                panic!("lost arc");
            };
            for i in 0..=1000 {
                let t = i as f64 / 1000.;
                let actual = ellipse(center, radii, rotation, start + t * sweep);
                assert!(distance(actual, transform.apply(point(t))) < 1e-10);
            }
        }
    }

    #[test]
    fn join_preserves_bezier_controls_and_a_reversed_transformed_arc() {
        let a = Path2 {
            start: [-3., 0.],
            segments: vec![
                Curve2::Quadratic {
                    control: [-2., 1.],
                    end: [-2., 0.],
                },
                Curve2::Cubic {
                    control1: [-2., -1.],
                    control2: [-1., -1.],
                    end: [0., 0.],
                },
            ],
            closed: false,
        }
        .transformed(Affine2::translate(5., 7.))
        .unwrap();
        let mut b = Path2::ellipse([1., 0.], [1., 1.]);
        b.closed = false;
        if let Curve2::Arc { sweep, .. } = &mut b.segments[0] {
            *sweep = std::f64::consts::PI;
        }
        let b = b
            .transformed(Affine2::scale(2., -1.).then(Affine2::translate(5., 7.)))
            .unwrap();
        let joined = crate::geometry2d::join_paths(&[a, b], 0.001).unwrap();
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].segments.len(), 3);
        assert!(matches!(
            joined[0].segments[0],
            Curve2::Quadratic {
                control: [3., 8.],
                ..
            }
        ));
        assert!(matches!(
            joined[0].segments[1],
            Curve2::Cubic {
                control2: [4., 6.],
                ..
            }
        ));
        assert!(matches!(joined[0].segments[2], Curve2::Arc { sweep, .. } if sweep > 0.));
        assert!(distance(joined[0].end(), [9., 7.]) < 1e-10);
    }

    #[test]
    fn node_drag_in_world_coordinates_survives_rotation_reflection_and_scale() {
        let transform = Affine2::translate(5., 2.)
            .then(Affine2::rotate(90.))
            .then(Affine2::scale(2., -1.));
        let world = transform.apply([1., 3.]);
        assert!(distance(world, [-10., -6.]) < 1e-10);
        let inverse = transform.inverse().unwrap();
        assert!(distance(inverse.apply(world), [1., 3.]) < 1e-10);
        let moved = inverse.apply([world[0] + 2., world[1] - 3.]);
        assert!(distance(moved, [4., 2.]) < 1e-10);
    }
}
