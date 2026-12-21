//! Pure-Rust TrueType (`.ttf`) and AutoCAD Shape (`.shx`) font importers (Etap E8).
//!
//! Parses binary glyph geometry directly without external crate dependencies and emits
//! exact millimetre [`Path2`] contours (`Curve2::Line` / `Curve2::Quadratic`) ready for
//! `2D Design`, `Outline V-Carve`, `2D Pocket`, `2D Profile`, `DiamondDragEngrave`, and `Laser`.

use crate::geometry2d::{Affine2, Curve2, Path2, Point2, VectorEntity, VectorFillRule};
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::collections::HashMap;
use std::path::Path;
mod subset;
pub use subset::{DrawingFont, FontSubset};

/// Parsed font container supporting TrueType outlines (`.ttf`) and AutoCAD single-line shapes (`.shx`).
#[derive(Debug, Clone)]
pub enum LoadedFont {
    Ttf(TtfFont),
    Shx(ShxFont),
}

impl LoadedFont {
    /// Human-readable font family / format tag.
    pub fn label(&self) -> &str {
        match self {
            LoadedFont::Ttf(f) => &f.name,
            LoadedFont::Shx(f) => &f.name,
        }
    }

    /// True for single-line `.shx` fonts, false for closed TrueType outline `.ttf` fonts.
    pub fn is_single_line(&self) -> bool {
        matches!(self, LoadedFont::Shx(_))
    }

    /// Layout a UTF-8 string into millimetre vector paths anchored at `origin`.
    pub fn layout_text(
        &self,
        text: &str,
        height_mm: f64,
        origin: Point2,
        letter_spacing_mm: f64,
    ) -> Result<Vec<Path2>> {
        match self {
            LoadedFont::Ttf(f) => f.layout_text(text, height_mm, origin, letter_spacing_mm),
            LoadedFont::Shx(f) => f.layout_text(text, height_mm, origin, letter_spacing_mm),
        }
    }
}

/// Detect format and parse `.ttf` or `.shx` font bytes.
pub fn load_font_bytes(bytes: &[u8], fallback_name: &str) -> Result<LoadedFont> {
    if bytes.starts_with(b"AutoCAD-86") {
        Ok(LoadedFont::Shx(ShxFont::from_bytes(bytes, fallback_name)?))
    } else if bytes.len() >= 12
        && (bytes[0..4] == [0x00, 0x01, 0x00, 0x00] || &bytes[0..4] == b"true")
    {
        Ok(LoadedFont::Ttf(TtfFont::from_bytes(bytes, fallback_name)?))
    } else {
        bail!("Unsupported or corrupt font file: expected TrueType (.ttf) or AutoCAD (.shx) header")
    }
}

/// Read and parse a `.ttf` or `.shx` file from disk.
pub fn load_font_from_file(path: &Path) -> Result<LoadedFont> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("Failed to read font file {}", path.display()))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Font");
    load_font_bytes(&bytes, name)
}

/// Convenience helper: parse font bytes and build a [`VectorEntity`] directly usable in `VectorDocument`.
pub fn layout_font_text_entity(
    font: &LoadedFont,
    text: &str,
    height_mm: f64,
    origin: Point2,
    letter_spacing_mm: f64,
    layer_id: &str,
) -> Result<VectorEntity> {
    let paths = font.layout_text(text, height_mm, origin, letter_spacing_mm)?;
    Ok(VectorEntity {
        id: crate::job::new_entity_id(),
        name: format!("Font: {}", text.lines().next().unwrap_or("Text")),
        layer_id: layer_id.to_string(),
        paths,
        transform: Affine2::default(),
        revision: 1,
        fill_rule: VectorFillRule::EvenOdd,
        source_image_id: None,
        source_trace: None,
        source_text: None,
    })
}

// ---------------------------------------------------------------------------
// Binary reader helpers
// ---------------------------------------------------------------------------

struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    fn u8_at(&self, off: usize) -> Result<u8> {
        self.data
            .get(off)
            .copied()
            .ok_or_else(|| anyhow!("Unexpected EOF reading u8 at {off}"))
    }

    fn i8_at(&self, off: usize) -> Result<i8> {
        Ok(self.u8_at(off)? as i8)
    }

    fn u16_be(&self, off: usize) -> Result<u16> {
        let s = self
            .data
            .get(off..off + 2)
            .ok_or_else(|| anyhow!("Unexpected EOF reading u16 at {off}"))?;
        Ok(u16::from_be_bytes([s[0], s[1]]))
    }

    fn i16_be(&self, off: usize) -> Result<i16> {
        let s = self
            .data
            .get(off..off + 2)
            .ok_or_else(|| anyhow!("Unexpected EOF reading i16 at {off}"))?;
        Ok(i16::from_be_bytes([s[0], s[1]]))
    }

    fn u32_be(&self, off: usize) -> Result<u32> {
        let s = self
            .data
            .get(off..off + 4)
            .ok_or_else(|| anyhow!("Unexpected EOF reading u32 at {off}"))?;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn u16_le(&self, off: usize) -> Result<u16> {
        let s = self
            .data
            .get(off..off + 2)
            .ok_or_else(|| anyhow!("Unexpected EOF reading u16_le at {off}"))?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn slice(&self, off: usize, len: usize) -> Result<&'a [u8]> {
        self.data
            .get(off..off.saturating_add(len))
            .ok_or_else(|| anyhow!("Table or slice out of bounds ({off}..+{len})"))
    }
}

// ---------------------------------------------------------------------------
// TrueType (.ttf) SFNT parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct TtfGlyph {
    contours: Vec<Vec<(Point2, bool)>>,
    advance_width: u16,
}

/// Pure-Rust TrueType (`.ttf`) outline font.
#[derive(Debug, Clone)]
pub struct TtfFont {
    pub name: String,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    cmap: HashMap<u32, u16>,
    glyphs: Vec<TtfGlyph>,
}

impl TtfFont {
    /// Parse a TrueType `.ttf` binary stream.
    pub fn from_bytes(bytes: &[u8], fallback_name: &str) -> Result<Self> {
        let r = Reader::new(bytes);
        ensure!(bytes.len() >= 12, "TTF header truncated");
        let sfnt = r.u32_be(0)?;
        ensure!(
            sfnt == 0x0001_0000 || &bytes[0..4] == b"true",
            "Unsupported SFNT version 0x{sfnt:08X} (only TrueType .ttf outlines are supported)"
        );
        let num_tables = r.u16_be(4)? as usize;
        ensure!(bytes.len() >= 12 + num_tables * 16, "TTF table directory truncated");

        let mut tables: HashMap<[u8; 4], (usize, usize)> = HashMap::new();
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            let tag: [u8; 4] = bytes[rec..rec + 4].try_into()?;
            let off = r.u32_be(rec + 8)? as usize;
            let len = r.u32_be(rec + 12)? as usize;
            ensure!(off.saturating_add(len) <= bytes.len(), "TTF table {:?} exceeds EOF", tag);
            tables.insert(tag, (off, len));
        }

        let head = get_table(bytes, &tables, *b"head")?;
        ensure!(head.len() >= 54, "TTF head table truncated");
        let hr = Reader::new(head);
        let units_per_em = hr.u16_be(18)?;
        ensure!(units_per_em > 0, "TTF head unitsPerEm cannot be zero");
        let index_to_loc_format = hr.i16_be(50)?;

        let maxp = get_table(bytes, &tables, *b"maxp")?;
        ensure!(maxp.len() >= 6, "TTF maxp table truncated");
        let num_glyphs = Reader::new(maxp).u16_be(4)? as usize;

        let hhea = get_table(bytes, &tables, *b"hhea")?;
        ensure!(hhea.len() >= 36, "TTF hhea table truncated");
        let hhr = Reader::new(hhea);
        let ascender = hhr.i16_be(4)?;
        let descender = hhr.i16_be(6)?;
        let num_hmetrics = hhr.u16_be(34)? as usize;

        let hmtx = get_table(bytes, &tables, *b"hmtx")?;
        let advances = parse_hmtx(hmtx, num_hmetrics, num_glyphs)?;

        let cmap_tbl = get_table(bytes, &tables, *b"cmap")?;
        let cmap = parse_cmap(cmap_tbl)?;

        let loca = get_table(bytes, &tables, *b"loca")?;
        let glyf = get_table(bytes, &tables, *b"glyf")?;
        let offsets = parse_loca(loca, num_glyphs, index_to_loc_format, glyf.len())?;

        let mut glyphs = Vec::with_capacity(num_glyphs);
        for gid in 0..num_glyphs {
            let start = offsets[gid];
            let end = offsets[gid + 1];
            let contours = if start < end {
                parse_glyf_entry(glyf, &offsets, gid, 0)?
            } else {
                Vec::new()
            };
            glyphs.push(TtfGlyph {
                contours,
                advance_width: advances.get(gid).copied().unwrap_or(units_per_em / 2),
            });
        }

        let name = tables
            .get(b"name")
            .and_then(|(off, len)| bytes.get(*off..*off + *len))
            .and_then(parse_name_family)
            .unwrap_or_else(|| fallback_name.to_string());

        Ok(Self {
            name,
            units_per_em,
            ascender,
            descender,
            cmap,
            glyphs,
        })
    }

    /// Number of glyphs loaded in this font.
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    /// Extract closed contours for a single Unicode character at unit em scale (`1.0` = `units_per_em`).
    pub fn glyph_contours(&self, ch: char) -> Vec<Path2> {
        let Some(&gid) = self.cmap.get(&(ch as u32)) else {
            return Vec::new();
        };
        let Some(glyph) = self.glyphs.get(gid as usize) else {
            return Vec::new();
        };
        let scale = 1.0 / f64::from(self.units_per_em);
        glyph
            .contours
            .iter()
            .filter_map(|pts| contour_points_to_path2(pts, scale, [0.0, 0.0]))
            .collect()
    }

    /// Layout text into closed [`Path2`] outlines scaled so `units_per_em` matches `height_mm`.
    pub fn layout_text(
        &self,
        text: &str,
        height_mm: f64,
        origin: Point2,
        letter_spacing_mm: f64,
    ) -> Result<Vec<Path2>> {
        ensure!(height_mm > 0.0 && height_mm.is_finite(), "height_mm must be finite and > 0");
        let scale = height_mm / f64::from(self.units_per_em);
        let line_step = height_mm * 1.35;
        let mut out = Vec::new();
        let mut cursor_x = origin[0];
        let mut cursor_y = origin[1];

        for ch in text.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' {
                cursor_x = origin[0];
                cursor_y -= line_step;
                continue;
            }
            let gid = self.cmap.get(&(ch as u32)).copied().unwrap_or(0) as usize;
            let glyph = &self.glyphs[gid.min(self.glyphs.len().saturating_sub(1))];
            for pts in &glyph.contours {
                if let Some(p) = contour_points_to_path2(pts, scale, [cursor_x, cursor_y]) {
                    out.push(p);
                }
            }
            cursor_x += f64::from(glyph.advance_width) * scale + letter_spacing_mm;
        }
        Ok(out)
    }
}

fn get_table<'a>(
    bytes: &'a [u8],
    tables: &HashMap<[u8; 4], (usize, usize)>,
    tag: [u8; 4],
) -> Result<&'a [u8]> {
    let &(off, len) = tables
        .get(&tag)
        .ok_or_else(|| anyhow!("Missing required TTF table '{}'", String::from_utf8_lossy(&tag)))?;
    bytes
        .get(off..off + len)
        .ok_or_else(|| anyhow!("TTF table '{}' out of bounds", String::from_utf8_lossy(&tag)))
}

fn parse_name_family(name_tbl: &[u8]) -> Option<String> {
    let r = Reader::new(name_tbl);
    let count = r.u16_be(2).ok()? as usize;
    let str_off = r.u16_be(4).ok()? as usize;
    for i in 0..count {
        let rec = 6 + i * 12;
        let pid = r.u16_be(rec).ok()?;
        let nid = r.u16_be(rec + 6).ok()?;
        let len = r.u16_be(rec + 8).ok()? as usize;
        let off = str_off + r.u16_be(rec + 10).ok()? as usize;
        if nid == 1 && off + len <= name_tbl.len() {
            let slice = &name_tbl[off..off + len];
            if pid == 3 && len % 2 == 0 {
                let u16s: Vec<u16> = slice
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                if let Ok(s) = String::from_utf16(&u16s) {
                    if !s.trim().is_empty() {
                        return Some(s);
                    }
                }
            } else if pid == 1 || pid == 0 {
                let s = String::from_utf8_lossy(slice).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn parse_hmtx(hmtx: &[u8], num_hmetrics: usize, num_glyphs: usize) -> Result<Vec<u16>> {
    let r = Reader::new(hmtx);
    let mut adv = Vec::with_capacity(num_glyphs);
    let mut last_adv = 0u16;
    for i in 0..num_hmetrics.min(num_glyphs) {
        let off = i * 4;
        last_adv = r.u16_be(off)?;
        adv.push(last_adv);
    }
    while adv.len() < num_glyphs {
        adv.push(last_adv);
    }
    Ok(adv)
}

fn parse_cmap(cmap: &[u8]) -> Result<HashMap<u32, u16>> {
    let r = Reader::new(cmap);
    ensure!(cmap.len() >= 4, "TTF cmap table truncated");
    let num_sub = r.u16_be(2)? as usize;
    ensure!(cmap.len() >= 4 + num_sub * 8, "TTF cmap subtable directory truncated");

    let mut chosen_fmt12: Option<usize> = None;
    let mut chosen_fmt4: Option<usize> = None;
    let mut chosen_fmt0: Option<usize> = None;

    for i in 0..num_sub {
        let rec = 4 + i * 8;
        let platform = r.u16_be(rec)?;
        let encoding = r.u16_be(rec + 2)?;
        let off = r.u32_be(rec + 4)? as usize;
        if off + 2 > cmap.len() {
            continue;
        }
        let fmt = r.u16_be(off)?;
        if fmt == 12 && (platform == 3 || platform == 0) {
            chosen_fmt12.get_or_insert(off);
        } else if fmt == 4 && ((platform == 3 && encoding == 1) || platform == 0) {
            chosen_fmt4.get_or_insert(off);
        } else if fmt == 0 {
            chosen_fmt0.get_or_insert(off);
        }
    }

    let mut map = HashMap::new();
    if let Some(off) = chosen_fmt12 {
        let num_groups = r.u32_be(off + 12)? as usize;
        for g in 0..num_groups {
            let g_off = off + 16 + g * 12;
            let start_char = r.u32_be(g_off)?;
            let end_char = r.u32_be(g_off + 4)?;
            let start_gid = r.u32_be(g_off + 8)?;
            for (idx, code) in (start_char..=end_char.min(start_char + 65535)).enumerate() {
                map.insert(code, (start_gid as usize + idx) as u16);
            }
        }
    } else if let Some(off) = chosen_fmt4 {
        let seg_count_x2 = r.u16_be(off + 6)? as usize;
        let seg_count = seg_count_x2 / 2;
        let end_codes_off = off + 14;
        let start_codes_off = end_codes_off + seg_count_x2 + 2;
        let id_delta_off = start_codes_off + seg_count_x2;
        let id_range_off = id_delta_off + seg_count_x2;
        for s in 0..seg_count {
            let end_c = r.u16_be(end_codes_off + s * 2)?;
            let start_c = r.u16_be(start_codes_off + s * 2)?;
            let id_delta = r.i16_be(id_delta_off + s * 2)?;
            let range_off = r.u16_be(id_range_off + s * 2)?;
            if start_c == 0xFFFF && end_c == 0xFFFF {
                break;
            }
            for c in start_c..=end_c {
                let gid = if range_off == 0 {
                    (c as i32 + id_delta as i32).rem_euclid(65536) as u16
                } else {
                    let ptr = id_range_off + s * 2 + range_off as usize + (c - start_c) as usize * 2;
                    let raw = r.u16_be(ptr)?;
                    if raw == 0 {
                        0
                    } else {
                        (raw as i32 + id_delta as i32).rem_euclid(65536) as u16
                    }
                };
                if gid != 0 {
                    map.insert(u32::from(c), gid);
                }
            }
        }
    } else if let Some(off) = chosen_fmt0 {
        for c in 0..256usize {
            let gid = u16::from(r.u8_at(off + 6 + c)?);
            if gid != 0 {
                map.insert(c as u32, gid);
            }
        }
    } else {
        bail!("No supported cmap subtable (format 0, 4, or 12) found in TTF");
    }
    Ok(map)
}

fn parse_loca(loca: &[u8], num_glyphs: usize, format: i16, glyf_len: usize) -> Result<Vec<usize>> {
    let r = Reader::new(loca);
    let mut offsets = Vec::with_capacity(num_glyphs + 1);
    match format {
        0 => {
            ensure!(loca.len() >= (num_glyphs + 1) * 2, "TTF short loca truncated");
            for i in 0..=num_glyphs {
                let off = (r.u16_be(i * 2)? as usize) * 2;
                ensure!(off <= glyf_len, "TTF loca offset exceeds glyf length");
                offsets.push(off);
            }
        }
        1 => {
            ensure!(loca.len() >= (num_glyphs + 1) * 4, "TTF long loca truncated");
            for i in 0..=num_glyphs {
                let off = r.u32_be(i * 4)? as usize;
                ensure!(off <= glyf_len, "TTF loca offset exceeds glyf length");
                offsets.push(off);
            }
        }
        _ => bail!("Invalid TTF indexToLocFormat {format}"),
    }
    Ok(offsets)
}

fn parse_glyf_entry(
    glyf: &[u8],
    offsets: &[usize],
    gid: usize,
    depth: usize,
) -> Result<Vec<Vec<(Point2, bool)>>> {
    ensure!(depth < 8, "TTF compound glyph recursion depth exceeded");
    let start = offsets[gid];
    let end = offsets[gid + 1];
    if start >= end {
        return Ok(Vec::new());
    }
    let slice = &glyf[start..end];
    let r = Reader::new(slice);
    ensure!(slice.len() >= 10, "TTF glyph header truncated");
    let num_contours = r.i16_be(0)?;
    if num_contours == 0 {
        return Ok(Vec::new());
    }
    if num_contours > 0 {
        let nc = num_contours as usize;
        let mut cursor = 10;
        let mut end_pts = Vec::with_capacity(nc);
        for _ in 0..nc {
            end_pts.push(r.u16_be(cursor)? as usize);
            cursor += 2;
        }
        let n_pts = end_pts.last().copied().map(|v| v + 1).unwrap_or(0);
        let instr_len = r.u16_be(cursor)? as usize;
        cursor += 2 + instr_len;
        ensure!(cursor <= slice.len(), "TTF glyph instructions exceed glyph bounds");

        let mut flags = Vec::with_capacity(n_pts);
        while flags.len() < n_pts {
            let f = r.u8_at(cursor)?;
            cursor += 1;
            flags.push(f);
            if f & 0x08 != 0 {
                let rep = r.u8_at(cursor)? as usize;
                cursor += 1;
                for _ in 0..rep {
                    if flags.len() < n_pts {
                        flags.push(f);
                    }
                }
            }
        }

        let mut xs = Vec::with_capacity(n_pts);
        let mut x: i32 = 0;
        for &f in &flags {
            let dx = if f & 0x02 != 0 {
                let v = i32::from(r.u8_at(cursor)?);
                cursor += 1;
                if f & 0x10 != 0 { v } else { -v }
            } else if f & 0x10 != 0 {
                0
            } else {
                let v = i32::from(r.i16_be(cursor)?);
                cursor += 2;
                v
            };
            x += dx;
            xs.push(x as f64);
        }

        let mut ys = Vec::with_capacity(n_pts);
        let mut y: i32 = 0;
        for &f in &flags {
            let dy = if f & 0x04 != 0 {
                let v = i32::from(r.u8_at(cursor)?);
                cursor += 1;
                if f & 0x20 != 0 { v } else { -v }
            } else if f & 0x20 != 0 {
                0
            } else {
                let v = i32::from(r.i16_be(cursor)?);
                cursor += 2;
                v
            };
            y += dy;
            ys.push(y as f64);
        }

        let mut contours = Vec::with_capacity(nc);
        let mut c_start = 0;
        for c_end in end_pts {
            if c_end >= n_pts || c_end < c_start {
                break;
            }
            let mut pts = Vec::with_capacity(c_end - c_start + 1);
            for i in c_start..=c_end {
                pts.push(([xs[i], ys[i]], (flags[i] & 0x01) != 0));
            }
            contours.push(pts);
            c_start = c_end + 1;
        }
        Ok(contours)
    } else {
        // Compound glyph: flags + component index + offset/affine transform
        let mut cursor = 10;
        let mut out = Vec::new();
        loop {
            let flags = r.u16_be(cursor)?;
            let comp_gid = r.u16_be(cursor + 2)? as usize;
            cursor += 4;
            let (arg1, arg2): (i32, i32) = if flags & 0x0001 != 0 {
                let a = r.i16_be(cursor)? as i32;
                let b = r.i16_be(cursor + 2)? as i32;
                cursor += 4;
                (a, b)
            } else {
                let a = r.i8_at(cursor)? as i32;
                let b = r.i8_at(cursor + 1)? as i32;
                cursor += 2;
                (a, b)
            };
            let (mut xx, mut xy, mut yx, mut yy) = (1.0f64, 0.0f64, 0.0f64, 1.0f64);
            if flags & 0x0008 != 0 {
                let s = f64::from(r.i16_be(cursor)?) / 16384.0;
                cursor += 2;
                xx = s;
                yy = s;
            } else if flags & 0x0040 != 0 {
                xx = f64::from(r.i16_be(cursor)?) / 16384.0;
                yy = f64::from(r.i16_be(cursor + 2)?) / 16384.0;
                cursor += 4;
            } else if flags & 0x0080 != 0 {
                xx = f64::from(r.i16_be(cursor)?) / 16384.0;
                xy = f64::from(r.i16_be(cursor + 2)?) / 16384.0;
                yx = f64::from(r.i16_be(cursor + 4)?) / 16384.0;
                yy = f64::from(r.i16_be(cursor + 6)?) / 16384.0;
                cursor += 8;
            }
            let (dx, dy) = if flags & 0x0002 != 0 {
                (arg1 as f64, arg2 as f64)
            } else {
                (0.0, 0.0)
            };
            if comp_gid + 1 < offsets.len() {
                for contour in parse_glyf_entry(glyf, offsets, comp_gid, depth + 1)? {
                    let transformed = contour
                        .into_iter()
                        .map(|([px, py], on)| {
                            ([px * xx + py * yx + dx, px * xy + py * yy + dy], on)
                        })
                        .collect();
                    out.push(transformed);
                }
            }
            if flags & 0x0020 == 0 {
                break;
            }
        }
        Ok(out)
    }
}

/// Convert TrueType contour points (with implicit on-curve midpoints) to [`Path2`].
fn contour_points_to_path2(pts: &[(Point2, bool)], scale: f64, offset: Point2) -> Option<Path2> {
    if pts.len() < 2 {
        return None;
    }
    let tx = |p: Point2| [offset[0] + p[0] * scale, offset[1] + p[1] * scale];

    // Expand implicit on-curve midpoints between consecutive off-curve control points.
    let mut expanded: Vec<(Point2, bool)> = Vec::with_capacity(pts.len() * 2);
    for i in 0..pts.len() {
        let (p0, on0) = pts[i];
        let (p1, on1) = pts[(i + 1) % pts.len()];
        expanded.push((tx(p0), on0));
        if !on0 && !on1 {
            let mid = [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])];
            expanded.push((tx(mid), true));
        }
    }

    // Rotate so the sequence starts on an on-curve point (or synthesize midpoint if all off-curve).
    let start_idx = expanded.iter().position(|(_, on)| *on);
    let ordered: Vec<(Point2, bool)> = match start_idx {
        Some(idx) => expanded[idx..].iter().chain(&expanded[..idx]).copied().collect(),
        None => {
            let p0 = expanded[0].0;
            let p_last = expanded[expanded.len() - 1].0;
            let mut v = vec![([0.5 * (p0[0] + p_last[0]), 0.5 * (p0[1] + p_last[1])], true)];
            v.extend(expanded);
            v
        }
    };

    let start = ordered[0].0;
    let mut segments = Vec::new();
    let mut i = 1;
    while i < ordered.len() {
        let (p, on) = ordered[i];
        if on {
            segments.push(Curve2::Line { end: p });
            i += 1;
        } else {
            let end = if i + 1 < ordered.len() {
                ordered[i + 1].0
            } else {
                start
            };
            segments.push(Curve2::Quadratic { control: p, end });
            i += 2;
        }
    }
    Some(Path2 {
        start,
        segments,
        closed: true,
    })
}

// ---------------------------------------------------------------------------
// AutoCAD Shape Font (.shx) single-line vector parser
// ---------------------------------------------------------------------------

/// Pure-Rust AutoCAD `.shx` single-line stroke font (`shapes 1.0` & `unifont 1.0`).
#[derive(Debug, Clone)]
pub struct ShxFont {
    pub name: String,
    pub above: f64,
    pub below: f64,
    glyphs: HashMap<u32, Vec<u8>>,
}

impl ShxFont {
    /// Parse an AutoCAD `.shx` binary (`AutoCAD-86 shapes 1.0` or `AutoCAD-86 unifont 1.0`).
    pub fn from_bytes(bytes: &[u8], fallback_name: &str) -> Result<Self> {
        let hdr_end = bytes
            .iter()
            .position(|&b| b == 0x1A)
            .ok_or_else(|| anyhow!("Missing 0x1A EOF marker in SHX header"))?;
        let header = std::str::from_utf8(&bytes[..hdr_end])
            .context("Non-UTF8 SHX header")?
            .trim();
        let after = hdr_end + 1;

        let mut glyphs = HashMap::new();
        if header.starts_with("AutoCAD-86 shapes 1.0") || header.starts_with("AutoCAD-86 shapes 1.1") {
            let r = Reader::new(bytes);
            ensure!(after + 6 <= bytes.len(), "SHX shapes 1.0 index header truncated");
            let _first = r.u16_le(after)?;
            let _last = r.u16_le(after + 2)?;
            let count = r.u16_le(after + 4)? as usize;
            let idx_start = after + 6;
            ensure!(
                idx_start + count * 4 <= bytes.len(),
                "SHX shapes 1.0 index directory truncated"
            );
            let mut data_off = idx_start + count * 4;
            for i in 0..count {
                let code = u32::from(r.u16_le(idx_start + i * 4)?);
                let byte_len = r.u16_le(idx_start + i * 4 + 2)? as usize;
                let rec = r.slice(data_off, byte_len)?;
                data_off += byte_len;
                // Shape record stores NUL-terminated shape name before opcodes.
                let body = match rec.iter().position(|&b| b == 0) {
                    Some(nul) if nul + 1 < rec.len() => rec[nul + 1..].to_vec(),
                    _ => rec.to_vec(),
                };
                glyphs.insert(code, body);
            }
        } else if header.starts_with("AutoCAD-86 unifont 1.0") {
            let r = Reader::new(bytes);
            ensure!(after + 6 <= bytes.len(), "SHX unifont header truncated");
            let count_lo = r.u16_le(after)? as u32;
            let count_hi = r.u16_le(after + 2)? as u32;
            let count = ((count_hi << 16) | count_lo) as usize;
            let info_len = r.u16_le(after + 4)? as usize;
            let mut cursor = after + 6 + info_len;
            ensure!(cursor <= bytes.len(), "SHX unifont info block out of bounds");
            for _ in 0..count {
                ensure!(cursor + 4 <= bytes.len(), "SHX unifont entry truncated");
                let code = u32::from(r.u16_le(cursor)?);
                let byte_len = r.u16_le(cursor + 2)? as usize;
                cursor += 4;
                let rec = r.slice(cursor, byte_len)?;
                cursor += byte_len;
                let body = match rec.iter().position(|&b| b == 0) {
                    Some(nul) if nul + 1 < rec.len() => rec[nul + 1..].to_vec(),
                    _ => rec.to_vec(),
                };
                glyphs.insert(code, body);
            }
        } else {
            bail!("Unsupported SHX font header: '{header}'");
        }

        // Shape 0 carries font vertical extents (above, below, modes).
        let (above, below) = glyphs
            .get(&0)
            .filter(|b| b.len() >= 2 && b[0] > 0)
            .map(|b| (f64::from(b[0]), f64::from(b[1])))
            .unwrap_or((6.0, 2.0));

        Ok(Self {
            name: fallback_name.to_string(),
            above: above.max(1.0),
            below,
            glyphs,
        })
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    /// Layout text into single-line open stroke [`Path2`] polylines scaled to `height_mm`.
    pub fn layout_text(
        &self,
        text: &str,
        height_mm: f64,
        origin: Point2,
        letter_spacing_mm: f64,
    ) -> Result<Vec<Path2>> {
        ensure!(height_mm > 0.0 && height_mm.is_finite(), "height_mm must be finite and > 0");
        let unit = height_mm / self.above;
        let line_step = height_mm * 1.4;
        let mut out = Vec::new();
        let mut cx = origin[0];
        let mut cy = origin[1];

        for ch in text.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' {
                cx = origin[0];
                cy -= line_step;
                continue;
            }
            if ch == ' ' {
                cx += height_mm * 0.45 + letter_spacing_mm;
                continue;
            }
            if let Some(code_bytes) = self.glyphs.get(&(ch as u32)) {
                let (mut strokes, end_pos) = decode_shx_bytecode(code_bytes, &self.glyphs, 0);
                for path in &mut strokes {
                    path.start = [cx + path.start[0] * unit, cy + path.start[1] * unit];
                    for seg in &mut path.segments {
                        match seg {
                            Curve2::Line { end } => {
                                *end = [cx + end[0] * unit, cy + end[1] * unit];
                            }
                            Curve2::Quadratic { control, end } => {
                                *control = [cx + control[0] * unit, cy + control[1] * unit];
                                *end = [cx + end[0] * unit, cy + end[1] * unit];
                            }
                            Curve2::Cubic {
                                control1,
                                control2,
                                end,
                            } => {
                                *control1 = [cx + control1[0] * unit, cy + control1[1] * unit];
                                *control2 = [cx + control2[0] * unit, cy + control2[1] * unit];
                                *end = [cx + end[0] * unit, cy + end[1] * unit];
                            }
                            Curve2::Arc { .. } => {}
                        }
                    }
                }
                out.extend(strokes);
                cx += (end_pos[0] * unit).max(height_mm * 0.25) + letter_spacing_mm;
            } else {
                cx += height_mm * 0.5 + letter_spacing_mm;
            }
        }
        Ok(out)
    }
}

fn octant_vector(dir: u8, len: f64) -> [f64; 2] {
    let (dx, dy) = match dir & 0x0F {
        0 => (1.0, 0.0),
        1 => (1.0, 0.5),
        2 => (1.0, 1.0),
        3 => (0.5, 1.0),
        4 => (0.0, 1.0),
        5 => (-0.5, 1.0),
        6 => (-1.0, 1.0),
        7 => (-1.0, 0.5),
        8 => (-1.0, 0.0),
        9 => (-1.0, -0.5),
        10 => (-1.0, -1.0),
        11 => (-0.5, -1.0),
        12 => (0.0, -1.0),
        13 => (0.5, -1.0),
        14 => (1.0, -1.0),
        _ => (1.0, -0.5),
    };
    [dx * len, dy * len]
}

fn decode_shx_bytecode(
    bytes: &[u8],
    glyphs: &HashMap<u32, Vec<u8>>,
    depth: usize,
) -> (Vec<Path2>, Point2) {
    if depth >= 6 {
        return (Vec::new(), [0.0, 0.0]);
    }
    let mut paths: Vec<Path2> = Vec::new();
    let mut active_pts: Vec<Point2> = Vec::new();
    let mut pos: Point2 = [0.0, 0.0];
    let mut pen_down = true;
    let mut scale = 1.0f64;
    let mut stack: Vec<Point2> = Vec::new();
    let mut i = 0usize;

    let flush = |pts: &mut Vec<Point2>, out: &mut Vec<Path2>| {
        if pts.len() >= 2 {
            if let Ok(path) = Path2::polyline(pts.clone(), false) {
                out.push(path);
            }
        }
        pts.clear();
    };

    while i < bytes.len() {
        let op = bytes[i];
        i += 1;
        match op {
            0x00 => break,
            0x01 => {
                if !pen_down {
                    pen_down = true;
                    active_pts.clear();
                    active_pts.push(pos);
                }
            }
            0x02 => {
                if pen_down {
                    flush(&mut active_pts, &mut paths);
                    pen_down = false;
                }
            }
            0x03 => {
                if i < bytes.len() && bytes[i] > 0 {
                    scale /= f64::from(bytes[i]);
                }
                i += 1;
            }
            0x04 => {
                if i < bytes.len() {
                    scale *= f64::from(bytes[i]);
                }
                i += 1;
            }
            0x05 => stack.push(pos),
            0x06 => {
                if let Some(p) = stack.pop() {
                    flush(&mut active_pts, &mut paths);
                    pos = p;
                    if pen_down {
                        active_pts.push(pos);
                    }
                }
            }
            0x07 => {
                if i < bytes.len() {
                    let sub = u32::from(bytes[i]);
                    i += 1;
                    if let Some(sub_bytes) = glyphs.get(&sub) {
                        let (sub_paths, _) = decode_shx_bytecode(sub_bytes, glyphs, depth + 1);
                        paths.extend(sub_paths);
                    }
                }
            }
            0x08 => {
                if i + 1 < bytes.len() {
                    let dx = f64::from(bytes[i] as i8) * scale;
                    let dy = f64::from(bytes[i + 1] as i8) * scale;
                    i += 2;
                    if pen_down && active_pts.is_empty() {
                        active_pts.push(pos);
                    }
                    pos = [pos[0] + dx, pos[1] + dy];
                    if pen_down {
                        active_pts.push(pos);
                    }
                } else {
                    break;
                }
            }
            0x09 => {
                while i + 1 < bytes.len() {
                    let rx = bytes[i] as i8;
                    let ry = bytes[i + 1] as i8;
                    i += 2;
                    if rx == 0 && ry == 0 {
                        break;
                    }
                    if pen_down && active_pts.is_empty() {
                        active_pts.push(pos);
                    }
                    pos = [pos[0] + f64::from(rx) * scale, pos[1] + f64::from(ry) * scale];
                    if pen_down {
                        active_pts.push(pos);
                    }
                }
            }
            0x0A | 0x0B | 0x0C | 0x0D => {
                // Skip arc payload safely if encountered while keeping parser non-panicking.
                let skip = match op {
                    0x0A => 2,
                    0x0B => 5,
                    0x0C => 3,
                    _ => 0,
                };
                if op == 0x0D {
                    while i + 2 < bytes.len() {
                        let rx = bytes[i];
                        let ry = bytes[i + 1];
                        if rx == 0 && ry == 0 {
                            i += 2;
                            break;
                        }
                        i += 3;
                    }
                } else {
                    i = (i + skip).min(bytes.len());
                }
            }
            0x0E => {
                // Conditional vertical-text opcode modifier; no-op in horizontal layout.
            }
            0x0F => {}
            byte => {
                let len = f64::from(byte >> 4) * scale;
                let dir = byte & 0x0F;
                let [dx, dy] = octant_vector(dir, len);
                if pen_down && active_pts.is_empty() {
                    active_pts.push(pos);
                }
                pos = [pos[0] + dx, pos[1] + dy];
                if pen_down {
                    active_pts.push(pos);
                }
            }
        }
    }
    flush(&mut active_pts, &mut paths);
    (paths, pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u16_be(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn write_u32_be(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    /// Build a minimal syntactically valid SFNT TrueType font containing glyph 0 (empty)
    /// and glyph 1 ('A') with a quadratic bezier curve.
    fn build_minimal_ttf() -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm = 1000
        head[50..52].copy_from_slice(&0i16.to_be_bytes()); // short loca

        let mut maxp = vec![0u8; 6];
        maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&2u16.to_be_bytes()); // numGlyphs = 2

        let mut hhea = vec![0u8; 36];
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes()); // numHMetrics = 2

        let mut hmtx = Vec::new();
        write_u16_be(&mut hmtx, 500);
        write_u16_be(&mut hmtx, 0);
        write_u16_be(&mut hmtx, 700);
        write_u16_be(&mut hmtx, 0);

        // cmap format 4 mapping 'A' (65) -> gid 1
        let mut cmap = Vec::new();
        write_u16_be(&mut cmap, 0);
        write_u16_be(&mut cmap, 1); // 1 encoding record
        write_u16_be(&mut cmap, 3);
        write_u16_be(&mut cmap, 1);
        write_u32_be(&mut cmap, 12); // subtable offset
        // format 4: 2 segments ('A'..'A' and 0xFFFF)
        write_u16_be(&mut cmap, 4);
        write_u16_be(&mut cmap, 32); // length
        write_u16_be(&mut cmap, 0);
        write_u16_be(&mut cmap, 4); // segCountX2 = 4 (2 segments)
        write_u16_be(&mut cmap, 4);
        write_u16_be(&mut cmap, 1);
        write_u16_be(&mut cmap, 0);
        write_u16_be(&mut cmap, 65);
        write_u16_be(&mut cmap, 0xFFFF);
        write_u16_be(&mut cmap, 0); // reservedPad
        write_u16_be(&mut cmap, 65);
        write_u16_be(&mut cmap, 0xFFFF);
        let delta: i16 = 1 - 65;
        cmap.extend_from_slice(&delta.to_be_bytes());
        cmap.extend_from_slice(&1i16.to_be_bytes());
        write_u16_be(&mut cmap, 0);
        write_u16_be(&mut cmap, 0);

        // glyf: glyph 0 empty, glyph 1 = 1 contour, 3 points: (0,0) on, (350, 900) off, (700, 0) on
        let mut g1 = Vec::new();
        g1.extend_from_slice(&1i16.to_be_bytes()); // numContours = 1
        g1.extend_from_slice(&[0u8; 8]); // bbox
        write_u16_be(&mut g1, 2); // endPts[0] = 2
        write_u16_be(&mut g1, 0); // instrLen = 0
        // flags: pt0 on-curve (0x01), pt1 off-curve (0x00), pt2 on-curve (0x01)
        g1.extend_from_slice(&[0x01, 0x00, 0x01]);
        // x deltas: 0, +350, +350 (i16 BE)
        g1.extend_from_slice(&0i16.to_be_bytes());
        g1.extend_from_slice(&350i16.to_be_bytes());
        g1.extend_from_slice(&350i16.to_be_bytes());
        // y deltas: 0, +900, -900 (i16 BE)
        g1.extend_from_slice(&0i16.to_be_bytes());
        g1.extend_from_slice(&900i16.to_be_bytes());
        g1.extend_from_slice(&(-900i16).to_be_bytes());
        if g1.len() % 2 == 1 {
            g1.push(0);
        }

        let mut loca = Vec::new();
        write_u16_be(&mut loca, 0);
        write_u16_be(&mut loca, 0);
        write_u16_be(&mut loca, (g1.len() / 2) as u16);

        let raw_tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
            (b"cmap", cmap),
            (b"glyf", g1),
            (b"head", head),
            (b"hhea", hhea),
            (b"hmtx", hmtx),
            (b"loca", loca),
            (b"maxp", maxp),
        ];
        let mut out = Vec::new();
        write_u32_be(&mut out, 0x0001_0000);
        write_u16_be(&mut out, raw_tables.len() as u16);
        write_u16_be(&mut out, 64);
        write_u16_be(&mut out, 2);
        write_u16_be(&mut out, 48);

        let dir_end = 12 + raw_tables.len() * 16;
        let mut cur_off = dir_end;
        let mut dir_bytes = Vec::new();
        let mut body_bytes = Vec::new();
        for (tag, mut data) in raw_tables {
            while data.len() % 4 != 0 {
                data.push(0);
            }
            dir_bytes.extend_from_slice(tag);
            write_u32_be(&mut dir_bytes, 0);
            write_u32_be(&mut dir_bytes, cur_off as u32);
            write_u32_be(&mut dir_bytes, data.len() as u32);
            cur_off += data.len();
            body_bytes.extend_from_slice(&data);
        }
        out.extend_from_slice(&dir_bytes);
        out.extend_from_slice(&body_bytes);
        out
    }

    #[test]
    fn repeated_font_labels_have_independent_identities() {
        let font = load_font_bytes(&build_minimal_ttf(), "TestTTF").unwrap();
        let mut doc = crate::geometry2d::VectorDocument::default();
        for x in [0., 20.] {
            doc.entities.push(layout_font_text_entity(&font, "A", 10., [x,0.], 0., "default").unwrap());
        }
        doc.validate().unwrap();
        assert_ne!(doc.entities[0].id, doc.entities[1].id);
    }

    #[test]
    fn ttf_parser_extracts_quadratic_bezier_contours_from_valid_ttf_binary() {
        let bytes = build_minimal_ttf();
        let LoadedFont::Ttf(ttf) = load_font_bytes(&bytes, "TestTTF").expect("valid minimal TTF")
        else {
            panic!("expected TTF");
        };
        assert_eq!(ttf.units_per_em, 1000);
        assert_eq!(ttf.glyph_count(), 2);

        let paths = ttf
            .layout_text("AA", 10.0, [5.0, 2.0], 1.0)
            .expect("layout TTF text");
        assert_eq!(paths.len(), 2);
        assert!(paths[0].closed);
        assert!(paths[0]
            .segments
            .iter()
            .any(|s| matches!(s, Curve2::Quadratic { .. })));
        // Second glyph should be shifted right by 7.0 + 1.0 = 8.0 mm
        assert!((paths[1].start[0] - paths[0].start[0] - 8.0).abs() < 1e-6);
    }

    #[test]
    fn shx_parser_decodes_single_line_strokes_and_pen_moves() {
        let mut shx = Vec::new();
        shx.extend_from_slice(b"AutoCAD-86 shapes 1.0\r\n\x1a");
        // first=0, last=65, count=2
        shx.extend_from_slice(&0u16.to_le_bytes());
        shx.extend_from_slice(&65u16.to_le_bytes());
        shx.extend_from_slice(&2u16.to_le_bytes());

        // shape 0: above=6, below=2
        let rec0 = b"font0\0\x06\x02\x00".to_vec();
        // shape 65 ('A'): stroke up-right (dx=3, dy=6), down-right (dx=3, dy=-6), pen up, move, pen down crossbar
        let rec_a = vec![
            b'A', 0, // name + nul
            0x08, 3, 6, // line to (3, 6)
            0x08, 3, (-6i8) as u8, // line to (6, 0)
            0x02, // pen up
            0x08, (-5i8) as u8, 2, // move to (1, 2)
            0x01, // pen down
            0x08, 4, 0, // crossbar to (5, 2)
            0x00, // end
        ];

        shx.extend_from_slice(&0u16.to_le_bytes());
        shx.extend_from_slice(&(rec0.len() as u16).to_le_bytes());
        shx.extend_from_slice(&65u16.to_le_bytes());
        shx.extend_from_slice(&(rec_a.len() as u16).to_le_bytes());
        shx.extend_from_slice(&rec0);
        shx.extend_from_slice(&rec_a);

        let LoadedFont::Shx(font) = load_font_bytes(&shx, "SimplexTest").expect("valid SHX")
        else {
            panic!("expected SHX");
        };
        assert_eq!(font.above, 6.0);
        let paths = font.layout_text("A", 12.0, [0.0, 0.0], 0.5).expect("layout SHX");
        // Expect 2 open polylines: outer caret + crossbar
        assert_eq!(paths.len(), 2);
        assert!(!paths[0].closed);
        assert!((paths[1].start[0] - 2.0).abs() < 1e-6); // 1 * (12/6) = 2.0
        let mut source=crate::geometry2d::typeset::TextSource::default();
        source.options.text="A".into();
        source.font=Some(DrawingFont::Stroke(font).subset("A").unwrap());
        let restored:crate::geometry2d::typeset::TextSource =
            serde_json::from_slice(&serde_json::to_vec(&source).unwrap()).unwrap();
        assert_eq!(restored.layout(0.01).unwrap(),paths);
    }

    #[test]
    fn font_parsers_reject_corrupt_or_truncated_headers_cleanly() {
        assert!(load_font_bytes(b"NOTAFONT1234", "bad").is_err());
        assert!(load_font_bytes(&[0x00, 0x01, 0x00, 0x00, 0x00], "short_ttf").is_err());
        assert!(load_font_bytes(b"AutoCAD-86 shapes 1.0\r\n", "no_eof_shx").is_err());
    }
}
