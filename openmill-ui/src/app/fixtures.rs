use eframe::egui::{self, Color32};
use openmill_core::{Fixture, FixtureShape};

use super::{
    theme::{
        card_frame, setting_label_with_tier, should_show_setting, tier_badge, tr, UiMode,
        ACCENT_DANGER, ACCENT_YELLOW, INK_DARK,
    },
    tooltips::tip_for,
    AppTab, OpenMillApp, StockUnits,
};

pub(super) const FIXTURE_HIGHLIGHT: Color32 = ACCENT_YELLOW;

impl OpenMillApp {
    pub(super) fn ui_fixtures_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        if self
            .selected_fixture
            .is_none_or(|i| i >= self.job.fixtures.len())
        {
            self.selected_fixture = (!self.job.fixtures.is_empty()).then_some(0);
            self.placing_fixture = false;
        }
        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.strong(tr(lang, "Mocowania", "Fixtures"))
                    .on_hover_text(tip_for("fixture_add", lang));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button(tr(lang, "+ Walec", "+ Cylinder"))
                        .on_hover_text(tip_for("fixture_add", lang))
                        .clicked()
                    {
                        self.add_fixture(true);
                    }
                    if ui
                        .small_button(tr(lang, "+ Blok", "+ Block"))
                        .on_hover_text(tip_for("fixture_add", lang))
                        .clicked()
                    {
                        self.add_fixture(false);
                    }
                });
            });

            let Some(mut index) = self.selected_fixture else {
                ui.weak(tr(
                    lang,
                    "Dodaj bryłę odpowiadającą zaciskowi lub podporze.",
                    "Add a block or cylinder to model a clamp or support.",
                ));
                return;
            };
            ui.add_space(6.);
            if self.job.fixtures.len() > 1 {
                egui::ComboBox::from_id_salt("fixture_selection")
                    .width(ui.available_width())
                    .selected_text(fixture_name(&self.job.fixtures[index], index))
                    .show_ui(ui, |ui| {
                        for (i, fixture) in self.job.fixtures.iter().enumerate() {
                            ui.selectable_value(&mut index, i, fixture_name(fixture, i));
                        }
                    });
            }
            if self.selected_fixture != Some(index) {
                self.selected_fixture = Some(index);
                self.placing_fixture = false;
            }

            let stock = self.fixture_stock_bounds();
            let has_paths = self.toolpaths.iter().flatten().any(|path| !path.is_empty());
            let fixture = &mut self.job.fixtures[index];
            let mut focus = false;
            let mut remove = false;
            ui.push_id(("fixture", &self.job.document_id, index), |ui| {
                ui.horizontal(|ui| {
                    let kind = match fixture.shape {
                        FixtureShape::Box { .. } => tr(lang, "Blok", "Block"),
                        FixtureShape::Cylinder { .. } => tr(lang, "Walec", "Cylinder"),
                    };
                    ui.label(kind);
                    ui.add(
                        egui::TextEdit::singleline(&mut fixture.name)
                            .desired_width(ui.available_width())
                            .hint_text(tr(lang, "Nazwa mocowania", "Fixture name")),
                    );
                });
                ui.label(tr(lang, "Wymiary", "Dimensions"));
                ui.horizontal_wrapped(|ui| match &mut fixture.shape {
                    FixtureShape::Box { half_extents } => {
                        for (label, half) in ["X", "Y", "Z"].into_iter().zip(half_extents) {
                            let mut full = *half * 2.;
                            if length_field(ui, label, &mut full, self.stock_units, 0.001..=2e9) {
                                *half = full * 0.5;
                            }
                        }
                    }
                    FixtureShape::Cylinder { radius, height } => {
                        let mut diameter = *radius * 2.;
                        if length_field(ui, "Ø", &mut diameter, self.stock_units, 0.001..=2e9) {
                            *radius = diameter * 0.5;
                        }
                        length_field(ui, "Z", height, self.stock_units, 0.001..=1e9);
                    }
                });
                ui.add_space(3.);
                ui.label(tr(
                    lang,
                    "Środek w układzie projektu",
                    "Center in project coordinates",
                ))
                .on_hover_text(tr(
                    lang,
                    "Zmiana zera programu NC nie przesuwa mocowania.",
                    "Changing the NC work zero keeps the fixture in place.",
                ));
                ui.horizontal_wrapped(|ui| {
                    for (label, value) in ["X", "Y", "Z"].into_iter().zip(&mut fixture.position) {
                        length_field(ui, label, value, self.stock_units, -1e12..=1e12);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    setting_label_with_tier(
                        ui,
                        UiMode::Standard,
                        lang,
                        tr(lang, "Obrót wokół Z", "Rotation around Z"),
                        tip_for("fixture_pose_z", lang),
                    );
                    angle_field(ui, "", &mut fixture.rotation_deg[2]);
                });
                if should_show_setting(
                    self.ui_mode,
                    UiMode::Advanced,
                    fixture.rotation_deg[..2] != [0., 0.],
                ) {
                    ui.horizontal_wrapped(|ui| {
                        setting_label_with_tier(
                            ui,
                            UiMode::Advanced,
                            lang,
                            tr(lang, "Pochylenie", "Tilt"),
                            tip_for("fixture_tilt_xy", lang),
                        );
                        for (label, value) in
                            ["X", "Y"].into_iter().zip(&mut fixture.rotation_deg[..2])
                        {
                            angle_field(ui, label, value);
                        }
                    });
                }

                ui.add_space(5.);
                if ui
                    .selectable_label(
                        self.placing_fixture,
                        tr(lang, "Ustaw XY w widoku", "Place XY in view"),
                    )
                    .clicked()
                {
                    self.placing_fixture = !self.placing_fixture;
                    if self.placing_fixture {
                        self.show_fixtures = true;
                        self.camera.view_top();
                        focus = true;
                    }
                }
                if self.placing_fixture {
                    ui.weak(tr(
                        lang,
                        "Kliknij miejsce dla środka. Esc anuluje.",
                        "Click where the center goes. Press Esc to cancel.",
                    ));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            stock.is_some(),
                            egui::Button::new(tr(
                                lang,
                                "Do spodu materiału",
                                "Align to stock base",
                            )),
                        )
                        .clicked()
                    {
                        if let (Some((min, _)), Ok((fixture_min, _))) = (stock, fixture.bounds()) {
                            fixture.position[2] += f64::from(min[2]) - fixture_min[2];
                        }
                    }
                    focus |= ui.small_button(tr(lang, "Pokaż", "Focus")).clicked();
                    remove = ui.small_button(tr(lang, "Usuń", "Remove")).clicked();
                });
                if fixture.validate().is_err() {
                    ui.colored_label(
                        ACCENT_DANGER,
                        tr(
                            lang,
                            "Sprawdź położenie i wymiary mocowania.",
                            "Check the fixture position and dimensions.",
                        ),
                    );
                }
            });

            if remove {
                self.job.fixtures.remove(index);
                self.selected_fixture =
                    (!self.job.fixtures.is_empty()).then(|| index.min(self.job.fixtures.len() - 1));
                self.placing_fixture = false;
            } else if focus {
                self.show_fixtures = true;
                self.focus_fixture(index);
            }
            if ui
                .add_enabled(
                    has_paths && !self.job.fixtures.is_empty(),
                    egui::Button::new(tr(lang, "Sprawdź przejazdy", "Check tool movements")),
                )
                .on_disabled_hover_text(tr(
                    lang,
                    "Najpierw wygeneruj ścieżki w obrabianiu CAM.",
                    "Generate toolpaths in CAM first.",
                ))
                .clicked()
            {
                self.action_verify();
                self.show_log_drawer = true;
            }
            self.show_verified_contact(ui);
        });
    }

    fn fixture_stock_bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        self.viewport
            .as_ref()
            .and_then(|viewport| viewport.stock_bounds)
            .or_else(|| {
                self.model
                    .as_ref()
                    .map(|model| model.stock_aabb())
                    .or_else(|| {
                        crate::generate::blank_stock_model(&self.job.stock)
                            .map(|model| model.stock_aabb())
                    })
                    .map(|bounds| (bounds.mins.into(), bounds.maxs.into()))
            })
    }

    fn add_fixture(&mut self, cylinder: bool) {
        let title = if cylinder {
            tr(self.lang, "Walec", "Cylinder")
        } else {
            tr(self.lang, "Blok", "Block")
        };
        let mut number = 1;
        let name = loop {
            let name = format!("{title} {number}");
            if !self.job.fixtures.iter().any(|fixture| fixture.name == name) {
                break name;
            }
            number += 1;
        };
        let mut fixture = if cylinder {
            Fixture::new_cylinder(name, 7., 16., [0.; 3])
        } else {
            Fixture::new_box(name, [6., 12., 8.], [0.; 3])
        };
        let stock = self.fixture_stock_bounds().unwrap_or(([0.; 3], [0.; 3]));
        position_beside_stock(&mut fixture, stock, &self.job.fixtures);
        let index = self.job.fixtures.len();
        self.job.fixtures.push(fixture);
        self.selected_fixture = Some(index);
        self.show_fixtures = true;
        self.placing_fixture = false;
        self.focus_fixture(index);
    }

    pub(super) fn run_fixture_editor_smoke(
        &mut self,
        output: &std::path::Path,
    ) -> anyhow::Result<()> {
        use anyhow::{ensure, Context};

        ensure!(
            self.job.fixtures.is_empty(),
            "Fixture editor smoke needs an empty fixture list"
        );
        let cut = self
            .toolpaths
            .iter()
            .flatten()
            .flat_map(|path| &path.points)
            .find(|point| point.move_type.is_cutting())
            .context("Fixture editor smoke needs a cutting move")?
            .position;
        self.switch_workflow_tab(AppTab::Setup);
        self.add_fixture(false);
        let original = self.job.fixtures[0].position;
        self.history.reset(&self.job);
        self.placing_fixture = true;
        self.camera.view_top();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 700.));
        let target = [cut.x as f32, cut.y as f32, original[2] as f32];
        let click = self
            .camera
            .project_to_screen(target, rect)
            .context("Cutting move is outside the fixture placement view")?;
        self.position_fixture_in_view(click, rect);
        let moved = self.job.fixtures[0].position;
        ensure!(
            !self.placing_fixture
                && (moved[0] - cut.x).abs() < 0.01
                && (moved[1] - cut.y).abs() < 0.01
                && moved[2] == original[2],
            "Fixture placement did not preserve Z and reach the clicked XY"
        );
        ensure!(!self.paths_are_stale() && self.verify_immediately()
            && self.log.last().is_some_and(|entry| entry.contains(&self.job.fixtures[0].name)),
            "Moving a fixture onto the toolpath must report that fixture without invalidating the paths");
        self.step_history(false);
        ensure!(
            self.job.fixtures[0].position == original,
            "Undo did not restore the fixture's original pose"
        );
        self.step_history(true);
        ensure!(
            self.job.fixtures[0].position == moved,
            "Redo did not restore the edited fixture"
        );
        self.step_history(false);
        self.add_fixture(true);
        self.job.fixtures[1].rotation_deg[0] = 15.;
        ensure!(
            !self.paths_are_stale() && !self.verify_immediately(),
            "Clear fixtures failed verification after editing"
        );

        self.camera.view_iso();
        self.focus_fixture(1);
        let bundle = output.join("fixture-setup.omp");
        crate::bundle::save_bundle(&bundle, &self.job, self.imported_model.as_ref())?;
        ensure!(
            crate::bundle::load_bundle(&bundle)?.job.fixtures == self.job.fixtures,
            "Fixture shapes and poses changed during the bundle round trip"
        );
        self.autosave.mark_saved(&self.job);
        Ok(())
    }

    fn focus_fixture(&mut self, index: usize) {
        if let Ok((fixture_min, fixture_max)) = self.job.fixtures[index].bounds() {
            let bounds = (fixture_min.map(|x| x as f32), fixture_max.map(|x| x as f32));
            let (min, max) = union_bounds(self.fixture_stock_bounds(), bounds);
            self.camera.focus_on_aabb(min, max);
        }
    }

    pub(super) fn position_fixture_in_view(&mut self, click: egui::Pos2, rect: egui::Rect) {
        let Some(fixture) = self
            .selected_fixture
            .and_then(|i| self.job.fixtures.get_mut(i))
        else {
            self.placing_fixture = false;
            return;
        };
        let (origin, direction) = self.camera.ray_from_screen(
            click.x - rect.left(),
            click.y - rect.top(),
            rect.width(),
            rect.height(),
        );
        if let Some([x, y]) =
            intersect_xy_plane(origin.cast(), direction.cast(), fixture.position[2])
        {
            fixture.position[..2].copy_from_slice(&[x, y]);
            self.placing_fixture = false;
        }
    }

    pub(super) fn draw_selected_fixture_label(&self, painter: &egui::Painter, rect: egui::Rect) {
        if self.active_tab != AppTab::Setup || !self.show_fixtures {
            return;
        }
        let Some((index, fixture)) = self
            .selected_fixture
            .and_then(|i| self.job.fixtures.get(i).map(|fixture| (i, fixture)))
        else {
            return;
        };
        let Ok((_, max)) = fixture.bounds() else {
            return;
        };
        let center = [
            fixture.position[0] as f32,
            fixture.position[1] as f32,
            max[2] as f32,
        ];
        let Some(point) = self.camera.project_to_screen(center, rect) else {
            return;
        };
        let name = painter.layout_no_wrap(
            fixture_name(fixture, index),
            egui::FontId::proportional(11.),
            INK_DARK,
        );
        let size = name.size() + egui::vec2(12., 6.);
        let caption = egui::Rect::from_center_size(point - egui::vec2(0., 12.), size);
        painter.rect_filled(caption, 4., FIXTURE_HIGHLIGHT);
        painter.galley(caption.min + egui::vec2(6., 3.), name, INK_DARK);
    }

    pub(super) fn include_fixture_bounds(
        &self,
        mut bounds: Option<([f32; 3], [f32; 3])>,
    ) -> Option<([f32; 3], [f32; 3])> {
        if self.show_fixtures {
            for fixture in &self.job.fixtures {
                if let Ok((min, max)) = fixture.bounds() {
                    bounds = Some(union_bounds(
                        bounds,
                        (min.map(|v| v as f32), max.map(|v| v as f32)),
                    ));
                }
            }
        }
        bounds
    }
}

fn fixture_name(fixture: &Fixture, index: usize) -> String {
    if fixture.name.trim().is_empty() {
        format!("#{}", index + 1)
    } else {
        fixture.name.clone()
    }
}

pub(super) fn length_field(
    ui: &mut egui::Ui,
    label: &str,
    millimetres: &mut f64,
    units: StockUnits,
    range: std::ops::RangeInclusive<f64>,
) -> bool {
    let scale = units.to_mm();
    let mut value = *millimetres / scale;
    let response = ui.add(
        egui::DragValue::new(&mut value)
            .prefix(format!("{label} "))
            .suffix(units.suffix())
            .speed(0.1 / scale)
            .max_decimals(if units == StockUnits::Inch { 4 } else { 3 })
            .clamp_existing_to_range(false)
            .range(*range.start() / scale..=*range.end() / scale),
    );
    if response.changed() && value.is_finite() {
        *millimetres = value * scale;
        return true;
    }
    false
}

pub(super) fn angle_field(ui: &mut egui::Ui, label: &str, angle: &mut f64) {
    ui.add(
        egui::DragValue::new(angle)
            .prefix(if label.is_empty() {
                String::new()
            } else {
                format!("{label} ")
            })
            .suffix("°")
            .speed(0.5)
            .clamp_existing_to_range(false)
            .range(-360.0..=360.0),
    );
}

fn position_beside_stock(
    fixture: &mut Fixture,
    (stock_min, stock_max): ([f32; 3], [f32; 3]),
    others: &[Fixture],
) {
    let (min, max) = fixture
        .bounds()
        .expect("Default fixture dimensions are valid");
    let y = f64::from(stock_min[1] + stock_max[1]) * 0.5;
    let far_x = others
        .iter()
        .filter_map(|other| other.bounds().ok())
        .filter(|(other_min, other_max)| other_min[1] < y + max[1] && other_max[1] > y + min[1])
        .map(|(_, other_max)| other_max[0])
        .fold(f64::from(stock_max[0]), f64::max);
    fixture.position = [far_x - min[0] + 1., y, f64::from(stock_min[2]) - min[2]];
}

fn intersect_xy_plane(
    origin: nalgebra::Point3<f64>,
    direction: nalgebra::Vector3<f64>,
    z: f64,
) -> Option<[f64; 2]> {
    if direction.z.abs() < 1e-6 {
        return None;
    }
    let distance = (z - origin.z) / direction.z;
    let point = origin + direction * distance;
    (distance >= 0.
        && [point.x, point.y]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1e12))
    .then_some([point.x, point.y])
}

fn union_bounds(
    previous: Option<([f32; 3], [f32; 3])>,
    (min, max): ([f32; 3], [f32; 3]),
) -> ([f32; 3], [f32; 3]) {
    previous.map_or((min, max), |(prior_min, prior_max)| {
        (
            std::array::from_fn(|i| min[i].min(prior_min[i])),
            std::array::from_fn(|i| max[i].max(prior_max[i])),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::{Point3, Vector3};

    #[test]
    fn new_fixtures_are_outside_stock_and_aligned_to_its_bottom() {
        let stock = ([-30., -20., -6.], [30., 20., 0.]);
        let mut block = Fixture::new_box("Block", [6., 12., 8.], [0.; 3]);
        position_beside_stock(&mut block, stock, &[]);
        let (min, max) = block.bounds().unwrap();
        assert_eq!(min, [31., -12., -6.]);
        let mut cylinder = Fixture::new_cylinder("Pin", 7., 16., [0.; 3]);
        position_beside_stock(&mut cylinder, stock, &[block]);
        let (min, _) = cylinder.bounds().unwrap();
        assert_eq!(min, [max[0] + 1., -7., -6.]);
    }

    #[test]
    fn placement_uses_the_fixture_plane_and_refuses_a_parallel_ray() {
        let origin = Point3::new(1., 2., 10.);
        assert_eq!(
            intersect_xy_plane(origin, Vector3::new(1., 0., -1.), 4.),
            Some([7., 2.])
        );
        assert_eq!(intersect_xy_plane(origin, Vector3::x(), 4.), None);
        assert_eq!(intersect_xy_plane(origin, Vector3::z(), 4.), None);
    }
}
