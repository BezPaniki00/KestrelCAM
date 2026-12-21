//! Edits in the local coordinate system of an original (unflattened) path.
use super::{distance, lerp, sub, Affine2, Curve2, Path2, Point2, Region2};
use anyhow::{bail, ensure, Result};

#[derive(Clone, Copy, Debug)]
pub enum NodeEdit {
    Move(Point2),
    SplitAfter,
    Remove,
    SetStart,
    Line,
    Semicircle,
    Bezier,
    Smooth,
    Corner,
    CloseLine,
    CloseSmooth,
    CloseSnap,
    /// Handle of the segment starting at this node (0 or 1).
    Control(usize, Point2),
}

impl Path2 {
    pub fn node_count(&self) -> usize {
        self.segments.len() + 1
            - usize::from(self.closed && distance(self.start, self.end()) < 1e-10)
    }

    /// Reject a degenerate result without losing the previous editable path.
    pub fn edit_node(
        &self,
        index: usize,
        edit: NodeEdit,
        tolerance: f64,
        transform: Affine2,
    ) -> Result<Self> {
        let n = self.node_count();
        ensure!(index < n, "Unknown node");
        let mut path = self.clone();
        let point = |i: usize| {
            if i == 0 {
                self.start
            } else {
                self.segments[i - 1].end()
            }
        };
        let explicit_seam = self.closed && self.segments.len() == n;
        match edit {
            NodeEdit::Move(to) => {
                let from = point(index);
                // flatten() drops duplicate points for display. Do not let a
                // snap silently turn two editable nodes into one.
                for neighbor in [(index + n - 1) % n, (index + 1) % n] {
                    if n > 1 && (self.closed || neighbor.abs_diff(index) == 1) {
                        ensure!(
                            distance(transform.apply(to), transform.apply(point(neighbor))) > 1e-10,
                            "Coincident nodes. Remove a node instead."
                        );
                    }
                }
                if index == 0 {
                    path.start = to;
                }
                if index > 0 || explicit_seam {
                    let i = if index == 0 { n - 1 } else { index - 1 };
                    if i == index {
                        // A single closed arc has no chord. Move its seam
                        // and centre together, preserving the ellipse.
                        if let Curve2::Arc { center, .. } = &mut path.segments[i] {
                            shift(center, from, to);
                        } else {
                            move_end(&mut path.segments[i], from, to, false)?;
                        }
                    } else {
                        move_end(&mut path.segments[i], point(i), to, false)?;
                    }
                }
                if let Some(next) = path.segments.get_mut(index) {
                    if !(explicit_seam && n == 1 && matches!(next, Curve2::Arc { .. })) {
                        move_end(next, from, to, true)?;
                    }
                }
            }
            NodeEdit::Control(k, to) => match (path.segments.get_mut(index), k) {
                (Some(Curve2::Quadratic { control, .. }), 0) => *control = to,
                (Some(Curve2::Cubic { control1, .. }), 0) => *control1 = to,
                (Some(Curve2::Cubic { control2, .. }), 1) => *control2 = to,
                _ => bail!("Unknown control handle"),
            },
            NodeEdit::SplitAfter => {
                let a = point(index);
                if index == self.segments.len() {
                    ensure!(self.closed, "No following segment");
                    path.segments.push(Curve2::Line {
                        end: lerp(a, self.start, 0.5),
                    });
                } else {
                    path.segments
                        .splice(index..=index, split(a, &self.segments[index]));
                }
            }
            NodeEdit::SetStart => {
                ensure!(self.closed, "Select a closed contour");
                if index != 0 {
                    path.explicit_closure();
                    path.start = point(index);
                    path.segments.rotate_left(index);
                }
            }
            NodeEdit::Line | NodeEdit::Semicircle | NodeEdit::Bezier => {
                if index == self.segments.len() {
                    ensure!(self.closed, "No following segment");
                    path.explicit_closure();
                }
                let a = point(index);
                let end = path.segments[index].end();
                let chord = distance(a, end);
                ensure!(chord > 1e-10, "Split a closed loop before conversion");
                path.segments[index] = match edit {
                    NodeEdit::Semicircle => Curve2::Arc {
                        center: lerp(a, end, 0.5),
                        radii: [chord * 0.5; 2],
                        rotation: 0.,
                        start: (a[1] - end[1]).atan2(a[0] - end[0]),
                        sweep: std::f64::consts::PI,
                    },
                    NodeEdit::Bezier => cubic(a, &path.segments[index])?,
                    _ => Curve2::Line { end },
                };
            }
            NodeEdit::Smooth | NodeEdit::Corner => {
                ensure!(
                    n > 2 && (self.closed || (index > 0 && index + 1 < n)),
                    "Choose a node between two segments"
                );
                path.explicit_closure();
                let prev = (index + n - 1) % n;
                let (a, b, c) = (point(prev), point(index), point((index + 1) % n));
                let mut left = cubic(a, &path.segments[prev])?;
                let mut right = cubic(b, &path.segments[index])?;
                let incoming = unit(sub(b, a))?;
                let outgoing = unit(sub(c, b))?;
                let (u, v) = if matches!(edit, NodeEdit::Smooth) {
                    let t = unit(lerp(incoming, outgoing, 0.5))?;
                    (t, t)
                } else {
                    (incoming, outgoing)
                };
                if let Curve2::Cubic { control2, .. } = &mut left {
                    *control2 = std::array::from_fn(|k| b[k] - u[k] * distance(a, b) / 3.);
                }
                if let Curve2::Cubic { control1, .. } = &mut right {
                    *control1 = std::array::from_fn(|k| b[k] + v[k] * distance(c, b) / 3.);
                }
                path.segments[prev] = left;
                path.segments[index] = right;
            }
            NodeEdit::CloseLine | NodeEdit::CloseSmooth | NodeEdit::CloseSnap => {
                ensure!(
                    !self.closed && !self.segments.is_empty(),
                    "Choose an open contour"
                );
                let (a, b) = (self.end(), self.start);
                if distance(a, b) > 1e-10 {
                    match edit {
                        NodeEdit::CloseSnap => {
                            ensure!(n > 2, "Cannot merge both ends of a single segment");
                            move_end(path.segments.last_mut().unwrap(), point(n - 2), b, false)?;
                        }
                        NodeEdit::CloseSmooth => {
                            let u = tangent(point(n - 2), self.segments.last().unwrap(), true)?;
                            let v = tangent(b, &self.segments[0], false)?;
                            let length = distance(a, b) / 3.;
                            path.segments.push(Curve2::Cubic {
                                control1: std::array::from_fn(|k| a[k] + length * u[k]),
                                control2: std::array::from_fn(|k| b[k] - length * v[k]),
                                end: b,
                            });
                        }
                        _ => {}
                    }
                }
                path.closed = true;
                Region2::new(vec![path.flatten(tolerance, transform)?], tolerance)?;
                return Ok(path);
            }
            NodeEdit::Remove => {
                ensure!(n > 1, "Cannot remove the only node");
                if index == 0 {
                    path.start = point(1);
                    path.segments.remove(0);
                    if explicit_seam {
                        move_end(
                            path.segments.last_mut().unwrap(),
                            point(n - 1),
                            path.start,
                            false,
                        )?;
                    }
                } else {
                    path.segments.remove(index - 1);
                    if let Some(next) = path.segments.get_mut(index - 1) {
                        move_end(next, point(index), point(index - 1), true)?;
                    }
                }
            }
        }
        path.flatten(tolerance, transform)?;
        Ok(path)
    }

    fn explicit_closure(&mut self) {
        if self.closed && self.node_count() > self.segments.len() {
            self.segments.push(Curve2::Line { end: self.start });
        }
    }

    /// Cut at an existing node, retaining all original segments, including
    /// the implicit straight return edge of a polygon.
    pub fn cut_at(&self, index: usize, tolerance: f64, transform: Affine2) -> Result<Vec<Self>> {
        let paths = if self.closed {
            let mut p = self.edit_node(index, NodeEdit::SetStart, tolerance, transform)?;
            p.explicit_closure();
            p.closed = false;
            vec![p]
        } else {
            ensure!(
                index > 0 && index < self.segments.len(),
                "Choose an interior node"
            );
            let mut first = self.clone();
            let rest = first.segments.split_off(index);
            let start = first.end();
            vec![
                first,
                Self {
                    start,
                    segments: rest,
                    closed: false,
                },
            ]
        };
        for p in &paths {
            p.flatten(tolerance, transform)?;
        }
        Ok(paths)
    }
}

fn unit(p: Point2) -> Result<Point2> {
    let len = p[0].hypot(p[1]);
    ensure!(len > 1e-12 && len.is_finite(), "Undefined tangent");
    Ok(p.map(|x| x / len))
}

pub(super) fn tangent(a: Point2, segment: &Curve2, at_end: bool) -> Result<Point2> {
    let end = segment.end();
    let v = match *segment {
        Curve2::Arc {
            radii: [rx, ry],
            rotation,
            start,
            sweep,
            ..
        } => {
            let (s, c) = (start + if at_end { sweep } else { 0. }).sin_cos();
            let (sr, cr) = rotation.sin_cos();
            [-rx * s * cr - ry * c * sr, -rx * s * sr + ry * c * cr].map(|x| x * sweep.signum())
        }
        Curve2::Quadratic { control, .. } => {
            if at_end {
                sub(end, control)
            } else {
                sub(control, a)
            }
        }
        Curve2::Cubic {
            control1, control2, ..
        } => {
            if at_end {
                sub(end, control2)
            } else {
                sub(control1, a)
            }
        }
        Curve2::Line { .. } => sub(end, a),
    };
    unit(v)
}

fn cubic(a: Point2, segment: &Curve2) -> Result<Curve2> {
    let end = segment.end();
    let (control1, control2) = match *segment {
        Curve2::Cubic { .. } => return Ok(segment.clone()),
        Curve2::Quadratic { control, .. } => {
            (lerp(a, control, 2. / 3.), lerp(end, control, 2. / 3.))
        }
        Curve2::Arc {
            radii: [rx, ry],
            rotation,
            start,
            sweep,
            ..
        } => {
            ensure!(
                sweep.abs() <= std::f64::consts::PI + 1e-10,
                "Split arcs longer than 180 degrees first"
            );
            let (s, c) = rotation.sin_cos();
            let handle = |p: Point2, t: f64, dir: f64| {
                let (sn, cs) = t.sin_cos();
                let f = dir * (4. / 3.) * (sweep / 4.).tan();
                [
                    p[0] + f * (-rx * sn * c - ry * cs * s),
                    p[1] + f * (-rx * sn * s + ry * cs * c),
                ]
            };
            (handle(a, start, 1.), handle(end, start + sweep, -1.))
        }
        Curve2::Line { .. } => (lerp(a, end, 1. / 3.), lerp(end, a, 1. / 3.)),
    };
    Ok(Curve2::Cubic {
        control1,
        control2,
        end,
    })
}

fn shift(p: &mut Point2, from: Point2, to: Point2) {
    for k in 0..2 {
        p[k] += to[k] - from[k];
    }
}

/// Keep the opposite endpoint fixed. Cubic tangents translate with their
/// node. For an elliptical arc apply the similarity of the two chords,
/// retaining its axis ratio, signed sweep and opposite endpoint.
fn move_end(curve: &mut Curve2, from: Point2, to: Point2, at_start: bool) -> Result<()> {
    let end = curve.end();
    match curve {
        Curve2::Line { end } | Curve2::Quadratic { end, .. } => {
            if !at_start {
                *end = to;
            }
        }
        Curve2::Cubic {
            control1,
            control2,
            end,
        } => {
            if at_start {
                shift(control1, from, to);
            } else {
                shift(control2, *end, to);
                *end = to;
            }
        }
        Curve2::Arc {
            center,
            radii,
            rotation,
            ..
        } => {
            let (fixed, old) = if at_start { (end, from) } else { (from, end) };
            let length = distance(fixed, old);
            let scale = distance(fixed, to) / length;
            ensure!(
                length > 1e-10 && scale.is_finite() && scale > 0.,
                "Degenerate arc chord"
            );
            let angle = |p: Point2| (p[1] - fixed[1]).atan2(p[0] - fixed[0]);
            let delta = angle(to) - angle(old);
            let (s, c) = delta.sin_cos();
            let x = center[0] - fixed[0];
            let y = center[1] - fixed[1];
            *center = [
                fixed[0] + scale * (x * c - y * s),
                fixed[1] + scale * (x * s + y * c),
            ];
            *rotation += delta;
            *radii = radii.map(|r| r * scale);
        }
    }
    Ok(())
}

fn split(a: Point2, segment: &Curve2) -> [Curve2; 2] {
    use Curve2::*;
    let mid = |a, b| lerp(a, b, 0.5);
    match *segment {
        Line { end } => [Line { end: mid(a, end) }, Line { end }],
        Quadratic { control, end } => {
            let (b, c) = (mid(a, control), mid(control, end));
            [
                Quadratic {
                    control: b,
                    end: mid(b, c),
                },
                Quadratic { control: c, end },
            ]
        }
        Cubic {
            control1,
            control2,
            end,
        } => {
            let (b, c, d) = (
                mid(a, control1),
                mid(control1, control2),
                mid(control2, end),
            );
            let (e, f) = (mid(b, c), mid(c, d));
            [
                Cubic {
                    control1: b,
                    control2: e,
                    end: mid(e, f),
                },
                Cubic {
                    control1: f,
                    control2: d,
                    end,
                },
            ]
        }
        Arc {
            center,
            radii,
            rotation,
            start,
            sweep,
        } => [start, start + sweep * 0.5].map(|start| Arc {
            center,
            radii,
            rotation,
            start,
            sweep: sweep * 0.5,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cut_and_reclose_keep_every_edge_and_reject_crossings() {
        let p = Path2::rectangle(0., 0., 6., 4.).unwrap();
        let t = Affine2::rotate(30.);
        let cut = p.cut_at(2, 0.01, t).unwrap().remove(0);
        assert_eq!(cut.start, [6., 4.]);
        assert_eq!(cut.end(), cut.start);
        assert!(!cut.closed);
        let parts = cut.cut_at(1, 0.01, t).unwrap();
        assert_eq!(parts[0].end(), parts[1].start);
        assert_eq!(parts[0].segments.len() + parts[1].segments.len(), 4);
        let close = |path: &Path2, op| path.edit_node(0, op, 0.01, t);
        let mut open = p.clone();
        open.closed = false;
        assert!(close(&open, NodeEdit::CloseLine).unwrap().closed);
        let merged = close(&open, NodeEdit::CloseSnap).unwrap();
        assert_eq!(merged.node_count(), 3);
        assert_eq!(merged.end(), p.start);
        let smooth = close(&open, NodeEdit::CloseSmooth).unwrap();
        assert!(
            matches!(smooth.segments[3],Curve2::Cubic{control1,control2,..} if control1[0]<0. && control2[0]<0.)
        );
        let bow = Path2::polyline(vec![[0., 0.], [3., 0.], [0., 3.], [3., 3.]], false).unwrap();
        assert!(close(&bow, NodeEdit::CloseLine).is_err());
    }

    #[test]
    fn handles_share_a_tangent_and_conversions_keep_endpoints() {
        let p = Path2::rectangle(0., 0., 6., 4.).unwrap();
        let edit = |p: &Path2, i, e| p.edit_node(i, e, 0.01, Affine2::default()).unwrap();
        let smooth = edit(&p, 0, NodeEdit::Smooth);
        let incoming = tangent([0., 4.], smooth.segments.last().unwrap(), true).unwrap();
        let outgoing = tangent(p.start, &smooth.segments[0], false).unwrap();
        assert!(distance(incoming, outgoing) < 1e-12);
        let corner = edit(&smooth, 0, NodeEdit::Corner);
        assert_eq!(
            tangent(p.start, &corner.segments[0], false).unwrap(),
            [1., 0.]
        );
        let arc = edit(&p, 3, NodeEdit::Semicircle);
        let curve = edit(&arc, 3, NodeEdit::Bezier);
        assert!(distance(curve.end(), p.start) < 1e-12);
        assert_eq!(curve.node_count(), 4);
        let line = edit(&curve, 3, NodeEdit::Line);
        assert!(matches!(line.segments.last(), Some(Curve2::Line { .. })));
    }

    #[test]
    fn adjacent_nodes_must_not_collapse_to_a_hidden_zero_length_line() {
        let p = Path2::rectangle(0., 0., 6., 4.).unwrap();
        for i in [1, 3] {
            assert!(p
                .edit_node(i, NodeEdit::Move(p.start), 0.01, Affine2::default())
                .is_err());
        }
    }
    #[test]
    fn arc_and_cubic_join_stays_connected_under_world_edits() {
        let mut p = Path2::ellipse([0., 0.], [3., 2.]);
        p.closed = false;
        if let Curve2::Arc { sweep, .. } = &mut p.segments[0] {
            *sweep = std::f64::consts::PI;
        }
        p.segments.push(Curve2::Cubic {
            control1: [-4., 0.],
            control2: [-4., 4.],
            end: [0., 4.],
        });
        let t = Affine2::rotate(30.).then(Affine2::translate(5., 3.));
        let target = [4., 2.];
        let to = t.inverse().unwrap().apply(target);
        let q = p.edit_node(1, NodeEdit::Move(to), 0.01, t).unwrap();
        assert!(distance(t.apply(q.segments[0].end()), target) < 1e-10);
        assert!(
            matches!(q.segments[1], Curve2::Cubic{control1,..} if distance(control1,[to[0]-1.,to[1]])<1e-10)
        );
        assert!(p.edit_node(1, NodeEdit::Move(p.start), 0.01, t).is_err());
        let r = q.edit_node(1, NodeEdit::SplitAfter, 0.01, t).unwrap();
        assert_eq!(r.end(), p.end());
        assert_eq!(r.node_count(), 4);
        let r = r
            .edit_node(1, NodeEdit::Control(1, [2., 3.]), 0.01, t)
            .unwrap();
        assert!(matches!(
            r.segments[1],
            Curve2::Cubic {
                control2: [2., 3.],
                ..
            }
        ));
        assert_eq!(
            r.edit_node(2, NodeEdit::Remove, 0.01, t)
                .unwrap()
                .node_count(),
            3
        );
    }
    #[test]
    fn ellipse_seam_is_one_node_and_both_arcs_follow_it() {
        let p = Path2::ellipse([2., 3.], [2., 1.]);
        let edit = |p: &Path2, i, e| p.edit_node(i, e, 0.01, Affine2::default()).unwrap();
        let p = edit(&p, 0, NodeEdit::Move([6., 5.]));
        assert_eq!(p.node_count(), 1);
        let p = edit(&p, 0, NodeEdit::SplitAfter);
        assert_eq!(p.node_count(), 2);
        let p = edit(&p, 0, NodeEdit::Move([7., 3.]));
        assert!(distance(p.start, p.end()) < 1e-10);
        assert!(distance(p.segments[0].end(), [2., 5.]) < 1e-10);
        assert!(p.segments.iter().all(|s| matches!(s, Curve2::Arc { .. })));
    }
}
