use super::Point2;

type Key = (usize, usize, usize);

/// Keep only real control nodes under the pointer. Tessellation points vary
/// with tolerance and would make the cursor stick to arbitrary arc samples.
pub(super) struct Snap {
    pub raw: Point2,
    grid: Option<f64>,
    guides: [Option<f64>; 2],
    radius_squared: f64,
    hits: Vec<(f64, Option<Key>, Point2)>,
    edges: Vec<(f64, (usize, usize), Point2)>,
}

impl Snap {
    pub fn new(raw: Point2, zoom: f64, grid: Option<f64>) -> Self {
        Self {
            raw,
            grid,
            guides: [None; 2],
            radius_squared: (8.0 / zoom).powi(2),
            hits: Vec::new(),
            edges: Vec::new(),
        }
    }

    pub fn consider(&mut self, key: Option<Key>, p: Point2) {
        let d = (p[0] - self.raw[0]).powi(2) + (p[1] - self.raw[1]).powi(2);
        if d <= self.radius_squared {
            self.hits.push((d, key, p));
        }
    }

    pub fn edge(&mut self, path: (usize, usize), a: Point2, b: Point2) {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len2 = dx * dx + dy * dy;
        if len2 == 0. {
            return;
        }
        let t = (((self.raw[0] - a[0]) * dx + (self.raw[1] - a[1]) * dy) / len2).clamp(0., 1.);
        let p = [a[0] + t * dx, a[1] + t * dy];
        let d = (p[0] - self.raw[0]).powi(2) + (p[1] - self.raw[1]).powi(2);
        if d <= self.radius_squared {
            self.edges.push((d, path, p));
        }
    }

    pub fn guide(&mut self, vertical: bool, value: f64) {
        let axis = usize::from(!vertical);
        let d = (self.raw[axis] - value).abs();
        if d * d <= self.radius_squared
            && self.guides[axis].is_none_or(|old| d < (self.raw[axis] - old).abs())
        {
            self.guides[axis] = Some(value);
        }
    }

    pub fn target(&self, moving: Option<Key>) -> Option<Point2> {
        self.hits
            .iter()
            .filter(|(_, key, _)| moving.is_none() || *key != moving)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|hit| hit.2)
            .or_else(|| {
                self.edges
                    .iter()
                    .filter(|(_, key, _)| moving.map(|(i, j, _)| (i, j)) != Some(*key))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|hit| hit.2)
            })
            .or_else(|| {
                if self.grid.is_none() && self.guides == [None; 2] {
                    return None;
                }
                let mut p = self
                    .grid
                    .map_or(self.raw, |step| self.raw.map(|x| (x / step).round() * step));
                for (value, guide) in p.iter_mut().zip(self.guides) {
                    if let Some(position) = guide {
                        *value = position;
                    }
                }
                Some(p)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guides_intersect_and_only_override_their_own_axis() {
        let mut s = Snap::new([2.4, 3.1], 10., Some(1.));
        s.guide(true, 2.5);
        s.guide(true, 2.75);
        s.guide(false, 4.);
        assert_eq!(s.target(None), Some([2.5, 3.]));
        s.guide(false, 3.25);
        assert_eq!(s.target(None), Some([2.5, 3.25]));
        s.consider(None, [2.4, 3.]);
        assert_eq!(s.target(None), Some([2.4, 3.]));
    }
    #[test]
    fn edge_projection_does_not_lock_a_vertex_to_its_old_edge() {
        let mut snap = Snap::new([2., 2.5], 10., None);
        snap.edge((0, 0), [0., 0.], [4., 4.]);
        assert_eq!(snap.target(None), Some([2.25, 2.25]));
        assert_eq!(snap.target(Some((0, 0, 1))), None);
        snap.consider(None, [2., 3.]);
        assert_eq!(snap.target(None), Some([2., 3.]));
    }

    #[test]
    fn closest_visible_node_wins_over_grid_and_moving_node_is_skipped() {
        let mut snap = Snap::new([2.1, -3.2], 10., Some(1.));
        let key = Some((0, 0, 2));
        snap.consider(key, [2.1, -3.2]);
        snap.consider(Some((0, 1, 2)), [2.3, -3.]);
        snap.consider(None, [2.5, -3.]);
        assert_eq!(snap.target(None), Some([2.1, -3.2]));
        assert_eq!(snap.target(key), Some([2.3, -3.]));
    }

    #[test]
    fn node_radius_is_screen_relative_and_grid_supports_negative_positions() {
        let mut snap = Snap::new([-2.7, 0.1], 100., Some(0.5));
        snap.consider(None, [-2.7, 0.]);
        assert_eq!(snap.target(None), Some([-2.5, 0.]));
        let mut free = Snap::new(snap.raw, 100., None);
        free.consider(None, [-2.7, 0.]);
        assert_eq!(free.target(None), None);
        free.consider(None, [-2.7, 0.03]);
        assert_eq!(free.target(None), Some([-2.7, 0.03]));
    }
}
