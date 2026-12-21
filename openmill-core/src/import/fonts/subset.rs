//! Store drawing geometry for the characters actually used. Do not copy
//! font files or depend on a particular Windows font directory in an OMP.
use super::{decode_shx_bytecode, ShxFont};
use crate::geometry2d::{Affine2, Curve2, Path2, Point2};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

pub enum DrawingFont {
    Outline { label: String, data: Vec<u8> },
    Stroke(ShxFont),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FontSubset {
    pub label: String,
    pub single_line: bool,
    glyphs: BTreeMap<char, Letter>,
    pairs: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Letter {
    pub paths: Vec<Path2>,
    pub advance: f64,
}

impl FontSubset {
    /// Avoid repeating the entire template alphabet in each generated plate.
    pub(crate) fn for_inscription(&self, label: &str) -> Result<Self> {
        let chars = label
            .chars()
            .filter(|ch| !matches!(ch, '\r' | '\n'))
            .collect::<BTreeSet<_>>();
        let mut glyphs = BTreeMap::new();
        for ch in &chars {
            let glyph = self
                .glyphs
                .get(ch)
                .with_context(|| format!("{} · brak znaku „{ch}”", self.label))?;
            glyphs.insert(*ch, glyph.clone());
        }
        let pairs = self
            .pairs
            .iter()
            .filter(|(k, _)| k.chars().all(|c| chars.contains(&c)))
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        Ok(Self {
            label: self.label.clone(),
            single_line: self.single_line,
            glyphs,
            pairs,
        })
    }

    pub fn len(&self) -> usize {
        self.glyphs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }
    pub(crate) fn glyph(&self, ch: char) -> Result<(&[Path2], f64)> {
        let glyph = self
            .glyphs
            .get(&ch)
            .with_context(|| format!("{} · brak znaku „{ch}”. Wczytaj plik fontu.", self.label))?;
        Ok((&glyph.paths, glyph.advance))
    }
    pub fn kerning(&self, left: char, right: char) -> f64 {
        self.pairs
            .get(&format!("{left}{right}"))
            .copied()
            .unwrap_or(0.)
    }
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            !self.is_empty()
                && self.len() <= 512
                && self.pairs.len() <= 4096
                && self
                    .pairs
                    .values()
                    .all(|v| v.is_finite() && v.abs() <= 100.),
            "Invalid font subset"
        );
        let mut count = 0;
        for g in self.glyphs.values() {
            ensure!(
                g.advance.is_finite() && (0. ..=100.).contains(&g.advance),
                "Invalid glyph advance"
            );
            for path in &g.paths {
                count += path.segments.len();
                ensure!(count <= 100_000, "Font subset exceeds segment limit");
                path.flatten(0.0001, Affine2::default())?;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Outline {
    paths: Vec<Path2>,
    current: Option<Path2>,
    scale: f64,
}
impl Outline {
    fn p(&self, x: f32, y: f32) -> Point2 {
        [x as f64 * self.scale, y as f64 * self.scale]
    }
    fn push(&mut self, segment: Curve2) {
        if let Some(p) = &mut self.current {
            p.segments.push(segment);
        }
    }
}
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.current = Some(Path2 {
            start: self.p(x, y),
            segments: vec![],
            closed: true,
        });
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(Curve2::Line { end: self.p(x, y) });
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.push(Curve2::Quadratic {
            control: self.p(x1, y1),
            end: self.p(x, y),
        });
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.push(Curve2::Cubic {
            control1: self.p(x1, y1),
            control2: self.p(x2, y2),
            end: self.p(x, y),
        });
    }
    fn close(&mut self) {
        if let Some(p) = self.current.take().filter(|p| !p.segments.is_empty()) {
            self.paths.push(p);
        }
    }
}

fn lookup(face: &Face<'_>, ch: char) -> Result<GlyphId> {
    face.glyph_index(ch)
        .filter(|gid| gid.0 != 0)
        .with_context(|| format!("Font does not contain ‘{ch}’"))
}
impl DrawingFont {
    pub fn read(path: &Path) -> Result<Self> {
        ensure!(
            std::fs::metadata(path)?.len() <= 32 * 1024 * 1024,
            "Font exceeds 32 MiB"
        );
        let data = std::fs::read(path)?;
        let label = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Font")
            .to_owned();
        if data.starts_with(b"AutoCAD-86") {
            return Ok(Self::Stroke(ShxFont::from_bytes(&data, &label)?));
        }
        Face::parse(&data, 0).map_err(|e| anyhow::anyhow!("Cannot read font: {e:?}"))?;
        Ok(Self::Outline { label, data })
    }
    pub fn label(&self) -> &str {
        match self {
            Self::Outline { label, .. } => label,
            Self::Stroke(f) => &f.name,
        }
    }
    pub fn subset(&self, text: &str) -> Result<FontSubset> {
        ensure!(text.chars().count() <= 4096, "Text exceeds 4096 characters");
        let chars = text
            .chars()
            .filter(|c| !matches!(c, '\n' | '\r'))
            .collect::<BTreeSet<_>>();
        ensure!(chars.len() <= 512, "Choose at most 512 distinct characters");
        let mut glyphs = BTreeMap::new();
        let mut pairs = BTreeMap::new();
        match self {
            Self::Outline { data, .. } => {
                let face =
                    Face::parse(data, 0).map_err(|e| anyhow::anyhow!("Cannot read font: {e:?}"))?;
                let scale = 1. / f64::from(face.units_per_em());
                for ch in chars {
                    let gid = lookup(&face, ch)?;
                    let mut builder = Outline {
                        scale,
                        ..Default::default()
                    };
                    let bounds = face.outline_glyph(gid, &mut builder);
                    builder.close();
                    ensure!(
                        ch.is_whitespace() || (bounds.is_some() && !builder.paths.is_empty()),
                        "Missing vector outline for ‘{ch}’"
                    );
                    let advance = f64::from(
                        face.glyph_hor_advance(gid)
                            .context("Missing glyph metrics")?,
                    ) * scale;
                    glyphs.insert(
                        ch,
                        Letter {
                            paths: builder.paths,
                            advance,
                        },
                    );
                }
                if let Some(kern) = face.tables().kern {
                    for line in text.lines() {
                        for (a, b) in line.chars().zip(line.chars().skip(1)) {
                            let (left, right) = (lookup(&face, a)?, lookup(&face, b)?);
                            let amount = kern
                                .subtables
                                .into_iter()
                                .filter(|s| {
                                    s.horizontal
                                        && !s.variable
                                        && !s.has_cross_stream
                                        && !s.has_state_machine
                                })
                                .filter_map(|s| s.glyphs_kerning(left, right))
                                .map(f64::from)
                                .sum::<f64>()
                                * scale;
                            if amount != 0. {
                                pairs.insert(format!("{a}{b}"), amount);
                            }
                        }
                    }
                }
            }
            Self::Stroke(font) => {
                for ch in chars {
                    let advance = if ch == ' ' {
                        0.45
                    } else {
                        let code = font
                            .glyphs
                            .get(&(ch as u32))
                            .with_context(|| format!("SHX does not contain ‘{ch}’"))?;
                        let (_, end) = decode_shx_bytecode(code, &font.glyphs, 0);
                        (end[0] / font.above).max(0.25)
                    };
                    let paths = font.layout_text(&ch.to_string(), 1., [0.; 2], 0.)?;
                    ensure!(ch == ' ' || !paths.is_empty(), "Missing SHX strokes");
                    glyphs.insert(ch, Letter { paths, advance });
                }
            }
        }
        let result = FontSubset {
            label: self.label().to_owned(),
            single_line: matches!(self, Self::Stroke(_)),
            glyphs,
            pairs,
        };
        result.validate()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(target_os = "windows")]
    fn windows_opentype_keeps_cubic_contours() {
        let path = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
            .join("Fonts/FrankRuhlHofshi-Regular.otf");
        if !path.is_file() {
            return;
        }
        let font = DrawingFont::read(&path).unwrap();
        let set = font.subset("O").unwrap();
        let paths = set.glyph('O').unwrap().0;
        assert!(paths.len() >= 2 && paths.iter().all(|p| p.closed));
        assert!(paths
            .iter()
            .flat_map(|p| &p.segments)
            .any(|s| matches!(s, Curve2::Cubic { .. })));
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn windows_outline_subset_keeps_polish_curves_and_pair_adjustments() {
        let path =
            std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts/arial.ttf");
        if !path.is_file() {
            return;
        }
        let font = DrawingFont::read(&path).unwrap();
        let set = font.subset("AV Żółć").unwrap();
        assert_eq!(set.len(), 7);
        assert!(set.glyph('Ż').unwrap().0.len() >= 2);
        assert!(set
            .glyph('ó')
            .unwrap()
            .0
            .iter()
            .flat_map(|p| &p.segments)
            .any(|s| matches!(s, Curve2::Quadratic { .. })));
        assert!(set.glyph('X').is_err());
        assert!(set.kerning('A', 'V') < 0.);
        let saved = serde_json::to_vec(&set).unwrap();
        assert!(saved.len() < std::fs::metadata(&path).unwrap().len() as usize);
        assert_eq!(serde_json::from_slice::<FontSubset>(&saved).unwrap(), set);
    }
}
