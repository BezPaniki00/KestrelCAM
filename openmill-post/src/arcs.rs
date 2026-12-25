//! Conservative fitting of planar G1 runs after controller rounding.
use crate::posted_motion::{Block, Motion, Position};
use anyhow::{ensure, Context, Result};
use nalgebra::Vector2;
use openmill_core::{MoveType, Toolpath};
use std::f64::consts::{FRAC_PI_2, TAU};

type XY = Vector2<f64>;
type Line = (String, Option<usize>);
const ERROR_MM: f64 = 0.01;
const MIN_MOVES: usize = 5;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ArcCompressOptions {
    pub emit_g91_1: bool,
    pub sequence_numbered: bool,
    pub linear_precision: Option<usize>,
}

impl Default for ArcCompressOptions {
    fn default() -> Self {
        Self {
            emit_g91_1: true,
            sequence_numbered: false,
            linear_precision: None,
        }
    }
}

pub(crate) fn split_seq_prefix(line: &str) -> (Option<u32>, &str) {
    if let Some(rest) = line.strip_prefix('N') {
        if let Some((digits, tail)) = rest.split_once(' ') {
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(seq) = digits.parse::<u32>() {
                    return (Some(seq), tail);
                }
            }
        }
    }
    (None, line)
}

fn coord_decimals(line: &str) -> usize {
    line.split('(')
        .next()
        .unwrap_or("")
        .split_ascii_whitespace()
        .find_map(|w| w.strip_prefix('X'))
        .and_then(|x| x.split_once('.'))
        .map_or(4, |(_, frac)| frac.len().clamp(4, 6))
}

pub(crate) struct Arc {
    center: XY,
    end: XY,
    initial: f64,
    sweep: f64,
    radius: f64,
}

impl Arc {
    fn new(start: XY, end: XY, offset: XY, clockwise: bool) -> Result<Self> {
        let center = start + offset;
        let radius = offset.norm();
        let last = end - center;
        let sweep = (-offset).perp(&last).atan2((-offset).dot(&last));
        ensure!(
            radius >= 0.05
                && radius <= 10000.0
                && (radius - last.norm()).abs() <= 0.0001
                && sweep.abs() > 1e-5
                && sweep.abs() <= FRAC_PI_2 + 1e-6
                && (sweep < 0.) == clockwise,
            "Invalid posted XY arc"
        );
        Ok(Self {
            center,
            end,
            initial: (-offset.y).atan2(-offset.x),
            sweep,
            radius,
        })
    }

    pub fn read(block: &Block, position: &Position, scale: f64) -> Result<Self> {
        let Some(Motion::Arc(clockwise)) = block.motion else {
            anyhow::bail!("Expected XY arc")
        };
        let [x, y, _, a, c] = position.complete().context("Unknown arc start")?;
        let [Some(ex), Some(ey), None, None, None] = block.words else {
            anyhow::bail!("Expected XY endpoints only");
        };
        let [Some(i), Some(j)] = block.ij else {
            anyhow::bail!("Missing arc centre")
        };
        ensure!(
            !position.inverse_time
                && !position.tcp
                && a == 0.
                && c == 0.
                && block.feed.is_some_and(|f| f.is_finite() && f > 0.),
            "Invalid arc modes or feed"
        );
        Self::new(
            XY::new(x, y),
            XY::new(ex, ey) / scale,
            XY::new(i, j) / scale,
            clockwise,
        )
    }

    pub fn length(&self) -> f64 {
        self.radius * self.sweep.abs()
    }

    // Include exact quadrant extrema for travel checks. The circular chord
    // error is bounded by r * angle² / 8, here at most 0.0005 mm.
    pub fn samples(&self) -> impl Iterator<Item = XY> + '_ {
        let n = (self.sweep.abs() * (self.radius / 0.004).sqrt())
            .ceil()
            .max(1.) as usize;
        let mut fractions: Vec<_> = (1..=n).map(|k| k as f64 / n as f64).collect();
        for k in -3..=3 {
            let t = (k as f64 * FRAC_PI_2 - self.initial) / self.sweep;
            if t > 0. && t < 1. {
                fractions.push(t);
            }
        }
        fractions.sort_by(f64::total_cmp);
        fractions.dedup();
        fractions.into_iter().map(|t| {
            if t == 1. {
                return self.end;
            }
            let (s, c) = (self.initial + t * self.sweep).sin_cos();
            self.center + self.radius * XY::new(c, s)
        })
    }
}

// Read the actual formatted XYZ rather than assuming nominal coordinates
// survived the kinematic transform and decimal rounding.
fn point(line: &Line, scale: f64) -> Option<(XY, f64, f64)> {
    let b = Position::unknown(false).read(&line.0);
    let [Some(x), Some(y), Some(z), a, c] = b.words else {
        return None;
    };
    if b.motion != Some(Motion::Feed) || a.unwrap_or(0.) != 0. || c.unwrap_or(0.) != 0. {
        return None;
    }
    Some((XY::new(x, y) / scale, z / scale, b.feed?))
}

fn fit(
    lines: &[Line],
    path: &Toolpath,
    scale: f64,
    tolerance: f64,
    options: ArcCompressOptions,
) -> Option<String> {
    let first = lines.first()?.1?;
    let last_line = lines.last()?;
    let last = last_line.1?;
    let points = path.points.get(first..=last)?;
    let (start, z, _) = point(&lines[0], scale)?;
    let (end, ez, feed) = point(last_line, scale)?;
    if z != ez || feed <= 0. || !feed.is_finite() {
        return None;
    }
    let origin = points[0].position.coords.xy();
    let chord = points.last()?.position.coords.xy() - origin;
    let mid = points[points.len() / 2].position.coords.xy() - origin;
    let normal = XY::new(-chord.y, chord.x);
    let determinant = normal.dot(&mid);
    if determinant.abs() < 1e-8 {
        return None;
    }
    // Infer the centre before rounding, then project it onto the posted
    // bisector. Rounding first amplifies inch quantization on short arcs.
    let center = origin
        + chord * 0.5
        + normal * ((mid.norm_squared() - chord.dot(&mid)) / (2. * determinant));
    let posted = end - start;
    if posted.norm_squared() < 1e-8 {
        return None;
    }
    let correction = posted.dot(&(center - (end + start) * 0.5)) / posted.norm_squared();
    let offset = center - start - posted * correction;
    let ij = offset.map(|v| (v * scale * 1e6).round() / 1e6);
    let cw = determinant > 0.;
    let arc = Arc::new(start, end, ij / scale, cw).ok()?;
    let mut previous = start - arc.center;
    let mut total = 0.;
    let mut max_error: f64 = 0.;
    let mut longest: f64 = 0.;
    for (k, p) in points.iter().enumerate() {
        let v = p.position.coords.xy() - arc.center;
        let deviation = (v.norm() - arc.radius).abs();
        if deviation > 0.003 {
            return None;
        }
        max_error = max_error.max(deviation);
        if k == 0 || k + 1 == points.len() {
            let endpoint = if k == 0 { start } else { end };
            max_error = max_error.max((p.position.coords.xy() - endpoint).norm());
        }
        if k == 0 {
            continue;
        }
        let next = if k + 1 == points.len() {
            end - arc.center
        } else {
            v
        };
        let step = previous.perp(&next).atan2(previous.dot(&next));
        if step * arc.sweep <= 0. {
            return None;
        }
        longest = longest.max(step.abs());
        total += step;
        previous = next;
    }
    // Monotone polar angles exclude loops and reversals. Bound every
    // chord interior, not just the vertices of the input polyline.
    if (total - arc.sweep).abs() > 1e-7
        || total.abs() < TAU / 72.
        || (max_error + arc.radius * longest.powi(2) / 8. + 0.0001).hypot(z - points[0].position.z)
            > tolerance
    {
        return None;
    }
    let code = if cw { "G02" } else { "G03" };
    let precision = options
        .linear_precision
        .unwrap_or_else(|| coord_decimals(&last_line.0));
    let text = format!(
        "{code} X{:.precision$} Y{:.precision$} I{:.6} J{:.6} F{feed}\n",
        end.x * scale,
        end.y * scale,
        ij.x,
        ij.y
    );
    let seq_reserve = if options.sequence_numbered { 8 } else { 0 };
    (text.len() + seq_reserve <= 79).then_some(text)
}

pub(crate) fn compress(lines: &mut Vec<Line>, path: &Toolpath, scale: f64, tolerance: f64) {
    let sequence_numbered = lines
        .iter()
        .any(|(line, _)| split_seq_prefix(line).0.is_some());
    let options = ArcCompressOptions {
        emit_g91_1: !sequence_numbered,
        sequence_numbered,
        linear_precision: None,
    };
    compress_with_options(lines, path, scale, tolerance, options);
}

pub(crate) fn compress_with_options(
    lines: &mut Vec<Line>,
    path: &Toolpath,
    scale: f64,
    tolerance: f64,
    options: ArcCompressOptions,
) {
    let tolerance = tolerance.min(ERROR_MM);
    if path.points.len() <= MIN_MOVES
        || path
            .points
            .iter()
            .any(|p| p.orientation.as_ref() != &nalgebra::Vector3::z())
        || lines.iter().any(|(line, _)| {
            let body = split_seq_prefix(line).1;
            body.split('(')
                .next()
                .unwrap_or("")
                .split_ascii_whitespace()
                .any(|w| matches!(w, "G93" | "G43.4"))
        })
    {
        return;
    }
    let spans = path.machining_passes().unwrap_or_default();
    let mut i = 0;
    let mut replacements = Vec::new();
    while i + MIN_MOVES < lines.len() {
        let Some(start) = lines[i].1 else {
            i += 1;
            continue;
        };
        let p = &path.points[start];
        if !matches!(p.move_type, MoveType::Linear | MoveType::LeadIn)
            || !split_seq_prefix(&lines[i].0).1.starts_with("G1 ")
        {
            i += 1;
            continue;
        }
        let first = start + 1;
        // Avoid repeated fitting attempts on straight cuts and sharp corners.
        let Some(next) = path.points.get(first..=first + 1) else {
            break;
        };
        let v = (next[0].position - p.position).xy();
        let w = (next[1].position - next[0].position).xy();
        if v.perp(&w).abs() <= 1e-10 || v.dot(&w) <= 0. {
            i += 1;
            continue;
        }
        let limit = spans
            .get(spans.partition_point(|s| s.moves.end <= first))
            .map_or(path.points.len(), |s| {
                if s.moves.start > first {
                    s.moves.start
                } else {
                    s.moves.end
                }
            });
        // A uniformly sampled circle should split at quadrants. This is
        // only a size hint. The actual sweep is checked after rounding.
        let turn = v.perp(&w).abs().atan2(v.dot(&w));
        let hint = ((FRAC_PI_2 / turn + 1e-6) as usize).clamp(MIN_MOVES, 128);
        let mut n = 0;
        for line in lines[i + 1..].iter().take(hint) {
            let j = first + n;
            if j >= limit
                || line.1 != Some(j)
                || !split_seq_prefix(&line.0).1.starts_with("G1 ")
            {
                break;
            }
            let q = &path.points[j];
            if q.move_type != MoveType::Linear
                || q.position.z != p.position.z
                || q.feed_rate != path.points[first].feed_rate
            {
                break;
            }
            n += 1;
        }
        while n >= MIN_MOVES {
            if let Some(text) = fit(&lines[i..=i + n], path, scale, tolerance, options) {
                replacements.push((i + 1, i + n, text));
                break;
            }
            n = n * 3 / 4;
        }
        i += if n >= MIN_MOVES { n } else { 1 };
    }
    if replacements.is_empty() {
        return;
    }
    let header = if options.emit_g91_1 {
        "G17 G90 G91.1 G94\n"
    } else {
        "G17 G90 G94\n"
    };
    let mut old = std::mem::take(lines).into_iter();
    let mut cursor = 0;
    for (from, to, text) in replacements {
        lines.extend(old.by_ref().take(from - cursor));
        if cursor == 0 {
            lines.push((header.into(), None));
        }
        let (_, index) = old.nth(to - from).unwrap();
        lines.push((text, index));
        cursor = to + 1;
    }
    lines.extend(old);
    if options.sequence_numbered {
        let mut seq = 10_u32;
        for (line, _) in lines.iter_mut() {
            let (existing_seq, body) = split_seq_prefix(line);
            if existing_seq.is_some()
                || body.starts_with("G17 ")
                || body.starts_with("G02 ")
                || body.starts_with("G03 ")
            {
                *line = format!("N{seq} {body}");
                seq += 10;
            }
        }
    }
}
