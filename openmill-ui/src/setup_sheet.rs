//! Setup sheet generator — printable HTML summary of a job.
//!
//! The setup sheet is intended for the shop floor: a single self-contained
//! `.html` file that lists every tool, every operation, runtime estimates,
//! and program notes. CSS is inlined, no JavaScript, no external assets, so
//! it prints predictably and survives in a project archive.

use openmill_core::{Job, Toolpath, ToolpathMetrics};

pub(crate) enum OperationTiming {
    Disabled,
    Pending,
    Ready(ToolpathMetrics),
    Unavailable(String),
}

#[derive(Default)]
pub(crate) struct JobTiming(pub Vec<(OperationTiming, Option<openmill_post::PlaybackTimeline>)>);

impl JobTiming {
    pub fn operation(&self, index: usize) -> &OperationTiming {
        self.0.get(index).map(|row| &row.0).unwrap_or(&OperationTiming::Pending)
    }

    pub fn playback(&self, index: usize) -> Option<&openmill_post::PlaybackTimeline> {
        self.0.get(index)?.1.as_ref().filter(|clock| clock.duration() > 0.)
    }

    pub fn total(&self) -> Option<ToolpathMetrics> {
        let mut total: Option<ToolpathMetrics> = None;
        for (operation, _) in &self.0 {
            match operation {
                OperationTiming::Disabled => {}
                OperationTiming::Ready(metrics) => match &mut total {
                    Some(total) => total.merge(metrics),
                    None => total = Some(*metrics),
                },
                _ => return None,
            }
        }
        total
    }
}

/// Render the setup sheet as a UTF-8 HTML string.
///
/// `toolpaths` is parallel to `job.operations` — an empty inner vec means
/// the op hasn't been generated yet and its row will show "not generated".
pub fn render_html(job: &Job, toolpaths: &[Vec<Toolpath>], timing: &JobTiming) -> String {
    let title = html_escape(&job.name);
    let when = current_local_string();
    let mut s = String::new();
    s.push_str(&header(&title, &when));

    // ── Project summary ──
    s.push_str("<h1>Setup Sheet</h1>\n");
    s.push_str(&format!(
        "<p class=\"sub\"><strong>{title}</strong> · generated {when}</p>\n"
    ));

    s.push_str("<table class=\"kv\">\n");
    row(&mut s, "Machine", &html_escape(&job.machine.name));
    row(
        &mut s,
        "Post-processor",
        &html_escape(&job.machine.post_processor),
    );
    if let Some(p) = &job.model_path {
        row(&mut s, "Model", &html_escape(p));
    }
    row(&mut s, "Stock", &stock_label(&job.stock));
    if job.model_scale.iter().any(|v| (v - 1.0).abs() > 1e-4) {
        row(
            &mut s,
            "Model scale",
            &format!(
                "{:.1}% × {:.1}% × {:.1}%",
                job.model_scale[0] * 100.0,
                job.model_scale[1] * 100.0,
                job.model_scale[2] * 100.0,
            ),
        );
    }
    row(
        &mut s,
        "Work offset",
        &html_escape(&job.machine.post_config.work_offset),
    );
    use openmill_core::WorkOriginPreset::*;
    let programmed_origin = if job.program_uses_work_origin {
        job.work_origin
    } else {
        ModelOrigin
    };
    let origin_label = match programmed_origin {
        TopFrontLeft => "Stock top, front left",
        TopCenter => "Stock top, center",
        BottomFrontLeft => "Stock bottom, front left",
        BottomCenter => "Stock bottom, center",
        ModelOrigin => "Model coordinate zero",
    };
    row(&mut s, "Program origin", origin_label);
    row(&mut s, "Safe Z", &format!("{:.2} mm", job.settings.safe_z));
    row(
        &mut s,
        "Clearance Z",
        &format!("{:.2} mm", job.settings.clearance_z),
    );
    row(
        &mut s,
        "Tolerance",
        &format!("{:.3} mm", job.settings.tolerance),
    );
    if let Some(total) = timing.total() {
        row(
            &mut s,
            "Estimated runtime",
            &format!(
                "{} (cut {} · rapid {})",
                fmt_minutes(total.total_minutes()),
                fmt_minutes(total.cut_minutes),
                fmt_minutes(total.rapid_minutes),
            ),
        );
        if total.dwell_minutes > 0.0 {
            row(&mut s, "Dwell time", &format!("{:.3} s", total.dwell_minutes * 60.));
        }
        row(&mut s, "Tool changes", &format!(
            "{} ({})", total.tool_changes, fmt_minutes(total.tool_change_minutes),
        ));
        row(&mut s, "Machining passes", &pass_count(total.machining_passes));
        row(&mut s, "NC feed runs", &total.feed_runs.to_string());
        row(
            &mut s,
            "Estimated travel",
            &format!(
                "{:.0} mm ({:.0} cut + {:.0} rapid)",
                total.total_distance_mm(),
                total.cut_distance_mm,
                total.rapid_distance_mm,
            ),
        );
    } else if job.operations.iter().any(|op| op.enabled) {
        row(&mut s, "Estimated runtime", "Unavailable until all enabled operations have valid NC");
    }
    s.push_str("</table>\n");

    // ── Machining Setups (WCS) ──
    if !job.setups.is_empty() {
        s.push_str("<h2>Machining Setups (WCS)</h2>\n");
        s.push_str("<table class=\"data\">\n");
        s.push_str("<thead><tr><th>#</th><th>Setup</th><th>Side</th><th>WCS</th><th>Origin</th><th>Flip Axis</th></tr></thead>\n<tbody>\n");
        for (i, setup) in job.setups.iter().enumerate() {
            let active_badge = if i == job.active_setup {
                " <strong>(active)</strong>"
            } else {
                ""
            };
            let side = match setup.side {
                openmill_core::WorkSide::Top => "Top",
                openmill_core::WorkSide::Bottom => "Bottom",
                openmill_core::WorkSide::Indexed => "Indexed",
            };
            let origin = match setup.work_origin {
                TopFrontLeft => "Stock top, front left",
                TopCenter => "Stock top, center",
                BottomFrontLeft => "Stock bottom, front left",
                BottomCenter => "Stock bottom, center",
                ModelOrigin => "Model coordinate zero",
            };
            let flip = match setup.flip_axis {
                Some(openmill_core::FlipAxis::FlipAroundX) => "Around X",
                Some(openmill_core::FlipAxis::FlipAroundY) => "Around Y",
                None => "—",
            };
            s.push_str(&format!(
                "<tr><td>{}</td><td>{}{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                i + 1,
                html_escape(&setup.name),
                active_badge,
                side,
                html_escape(&setup.wcs_offset),
                origin,
                flip,
            ));
        }
        s.push_str("</tbody></table>\n");
    }

    // ── Tools ──
    s.push_str("<h2>Tools</h2>\n");
    if job.tools.is_empty() {
        s.push_str("<p class=\"empty\">No tools in this job.</p>\n");
    } else {
        s.push_str("<table class=\"data\">\n");
        s.push_str("<thead><tr><th>T#</th><th>Name</th><th>Type</th><th>Ø</th><th>Flute</th><th>Used in ops</th></tr></thead>\n<tbody>\n");
        for t in &job.tools {
            let used_in: Vec<String> = job
                .operations
                .iter()
                .enumerate()
                .filter(|(index, op)| {
                    op.tool_id == t.id
                        || toolpaths
                            .get(*index)
                            .is_some_and(|paths| paths.iter().any(|p| p.tool_id == t.id))
                        || (op.strategy == "Outline V-Carve"
                            && op
                                .params
                                .pointer("/flat_bottom/clearing/tool_id")
                                .and_then(|v| v.as_u64())
                                == Some(t.id as u64))
                })
                .map(|(i, op)| format!("{}. {}", i + 1, html_escape(&op.name)))
                .collect();
            let used = if used_in.is_empty() {
                "<span class=\"muted\">—</span>".to_string()
            } else {
                used_in.join("<br>")
            };
            s.push_str(&format!(
                "<tr><td>T{}</td><td>{}</td><td>{}</td><td>{:.2} mm</td><td>{:.1} mm</td><td>{}</td></tr>\n",
                t.id,
                html_escape(&t.name),
                tool_shape_label(&t.shape),
                t.shape.diameter(),
                t.shape.flute_length(),
                used,
            ));
        }
        s.push_str("</tbody>\n</table>\n");
    }

    // ── Operations ──
    s.push_str("<h2>Operations</h2>\n");
    if job.operations.is_empty() {
        s.push_str("<p class=\"empty\">No operations in this job.</p>\n");
    } else {
        s.push_str("<table class=\"data\">\n");
        s.push_str("<thead><tr><th>#</th><th>Operation</th><th>Strategy</th><th>Tool</th><th>RPM</th><th>Feed</th><th>Coolant</th><th>Time</th><th>Passes</th><th>NC feed runs</th><th>Status</th></tr></thead>\n<tbody>\n");
        for (i, op) in job.operations.iter().enumerate() {
            let (time_str, mut status) = match (op.enabled, timing.operation(i)) {
                (false, _) | (_, OperationTiming::Disabled) => ("—".into(), "disabled".into()),
                (_, OperationTiming::Ready(metrics)) => (fmt_minutes(metrics.total_minutes()), "generated".into()),
                (_, OperationTiming::Unavailable(error)) => ("—".into(), format!("NC estimate unavailable · {}", html_escape(error))),
                _ => ("—".into(), "not generated".into()),
            };
            if op.enabled {
                if let Some(area) = toolpaths.get(i).and_then(|paths| paths.iter().find_map(|p| p.partial_outline)) {
                    status.push_str(&format!(" · Partial outline, estimated omissions at top {:.6} mm² and floor {:.6} mm²", area.top_mm2, area.floor_mm2));
                }
                if let Some(check) = toolpaths.get(i).and_then(|paths| paths.iter().find_map(|p| p.projection_residual)) {
                    use openmill_core::surface::residual_finish::ProjectionResidual::*;
                    status.push_str(" · In program order before NC rounding · ");
                    match check {
                        Covered { residual_upper_mm, .. } => status.push_str(&format!(
                            "whole design residual at most {:.4} mm", (residual_upper_mm * 10000.).ceil() / 10000.)),
                        Witness { xy, residual_lower_mm, .. } => status.push_str(&format!(
                            "residual at least {:.4} mm near X{:.4} Y{:.4}",
                            (residual_lower_mm * 10000.).floor() / 10000., xy[0], xy[1])),
                        NoWitness { threshold_mm } => status.push_str(&format!(
                            "no sampled residual confirmed above {threshold_mm:.4} mm, full coverage unverified")),
                        PreviousUnavailable => status.push_str("prior operations missing or changed, regenerate all paths"),
                        Unavailable => status.push_str("residual check unavailable"),
                    }
                }
            }
            let (passes, runs) = match (op.enabled, timing.operation(i)) {
                (true, OperationTiming::Ready(metrics)) =>
                    (pass_count(metrics.machining_passes), metrics.feed_runs.to_string()),
                _ => ("—".into(), "—".into()),
            };
            let phases = phase_labels(job, op, toolpaths.get(i).map(Vec::as_slice).unwrap_or(&[]));
            let row_class = if !op.enabled {
                " class=\"disabled\""
            } else {
                ""
            };
            s.push_str(&format!(
                "<tr{row_class}><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{passes}</td><td>{runs}</td><td>{}</td></tr>\n",
                i + 1,
                html_escape(&op.name),
                html_escape(&op.strategy),
                phases[0],
                phases[1],
                phases[2],
                phases[3],
                time_str,
                status,
            ));
        }
        s.push_str("</tbody>\n</table>\n");
    }

    // ── Fixtures (if any) ──
    if !job.fixtures.is_empty() {
        s.push_str("<h2>Fixtures</h2>\n<ul>\n");
        for fx in &job.fixtures {
            s.push_str(&format!("<li>{}</li>\n", html_escape(&fx.name)));
        }
        s.push_str("</ul>\n");
    }

    s.push_str("<p class=\"footer\">Nominal estimate from generated NC. Uses the configured rapid speed and time per tool change. Acceleration, custom code, motion from an unknown starting position and spindle reversal delays are outside the estimate.</p>\n");
    s.push_str("<p>Passes count strategy-defined traversals and native tapping cycles present in NC. The dash marks an unavailable pass count. NC feed runs are sequences of moving feed blocks separated by rapids, tool changes or operation boundaries. Each native tapping cycle counts as one run.</p>\n");
    s.push_str("</body>\n</html>\n");
    s
}

pub(crate) fn pass_count(count: Option<usize>) -> String {
    count.map_or_else(|| "—".into(), |count| count.to_string())
}

// ── Building blocks ─────────────────────────────────────────────────────────

fn header(title: &str, when: &str) -> String {
    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head>
<meta charset="utf-8">
<title>Setup Sheet — {title}</title>
<meta name="generator" content="OpenMill">
<meta name="created" content="{when}">
<style>
  body {{ font-family: -apple-system, "Segoe UI", Roboto, sans-serif; color: #1a1a1a;
         max-width: 900px; margin: 24px auto; padding: 0 16px; line-height: 1.4; }}
  h1 {{ margin: 0 0 4px; }}
  h2 {{ margin-top: 28px; border-bottom: 1px solid #ccc; padding-bottom: 4px; }}
  .sub {{ color: #555; margin: 0 0 18px; }}
  .empty {{ color: #888; font-style: italic; }}
  .muted {{ color: #999; }}
  .footer {{ color: #777; font-size: 12px; margin-top: 32px; border-top: 1px solid #eee; padding-top: 8px; }}
  table {{ border-collapse: collapse; width: 100%; margin-top: 4px; }}
  table.kv td {{ padding: 4px 12px 4px 0; vertical-align: top; }}
  table.kv td:first-child {{ color: #555; width: 160px; }}
  table.data {{ font-size: 14px; }}
  table.data th, table.data td {{ border-bottom: 1px solid #eee; padding: 6px 8px; text-align: left; }}
  table.data th {{ background: #f5f5f5; font-weight: 600; }}
  tr.disabled td {{ color: #999; text-decoration: line-through; }}
  @media print {{ body {{ margin: 0; }} h2 {{ page-break-after: avoid; }} tr {{ page-break-inside: avoid; }} }}
</style>
</head><body>
"##
    )
}

fn phase_labels(job: &Job, op: &openmill_core::Operation, paths: &[Toolpath]) -> [String; 4] {
    let fallback = openmill_core::ToolpathProcess {
        spindle_speed: op.spindle_speed,
        coolant: op.coolant,
    };
    let mut phases = Vec::new();
    for path in paths {
        let phase = (path.tool_id, path.process.unwrap_or(fallback));
        if phases.last() != Some(&phase) {
            phases.push(phase);
        }
    }
    if phases.is_empty() {
        phases.push((op.tool_id, fallback));
    }
    let mut columns: [Vec<String>; 4] = Default::default();
    for (id, process) in phases {
        columns[0].push(
            job.tools
                .iter()
                .find(|t| t.id == id)
                .map(|t| format!("T{} {}", id, html_escape(&t.name)))
                .unwrap_or_else(|| format!("Missing T{id}")),
        );
        columns[1].push(format!("{:.0}", process.spindle_speed));
        let feeds: Vec<_> = paths
            .iter()
            .filter(|p| p.tool_id == id && p.process.unwrap_or(fallback) == process)
            .flat_map(|p| &p.points)
            .filter(|p| {
                matches!(
                    p.move_type,
                    openmill_core::MoveType::Linear | openmill_core::MoveType::LeadOut
                )
            })
            .map(|p| p.feed_rate)
            .collect();
        let low = feeds
            .iter()
            .copied()
            .reduce(f64::min)
            .unwrap_or(op.feed_rate);
        let high = feeds
            .iter()
            .copied()
            .reduce(f64::max)
            .unwrap_or(op.feed_rate);
        columns[2].push(if (high - low).abs() < 0.01 {
            format!("{low:.0} mm/min")
        } else {
            format!("{low:.0}–{high:.0} mm/min")
        });
        columns[3].push(html_escape(process.coolant.label()));
    }
    columns.map(|rows| rows.join("<br>"))
}

fn row(buf: &mut String, k: &str, v: &str) {
    buf.push_str(&format!("<tr><td>{k}</td><td>{v}</td></tr>\n"));
}

fn stock_label(stock: &openmill_core::StockDef) -> String {
    match stock {
        openmill_core::StockDef::ImportedModel => "Imported closed model".into(),
        openmill_core::StockDef::FixedBox {
            width,
            depth,
            height,
        } => format!("Fixed box {width:.1} × {depth:.1} × {height:.1} mm"),
        openmill_core::StockDef::BoundingBox { margin } => format!(
            "Bounding box + margin ({:.1}, {:.1}, {:.1}) mm",
            margin[0], margin[1], margin[2]
        ),
        openmill_core::StockDef::Cylinder { diameter, height } => {
            format!("Cylinder Ø {diameter:.1} × {height:.1} mm")
        }
        openmill_core::StockDef::MeshFile { path } => format!("Mesh: {}", html_escape(path)),
    }
}

fn tool_shape_label(shape: &openmill_core::ToolShape) -> &'static str {
    use openmill_core::ToolShape::*;
    match shape {
        FlatEnd { .. } => "Flat end",
        BallEnd { .. } => "Ball end",
        BullNose { .. } => "Bull nose",
        ChamferMill { .. } => "Chamfer / engraver",
        Drill { .. } => "Drill",
        TaperedMill { .. } => "Tapered",
        TaperedBallNose { .. } => "Tapered ball nose",
        Lollipop { .. } => "Lollipop",
        Dovetail { .. } => "Dovetail",
        ThreadMill { .. } => "Thread mill",
        DiamondDrag { .. } => "Diamond drag",
        FormTool { .. } => "Form tool",
    }
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub(crate) fn fmt_minutes(minutes: f64) -> String {
    let total_secs = (minutes * 60.0).round() as i64;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h}h {m}m {s}s")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

fn current_local_string() -> String {
    // Same lightweight UTC ISO timestamp as the bundle module — no chrono
    // dependency. Setup sheets show UTC; users who care can re-print with a
    // saved date in the filename.
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (h, m, s) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    let (y, mo, d) = civil_from_days(z);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02} UTC")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_sheet_renders_model_scale_and_wcs_setups_table() {
        let mut job = Job::default();
        job.model_scale = [1.5, 0.75, 2.0];
        let idx = job
            .add_setup(
                "Strona <dolna>",
                openmill_core::WorkSide::Bottom,
                "G55",
                openmill_core::WorkOriginPreset::BottomFrontLeft,
                Some(openmill_core::FlipAxis::FlipAroundX),
            )
            .unwrap();
        job.activate_setup(idx).unwrap();
        let html = render_html(&job, &[], &JobTiming::default());
        assert!(html.contains("Model scale"), "missing model scale row");
        assert!(html.contains("150.0% × 75.0% × 200.0%"), "bad scale formatting");
        assert!(html.contains("Machining Setups (WCS)"), "missing setups table");
        assert!(html.contains("Strona &lt;dolna&gt;"), "missing escaped setup name");
        assert!(html.contains("(active)"), "missing active setup marker");
        assert!(html.contains("G55"));
        assert!(html.contains("Around X"));
    }
}
