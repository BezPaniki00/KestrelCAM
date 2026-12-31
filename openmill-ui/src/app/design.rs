//! Native 2D vector editor and bitmap tracing. Geometry belongs to Job; only
//! selection, canvas position and unfinished input are transient UI state.
use super::{
    theme::{should_show_setting, tier_badge, tr, UiMode},
    tooltips::tip_for,
    *,
};
mod bitmap_trace;
mod envelope;
mod drawing;
mod objects;
mod trim;
mod transform;
mod lettering;
mod plates;
mod measure;
mod manip;
mod nodes;
mod annotations;
#[cfg(test)]
mod interaction_tests;
mod snap;
use openmill_core::geometry2d::{
    align_entities, apply_polygon_corner_relief, array_circular_group, array_rectangular,
    distribute_entities, mirror_entity,
    trace::TraceOptions,
    Affine2, AlignMode, BooleanOp, CornerReliefKind, Curve2, DistributeAxis, MirrorAxis, Path2,
    Point2, VectorLayer,
};
use openmill_core::{
    apply_nesting_to_entities, nest_entities_on_sheets, CombineMode, NestingSettings,
    ReliefComponent, ReliefProfile, ReliefSource,
};
use openmill_core::import::vectors::{import_vector_file, VectorImportOptions};

pub(super) struct DesignState {
    pub(super) selected: Vec<String>,
    layer: String,
    pan: egui::Vec2,
    box_start: Option<egui::Pos2>,
    zoom: f64,
    pub(super) fit: bool,
    pub(super) edit_nodes: bool,
    node_drag: nodes::NodeDrag,
    inspection: Option<(String, Option<Point2>)>,
    snap_nodes: bool,
    snap_edges: bool,
    snap_grid: bool,
    show_guides: bool,
    guide_vertical: bool,
    guide_mm: f64,
    show_dimensions: bool,
    pub(super) measure: Option<measure::Measure>,
    measure_inches: bool,
    size: [f64; 2],
    envelope: [Point2;4],
    offset: f64,
    strokes: trim::StrokeTools,
    transform_input: transform::TransformInput,
    manip: manip::Manip2DState,
    simplify_tolerance: f64,
    pub(super) drawing: Option<Vec<Point2>>,
    draft: drawing::DrawingTools,
    clipboard: objects::ObjectClipboard,
    source_image: Option<String>,
    picture_underlay: bool,
    pub(super) loaded_trace_entity: Option<String>,
    trace: TraceOptions,
    error: Option<String>,
    import_options: VectorImportOptions,
    relief_kind: CornerReliefKind,
    relief_radius: f64,
    array_cols: usize,
    array_rows: usize,
    array_dx: f64,
    array_dy: f64,
    circ_count: usize,
    circ_center: [f64; 2],
    circ_angle_deg: f64,
    circ_rotate: bool,
    lettering: lettering::Lettering,
    plates: plates::Plates,
    relief_kind_idx: usize,
    relief_height_mm: f64,
    relief_base_mm: f64,
    relief_angle_deg: f64,
    relief_slice_thickness_mm: f64,
    inlay_male: bool,
    nest_sheet_w: f64,
    nest_sheet_h: f64,
    nest_margin: f64,
    nest_clearance: f64,
    nest_allow_rotate: bool,
    flip_axis: openmill_core::FlipAxis,
    dowel_diameter_mm: f64,
    color_trace_count: usize,
    color_trace_ignore_bg: bool,
    clipart_width_mm: f64,
    trace_preview: bitmap_trace::TracePreview,
}
impl Default for DesignState {
    fn default() -> Self {
        Self {
            selected: vec![],
            layer: "default".into(),
            pan: egui::Vec2::ZERO,
            box_start: None,
            zoom: 10.,
            fit: true,
            edit_nodes: false,
            node_drag: Default::default(),
            inspection: None,
            snap_nodes: true,
            snap_edges: false,
            snap_grid: false,
            show_guides: true,
            guide_vertical: true,
            guide_mm: 0.,
            show_dimensions: true,
            measure: None,
            measure_inches: false,
            size: [20., 10.],
            envelope: [[0.;2];4],
            offset: 1.,
            strokes: Default::default(),
            transform_input: Default::default(),
            manip: Default::default(),
            simplify_tolerance: 0.02,
            drawing: None,
            draft: Default::default(),
            clipboard: Default::default(),
            source_image: None,
            picture_underlay: false,
            loaded_trace_entity: None,
            trace: TraceOptions::default(),
            error: None,
            import_options: Default::default(),
            relief_kind: CornerReliefKind::Fillet,
            relief_radius: 1.5,
            array_cols: 2,
            array_rows: 2,
            array_dx: 25.0,
            array_dy: 25.0,
            circ_count: 4,
            circ_center: [0.0, 0.0],
            circ_angle_deg: 360.0,
            circ_rotate: true,
            lettering: Default::default(),
            plates: Default::default(),
            relief_kind_idx: 1,
            relief_height_mm: 6.0,
            relief_base_mm: 2.0,
            relief_angle_deg: 60.0,
            relief_slice_thickness_mm: 5.0,
            inlay_male: false,
            nest_sheet_w: 600.0,
            nest_sheet_h: 400.0,
            nest_margin: 5.0,
            nest_clearance: 4.0,
            nest_allow_rotate: true,
            flip_axis: openmill_core::FlipAxis::FlipAroundX,
            dowel_diameter_mm: 6.0,
            color_trace_count: 4,
            color_trace_ignore_bg: true,
            clipart_width_mm: 50.0,
            trace_preview: Default::default(),
        }
    }
}
fn contour_strokes(selected: bool, color: Option<egui::Color32>) -> (Option<egui::Stroke>, egui::Stroke) {
    let yellow = super::theme::ACCENT_YELLOW;
    match (selected, color) {
        (true, Some(rgb)) => (Some(egui::Stroke::new(4.2_f32, yellow)), egui::Stroke::new(2.2_f32, rgb)),
        (true, None) => (None, egui::Stroke::new(2.2_f32, yellow)),
        (false, rgb) => (None, egui::Stroke::new(1.3_f32, rgb.unwrap_or(super::theme::ACCENT_ORANGE_HOVER))),
    }
}

impl OpenMillApp {
    pub(super) fn show_design_tab(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed:true, .. }))) {
            self.design.inspection = None;
        }
        if self.design.selected.len() == 1
            && self.design.loaded_trace_entity.as_ref() != self.design.selected.first()
        {
            if let Some(entity) = self
                .job
                .vectors
                .entities
                .iter()
                .find(|e| e.id == self.design.selected[0])
            {
                if let Some(source) = &entity.source_image_id {
                    self.design.source_image = Some(source.clone());
                    self.design.trace = entity.source_trace.clone().unwrap_or_default();
                    self.design.loaded_trace_entity = Some(entity.id.clone());
                }
            }
        }
        if !self
            .job
            .vectors
            .layers
            .iter()
            .any(|layer| layer.id == self.design.layer)
        {
            self.design.layer = self
                .job
                .vectors
                .layers
                .first()
                .map(|l| l.id.clone())
                .unwrap_or_else(|| "default".into());
        }
        self.design
            .selected
            .retain(|id| self.job.vectors.entities.iter().any(|e| &e.id == id));
        egui::SidePanel::left("design_controls")
            .default_width(290.)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.design_controls(ui));
            });
        let lang = self.lang;
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::Frame::none()
                .fill(theme::BG_CARD)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .rounding(egui::Rounding::same(7.0))
                .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(tr(lang, "Dopasuj", "Fit"))
                            .on_hover_text(tr(lang, "Dopasuj widok do rysunku (F)", "Fit view to drawing (F)"))
                            .clicked()
                        {
                            self.design.fit = true;
                        }
                        ui.separator();
                        if ui.button(tr(lang, "Wszystko", "All"))
                            .on_hover_text(tr(lang, "Zaznacz wszystkie widoczne obiekty (Ctrl+A)", "Select all visible objects (Ctrl+A)"))
                            .clicked()
                        {
                            self.design.selected = self
                                .job
                                .vectors
                                .entities
                                .iter()
                                .filter(|entity| {
                                    self.job
                                        .vectors
                                        .layers
                                        .iter()
                                        .any(|layer| layer.id == entity.layer_id && layer.visible)
                                })
                                .map(|e| e.id.clone())
                                .collect();
                        }
                        ui.menu_button(tr(lang,"Wybierz","Select"),|ui| {
                            for (mode,pl,en) in [(0,"Z otwartymi konturami","With open paths"),(1,"Tylko zamknięte","Closed only"),(2,"Bieżąca warstwa","Current layer")] {
                                if ui.button(tr(lang,pl,en)).clicked() {
                                    let vectors = &self.job.vectors;
                                    self.design.selected = vectors.entities.iter().filter(|e| {
                                        vectors.layers.iter().any(|l| l.id == e.layer_id && l.visible)
                                            && match mode {
                                                0 => e.paths.iter().any(|p| !p.closed),
                                                1 => e.paths.iter().all(|p| p.closed),
                                                _ => e.layer_id == self.design.layer,
                                            }
                                    }).map(|e|e.id.clone()).collect();
                                    ui.close_menu();
                                }
                            }
                        });
                        if ui.button(tr(lang, "Wyczyść", "Clear"))
                            .on_hover_text(tr(lang, "Odznacz wszystkie obiekty (Ctrl+Shift+A)", "Clear selection (Ctrl+Shift+A)"))
                            .clicked()
                        {
                            self.design.selected.clear();
                        }
                        ui.separator();
                        if !self.design.selected.is_empty() {
                            ui.toggle_value(&mut self.design.edit_nodes, tr(lang, "Węzły", "Nodes"))
                                .on_hover_text(tr(lang,"Przeciągnij węzeł lub uchwyt. Prawy przycisk otwiera operacje na węźle.", "Drag a node or handle. Right-click a node for more actions."));
                        }
                        let mut measuring = self.design.measure.is_some();
                        if ui.toggle_value(&mut measuring, tr(lang, "Zmierz", "Measure"))
                            .on_hover_text(tr(lang, "Wskaż dwa punkty. Esc kończy pomiar.", "Pick two points. Escape exits.")).changed() {
                            self.design.measure = measuring.then(measure::Measure::default);
                        }
                        if measuring {
                            ui.selectable_value(&mut self.design.measure_inches, false, "mm");
                            ui.selectable_value(&mut self.design.measure_inches, true, "in");
                            self.pin_dimension(ui);
                        }
                        ui.menu_button(tr(lang, "Prowadnice", "Guides"), |ui| self.annotation_controls(ui));
                        ui.menu_button(tr(lang, "Przyciąganie", "Snapping"), |ui| {
                            ui.checkbox(&mut self.design.snap_nodes, tr(lang, "Węzły i końce krzywych", "Nodes and curve endpoints"));
                            ui.checkbox(&mut self.design.snap_edges, tr(lang, "Krawędzie konturów", "Contour edges"))
                                .on_hover_text(tr(lang, "Na łukach obowiązuje tolerancja rysunku.", "Curve accuracy follows the drawing tolerance."));
                            ui.checkbox(&mut self.design.snap_grid, tr(lang, "Siatka widoku", "View grid"));
                            ui.weak(tr(lang, "Przytrzymaj Alt, aby rysować swobodnie.", "Hold Alt to move freely."));
                        });
                        ui.menu_button(tr(lang, "Sterowanie", "Controls"), |ui| {
                            ui.label(tr(lang,"Przeciągnij ramkę wokół obiektów poza trybem edycji węzłów.", "Drag a box around objects with node editing off."));
                            ui.label(tr(lang, "Kółko myszy powiększa widok", "Scroll to zoom"));
                            ui.label(tr(lang, "Środkowy przycisk przesuwa widok", "Drag with the middle button to pan"));
                            ui.label(tr(lang, "Ctrl + klik wybiera wiele obiektów", "Ctrl-click to extend the selection"));
                        });
                    });
                });
            ui.add_space(4.0);
            if let Some(error) = &self.design.error {
                ui.colored_label(egui::Color32::RED, error);
            }
            if let Some((text,point)) = &self.design.inspection {
                ui.colored_label(if point.is_some() {theme::ACCENT_DANGER} else {theme::TEXT_PRIMARY},text);
            }
            if self.design.strokes.trimming {
                ui.weak(tr(lang,"Kliknij fragment pierwszego obiektu między przecięciami z pozostałymi zaznaczonymi. Wynik będzie polilinią. Esc anuluje.",
                    "Click a section of the first object between crossings with other selected objects. The result is a polyline. Escape cancels."));
            }
            self.design_canvas(ui);
        });
    }
    pub(super) fn reset_bitmap_trace(&mut self) {
        self.design.loaded_trace_entity = None;
        self.design.source_image = None;
        self.design.trace_preview = Default::default();
    }
    pub(super) fn design_result(&mut self, result: anyhow::Result<()>) {
        self.design.error = result.err().map(|e| format!("{e:#}"));
    }
    fn active_layer_editable(&self) -> bool {
        self.job.vectors.layers.iter().any(|l| l.id == self.design.layer && l.visible && !l.locked)
    }

    pub(super) fn stock_xy_bounds(&self) -> ([f64; 2], [f64; 2]) {
        match self.job.stock {
            openmill_core::StockDef::FixedBox { width, depth, .. } => {
                ([-width * 0.5, -depth * 0.5], [width * 0.5, depth * 0.5])
            }
            openmill_core::StockDef::Cylinder { diameter, .. } => {
                let r = diameter * 0.5;
                ([-r, -r], [r, r])
            }
            _ => self
                .model
                .as_ref()
                .map(|m| {
                    (
                        [m.aabb.mins.x as f64, m.aabb.mins.y as f64],
                        [m.aabb.maxs.x as f64, m.aabb.maxs.y as f64],
                    )
                })
                .unwrap_or(([-50.0, -50.0], [50.0, 50.0])),
        }
    }

    fn ensure_named_layer(&mut self, name: &str, color: [u8; 3]) -> String {
        if let Some(existing) = self
            .job
            .vectors
            .layers
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(name))
        {
            return existing.id.clone();
        }
        let id = openmill_core::job::new_entity_id();
        self.job.vectors.layers.push(VectorLayer {
            id: id.clone(),
            name: name.to_string(),
            visible: true,
            locked: false,
            color: Some(color),
        });
        id
    }

    pub(super) fn action_flip_selected_back_side(&mut self) -> anyhow::Result<usize> {
        let mut copies: Vec<openmill_core::geometry2d::VectorEntity> = self
            .job
            .vectors
            .entities
            .iter()
            .filter(|e| self.design.selected.contains(&e.id))
            .cloned()
            .collect();
        anyhow::ensure!(
            !copies.is_empty(),
            tr(
                self.lang,
                "Zaznacz obiekty wektorowe do odbicia.",
                "Select vector objects to flip"
            )
        );
        anyhow::ensure!(
            self.job.vectors.entities.len() + copies.len() <= 10_000,
            tr(
                self.lang,
                "Odbicie przekroczyłoby limit 10 000 obiektów.",
                "Flip would exceed the 10,000 object limit"
            )
        );
        let bounds = self.stock_xy_bounds();
        openmill_core::two_sided_flip_entities(&mut copies, self.design.flip_axis, bounds)?;
        let back_layer = self.ensure_named_layer("Back Side", [70, 140, 230]);
        let mut new_ids = Vec::with_capacity(copies.len());
        for mut e in copies {
            e.id = openmill_core::job::new_entity_id();
            e.name = format!("{} (back)", e.name);
            e.layer_id = back_layer.clone();
            e.revision = 0;
            new_ids.push(e.id.clone());
            self.job.vectors.entities.push(e);
        }
        let count = new_ids.len();
        self.design.selected = new_ids;
        self.design.fit = true;
        self.log.push(format!(
            "{} {count}",
            tr(
                self.lang,
                "Utworzono odbite obiekty na warstwie Back Side:",
                "Mirrored objects to Back Side layer:",
            )
        ));
        Ok(count)
    }

    pub(super) fn action_add_registration_dowels(&mut self) -> anyhow::Result<usize> {
        let bounds = self.stock_xy_bounds();
        let cfg = openmill_core::DowelPinConfig {
            diameter_mm: self.design.dowel_diameter_mm,
            margin_mm: (self.design.dowel_diameter_mm * 0.5 + 4.0).max(10.0),
            asymmetric: true,
            axis: self.design.flip_axis,
        };
        let paths = openmill_core::generate_registration_dowels(bounds, &cfg)?;
        let count = paths.len();
        let layer_id = self.ensure_named_layer("Dowels", [245, 185, 38]);
        let entity_id = self
            .job
            .vectors
            .add("Registration Dowels", paths);
        if let Some(e) = self
            .job
            .vectors
            .entities
            .iter_mut()
            .find(|e| e.id == entity_id)
        {
            e.layer_id = layer_id;
        }
        self.design.selected = vec![entity_id];
        self.design.fit = true;
        self.log.push(format!(
            "{} {count} (Ø{:.1} mm)",
            tr(
                self.lang,
                "Dodano kołki bazowe:",
                "Added registration dowels:",
            ),
            cfg.diameter_mm
        ));
        Ok(count)
    }

    pub(super) fn import_cabinet_order_into_design(
        &mut self,
        order: &openmill_core::CabinetOrder,
    ) -> anyhow::Result<(usize, usize)> {
        let panels_layer = self.ensure_named_layer("Cabinet Panels", [220, 140, 40]);
        let bores_layer = self.ensure_named_layer("Cabinet Bores", [74, 158, 255]);
        let grooves_layer = self.ensure_named_layer("Cabinet Grooves", [232, 85, 69]);
        // Validate order geometry via core converter first.
        let mut panel_entities =
            openmill_core::cabinet_order_to_vector_entities(order, &panels_layer)?;

        let mut extra_count = 0usize;
        for panel in &order.panels {
            extra_count += panel.quantity * (panel.bores.len() + panel.grooves.len());
        }
        anyhow::ensure!(
            self.job.vectors.entities.len() + panel_entities.len() + extra_count <= 10_000,
            tr(
                self.lang,
                "Import szafek przekroczyłby limit 10 000 obiektów.",
                "Cabinet import would exceed the 10,000 object limit"
            )
        );

        let mut stroke_count = 0usize;
        let drill_cfg = openmill_core::DrillBankConfig::default();
        let fallback_tool = self
            .job
            .tools
            .first()
            .cloned()
            .unwrap_or_else(|| openmill_core::Tool::flat_end(1, "Drill Ø5", 5.0, 20.0));
        for panel in &order.panels {
            if !panel.bores.is_empty() {
                if let Ok(plan) = openmill_core::plan_drill_bank(
                    &panel.bores,
                    &fallback_tool,
                    &self.job.machine,
                    &drill_cfg,
                ) {
                    stroke_count += plan.strokes.len();
                }
            }
        }

        let mut ids = Vec::with_capacity(panel_entities.len() + extra_count);
        let mut offset_x = 0.0_f64;
        for (panel, mut pe) in order
            .panels
            .iter()
            .flat_map(|p| std::iter::repeat_n(p, p.quantity))
            .zip(panel_entities.drain(..))
        {
            pe.paths = vec![Path2::rectangle(0.0, 0.0, panel.width_mm, panel.height_mm)?];
            pe.transform = Affine2::translate(offset_x, 0.0);
            pe.layer_id = panels_layer.clone();
            ids.push(pe.id.clone());
            self.job.vectors.entities.push(pe);

            for (bi, bore) in panel.bores.iter().enumerate() {
                let r = bore.diameter_mm * 0.5;
                let id = self
                    .job
                    .vectors
                    .add(format!("{} bore {}", panel.name, bi + 1), vec![Path2::ellipse([bore.x_mm, bore.y_mm], [r, r])]);
                if let Some(e) = self.job.vectors.entities.last_mut() {
                    e.layer_id = bores_layer.clone();
                    e.transform = Affine2::translate(offset_x, 0.0);
                }
                ids.push(id);
            }
            for groove in &panel.grooves {
                let id = self.job.vectors.add(
                    format!("{} groove {}", panel.name, groove.name),
                    vec![Path2::rectangle(
                        groove.x_mm,
                        groove.y_mm,
                        groove.width_mm,
                        groove.height_mm,
                    )?],
                );
                if let Some(e) = self.job.vectors.entities.last_mut() {
                    e.layer_id = grooves_layer.clone();
                    e.transform = Affine2::translate(offset_x, 0.0);
                }
                ids.push(id);
            }
            offset_x += panel.width_mm + 20.0;
        }
        let entity_count = ids.len();
        self.design.selected = ids;
        self.design.fit = true;
        self.log.push(format!(
            "{} {entity_count} (System-32 strokes: {stroke_count})",
            tr(
                self.lang,
                "Zaimportowano obiekty meblarskie:",
                "Imported cabinet entities:",
            )
        ));
        Ok((entity_count, stroke_count))
    }

    fn add_design_paths(&mut self, name: &str, paths: Vec<Path2>) -> anyhow::Result<String> {
        anyhow::ensure!(self.active_layer_editable(), tr(self.lang, "Wybierz widoczną, odblokowaną warstwę.", "Choose a visible, unlocked layer."));
        anyhow::ensure!(!paths.is_empty() && self.job.vectors.entities.len()<10_000, tr(self.lang,"Brak geometrii lub osiągnięto limit obiektów.","No geometry or object limit reached."));
        let id = self.job.vectors.add(name, paths);
        if let Some(entity) = self.job.vectors.entities.last_mut() {
            entity.layer_id = self.design.layer.clone();
        }
        self.design.selected = vec![id.clone()];
        self.design.fit = true;
        Ok(id)
    }
    fn design_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        self.show_bitmap_trace(ui);
        ui.separator();
        ui.horizontal(|ui| {
            tier_badge(ui, UiMode::Standard, lang);
            ui.heading(tr(lang, "Rysunek wektorowy", "Vector drawing"))
                .on_hover_text(tip_for("design_select", lang));
        });
        let editable = self.active_layer_editable();
        if !editable {
            ui.weak(tr(lang, "Wybierz widoczną, odblokowaną warstwę.", "Choose a visible, unlocked layer."));
        }
        ui.horizontal(|ui| {
            ui.label(tr(lang, "Szerokość / wysokość", "Width / height"));
            ui.add(
                egui::DragValue::new(&mut self.design.size[0])
                    .speed(0.5)
                    .range(0.001..=100000.)
                    .suffix(" mm"),
            );
            ui.add(
                egui::DragValue::new(&mut self.design.size[1])
                    .speed(0.5)
                    .range(0.001..=100000.)
                    .suffix(" mm"),
            );
        });
        ui.add_enabled_ui(editable, |ui| self.drawing_controls(ui));
        ui.collapsing(tr(lang, "Biblioteka clipartów", "Clipart Library"), |ui| {
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.weak(tr(lang, "Gotowe motywy wektorowe", "Built-in vector motifs"))
                    .on_hover_text(tip_for("design_clipart", lang));
            });
            ui.horizontal(|ui| {
                ui.label(tr(lang, "Szerokość:", "Width:"));
                ui.add(
                    egui::DragValue::new(&mut self.design.clipart_width_mm)
                        .speed(1.0)
                        .range(5.0..=500.0)
                        .suffix(" mm"),
                );
            });
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for item in openmill_core::builtin_cliparts() {
                        let label = tr(lang, item.name_pl, item.name_en);
                        let cat = tr(lang, item.category_pl, item.category_en);
                        if ui.button(label).on_hover_text(cat).clicked() {
                            let res = openmill_core::instantiate_clipart(
                                item.id,
                                self.design.clipart_width_mm,
                                [0.0, 0.0],
                            )
                            .and_then(|paths| self.add_design_paths(label, paths));
                            if res.is_ok() {
                                self.design.fit = true;
                            }
                            self.design_result(res.map(|_| ()));
                        }
                    }
                });
            });
        });
        self.lettering_controls(ui);
        self.plate_controls(ui);
        ui.separator();
        ui.horizontal(|ui| {
            tier_badge(ui, UiMode::Standard, lang);
            ui.label(tr(lang, "Warstwy", "Layers"))
                .on_hover_text(tip_for("design_layers", lang));
        });
        for layer in &mut self.job.vectors.layers {
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.design.layer, layer.id.clone(), "");
                ui.checkbox(&mut layer.visible, "");
                let mut rgb = layer.color.unwrap_or([245, 130, 32]);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    layer.color = Some(rgb);
                }
                if layer.color.is_some()
                    && ui
                        .small_button("×")
                        .on_hover_text(tr(lang, "Przywróć kolor domyślny", "Reset default color"))
                        .clicked()
                {
                    layer.color = None;
                }
                ui.add(egui::TextEdit::singleline(&mut layer.name).desired_width(120.));
                ui.checkbox(&mut layer.locked, tr(lang, "Zablokuj", "Lock"));
            });
        }
        if ui.button(tr(lang, "Dodaj warstwę", "Add layer")).clicked() {
            let id = openmill_core::job::new_entity_id();
            self.job.vectors.layers.push(VectorLayer {
                id: id.clone(),
                name: format!("Layer {}", self.job.vectors.layers.len() + 1),
                visible: true,
                locked: false,
                color: None,
            });
            self.design.layer = id;
        }
        ui.separator();
        ui.collapsing(tr(lang, "Import SVG / DXF", "SVG / DXF import"), |ui| {
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.weak(tr(lang, "Import konturów 2D", "2D outline import"))
                    .on_hover_text(tip_for("design_svg_dxf_import", lang));
            });
            if should_show_setting(
                self.ui_mode,
                UiMode::Advanced,
                self.design.import_options.unitless_dxf_mm_per_unit.is_some(),
            ) {
                let label = match self.design.import_options.unitless_dxf_mm_per_unit {
                    None => tr(lang, "Wymagaj jednostek w pliku", "Require file units"),
                    Some(v) if (v - 25.4).abs() < 1e-10 => {
                        tr(lang, "DXF bez jednostek: cale", "Unitless DXF: inches")
                    }
                    _ => tr(lang, "DXF bez jednostek: mm", "Unitless DXF: mm"),
                };
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Advanced, lang);
                    egui::ComboBox::from_id_salt("dxf-units")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.design.import_options.unitless_dxf_mm_per_unit,
                                None,
                                tr(lang, "Wymagaj jednostek w pliku", "Require file units"),
                            );
                            ui.selectable_value(
                                &mut self.design.import_options.unitless_dxf_mm_per_unit,
                                Some(1.),
                                tr(lang, "DXF bez jednostek: mm", "Unitless DXF: mm"),
                            );
                            ui.selectable_value(
                                &mut self.design.import_options.unitless_dxf_mm_per_unit,
                                Some(25.4),
                                tr(lang, "DXF bez jednostek: cale", "Unitless DXF: inches"),
                            );
                        })
                        .response
                        .on_hover_text(tip_for("design_dxf_unitless", lang));
                });
            }
            if should_show_setting(
                self.ui_mode,
                UiMode::Expert,
                self.design.import_options.allow_partial,
            ) {
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Expert, lang);
                    ui.checkbox(
                        &mut self.design.import_options.allow_partial,
                        tr(
                            lang,
                            "Częściowy import: pomiń nieobsługiwane obiekty",
                            "Partial import: omit unsupported objects",
                        ),
                    )
                    .on_hover_text(tip_for("design_import_partial", lang));
                });
            }
            if should_show_setting(
                self.ui_mode,
                UiMode::Expert,
                self.design.import_options.allow_flatten_elevation,
            ) {
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Expert, lang);
                    ui.checkbox(
                        &mut self.design.import_options.allow_flatten_elevation,
                        tr(
                            lang,
                            "Spłaszcz niezerową wysokość DXF do XY",
                            "Flatten nonzero DXF elevation to XY",
                        ),
                    )
                    .on_hover_text(tip_for("design_flatten_elevation", lang));
                });
            }
            if ui
                .button(tr(lang, "Importuj kontury SVG / DXF", "Import SVG / DXF outlines"))
                .on_hover_text(tip_for("design_svg_dxf_import", lang))
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Vectors", &["svg", "dxf"])
                    .pick_file()
                {
                    let result = self.import_design_vectors(&path);
                    self.design_result(result);
                }
            }
            ui.weak(tr(
                lang,
                "Tekst SVG musi być zamieniony na krzywe. Jednostki DXF nie są zgadywane.",
                "SVG text must be converted to outlines. DXF units are never guessed.",
            ));
        });
        ui.separator();
        ui.label(tr(lang,"Obiekty (Ctrl + klik wybiera wiele)","Objects (Ctrl-click for multiple)"));
        for entity in &self.job.vectors.entities {
            let selected = self.design.selected.contains(&entity.id);
            if ui.selectable_label(selected, &entity.name).clicked() {
                select(
                    &mut self.design.selected,
                    &self.job.vectors.groups,
                    &entity.id,
                    ui.input(|i| i.modifiers.ctrl),
                );
            }
        }
        self.object_controls(ui);
        if !self.design.selected.is_empty() {
            self.design_selection_controls(ui);
        }
    }
    fn design_selection_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        ui.separator();
        let selected = self.design.selected.clone();
        let can_edit = !self
            .job
            .vectors
            .entities
            .iter()
            .filter(|e| selected.contains(&e.id))
            .any(|e| {
                self.job
                    .vectors
                    .layers
                    .iter()
                    .any(|l| l.id == e.layer_id && (l.locked || !l.visible))
            });
        if let Some(entity) = self
            .job
            .vectors
            .entities
            .iter_mut()
            .find(|e| Some(&e.id) == selected.first())
        {
            let locked = self
                .job
                .vectors
                .layers
                .iter()
                .any(|l| l.id == entity.layer_id && (l.locked || !l.visible));
            ui.add_enabled_ui(!locked, |ui| {
                ui.weak(tr(lang, "Pierwszy zaznaczony obiekt", "Properties of the first selected object"));
                ui.text_edit_singleline(&mut entity.name);
                let previous = entity.fill_rule;
                egui::ComboBox::from_id_salt("vector-fill-rule")
                    .selected_text(match entity.fill_rule {
                        openmill_core::geometry2d::VectorFillRule::EvenOdd => {
                            tr(lang, "Wypełnienie: parzyste/nieparzyste", "Fill: even/odd")
                        }
                        openmill_core::geometry2d::VectorFillRule::NonZero => {
                            tr(lang, "Wypełnienie: reguła niezerowa", "Fill: nonzero winding")
                        }
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut entity.fill_rule,
                            openmill_core::geometry2d::VectorFillRule::EvenOdd,
                            tr(lang, "Parzyste/nieparzyste", "Even/odd"),
                        );
                        ui.selectable_value(
                            &mut entity.fill_rule,
                            openmill_core::geometry2d::VectorFillRule::NonZero,
                            tr(lang, "Reguła niezerowa", "Nonzero winding"),
                        );
                    });
                if entity.fill_rule != previous {
                    entity.revision = entity.revision.wrapping_add(1);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(lang, "Pozycja X/Y", "Position X/Y"));
                    let x = ui
                        .add(
                            egui::DragValue::new(&mut entity.transform.0[4])
                                .speed(0.1)
                                .suffix(" mm"),
                        )
                        .changed();
                    let y = ui
                        .add(
                            egui::DragValue::new(&mut entity.transform.0[5])
                                .speed(0.1)
                                .suffix(" mm"),
                        )
                        .changed();
                    if x || y {
                        entity.revision = entity.revision.wrapping_add(1);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for (label, transform) in [
                        (tr(lang, "Obróć +15°", "Rotate +15°"), Affine2::rotate(15.)),
                        (tr(lang, "Skala ×1,1", "Scale ×1.1"), Affine2::scale(1.1, 1.1)),
                        (tr(lang, "Skala ÷1,1", "Scale ÷1.1"), Affine2::scale(1. / 1.1, 1. / 1.1)),
                    ] {
                        if ui.button(label).clicked() {
                            entity.transform = entity.transform.then(transform);
                            entity.revision = entity.revision.wrapping_add(1);
                        }
                    }
                });
            });
        }
        self.transform_controls(ui,can_edit);
        if ui.button(tr(lang,"Sprawdź kontury","Check contours"))
            .on_hover_text(tr(lang,"Pierwszy problem w zaznaczeniu z dokładnością rysunku. Kliknięcie ukrywa wynik.",
                "First issue at drawing precision. Click to dismiss the result.")).clicked() {
            let result = self.job.vectors.profile_paths(&selected).and_then(|paths| {
                let count = paths.len();
                let open = paths.iter().filter(|(_,closed)| !*closed).count();
                let issue = openmill_core::geometry2d::inspect_contours(&paths,self.job.vectors.tolerance_mm)?;
                let summary = if let Some(issue) = issue {
                    let [x,y]=issue.position;
                    let [a,b]=issue.paths.map(|i|i+1);
                    let label = tr(lang, "Błąd geometrii", "Contour issue");
                    format!("{label} #{a} / #{b} · X {x:.4}  Y {y:.4} mm · {}",issue.reason)
                } else {
                    let label = tr(lang, "Bez wykrytych przecięć. Otwarte", "No intersections detected. Open");
                    format!("{label} {open} / {count}")
                };
                self.design.inspection = Some((summary,issue.map(|p|p.position)));
                Ok(())
            });
            self.design_result(result);
        }
        if ui.button(tr(lang, "Połącz otwarte kontury", "Join open outlines"))
            .on_hover_text(tr(lang, "Utwórz kopię, zachowując łuki i krzywe. Połącz tylko jednoznaczne końce w granicach tolerancji.",
                "Make a copy preserving arcs and curves. Join only unique matches within tolerance."))
            .clicked() {
            let result = (|| -> anyhow::Result<()> {
                let mut paths = Vec::new();
                for entity in self
                    .job
                    .vectors
                    .entities
                    .iter()
                    .filter(|e| selected.contains(&e.id))
                {
                    for path in &entity.paths {
                        anyhow::ensure!(!path.closed, tr(lang, "Zaznacz tylko otwarte kontury.", "Select open outlines only for joining"));
                        paths.push(path.transformed(entity.transform)?);
                    }
                }
                let joined =
                    openmill_core::geometry2d::join_paths(&paths, self.job.vectors.tolerance_mm)?;
                anyhow::ensure!(
                    joined.len() < paths.len() || joined.iter().any(|p| p.closed),
                    tr(lang, "Brak końców w granicach tolerancji łączenia.", "No endpoints matched the join tolerance")
                );
                if joined.iter().all(|p| p.closed) {
                    openmill_core::geometry2d::Region2::new(
                        joined
                            .iter()
                            .map(|p| p.flatten(self.job.vectors.tolerance_mm, Affine2::default()))
                            .collect::<anyhow::Result<_>>()?,
                        self.job.vectors.tolerance_mm,
                    )?;
                }
                self.add_design_paths(tr(lang, "Połączone kontury", "Joined outlines"), joined)?;
                Ok(())
            })();
            self.design_result(result);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.design.simplify_tolerance)
                    .speed(0.001)
                    .range(0.000001..=10.)
                    .suffix(" mm"),
            );
            if ui
                .button(tr(lang, "Uprość (nowy obiekt)", "Simplify (new object)"))
                .clicked()
            {
                let result = (|| -> anyhow::Result<()> {
                    let region = self.job.vectors.region(&selected)?;
                    let simplified = openmill_core::geometry2d::simplify_region(
                        &region,
                        self.design.simplify_tolerance,
                    )?;
                    let paths = simplified
                        .region
                        .rings
                        .into_iter()
                        .map(|ring| Path2::polyline(ring, true))
                        .collect::<anyhow::Result<Vec<_>>>()?;
                    self.add_design_paths(
                        tr(lang, "Uproszczone kontury", "Simplified outlines"),
                        paths,
                    )?;
                    self.log.push(format!(
                        "{}: {} · {:.6} mm",
                        tr(
                            lang,
                            "Uproszczono kontury (usunięte wierzchołki / tolerancja)",
                            "Simplified outlines (removed vertices / tolerance)",
                        ),
                        simplified.removed_vertices,
                        simplified.used_tolerance_mm
                    ));
                    Ok(())
                })();
                self.design_result(result);
            }
            if ui
                .button(tr(
                    lang,
                    "Dopasuj krzywe Béziera (kopia)",
                    "Fit Bezier curves (copy)",
                ))
                .clicked()
            {
                let result = (|| -> anyhow::Result<()> {
                    let tol = self.design.simplify_tolerance.max(0.01);
                    let mut new_entities = Vec::new();
                    let mut new_ids = Vec::new();
                    let mut before_segs = 0usize;
                    let mut after_segs = 0usize;
                    for entity in &self.job.vectors.entities {
                        if !selected.contains(&entity.id) {
                            continue;
                        }
                        for p in &entity.paths {
                            before_segs += p.flatten(tol * 0.25, openmill_core::geometry2d::Affine2::default())?.len();
                        }
                        let fitted =
                            openmill_core::geometry2d::fit_entity_beziers(entity, tol, 45.0)?;
                        after_segs += fitted.paths.iter().map(|p| p.segments.len()).sum::<usize>();
                        new_ids.push(fitted.id.clone());
                        new_entities.push(fitted);
                    }
                    anyhow::ensure!(
                        !new_entities.is_empty(),
                        tr(
                            lang,
                            "Zaznacz przynajmniej jeden obiekt wektorowy.",
                            "Select at least one vector object."
                        )
                    );
                    self.job.vectors.entities.extend(new_entities);
                    self.design.selected = new_ids;
                    self.log.push(format!(
                        "{}: {before_segs} -> {after_segs} (tol {tol:.3} mm)",
                        tr(lang, "Dopasowano krzywe Béziera", "Fit Bezier curves")
                    ));
                    Ok(())
                })();
                self.design_result(result);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    can_edit,
                    egui::Button::new(tr(
                        lang,
                        "Zamień krzywe na edytowalne węzły",
                        "Convert curves to editable nodes",
                    )),
                )
                .clicked()
            {
                let result = (|| -> anyhow::Result<()> {
                    for entity in &mut self.job.vectors.entities {
                        if !selected.contains(&entity.id) {
                            continue;
                        }
                        let paths = entity
                            .paths
                            .iter()
                            .map(|p| {
                                Path2::polyline(
                                    p.flatten(self.job.vectors.tolerance_mm, entity.transform)?,
                                    p.closed,
                                )
                            })
                            .collect::<anyhow::Result<Vec<_>>>()?;
                        entity.paths = paths;
                        entity.transform = Affine2::default();
                        entity.revision = entity.revision.wrapping_add(1);
                    }
                    Ok(())
                })();
                self.design_result(result);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.design.offset)
                    .speed(0.1)
                    .suffix(" mm"),
            );
            ui.checkbox(&mut self.design.strokes.sharp,tr(lang,"Ostre naroża","Sharp corners"));
            if ui.button(tr(lang,"Odsuń kontur (kopia)","Offset (copy)")).clicked() {
                let result = self
                    .job
                    .vectors
                    .region(&selected)
                    .and_then(|r| r.drawing_offset(self.design.offset,self.design.strokes.sharp))
                    .and_then(|r| {
                        r.rings
                            .into_iter()
                            .map(|ring| Path2::polyline(ring, true))
                            .collect::<anyhow::Result<Vec<_>>>()
                    })
                    .and_then(|paths| self.add_design_paths("Offset", paths).map(|_| ()));
                self.design_result(result);
            }
        });
        if selected.len() == 2 {
            ui.horizontal_wrapped(|ui| {
                for (label, op) in [
                    (tr(lang, "Suma (Union)", "Union"), BooleanOp::Union),
                    (tr(lang, "Różnica", "Difference"), BooleanOp::Difference),
                    (tr(lang, "Część wspólna", "Intersect"), BooleanOp::Intersection),
                    ("XOR", BooleanOp::Xor),
                ] {
                    if ui.button(label).clicked() {
                        let result = (|| -> anyhow::Result<()> {
                            let a = self.job.vectors.region(&selected[..1])?;
                            let b = self.job.vectors.region(&selected[1..])?;
                            let region = a.boolean(&b, op)?;
                            anyhow::ensure!(
                                !region.rings.is_empty(),
                                tr(lang, "Wynik operacji logicznej jest pusty.", "Boolean result is empty")
                            );
                            let paths = region
                                .rings
                                .into_iter()
                                .map(|ring| Path2::polyline(ring, true))
                                .collect::<anyhow::Result<_>>()?;
                            self.add_design_paths(label, paths)?;
                            Ok(())
                        })();
                        self.design_result(result);
                    }
                }
            });
        }
        ui.collapsing(tr(lang, "Zaokrąglenia i podcięcia naroży", "Corner relief (Fillet / Dog-Bone / T-Bone)"), |ui| {
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.weak(tr(lang, "Podcięcia montażowe naroży", "Corner assembly reliefs"))
                    .on_hover_text(tip_for("design_corner_relief", lang));
            });
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("cad_relief_kind")
                    .selected_text(match self.design.relief_kind {
                        CornerReliefKind::Fillet => tr(lang, "Zaokrąglenie", "Fillet"),
                        CornerReliefKind::DogBone => "Dog-Bone",
                        CornerReliefKind::TBone => "T-Bone",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.design.relief_kind,
                            CornerReliefKind::Fillet,
                            tr(lang, "Zaokrąglenie", "Fillet"),
                        );
                        ui.selectable_value(
                            &mut self.design.relief_kind,
                            CornerReliefKind::DogBone,
                            "Dog-Bone",
                        );
                        ui.selectable_value(
                            &mut self.design.relief_kind,
                            CornerReliefKind::TBone,
                            "T-Bone",
                        );
                    });
                ui.add(
                    egui::DragValue::new(&mut self.design.relief_radius)
                        .speed(0.1)
                        .range(0.05..=50.0)
                        .suffix(" mm"),
                );
            });
            if ui
                .add_enabled(
                    can_edit && !selected.is_empty(),
                    egui::Button::new(tr(lang, "Zastosuj do naroży", "Apply corner relief")),
                )
                .clicked()
            {
                let kind = self.design.relief_kind;
                let radius = self.design.relief_radius;
                let tol = self.job.vectors.tolerance_mm;
                let result = (|| -> anyhow::Result<()> {
                    let mut updated = Vec::new();
                    for id in &selected {
                        let entity = self
                            .job
                            .vectors
                            .entities
                            .iter()
                            .find(|e| &e.id == id)
                            .ok_or_else(|| {
                                anyhow::anyhow!(tr(
                                    lang,
                                    "Brak zaznaczonego obiektu.",
                                    "Selected entity missing"
                                ))
                            })?;
                        let mut relieved_paths = Vec::with_capacity(entity.paths.len());
                        for path in &entity.paths {
                            anyhow::ensure!(
                                path.closed,
                                tr(lang, "Zaznacz zamknięte kontury.", "Corner relief requires closed contours")
                            );
                            let ring = path.flatten(tol, entity.transform)?;
                            relieved_paths.push(apply_polygon_corner_relief(
                                &ring,
                                radius,
                                kind,
                                None,
                            )?);
                        }
                        openmill_core::geometry2d::Region2::new(
                            relieved_paths.iter().map(|p| p.flatten(tol, Affine2::default()))
                                .collect::<anyhow::Result<_>>()?, tol,
                        )?;
                        updated.push((id.clone(), relieved_paths));
                    }
                    for (id, paths) in updated {
                        if let Some(entity) =
                            self.job.vectors.entities.iter_mut().find(|e| e.id == id)
                        {
                            entity.paths = paths;
                            entity.transform = Affine2::default();
                            entity.revision = entity.revision.wrapping_add(1);
                        }
                    }
                    Ok(())
                })();
                self.design_result(result);
            }
        });
        self.stroke_controls(ui);
        self.envelope_controls(ui);
        ui.collapsing(tr(lang, "Szyk prostokątny i kołowy", "Array copy (Rectangular / Circular)"), |ui| {
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.label(tr(lang, "Szyk prostokątny", "Rectangular grid"))
                    .on_hover_text(tip_for("design_array", lang));
            });
            ui.horizontal_wrapped(|ui| {
                let mut cols_f = self.design.array_cols as f64;
                let mut rows_f = self.design.array_rows as f64;
                if ui
                    .add(egui::DragValue::new(&mut cols_f).speed(1.0).range(1.0..=50.0).prefix("C:"))
                    .changed()
                {
                    self.design.array_cols = cols_f.round().clamp(1.0, 50.0) as usize;
                }
                if ui
                    .add(egui::DragValue::new(&mut rows_f).speed(1.0).range(1.0..=50.0).prefix("R:"))
                    .changed()
                {
                    self.design.array_rows = rows_f.round().clamp(1.0, 50.0) as usize;
                }
                ui.add(
                    egui::DragValue::new(&mut self.design.array_dx)
                        .speed(0.5)
                        .prefix("dX ").suffix(" mm"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.design.array_dy)
                        .speed(0.5)
                        .prefix("dY ").suffix(" mm"),
                );
            });
            if ui
                .add_enabled(
                    can_edit && !selected.is_empty(),
                    egui::Button::new(tr(lang, "Utwórz szyk prostokątny", "Create rectangular array")),
                )
                .clicked()
            {
                let (cols, rows, dx, dy) = (
                    self.design.array_cols,
                    self.design.array_rows,
                    self.design.array_dx,
                    self.design.array_dy,
                );
                let result = (|| -> anyhow::Result<()> {
                    let mut created = Vec::new();
                    for id in &selected {
                        if let Some(entity) =
                            self.job.vectors.entities.iter().find(|e| &e.id == id)
                        {
                            created.extend(array_rectangular(entity, cols, rows, dx, dy)?);
                        }
                    }
                    self.job.vectors.entities.extend(created);
                    self.design.fit = true;
                    Ok(())
                })();
                self.design_result(result);
            }
            ui.separator();
            ui.label(tr(lang, "Szyk kołowy", "Circular pattern"));
            ui.horizontal_wrapped(|ui| {
                let mut count_f = self.design.circ_count as f64;
                if ui
                    .add(egui::DragValue::new(&mut count_f).speed(1.0).range(2.0..=100.0).prefix("N:"))
                    .changed()
                {
                    self.design.circ_count = count_f.round().clamp(2.0, 100.0) as usize;
                }
                ui.add(
                    egui::DragValue::new(&mut self.design.circ_center[0])
                        .speed(0.5)
                        .prefix("Cx ").suffix(" mm"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.design.circ_center[1])
                        .speed(0.5)
                        .prefix("Cy ").suffix(" mm"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.design.circ_angle_deg)
                        .speed(1.0)
                        .range(-360.0..=360.0)
                        .suffix("°"),
                );
            });
            ui.checkbox(&mut self.design.circ_rotate, tr(lang, "Obracaj również kopie", "Rotate copies around center"));
            if ui
                .add_enabled(
                    can_edit && !selected.is_empty(),
                    egui::Button::new(tr(lang, "Utwórz szyk kołowy", "Create circular array")),
                )
                .clicked()
            {
                let (count, center, angle, rotate) = (
                    self.design.circ_count,
                    self.design.circ_center,
                    self.design.circ_angle_deg,
                    self.design.circ_rotate,
                );
                let result = (|| -> anyhow::Result<()> {
                    let group: Vec<_> = self.job.vectors.entities.iter()
                        .filter(|entity| selected.contains(&entity.id)).collect();
                    let created = array_circular_group(&group, count, center, angle, rotate)?;
                    self.job.vectors.entities.extend(created);
                    self.design.fit = true;
                    Ok(())
                })();
                self.design_result(result);
            }
        });
        ui.collapsing(tr(lang, "Wyrównanie, rozstaw i odbicie", "Align / Distribute / Mirror"), |ui| {
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.weak(tr(lang, "Wyrównywanie i odbicia", "Alignment & mirroring"))
                    .on_hover_text(tip_for("design_align_distribute", lang));
            });
            let tol = self.job.vectors.tolerance_mm;
            ui.horizontal_wrapped(|ui| {
                for (label, mode) in [
                    (tr(lang, "Do lewej", "Align L"), AlignMode::Left),
                    (tr(lang, "Środek X", "Align CX"), AlignMode::CenterX),
                    (tr(lang, "Do prawej", "Align R"), AlignMode::Right),
                    (tr(lang, "Do góry", "Align Top"), AlignMode::Top),
                    (tr(lang, "Środek Y", "Align CY"), AlignMode::CenterY),
                    (tr(lang, "Do dołu", "Align Bot"), AlignMode::Bottom),
                ] {
                    if ui
                        .add_enabled(can_edit && selected.len() >= 2, egui::Button::new(label))
                        .clicked()
                    {
                        let mut refs: Vec<_> = self
                            .job
                            .vectors
                            .entities
                            .iter_mut()
                            .filter(|e| selected.contains(&e.id))
                            .collect();
                        let res = align_entities(&mut refs, mode, tol);
                        self.design_result(res);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (label, axis) in [
                    (tr(lang, "Rozstaw w poziomie", "Distribute H"), DistributeAxis::Horizontal),
                    (tr(lang, "Rozstaw w pionie", "Distribute V"), DistributeAxis::Vertical),
                ] {
                    if ui
                        .add_enabled(can_edit && selected.len() >= 3, egui::Button::new(label))
                        .clicked()
                    {
                        let mut refs: Vec<_> = self
                            .job
                            .vectors
                            .entities
                            .iter_mut()
                            .filter(|e| selected.contains(&e.id))
                            .collect();
                        let res = distribute_entities(&mut refs, axis, tol);
                        self.design_result(res);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (label, axis) in [
                    (tr(lang, "Odbij w poziomie", "Mirror X"), MirrorAxis::HorizontalX),
                    (tr(lang, "Odbij w pionie", "Mirror Y"), MirrorAxis::VerticalY),
                ] {
                    if ui
                        .add_enabled(can_edit && !selected.is_empty(), egui::Button::new(label))
                        .on_hover_text(tip_for("design_mirror", lang))
                        .clicked()
                    {
                        let res = self
                            .job
                            .vectors
                            .entities
                            .iter_mut()
                            .filter(|e| selected.contains(&e.id))
                            .try_for_each(|e| mirror_entity(e, axis, None, tol));
                        self.design_result(res);
                    }
                }
            });
        });
        ui.collapsing(tr(lang, "Komponent reliefu 3D (wypiekanie i obróbka)", "3D Relief Component (Bake & Machine)"), |ui| {
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.weak(tr(lang, "Tworzenie i wypiekanie reliefu 3D", "Create & bake 3D relief"))
                    .on_hover_text(tip_for("design_relief_create_bake", lang));
            });
            let labels = [
                tr(lang, "Płaski", "Flat"),
                tr(lang, "Kopuła", "Dome"),
                tr(lang, "Piramida", "Pyramid"),
                tr(lang, "Wklęsły", "Concave"),
            ];
            egui::ComboBox::from_id_salt("relief_profile_kind")
                .selected_text(labels[self.design.relief_kind_idx.min(3)])
                .show_ui(ui, |ui| {
                    for (i, label) in labels.iter().enumerate() {
                        ui.selectable_value(&mut self.design.relief_kind_idx, i, *label);
                    }
                });
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.design.relief_height_mm)
                        .speed(0.2)
                        .prefix("H:")
                        .suffix(" mm"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.design.relief_base_mm)
                        .speed(0.2)
                        .prefix(tr(lang, "Baza:", "Base:"))
                        .suffix(" mm"),
                );
                if self.design.relief_kind_idx != 0 {
                    ui.add(
                        egui::DragValue::new(&mut self.design.relief_angle_deg)
                            .speed(1.0)
                            .range(1.0..=89.0)
                            .suffix("°"),
                    );
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !selected.is_empty(),
                        egui::Button::new(tr(lang, "Dodaj komponent reliefu", "Add relief component")),
                    )
                    .on_hover_text(tip_for("design_relief_create_bake", lang))
                    .clicked()
                {
                    let profile = match self.design.relief_kind_idx {
                        0 => ReliefProfile::Flat,
                        1 => ReliefProfile::Dome {
                            angle_deg: self.design.relief_angle_deg,
                        },
                        2 => ReliefProfile::Pyramid {
                            angle_deg: self.design.relief_angle_deg,
                        },
                        _ => ReliefProfile::Concave {
                            angle_deg: self.design.relief_angle_deg,
                        },
                    };
                    self.job.relief.components.push(ReliefComponent {
                        id: openmill_core::job::new_entity_id(),
                        name: format!("Relief #{}", self.job.relief.components.len() + 1),
                        enabled: true,
                        combine: CombineMode::Add,
                        source: ReliefSource::VectorShape {
                            vector_ids: selected.clone(),
                            profile,
                            height_mm: self.design.relief_height_mm,
                            base_height_mm: self.design.relief_base_mm,
                            smooth_radius_mm: 0.0,
                        },
                        tilt_fade: Default::default(),
                        z_scale: 1.0,
                    });
                    self.log.push(format!(
                        "{} ({})",
                        tr(lang, "Dodano komponent reliefu", "Added relief component"),
                        self.job.relief.components.len()
                    ));
                }
                if ui
                    .add_enabled(
                        !self.job.relief.components.is_empty(),
                        egui::Button::new(tr(lang, "Wypiecz do modelu 3D", "Bake to 3D Model")),
                    )
                    .on_hover_text(tip_for("design_relief_create_bake", lang))
                    .clicked()
                {
                    let res = self.bake_relief_model();
                    self.design_result(res);
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        self.model.is_some(),
                        egui::Button::new(tr(
                            lang,
                            "Model 3D → Relief (Siatka wysokości)",
                            "Model 3D → Relief (BakedGrid)",
                        )),
                    )
                    .on_hover_text(tip_for("design_relief_create_bake", lang))
                    .clicked()
                {
                    if let Some(model) = &self.model {
                        match openmill_core::Heightfield::from_model_top(
                            model,
                            self.job.relief.pixel_size_mm,
                        ) {
                            Ok(hf) => {
                                self.job.relief.components.push(ReliefComponent {
                                    id: openmill_core::job::new_entity_id(),
                                    name: format!(
                                        "Model Grid #{}",
                                        self.job.relief.components.len() + 1
                                    ),
                                    enabled: true,
                                    combine: CombineMode::MergeHigh,
                                    source: ReliefSource::BakedGrid {
                                        heightfield: hf,
                                        base_height_mm: 0.0,
                                    },
                                    tilt_fade: Default::default(),
                                    z_scale: 1.0,
                                });
                                self.log.push(
                                    tr(
                                        lang,
                                        "Zapisano rzut modelu 3D jako komponent reliefu BakedGrid.",
                                        "Sampled 3D model into BakedGrid relief component.",
                                    )
                                    .into(),
                                );
                            }
                            Err(e) => self.design_result(Err(e)),
                        }
                    }
                }
            });
            let has_advanced_relief = self
                .job
                .relief
                .components
                .iter()
                .any(|c| matches!(c.source, ReliefSource::BakedGrid { .. }));
            if should_show_setting(self.ui_mode, UiMode::Advanced, has_advanced_relief) {
                ui.separator();
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Advanced, lang);
                    ui.weak(tr(lang, "Zaawansowane narzędzia reliefu", "Advanced relief operations"));
                });
                ui.horizontal_wrapped(|ui| {
                    let has_comps = !self.job.relief.components.is_empty();
                    let mut transform_kind: Option<u8> = None;
                    if ui
                        .add_enabled(has_comps, egui::Button::new(tr(lang, "Pochylenie 30°", "Draft 30°")).small())
                        .on_hover_text(tip_for("design_relief_draft_offset_smooth", lang))
                        .clicked()
                    {
                        transform_kind = Some(0);
                    }
                    if ui
                        .add_enabled(has_comps, egui::Button::new(tr(lang, "Odsunięcie +0.5 mm", "Offset +0.5 mm")).small())
                        .on_hover_text(tip_for("design_relief_draft_offset_smooth", lang))
                        .clicked()
                    {
                        transform_kind = Some(1);
                    }
                    if ui
                        .add_enabled(has_comps, egui::Button::new(tr(lang, "Wygładź", "Smooth")).small())
                        .on_hover_text(tip_for("design_relief_draft_offset_smooth", lang))
                        .clicked()
                    {
                        transform_kind = Some(2);
                    }
                    if let Some(kind) = transform_kind {
                        let res = self
                            .job
                            .relief
                            .bake(&self.job.vectors, &self.job.assets)
                            .and_then(|mut hf| {
                                let label = match kind {
                                    0 => {
                                        openmill_core::apply_draft_angle(&mut hf, 30.0, 4)?;
                                        "Draft 30°"
                                    }
                                    1 => {
                                        openmill_core::offset_heightfield(&mut hf, 0.5)?;
                                        "Offset +0.5 mm"
                                    }
                                    _ => {
                                        openmill_core::smooth_heightfield(&mut hf, 3, 0.7)?;
                                        "Smooth"
                                    }
                                };
                                self.job.relief.components = vec![ReliefComponent {
                                    id: openmill_core::job::new_entity_id(),
                                    name: format!("Baked ({label})"),
                                    enabled: true,
                                    combine: CombineMode::MergeHigh,
                                    source: ReliefSource::BakedGrid {
                                        heightfield: hf,
                                        base_height_mm: 0.0,
                                    },
                                    tilt_fade: Default::default(),
                                    z_scale: 1.0,
                                }];
                                self.log.push(format!(
                                    "{}: {label}",
                                    tr(lang, "Zastosowano modyfikację reliefu", "Applied relief transform")
                                ));
                                Ok(())
                            });
                        self.design_result(res);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let sel_count = selected.len();
                    let has_comps = !self.job.relief.components.is_empty();
                    let mut make_grid: Option<(&'static str, anyhow::Result<openmill_core::Heightfield>, bool)> = None;
                    let pts_bounds = |pts: &[[f64; 2]]| -> ([f64; 2], f64, f64) {
                        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
                        let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
                        for p in pts {
                            min_x = min_x.min(p[0]);
                            max_x = max_x.max(p[0]);
                            min_y = min_y.min(p[1]);
                            max_y = max_y.max(p[1]);
                        }
                        let pad = 2.0;
                        (
                            [min_x - pad, min_y - pad],
                            (max_x - min_x + 2.0 * pad).max(4.0),
                            (max_y - min_y + 2.0 * pad).max(4.0),
                        )
                    };
                    if ui
                        .add_enabled(
                            sel_count >= 2,
                            egui::Button::new(tr(lang, "Przeciągnięcie po 2 szynach", "Two Rail Sweep")).small(),
                        )
                        .on_hover_text(tip_for("design_relief_two_rail_sweep", lang))
                        .clicked()
                    {
                        let res = (|| -> anyhow::Result<openmill_core::Heightfield> {
                            let paths = self.job.vectors.profile_paths(&selected)?;
                            anyhow::ensure!(
                                paths.len() >= 2,
                                tr(
                                    lang,
                                    "Zaznacz przynajmniej 2 wektory prowadnic.",
                                    "Select at least 2 rail vectors."
                                )
                            );
                            let mut all_pts = paths[0].0.clone();
                            all_pts.extend_from_slice(&paths[1].0);
                            let (origin, width_mm, height_mm) = pts_bounds(&all_pts);
                            let sections = build_two_rail_sections(&paths[2..]);
                            openmill_core::two_rail_sweep_multi(
                                &paths[0].0,
                                &paths[1].0,
                                &sections,
                                true,
                                origin,
                                width_mm,
                                height_mm,
                                0.5,
                            )
                        })();
                        make_grid = Some(("Two Rail Sweep", res, false));
                    }
                    if ui
                        .add_enabled(
                            sel_count >= 1,
                            egui::Button::new(tr(lang, "Wyciągnięcie i splot", "Extrude & Weave")).small(),
                        )
                        .on_hover_text(tip_for("design_relief_extrude_weave", lang))
                        .clicked()
                    {
                        let res = (|| -> anyhow::Result<openmill_core::Heightfield> {
                            let paths = self.job.vectors.profile_paths(&selected)?;
                            anyhow::ensure!(
                                !paths.is_empty(),
                                tr(lang, "Zaznacz wektor prowadzący.", "Select a drive vector.")
                            );
                            let (origin, width_mm, height_mm) = pts_bounds(&paths[0].0);
                            let prof: Vec<(f64, f64)> = (0..=8)
                                .map(|i| {
                                    let t = i as f64 / 8.0;
                                    (t, (t * std::f64::consts::PI).sin() * 3.0)
                                })
                                .collect();
                            openmill_core::extrude_and_weave(
                                &paths[0].0,
                                &prof,
                                3.0,
                                0.5,
                                2.0,
                                [origin[0] - 3.0, origin[1] - 3.0],
                                width_mm + 6.0,
                                height_mm + 6.0,
                                0.5,
                            )
                        })();
                        make_grid = Some(("Extrude & Weave", res, false));
                    }
                    if ui
                        .add_enabled(
                            sel_count >= 1,
                            egui::Button::new(tr(lang, "Obrót 360°", "Turn / Spin 360°")).small(),
                        )
                        .on_hover_text(tip_for("design_relief_turn_spin", lang))
                        .clicked()
                    {
                        let res = (|| -> anyhow::Result<openmill_core::Heightfield> {
                            let paths = self.job.vectors.profile_paths(&selected)?;
                            anyhow::ensure!(
                                !paths.is_empty(),
                                tr(lang, "Zaznacz wektor profilu.", "Select a profile vector.")
                            );
                            let min_x = paths[0].0.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
                            let min_y = paths[0].0.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                            let mut prof: Vec<(f64, f64)> = paths[0]
                                .0
                                .iter()
                                .map(|p| ((p[0] - min_x).max(0.0), p[1] - min_y))
                                .collect();
                            prof.sort_by(|a, b| a.0.total_cmp(&b.0));
                            let max_r = prof.last().map(|p| p.0).unwrap_or(5.0).max(1.0);
                            let side = (max_r + 2.0) * 2.0;
                            openmill_core::turn_spin_profile(
                                [0.0, 0.0],
                                &prof,
                                [-side * 0.5, -side * 0.5],
                                side,
                                side,
                                0.5,
                            )
                        })();
                        make_grid = Some(("Turn / Spin", res, false));
                    }
                    if ui
                        .add_enabled(
                            has_comps && sel_count >= 1,
                            egui::Button::new(tr(lang, "Przytnij do wektora", "Clip to Vector")).small(),
                        )
                        .on_hover_text(tip_for("design_relief_clip", lang))
                        .clicked()
                    {
                        let res = (|| -> anyhow::Result<openmill_core::Heightfield> {
                            let region = self.job.vectors.region(&selected)?;
                            let mut hf = self.job.relief.bake(&self.job.vectors, &self.job.assets)?;
                            openmill_core::clip_heightfield_to_region(&mut hf, &region, true, 0.0)?;
                            Ok(hf)
                        })();
                        make_grid = Some(("Clipped Relief", res, true));
                    }
                    if let Some((label, res, replace)) = make_grid {
                        let wrapped = res.map(|hf| {
                            let comp = ReliefComponent {
                                id: openmill_core::job::new_entity_id(),
                                name: label.into(),
                                enabled: true,
                                combine: CombineMode::MergeHigh,
                                source: ReliefSource::BakedGrid {
                                    heightfield: hf,
                                    base_height_mm: 0.0,
                                },
                                tilt_fade: Default::default(),
                                z_scale: 1.0,
                            };
                            if replace {
                                self.job.relief.components = vec![comp];
                            } else {
                                self.job.relief.components.push(comp);
                            }
                            self.log.push(format!(
                                "{}: {label}",
                                tr(lang, "Utworzono komponent reliefu", "Created relief component")
                            ));
                        });
                        self.design_result(wrapped);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let has_comps = !self.job.relief.components.is_empty();
                    tier_badge(ui, UiMode::Advanced, lang);
                    ui.label(tr(lang, "Grubość warstwy Z:", "Z slice thickness:"))
                        .on_hover_text(tip_for("design_relief_slice_z", lang));
                    ui.add(
                        egui::DragValue::new(&mut self.design.relief_slice_thickness_mm)
                            .speed(0.25)
                            .range(0.1..=500.0)
                            .suffix(" mm"),
                    )
                    .on_hover_text(tip_for("design_relief_slice_z", lang));
                    if ui
                        .add_enabled(
                            has_comps,
                            egui::Button::new(tr(lang, "Podziel na warstwy Z", "Slice to Z Layers"))
                                .small(),
                        )
                        .on_hover_text(tip_for("design_relief_slice_z", lang))
                        .clicked()
                    {
                        let thick = self.design.relief_slice_thickness_mm;
                        let res = self
                            .job
                            .relief
                            .bake(&self.job.vectors, &self.job.assets)
                            .and_then(|hf| {
                                let (z_min, _) = hf.z_range();
                                openmill_core::slice_heightfield_to_z_layers(&hf, thick, z_min)
                            })
                            .map(|slices| {
                                let total = slices.len();
                                let mut new_components = Vec::with_capacity(total);
                                for slice in slices {
                                    let name = format!(
                                        "Slice Z{} ({:.2}..{:.2} mm)",
                                        slice.index + 1,
                                        slice.z_bottom_mm,
                                        slice.z_top_mm
                                    );
                                    self.log.push(format!(
                                        "{} #{}/{} [{:.2}..{:.2} mm]",
                                        tr(lang, "Warstwa reliefu", "Relief slice"),
                                        slice.index + 1,
                                        total,
                                        slice.z_bottom_mm,
                                        slice.z_top_mm
                                    ));
                                    new_components.push(ReliefComponent {
                                        id: openmill_core::job::new_entity_id(),
                                        name,
                                        enabled: slice.index == 0,
                                        combine: CombineMode::MergeHigh,
                                        source: ReliefSource::BakedGrid {
                                            heightfield: slice.heightfield,
                                            base_height_mm: 0.0,
                                        },
                                        tilt_fade: Default::default(),
                                        z_scale: 1.0,
                                    });
                                }
                                self.job.relief.components = new_components;
                            });
                        self.design_result(res);
                    }
                });
            }
            for comp in &mut self.job.relief.components {
                ui.checkbox(&mut comp.enabled, &comp.name);
            }
            ui.label(format!(
                "{}: {}",
                tr(lang, "Aktywne komponenty reliefu", "Active relief components"),
                self.job.relief.components.len()
            ));
        });
        let has_nondefault_nesting = !self.design.nest_allow_rotate
            || (self.design.nest_sheet_w - 600.0).abs() > 1e-6
            || (self.design.nest_sheet_h - 400.0).abs() > 1e-6
            || (self.design.nest_margin - 5.0).abs() > 1e-6
            || (self.design.nest_clearance - 4.0).abs() > 1e-6;
        if should_show_setting(self.ui_mode, UiMode::Advanced, has_nondefault_nesting) {
            ui.collapsing(tr(lang, "Nesting (wieloarkuszowy)", "Nesting (Multi-Sheet)"), |ui| {
                ui.horizontal(|ui| {
                    tier_badge(ui, UiMode::Advanced, lang);
                    ui.weak(tr(lang, "Automatyczne rozkładanie na arkuszach", "Multi-sheet part nesting"))
                        .on_hover_text(tip_for("design_nesting", lang));
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.design.nest_sheet_w)
                            .speed(5.0)
                            .range(20.0..=5000.0)
                            .prefix("W:")
                            .suffix(" mm"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.design.nest_sheet_h)
                            .speed(5.0)
                            .range(20.0..=5000.0)
                            .prefix("H:")
                            .suffix(" mm"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.design.nest_margin)
                            .speed(0.5)
                            .range(0.0..=100.0)
                            .prefix(tr(lang, "Margines:", "Margin:")),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.design.nest_clearance)
                            .speed(0.5)
                            .range(0.0..=100.0)
                            .prefix(tr(lang, "Odstęp:", "Gap:")),
                    );
                });
                ui.checkbox(
                    &mut self.design.nest_allow_rotate,
                    tr(lang, "Pozwalaj na obroty co 90°", "Allow 90° rotations"),
                );
                if ui
                    .add_enabled(
                        can_edit && !selected.is_empty(),
                        egui::Button::new(tr(lang, "Rozłóż zaznaczone elementy", "Nest selected parts")),
                    )
                    .on_hover_text(tip_for("design_nesting", lang))
                    .clicked()
                {
                    let settings = NestingSettings {
                        sheet_width_mm: self.design.nest_sheet_w,
                        sheet_height_mm: self.design.nest_sheet_h,
                        margin_mm: self.design.nest_margin,
                        part_clearance_mm: self.design.nest_clearance,
                        allow_rotations_deg: if self.design.nest_allow_rotate {
                            vec![0.0, 90.0, 180.0, 270.0]
                        } else {
                            vec![0.0]
                        },
                        tolerance_mm: self.job.vectors.tolerance_mm.max(0.02),
                    };
                    let target_entities: Vec<_> = self
                        .job
                        .vectors
                        .entities
                        .iter()
                        .filter(|e| selected.contains(&e.id))
                        .cloned()
                        .collect();
                    let res = nest_entities_on_sheets(&target_entities, &settings).map(|report| {
                        apply_nesting_to_entities(
                            &mut self.job.vectors.entities,
                            &report,
                            settings.sheet_width_mm,
                            25.0,
                        );
                        self.design.fit = true;
                        self.log.push(format!(
                            "{}: {} · {} ({}: {})",
                            tr(lang, "Rozłożono elementy na arkuszach", "Nested parts across sheets"),
                            report.placements.len(),
                            report.sheet_count,
                            tr(lang, "niezmieszczone", "unplaced"),
                            report.unplaced_ids.len()
                        ));
                    });
                    self.design_result(res);
                }
            });
        }
        ui.collapsing(tr(self.lang, "Obróbka dwustronna (Flip)", "Two-Sided Machining (Flip)"), |ui| {
            let lang = self.lang;
            ui.horizontal(|ui| {
                tier_badge(ui, UiMode::Standard, lang);
                ui.weak(tr(lang, "Odbicie i kołki bazujące", "Reverse-side flip & registration dowels"))
                    .on_hover_text(tip_for("design_two_sided_flip", lang));
            });
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.design.flip_axis,
                    openmill_core::FlipAxis::FlipAroundX,
                    tr(lang, "Oś X (góra↔dół)", "Flip X (top↔bot)"),
                );
                ui.selectable_value(
                    &mut self.design.flip_axis,
                    openmill_core::FlipAxis::FlipAroundY,
                    tr(lang, "Oś Y (lewo↔prawo)", "Flip Y (left↔right)"),
                );
            });
            ui.horizontal(|ui| {
                ui.label(tr(lang, "Ø kołka:", "Dowel Ø:"))
                    .on_hover_text(tip_for("design_registration_dowels", lang));
                ui.add(
                    egui::DragValue::new(&mut self.design.dowel_diameter_mm)
                        .speed(0.5)
                        .range(2.0..=30.0)
                        .suffix(" mm"),
                )
                .on_hover_text(tip_for("design_registration_dowels", lang));
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!selected.is_empty(), egui::Button::new(tr(lang, "Odbij na drugą stronę", "Mirror to Back Side")))
                    .on_hover_text(tip_for("design_two_sided_flip", lang))
                    .clicked()
                {
                    let res = self.action_flip_selected_back_side().map(|_| ());
                    self.design_result(res);
                }
                if ui
                    .button(tr(lang, "Dodaj kołki bazowe", "Add Registration Dowels"))
                    .on_hover_text(tip_for("design_registration_dowels", lang))
                    .clicked()
                {
                    let res = self.action_add_registration_dowels().map(|_| ());
                    self.design_result(res);
                }
            });
        });
        let has_cabinet_layers = self.job.vectors.layers.iter().any(|l| {
            l.name.eq_ignore_ascii_case("Cabinet Panels")
                || l.name.eq_ignore_ascii_case("Cabinet Bores")
                || l.name.eq_ignore_ascii_case("Cabinet Grooves")
        });
        if should_show_setting(self.ui_mode, UiMode::Advanced, has_cabinet_layers) {
            ui.collapsing(
                tr(
                    self.lang,
                    "Import meblarski (CSV/JSON · System 32)",
                    "Cabinet Cutlist (CSV/JSON · System 32)",
                ),
                |ui| {
                    let lang = self.lang;
                    ui.horizontal(|ui| {
                        tier_badge(ui, UiMode::Advanced, lang);
                        ui.weak(tr(lang, "Formatki i wiercenia System 32", "System 32 cabinet cutlist"))
                            .on_hover_text(tip_for("design_cabinet_cutlist", lang));
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(tr(
                                lang,
                                "Importuj listę formatek (CSV/JSON)...",
                                "Import Cutlist (CSV/JSON)...",
                            ))
                            .on_hover_text(tip_for("design_cabinet_cutlist", lang))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Cabinet Cutlist", &["csv", "json"])
                                .pick_file()
                            {
                                let res = (|| -> anyhow::Result<()> {
                                    let text = std::fs::read_to_string(&path)?;
                                    let order = if path
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                                    {
                                        openmill_core::import_cabinet_json(&text)?
                                    } else {
                                        openmill_core::import_cabinet_csv(&text, "Cabinet Import")?
                                    };
                                    self.import_cabinet_order_into_design(&order)?;
                                    Ok(())
                                })();
                                self.design_result(res);
                            }
                        }
                        if ui
                            .button(tr(
                                lang,
                                "Przykładowa szafka (System 32)",
                                "Sample Cabinet (System 32)",
                            ))
                            .on_hover_text(tip_for("design_cabinet_cutlist", lang))
                            .clicked()
                        {
                            let sample = openmill_core::CabinetOrder {
                                order_name: "Sample System-32".into(),
                                panels: vec![
                                    openmill_core::CabinetPanel {
                                        name: "Bok L".into(),
                                        width_mm: 300.0,
                                        height_mm: 600.0,
                                        thickness_mm: 18.0,
                                        quantity: 1,
                                        grain_along_x: false,
                                        bores: (0..5)
                                            .map(|i| openmill_core::CabinetBore {
                                                x_mm: 37.0,
                                                y_mm: 128.0 + i as f64 * 32.0,
                                                diameter_mm: 5.0,
                                                depth_mm: 13.0,
                                            })
                                            .collect(),
                                        grooves: vec![openmill_core::CabinetGroove {
                                            name: "HDF Back".into(),
                                            x_mm: 276.0,
                                            y_mm: 0.0,
                                            width_mm: 4.0,
                                            height_mm: 600.0,
                                            depth_mm: 8.0,
                                        }],
                                    },
                                    openmill_core::CabinetPanel {
                                        name: "Wieniec".into(),
                                        width_mm: 464.0,
                                        height_mm: 300.0,
                                        thickness_mm: 18.0,
                                        quantity: 1,
                                        grain_along_x: true,
                                        bores: vec![],
                                        grooves: vec![],
                                    },
                                ],
                            };
                            let res = self.import_cabinet_order_into_design(&sample).map(|_| ());
                            self.design_result(res);
                        }
                    });
                },
            );
        }
        if should_show_setting(
            self.ui_mode,
            UiMode::Advanced,
            !self.command_script_text.trim().is_empty(),
        ) {
            ui.collapsing(
                tr(
                    self.lang,
                    "Automatyzacja JSON (E15B)",
                    "JSON Command Script (E15B)",
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        tier_badge(ui, UiMode::Advanced, lang);
                        ui.weak(tr(lang, "Skrypty poleceń JSON", "Declarative JSON automation"))
                            .on_hover_text(tip_for("design_json_script", lang));
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.command_script_text)
                            .code_editor()
                            .desired_rows(5)
                            .desired_width(f32::INFINITY)
                            .hint_text("[ { \"cmd\": \"add_rectangle\", ... } ]"),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(tr(self.lang, "Wczytaj .json", "Load .json"))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Command Script JSON", &["json"])
                                .pick_file()
                            {
                                match std::fs::read_to_string(&path) {
                                    Ok(text) => self.command_script_text = text,
                                    Err(err) => self.command_script_status = Some(format!("{err}")),
                                }
                            }
                        }
                        if ui
                            .button(tr(self.lang, "Przykład", "Load sample"))
                            .clicked()
                        {
                            self.command_script_text = Self::SAMPLE_COMMAND_SCRIPT.to_owned();
                        }
                        if ui
                            .button(tr(
                                self.lang,
                                "Uruchom transakcyjnie",
                                "Run transactionally",
                            ))
                            .on_hover_text(tip_for("design_json_script", lang))
                            .clicked()
                        {
                            let script = self.command_script_text.clone();
                            if let Err(err) = self.action_run_command_script(&script) {
                                self.command_script_status = Some(format!("{err:#}"));
                                self.log.push(format!("Command script failed: {err:#}"));
                            }
                        }
                    });
                    if let Some(ref st) = self.command_script_status {
                        ui.small(st);
                    }
                },
            );
        }
        ui.separator();
        if ui
            .button(tr(lang, "Utwórz operację Outline V-Carve", "Create Outline V-Carve operation"))
            .on_hover_text(super::tooltips::strategy_tip("Outline V-Carve").tip(lang))
            .clicked()
        {
            let result = self.create_outline_from_selection();
            self.design_result(result);
        }
        if ui
            .button(tr(lang, "Utwórz operację Profil 2D", "Create 2D Profile operation"))
            .on_hover_text(super::tooltips::strategy_tip("2D Profile").tip(lang))
            .clicked()
        {
            let result = (|| -> anyhow::Result<()> {
                let paths = self.job.vectors.profile_paths(&selected)?;
                let all_closed = paths.iter().all(|(_, closed)| *closed);
                let tool_id = self
                    .job
                    .tools
                    .iter()
                    .find(|t| {
                        matches!(
                            t.shape,
                            ToolShape::FlatEnd { .. }
                                | ToolShape::BallEnd { .. }
                                | ToolShape::BullNose { .. }
                        )
                    })
                    .map(|t| t.id)
                    .ok_or_else(|| {
                        anyhow::anyhow!(tr(
                            lang,
                            "Najpierw dodaj frez walcowy / kulisty / torusowy w bibliotece narzędzi.",
                            "Create a Flat/Ball/Bull-Nose end mill in Tool Library first"
                        ))
                    })?;
                let params = Profile2DParams {
                    vector_ids: selected.clone(),
                    side: if all_closed {
                        ProfileSide::Outside
                    } else {
                        ProfileSide::OnLine
                    },
                    start_z: self.model.as_ref().map_or(0., |m| m.aabb.maxs.z as f64),
                    ..Default::default()
                };
                let operation: Operation = serde_json::from_value(
                    serde_json::json!({"name":"2D Profile","tool_id":tool_id,"strategy":"2D Profile","params":params,"spindle_speed":10000.,"enabled":true}),
                )?;
                self.job.operations.push(operation);
                self.toolpaths.push(vec![]);
                self.selected_op = Some(self.job.operations.len() - 1);
                self.active_tab = AppTab::Manufacturing;
                Ok(())
            })();
            self.design_result(result);
        }
        if ui
            .button(tr(lang, "Utwórz operację Kieszeń 2D", "Create 2D Pocket operation"))
            .on_hover_text(super::tooltips::strategy_tip("2D Pocket").tip(lang))
            .clicked()
        {
            let result = (|| -> anyhow::Result<()> {
                self.job.vectors.region(&selected)?;
                let tool_id = self
                    .job
                    .tools
                    .iter()
                    .find(|t| {
                        matches!(
                            t.shape,
                            ToolShape::FlatEnd { .. }
                                | ToolShape::BallEnd { .. }
                                | ToolShape::BullNose { .. }
                        )
                    })
                    .map(|t| t.id)
                    .ok_or_else(|| {
                        anyhow::anyhow!(tr(
                            lang,
                            "Najpierw dodaj frez walcowy / kulisty / torusowy w bibliotece narzędzi.",
                            "Create a Flat/Ball/Bull-Nose end mill in Tool Library first"
                        ))
                    })?;
                let params = Pocket2DParams {
                    vector_ids: selected.clone(),
                    start_z: self.model.as_ref().map_or(0., |m| m.aabb.maxs.z as f64),
                    ..Default::default()
                };
                let operation: Operation = serde_json::from_value(
                    serde_json::json!({"name":"2D Pocket","tool_id":tool_id,"strategy":"2D Pocket","params":params,"spindle_speed":10000.,"enabled":true}),
                )?;
                self.job.operations.push(operation);
                self.toolpaths.push(vec![]);
                self.selected_op = Some(self.job.operations.len() - 1);
                self.active_tab = AppTab::Manufacturing;
                Ok(())
            })();
            self.design_result(result);
        }
        if ui
            .button(tr(lang, "Utwórz operację Rowkowania (Fluting)", "Create Fluting operation"))
            .on_hover_text(super::tooltips::strategy_tip("Fluting").tip(lang))
            .clicked()
        {
            let result = (|| -> anyhow::Result<()> {
                self.job.vectors.profile_paths(&selected)?;
                let tool_id = self
                    .job
                    .tools
                    .iter()
                    .find(|t| {
                        matches!(
                            t.shape,
                            ToolShape::BallEnd { .. }
                                | ToolShape::FlatEnd { .. }
                                | ToolShape::ChamferMill { .. }
                        )
                    })
                    .map(|t| t.id)
                    .ok_or_else(|| {
                        anyhow::anyhow!(tr(
                            lang,
                            "Najpierw dodaj frez kulisty / walcowy / V w bibliotece narzędzi.",
                            "Create a Ball/Flat/V tool in Tool Library first"
                        ))
                    })?;
                let params = FlutingParams {
                    vector_ids: selected.clone(),
                    start_z: self.model.as_ref().map_or(0., |m| m.aabb.maxs.z as f64),
                    ..Default::default()
                };
                let operation: Operation = serde_json::from_value(
                    serde_json::json!({"name":"Fluting","tool_id":tool_id,"strategy":"Fluting","params":params,"spindle_speed":10000.,"enabled":true}),
                )?;
                self.job.operations.push(operation);
                self.toolpaths.push(vec![]);
                self.selected_op = Some(self.job.operations.len() - 1);
                self.active_tab = AppTab::Manufacturing;
                Ok(())
            })();
            self.design_result(result);
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.design.inlay_male, tr(lang, "Wkładka (Male)", "Male plug"));
            if ui
                .button(tr(lang, "Utwórz operację Intarsji V-Carve", "Create V-Carve Inlay operation"))
                .on_hover_text(super::tooltips::strategy_tip("V-Carve Inlay").tip(lang))
                .clicked()
            {
                let result = (|| -> anyhow::Result<()> {
                    self.job.vectors.region(&selected)?;
                    let tool_id = self
                        .job
                        .tools
                        .iter()
                        .find(|t| matches!(t.shape, ToolShape::ChamferMill { .. }))
                        .map(|t| t.id)
                        .ok_or_else(|| {
                            anyhow::anyhow!(tr(
                                lang,
                                "Najpierw dodaj frez V / fazownik w bibliotece narzędzi.",
                                "Create a V engraving / Chamfer tool in Tool Library first"
                            ))
                        })?;
                    let part = if self.design.inlay_male {
                        InlayPart::MalePlug
                    } else {
                        InlayPart::FemaleSocket
                    };
                    let params = VCarveInlayParams {
                        vector_ids: selected.clone(),
                        part,
                        start_z: self.model.as_ref().map_or(0., |m| m.aabb.maxs.z as f64),
                        ..Default::default()
                    };
                    let operation: Operation = serde_json::from_value(
                        serde_json::json!({"name":"V-Carve Inlay","tool_id":tool_id,"strategy":"V-Carve Inlay","params":params,"spindle_speed":10000.,"enabled":true}),
                    )?;
                    self.job.operations.push(operation);
                    self.toolpaths.push(vec![]);
                    self.selected_op = Some(self.job.operations.len() - 1);
                    self.active_tab = AppTab::Manufacturing;
                    Ok(())
                })();
                self.design_result(result);
            }
        });
        if ui
            .button(tr(lang, "Utwórz operację Lasera", "Create Laser operation"))
            .on_hover_text(super::tooltips::strategy_tip("Laser Cut / Engrave").tip(lang))
            .clicked()
        {
            let result = (|| -> anyhow::Result<()> {
                self.job.vectors.profile_paths(&selected)?;
                let tool_id = self
                    .job
                    .tools
                    .first()
                    .map(|t| t.id)
                    .ok_or_else(|| {
                        anyhow::anyhow!(tr(
                            lang,
                            "Najpierw dodaj narzędzie / laser w bibliotece narzędzi.",
                            "Create a tool/laser entry in Tool Library first"
                        ))
                    })?;
                let params = LaserProcessParams {
                    vector_ids: selected.clone(),
                    focus_z: self.model.as_ref().map_or(0., |m| m.aabb.maxs.z as f64),
                    ..Default::default()
                };
                let operation: Operation = serde_json::from_value(
                    serde_json::json!({"name":"Laser Cut / Engrave","tool_id":tool_id,"strategy":"Laser Cut / Engrave","params":params,"spindle_speed":0.,"enabled":true}),
                )?;
                self.job.operations.push(operation);
                self.toolpaths.push(vec![]);
                self.selected_op = Some(self.job.operations.len() - 1);
                self.active_tab = AppTab::Manufacturing;
                Ok(())
            })();
            self.design_result(result);
        }
    }
    fn design_canvas(&mut self, ui: &mut egui::Ui) {
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., super::theme::BG_VIEWPORT);
        let mut drawn = Vec::new();
        for (index, entity) in self.job.vectors.entities.iter().enumerate() {
            if self
                .job
                .vectors
                .layers
                .iter()
                .any(|l| l.id == entity.layer_id && !l.visible)
            {
                continue;
            }
            let paths = entity
                .paths
                .iter()
                .map(|path| path.flatten(self.job.vectors.tolerance_mm, entity.transform))
                .collect::<anyhow::Result<Vec<_>>>();
            match paths {
                Ok(paths) => drawn.push((index, paths)),
                Err(error) => self.design.error = Some(format!("{}: {error:#}", entity.name)),
            }
        }
        let underlay = self.picture_underlay();
        if self.design.fit && (!drawn.is_empty() || underlay.is_some()) {
            let mut low = [f64::INFINITY; 2];
            let mut high = [f64::NEG_INFINITY; 2];
            if let Some((_,corners)) = underlay {
                for point in corners {
                    for axis in 0..2 {
                        low[axis] = low[axis].min(point[axis]);
                        high[axis] = high[axis].max(point[axis]);
                    }
                }
            }
            for (_, paths) in &drawn {
                for point in paths.iter().flatten() {
                    for axis in 0..2 {
                        low[axis] = low[axis].min(point[axis]);
                        high[axis] = high[axis].max(point[axis]);
                    }
                }
            }
            self.design.zoom = ((rect.width() - 50.) as f64 / (high[0] - low[0]).max(1.))
                .min((rect.height() - 50.) as f64 / (high[1] - low[1]).max(1.))
                .clamp(0.01, 10000.);
            self.design.pan = egui::vec2(
                -((low[0] + high[0]) * 0.5 * self.design.zoom) as f32,
                ((low[1] + high[1]) * 0.5 * self.design.zoom) as f32,
            );
            self.design.fit = false;
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll != 0. {
                let old = self.design.zoom;
                self.design.zoom = (old * (scroll as f64 * 0.002).exp()).clamp(0.01, 10000.);
                if let Some(mouse) = response.hover_pos() {
                    let offset = mouse - rect.center();
                    self.design.pan =
                        offset - (offset - self.design.pan) * (self.design.zoom / old) as f32;
                }
            }
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            self.design.pan += ui.input(|i| i.pointer.delta());
        }
        let center = rect.center() + self.design.pan;
        let zoom = self.design.zoom;
        let screen = |p: Point2| center + egui::vec2((p[0] * zoom) as f32, (-p[1] * zoom) as f32);
        let world = |p: egui::Pos2| {
            [
                (p.x - center.x) as f64 / zoom,
                -(p.y - center.y) as f64 / zoom,
            ]
        };
        if let Some((texture,corners)) = underlay {
            let mut mesh = egui::Mesh::with_texture(texture);
            for (p,uv) in corners.into_iter().zip([[0.,0.],[1.,0.],[1.,1.],[0.,1.]]) {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos:screen(p), uv:egui::pos2(uv[0],uv[1]), color:egui::Color32::from_white_alpha(145),
                });
            }
            mesh.indices.extend([0,1,2,0,2,3]);
            painter.add(egui::Shape::mesh(mesh));
        }
        let preferred_step = 44.0 / zoom;
        let decade = 10_f64.powf(preferred_step.log10().floor());
        let grid_mm = [1.0, 2.0, 5.0, 10.0].into_iter()
            .map(|factor| factor * decade)
            .find(|&step| step >= preferred_step)
            .unwrap_or(10.0 * decade);
        let grid_step = (grid_mm * zoom) as f32;
        let grid = egui::Stroke::new(1.0_f32, super::theme::BG_CARD);
        let mut x = rect.left() + (center.x - rect.left()).rem_euclid(grid_step);
        while x <= rect.right() {
            painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], grid);
            x += grid_step;
        }
        let mut y = rect.top() + (center.y - rect.top()).rem_euclid(grid_step);
        while y <= rect.bottom() {
            painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], grid);
            y += grid_step;
        }
        let axis = egui::Stroke::new(1.0_f32, super::theme::BORDER_SUBTLE);
        painter.line_segment([egui::pos2(center.x, rect.top()), egui::pos2(center.x, rect.bottom())], axis);
        painter.line_segment([egui::pos2(rect.left(), center.y), egui::pos2(rect.right(), center.y)], axis);
        painter.text(
            rect.right_bottom() - egui::vec2(12.0, 10.0),
            egui::Align2::RIGHT_BOTTOM,
            format!("{grid_mm} mm"),
            egui::FontId::monospace(11.0),
            super::theme::TEXT_MUTED,
        );
        if let openmill_core::StockDef::FixedBox { width, depth, .. } = self.job.stock {
            let sw = width * 0.5;
            let sd = depth * 0.5;
            let stock_rect = egui::Rect::from_two_pos(screen([-sw, sd]), screen([sw, -sd]));
            painter.rect_stroke(
                stock_rect,
                0.0,
                egui::Stroke::new(1.5_f32, super::theme::ACCENT_ORANGE),
            );
        }
        let measuring = self.design.measure.is_some();
        let drawing = self.design.drawing.is_some() && !measuring && self.active_layer_editable();
        let freehand = drawing && self.design.draft.freehand;
        if !drawing && !measuring && !freehand {
            self.handle_2d_manip_hotkeys(ui.ctx());
        }
        if self.design.edit_nodes || drawing || measuring || self.design.selected.len()<2 {
            self.design.strokes.trimming=false;
        }
        if freehand {
            self.freehand_input(ui, rect, world);
        } else {
            self.design.draft.capturing=false;
        }
        let (pointer, alt, dragging) = ui.input(|i| (
            i.pointer.interact_pos(), i.modifiers.alt,
            i.pointer.primary_down() || i.pointer.button_released(egui::PointerButton::Primary),
        ));
        if self.design.edit_nodes && !drawing && !measuring {
            self.design.node_drag.begin_frame(ui, rect);
        } else {
            self.design.node_drag = Default::default();
        }
        let mut snap = pointer.filter(|p| !freehand && rect.contains(*p) && (drawing || measuring || (self.design.edit_nodes && dragging)))
            .map(|p| snap::Snap::new(world(p), zoom, (!alt && self.design.snap_grid).then_some(grid_mm)));
        self.paint_annotations(&painter, rect, screen, snap.as_mut().filter(|_| !alt));
        let mut hit = None;
        for (index, paths) in &drawn {
            let entity = &self.job.vectors.entities[*index];
            let selected = self.design.selected.contains(&entity.id);
            let layer_color = self
                .job
                .vectors
                .layers
                .iter()
                .find(|l| l.id == entity.layer_id)
                .and_then(|l| l.color)
                .map(|[r, g, b]| egui::Color32::from_rgb(r, g, b));
            let (highlight, stroke) = contour_strokes(selected, layer_color);
            for (path_index, points) in paths.iter().enumerate() {
                if let Some(snap) = snap.as_mut().filter(|_| self.design.snap_nodes && !alt) {
                    let path = &entity.paths[path_index];
                    for (n, p) in std::iter::once(path.start).chain(path.segments.iter().map(Curve2::end)).take(path.node_count()).enumerate() {
                        snap.consider(Some((*index, path_index, n)), entity.transform.apply(p));
                    }
                }
                let edges = points.len() - 1 + usize::from(entity.paths[path_index].closed);
                // Paint the entire highlight first so it never covers short segments at joins.
                if let Some(outer) = highlight {
                    for k in 0..edges {
                        painter.line_segment([screen(points[k]), screen(points[(k + 1) % points.len()])], outer);
                    }
                }
                for k in 0..edges {
                    if let Some(snap) = snap.as_mut().filter(|_| self.design.snap_edges && !alt) {
                        snap.edge((*index, path_index), points[k], points[(k + 1) % points.len()]);
                    }
                    let a = screen(points[k % points.len()]);
                    let b = screen(points[(k + 1) % points.len()]);
                    painter.line_segment([a, b], stroke);
                    if let Some(mouse) = response.hover_pos() {
                        if screen_segment_distance(mouse, a, b) < 6. {
                            hit = Some(entity.id.clone());
                        }
                    }
                }
            }
        }
        let gizmo_consumed = self.interact_and_paint_2d_gizmo(ui, &painter, rect, &screen, &world);
        if !self.design.edit_nodes && !drawing && !measuring && !self.design.strokes.trimming && !gizmo_consumed
            && (response.dragged_by(egui::PointerButton::Primary) || response.drag_stopped_by(egui::PointerButton::Primary)) {
            let origin = ui.input(|i|i.pointer.press_origin());
            if let (Some(a),Some(b))=(origin.or(self.design.box_start),pointer) {
                let area=egui::Rect::from_two_pos(a,rect.clamp(b));
                painter.rect(area,0.,egui::Color32::from_rgba_unmultiplied(255,154,40,18),
                    egui::Stroke::new(1.0_f32,theme::ACCENT_AMBER));
                self.design.box_start=Some(a);
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    self.design.box_start=None;
                    if !ui.input(|i|i.modifiers.ctrl) {self.design.selected.clear();}
                    for (index,paths) in &drawn {
                        let id=&self.job.vectors.entities[*index].id;
                        if !self.design.selected.contains(id) && paths.iter().flatten().all(|&p|area.contains(screen(p))) {
                            select(&mut self.design.selected,&self.job.vectors.groups,id,true);
                        }
                    }
                }
            }
        } else {
            self.design.box_start=None;
        }
        if let Some((_,Some(point))) = &self.design.inspection {
            painter.circle_stroke(screen(*point), 10., egui::Stroke::new(3_f32, theme::ACCENT_DANGER));
        }
        let highlight = |p| painter.circle_stroke(screen(p), 6., egui::Stroke::new(2_f32, super::theme::ACCENT_YELLOW));
        let preview = snap.as_mut().and_then(|snap| {
            if !drawing && !measuring { return None; }
            let points = self.design.drawing.as_deref().unwrap_or_default();
            if self.design.snap_nodes && !alt {
                for &p in points {
                    snap.consider(None, p);
                }
            }
            let p = snap.target(None).map(|p| { highlight(p); p }).unwrap_or(snap.raw);
            if measuring { return Some(p); }
            if let Some(&last) = points.last() {
                painter.line_segment([screen(last), screen(p)], egui::Stroke::new(1.5_f32, super::theme::ACCENT_AMBER));
            }
            painter.text(rect.left_bottom() + egui::vec2(12., -10.), egui::Align2::LEFT_BOTTOM,
                format!("X {:.3}   Y {:.3} mm", p[0], p[1]), egui::FontId::monospace(12.), super::theme::ACCENT_YELLOW);
            Some(p)
        });
        if response.clicked() && !freehand && !gizmo_consumed {
            if let Some(mouse) = response.interact_pointer_pos() {
                if self.design.strokes.trimming {
                    let result=self.trim_at_pointer(world(mouse));
                    self.design_result(result);
                } else if let Some(m) = &mut self.design.measure {
                    m.click(preview.unwrap_or_else(|| world(mouse)));
                } else if let Some(drawing) = self.design.drawing.as_mut().filter(|_| drawing) {
                    let point = preview.unwrap_or_else(|| world(mouse));
                    if drawing.last() != Some(&point) {
                        drawing.push(point);
                    }
                } else if let Some(id) = hit {
                    select(
                        &mut self.design.selected,
                        &self.job.vectors.groups,
                        &id,
                        ui.input(|i| i.modifiers.ctrl),
                    );
                } else if !ui.input(|i| i.modifiers.ctrl) {
                    self.design.selected.clear();
                }
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.design.strokes.trimming=false;
            if self.design.measure.take().is_none() {
                self.design.drawing = None;
            }
        }
        if let Some(drawing) = &self.design.drawing {
            for w in drawing.windows(2) {
                painter.line_segment(
                    [screen(w[0]), screen(w[1])],
                    egui::Stroke::new(2_f32, super::theme::ACCENT_AMBER),
                );
            }
            for point in drawing.iter().filter(|_|!freehand) {
                painter.circle_filled(screen(*point), 3.5, super::theme::ACCENT_YELLOW);
            }
        }
        if let Some(m) = &self.design.measure {
            let color = super::theme::ACCENT_YELLOW;
            if let Some(a) = m.start {
                let a = screen(a);
                painter.circle_filled(a, 4., color);
                if let Some(b) = m.end.or(preview) {
                    let b = screen(b);
                    painter.line_segment([a, b], egui::Stroke::new(1.8_f32, color));
                    painter.circle_filled(b, 4., color);
                }
            }
            let lang = self.lang;
            let hint = if m.start.is_none() {
                tr(lang, "Wskaż pierwszy punkt", "Pick first point")
            } else if m.end.is_none() {
                tr(lang, "Wskaż drugi punkt", "Pick second point")
            } else {
                tr(lang, "Kliknij, aby zmierzyć ponownie", "Click to measure again")
            };
            let label = m.readout(preview, self.design.measure_inches)
                .map_or_else(|| hint.to_owned(), |v| format!("{v}\n{hint}"));
            let galley = painter.layout(label, egui::FontId::monospace(13.), color, (rect.width()-40.).max(40.));
            let origin = rect.left_top() + egui::vec2(16., 16.);
            painter.rect_filled(egui::Rect::from_min_size(origin, galley.size()).expand(7.), 5., super::theme::BG_CARD);
            painter.galley(origin, galley, color);
            return;
        }
        self.show_2d_manip_hud(ui.ctx(), rect);
        if !self.design.edit_nodes || drawing || measuring {
            return;
        }
        for (index, _) in drawn {
            let entity = &mut self.job.vectors.entities[index];
            if !self.design.selected.contains(&entity.id)
                || self
                    .job
                    .vectors
                    .layers
                    .iter()
                    .any(|l| l.id == entity.layer_id && l.locked)
            {
                continue;
            }
            let result = nodes::edit(ui, &painter, self.lang, index, entity,
                self.job.vectors.tolerance_mm, screen, snap.as_ref(), &mut self.design.node_drag);
            match result {
                Err(error) => self.design.error = Some(format!("{error:#}")),
                Ok(true) => self.design.error = None,
                Ok(false) => {}
            }
        }
    }
    pub(super) fn import_design_vectors(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let mut options = self.design.import_options.clone();
        options.tolerance_mm = self.job.vectors.tolerance_mm;
        let report = import_vector_file(path, &options)?;
        let ids = report.append_to(&mut self.job.vectors)?;
        self.design.selected = ids
            .into_iter()
            .filter(|id| {
                self.job
                    .vectors
                    .entities
                    .iter()
                    .find(|e| &e.id == id)
                    .is_some_and(|e| {
                        self.job
                            .vectors
                            .layers
                            .iter()
                            .any(|l| l.id == e.layer_id && l.visible)
                    })
            })
            .collect();
        self.design.fit = true;
        self.design.loaded_trace_entity = None;
        self.log.push(format!(
            "{}: {} ({})",
            tr(self.lang, "Zaimportowano obiekty wektorowe", "Imported vector objects"),
            report.entities.len(),
            path.display()
        ));
        for note in report.notes {
            self.log.push(note);
        }
        for warning in report.warnings {
            self.log.push(format!(
                "{}: {warning}",
                tr(self.lang, "Częściowy import wektorów", "Partial vector import")
            ));
        }
        Ok(())
    }
}

fn normalize_cross_section_points(pts: &[[f64; 2]]) -> Vec<(f64, f64)> {
    if pts.len() < 2 {
        return vec![(0.0, 0.0), (1.0, 0.0)];
    }
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for &[x, y] in pts {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let dx = max_x - min_x;
    let dy = max_y - min_y;
    let mut normalized: Vec<(f64, f64)> = if dx >= dy && dx > 1e-6 {
        pts.iter()
            .map(|&[x, y]| (((x - min_x) / dx).clamp(0.0, 1.0), y - min_y))
            .collect()
    } else if dy > 1e-6 {
        pts.iter()
            .map(|&[x, y]| (((y - min_y) / dy).clamp(0.0, 1.0), x - min_x))
            .collect()
    } else {
        let denom = (pts.len() - 1).max(1) as f64;
        pts.iter()
            .enumerate()
            .map(|(i, &[_, y])| (i as f64 / denom, y - min_y))
            .collect()
    };
    normalized.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(first) = normalized.first_mut() {
        first.0 = 0.0;
    }
    if let Some(last) = normalized.last_mut() {
        last.0 = 1.0;
    }
    normalized
}

fn build_two_rail_sections(cross_sections: &[(Vec<Point2>, bool)]) -> Vec<(f64, Vec<(f64, f64)>)> {
    if cross_sections.is_empty() {
        let prof: Vec<(f64, f64)> = (0..=8)
            .map(|i| {
                let t = i as f64 / 8.0;
                (t, (t * std::f64::consts::PI).sin() * 4.0)
            })
            .collect();
        return vec![(0.0, prof)];
    }
    let count = cross_sections.len();
    cross_sections
        .iter()
        .enumerate()
        .map(|(idx, (pts, _))| {
            let station = if count == 1 {
                0.0
            } else {
                idx as f64 / (count - 1) as f64
            };
            (station, normalize_cross_section_points(pts))
        })
        .collect()
}
fn select(selected: &mut Vec<String>, groups:&[Vec<String>], id: &str, multiple: bool) {
    let members = groups.iter().find(|g|g.iter().any(|m|m==id));
    if !multiple {
        selected.clear();
    } else if selected.iter().any(|s|s==id) {
        selected.retain(|s|s!=id && !members.is_some_and(|g|g.contains(s)));
        return;
    }
    selected.push(id.to_owned());
    if let Some(group)=members {
        for m in group {
            if !selected.contains(m) {selected.push(m.clone());}
        }
    }
}

fn screen_segment_distance(point: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let delta = b - a;
    let length = delta.length_sq();
    if length < 1e-12 {
        return point.distance(a);
    }
    let t = ((point - a).dot(delta) / length).clamp(0., 1.);
    point.distance(a + delta * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_rail_sections_normalizes_multiple_cross_sections_and_keeps_2rail_fallback() {
        let fallback = build_two_rail_sections(&[]);
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].0, 0.0);

        let sec_a = (vec![[10.0, 0.0], [15.0, 4.0], [20.0, 0.0]], false);
        let sec_b = (vec![[30.0, 2.0], [25.0, 6.0], [20.0, 2.0]], false);
        let sections = build_two_rail_sections(&[sec_a, sec_b]);
        assert_eq!(sections.len(), 2);
        assert!((sections[0].0 - 0.0).abs() < 1e-9);
        assert!((sections[1].0 - 1.0).abs() < 1e-9);
        for (_, pts) in &sections {
            assert_eq!(pts.first().unwrap().0, 0.0);
            assert_eq!(pts.last().unwrap().0, 1.0);
            assert!(pts.windows(2).all(|w| w[1].0 >= w[0].0));
        }

        let rail_a = vec![[0.0, 0.0], [20.0, 0.0]];
        let rail_b = vec![[0.0, 10.0], [20.0, 10.0]];
        let hf = openmill_core::two_rail_sweep_multi(
            &rail_a,
            &rail_b,
            &sections,
            true,
            [-2.0, -2.0],
            24.0,
            14.0,
            1.0,
        )
        .unwrap();
        assert!(hf.z.iter().any(|&v| v > 2.0));
    }

    #[test]
    fn layer_defaults_and_m4b_files_have_zero_forbidden_colors() {
        let mut app = OpenMillApp::initial_state(None, None);
        app.action_add_registration_dowels().unwrap();
        let dowels = app
            .job
            .vectors
            .layers
            .iter()
            .find(|l| l.name == "Dowels")
            .and_then(|l| l.color)
            .unwrap();
        assert_eq!(dowels, [245, 185, 38]);
        assert!(!theme::is_forbidden_ui_color(
            dowels[0] as f32 / 255.0,
            dowels[1] as f32 / 255.0,
            dowels[2] as f32 / 255.0,
        ));
    }
}
