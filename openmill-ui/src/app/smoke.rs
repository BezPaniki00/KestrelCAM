//! Repeatable native GUI smoke test, using the application's own screenshot
//! event. Use --smoke-test to capture and exit, or --preview-demo to leave
//! the generated project open in the simulation workspace after capture.
use super::*;
use std::io::Write;

pub(super) struct SmokeTest {
    output: PathBuf,
    started: std::time::Instant,
    frames: usize,
    phase: i32,
    requested: bool,
    imported_source: Option<String>,
    bitmap_source: Option<PathBuf>,
    fixture_editor: bool,
    target_collision: bool,
    stock_collision: bool,
    fixture_collision: bool,
    axis_overtravel: bool,
    machine_collision: bool,
    verification_started: bool,
    keep_open: bool,
}

impl OpenMillApp {
    pub fn start_smoke_test(
        &mut self,
        bundle: &std::path::Path,
        output: PathBuf,
        keep_open: bool,
    ) -> anyhow::Result<()> {
        std::fs::create_dir_all(&output)?;
        let loaded = crate::bundle::load_bundle(bundle)?;
        self.job = loaded.job;
        self.model = loaded.model;
        self.imported_model = loaded.model_blob;
        self.model_sources = Default::default();
        if let (Some(blob), Some(model)) = (&self.imported_model, &self.model) {
            self.model_sources.remember(&mut self.job, blob, model);
        }
        self.recovery_offer = None;
        self.wizard.open = false;
        self.wizard.active_guide = None;
        self.on_job_replaced();
        if let Some(model) = &self.model {
            self.camera
                .focus_on_aabb(model.aabb.mins.into(), model.aabb.maxs.into());
        }
        let imported_source = std::env::var_os("OPENMILL_SMOKE_VECTOR_SOURCE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let bitmap_source = std::env::var_os("OPENMILL_SMOKE_BITMAP_SOURCE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        if let Some(source) = &bitmap_source {
            self.prepare_trace_smoke(source)?;
        } else if let Some(source) = &imported_source {
            self.import_design_vectors(source)?;
        }
        if bitmap_source.is_some() || imported_source.is_some() {
            let ids = self.design.selected.clone();
            self.job.vectors.region(&ids)?;
            let tool_id = self
                .job
                .tools
                .iter()
                .find(|t| matches!(t.shape, ToolShape::ChamferMill { .. }))
                .map(|t| t.id)
                .ok_or_else(|| anyhow::anyhow!("Smoke vector import needs a V-bit"))?;
            let params = OutlineVCarveParams {
                vector_ids: ids,
                reference_z: self.model.as_ref().map_or(0., |m| m.aabb.maxs.z as f64),
                ..Default::default()
            };
            let operation = self
                .job
                .operations
                .first_mut()
                .ok_or_else(|| anyhow::anyhow!("Smoke fixture needs an operation"))?;
            operation.strategy = "Outline V-Carve".into();
            operation.tool_id = tool_id;
            operation.params = serde_json::to_value(params)?;
            operation.name = if bitmap_source.is_some() {
                "Traced bitmap V-carve"
            } else {
                "Imported SVG/DXF V-carve"
            }
            .into();
        }
        let smoke_selection = self
            .job
            .operations
            .first()
            .and_then(|op| op.params.get("vector_ids"))
            .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
            .unwrap_or_else(|| {
                self.job
                    .vectors
                    .entities
                    .iter()
                    .map(|e| e.id.clone())
                    .collect()
            });
        if let Ok(world) = std::env::var("OPENMILL_SMOKE_PROJECTION_FACE") {
            let point: [f32; 3] = serde_json::from_str(&world)?;
            let rect = egui::Rect::from_min_size(egui::pos2(281.,76.),egui::vec2(920.,710.));
            let angles = (self.camera.azimuth, self.camera.elevation);
            self.camera.view_top();
            self.switch_workflow_tab(AppTab::Manufacturing);
            self.selected_op = Some(0);
            let op = self.job.operations.first().ok_or_else(||anyhow::anyhow!("No operation to target"))?;
            self.projection_picker.pending = Some(op.id.clone());
            let click = self.camera.project_to_screen(point, rect).ok_or_else(||anyhow::anyhow!("Cannot project face pick"))?;
            self.pick_projection_face(click,rect)?;
            (self.camera.azimuth, self.camera.elevation) = angles;
            let expected = self.job.operations[0].params["surface_projection"]["face"].clone();
            anyhow::ensure!(expected.is_object(), "Missing projection face after pick");
            let path = output.join("selected.omp");
            crate::bundle::save_bundle(&path, &self.job, self.imported_model.as_ref())?;
            eprintln!("Restoring saved projection selection");
            let loaded = crate::bundle::load_bundle(&path)?;
            anyhow::ensure!(loaded.job.operations[0].params["surface_projection"]["face"] == expected, "Lost projection face during save");
            self.replace_document(loaded.job, loaded.model_blob, loaded.model);
            eprintln!("Projection selection restored");
        }
        self.history.reset(&self.job);
        self.selected_op = Some(0);
        let has_model = self.model.is_some();
        let original = self.job.model_position;
        self.job.model_position[0] += 3.;
        self.job.stock = StockDef::BoundingBox { margin: [8.; 3] };
        anyhow::ensure!(self.history.undo(&mut self.job), "GUI undo failed");
        self.on_job_replaced();
        anyhow::ensure!(
            !has_model
                || self
                    .model
                    .as_ref()
                    .is_some_and(|model| model.position == nalgebra::Vector3::from(original)),
            "Undo did not restore CPU model"
        );
        anyhow::ensure!(self.history.redo(&mut self.job), "GUI redo failed");
        self.on_job_replaced();
        anyhow::ensure!(
            !has_model
                || self
                    .model
                    .as_ref()
                    .is_some_and(|model| model.position.x == original[0] + 3.),
            "Redo did not restore CPU model"
        );
        anyhow::ensure!(self.history.undo(&mut self.job), "GUI final undo failed");
        self.on_job_replaced();
        self.selected_op = Some(0);
        self.active_tab = AppTab::Manufacturing;
        let has_vectors = !self.job.vectors.entities.is_empty();
        if has_vectors {
            let index = self
                .job
                .vectors
                .entities
                .iter()
                .position(|e| smoke_selection.first() == Some(&e.id))
                .unwrap_or(0);
            let original = self.job.vectors.entities[index].transform;
            let source_curves = self.job.vectors.entities[index].paths.clone();
            self.job.vectors.entities[index].transform.0[4] += 2.;
            self.job.vectors.entities[index].revision += 1;
            anyhow::ensure!(self.history.undo(&mut self.job), "Vector undo failed");
            self.on_job_replaced();
            anyhow::ensure!(
                self.job.vectors.entities[index].transform == original
                    && self.job.vectors.entities[index].paths == source_curves,
                "Vector undo changed the source curve"
            );
            anyhow::ensure!(self.history.redo(&mut self.job), "Vector redo failed");
            self.on_job_replaced();
            anyhow::ensure!(
                self.job.vectors.entities[index].transform.0[4] == original.0[4] + 2.,
                "Vector redo lost the edit"
            );
            anyhow::ensure!(self.history.undo(&mut self.job), "Final vector undo failed");
            self.on_job_replaced();
            self.design.selected = smoke_selection;
            self.active_tab = AppTab::Design;
        }
        self.autosave = Autosave::new(&self.job);
        eprintln!("Starting CAM generation");
        self.action_generate_all();
        self.smoke_test = Some(SmokeTest {
            output,
            started: std::time::Instant::now(),
            frames: 0,
            phase: if bitmap_source.is_some() {
                -3
            } else if has_vectors {
                -1
            } else {
                0
            },
            requested: false,
            imported_source: imported_source.map(|p| p.to_string_lossy().into_owned()),
            bitmap_source,
            fixture_editor: std::env::var_os("OPENMILL_SMOKE_FIXTURE_EDITOR").is_some(),
            target_collision: std::env::var_os("OPENMILL_SMOKE_TARGET_COLLISION").is_some(),
            stock_collision: std::env::var_os("OPENMILL_SMOKE_STOCK_COLLISION").is_some(),
            fixture_collision: std::env::var_os("OPENMILL_SMOKE_FIXTURE_COLLISION").is_some(),
            axis_overtravel: std::env::var_os("OPENMILL_SMOKE_AXIS_OVERTRAVEL").is_some(),
            machine_collision: std::env::var_os("OPENMILL_SMOKE_MACHINE_COLLISION").is_some(),
            verification_started: false,
            keep_open,
        });
        Ok(())
    }

    pub(super) fn tick_smoke_test(&mut self, ctx: &egui::Context) {
        let Some(mut smoke) = self.smoke_test.take() else {
            return;
        };
        smoke.frames += 1;
        let export_stock = std::env::var_os("OPENMILL_SMOKE_EXPORT_STL").is_some();
        let compare_stock = std::env::var_os("OPENMILL_SMOKE_DEVIATION").is_some();
        let preview_depths = std::env::var_os("OPENMILL_SMOKE_PREVIEW_DEPTHS").is_some();
        let result = (|| -> anyhow::Result<bool> {
            // Closed-mesh sampling and GPU readback can dominate this run.
            let deadline = if compare_stock { 180 } else { 90 };
            anyhow::ensure!(
                smoke.started.elapsed().as_secs() < deadline,
                "GUI smoke test timed out"
            );
            if self.generation.is_some() || self.stock_mask_task.is_some() || smoke.frames < 5 {
                return Ok(false);
            }
            if smoke.phase < 0 && smoke.bitmap_source.is_some() && !self.trace_smoke_ready()? {
                return Ok(false);
            }
            if smoke.phase == 0 && !self.toolpaths.iter().flatten().any(|path| !path.is_empty()) {
                anyhow::bail!(
                    "{}",
                    self.generation_problem
                        .as_deref()
                        .unwrap_or("GUI generation produced no paths")
                );
            }
            if smoke.phase == 1
                && (self.pending_voxel_replay.is_some()
                    || self.sim_prev_progress < self.sim_progress as f64)
            {
                return Ok(false);
            }
            let fault_navigation = smoke.fixture_collision || smoke.axis_overtravel || smoke.machine_collision
                || smoke.target_collision || smoke.stock_collision;
            if smoke.phase == 1 && self.sim_progress == 0. && !fault_navigation {
                self.sim_progress = 0.4;
                return Ok(false);
            }
            if smoke.phase == 1 && compare_stock && self.deviation.report.is_none() {
                if let Some(error) = &self.deviation.error {
                    anyhow::bail!("Stock comparison failed: {error}");
                }
                if !self.deviation.busy() {
                    self.verify_mode = true;
                    self.begin_stock_comparison(true)?;
                }
                return Ok(false);
            }
            if !smoke.requested {
                eprintln!("Preparing capture for phase {}", smoke.phase);
                if smoke.phase == 0 {
                    if std::env::var_os("OPENMILL_SMOKE_PROJECTION_FACE").is_some() {
                        anyhow::ensure!(self.projection_picker.showing(), "Projection highlight was not restored after undo/redo");
                    }
                    if smoke.fixture_editor {
                        if self.active_tab != AppTab::Setup {
                            self.run_fixture_editor_smoke(&smoke.output)?;
                            return Ok(false);
                        }
                    } else {
                        if fault_navigation {
                            if !smoke.verification_started {
                                self.action_verify();
                                anyhow::ensure!(self.nc_check.is_some(), "Expected an NC verification worker");
                                smoke.verification_started = true;
                                return Ok(false);
                            }
                            if self.nc_check.is_some() {
                                return Ok(false);
                            }
                            use super::contacts::ContactTarget;
                            let contact = self.verified_contact.as_ref()
                                .ok_or_else(|| anyhow::anyhow!("Expected a verified motion marker"))?;
                            anyhow::ensure!(match contact.target {
                                ContactTarget::Part => smoke.target_collision,
                                ContactTarget::Stock => smoke.stock_collision,
                                ContactTarget::Fixture(_) => smoke.fixture_collision,
                                ContactTarget::Travel(_) => smoke.axis_overtravel,
                                ContactTarget::Machine { .. } => smoke.machine_collision,
                            }, "Marker does not match the expected collision");
                        }
                        self.focus_selected_toolpath();
                    }
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
                smoke.requested = true;
                return Ok(false);
            }
            let screenshot = ctx.input(|i| {
                i.events.iter().find_map(|event| {
                    if let egui::Event::Screenshot { image, .. } = event {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            let Some(image) = screenshot else {
                return Ok(false);
            };
            let name = match smoke.phase {
                -3 => "bitmap-beginner.ppm",
                -2 => "bitmap-advanced.ppm",
                -1 => "design.ppm",
                0 => "plan.ppm",
                _ => "simulation.ppm",
            };
            let mut file = std::fs::File::create(smoke.output.join(name))?;
            write!(file, "P6\n{} {}\n255\n", image.size[0], image.size[1])?;
            let bytes: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|p| {
                    let c = p.to_array();
                    [c[0], c[1], c[2]]
                })
                .collect();
            file.write_all(&bytes)?;
            if smoke.phase < -1 {
                smoke.phase += 1;
                self.ui_mode = if smoke.phase == -2 {
                    theme::UiMode::Advanced
                } else {
                    theme::UiMode::Expert
                };
                smoke.frames = 0;
                smoke.requested = false;
                return Ok(false);
            }
            if smoke.phase == -1 {
                self.ui_mode = theme::UiMode::default();
                self.active_tab = AppTab::Manufacturing;
                smoke.phase = 0;
                smoke.frames = 0;
                smoke.requested = false;
                return Ok(false);
            }
            if smoke.phase == 0 {
                self.switch_workflow_tab(AppTab::Simulate);
                if fault_navigation {
                    self.focus_verified_contact();
                    if smoke.machine_collision {
                        anyhow::ensure!(
                            self.show_machine_bodies && self.focused_machine_contact().is_some()
                                && self.sim_show_tool == self.verified_contact.as_ref().is_some_and(|c| c.part.is_some()),
                            "Contact navigation did not expose the correct machine geometry",
                        );
                    } else {
                        anyhow::ensure!(
                            (!smoke.fixture_collision || self.show_fixtures) && self.sim_show_tool && !self.sim_playing,
                            "Contact navigation did not expose the relevant geometry",
                        );
                    }
                } else {
                    self.sim_progress = if smoke.keep_open || export_stock || compare_stock || preview_depths { 1.0 } else { 0.4 };
                }
                self.sim_show_path = !smoke.keep_open && !fault_navigation && !preview_depths && !export_stock;
                self.sim_prev_progress = 0.;
                self.update_sim_gcode();
                self.update_sim_viewport();
                smoke.phase = 1;
                smoke.frames = 0;
                smoke.requested = false;
                return Ok(false);
            }
            let paths: Vec<_> = self.toolpaths.iter().flatten().cloned().collect();
            anyhow::ensure!(!paths.is_empty(), "GUI generation produced no paths");
            let issues = openmill_core::verify::verify_toolpath_data_for_job(
                &paths,
                &self.job,
                self.model.as_ref(),
            );
            anyhow::ensure!(
                !has_errors(&issues),
                "GUI generated invalid paths: {issues:?}"
            );
            let rotary = openmill_post::requires_rotary(&paths);
            let mut posts_checked = Vec::new();
            let mut posts_rejected = Vec::new();
            let mut stock_audits = std::collections::BTreeMap::new();
            let mut assembly_contacts = std::collections::BTreeMap::new();
            let selected_post = std::env::var("OPENMILL_SMOKE_POST").ok();
            anyhow::ensure!(
                selected_post.as_deref().is_none_or(|name| openmill_post::POST_PROCESSOR_NAMES.contains(&name)),
                "Unknown controller in OPENMILL_SMOKE_POST"
            );
            for name in openmill_post::POST_PROCESSOR_NAMES {
                if selected_post.as_deref().is_some_and(|selected| selected != *name) {
                    continue;
                }
                let post = openmill_post::get_post(name);
                let program = super::file_actions::build_nc_program(
                    post.as_ref(),
                    &self.job,
                    self.model.as_ref(),
                    &self.toolpaths,
                );
                if smoke.fixture_collision && !(selected_post.is_none() && *name == "GRBL" && rotary) {
                    let error = program.err().ok_or_else(|| anyhow::anyhow!("{name} accepted an NC program with a fixture collision"))?;
                    anyhow::ensure!(
                        error.downcast_ref::<openmill_core::surface::fixture_sweep::FixtureContact>().is_some()
                            && error.downcast_ref::<openmill_post::PostedMotionSite>().is_some(),
                        "Unexpected {name} fixture diagnostic: {error:#}"
                    );
                    posts_rejected.push(*name);
                    continue;
                }
                if smoke.axis_overtravel && !(selected_post.is_none() && *name == "GRBL" && rotary) {
                    let error = program.err().ok_or_else(|| anyhow::anyhow!("{} accepted an out-of-range program", name))?;
                    anyhow::ensure!(
                        error.downcast_ref::<openmill_core::surface::axis_travel::AxisTravelViolation>().is_some()
                            && error.downcast_ref::<openmill_post::PostedMotionSite>().is_some(),
                        "Unexpected {name} axis travel diagnostic: {error:#}"
                    );
                    posts_rejected.push(*name);
                    continue;
                }
                if smoke.machine_collision && !(selected_post.is_none() && *name == "GRBL" && rotary) {
                    let error = program.err().ok_or_else(|| anyhow::anyhow!("{name} accepted a machine body collision"))?;
                    anyhow::ensure!(
                        error.downcast_ref::<openmill_core::surface::machine_sweep::MachineContact>().is_some()
                            && error.downcast_ref::<openmill_post::PostedMotionSite>().is_some(),
                        "Unexpected {name} machine collision diagnostic: {error:#}"
                    );
                    posts_rejected.push(*name);
                    continue;
                }
                if selected_post.is_none() && *name == "GRBL" && rotary {
                    let error = program.err().ok_or_else(|| {
                        anyhow::anyhow!("GRBL unexpectedly accepted a rotary program")
                    })?;
                    let reason = format!("{error:#}");
                    anyhow::ensure!(
                        reason.contains("GRBL supports XYZ with vertical tool axis")
                            || reason.contains("GRBL cannot emit rotary joints"),
                        "Unexpected GRBL error: {error:#}"
                    );
                    posts_rejected.push(*name);
                    continue;
                }
                if smoke.target_collision || smoke.stock_collision {
                    let error = program.err().ok_or_else(||anyhow::anyhow!("{name} accepted a tool assembly collision"))?;
                    let site = error.downcast_ref::<openmill_post::PostedMotionSite>()
                        .ok_or_else(||anyhow::anyhow!("{name} has no motion location: {error:#}"))?;
                    let (part,location,rapid) = if smoke.target_collision {
                        let hit = error.downcast_ref::<openmill_core::surface::part_sweep::PartContact>()
                            .ok_or_else(||anyhow::anyhow!("Unexpected {name} target diagnostic: {error:#}"))?;
                        (hit.part,hit.location,hit.rapid)
                    } else {
                        let hit = error.downcast_ref::<openmill_core::surface::stock_sweep::StockContact>()
                            .ok_or_else(||anyhow::anyhow!("Unexpected {name} stock diagnostic: {error:#}"))?;
                        (hit.part,hit.location,hit.rapid)
                    };
                    assembly_contacts.insert(*name,serde_json::json!({
                        "component":part.to_string(),"location_mm":<[f64;3]>::from(location),
                        "rapid":rapid,"block":site.block,"tool":site.tool_id,
                        "path":site.path_index,"point":site.point_index
                    }));
                    posts_rejected.push(*name);
                    continue;
                }
                let program = program?;
                stock_audits.insert(*name, program.stock);
                std::fs::write(smoke.output.join(format!("{name}.nc")), program.text)?;
                posts_checked.push(*name);
            }
            if export_stock {
                self.export_carved_stock_to(&smoke.output.join("stock.stl"))?;
            }
            if preview_depths || export_stock {
                std::fs::write(smoke.output.join("toolpaths.json"), serde_json::to_vec(&paths)?)?;
            }
            if preview_depths {
                let viewport = self.viewport.as_ref().ok_or_else(|| anyhow::anyhow!("Missing viewport"))?;
                let render = self.render_state.as_ref().ok_or_else(|| anyhow::anyhow!("Missing renderer"))?;
                let (size, depths) = viewport.snapshot_preview_depths(&render.device, &render.queue)?;
                let bounds = viewport.stock_bounds.ok_or_else(|| anyhow::anyhow!("Missing stock bounds"))?;
                anyhow::ensure!(depths.iter().all(|z| z.is_finite() && *z >= 0.), "Invalid simulated depth");
                std::fs::write(smoke.output.join("depths.f32"), bytemuck::cast_slice(&depths))?;
                std::fs::write(smoke.output.join("depths.json"), serde_json::to_vec_pretty(
                    &serde_json::json!({"size":size,"bounds_mm":bounds,"progress":self.sim_prev_progress})
                )?)?;
            }
            let errors = crate::errors::global().snapshot();
            anyhow::ensure!(errors.is_empty(), "Renderer errors: {errors:?}");
            std::fs::write(
                smoke.output.join("setup-sheet.html"),
                crate::setup_sheet::render_html(&self.job, &self.toolpaths, &self.job_timing),
            )?;
            let timing = self.job_timing.total().map(|total| serde_json::json!({
                "cut_minutes": total.cut_minutes,
                "rapid_minutes": total.rapid_minutes,
                "dwell_minutes": total.dwell_minutes,
                "tool_change_minutes": total.tool_change_minutes,
                "tool_changes": total.tool_changes,
                "total_minutes": total.total_minutes(),
                "rapid_distance_mm": total.rapid_distance_mm,
                "cut_distance_mm": total.cut_distance_mm,
                "machining_passes": total.machining_passes,
                "feed_runs": total.feed_runs,
            }));
            let operation_passes: Vec<_> = (0..self.job.operations.len()).map(|index| {
                match self.job_timing.operation(index) {
                    crate::setup_sheet::OperationTiming::Ready(metrics) => Some(serde_json::json!({
                        "machining_passes": metrics.machining_passes,
                        "feed_runs": metrics.feed_runs,
                    })),
                    _ => None,
                }
            }).collect();
            let fixture_contact = self.verified_contact.as_ref().and_then(|contact| {
                let fixture = contact.fixture_index()?;
                let site = contact.site.as_ref()?;
                Some(serde_json::json!({
                    "fixture": self.job.fixtures[fixture].name,
                    "fixture_index": fixture,
                    "location_mm": <[f64; 3]>::from(contact.location?),
                    "component": contact.part?.to_string(),
                    "classification": format!("{:?}", contact.kind),
                    "operation": site.operation_name,
                    "path_index": site.path_index,
                    "point_index": site.point_index,
                    "block": site.block,
                    "selected_operation": self.selected_op,
                }))
            });
            let axis_overtravel = self.verified_contact.as_ref().and_then(|contact| {
                let super::contacts::ContactTarget::Travel(travel) = contact.target else { return None };
                let site = contact.site.as_ref()?;
                Some(serde_json::json!({
                    "axis": travel.axis,
                    "position": travel.position,
                    "limits": travel.limits,
                    "possible": travel.possible,
                    "location_mm": travel.project_point.map(<[f64; 3]>::from),
                    "operation": site.operation_name,
                    "point_index": site.point_index,
                    "block": site.block,
                    "selected_operation": self.selected_op,
                }))
            });
            let machine_collision = self.verified_contact.as_ref().and_then(|contact| {
                let super::contacts::ContactTarget::Machine { body, other, angles_deg } = contact.target else { return None };
                let site = contact.site.as_ref()?;
                let bodies = &self.job.machine.geometry.bodies;
                let points = self.toolpaths.get(self.selected_op?)?.iter().map(|path| path.points.len()).sum::<usize>();
                let current = (self.sim_progress * points.saturating_sub(1) as f32).round() as usize;
                let preview_block = self.focused_nc_row(current)
                    .and_then(|(index, _)| self.sim_gcode.get(index))
                    .map(|(line, _)| line.trim());
                Some(serde_json::json!({
                    "body": bodies.get(body)?.solid.name,
                    "other": other.and_then(|index| bodies.get(index)).map(|body| &body.solid.name),
                    "angles_deg": angles_deg,
                    "kind": format!("{:?}", contact.kind),
                    "location_mm": contact.location.map(<[f64; 3]>::from),
                    "component": contact.part.map(|part| part.to_string()),
                    "operation": site.operation_name,
                    "point_index": site.point_index,
                    "block": site.block,
                    "preview_block": preview_block,
                    "selected_operation": self.selected_op,
                }))
            });
            if !assembly_contacts.is_empty() {
                std::fs::write(smoke.output.join("assembly-contacts.json"),
                    serde_json::to_vec_pretty(&assembly_contacts)?)?;
            }
            let screenshots = if smoke.bitmap_source.is_some() {
                vec![
                    "bitmap-beginner.ppm",
                    "bitmap-advanced.ppm",
                    "design.ppm",
                    "plan.ppm",
                    "simulation.ppm",
                ]
            } else if self.job.vectors.entities.is_empty() {
                vec!["plan.ppm", "simulation.ppm"]
            } else {
                vec!["design.ppm", "plan.ppm", "simulation.ppm"]
            };
            let report = serde_json::json!({"passed":true,"schema_version":self.job.schema_version,"vector_import_source":smoke.imported_source.as_deref(),"bitmap_import_source":smoke.bitmap_source,"bitmap_preview_matches_saved_paths":smoke.bitmap_source.is_some(),"fixture_editor":smoke.fixture_editor,"fixture_contact":fixture_contact,"axis_overtravel":axis_overtravel,"machine_collision":machine_collision,"undo_redo_model_stock_gpu":true,"vector_history":!self.job.vectors.entities.is_empty(),"paths":paths.len(),"points":paths.iter().map(|p|p.points.len()).sum::<usize>(),"tool_ids":paths.iter().map(|p|p.tool_id).collect::<std::collections::BTreeSet<_>>(),"replayed_progress":self.sim_prev_progress,"requested_progress":self.sim_progress,"screenshots":screenshots,"posts_checked":posts_checked,"posts_rejected":posts_rejected,"stock_audits":stock_audits,"stock_comparison":self.deviation.report,"timing":timing,"operation_passes":operation_passes,"log":self.log});
            std::fs::write(
                smoke.output.join("report.json"),
                serde_json::to_vec_pretty(&report)?,
            )?;
            Ok(true)
        })();
        match result {
            Ok(true) if smoke.keep_open => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                    "OpenMill — {} — {}",
                    self.job.name,
                    super::theme::tr(self.lang, "Symulacja i NC", "Simulation & NC")
                )))
            }
            Ok(true) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Ok(false) => {
                self.smoke_test = Some(smoke);
                ctx.request_repaint();
            }
            Err(error) => {
                let report =
                    serde_json::json!({"passed":false,"error":format!("{error:#}"),"log":self.log});
                let _ = std::fs::write(
                    smoke.output.join("report.json"),
                    serde_json::to_vec_pretty(&report).unwrap(),
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
