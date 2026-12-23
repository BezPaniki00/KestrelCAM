//! Export drawing geometry only. Dimensions, guides and hidden layers never
//! become strokes. The DXF preserves world coordinates, SVG has a page frame.
use super::{Curve2, Path2, Point2, VectorDocument, VectorEntity, VectorFillRule};
use anyhow::{ensure, Context, Result};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawingFormat {
    Svg,
    Dxf,
    PrintHtml,
    Png,
}

const MAX_VERTICES: usize = 100_000;

struct Item<'a> {
    entity: &'a VectorEntity,
    layer: usize,
    flat: Vec<Vec<Point2>>,
}
impl VectorDocument {
    pub fn export_drawing(
        &self,
        format: DrawingFormat,
        selection: Option<&[String]>,
    ) -> Result<Vec<u8>> {
        self.validate()?;
        let mut items = Vec::new();
        let mut budget = MAX_VERTICES;
        for entity in &self.entities {
            if selection.is_some_and(|ids| !ids.contains(&entity.id)) {
                continue;
            }
            let layer = self
                .layers
                .iter()
                .position(|l| l.id == entity.layer_id)
                .context("Missing layer")?;
            if !self.layers[layer].visible {
                continue;
            }
            let mut flat = Vec::new();
            for path in &entity.paths {
                let pts = path.flatten(self.tolerance_mm, entity.transform)?;
                budget = budget
                    .checked_sub(pts.len())
                    .context("Export exceeds 100000 vertices")?;
                ensure!(
                    pts.iter().flatten().all(|v| v.abs() <= 1e8),
                    "Drawing exceeds coordinate limits"
                );
                flat.push(pts);
            }
            items.push(Item {
                entity,
                layer,
                flat,
            });
        }
        ensure!(!items.is_empty(), "Choose visible drawing objects");
        if let Some(ids) = selection {
            ensure!(
                ids.len() == items.len(),
                "The selection contains a hidden or missing object"
            );
        }
        match format {
            DrawingFormat::Svg => Ok(svg(self, &items)?.into_bytes()),
            DrawingFormat::Dxf => Ok(dxf(self, &items)?.into_bytes()),
            DrawingFormat::PrintHtml => {
                let [_, _, w, h] = page(self, &items);
                let drawing = svg(self, &items)?;
                Ok(format!("<!doctype html><meta charset=\"utf-8\"><title>OpenMill · {w:.3} × {h:.3} mm</title><style>@page{{size:{w}mm {h}mm;margin:0}}body{{margin:0}}svg{{display:block}}</style>{drawing}").into_bytes())
            }
            DrawingFormat::Png => raster(self, &items),
        }
    }
}

fn page(doc: &VectorDocument, items: &[Item<'_>]) -> [f64; 4] {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in items.iter().flat_map(|i| i.flat.iter().flatten()) {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let margin = doc.tolerance_mm + 0.5;
    let (w, h) = (hi[0] - lo[0] + 2. * margin, hi[1] - lo[1] + 2. * margin);
    [lo[0] - margin, hi[1] + margin, w, h]
}

fn raster(doc: &VectorDocument, items: &[Item<'_>]) -> Result<Vec<u8>> {
    const PX: f64 = 300. / 25.4;
    let [left, top, w, h] = page(doc, items);
    let width = (w * PX).ceil() as usize;
    let height = (h * PX).ceil() as usize;
    ensure!(
        width <= 16384 && height <= 16384 && width * height <= 16_000_000,
        "PNG exceeds 16 megapixels or 16384 pixels per side. Export SVG instead."
    );
    let mut gray = vec![255u8; width * height];
    let pixel = |p: Point2| [(p[0] - left) * PX, (top - p[1]) * PX];
    let mut remaining = 5_000_000usize;
    for item in items {
        for (points, path) in item.flat.iter().zip(&item.entity.paths) {
            for i in 0..points.len() - usize::from(!path.closed) {
                let a = pixel(points[i]);
                let b = pixel(points[(i + 1) % points.len()]);
                let steps = super::distance(a, b).ceil().max(1.) as usize;
                remaining = remaining
                    .checked_sub(steps)
                    .context("PNG stroke budget exceeded")?;
                for j in 0..=steps {
                    let [x, y] =
                        super::lerp(a, b, j as f64 / steps as f64).map(|p| p.floor() as i32);
                    for row in (y - 2).max(0)..=(y + 2).min(height as i32 - 1) {
                        for col in (x - 2).max(0)..=(x + 2).min(width as i32 - 1) {
                            let d =
                                super::segment_distance([col as f64 + 0.5, row as f64 + 0.5], a, b);
                            let intensity =
                                ((d + 0.5 - 0.05 * PX).clamp(0., 1.) * 255.).round() as u8;
                            let p = &mut gray[row as usize * width + col as usize];
                            *p = (*p).min(intensity);
                        }
                    }
                }
            }
        }
    }
    let mut out = vec![];
    let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let ppu = (1000. * PX).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: ppu,
        yppu: ppu,
        unit: png::Unit::Meter,
    }));
    encoder.write_header()?.write_image_data(&gray)?;
    Ok(out)
}

fn svg(doc: &VectorDocument, items: &[Item<'_>]) -> Result<String> {
    // Flip Y at the group boundary. Leave the path data and arc directions
    // in the original right-handed coordinate system.
    let [left, top, w, h] = page(doc, items);
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" width="{w}mm" height="{h}mm" viewBox="{} {} {w} {h}" fill="none" stroke="black" stroke-width="0.1">
"#,
        left, -top
    );
    for (layer, l) in doc.layers.iter().enumerate() {
        if !items.iter().any(|e| e.layer == layer) {
            continue;
        }
        let name = xml(&l.name);
        let stroke_attr = l
            .color
            .map(|[r, g, b]| format!(r##" stroke="#{r:02x}{g:02x}{b:02x}""##))
            .unwrap_or_default();
        writeln!(
            out,
            r#"<g id="layer{}" inkscape:label="{name}"{stroke_attr} transform="scale(1 -1)"><title>{name}</title>"#,
            layer + 1
        )?;
        for (i, item) in items.iter().enumerate().filter(|(_, e)| e.layer == layer) {
            let e = item.entity;
            let rule = match e.fill_rule {
                VectorFillRule::EvenOdd => "evenodd",
                VectorFillRule::NonZero => "nonzero",
            };
            write!(out, r#"<path id="object{}" fill-rule="{rule}" d=""#, i + 1)?;
            for p in &e.paths {
                let path = p.transformed(e.transform)?;
                write_svg_path(&mut out, &path)?;
            }
            writeln!(out, r#""><title>{}</title></path>"#, xml(&e.name))?;
        }
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
    Ok(out)
}

fn xml(value: &str) -> String {
    quick_xml::escape::escape(
        &value
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect::<String>(),
    )
    .into_owned()
}

fn write_svg_path(out: &mut String, path: &Path2) -> Result<()> {
    write!(out, "M {} {} ", path.start[0], path.start[1])?;
    for curve in &path.segments {
        let [x, y] = curve.end();
        match *curve {
            Curve2::Line { .. } => write!(out, "L {x} {y} ")?,
            Curve2::Quadratic {
                control: [a, b], ..
            } => write!(out, "Q {a} {b} {x} {y} ")?,
            Curve2::Cubic {
                control1: [a, b],
                control2: [c, d],
                ..
            } => write!(out, "C {a} {b} {c} {d} {x} {y} ")?,
            Curve2::Arc {
                center,
                radii,
                rotation,
                start,
                sweep,
            } => {
                // An SVG arc with coincident endpoints is omitted. Quarter turns
                // also avoid loss of precision near a diametrical chord.
                let count = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.) as usize;
                for i in 1..=count {
                    let [u, v] = if i == count {
                        [x, y]
                    } else {
                        Curve2::Arc {
                            center,
                            radii,
                            rotation,
                            start,
                            sweep: sweep * i as f64 / count as f64,
                        }
                        .end()
                    };
                    write!(
                        out,
                        "A {} {} {} 0 {} {u} {v} ",
                        radii[0],
                        radii[1],
                        rotation.to_degrees(),
                        u8::from(sweep > 0.)
                    )?;
                }
            }
        }
    }
    if path.closed {
        out.push_str("Z ");
    }
    Ok(())
}

fn dxf(doc: &VectorDocument, items: &[Item<'_>]) -> Result<String> {
    // A conservative ASCII subset. Layer identifiers are unique even when
    // display names differ only by characters outside ASCII.
    let mut out=String::from("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    for item in items {
        let name = doc.layers[item.layer]
            .name
            .chars()
            .take(80)
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>();
        for (points, path) in item.flat.iter().zip(&item.entity.paths) {
            writeln!(
                out,
                "0\nLWPOLYLINE\n100\nAcDbEntity\n8\nL{}_{}\n100\nAcDbPolyline\n90\n{}\n70\n{}",
                item.layer + 1,
                name,
                points.len(),
                u8::from(path.closed)
            )?;
            for [x, y] in points {
                writeln!(out, "10\n{x}\n20\n{y}")?;
            }
        }
    }
    out.push_str("0\nENDSEC\n0\nEOF\n");
    Ok(out.replace('\n', "\r\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::{distance, Affine2, VectorLayer};
    use crate::import::vectors::{import_dxf, import_svg};
    fn drawing() -> VectorDocument {
        let mut d = VectorDocument::default();
        d.add(
            "Test < 1 & 2",
            vec![
                Path2::polyline(vec![[-12.7, -2.], [12.7, -2.]], false).unwrap(),
                Path2::ellipse([1., 0.], [3., 1.]),
                Path2 {
                    start: [0., 0.],
                    closed: false,
                    segments: vec![
                        Curve2::Quadratic {
                            control: [1., 1.],
                            end: [2., 0.],
                        },
                        Curve2::Cubic {
                            control1: [2., -1.],
                            control2: [4., 2.],
                            end: [4., 0.],
                        },
                    ],
                },
            ],
        );
        d.entities[0].transform = Affine2::rotate(90.).then(Affine2::translate(7., -4.));
        d.layers.push(VectorLayer {
            id: "hidden".into(),
            name: "hidden".into(),
            visible: false,
            locked: false,
            color: None,
        });
        d.add("omit", vec![Path2::rectangle(0., 0., 500., 500.).unwrap()]);
        d.entities[1].layer_id = "hidden".into();
        d
    }
    #[test]
    fn svg_export_emits_layer_stroke_color_and_roundtrips_json() {
        let mut d = VectorDocument::default();
        d.layers[0].color = Some([0xd9, 0x38, 0x1e]);
        d.add("Colored", vec![Path2::rectangle(0., 0., 10., 10.).unwrap()]);
        let json = serde_json::to_string(&d).unwrap();
        let back: VectorDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(back.layers[0].color, Some([0xd9, 0x38, 0x1e]));
        let svg = String::from_utf8(back.export_drawing(DrawingFormat::Svg, None).unwrap()).unwrap();
        assert!(svg.contains(r##"stroke="#d9381e""##), "{svg}");
    }

    #[test]
    fn dxf_round_trip_preserves_world_mm_open_paths_and_closed_loops() {
        let d = drawing();
        let data = String::from_utf8(d.export_drawing(DrawingFormat::Dxf, None).unwrap()).unwrap();
        assert!(data.contains("$INSUNITS\r\n70\r\n4\r\n"));
        let read = import_dxf(&data, &Default::default()).unwrap();
        assert_eq!(read.entities.len(), 3);
        for (src, e) in d.entities[0].paths.iter().zip(read.entities) {
            assert_eq!(src.closed, e.paths[0].closed);
            let before = src
                .flatten(d.tolerance_mm, d.entities[0].transform)
                .unwrap();
            let after = e.paths[0].flatten(d.tolerance_mm, e.transform).unwrap();
            assert_eq!(before, after);
        }
    }
    #[test]
    fn svg_round_trip_preserves_millimetres_and_native_segments() {
        let d = drawing();
        let data = String::from_utf8(d.export_drawing(DrawingFormat::Svg, None).unwrap()).unwrap();
        assert_eq!(data.matches("A ").count(), 4);
        assert!(data.contains("Test &lt; 1 &amp; 2"));
        let read = import_svg(&data, &Default::default()).unwrap();
        assert_eq!(read.entities.len(), 1);
        let e = &read.entities[0];
        assert_eq!(e.layer, d.layers[0].name);
        assert_eq!(e.paths.len(), 3);
        let a = e.transform.apply(e.paths[0].start);
        let b = e.transform.apply(e.paths[0].end());
        assert!((distance(a, b) - 25.4).abs() < 1e-10 && ((b[1] - a[1]) - 25.4).abs() < 1e-10);
        assert!(e.paths[1].closed);
        assert!(e.paths[1]
            .segments
            .iter()
            .all(|s| matches!(s, Curve2::Arc { .. })));
        assert!(matches!(e.paths[2].segments[0], Curve2::Quadratic { .. }));
        assert!(matches!(e.paths[2].segments[1], Curve2::Cubic { .. }));
        let centre = [a[0] - 2., a[1] + 13.7];
        for p in e.paths[1].flatten(0.001, e.transform).unwrap() {
            let r = (p[0] - centre[0]).powi(2) + ((p[1] - centre[1]) / 3.).powi(2);
            assert!((r - 1.).abs() < 1e-8, "{p:?} {r}");
        }
        let hidden = vec![d.entities[1].id.clone()];
        assert!(d.export_drawing(DrawingFormat::Svg, Some(&hidden)).is_err());
    }

    #[test]
    fn png_has_physical_density_and_print_page_uses_real_millimetres() {
        let mut d = VectorDocument::default();
        d.add(
            "one inch",
            vec![Path2::polyline(vec![[0., 0.], [25.4, 0.]], false).unwrap()],
        );
        let bytes = d.export_drawing(DrawingFormat::Png, None).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        let info = decoder.read_info().unwrap();
        let density = info.info().pixel_dims.unwrap();
        assert_eq!(
            (density.xppu, density.yppu, density.unit),
            (11811, 11811, png::Unit::Meter)
        );
        let pixels = image::load_from_memory(&bytes).unwrap().to_luma8();
        let xs = pixels
            .enumerate_pixels()
            .filter(|(_, _, p)| p[0] < 128)
            .map(|(x, _, _)| x)
            .collect::<Vec<_>>();
        // Inclusive span of the dark columns. Separately measure the ink
        // centroids of two vertical reference strokes exactly one inch apart.
        assert_eq!(xs.iter().max().unwrap() - xs.iter().min().unwrap() + 1, 300);
        d.entities[0].paths = vec![Path2::rectangle(0., 0., 25.4, 5.).unwrap()];
        let bmp = d.export_drawing(DrawingFormat::Png, None).unwrap();
        let marker = image::load_from_memory(&bmp).unwrap().to_luma8();
        let center = |range: std::ops::Range<u32>| {
            let (mut moment, mut mass) = (0., 0.);
            for x in range {
                let ink = f64::from(255 - marker.get_pixel(x, marker.height() / 2)[0]);
                mass += ink;
                moment += ink * f64::from(x);
            }
            moment / mass
        };
        let middle = marker.width() / 2;
        assert!((center(middle..marker.width()) - center(0..middle) - 300.).abs() < 1e-8);
        let html =
            String::from_utf8(d.export_drawing(DrawingFormat::PrintHtml, None).unwrap()).unwrap();
        assert!(html.contains("@page{size:") && html.contains("25.4") && html.contains("<svg"));
        d.entities[0].transform = Affine2::scale(10000., 1.);
        assert!(d.export_drawing(DrawingFormat::Png, None).is_err());
    }
}
