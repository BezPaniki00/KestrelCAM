use super::{theme, AppTab, OpenMillApp};
use eframe::egui;
use nalgebra::{Point3, Vector3};
use openmill_core::surface::{
    assembly::AssemblyPart,
    axis_travel::AxisTravelViolation,
    fixture_sweep::{FixtureContact, FixtureContactKind},
    machine_sweep::MachineContact,
    part_sweep::PartContact,
    stock_sweep::StockContact,
};
use openmill_post::PostedMotionSite;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ContactTarget {
    Fixture(usize),
    Part,
    Stock,
    Travel(AxisTravelViolation),
    Machine {
        body: usize,
        other: Option<usize>,
        angles_deg: [f64; 2],
    },
}

pub(super) struct VerifiedContact {
    pub target: ContactTarget,
    pub location: Option<Point3<f64>>,
    pub part: Option<AssemblyPart>,
    pub detail: Option<String>,
    pub kind: FixtureContactKind,
    pub site: Option<PostedMotionSite>,
    pub focus: Option<(usize, f32)>,
    pub scroll_to_block: bool,
    pub snapshot: Vec<u8>,
}

impl VerifiedContact {
    pub fn fixture_index(&self) -> Option<usize> {
        match self.target {
            ContactTarget::Fixture(index) => Some(index),
            _ => None,
        }
    }

    fn caption(&self, lang: theme::Lang) -> &'static str {
        use theme::tr;
        match (self.target, self.kind) {
            (ContactTarget::Machine { .. }, FixtureContactKind::Unresolved) => tr(
                lang,
                "Nie ustalono prześwitu przy konstrukcji maszyny",
                "Machine body clearance unresolved",
            ),
            (ContactTarget::Machine { .. }, FixtureContactKind::RapidEnvelope) => tr(
                lang,
                "Możliwa kolizja konstrukcji maszyny",
                "Possible machine body collision",
            ),
            (ContactTarget::Machine { .. }, _) => tr(
                lang,
                "Kolizja konstrukcji maszyny",
                "Machine body collision",
            ),
            (ContactTarget::Travel(travel), _) if travel.possible => tr(
                lang,
                "Możliwe przekroczenie limitu osi",
                "Possible axis overtravel",
            ),
            (ContactTarget::Travel(_), _) => tr(lang, "Przekroczony limit osi", "Axis overtravel"),
            (ContactTarget::Fixture(_), FixtureContactKind::Unresolved) => tr(
                lang,
                "Nie ustalono prześwitu przy mocowaniu",
                "Fixture clearance unresolved",
            ),
            (ContactTarget::Fixture(_), FixtureContactKind::RapidEnvelope) => tr(
                lang,
                "Możliwa kolizja z mocowaniem",
                "Possible fixture collision",
            ),
            (ContactTarget::Fixture(_), _) => tr(lang, "Kolizja z mocowaniem", "Fixture collision"),
            (ContactTarget::Part, FixtureContactKind::RapidEnvelope) => tr(
                lang,
                "Możliwa kolizja z detalem",
                "Possible target collision",
            ),
            (ContactTarget::Part, _) => tr(lang, "Kolizja z detalem", "Target collision"),
            (ContactTarget::Stock, FixtureContactKind::RapidEnvelope) => tr(
                lang,
                "Możliwa kolizja z półfabrykatem",
                "Possible stock collision",
            ),
            (ContactTarget::Stock, _) => tr(lang, "Kolizja z półfabrykatem", "Stock collision"),
        }
    }

    fn color(&self) -> egui::Color32 {
        match self.kind {
            FixtureContactKind::Feed => theme::ACCENT_DANGER,
            FixtureContactKind::RapidEnvelope | FixtureContactKind::Unresolved => {
                theme::ACCENT_YELLOW
            }
        }
    }
}

impl OpenMillApp {
    pub(super) fn set_verified_contact(&mut self, error: Option<&anyhow::Error>) {
        self.verified_contact = error.and_then(|error| {
            let (target, location, part, detail, kind) =
                if let Some(travel) = error.downcast_ref::<AxisTravelViolation>() {
                    (
                        ContactTarget::Travel(*travel),
                        travel.project_point,
                        None,
                        None,
                        contact_kind(travel.possible),
                    )
                } else if let Some(contact) = error.downcast_ref::<FixtureContact>() {
                    (
                        ContactTarget::Fixture(contact.fixture_index),
                        Some(contact.location),
                        Some(contact.part),
                        None,
                        contact.kind,
                    )
                } else if let Some(contact) = error.downcast_ref::<MachineContact>() {
                    (
                        ContactTarget::Machine {
                            body: contact.body_index,
                            other: contact.other_body.as_ref().map(|(index, _)| *index),
                            angles_deg: contact.angles_deg,
                        },
                        Some(contact.location),
                        contact.tool_part,
                        contact.workpiece_part.clone(),
                        contact.kind,
                    )
                } else if let Some(contact) = error.downcast_ref::<PartContact>() {
                    (
                        ContactTarget::Part,
                        Some(contact.location),
                        Some(contact.part),
                        None,
                        contact_kind(contact.rapid),
                    )
                } else if let Some(contact) = error.downcast_ref::<StockContact>() {
                    (
                        ContactTarget::Stock,
                        Some(contact.location),
                        Some(contact.part),
                        None,
                        contact_kind(contact.rapid),
                    )
                } else {
                    return None;
                };
            Some(VerifiedContact {
                location,
                target,
                part,
                detail,
                kind,
                site: error.downcast_ref::<PostedMotionSite>().cloned(),
                focus: None,
                scroll_to_block: false,
                snapshot: self.job.state_snapshot().ok()?,
            })
        });
    }

    pub(super) fn show_verified_contact(&mut self, ui: &mut egui::Ui) {
        use theme::tr;
        let Some(contact) = self.verified_contact.as_ref() else {
            return;
        };
        let lang = self.lang;
        ui.separator();
        ui.colored_label(contact.color(), contact.caption(lang));
        let component = contact.part.map(|part| match part {
            AssemblyPart::Cutter => tr(lang, "Ostrze", "Cutter").into(),
            AssemblyPart::Shank => tr(lang, "Chwyt", "Shank").into(),
            AssemblyPart::HolderSegment(index) => format!(
                "{} {}",
                tr(lang, "Segment oprawki", "Holder segment"),
                index + 1
            ),
        });
        let name = self.contact_label(contact);
        let tool = if matches!(
            contact.target,
            ContactTarget::Machine { other: Some(_), .. }
        ) {
            None
        } else {
            contact
                .site
                .as_ref()
                .map(|site| format!("T{}", site.tool_id))
        };
        ui.horizontal_wrapped(|ui| {
            if let Some(name) = name {
                ui.strong(name);
            }
            if let Some(tool) = tool {
                ui.label(tool);
            }
            if let Some(component) = component {
                ui.label(component);
            }
            if let Some(detail) = contact.detail.as_deref() {
                ui.label(detail);
            }
        });
        if let ContactTarget::Machine {
            angles_deg: [a, c], ..
        } = contact.target
        {
            ui.small(format!("A {a:.3}° · C {c:.3}°"));
        }
        if let ContactTarget::Travel(travel) = contact.target {
            let units = if matches!(travel.axis, 'A' | 'C') {
                "°"
            } else {
                " mm"
            };
            ui.label(format!("{} {:.4}{units}", travel.axis, travel.position));
            ui.small(format!(
                "{} {:.4} … {:.4}{units}",
                tr(lang, "Zakres", "Range"),
                travel.limits.0,
                travel.limits.1
            ));
        }
        if let Some(site) = contact.site.as_ref() {
            ui.add(egui::Label::new(egui::RichText::new(&site.operation_name).small()).truncate())
                .on_hover_text(&site.path_name);
            ui.add(
                egui::Label::new(egui::RichText::new(&site.block).monospace().small()).truncate(),
            )
            .on_hover_text(&site.block);
        }
        if ui
            .small_button(tr(lang, "Pokaż w symulacji", "Show in simulation"))
            .on_hover_text(tr(
                lang,
                "Przechodzi do zakładki Symulacja i NC i ustawia kursor dokładnie w miejscu kolizji.",
                "Jumps to Simulation & NC and seeks directly to the collision point.",
            ))
            .clicked()
        {
            self.focus_verified_contact();
        }
    }

    pub(super) fn draw_contact_marker(&self, painter: &egui::Painter, rect: egui::Rect) {
        let Some(contact) = self.verified_contact.as_ref() else {
            return;
        };
        if matches!(contact.target, ContactTarget::Machine { .. })
            && !self.contact_is_focused(contact)
        {
            return;
        }
        let Some(location) = contact.location else {
            return;
        };
        let Some(screen) = self
            .camera
            .project_to_screen(location.cast::<f32>().into(), rect)
            .filter(|screen| rect.contains(*screen))
        else {
            return;
        };
        let color = contact.color();
        painter.circle_filled(screen, 10.0, theme::BG_PANEL);
        painter.circle_stroke(screen, 8.5, (2.0, color));
        painter.circle_filled(screen, 2.7, color);
        if let Some(label) = self.contact_label(contact) {
            let caption =
                painter.layout_no_wrap(label, egui::FontId::proportional(11.), theme::TEXT_PRIMARY);
            let rect = egui::Rect::from_center_size(
                screen - egui::vec2(0., 22.),
                caption.size() + egui::vec2(12., 6.),
            );
            painter.rect_filled(rect, 4., theme::BG_PANEL);
            painter.galley(rect.min + egui::vec2(6., 3.), caption, theme::TEXT_PRIMARY);
        }
    }

    fn contact_label(&self, contact: &VerifiedContact) -> Option<String> {
        let name = match contact.target {
            ContactTarget::Fixture(i) => self.job.fixtures.get(i)?.name.clone(),
            ContactTarget::Machine { body, other, .. } => {
                let bodies = &self.job.machine.geometry.bodies;
                let name = &bodies.get(body)?.solid.name;
                if let Some(other) = other.and_then(|i| bodies.get(i)) {
                    format!("{} ↔ {name}", other.solid.name)
                } else {
                    name.clone()
                }
            }
            _ => return None,
        };
        (!name.trim().is_empty()).then_some(name)
    }

    pub(super) fn focused_machine_contact(&self) -> Option<([f64; 2], [Option<usize>; 2])> {
        let contact = self.verified_contact.as_ref()?;
        if !self.contact_is_focused(contact) {
            return None;
        }
        match contact.target {
            ContactTarget::Machine {
                body,
                other,
                angles_deg,
            } => Some((angles_deg, [Some(body), other])),
            _ => None,
        }
    }

    fn contact_is_focused(&self, contact: &VerifiedContact) -> bool {
        self.active_tab == AppTab::Simulate
            && !self.sim_playing
            && contact.focus.is_some_and(|(op, progress)| {
                self.selected_op == Some(op) && self.sim_progress == progress
            })
    }

    pub(super) fn focused_nc_row(&self, current: usize) -> Option<(usize, egui::Color32)> {
        let contact = self.verified_contact.as_ref()?;
        if !self.contact_is_focused(contact) {
            return None;
        }
        let block = &contact.site.as_ref()?.block;
        let anchor = self
            .sim_gcode
            .iter()
            .position(|(_, point)| *point == Some(current))?;
        let (row, _) = self
            .sim_gcode
            .iter()
            .enumerate()
            .filter(|(_, (line, _))| line.lines().any(|line| line.trim() == block))
            .min_by_key(|(index, _)| (*index).abs_diff(anchor))?;
        Some((row, contact.color()))
    }

    pub(super) fn focus_verified_contact(&mut self) {
        let Some(contact) = self.verified_contact.as_ref() else {
            return;
        };
        let location = contact.location.map(Point3::cast::<f32>);
        let fixture = contact.fixture_index().is_some();
        let machine = matches!(contact.target, ContactTarget::Machine { .. });
        let show_tool = !machine || contact.part.is_some();
        let target = contact.site.as_ref().and_then(|site| {
            let index = self
                .job
                .operations
                .iter()
                .position(|op| op.enabled && op.id == site.operation_id)?;
            let paths = self.toolpaths.get(index)?;
            let path = paths.get(site.path_index)?;
            let point = site.point_index.unwrap_or(0);
            if point >= path.points.len() {
                return None;
            }
            let offset = paths[..site.path_index]
                .iter()
                .map(|p| p.points.len())
                .sum::<usize>();
            let last = paths
                .iter()
                .map(|p| p.points.len())
                .sum::<usize>()
                .saturating_sub(1);
            let exact = (offset + point) as f64 / last.max(1) as f64;
            let progress = exact as f32;
            // A rounded-down seek could still display the previous toolpath.
            let progress = if f64::from(progress) < exact {
                progress.next_up()
            } else {
                progress
            };
            Some((index, progress, path.points[point].position.cast::<f32>()))
        });
        if fixture {
            self.show_fixtures = true;
        }
        if machine {
            self.show_machine_bodies = true;
        }
        self.switch_workflow_tab(AppTab::Simulate);
        self.sim_playing = false;
        self.sim_show_tool = show_tool;
        if let Some((index, progress, _)) = target {
            if self.selected_op != Some(index) {
                self.selected_op = Some(index);
                self.reset_playback();
                self.update_sim_gcode();
                self.update_sim_viewport();
            }
            self.sim_progress = progress;
            self.sim_playback_progress = f64::from(progress);
            if let Some(contact) = &mut self.verified_contact {
                contact.focus = Some((index, progress));
                contact.scroll_to_block = true;
            }
        }
        if let Some(location) = location.or_else(|| target.map(|(_, _, point)| point)) {
            let radius = Vector3::repeat(8.);
            self.camera
                .focus_on_aabb((location - radius).into(), (location + radius).into());
        }
    }
}

fn contact_kind(rapid: bool) -> FixtureContactKind {
    if rapid {
        FixtureContactKind::RapidEnvelope
    } else {
        FixtureContactKind::Feed
    }
}
