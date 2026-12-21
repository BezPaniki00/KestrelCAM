//! SVG path/shape geometry, preserving original Bezier and elliptical arcs.
//! Endpoint-arc conversion follows SVG 2 Appendix B. Script, CSS selectors,
//! external resources, masks and clipping are never executed or guessed.
use super::{ImportedVector, VectorImport, VectorImportOptions};
use crate::geometry2d::{Affine2, Curve2, Path2, Point2, VectorFillRule};
use anyhow::{ensure, Context, Result};
use quick_xml::{events::Event, Reader};
use std::{collections::BTreeMap, str::FromStr};
use svgtypes::{
    Length, LengthUnit, PathParser, PathSegment, TransformListParser, TransformListToken,
};
const PX: f64 = 25.4 / 96.;
type Attributes = BTreeMap<String, String>;
#[derive(Debug)]
struct Node {
    tag: String,
    attrs: Attributes,
    children: Vec<usize>,
}
#[derive(Clone)]
struct State {
    transform: Affine2,
    viewport: Point2,
    layer: String,
    fill_rule: VectorFillRule,
    visible: bool,
}

pub fn import_svg(text: &str, options: &VectorImportOptions) -> Result<VectorImport> {
    ensure!(text.len() <= 32 * 1024 * 1024, "SVG exceeds 32 MiB");
    let mut reader = Reader::from_str(text);
    let mut nodes: Vec<Node> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut root = None;
    reader.config_mut().expand_empty_elements = true;
    loop {
        match reader.read_event().context("Parse SVG XML")? {
            Event::Start(event) | Event::Empty(event) => {
                // Empty elements are expanded into Start/End by the reader.
                let tag = String::from_utf8_lossy(event.local_name().as_ref()).into_owned();
                let mut attrs = Attributes::new();
                for attribute in event.attributes() {
                    let attribute = attribute?;
                    attrs.insert(
                        String::from_utf8_lossy(attribute.key.as_ref()).into_owned(),
                        attribute
                            .decode_and_unescape_value(reader.decoder())?
                            .into_owned(),
                    );
                }
                let index = nodes.len();
                ensure!(
                    index < 100000 && stack.len() < 64,
                    "SVG structure exceeds import budget"
                );
                nodes.push(Node {
                    tag,
                    attrs,
                    children: vec![],
                });
                if let Some(parent) = stack.last() {
                    nodes[*parent].children.push(index);
                } else {
                    ensure!(root.is_none(), "Multiple SVG root elements");
                    root = Some(index);
                }
                // Reader is configured to expand self-closing elements, so only
                // Start is expected in this branch after initialization.
                stack.push(index);
            }
            Event::End(_) => {
                ensure!(stack.pop().is_some(), "Unbalanced SVG XML");
            }
            Event::DocType(_) => anyhow::bail!("SVG DTD/entity declarations are unsupported"),
            Event::PI(event) => ensure!(
                !event.as_ref().starts_with(b"xml-stylesheet"),
                "External SVG stylesheets are unsupported"
            ),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(stack.is_empty(), "Unclosed SVG element");
    let root = root.context("SVG is empty")?;
    ensure!(nodes[root].tag == "svg", "Root element must be svg");
    ensure!(
        !nodes.iter().any(|node| node.tag == "style"),
        "SVG CSS stylesheets must be converted to presentation attributes before import"
    );
    let mut report = VectorImport::default();
    let (transform, viewport) = root_viewport(&computed_attributes(&nodes[root])?)?;
    let state = State {
        transform,
        viewport,
        layer: "SVG".into(),
        fill_rule: VectorFillRule::NonZero,
        visible: true,
    };
    visit(root, &nodes, state, true, &mut report)?;
    report.finish(options)
}
fn computed_attributes(node: &Node) -> Result<Attributes> {
    let mut attrs = node.attrs.clone();
    if let Some(style) = node.attrs.get("style") {
        for declaration in style.split(';').filter(|s| !s.trim().is_empty()) {
            let (key, value) = declaration
                .split_once(':')
                .context("Invalid SVG style declaration")?;
            attrs.insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    Ok(attrs)
}
fn visit(
    index: usize,
    nodes: &[Node],
    mut state: State,
    root: bool,
    report: &mut VectorImport,
) -> Result<()> {
    let node = &nodes[index];
    let attrs = computed_attributes(node)?;
    if attrs.get("transform") != node.attrs.get("transform") {
        report
            .warnings
            .push("CSS transform omitted; use an SVG transform attribute".into());
        return Ok(());
    }
    if attrs.get("display").is_some_and(|v| v == "none") {
        return Ok(());
    }
    if let Some(value) = attrs.get("visibility") {
        state.visible = value != "hidden" && value != "collapse";
    }
    if attrs
        .get("opacity")
        .is_some_and(|v| v.parse::<f64>().ok() == Some(0.))
    {
        return Ok(());
    }
    if let Some(value) = attrs.get("fill-rule") {
        state.fill_rule = match value.as_str() {
            "evenodd" => VectorFillRule::EvenOdd,
            "nonzero" => VectorFillRule::NonZero,
            "inherit" => state.fill_rule,
            _ => anyhow::bail!("Unsupported SVG fill-rule {value}"),
        };
    }
    for attribute in ["clip-path", "mask", "filter", "transform-origin"] {
        if attrs.get(attribute).is_some_and(|v| v != "none") {
            report.warnings.push(format!(
                "{} uses unsupported {attribute}; object omitted",
                node.tag
            ));
            return Ok(());
        }
    }
    if let Some(transform) = node.attrs.get("transform") {
        state.transform = parse_transform(transform)?.then(state.transform);
    }
    if attrs.contains_key("class") {
        report
            .warnings
            .push(format!("{} uses a CSS class; object omitted", node.tag));
        return Ok(());
    }
    if node.tag == "svg" && !root {
        let x = length(&attrs, "x", 0., state.viewport[0])?;
        let y = length(&attrs, "y", 0., state.viewport[1])?;
        let width = length(&attrs, "width", state.viewport[0], state.viewport[0])?;
        let height = length(&attrs, "height", state.viewport[1], state.viewport[1])?;
        let (view, viewport) = viewbox(&attrs, width, height)?;
        state.transform = view.then(Affine2::translate(x, y)).then(state.transform);
        state.viewport = viewport;
    }
    match node.tag.as_str() {
        "defs" | "metadata" | "title" | "desc" | "namedview" => return Ok(()),
        "svg" | "g" => {
            if node.tag == "g" {
                if let Some(name) = attrs.get("inkscape:label").or_else(|| attrs.get("id")) {
                    state.layer = name.clone();
                }
            }
            for child in &node.children {
                visit(*child, nodes, state.clone(), false, report)?;
            }
            return Ok(());
        }
        "path" | "rect" | "circle" | "ellipse" | "line" | "polygon" | "polyline" => {}
        other => {
            report
                .warnings
                .push(format!("Unsupported SVG element {other} omitted"));
            return Ok(());
        }
    }
    if !state.visible {
        return Ok(());
    }
    let v = state.viewport;
    let paths = match node.tag.as_str() {
        "path" => parse_path(attrs.get("d").map(String::as_str).unwrap_or(""))?,
        "rect" => {
            let x = length(&attrs, "x", 0., v[0])?;
            let y = length(&attrs, "y", 0., v[1])?;
            let w = length(&attrs, "width", 0., v[0])?;
            let h = length(&attrs, "height", 0., v[1])?;
            ensure!(w >= 0. && h >= 0., "Negative SVG rectangle dimensions");
            if w == 0. || h == 0. {
                return Ok(());
            }
            let rx = length(
                &attrs,
                "rx",
                if attrs.contains_key("ry") {
                    length(&attrs, "ry", 0., v[1])?
                } else {
                    0.
                },
                v[0],
            )?
            .min(w * 0.5);
            let ry = length(&attrs, "ry", rx, v[1])?.min(h * 0.5);
            ensure!(rx >= 0. && ry >= 0., "Negative rectangle corner radius");
            if rx == 0. || ry == 0. {
                vec![Path2::rectangle(x, y, w, h)?]
            } else {
                vec![rounded_rect(x, y, w, h, rx, ry)]
            }
        }
        "circle" | "ellipse" => {
            let center = [
                length(&attrs, "cx", 0., v[0])?,
                length(&attrs, "cy", 0., v[1])?,
            ];
            let radii = if node.tag == "circle" {
                let r = length(&attrs, "r", 0., v[0].hypot(v[1]) / 2_f64.sqrt())?;
                [r, r]
            } else {
                [
                    length(&attrs, "rx", 0., v[0])?,
                    length(&attrs, "ry", 0., v[1])?,
                ]
            };
            ensure!(
                radii[0] >= 0. && radii[1] >= 0.,
                "Negative SVG ellipse radius"
            );
            if radii.contains(&0.) {
                return Ok(());
            }
            vec![Path2::ellipse(center, radii)]
        }
        "line" => {
            let a = [
                length(&attrs, "x1", 0., v[0])?,
                length(&attrs, "y1", 0., v[1])?,
            ];
            let b = [
                length(&attrs, "x2", 0., v[0])?,
                length(&attrs, "y2", 0., v[1])?,
            ];
            if a == b {
                return Ok(());
            }
            vec![Path2::polyline(vec![a, b], false)?]
        }
        "polygon" | "polyline" => {
            let numbers = number_list(attrs.get("points").context("SVG points missing")?)?;
            ensure!(numbers.len() % 2 == 0, "Odd SVG points coordinate count");
            vec![Path2::polyline(
                numbers.chunks_exact(2).map(|xy| [xy[0], xy[1]]).collect(),
                node.tag == "polygon",
            )?]
        }
        _ => unreachable!(),
    };
    if paths.is_empty() {
        return Ok(());
    }
    report.push(ImportedVector {
        name: attrs
            .get("id")
            .cloned()
            .unwrap_or_else(|| format!("SVG {} {}", node.tag, report.entities.len() + 1)),
        layer: state.layer,
        paths,
        transform: state.transform,
        fill_rule: state.fill_rule,
    })
}
fn number_list(text: &str) -> Result<Vec<f64>> {
    svgtypes::NumberListParser::from(text)
        .map(|v| {
            let v = v?;
            ensure!(
                v.is_finite() && v.abs() <= 1e12,
                "SVG number exceeds finite coordinate budget"
            );
            Ok(v)
        })
        .collect()
}
fn length(attrs: &Attributes, key: &str, default: f64, relative: f64) -> Result<f64> {
    let Some(value) = attrs.get(key) else {
        return Ok(default);
    };
    let value = Length::from_str(value)?;
    let scale = match value.unit {
        LengthUnit::None | LengthUnit::Px => 1.,
        LengthUnit::In => 96.,
        LengthUnit::Cm => 96. / 2.54,
        LengthUnit::Mm => 96. / 25.4,
        LengthUnit::Pt => 96. / 72.,
        LengthUnit::Pc => 16.,
        LengthUnit::Percent => relative / 100.,
        _ => anyhow::bail!("Font-relative SVG length {key} is unsupported"),
    };
    let result = value.number * scale;
    ensure!(
        result.is_finite() && result.abs() <= 1e12,
        "Invalid SVG length {key}"
    );
    Ok(result)
}
fn root_viewport(attrs: &Attributes) -> Result<(Affine2, Point2)> {
    let vb = attrs.get("viewBox").map(|v| number_list(v)).transpose()?;
    if let Some(v) = &vb {
        ensure!(
            v.len() == 4 && v[2] > 0. && v[3] > 0.,
            "Invalid SVG viewBox"
        );
    }
    for key in ["width", "height"] {
        if let Some(value) = attrs.get(key) {
            ensure!(
                Length::from_str(value)?.unit != LengthUnit::Percent,
                "SVG root percentage size requires an external viewport"
            );
        }
    }
    let default_w = vb.as_ref().map_or(300., |v| v[2]);
    let default_h = vb.as_ref().map_or(150., |v| v[3]);
    let mut width = length(attrs, "width", default_w, 0.)?;
    let mut height = length(attrs, "height", default_h, 0.)?;
    if let Some(v) = vb {
        if attrs.contains_key("width") && !attrs.contains_key("height") {
            height = width * v[3] / v[2];
        } else if attrs.contains_key("height") && !attrs.contains_key("width") {
            width = height * v[2] / v[3];
        }
    }
    ensure!(
        width > 0. && height > 0.,
        "SVG viewport dimensions must be positive"
    );
    let (view, viewport) = viewbox(attrs, width, height)?;
    Ok((
        view.then(Affine2::scale(PX, -PX))
            .then(Affine2::translate(0., height * PX)),
        viewport,
    ))
}
fn viewbox(attrs: &Attributes, width: f64, height: f64) -> Result<(Affine2, Point2)> {
    let Some(text) = attrs.get("viewBox") else {
        return Ok((Affine2::default(), [width, height]));
    };
    let v = number_list(text)?;
    ensure!(
        v.len() == 4 && v[2] > 0. && v[3] > 0.,
        "Invalid SVG viewBox"
    );
    let aspect = attrs
        .get("preserveAspectRatio")
        .map(String::as_str)
        .unwrap_or("xMidYMid meet");
    let words = aspect.split_whitespace().collect::<Vec<_>>();
    ensure!(
        !words.contains(&"slice"),
        "SVG slice viewport clipping is unsupported"
    );
    if words.first() == Some(&"none") {
        return Ok((
            Affine2::translate(-v[0], -v[1]).then(Affine2::scale(width / v[2], height / v[3])),
            [v[2], v[3]],
        ));
    }
    let align = words.first().copied().unwrap_or("xMidYMid");
    ensure!(
        [
            "xMinYMin", "xMidYMin", "xMaxYMin", "xMinYMid", "xMidYMid", "xMaxYMid", "xMinYMax",
            "xMidYMax", "xMaxYMax"
        ]
        .contains(&align),
        "Unsupported SVG aspect alignment"
    );
    let scale = (width / v[2]).min(height / v[3]);
    let x = if align.starts_with("xMin") {
        0.
    } else if align.starts_with("xMax") {
        1.
    } else {
        0.5
    };
    let y = if align.ends_with("YMin") {
        0.
    } else if align.ends_with("YMax") {
        1.
    } else {
        0.5
    };
    Ok((
        Affine2::translate(-v[0], -v[1])
            .then(Affine2::scale(scale, scale))
            .then(Affine2::translate(
                (width - v[2] * scale) * x,
                (height - v[3] * scale) * y,
            )),
        [v[2], v[3]],
    ))
}
fn parse_transform(text: &str) -> Result<Affine2> {
    let mut result = Affine2::default();
    for token in TransformListParser::from(text) {
        let t = match token? {
            TransformListToken::Matrix { a, b, c, d, e, f } => Affine2([a, b, c, d, e, f]),
            TransformListToken::Translate { tx, ty } => Affine2::translate(tx, ty),
            TransformListToken::Scale { sx, sy } => Affine2::scale(sx, sy),
            TransformListToken::Rotate { angle } => Affine2::rotate(angle),
            TransformListToken::SkewX { angle } => {
                Affine2([1., 0., angle.to_radians().tan(), 1., 0., 0.])
            }
            TransformListToken::SkewY { angle } => {
                Affine2([1., angle.to_radians().tan(), 0., 1., 0., 0.])
            }
        };
        t.validate()?;
        result = t.then(result);
    }
    Ok(result)
}
fn rounded_rect(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Path2 {
    let quarter = std::f64::consts::FRAC_PI_2;
    let arc = |center, start| Curve2::Arc {
        center,
        radii: [rx, ry],
        rotation: 0.,
        start,
        sweep: quarter,
    };
    Path2 {
        start: [x + rx, y],
        closed: true,
        segments: vec![
            Curve2::Line {
                end: [x + w - rx, y],
            },
            arc([x + w - rx, y + ry], -quarter),
            Curve2::Line {
                end: [x + w, y + h - ry],
            },
            arc([x + w - rx, y + h - ry], 0.),
            Curve2::Line {
                end: [x + rx, y + h],
            },
            arc([x + rx, y + h - ry], quarter),
            Curve2::Line { end: [x, y + ry] },
            arc([x + rx, y + ry], std::f64::consts::PI),
        ],
    }
}
pub(super) fn endpoint_arc(
    from: Point2,
    to: Point2,
    rx: f64,
    ry: f64,
    rotation: f64,
    large: bool,
    sweep: bool,
) -> Result<Option<Curve2>> {
    ensure!(
        [from[0], from[1], to[0], to[1], rx, ry, rotation]
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 1e12),
        "Invalid SVG arc parameters"
    );
    if from == to {
        return Ok(None);
    }
    if rx == 0. || ry == 0. {
        return Ok(Some(Curve2::Line { end: to }));
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    let phi = rotation.to_radians();
    let (s, c) = phi.sin_cos();
    let dx = (from[0] - to[0]) * 0.5;
    let dy = (from[1] - to[1]) * 0.5;
    let xp = c * dx + s * dy;
    let yp = -s * dx + c * dy;
    let ratio = (xp / rx).powi(2) + (yp / ry).powi(2);
    if ratio > 1. {
        let gain = ratio.sqrt();
        rx *= gain;
        ry *= gain;
    }
    let ratio = (xp / rx).powi(2) + (yp / ry).powi(2);
    ensure!(
        ratio.is_finite() && ratio > 0.,
        "Degenerate SVG elliptical arc"
    );
    let factor = if large == sweep { -1. } else { 1. } * ((1. - ratio).max(0.) / ratio).sqrt();
    let cxp = factor * rx * yp / ry;
    let cyp = -factor * ry * xp / rx;
    let center = [
        c * cxp - s * cyp + (from[0] + to[0]) * 0.5,
        s * cxp + c * cyp + (from[1] + to[1]) * 0.5,
    ];
    let u = [(xp - cxp) / rx, (yp - cyp) / ry];
    let v = [(-xp - cxp) / rx, (-yp - cyp) / ry];
    let start = u[1].atan2(u[0]);
    let mut delta = (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]);
    if sweep && delta < 0. {
        delta += std::f64::consts::TAU;
    } else if !sweep && delta > 0. {
        delta -= std::f64::consts::TAU;
    }
    Ok(Some(Curve2::Arc {
        center,
        radii: [rx, ry],
        rotation: phi,
        start,
        sweep: delta,
    }))
}
fn parse_path(text: &str) -> Result<Vec<Path2>> {
    let mut output = Vec::new();
    let mut path: Option<Path2> = None;
    let mut current = [0.; 2];
    let mut start = [0.; 2];
    let mut cubic = None;
    let mut quadratic = None;
    for (count, segment) in PathParser::from(text).enumerate() {
        ensure!(count < 100000, "SVG path exceeds command budget");
        let segment = segment?;
        let absolute = |x: f64, y: f64, abs: bool| {
            if abs {
                [x, y]
            } else {
                [current[0] + x, current[1] + y]
            }
        };
        match segment {
            PathSegment::MoveTo { abs, x, y } => {
                if let Some(path) = path.take() {
                    if !path.segments.is_empty() {
                        output.push(path);
                    }
                }
                current = absolute(x, y, abs);
                start = current;
                path = Some(Path2 {
                    start,
                    segments: vec![],
                    closed: false,
                });
                cubic = None;
                quadratic = None;
                continue;
            }
            PathSegment::ClosePath { .. } => {
                if let Some(mut path) = path.take() {
                    path.closed = true;
                    if !path.segments.is_empty() {
                        output.push(path);
                    }
                }
                current = start;
                cubic = None;
                quadratic = None;
                continue;
            }
            _ => {}
        }
        let mut next_cubic = None;
        let mut next_quadratic = None;
        let curve = match segment {
            PathSegment::LineTo { abs, x, y } => Some(Curve2::Line {
                end: absolute(x, y, abs),
            }),
            PathSegment::HorizontalLineTo { abs, x } => Some(Curve2::Line {
                end: [if abs { x } else { current[0] + x }, current[1]],
            }),
            PathSegment::VerticalLineTo { abs, y } => Some(Curve2::Line {
                end: [current[0], if abs { y } else { current[1] + y }],
            }),
            PathSegment::CurveTo {
                abs,
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let control1 = absolute(x1, y1, abs);
                let control2 = absolute(x2, y2, abs);
                next_cubic = Some(control2);
                Some(Curve2::Cubic {
                    control1,
                    control2,
                    end: absolute(x, y, abs),
                })
            }
            PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => {
                let control1 = cubic.map_or(current, |p: Point2| {
                    [2. * current[0] - p[0], 2. * current[1] - p[1]]
                });
                let control2 = absolute(x2, y2, abs);
                next_cubic = Some(control2);
                Some(Curve2::Cubic {
                    control1,
                    control2,
                    end: absolute(x, y, abs),
                })
            }
            PathSegment::Quadratic { abs, x1, y1, x, y } => {
                let control = absolute(x1, y1, abs);
                next_quadratic = Some(control);
                Some(Curve2::Quadratic {
                    control,
                    end: absolute(x, y, abs),
                })
            }
            PathSegment::SmoothQuadratic { abs, x, y } => {
                let control = quadratic.map_or(current, |p: Point2| {
                    [2. * current[0] - p[0], 2. * current[1] - p[1]]
                });
                next_quadratic = Some(control);
                Some(Curve2::Quadratic {
                    control,
                    end: absolute(x, y, abs),
                })
            }
            PathSegment::EllipticalArc {
                abs,
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => endpoint_arc(
                current,
                absolute(x, y, abs),
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
            )?,
            _ => unreachable!(),
        };
        cubic = next_cubic;
        quadratic = next_quadratic;
        if let Some(curve) = curve {
            current = curve.end();
            path.get_or_insert_with(|| Path2 {
                start,
                segments: vec![],
                closed: false,
            })
            .segments
            .push(curve);
        }
        ensure!(
            output.len() + path.as_ref().map_or(0, |p| p.segments.len()) <= 100000,
            "SVG path exceeds segment budget"
        );
    }
    if let Some(path) = path {
        if !path.segments.is_empty() {
            output.push(path);
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_units_viewbox_and_nested_transform_are_preserved() {
        let source = r#"<svg width="1in" height="25.4mm" viewBox="0 0 100 100"><g transform="translate(10 20) scale(2)"><rect id="shape" width="10" height="5"/></g></svg>"#;
        let report = import_svg(source, &Default::default()).unwrap();
        let e = &report.entities[0];
        let p = e.paths[0].flatten(0.001, e.transform).unwrap();
        assert!((p[0][0] - 2.54).abs() < 1e-9);
        assert!((p[0][1] - 20.32).abs() < 1e-9);
        assert!((p[2][0] - 7.62).abs() < 1e-9);
        assert!((p[2][1] - 17.78).abs() < 1e-9);
    }
    #[test]
    fn path_commands_keep_beziers_arcs_and_open_subpaths() {
        let paths =
            parse_path("m1 2 q1 2 3 0 t3 0 c0 1 1 1 2 0 s1 -1 2 0 a2 1 20 0 1 3 1 z M0 0 L2 0")
                .unwrap();
        assert_eq!(paths.len(), 2);
        assert!(paths[0].closed);
        assert!(!paths[1].closed);
        assert!(matches!(
            paths[0].segments[1],
            Curve2::Quadratic {
                control: [6., 0.],
                ..
            }
        ));
        assert!(matches!(paths[0].segments[4], Curve2::Arc { .. }));
        for path in paths {
            path.flatten(0.001, Affine2::default()).unwrap();
        }
    }
    #[test]
    fn svg_nonzero_and_evenodd_do_not_silently_swap_hole_semantics() {
        for (rule, area) in [("nonzero", 100.), ("evenodd", 64.)] {
            let source = format!(
                r#"<svg width="10mm" height="10mm" viewBox="0 0 10 10"><path fill-rule="{rule}" d="M0 0 H10 V10 H0 Z M2 2 H8 V8 H2 Z"/></svg>"#
            );
            let report = import_svg(&source, &Default::default()).unwrap();
            let mut doc = crate::geometry2d::VectorDocument::default();
            let ids = report.append_to(&mut doc).unwrap();
            assert!((doc.region(&ids).unwrap().area() - area).abs() < 1e-8);
        }
    }
    #[test]
    fn unsupported_objects_are_reported_and_never_silently_machined() {
        let source = r#"<svg width="10mm" height="10mm"><rect width="10" height="10"/><text>Do not guess text</text></svg>"#;
        assert!(import_svg(source, &Default::default())
            .unwrap_err()
            .to_string()
            .contains("text"));
        let report = import_svg(
            source,
            &VectorImportOptions {
                allow_partial: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.entities.len(), 1);
        assert_eq!(report.warnings.len(), 1);
    }
    #[test]
    fn endpoint_arc_correction_and_degenerate_rules_match_svg() {
        let arc = endpoint_arc([0., 0.], [10., 0.], 1., 1., 0., false, true)
            .unwrap()
            .unwrap();
        let Curve2::Arc { radii, .. } = arc else {
            panic!()
        };
        assert!((radii[0] - 5.).abs() < 1e-10);
        assert!(matches!(
            endpoint_arc([0., 0.], [1., 1.], 0., 2., 0., false, true).unwrap(),
            Some(Curve2::Line { .. })
        ));
        assert!(endpoint_arc([1., 1.], [1., 1.], 2., 2., 0., false, true)
            .unwrap()
            .is_none());
    }
    #[test]
    fn inline_root_sizes_hidden_groups_and_rotated_rounded_rectangles_are_resolved() {
        let source = r#"<svg style="width:20mm;height:10mm" viewBox="0 0 20 10"><g display="none"><text>hidden</text></g><rect width="8" height="4" rx="1" transform="rotate(30 4 2)"/></svg>"#;
        let report = import_svg(source, &Default::default()).unwrap();
        assert_eq!(report.entities.len(), 1);
        assert_eq!(
            report.entities[0].paths[0]
                .segments
                .iter()
                .filter(|c| matches!(c, Curve2::Arc { .. }))
                .count(),
            4
        );
        let mut doc = crate::geometry2d::VectorDocument::default();
        let ids = report.append_to(&mut doc).unwrap();
        let expected = 8. * 4. - (4. - std::f64::consts::PI);
        assert!((doc.region(&ids).unwrap().area() - expected).abs() < 0.03);
    }
    #[test]
    fn css_transforms_and_stylesheets_cannot_silently_change_geometry() {
        let source = r#"<svg width="10mm" height="10mm"><rect width="2" height="2" style="transform:translate(3px)"/></svg>"#;
        assert!(import_svg(source, &Default::default()).is_err());
        let source = r#"<svg><defs><style>path {fill-rule:evenodd}</style></defs><path d="M0 0H1V1H0Z"/></svg>"#;
        assert!(import_svg(
            source,
            &VectorImportOptions {
                allow_partial: true,
                ..Default::default()
            }
        )
        .is_err());
    }
    #[test]
    fn self_intersecting_filled_svg_path_uses_its_defined_fill_without_losing_source() {
        let source = r#"<svg width="2mm" height="2mm" viewBox="0 0 2 2"><path fill-rule="evenodd" d="M0 0L2 2L0 2L2 0Z"/></svg>"#;
        let report = import_svg(source, &Default::default()).unwrap();
        let mut document = crate::geometry2d::VectorDocument::default();
        let ids = report.append_to(&mut document).unwrap();
        let region = document.region(&ids).unwrap();
        assert_eq!(region.rings.len(), 2);
        assert!((region.area() - 2.).abs() < 1e-9);
        assert_eq!(document.entities[0].paths[0].segments.len(), 3);
    }
}
