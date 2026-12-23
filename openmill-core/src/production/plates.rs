//! Repeatable rectangular plates from a text template and delimited records.
//! All geometry is checked before modifying the drawing.
use crate::geometry2d::{
    entity_bounds, typeset::TextSource, Affine2, Path2, Point2, TextAlign, TextStyle,
    VectorDocument, VectorLayer,
};
use crate::import::fonts::{DrawingFont, FontSubset};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Keep styling independent of the original inscription and its guide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlateStyle {
    font: Option<FontSubset>,
    kerning: bool,
    kind: TextStyle,
    tracking: f64,
    leading: f64,
    align: TextAlign,
}

impl From<&TextSource> for PlateStyle {
    fn from(src: &TextSource) -> Self {
        Self {
            font: src.font.clone(),
            kerning: src.kerning,
            kind: src.options.style,
            tracking: src.options.letter_spacing,
            leading: src.options.line_spacing,
            align: src.options.align,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlateTemplate {
    pub name: String,
    pub pattern: String,
    pub sheet: Point2,
    pub plate: Point2,
    pub margin: f64,
    pub gap: f64,
    pub padding: f64,
    pub border: bool,
    pub height: f64,
    pub first_number: u32,
    pub digits: usize,
    /// Optional lettering style from a previously saved drawing.
    pub style: Option<PlateStyle>,
}
impl Default for PlateTemplate {
    fn default() -> Self {
        Self {
            name: "Tabliczki".into(),
            pattern: "{nr} - {nazwa}".into(),
            sheet: [200., 100.],
            plate: [60., 25.],
            margin: 5.,
            gap: 3.,
            padding: 2.,
            border: true,
            height: 7.,
            first_number: 1,
            digits: 3,
            style: None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub layer: String,
    pub size: Point2,
}
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PlateLibrary {
    pub templates: BTreeMap<String, PlateTemplate>,
    pub sheets: Vec<Sheet>,
    pub variables: BTreeMap<String, String>,
}
impl PlateLibrary {
    pub fn is_empty(&self) -> bool {
        self.templates.is_empty() && self.sheets.is_empty() && self.variables.is_empty()
    }
    pub fn validate(&self, layers: &[VectorLayer]) -> Result<()> {
        ensure!(
            self.templates.len() <= 100 && self.sheets.len() <= 500 && self.variables.len() <= 256,
            "Plate library exceeds limits"
        );
        let mut ids = BTreeSet::new();
        for sheet in &self.sheets {
            ensure!(
                sheet.size.into_iter().all(|v| (0.01..=1e6).contains(&v))
                    && ids.insert(&sheet.layer)
                    && layers.iter().any(|l| l.id == sheet.layer),
                "Missing or invalid production sheet"
            );
        }
        for (k, v) in &self.variables {
            ensure!(
                valid_field(k) && v.len() <= 4096,
                "Invalid document variable"
            );
        }
        for (name, t) in &self.templates {
            ensure!(name == &t.name, "Inconsistent template name");
            t.capacity()?;
        }
        Ok(())
    }
}
fn valid_field(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name != "nr"
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Quoted fields and doubled quotes. Delimiters inside a quoted field are literal.
fn fields(line: &str, delimiter: char) -> Result<Vec<String>> {
    let mut out = vec![];
    let mut chars = line.chars().peekable();
    loop {
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            loop {
                match chars.next() {
                    Some('"') if chars.peek() == Some(&'"') => {
                        chars.next();
                        value.push('"');
                    }
                    Some('"') => break,
                    Some(c) => value.push(c),
                    None => bail!("Unclosed quote"),
                }
            }
            ensure!(
                chars.peek().is_none_or(|&c| c == delimiter),
                "Unexpected text following a quoted field"
            );
        } else {
            while chars.peek().is_some_and(|&c| c != delimiter) {
                let c = chars.next().unwrap();
                ensure!(c != '"', "Unexpected double quote");
                value.push(c);
            }
        }
        out.push(value.trim().to_owned());
        ensure!(out.len() <= 128, "Maximum 128 columns");
        if chars.next().is_none() {
            break;
        }
    }
    Ok(out)
}

impl PlateTemplate {
    pub fn capacity(&self) -> Result<[usize; 2]> {
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 256
                && !self.pattern.trim().is_empty()
                && self.pattern.len() <= 4096,
            "Name and template required"
        );
        ensure!(
            self.sheet
                .into_iter()
                .chain(self.plate)
                .all(|x| (0.01..=1e6).contains(&x))
                && [self.margin, self.gap, self.padding]
                    .into_iter()
                    .all(|x| (0. ..=1e6).contains(&x))
                && self.plate.into_iter().all(|v| 2. * self.padding < v)
                && (0.1..=1000.).contains(&self.height)
                && self.digits <= 10,
            "Invalid plate dimensions"
        );
        if let Some(s) = &self.style {
            if let Some(f) = &s.font {
                f.validate()?;
            }
            ensure!(
                (-0.2..=10.).contains(&s.tracking) && (0.8..=10.).contains(&s.leading),
                "Invalid plate text spacing"
            );
            if let TextStyle::Outlined { stroke_width_mm } = s.kind {
                ensure!(
                    stroke_width_mm > 0.01 && stroke_width_mm <= self.height,
                    "Invalid lettering stroke"
                );
            }
        }
        let count = std::array::from_fn(|i| {
            ((self.sheet[i] - 2. * self.margin + self.gap) / (self.plate[i] + self.gap)).floor()
                as usize
        });
        ensure!(
            count[0] > 0 && count[1] > 0,
            "Plate does not fit the sheet margins"
        );
        Ok(count)
    }

    pub fn expand(
        &self,
        data: &str,
        delimiter: char,
        vars: &BTreeMap<String, String>,
    ) -> Result<Vec<String>> {
        self.capacity()?;
        ensure!(data.len() <= 1_048_576, "Table exceeds 1 MiB");
        let mut lines = data.trim_start_matches('\u{feff}').lines();
        let header = fields(lines.next().context("Missing header")?, delimiter)?;
        let mut keys = BTreeSet::new();
        for name in &header {
            ensure!(
                valid_field(name) && keys.insert(name) && !vars.contains_key(name),
                "Empty, reserved or ambiguous column: {name}"
            );
        }
        let mut rows = vec![];
        for (i, line) in lines.enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            ensure!(rows.len() < 1000, "Maximum 1000 plates");
            let values = fields(line, delimiter).with_context(|| format!("Row {}", i + 2))?;
            ensure!(
                values.len() == header.len(),
                "Wrong column count on row {}",
                i + 2
            );
            let mut out = String::new();
            let mut tail = self.pattern.as_str();
            while let Some((literal, after)) = tail.split_once('{') {
                ensure!(!literal.contains('}'), "Unmatched closing brace");
                out.push_str(literal);
                let (name, rest) = after.split_once('}').context("Unclosed placeholder")?;
                if name == "nr" {
                    let value = self
                        .first_number
                        .checked_add(rows.len() as u32)
                        .context("Serial number overflow")?;
                    out.push_str(&format!("{:0width$}", value, width = self.digits));
                } else {
                    let value = header
                        .iter()
                        .position(|h| h == name)
                        .map(|k| &values[k])
                        .or_else(|| vars.get(name))
                        .with_context(|| format!("Unknown field {{{name}}}"))?;
                    ensure!(!value.is_empty(), "Missing {name} on row {}", i + 2);
                    out.push_str(value);
                }
                ensure!(out.len() <= 4096, "Plate text too long");
                tail = rest;
            }
            ensure!(!tail.contains('}'), "Unmatched closing brace");
            out.push_str(tail);
            ensure!(
                !out.trim().is_empty() && out.len() <= 4096,
                "Empty or long plate text"
            );
            rows.push(out);
        }
        ensure!(!rows.is_empty(), "Provide at least one data row");
        Ok(rows)
    }

    /// Build in a detached document; a late missing glyph leaves no partial sheets.
    pub fn generate(
        &self,
        doc: &mut VectorDocument,
        labels: &[String],
        font: Option<&DrawingFont>,
    ) -> Result<Vec<String>> {
        ensure!(
            !labels.is_empty() && labels.len() <= 1000,
            "Choose 1 to 1000 plates"
        );
        let [cols, rows] = self.capacity()?;
        let capacity = cols.saturating_mul(rows);
        let sheets = labels.len().div_ceil(capacity);
        ensure!(
            doc.plates.sheets.len() + sheets <= 500
                && doc.entities.len() + labels.len() * (1 + usize::from(self.border)) <= 10000,
            "Sheet or drawing object limit exceeded"
        );
        let mut batch = VectorDocument {
            layers: vec![],
            tolerance_mm: doc.tolerance_mm,
            ..Default::default()
        };
        let mut vertices = 0usize;
        let mut ids = vec![];
        let [w, h] = self.plate;
        for (i, label) in labels.iter().enumerate() {
            let slot = i % capacity;
            if slot == 0 {
                let id = crate::job::new_entity_id();
                batch.layers.push(VectorLayer {
                    id: id.clone(),
                    name: format!("{} · {}/{}", self.name, i / capacity + 1, sheets),
                    visible: i == 0,
                    locked: false,
                    color: None,
                });
                batch.plates.sheets.push(Sheet {
                    layer: id.clone(),
                    size: self.sheet,
                });
                ids.push(id);
            }
            let layer = ids.last().unwrap().clone();
            let left = -self.sheet[0] * 0.5 + self.margin + (slot % cols) as f64 * (w + self.gap);
            let bottom =
                self.sheet[1] * 0.5 - self.margin - h - (slot / cols) as f64 * (h + self.gap);
            let mut source = TextSource::default();
            if let Some(s) = &self.style {
                source.options.letter_spacing = s.tracking;
                source.options.line_spacing = s.leading;
                source.options.style = s.kind;
                source.options.align = s.align;
                source.kerning = s.kerning;
                if font.is_none() {
                    source.font = s
                        .font
                        .as_ref()
                        .map(|f| f.for_inscription(label))
                        .transpose()
                        .with_context(|| format!("Plate {}", i + 1))?;
                }
            }
            source.options.text = label.clone();
            source.options.height_mm = self.height;
            if let Some(font) = font {
                source.font = Some(font.subset(label)?);
            }
            let paths = source
                .layout(doc.tolerance_mm)
                .with_context(|| format!("Plate {}", i + 1))?;
            vertices += paths.iter().map(|p| p.segments.len() + 1).sum::<usize>();
            ensure!(vertices <= 250_000, "Plate batch exceeds 250000 vertices");
            let text_id = batch.add(label.chars().take(64).collect::<String>(), paths);
            let text = batch.entities.last_mut().unwrap();
            text.layer_id = layer.clone();
            text.source_text = Some(std::sync::Arc::new(source));
            let (lo, hi) = entity_bounds(text, doc.tolerance_mm)?;
            let target = [w - 2. * self.padding, h - 2. * self.padding];
            let mut scale = 1_f64;
            for k in 0..2 {
                let size = hi[k] - lo[k];
                if size > 0. {
                    scale = scale.min(target[k] / size);
                }
            }
            ensure!(
                scale >= 1e-5,
                "Plate lettering shrank below the drawing limit"
            );
            text.transform = Affine2::translate(-(lo[0] + hi[0]) * 0.5, -(lo[1] + hi[1]) * 0.5)
                .then(Affine2::scale(scale, scale))
                .then(Affine2::translate(left + w * 0.5, bottom + h * 0.5));
            let (min, max) = entity_bounds(text, doc.tolerance_mm)?;
            for k in 0..2 {
                let centre = [left + w * 0.5, bottom + h * 0.5][k];
                ensure!(
                    min[k] >= centre - target[k] * 0.5 - doc.tolerance_mm
                        && max[k] <= centre + target[k] * 0.5 + doc.tolerance_mm,
                    "Lettering exceeds the plate margin"
                );
            }
            if self.border {
                let frame = batch.add(
                    format!("{} #{}", self.name, i + 1),
                    vec![Path2::rectangle(left, bottom, w, h)?],
                );
                batch.entities.last_mut().unwrap().layer_id = layer;
                batch.groups.push(vec![frame, text_id]);
            }
        }
        batch.validate()?;
        doc.layers.extend(batch.layers);
        doc.entities.extend(batch.entities);
        doc.groups.extend(batch.groups);
        doc.plates.sheets.extend(batch.plates.sheets);
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn serial_numbers_variables_and_quoted_cells_are_expanded_once() {
        let t = PlateTemplate {
            pattern: "{firma} / {nr} / {nazwa} / {typ}".into(),
            first_number: 98,
            ..Default::default()
        };
        let vars = BTreeMap::from([("firma".into(), "OM".into())]);
        let data = "nazwa;typ\r\n\"K;1\";\"A\"\"B\"\r\nB;{nr}\nC;A";
        assert_eq!(
            t.expand(data, ';', &vars).unwrap(),
            [
                "OM / 098 / K;1 / A\"B",
                "OM / 099 / B / {nr}",
                "OM / 100 / C / A"
            ]
        );
        for bad in [
            "nazwa;nazwa\n1;2",
            "nazwa;typ\nA;",
            "nazwa;typ\nA",
            "nazwa;typ\n\"A;B",
            "nazwa;firma\nA;B",
        ] {
            assert!(t.expand(bad, ';', &vars).is_err());
        }
    }

    #[test]
    fn grid_respects_margins_and_sheet_visibility_and_fails_atomically() {
        let t = PlateTemplate {
            sheet: [100., 60.],
            plate: [44., 24.],
            margin: 5.,
            gap: 2.,
            ..Default::default()
        };
        assert_eq!(t.capacity().unwrap(), [2, 2]);
        let labels = t
            .expand(
                "nazwa\nA\nB\nC\nD\nLONG LABEL THAT MUST FIT",
                ';',
                &Default::default(),
            )
            .unwrap();
        let mut doc = VectorDocument::default();
        let ids = t.generate(&mut doc, &labels, None).unwrap();
        assert_eq!(ids.len(), 2);
        assert!(doc.layers[1].visible && !doc.layers[2].visible);
        assert_eq!(doc.groups.len(), 5);
        assert_eq!(doc.entities[1].paths[0].start, [-45., 1.]);
        assert_eq!(doc.entities[7].paths[0].start, [1., -25.]);
        assert_eq!(doc.entities[9].layer_id, ids[1]);
        let (lo, hi) = entity_bounds(&doc.entities[8], doc.tolerance_mm).unwrap();
        assert!(lo[0] >= -43.0001 && hi[0] <= -2.9999 && lo[1] >= 2.9999 && hi[1] <= 23.0001);
        assert!(doc.profile_paths(&doc.groups[4]).is_err());
        let before = serde_json::to_vec(&doc).unwrap();
        assert!(t
            .generate(&mut doc, &["OK".into(), " ".into()], None)
            .is_err());
        assert!(t
            .generate(&mut doc, &["OK".into(), "Ω".into()], None)
            .is_err());
        assert_eq!(serde_json::to_vec(&doc).unwrap(), before);
        doc.validate().unwrap();
    }
}
