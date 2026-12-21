//! Editable lettering. Each glyph follows one tangent frame, so Bézier
//! contours, counters and the original pen strokes remain editable.
use super::{distance, lerp, sub, Affine2, Path2, Point2, TextAlign, TextOptions};
use crate::import::fonts::FontSubset;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextSource {
    pub options: TextOptions,
    pub font: Option<FontSubset>,
    pub kerning: bool,
    /// Extra displacement before a character, in mm, indexed within the text.
    pub corrections: BTreeMap<usize, f64>,
    pub width_mm: Option<f64>,
    /// Baseline snapshot in drawing millimetres. Empty for straight text or arc.
    pub guide: Vec<Point2>,
}
impl Default for TextSource {
    fn default() -> Self {
        Self {
            options: TextOptions::default(),
            font: None,
            kerning: true,
            corrections: BTreeMap::new(),
            width_mm: None,
            guide: vec![],
        }
    }
}
struct Guide<'a> {
    points: &'a [Point2],
    lengths: Vec<f64>,
    length: f64,
}
impl<'a> Guide<'a> {
    fn new(points: &'a [Point2]) -> Result<Self> {
        let mut lengths = vec![0.];
        let mut length = 0.;
        for w in points.windows(2) {
            let span = distance(w[0], w[1]);
            ensure!(span > 1e-10 && span.is_finite(), "Invalid baseline segment");
            length += span;
            lengths.push(length);
        }
        Ok(Self {
            points,
            lengths,
            length,
        })
    }
    fn frame(&self, x: f64) -> Result<Affine2> {
        ensure!(
            (0. ..=self.length).contains(&x),
            "Text falls outside the baseline"
        );
        let i = self
            .lengths
            .partition_point(|&d| d <= x)
            .min(self.points.len() - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let t = (x - self.lengths[i - 1]) / (self.lengths[i] - self.lengths[i - 1]);
        let [px, py] = lerp(a, b, t);
        let [dx, dy] = sub(b, a);
        Ok(Affine2::rotate(dy.atan2(dx).to_degrees()).then(Affine2::translate(px, py)))
    }
}
impl TextSource {
    pub fn validate(&self) -> Result<()> {
        let o = &self.options;
        let size = o.text.chars().count();
        ensure!(
            size <= 4096 && o.text.chars().any(|c| !c.is_whitespace()),
            "Enter 1 to 4096 characters"
        );
        ensure!(
            (0.051..=10_000.).contains(&o.height_mm)
                && (-0.2..=10.).contains(&o.letter_spacing)
                && (0.8..=10.).contains(&o.line_spacing)
                && o.origin.iter().all(|v| v.is_finite() && v.abs() <= 1e7),
            "Invalid lettering size or spacing"
        );
        ensure!(
            self.corrections
                .iter()
                .all(|(&i, &v)| i < size && i > 0 && v.is_finite() && v.abs() <= 1e5),
            "Invalid pair adjustment"
        );
        ensure!(
            self.width_mm.is_none_or(|v| (0.001..=1e7).contains(&v)),
            "Invalid fitted text width"
        );
        if !self.guide.is_empty() {
            ensure!(
                (2..=100_000).contains(&self.guide.len())
                    && self
                        .guide
                        .iter()
                        .flatten()
                        .all(|x| x.is_finite() && x.abs() <= 1e8)
                    && o.arc.is_none(),
                "Choose one valid baseline"
            );
        }
        if let Some(a) = o.arc {
            ensure!(
                (0.50001..=1e7).contains(&a.radius_mm)
                    && a.center.iter().all(|x| x.is_finite() && x.abs() <= 1e7)
                    && a.start_angle_deg.is_finite(),
                "Invalid baseline arc"
            );
        }
        if let Some(font) = &self.font {
            font.validate()?;
            for ch in o.text.chars().filter(|ch| !matches!(ch, '\r' | '\n')) {
                font.glyph(ch)?;
            }
        }
        Ok(())
    }

    pub fn layout(&self, tol: f64) -> Result<Vec<Path2>> {
        self.validate()?;
        ensure!(tol.is_finite() && tol >= 1e-7, "Invalid drawing tolerance");
        let o = &self.options;
        let h = o.height_mm;
        let guide = Guide::new(&self.guide)?;
        let mut output = vec![];
        let mut budget = 100_000usize;
        let mut index = 0;
        for (row, line) in o.text.split('\n').enumerate() {
            let mut glyphs = Vec::new();
            let mut width = 0.;
            let mut prev = None;
            for ch in line.chars() {
                let pos = index;
                index += 1;
                if ch == '\r' {
                    continue;
                }
                let advance = h * if let Some(f) = &self.font {
                    f.glyph(ch)?.1
                } else {
                    super::text::builtin_advance(ch)?
                };
                if let Some(left) = prev {
                    let kern = if self.kerning {
                        self.font.as_ref().map_or(0., |f| f.kerning(left, ch))
                    } else {
                        0.
                    };
                    width += h * (o.letter_spacing + kern)
                        + self.corrections.get(&pos).copied().unwrap_or(0.);
                }
                glyphs.push((ch, width, advance));
                width += advance;
                prev = Some(ch);
            }
            index += 1;
            if line.trim().is_empty() {
                continue;
            }
            ensure!(
                width > 0. && width.is_finite(),
                "Text width must be positive"
            );
            let fitted = self.width_mm.unwrap_or(width);
            let scale = fitted / width;
            let align = match o.align {
                TextAlign::Left => 0.,
                TextAlign::Center => 0.5,
                TextAlign::Right => 1.,
            };
            let shift = align * (guide.length - fitted);
            let y = -(row as f64) * o.line_spacing * h;
            if !self.guide.is_empty() {
                ensure!(
                    fitted <= guide.length + 1e-9,
                    "Text exceeds the selected curve. Reduce spacing or fit the width."
                );
            }
            if let Some(arc) = o.arc {
                ensure!(
                    fitted <= std::f64::consts::TAU * arc.radius_mm + 1e-9,
                    "Text exceeds one turn"
                );
            }
            for (ch, offset, advance) in glyphs {
                if ch.is_whitespace() {
                    continue;
                }
                let x = (offset + advance * 0.5) * scale + shift;
                let frame = if !self.guide.is_empty() {
                    guide.frame(x)?
                } else if let Some(arc) = o.arc {
                    let sign = if arc.clockwise { -1. } else { 1. };
                    let angle = arc.start_angle_deg.to_radians() + sign * x / arc.radius_mm;
                    let (sn, cs) = angle.sin_cos();
                    let normal = if arc.invert_bottom && sn < 0. {
                        180.
                    } else {
                        0.
                    };
                    Affine2::rotate(angle.to_degrees() + sign * 90. + normal).then(
                        Affine2::translate(
                            arc.center[0] + cs * arc.radius_mm,
                            arc.center[1] + sn * arc.radius_mm,
                        ),
                    )
                } else {
                    Affine2::translate(o.origin[0] + x, o.origin[1])
                };
                let transform = Affine2::translate(-advance * 0.5, 0.)
                    .then(Affine2::scale(scale, 1.))
                    .then(Affine2::translate(0., y))
                    .then(frame);
                let local;
                let (glyph, placement) = if let Some(font) = &self.font {
                    (font.glyph(ch)?.0, Affine2::scale(h, h).then(transform))
                } else {
                    let options = TextOptions {
                        text: ch.to_string(),
                        height_mm: h,
                        style: o.style,
                        ..Default::default()
                    };
                    local = super::layout_text_paths(&options, tol)?;
                    (local.as_slice(), transform)
                };
                for p in glyph {
                    let path = p.transformed(placement)?;
                    let samples = path.flatten(tol, Affine2::default())?;
                    ensure!(
                        samples.iter().flatten().all(|x| x.abs() <= 1e8),
                        "Text outside drawing limits"
                    );
                    budget = budget
                        .checked_sub(samples.len())
                        .ok_or_else(|| anyhow::anyhow!("Text exceeds 100000 vertices"))?;
                    output.push(path);
                }
            }
        }
        ensure!(!output.is_empty(), "No drawable letters");
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fitting_pair_adjustments_and_tangents_are_independent() {
        let mut source = TextSource::default();
        source.options.text = "AA".into();
        source.options.height_mm = 10.;
        source.options.letter_spacing = 0.;
        source.corrections.insert(1, 1.4);
        let line = source.layout(0.01).unwrap();
        assert!((line[2].start[0] - line[0].start[0] - 8.2).abs() < 1e-9);
        source.guide = vec![[1., 2.], [11., 2.], [11., 12.]];
        source.width_mm = Some(20.);
        let fitted = source.layout(0.01).unwrap();
        assert!(distance(fitted[0].start, [1., 2.]) < 1e-9);
        assert!(distance(fitted[2].end(), [11., 12.]) < 1e-9);
        source.width_mm = Some(21.);
        assert!(source.layout(0.01).is_err());
    }
    #[test]
    fn multiline_alignment_and_spacing_use_the_requested_origin() {
        let mut source = TextSource::default();
        source.options.text = "A\nA".into();
        source.options.height_mm = 10.;
        source.options.origin = [20., 5.];
        source.options.align = TextAlign::Right;
        source.options.line_spacing = 1.5;
        let p = source.layout(0.01).unwrap();
        assert!(distance(p[0].end(), [20., 5.]) < 1e-9);
        assert!(distance(p[2].end(), [20., -10.]) < 1e-9);
    }
}
