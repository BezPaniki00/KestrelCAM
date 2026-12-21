//! Drawing-space machining-independent construction tools.
use super::{
    cross, distance, lerp, segment_distance, sub, Affine2, Curve2, Path2, Point2, Region2,
};
use anyhow::{ensure, Result};
use i_overlay::{core::fill_rule::FillRule, float::clip::FloatClip, string::clip::ClipRule};

impl Region2 {
    /// Clip strokes only. The mask never contributes new connecting edges.
    pub fn trim_strokes(&self, strokes: &[Vec<Point2>], outside: bool) -> Result<Vec<Path2>> {
        ensure!(!self.rings.is_empty(), "Choose a non-empty trimming region");
        ensure!(
            strokes.iter().map(Vec::len).sum::<usize>() <= 100_000
                && strokes
                    .iter()
                    .all(|s| s.len() >= 2
                        && s.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1e8)),
            "Invalid stroke or over 100000 vertices"
        );
        let pieces = strokes.clip_by_as::<i64>(
            &self.rings,
            FillRule::EvenOdd,
            ClipRule {
                invert: outside,
                boundary_included: true,
            },
        );
        ensure!(
            pieces.iter().map(Vec::len).sum::<usize>() <= 100_000,
            "Clipping exceeds 100000 vertices"
        );
        let mut paths = Vec::new();
        for points in pieces {
            let closed = points.len() > 3 && distance(points[0], *points.last().unwrap()) < 1e-10;
            let path = Path2::polyline(points, closed)?;
            path.flatten(self.tolerance_mm, Affine2::default())?;
            paths.push(path);
        }
        ensure!(!paths.is_empty(), "No strokes remain after trimming");
        Ok(paths)
    }

    /// Reproducible rows of short strokes. Variation changes length and
    /// start phase. Clipping is performed after rotation, including holes.
    pub fn line_texture(
        &self,
        angle: f64,
        pitch: f64,
        length: f64,
        variation: f64,
    ) -> Result<Vec<Path2>> {
        ensure!(
            angle.is_finite()
                && (0.001..=1e6).contains(&pitch)
                && (0.001..=1e6).contains(&length)
                && (0.0..=0.9).contains(&variation),
            "Invalid texture parameters"
        );
        let rot = Affine2::rotate(angle);
        let back = Affine2::rotate(-angle);
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for &p in self.rings.iter().flatten() {
            let q = back.apply(p);
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let [w, h] = sub(hi, lo);
        ensure!(w > 0. && h > 0., "Empty texture region");
        let rows = (h / pitch).floor().max(1.) as usize;
        let step = length + 0.25 * pitch;
        let cols = (w / step).ceil() as usize;
        ensure!(
            rows.saturating_mul(cols.saturating_add(1)) <= 25_000,
            "Increase the pitch or stroke length (limit 25000 strokes)"
        );
        let mut state = 1u32;
        let mut sample = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            f64::from(state) / f64::from(u32::MAX)
        };
        let mut strokes = Vec::new();
        let bottom = lo[1] + (h - (rows - 1) as f64 * pitch) * 0.5;
        for row in 0..rows {
            let y = bottom + row as f64 * pitch;
            let phase = variation * step * sample();
            for col in 0..=cols {
                let x = lo[0] - phase + col as f64 * step;
                let end = x + length * (1. - variation * sample());
                if x < hi[0] && end > lo[0] {
                    strokes.push(vec![rot.apply([x, y]), rot.apply([end, y])]);
                }
            }
        }
        self.trim_strokes(&strokes, false)
    }
}

impl Path2 {
    /// Remove the picked interval between intersections. The caller chooses
    /// the segment under the pointer. Fractional indices avoid drift from
    /// summing a long series of short edge lengths. Work in drawing mm.
    pub fn trim_interval(
        &self,
        transform: Affine2,
        tol: f64,
        edge: usize,
        pick: Point2,
        cutters: &[(Vec<Point2>, bool)],
    ) -> Result<Vec<Self>> {
        let line = self.flatten(tol, transform)?;
        let n = line.len() - usize::from(!self.closed);
        ensure!(
            edge < n && pick.iter().all(|v| v.is_finite()),
            "Choose an edge to trim"
        );
        let limit: usize = cutters.iter().map(|(p, _)| p.len()).sum();
        ensure!(
            n.saturating_mul(limit) <= 4_000_000 && limit > 0,
            "Too many intersections or no cutting objects"
        );
        let at = |i: usize| line[i % line.len()];
        let point = |s: f64| {
            lerp(
                at(s.floor() as usize),
                at(s.floor() as usize + 1),
                s.fract(),
            )
        };
        let a = at(edge);
        let b = at(edge + 1);
        let [dx, dy] = sub(b, a);
        let [x, y] = sub(pick, a);
        let t = edge as f64 + ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        let eps = tol * 1e-6;
        let mut cuts = Vec::new();
        for (cutter, closed) in cutters {
            ensure!(
                cutter.len() >= 2 && cutter.iter().flatten().all(|p| p.is_finite()),
                "Invalid trimming stroke"
            );
            for j in 0..cutter.len() - usize::from(!closed) {
                let c = cutter[j];
                let d = cutter[(j + 1) % cutter.len()];
                let s = sub(d, c);
                for i in 0..n {
                    let a = at(i);
                    let b = at(i + 1);
                    let r = sub(b, a);
                    let diff = sub(c, a);
                    let det = cross(r, s);
                    if det.abs() <= 1e-13 * distance(a, b) * distance(c, d) {
                        ensure!(
                            segment_distance(c, a, b) > eps
                                && segment_distance(d, a, b) > eps
                                && segment_distance(a, c, d) > eps
                                && segment_distance(b, c, d) > eps,
                            "Overlapping or ambiguous trimming strokes"
                        );
                        continue;
                    }
                    let (u, v) = (cross(diff, s) / det, cross(diff, r) / det);
                    let on_segment = -1e-12..=1. + 1e-12;
                    if on_segment.contains(&u) && on_segment.contains(&v) {
                        let k = i as f64 + u.clamp(0., 1.);
                        cuts.push(if self.closed && k == n as f64 { 0. } else { k });
                        ensure!(cuts.len() <= 100_000, "Too many trim points");
                    }
                }
            }
        }
        cuts.sort_unstable_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-10);
        if !self.closed {
            cuts.retain(|&s| s > 1e-10 && s < n as f64 - 1e-10);
        }
        ensure!(
            cuts.len() >= 1 + usize::from(self.closed),
            "No interval between distinct intersections"
        );
        ensure!(
            cuts.iter().all(|&s| distance(point(s), point(t)) > eps),
            "Pick between intersections"
        );
        let mut out = Vec::new();
        let mut keep = |start: f64, end: f64| -> Result<()> {
            if end <= start {
                return Ok(());
            }
            let mut pts = vec![point(start)];
            for i in start.floor() as usize + 1..end.ceil() as usize {
                pts.push(at(i));
            }
            pts.push(point(end));
            let p = Self::polyline(pts, false)?;
            p.flatten(tol, Affine2::default())?;
            out.push(p);
            Ok(())
        };
        let pos = cuts.partition_point(|&s| s < t);
        if self.closed {
            let first = cuts[pos % cuts.len()];
            let last = cuts[(pos + cuts.len() - 1) % cuts.len()];
            keep(first, if last > first { last } else { last + n as f64 })?;
        } else {
            if pos > 0 {
                keep(0., cuts[pos - 1])?;
            }
            if pos < cuts.len() {
                keep(cuts[pos], n as f64)?;
            }
        }
        ensure!(!out.is_empty(), "Nothing left after trimming");
        Ok(out)
    }

    /// Extend a world-space open path by adding a line along an endpoint
    /// tangent, retaining every original segment.
    pub fn extend_tangent(&self, at_start: bool, mm: f64, tol: f64) -> Result<Self> {
        ensure!(
            !self.closed && !self.segments.is_empty() && (0.000001..=1e7).contains(&mm),
            "Choose an open path and a positive length"
        );
        let mut p = self.clone();
        let k = if at_start { 0 } else { self.segments.len() - 1 };
        let prev = if k == 0 {
            self.start
        } else {
            self.segments[k - 1].end()
        };
        let t = super::nodes::tangent(prev, &self.segments[k], !at_start)?;
        if at_start {
            p.start = std::array::from_fn(|i| self.start[i] - mm * t[i]);
            p.segments.insert(0, Curve2::Line { end: self.start });
        } else {
            let a = self.end();
            p.segments.push(Curve2::Line {
                end: std::array::from_fn(|i| a[i] + mm * t[i]),
            });
        }
        p.flatten(tol, Affine2::default())?;
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame() -> Region2 {
        Region2::new(
            vec![
                vec![[0., 0.], [10., 0.], [10., 10.], [0., 10.]],
                vec![[3., 3.], [7., 3.], [7., 7.], [3., 7.]],
            ],
            0.01,
        )
        .unwrap()
    }
    fn length(paths: &[Path2]) -> f64 {
        paths
            .iter()
            .flat_map(|p| {
                p.flatten(0.01, Affine2::default())
                    .unwrap()
                    .windows(2)
                    .map(|pair| distance(pair[0], pair[1]))
                    .collect::<Vec<_>>()
            })
            .sum()
    }
    #[test]
    fn trim_picked_interval_on_open_and_closed_paths_including_the_seam() {
        let cutters = [
            (vec![[2., -1.], [2., 5.]], false),
            (vec![[6., -1.], [6., 5.]], false),
        ];
        let cut = |p: &Path2, i, pick| p.trim_interval(Affine2::default(), 0.01, i, pick, &cutters);
        let line = Path2::polyline(vec![[0., 0.], [8., 0.]], false).unwrap();
        let bits = cut(&line, 0, [4., 0.]).unwrap();
        assert_eq!(bits.len(), 2);
        assert_eq!(length(&bits), 4.);
        assert!(cut(&line, 0, [2., 0.]).is_err());
        let rect = Path2::rectangle(0., 0., 8., 4.).unwrap();
        assert_eq!(length(&cut(&rect, 0, [4., 0.]).unwrap()), 20.);
        let retained = cut(&rect, 3, [0., 2.]).unwrap();
        assert_eq!(length(&retained), 16.);
        assert_eq!(retained[0].start, [2., 0.]);
        assert_eq!(retained[0].end(), [2., 4.]);
    }

    #[test]
    fn trim_respects_holes_and_does_not_add_mask_edges() {
        let frame = frame();
        let line = [vec![[-2., 5.], [12., 5.]]];
        let kept = frame.trim_strokes(&line, false).unwrap();
        assert_eq!(kept.len(), 2);
        assert!((length(&kept) - 6.).abs() < 1e-7);
        let outside = frame.trim_strokes(&line, true).unwrap();
        assert_eq!(outside.len(), 3);
        assert!((length(&outside) - 8.).abs() < 1e-7);
    }
    #[test]
    fn angled_texture_is_repeatable_bounded_and_stays_inside() {
        let r = frame();
        let strokes = r.line_texture(37., 0.6, 2., 0.5).unwrap();
        assert_eq!(r.line_texture(37., 0.6, 2., 0.5).unwrap(), strokes);
        assert!(strokes.len() > 10);
        for p in strokes {
            assert!(r.contains(super::super::lerp(p.start, p.end(), 0.5)));
            assert!(distance(p.start, p.end()) <= 2.000001);
        }
        assert!(r.line_texture(0., 0.001, 0.001, 0.).is_err());
    }
    #[test]
    fn extending_an_arc_keeps_its_tangent_and_radius() {
        let mut p = Path2::ellipse([0., 0.], [4., 2.]);
        p.closed = false;
        if let Curve2::Arc { sweep, .. } = &mut p.segments[0] {
            *sweep = std::f64::consts::FRAC_PI_2;
        }
        let q = p
            .extend_tangent(true, 3., 0.01)
            .unwrap()
            .extend_tangent(false, 2., 0.01)
            .unwrap();
        assert_eq!(q.segments[1], p.segments[0]);
        assert_eq!(q.start, [4., -3.]);
        assert!(distance(q.end(), [-2., 2.]) < 1e-10);
    }
}
