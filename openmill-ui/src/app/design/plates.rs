use super::*;
use anyhow::{ensure, Result};
use openmill_core::production::plates::PlateTemplate;
use std::io::Write;
use std::path::Path;

pub(super) struct Plates {
    use_loaded: bool,
    template: PlateTemplate,
    data: String,
    delimiter: char,
    variable: String,
    value: String,
    preview: String,
}
impl Default for Plates {
    fn default() -> Self {
        Self {
            use_loaded: false,
            template: Default::default(),
            data: "nazwa\nA\nB".into(),
            delimiter: ';',
            variable: String::new(),
            value: String::new(),
            preview: String::new(),
        }
    }
}

fn read_small(path: &Path) -> Result<String> {
    ensure!(
        std::fs::metadata(path)?.len() <= 1_048_576,
        "Maximum file size is 1 MiB"
    );
    Ok(std::fs::read_to_string(path)?)
}
#[derive(serde::Serialize, serde::Deserialize)]
struct PlateFile {
    openmill_plate_version: u16,
    template: PlateTemplate,
}
fn export(path: &Path, t: &PlateTemplate) -> Result<()> {
    t.capacity()?;
    let data = serde_json::to_vec(&PlateFile {
        openmill_plate_version: 1,
        template: t.clone(),
    })?;
    ensure!(data.len() <= 1_048_576, "Template exceeds 1 MiB");
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    file.write_all(&data)?;
    Ok(())
}
fn import(path: &Path) -> Result<PlateTemplate> {
    let saved: PlateFile = serde_json::from_str(&read_small(path)?)?;
    ensure!(
        saved.openmill_plate_version == 1,
        "Unknown plate template version"
    );
    let template = saved.template;
    template.capacity()?;
    Ok(template)
}

impl OpenMillApp {
    fn select_sheet(&mut self, layer: &str) {
        let doc = &mut self.job.vectors;
        if !doc.plates.sheets.iter().any(|s| s.layer == layer) {
            return;
        }
        for l in &mut doc.layers {
            if doc.plates.sheets.iter().any(|s| s.layer == l.id) {
                l.visible = l.id == layer;
            }
        }
        self.design.layer = layer.to_owned();
        self.design.selected.clear();
        self.design.fit = true;
    }

    fn generate_plates(&mut self, preview_only: bool) -> Result<()> {
        let state = &mut self.design.plates;
        let t = &state.template;
        let doc = &mut self.job.vectors;
        let labels = t.expand(&state.data, state.delimiter, &doc.plates.variables)?;
        let [cols, rows] = t.capacity()?;
        let capacity = cols.saturating_mul(rows);
        let count = labels.len().div_ceil(capacity);
        state.preview = format!(
            "{} × {} · {} {} · {} {}\n{}",
            cols,
            rows,
            labels.len(),
            tr(self.lang, "szt.", "pcs"),
            count,
            tr(self.lang, "ark.", "sheets"),
            labels
                .iter()
                .take(3)
                .map(|s| s.chars().take(64).collect::<String>())
                .collect::<Vec<_>>()
                .join(" / ")
        );
        if !preview_only {
            let font = if state.use_loaded {
                Some(
                    self.design
                        .lettering
                        .loaded
                        .as_ref()
                        .ok_or_else(|| {
                            anyhow::anyhow!(tr(
                                self.lang,
                                "Wybierz font w panelu tekstu.",
                                "Select a font in the text panel."
                            ))
                        })?,
                )
            } else {
                None
            };
            let ids = t.generate(doc, &labels, font)?;
            self.select_sheet(&ids[0]);
        }
        Ok(())
    }

    pub(super) fn plate_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let has_existing_plates = !self.job.vectors.plates.sheets.is_empty()
            || !self.job.vectors.plates.templates.is_empty()
            || !self.job.vectors.plates.variables.is_empty();
        if !theme::should_show_setting(self.ui_mode, theme::UiMode::Advanced, has_existing_plates) {
            return;
        }
        ui.collapsing(tr(lang,"Tabliczki i arkusze","Plates and sheets"),|ui| {
            ui.horizontal(|ui| {
                theme::tier_badge(ui, theme::UiMode::Advanced, lang);
                ui.weak(tr(lang, "Produkcja tabliczek seryjnych", "Serial plate production"))
                    .on_hover_text(tooltips::tip_for("design_serial_plates", lang));
            });
            let mut active=None;
            let doc=&self.job.vectors;
            if !doc.plates.sheets.is_empty() {
                ui.label(tr(lang,"Wybierz arkusz serii","Select a batch sheet"));
                egui::ScrollArea::vertical().id_salt("batch-sheets").max_height(105.).show(ui,|ui|{
                    for s in &doc.plates.sheets {
                        let Some(layer)=doc.layers.iter().find(|l|l.id==s.layer) else{continue};
                        if ui.selectable_label(layer.visible,format!("{} · {} × {}",layer.name,s.size[0],s.size[1])).clicked(){active=Some(s.layer.clone());}
                    }
                });
            }
            if let Some(id)=active {self.select_sheet(&id);}
            let state=&mut self.design.plates;
            let doc=&mut self.job.vectors;
            let library=&mut doc.plates;
            let t=&mut state.template;
            ui.label(tr(lang,"Nazwa szablonu","Template name"));
            ui.text_edit_singleline(&mut t.name);
            ui.collapsing(tr(lang,"Biblioteka szablonów","Template library"),|ui|{
                for (name,tpl) in &library.templates {
                    if ui.button(name).clicked(){*t=tpl.clone();state.preview.clear();}
                }
                let exists=library.templates.contains_key(&t.name);
                let label=if exists {tr(lang,"Zaktualizuj w OMP","Update in OMP")}else{tr(lang,"Dodaj do OMP","Add to OMP")};
                if ui.button(label).clicked(){
                    let result=(||->Result<()>{
                        t.capacity()?;
                        ensure!(
                            exists || library.templates.len()<100,
                            tr(lang, "Maksymalnie 100 szablonów.", "Maximum 100 templates")
                        );
                        library.templates.insert(t.name.clone(),t.clone());
                        Ok(())
                    })();
                    self.design.error=result.err().map(|e|e.to_string());
                }
                ui.horizontal_wrapped(|ui|{
                    if ui.button(tr(lang,"Wczytaj plik","Open file")).clicked(){
                        if let Some(path)=rfd::FileDialog::new().add_filter("OpenMill", &["omplate"]).pick_file(){
                            match import(&path){Ok(v)=>{*t=v;state.preview.clear();self.design.error=None;},Err(e)=>self.design.error=Some(e.to_string())}
                        }
                    }
                    if ui.button(tr(lang,"Zapisz nowy plik","Save new file")).clicked(){
                        if let Some(path)=rfd::FileDialog::new().add_filter("OpenMill",&["omplate"]).set_file_name("template.omplate").save_file(){
                            self.design.error=export(&path,t).err().map(|e|e.to_string());
                        }
                    }
                });
                ui.weak(tr(lang,"Plik zawiera wzór i styl. Dane wierszy i wartości zmiennych zostają w projekcie lub w tabeli źródłowej.",
                    "The file holds the pattern and style. Row data and variable values are separate."));
            });
            ui.weak(tr(lang,"Użyj nazw kolumn w nawiasach klamrowych. {nr} wstawia numer kolejny.","Use column names in braces. {nr} inserts a serial number."));
            ui.add(egui::TextEdit::multiline(&mut t.pattern).desired_rows(2));
            if let Some(e)=doc.entities.iter().find(|e|self.design.selected.len()==1 && e.id==self.design.selected[0]){
                if let Some(src)=&e.source_text {
                    if ui.button(tr(lang,"Styl z zaznaczonego napisu","Use selected lettering style")).clicked(){
                        t.height=src.options.height_mm;
                        t.style=Some(src.as_ref().into());
                    }
                }
            }
            if let Some(font)=&self.design.lettering.loaded {
                ui.checkbox(&mut state.use_loaded,format!("{} · {}",tr(lang,"Zastosuj do tej serii","Use for this batch"),font.label()));
            }else {state.use_loaded=false;}
            if t.style.is_some(){
                ui.weak(tr(lang,"Używany jest zapisany styl prostego napisu. Font z OMP ma ograniczony zestaw znaków.","Uses a straight lettering style. An OMP font contains a subset of characters."));
                if ui.button(tr(lang,"Przywróć styl domyślny","Use default style")).clicked(){t.style=None;}
            }
            ui.collapsing(tr(lang,"Zmienne dokumentu","Document variables"),|ui|{
                let mut remove=None;
                for (k,v) in &library.variables {
                    ui.horizontal_wrapped(|ui|{
                        if ui.selectable_label(false,format!("{{{k}}} = {v}")).clicked(){state.variable=k.clone();state.value=v.clone();}
                        if ui.small_button("×").clicked(){remove=Some(k.clone());}
                    });
                }
                if let Some(k)=remove {library.variables.remove(&k);}
                ui.add(egui::TextEdit::singleline(&mut state.variable).hint_text(tr(lang,"Nazwa","Name")));
                ui.add(egui::TextEdit::singleline(&mut state.value).hint_text(tr(lang,"Wartość","Value")));
                if ui.button(tr(lang,"Ustaw zmienną","Set variable")).clicked(){
                    let mut updated=library.clone();
                    updated.variables.insert(state.variable.trim().to_owned(),state.value.clone());
                    match updated.validate(&doc.layers){
                        Ok(())=>{library.variables=updated.variables;self.design.error=None;},
                        Err(e)=>self.design.error=Some(e.to_string()),
                    }
                }
            });
            ui.horizontal_wrapped(|ui|{
                ui.label(tr(lang,"Od numeru","Start number"));
                ui.add(egui::DragValue::new(&mut t.first_number));
                ui.label(tr(lang,"Cyfry","Digits"));
                ui.add(egui::DragValue::new(&mut t.digits).range(1..=10));
            });
            for (p,pl,en) in [(&mut t.sheet,"Arkusz","Sheet"),(&mut t.plate,"Tabliczka","Plate")]{
                ui.horizontal_wrapped(|ui|{
                    ui.label(tr(lang,pl,en));
                    for v in p {ui.add(egui::DragValue::new(v).speed(0.5).range(0.01..=1e6).suffix(" mm"));}
                });
            }
            for (v,pl,en) in [(&mut t.gap,"Odstęp","Gap"),(&mut t.margin,"Margines arkusza","Sheet margin"),(&mut t.padding,"Margines napisu","Text inset"),(&mut t.height,"Wysokość liter","Letter height")]{
                ui.horizontal_wrapped(|ui|{
                    ui.label(tr(lang,pl,en));
                    ui.add(egui::DragValue::new(v).speed(0.1).range(0. ..=1000.).suffix(" mm"));
                });
            }
            ui.checkbox(&mut t.border,tr(lang,"Dodaj prostokąt tabliczki","Add plate outline"));
            ui.weak(tr(lang,"Układ względem środka arkusza. Rozmiar półfabrykatu i operacje CAM pozostają bez zmian.",
                "Layout is sheet-centred. Stock dimensions and CAM operations are unchanged."));
            ui.horizontal_wrapped(|ui|{
                if ui.button(tr(lang,"Wczytaj CSV / TSV","Load CSV / TSV")).clicked(){
                    if let Some(path)=rfd::FileDialog::new().add_filter("UTF-8",&["csv","tsv","txt"]).pick_file(){
                        match read_small(&path) {
                            Ok(data)=>{
                                let header=data.lines().next().unwrap_or("");
                                state.delimiter=if header.contains('\t'){'\t'}else if header.contains(';'){';'}else{','};
                                state.data=data;state.preview.clear();self.design.error=None;
                            }
                            Err(e)=>self.design.error=Some(e.to_string())
                        }
                    }
                }
                for (d,name) in [(';',";"),(',',","),('\t',"Tab")] {ui.selectable_value(&mut state.delimiter,d,name);}
            });
            ui.weak(tr(lang,"Pierwszy wiersz to nagłówek. Jeden rekord w wierszu.","First row is the header. One record per line."));
            ui.add(egui::TextEdit::multiline(&mut state.data).desired_rows(4).char_limit(1_048_576));
            ui.horizontal_wrapped(|ui|{
                for (preview,pl,en) in [(true,"Sprawdź dane","Check data"),(false,"Utwórz serię","Create batch")] {
                    if ui.button(tr(lang,pl,en)).clicked(){
                        self.design.plates.preview.clear();
                        let result=self.generate_plates(preview);
                        self.design_result(result);
                    }
                }
            });
            ui.label(&self.design.plates.preview);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exporting_a_style_omits_the_source_label_and_baseline() {
        let mut src = openmill_core::geometry2d::typeset::TextSource::default();
        src.options.text = "ORIGINAL_PRIVATE_LABEL".into();
        src.guide = vec![[1., 2.], [10., 15.]];
        let t = PlateTemplate {
            style: Some((&src).into()),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("style.omplate");
        export(&path, &t).unwrap();
        let data = read_small(&path).unwrap();
        assert!(!data.contains(&src.options.text) && !data.contains("guide"));
        assert_eq!(import(&path).unwrap(), t);
        std::fs::write(&path, b"{}").unwrap();
        assert!(import(&path).is_err());
    }

    #[test]
    fn local_template_omp_sheets_and_one_step_undo() {
        let mut app = OpenMillApp::initial_state(None, None);
        let t = PlateTemplate {
            pattern: "{firma} {nr} {nazwa}".into(),
            sheet: [80., 40.],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("series.omplate");
        export(&file, &t).unwrap();
        assert!(export(&file, &t).is_err());
        app.design.plates.template = import(&file).unwrap();
        assert_eq!(app.design.plates.template, t);
        let stamp = app.job.toolpath_snapshot().unwrap();
        app.job
            .vectors
            .plates
            .templates
            .insert(t.name.clone(), t.clone());
        app.job
            .vectors
            .plates
            .variables
            .insert("firma".into(), "OM".into());
        assert_eq!(app.job.toolpath_snapshot().unwrap(), stamp);
        app.history.reset(&app.job);
        app.generate_plates(true).unwrap();
        assert!(app.job.vectors.entities.is_empty());
        app.generate_plates(false).unwrap();
        assert_eq!(app.job.vectors.layers.len(), 3);
        assert_eq!(app.job.vectors.entities[2].name, "OM 002 B");
        let layer = app.job.vectors.layers[2].id.clone();
        let bundle = dir.path().join("series.omp");
        crate::bundle::save_bundle(&bundle, &app.job, None).unwrap();
        let job = crate::bundle::load_bundle(&bundle).unwrap().job;
        assert_eq!(job.vectors.plates.templates[&t.name], t);
        assert_eq!(job.vectors.plates.variables["firma"], "OM");
        assert_eq!(job.vectors.plates.sheets[1].layer, layer);
        assert!(app.history.undo(&mut app.job));
        assert!(app.job.vectors.entities.is_empty() && app.job.vectors.plates.sheets.is_empty());
        assert!(app.history.redo(&mut app.job));
        app.select_sheet(&layer);
        assert!(app.job.vectors.layers[2].visible && !app.job.vectors.layers[1].visible);
        assert!(app.job.vectors.layers[0].visible);
    }
}
