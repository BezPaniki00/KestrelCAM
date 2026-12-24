use super::Point2;

#[derive(Default)]
pub(in crate::app) struct Measure {
    pub start: Option<Point2>,
    pub end: Option<Point2>,
}

impl Measure {
    pub fn click(&mut self, p: Point2) {
        if self.start.is_none() || self.end.is_some() {
            self.start = Some(p);
            self.end = None;
        } else if self.start != Some(p) {
            self.end = Some(p);
        }
    }

    pub fn readout(&self, preview: Option<Point2>, inches: bool) -> Option<String> {
        let start = self.start?;
        let end = self.end.or(preview)?;
        let scale = if inches { 25.4 } else { 1. };
        let unit = if inches { "in" } else { "mm" };
        let dx = (end[0] - start[0]) / scale;
        let dy = (end[1] - start[1]) / scale;
        let length = dx.hypot(dy);
        let angle = dy.atan2(dx).to_degrees();
        let decimals = if inches { 5 } else { 3 };
        // Rotation can leave a tiny negative projection on an axis.
        // Suppress only the minus sign of a displayed zero.
        let display = |v: f64, places: usize| {
            if (v * 10_f64.powi(places as i32)).round_ties_even() == 0. {
                0.
            } else {
                v
            }
        };
        let (dx, dy, angle) = (
            display(dx, decimals),
            display(dy, decimals),
            display(angle, 2),
        );
        Some(format!(
            "{length:.decimals$} {unit}    ΔX {dx:.decimals$}    ΔY {dy:.decimals$}    {angle:.2}°"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn horizontal_measurement_after_rotation_has_no_negative_zero() {
        let m = Measure {
            start: Some([3., 4.]),
            end: Some([28.4, 4. - 2e-15]),
        };
        assert_eq!(
            m.readout(None, true).unwrap(),
            "1.00000 in    ΔX 1.00000    ΔY 0.00000    0.00°"
        );
    }
    #[test]
    fn preview_locks_on_second_click_and_next_click_starts_over() {
        let mut m = Measure::default();
        m.click([10., 20.]);
        m.click([10., 20.]);
        assert_eq!(m.end, None);
        let p = [13., 16.];
        assert_eq!(
            m.readout(Some(p), false).unwrap(),
            "5.000 mm    ΔX 3.000    ΔY -4.000    -53.13°"
        );
        m.click(p);
        assert!(m
            .readout(Some([0., 0.]), false)
            .unwrap()
            .starts_with("5.000 mm"));
        m.click([0., 0.]);
        assert_eq!(m.readout(None, false), None);
        m.click([0., 25.4]);
        assert_eq!(
            m.readout(None, true).unwrap(),
            "1.00000 in    ΔX 0.00000    ΔY 1.00000    90.00°"
        );
        assert!(m.readout(None, false).unwrap().starts_with("25.400 mm"));
    }
}
