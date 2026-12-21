//! ASCII/UTF-8 DXF model-space lines, circular/elliptical arcs and 2D
//! polylines, including bulges. Units come from INSUNITS or explicit input.
use super::{ImportedLayer, ImportedVector, VectorImport, VectorImportOptions};
use crate::geometry2d::{Affine2, Curve2, Path2, Point2, VectorFillRule};
use anyhow::{ensure, Context, Result};

#[derive(Debug)]
struct Record {
    kind: String,
    data: Vec<(i16, String)>,
}
impl Record {
    fn text(&self, code: i16) -> Option<&str> {
        self.data.iter().find(|v| v.0 == code).map(|v| v.1.as_str())
    }
    fn number(&self, code: i16, default: f64) -> Result<f64> {
        self.text(code)
            .map(parse_number)
            .transpose()
            .map(|v| v.unwrap_or(default))
    }
    fn integer(&self, code: i16, default: i32) -> Result<i32> {
        self.text(code)
            .map(|v| {
                v.parse::<i32>()
                    .with_context(|| format!("Invalid DXF integer {code}"))
            })
            .transpose()
            .map(|v| v.unwrap_or(default))
    }
}
pub fn import_dxf(text: &str, options: &VectorImportOptions) -> Result<VectorImport> {
    ensure!(
        text.len() <= 32 * 1024 * 1024 && !text.starts_with("AutoCAD Binary DXF"),
        "Only ASCII/UTF-8 DXF up to 32 MiB is supported"
    );
    let lines: Vec<_> = text.trim_start_matches('\u{feff}').lines().collect();
    ensure!(lines.len() % 2 == 0, "DXF has an unmatched group-code line");
    let mut pairs = Vec::new();
    for pair in lines.chunks_exact(2) {
        pairs.push((
            pair[0]
                .trim()
                .parse::<i16>()
                .context("Invalid DXF group code")?,
            pair[1].trim().to_owned(),
        ));
    }
    let mut records: Vec<Record> = Vec::new();
    for (code, value) in pairs {
        if code == 0 {
            records.push(Record {
                kind: value.to_ascii_uppercase(),
                data: vec![],
            });
        } else if let Some(record) = records.last_mut() {
            record.data.push((code, value));
        } else {
            anyhow::bail!("DXF must begin with a record");
        }
    }
    let mut units = None;
    for header in records
        .iter()
        .filter(|r| r.kind == "SECTION" && r.text(2) == Some("HEADER"))
    {
        for pair in header.data.windows(2) {
            if pair[0].0 == 9 && pair[0].1 == "$INSUNITS" {
                ensure!(pair[1].0 == 70, "Invalid INSUNITS group code");
                let value = pair[1].1.parse::<i32>()?;
                ensure!(
                    units.is_none_or(|old| old == value),
                    "Conflicting DXF unit declarations"
                );
                units = Some(value);
            }
        }
    }
    let scale = unit_scale(units.unwrap_or(0), options)?;
    ensure!(
        records.last().is_some_and(|r| r.kind == "EOF"),
        "DXF is truncated: EOF record is missing"
    );
    let mut output = VectorImport::default();
    output
        .notes
        .push(format!("DXF source scale: {scale} mm per unit"));
    let mut section = String::new();
    let mut entities_section = false;
    let mut index = 0;
    while index < records.len() {
        let record = &records[index];
        index += 1;
        match record.kind.as_str() {
            "SECTION" => {
                ensure!(section.is_empty(), "Nested DXF SECTION");
                section = record
                    .text(2)
                    .context("DXF section name is missing")?
                    .to_ascii_uppercase();
                entities_section |= section == "ENTITIES";
                continue;
            }
            "ENDSEC" => {
                ensure!(!section.is_empty(), "Unexpected DXF ENDSEC");
                section.clear();
                continue;
            }
            "EOF" => {
                ensure!(section.is_empty(), "DXF EOF before ENDSEC");
                break;
            }
            _ => {}
        }
        if section == "TABLES" && record.kind == "LAYER" {
            let name = decode_name(record.text(2).unwrap_or("0"))?;
            let flags = record.integer(70, 0)?;
            output.layers.push(ImportedLayer {
                name,
                visible: flags & 1 == 0 && record.integer(62, 7)? >= 0,
                locked: flags & 4 != 0,
            });
            continue;
        }
        if section != "ENTITIES" || record.integer(67, 0)? == 1 {
            continue;
        }
        let layer = decode_name(record.text(8).unwrap_or("0"))?;
        let mut transform = Affine2::scale(scale, scale);
        let paths = match record.kind.as_str() {
            "LINE" => {
                let z0 = record.number(30, 0.)?;
                let z1 = record.number(31, 0.)?;
                ensure!(
                    (z0 - z1).abs() < 1e-9,
                    "Non-planar DXF LINE cannot define a 2D outline"
                );
                check_elevation(z0, options)?;
                let a = [record.number(10, 0.)?, record.number(20, 0.)?];
                let b = [record.number(11, 0.)?, record.number(21, 0.)?];
                if a == b {
                    continue;
                }
                vec![Path2::polyline(vec![a, b], false)?]
            }
            "CIRCLE" | "ARC" => {
                let sign = ocs(record)?;
                transform = Affine2::scale(scale * sign, scale);
                check_elevation(record.number(30, 0.)?, options)?;
                let center = [record.number(10, 0.)?, record.number(20, 0.)?];
                let r = record.number(40, 0.)?;
                ensure!(r > 0., "DXF circle/arc radius must be positive");
                if record.kind == "CIRCLE" {
                    vec![Path2::ellipse(center, [r, r])]
                } else {
                    let start = record.number(50, 0.)?.to_radians();
                    let end = record.number(51, 0.)?.to_radians();
                    let raw = end - start;
                    ensure!(raw.abs() > 1e-14, "Zero-sweep DXF ARC");
                    let sweep = if raw.rem_euclid(std::f64::consts::TAU).abs() < 1e-12 {
                        std::f64::consts::TAU
                    } else {
                        raw.rem_euclid(std::f64::consts::TAU)
                    };
                    let arc = Curve2::Arc {
                        center,
                        radii: [r, r],
                        rotation: 0.,
                        start,
                        sweep,
                    };
                    vec![Path2 {
                        start: [center[0] + r * start.cos(), center[1] + r * start.sin()],
                        segments: vec![arc],
                        closed: (sweep - std::f64::consts::TAU).abs() < 1e-12,
                    }]
                }
            }
            "ELLIPSE" => {
                let sign = ocs(record)?;
                check_elevation(record.number(30, 0.)?, options)?;
                ensure!(
                    record.number(31, 0.)?.abs() < 1e-9,
                    "DXF ellipse major axis is not in XY"
                );
                let center = [record.number(10, 0.)?, record.number(20, 0.)?];
                let axis = [record.number(11, 0.)?, record.number(21, 0.)?];
                let major = axis[0].hypot(axis[1]);
                let ratio = record.number(40, 1.)?;
                ensure!(
                    major > 0. && ratio > 0. && ratio <= 1.,
                    "Invalid DXF ellipse axes"
                );
                let start = record.number(41, 0.)?;
                let end = record.number(42, std::f64::consts::TAU)?;
                let raw = end - start;
                ensure!(raw.abs() > 1e-14, "Zero-sweep DXF ellipse");
                let sweep = if raw.rem_euclid(std::f64::consts::TAU).abs() < 1e-12 {
                    std::f64::consts::TAU
                } else {
                    raw.rem_euclid(std::f64::consts::TAU)
                };
                let rotation = axis[1].atan2(axis[0]);
                let arc = Curve2::Arc {
                    center,
                    radii: [major, major * ratio],
                    rotation,
                    start: sign * start,
                    sweep: sign * sweep,
                };
                let c = rotation.cos();
                let s = rotation.sin();
                let x = major * (sign * start).cos();
                let y = major * ratio * (sign * start).sin();
                vec![Path2 {
                    start: [center[0] + c * x - s * y, center[1] + s * x + c * y],
                    segments: vec![arc],
                    closed: (sweep - std::f64::consts::TAU).abs() < 1e-12,
                }]
            }
            "LWPOLYLINE" => {
                transform = Affine2::scale(scale * ocs(record)?, scale);
                check_elevation(record.number(38, 0.)?, options)?;
                let mut vertices: Vec<(Point2, f64)> = Vec::new();
                let mut has_y = Vec::new();
                for (code, value) in &record.data {
                    match *code {
                        10 => {
                            vertices.push(([parse_number(value)?, 0.], 0.));
                            has_y.push(false);
                        }
                        20 => {
                            let vertex = vertices.last_mut().context("DXF polyline Y without X")?;
                            vertex.0[1] = parse_number(value)?;
                            *has_y.last_mut().unwrap() = true;
                        }
                        42 => {
                            vertices.last_mut().context("DXF bulge without vertex")?.1 =
                                parse_number(value)?;
                        }
                        _ => {}
                    }
                }
                ensure!(
                    has_y.iter().all(|v| *v),
                    "DXF polyline vertex is missing its Y coordinate"
                );
                if let Some(count) = record.text(90) {
                    ensure!(
                        count.parse::<usize>()? == vertices.len(),
                        "DXF polyline vertex count mismatch"
                    );
                }
                vec![polyline(&vertices, record.integer(70, 0)? & 1 != 0)?]
            }
            "POLYLINE" => {
                let flags = record.integer(70, 0)?;
                ensure!(
                    flags & (8 | 16 | 64) == 0,
                    "3D/mesh DXF POLYLINE is unsupported"
                );
                transform = Affine2::scale(scale * ocs(record)?, scale);
                let elevation = record.number(30, 0.)?;
                check_elevation(elevation, options)?;
                let mut vertices = Vec::new();
                while index < records.len() && records[index].kind == "VERTEX" {
                    let vertex = &records[index];
                    index += 1;
                    check_elevation(vertex.number(30, elevation)?, options)?;
                    vertices.push((
                        [vertex.number(10, 0.)?, vertex.number(20, 0.)?],
                        vertex.number(42, 0.)?,
                    ));
                }
                ensure!(
                    records.get(index).is_some_and(|r| r.kind == "SEQEND"),
                    "DXF POLYLINE is missing SEQEND"
                );
                index += 1;
                vec![polyline(&vertices, flags & 1 != 0)?]
            }
            "SEQEND" | "VERTEX" => anyhow::bail!("Unattached DXF polyline record"),
            other => {
                output
                    .warnings
                    .push(format!("Unsupported DXF entity {other} omitted"));
                continue;
            }
        };
        output.push(ImportedVector {
            name: format!("DXF {} {}", record.kind, record.text(5).unwrap_or("object")),
            layer,
            paths,
            transform,
            fill_rule: VectorFillRule::EvenOdd,
        })?;
    }
    ensure!(entities_section, "DXF has no ENTITIES section");
    output.finish(options)
}
fn parse_number(value: &str) -> Result<f64> {
    let v = value
        .replace(['D', 'd'], "E")
        .parse::<f64>()
        .context("Invalid DXF number")?;
    ensure!(
        v.is_finite() && v.abs() <= 1e12,
        "DXF number exceeds finite coordinate budget"
    );
    Ok(v)
}
fn unit_scale(units: i32, options: &VectorImportOptions) -> Result<f64> {
    let value = match units {
        0 => options
            .unitless_dxf_mm_per_unit
            .context("DXF has no INSUNITS; choose the source unit for this unitless file")?,
        1 => 25.4,
        2 => 304.8,
        4 => 1.,
        5 => 10.,
        6 => 1000.,
        7 => 1e6,
        8 => 0.0000254,
        9 => 0.0254,
        10 => 914.4,
        11 => 1e-7,
        12 => 1e-6,
        13 => 0.001,
        14 => 100.,
        other => anyhow::bail!("Unsupported DXF INSUNITS value {other}"),
    };
    ensure!(
        value.is_finite() && value > 0. && value <= 1e8,
        "Invalid DXF source scale"
    );
    Ok(value)
}
fn ocs(record: &Record) -> Result<f64> {
    let x = record.number(210, 0.)?;
    let y = record.number(220, 0.)?;
    let z = record.number(230, 1.)?;
    ensure!(
        x.abs() < 1e-10 && y.abs() < 1e-10 && z.abs() > 1e-10,
        "DXF object plane is not parallel to XY"
    );
    Ok(z.signum())
}
fn check_elevation(z: f64, options: &VectorImportOptions) -> Result<()> {
    ensure!(
        z.abs() < 1e-9 || options.allow_flatten_elevation,
        "DXF elevation is nonzero; enable explicit XY flattening to import it"
    );
    Ok(())
}
fn polyline(vertices: &[(Point2, f64)], closed: bool) -> Result<Path2> {
    ensure!(
        vertices.len() >= if closed { 3 } else { 2 },
        "DXF polyline has too few vertices"
    );
    let mut segments = Vec::new();
    let edges = vertices.len() - usize::from(!closed);
    for i in 0..edges {
        let (a, bulge) = vertices[i];
        let b = vertices[(i + 1) % vertices.len()].0;
        if bulge.abs() < 1e-14 {
            if !closed || i + 1 < vertices.len() {
                segments.push(Curve2::Line { end: b });
            }
            continue;
        }
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let chord = dx.hypot(dy);
        ensure!(chord > 1e-12, "Curved DXF edge has coincident endpoints");
        let offset = (1. - bulge * bulge) / (4. * bulge);
        let center = [
            (a[0] + b[0]) * 0.5 - dy * offset,
            (a[1] + b[1]) * 0.5 + dx * offset,
        ];
        let radius = chord * (1. + bulge * bulge) / (4. * bulge.abs());
        segments.push(Curve2::Arc {
            center,
            radii: [radius, radius],
            rotation: 0.,
            start: (a[1] - center[1]).atan2(a[0] - center[0]),
            sweep: 4. * bulge.atan(),
        });
    }
    Ok(Path2 {
        start: vertices[0].0,
        segments,
        closed,
    })
}
fn decode_name(value: &str) -> Result<String> {
    let mut result = String::new();
    let mut rest = value;
    while let Some(index) = rest.find("\\U+") {
        result.push_str(&rest[..index]);
        let code = rest
            .get(index + 3..index + 7)
            .context("Invalid DXF Unicode escape")?;
        let ch = char::from_u32(u32::from_str_radix(code, 16)?)
            .context("Invalid DXF Unicode code point")?;
        result.push(ch);
        rest = &rest[index + 7..];
    }
    result.push_str(rest);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(units: i32, entities: &str) -> String {
        format!("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n{units}\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n")
    }
    #[test]
    fn inch_polyline_and_bulge_keep_physical_scale_and_source_arc() {
        let text = file(
            1,
            "0\nLWPOLYLINE\n90\n3\n70\n1\n10\n0\n20\n0\n42\n1\n10\n2\n20\n0\n10\n2\n20\n2\n",
        );
        let result = import_dxf(&text, &Default::default()).unwrap();
        let e = &result.entities[0];
        assert!(matches!(e.paths[0].segments[0], Curve2::Arc { .. }));
        let points = e.paths[0].flatten(0.001, e.transform).unwrap();
        let low_y = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        assert!((low_y + 25.4).abs() < 0.002);
        assert!(points.iter().any(|p| (p[0] - 50.8).abs() < 1e-9));
    }
    #[test]
    fn circle_ellipse_line_and_classic_polyline_are_distinct() {
        let text=file(4,"0\nCIRCLE\n10\n5\n20\n6\n40\n2\n0\nELLIPSE\n10\n0\n20\n0\n11\n4\n21\n0\n40\n0.5\n0\nLINE\n10\n0\n20\n0\n11\n2\n21\n0\n0\nPOLYLINE\n70\n1\n0\nVERTEX\n10\n0\n20\n0\n0\nVERTEX\n10\n2\n20\n0\n0\nVERTEX\n10\n0\n20\n2\n0\nSEQEND\n");
        let result = import_dxf(&text, &Default::default()).unwrap();
        assert_eq!(result.entities.len(), 4);
        assert!(result.entities[0].paths[0].closed);
        assert!(!result.entities[2].paths[0].closed);
        assert!(result.entities[3].paths[0].closed);
    }
    #[test]
    fn absent_units_nonplanar_data_and_unknown_entities_are_explicit() {
        let line = "0\nLINE\n10\n0\n20\n0\n11\n2\n21\n0\n";
        assert!(import_dxf(&file(0, line), &Default::default())
            .unwrap_err()
            .to_string()
            .contains("INSUNITS"));
        assert!(import_dxf(
            &file(0, line),
            &VectorImportOptions {
                unitless_dxf_mm_per_unit: Some(25.4),
                ..Default::default()
            }
        )
        .is_ok());
        assert!(import_dxf(
            &file(4, &format!("{line}0\nTEXT\n1\nhello\n")),
            &Default::default()
        )
        .unwrap_err()
        .to_string()
        .contains("TEXT"));
        assert!(import_dxf(
            &file(4, &format!("{line}30\n0\n31\n1\n")),
            &Default::default()
        )
        .is_err());
    }
    #[test]
    fn negative_ocs_normal_reflects_ocs_x_without_mirroring_wcs_line() {
        let text=file(4,"0\nCIRCLE\n10\n3\n20\n4\n40\n1\n230\n-1\n0\nLINE\n10\n3\n20\n4\n11\n5\n21\n4\n230\n-1\n");
        let result = import_dxf(&text, &Default::default()).unwrap();
        assert_eq!(result.entities[0].transform.apply([3., 4.]), [-3., 4.]);
        assert_eq!(result.entities[1].transform.apply([3., 4.]), [3., 4.]);
    }
}
