use super::{
    fixtures::{angle_field, length_field},
    theme::{setting_label_with_tier, tr, Lang, UiMode, ACCENT_DANGER},
    tooltips::tip_for,
    StockUnits,
};
use eframe::egui;
use openmill_core::{Fixture, FixtureShape, MachineBody, MachineGeometry, MachineMount};

pub(super) fn edit_geometry(
    ui: &mut egui::Ui,
    geometry: &mut MachineGeometry,
    units: StockUnits,
    lang: Lang,
) -> bool {
    setting_label_with_tier(
        ui,
        UiMode::Expert,
        lang,
        tr(lang, "Bryły kolizyjne maszyny", "Machine collision bodies"),
        tip_for("machine_geometry_bodies", lang),
    );
    let added = ui
        .horizontal_wrapped(|ui| {
            let block = ui
                .small_button(tr(lang, "+ Blok", "+ Block"))
                .on_hover_text(tr(
                    lang,
                    "Dodaje prostopadłościenną bryłę kolizyjną maszyny.",
                    "Adds a box collision body to the machine model.",
                ))
                .clicked();
            let cylinder = ui
                .small_button(tr(lang, "+ Walec", "+ Cylinder"))
                .on_hover_text(tr(
                    lang,
                    "Dodaje walcową bryłę kolizyjną maszyny (np. wrzeciono lub stół obrotowy).",
                    "Adds a cylindrical collision body to the machine model.",
                ))
                .clicked();
            if block || cylinder {
                let label = if block {
                    tr(lang, "Blok", "Block")
                } else {
                    tr(lang, "Walec", "Cylinder")
                };
                let name = next_body_name(&geometry.bodies, label);
                let solid = if block {
                    Fixture::new_box(name, [15.; 3], [0.; 3])
                } else {
                    Fixture::new_cylinder(name, 15., 30., [0.; 3])
                };
                geometry.bodies.push(MachineBody {
                    mount: MachineMount::Fixed,
                    solid,
                    check_tool: true,
                    check_workpiece: false,
                });
            }
            block || cylinder
        })
        .inner;
    if geometry.bodies.is_empty() {
        return false;
    }

    ui.small(tr(lang,
        "Położenie środka bryły względem punktu obrotu, przy A=C=0°. Zaznacz pary brył, których kontakt ma zatrzymać eksport.",
        "Body center relative to the pivot at A=C=0°. Select body pairs whose contact should block export.",
    ));
    let mut remove = None;
    let newest = geometry.bodies.len() - 1;
    for (index, body) in geometry.bodies.iter_mut().enumerate() {
        let title = format!("{} · {}", body.solid.name, mount_name(lang, body.mount));
        egui::CollapsingHeader::new(title)
            .id_salt(("machine_body", index))
            .default_open(added && index == newest)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut body.solid.name);
                    if ui.small_button(tr(lang, "Usuń", "Remove")).clicked() {
                        remove = Some(index);
                    }
                });
                egui::ComboBox::from_id_salt(("machine_mount", index))
                    .selected_text(mount_name(lang, body.mount))
                    .show_ui(ui, |ui| {
                        for mount in [
                            MachineMount::Fixed,
                            MachineMount::Tilt,
                            MachineMount::RotaryTable,
                            MachineMount::SpindleHead,
                        ] {
                            ui.selectable_value(&mut body.mount, mount, mount_name(lang, mount));
                        }
                    });
                ui.checkbox(
                    &mut body.check_tool,
                    tr(
                        lang,
                        "Sprawdzaj kontakt z narzędziem i oprawką",
                        "Check tool and holder contact",
                    ),
                )
                .on_hover_text(tr(
                    lang,
                    "Blokuje eksport NC przy kolizji freza, chwytu lub oprawki z tą bryłą.",
                    "Blocks NC export if the cutter, shank, or holder touches this body.",
                ));
                ui.checkbox(
                    &mut body.check_workpiece,
                    tr(
                        lang,
                        "Sprawdzaj kontakt z półfabrykatem i mocowaniami",
                        "Check stock and fixture contact",
                    ),
                )
                .on_hover_text(tr(
                    lang,
                    "Sprawdza, czy ruchoma bryła maszyny nie uderza w materiał lub mocowania.",
                    "Checks whether this machine body collides with stock or fixtures.",
                ));
                ui.label(tr(lang, "Wymiary", "Dimensions"));
                ui.horizontal_wrapped(|ui| match &mut body.solid.shape {
                    FixtureShape::Box { half_extents } => {
                        for (axis, half) in ["X", "Y", "Z"].into_iter().zip(half_extents) {
                            let mut size = *half * 2.;
                            if length_field(ui, axis, &mut size, units, 0.001..=2e9) {
                                *half = size * 0.5;
                            }
                        }
                    }
                    FixtureShape::Cylinder { radius, height } => {
                        let mut diameter = *radius * 2.;
                        if length_field(ui, "Ø", &mut diameter, units, 0.001..=2e9) {
                            *radius = diameter * 0.5;
                        }
                        length_field(ui, "Z", height, units, 0.001..=1e9);
                    }
                });
                let pos_label = if body.mount == MachineMount::SpindleHead {
                    tr(
                        lang,
                        "Środek względem końcówki narzędzia",
                        "Center relative to tool tip",
                    )
                } else {
                    tr(
                        lang,
                        "Środek względem punktu obrotu",
                        "Center relative to pivot",
                    )
                };
                ui.label(pos_label);
                ui.horizontal_wrapped(|ui| {
                    for (axis, value) in ["X", "Y", "Z"].into_iter().zip(&mut body.solid.position) {
                        length_field(ui, axis, value, units, -1e12..=1e12);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(lang, "Obrót", "Rotation"));
                    for (axis, value) in ["X", "Y", "Z"]
                        .into_iter()
                        .zip(&mut body.solid.rotation_deg)
                    {
                        angle_field(ui, axis, value);
                    }
                });
            });
    }
    if let Some(index) = remove {
        geometry.remove(index);
    }
    if geometry.bodies.len() > 1 {
        ui.collapsing(tr(lang, "Pary do kontroli", "Collision pairs"), |ui| {
            for (index, body) in geometry.bodies.iter().enumerate() {
                for (other, second) in geometry.bodies.iter().enumerate().skip(index + 1) {
                    let pair = [index, other];
                    let reverse = [other, index];
                    let mut enabled =
                        geometry.pairs.contains(&pair) || geometry.pairs.contains(&reverse);
                    if ui
                        .checkbox(
                            &mut enabled,
                            format!("{} ↔ {}", body.solid.name, second.solid.name),
                        )
                        .changed()
                    {
                        if enabled {
                            geometry.pairs.push(pair);
                        } else {
                            geometry
                                .pairs
                                .retain(|entry| *entry != pair && *entry != reverse);
                        }
                    }
                }
            }
        });
    }
    if let Err(error) = geometry.validate() {
        ui.colored_label(ACCENT_DANGER, error.to_string());
    }
    added
}

fn next_body_name(bodies: &[MachineBody], label: &str) -> String {
    (1..)
        .map(|index| format!("{label} {index}"))
        .find(|name| !bodies.iter().any(|body| &body.solid.name == name))
        .expect("finitely many machine bodies")
}

fn mount_name(lang: Lang, mount: MachineMount) -> &'static str {
    match mount {
        MachineMount::Fixed => tr(lang, "Korpus nieruchomy", "Fixed frame"),
        MachineMount::Tilt => tr(lang, "Kołyska A", "A cradle"),
        MachineMount::RotaryTable => tr(lang, "Stół A/C", "A/C table"),
        MachineMount::SpindleHead => tr(lang, "Głowica wrzeciona (XYZ)", "Spindle head (XYZ)"),
    }
}
