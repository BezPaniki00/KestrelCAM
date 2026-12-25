//! `.omp` project bundle — single-file portable project format.
//!
//! An `.omp` file is a ZIP archive with:
//!   - `manifest.json`  — bundle metadata (format version, app version)
//!   - `job.json`       — the serialized `Job`. `model_path` is rewritten
//!                        to the bundled model's filename so the in-archive
//!                        layout is self-contained.
//!   - source model    — original imported STL, 3MF or STEP bytes.
//!                        Optional: bundles can be saved without a model.
//!   - `assets/`       — immutable shared raster image sources (format v2).
//!
//! Older v1 archives remain readable. Unknown future versions are rejected
//! rather than being interpreted as an incomplete older project.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, Write};
use std::path::Path;

use anyhow::{Context, Result};
use openmill_core::{
    import_3mf_reader, import_step_reader_cancellable, import_step_reader_with_options,
    import_stl_reader, Job, StepImportOptions, WorkpieceModel,
};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

pub(crate) fn repair_imported_mesh(model: &mut WorkpieceModel) -> Result<openmill_core::MeshRepairReport> {
    let (mesh, report) = openmill_core::repair_mesh(&model.mesh_orig, 1e-4)?;
    if mesh.indices().len() != model.mesh_orig.indices().len() {
        model.step_faces = Default::default();
        model.step_solids = Default::default();
    }
    model.mesh_orig = mesh;
    model.set_transform_full(model.position, model.rotation_deg, model.scale);
    Ok(report)
}

const FORMAT_VERSION: u32 = 2;
const APP_NAME: &str = "OpenMill";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    format_version: u32,
    app: String,
    /// File name (inside the archive) of the embedded model, if any.
    model_file: Option<String>,
    /// File name (inside the archive) of the embedded mesh stock, if any.
    #[serde(default)]
    stock_file: Option<String>,
    created_at: String,
    /// Shared raster source entries, keyed by an opaque asset ID.
    #[serde(default)]
    assets: BTreeMap<String, String>,
}

/// One imported model held in memory so the UI can re-pack it into a bundle.
#[derive(Clone)]
pub struct ModelBlob {
    /// Original filename without directory (e.g. `bracket.stl`).
    pub filename: String,
    /// Lower-case extension without the dot (`stl` or `3mf`).
    pub ext: String,
    /// Raw file bytes as imported.
    pub bytes: Vec<u8>,
}

impl ModelBlob {
    pub fn from_path(path: &Path) -> Result<Self> {
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "model".into());
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let bytes = if matches!(ext.as_str(), "step" | "stp") {
            use openmill_core::import::step::MAX_STEP_BYTES;
            let file = std::fs::File::open(path).with_context(|| format!("read model: {}", path.display()))?;
            let size = file.metadata()?.len();
            anyhow::ensure!(size <= MAX_STEP_BYTES, "STEP file exceeds the 256 MiB input limit");
            let mut bytes = Vec::with_capacity(size as usize);
            file.take(MAX_STEP_BYTES + 1).read_to_end(&mut bytes)?;
            anyhow::ensure!(bytes.len() as u64 <= MAX_STEP_BYTES, "STEP file exceeds the 256 MiB input limit");
            bytes
        } else {
            std::fs::read(path).with_context(|| format!("read model: {}", path.display()))?
        };
        Ok(Self {
            filename,
            ext,
            bytes,
        })
    }

    /// Parse the in-memory bytes back into a `WorkpieceModel`.
    #[cfg(test)]
    pub fn parse(&self) -> Result<WorkpieceModel> {
        self.parse_with_step_options(StepImportOptions::default())
    }

    pub fn parse_with_step_options(
        &self,
        step_options: StepImportOptions,
    ) -> Result<WorkpieceModel> {
        match self.ext.as_str() {
            "stl" => {
                let mut cur = Cursor::new(&self.bytes);
                import_stl_reader(&mut cur)
            }
            "3mf" => import_3mf_reader(Cursor::new(&self.bytes)),
            "step" | "stp" => {
                import_step_reader_with_options(Cursor::new(&self.bytes), step_options)
            }
            other => anyhow::bail!("unsupported model extension: {other}"),
        }
    }

    pub fn parse_cancellable(
        &self,
        step_options: StepImportOptions,
        cancel: &std::sync::atomic::AtomicBool,
        timeout: Option<std::time::Duration>,
    ) -> Result<WorkpieceModel> {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("Model import cancelled");
        }
        match self.ext.as_str() {
            "stl" => {
                let mut cur = Cursor::new(&self.bytes);
                import_stl_reader(&mut cur)
            }
            "3mf" => import_3mf_reader(Cursor::new(&self.bytes)),
            "step" | "stp" => import_step_reader_cancellable(
                Cursor::new(&self.bytes),
                step_options,
                cancel,
                timeout,
            ),
            other => anyhow::bail!("unsupported model extension: {other}"),
        }
    }
}

/// Save a project bundle. The model blob is optional — bundles can capture
/// jobs that have no imported part yet (e.g. operations on a future stock).
pub fn save_bundle(path: &Path, job: &Job, model: Option<&ModelBlob>) -> Result<()> {
    save_bundle_with_stock(path, job, model, None)
}

/// Save a project bundle, optionally embedding an external mesh stock source (`StockDef::MeshFile`).
pub fn save_bundle_with_stock(
    path: &Path,
    job: &Job,
    model: Option<&ModelBlob>,
    stock: Option<&ModelBlob>,
) -> Result<()> {
    job.validate_document()?;
    anyhow::ensure!(
        !matches!(job.stock, openmill_core::StockDef::ImportedModel) || model.is_some(),
        "Imported model stock requires an embedded model"
    );
    anyhow::ensure!(
        !matches!(job.stock, openmill_core::StockDef::MeshFile { .. }) || stock.is_some(),
        "Mesh file stock requires an embedded stock mesh"
    );
    anyhow::ensure!(
        job.model_path.is_none() || model.is_some(),
        "Cannot save a portable bundle without its referenced model source"
    );
    let mut job_to_save = job.clone();
    job_to_save.migrate_image_assets()?;
    let operation_images = job_to_save.operations.iter().filter_map(|operation| {
        operation
            .params
            .get("image_asset_id")
            .and_then(|value| value.as_str())
    });
    let traced_images = job_to_save
        .vectors
        .entities
        .iter()
        .filter_map(|entity| entity.source_image_id.as_deref());
    let relief_images =
        job_to_save
            .relief
            .components
            .iter()
            .filter_map(|component| match &component.source {
                openmill_core::ReliefSource::BitmapHeight { image_asset_id, .. } => {
                    Some(image_asset_id.as_str())
                }
                _ => None,
            });
    let ids: std::collections::BTreeSet<_> = operation_images
        .chain(traced_images)
        .chain(relief_images)
        .collect();
    let mut images = BTreeMap::new();
    let mut assets = BTreeMap::new();
    for id in ids {
        let image = job_to_save.assets.get(id)?;
        images.insert(id.to_owned(), serde_json::to_vec(image.as_ref())?);
        assets.insert(id.to_owned(), format!("assets/{id}.json"));
    }
    job_to_save.assets = Default::default();
    let stock_file = stock.map(|s| format!("stock/{}", sanitize_stock_name(&s.filename, &s.ext)));
    openmill_core::persistence::write_atomic_with(path, |file| {
        let mut zw = ZipWriter::new(file);
        // Deflate is widely supported and gives ~3-10x compression on STL ASCII
        // / JSON. STL binary compresses less but still benefits.
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        // ── manifest.json ────────────────────────────────────────────────────
        let manifest = Manifest {
            format_version: FORMAT_VERSION,
            app: APP_NAME.into(),
            model_file: model.map(|m| sanitize_model_name(&m.filename, &m.ext)),
            stock_file: stock_file.clone(),
            created_at: chrono_iso_now(),
            assets,
        };
        zw.start_file("manifest.json", opts)
            .context("write manifest entry")?;
        zw.write_all(&serde_json::to_vec_pretty(&manifest).context("serialize manifest")?)?;

        // ── job.json ─────────────────────────────────────────────────────────
        // Rewrite model_path (and MeshFile stock path) so on load the relative
        // reference matches the archive entry. Don't touch the caller's Job.
        job_to_save.model_path = manifest.model_file.clone();
        if matches!(job_to_save.stock, openmill_core::StockDef::MeshFile { .. }) {
            if let Some(ref entry) = stock_file {
                job_to_save.stock = openmill_core::StockDef::MeshFile {
                    path: entry.clone(),
                };
            }
        }
        zw.start_file("job.json", opts).context("write job entry")?;
        zw.write_all(&serde_json::to_vec_pretty(&job_to_save).context("serialize job")?)?;

        // ── model.<ext> ──────────────────────────────────────────────────────
        if let (Some(m), Some(name)) = (model, manifest.model_file.as_deref()) {
            zw.start_file(name, opts).context("write model entry")?;
            zw.write_all(&m.bytes)?;
        }
        // ── stock/<name>.<ext> ───────────────────────────────────────────────
        if let (Some(s), Some(name)) = (stock, manifest.stock_file.as_deref()) {
            zw.start_file(name, opts).context("write stock mesh entry")?;
            zw.write_all(&s.bytes)?;
        }
        for (id, bytes) in images {
            zw.start_file(&manifest.assets[&id], opts)
                .context("Write image asset")?;
            zw.write_all(&bytes)?;
        }

        zw.finish().context("finalize bundle archive")?;
        Ok(())
    })
}

/// Result of loading a bundle: the embedded job and (optionally) the parsed
/// model and stock mesh with their original bytes.
pub struct LoadedBundle {
    pub job: Job,
    pub model: Option<WorkpieceModel>,
    pub model_blob: Option<ModelBlob>,
    pub stock_blob: Option<ModelBlob>,
    pub stock_mesh: Option<std::sync::Arc<parry3d::shape::TriMesh>>,
}

/// Only at the JSON document boundary may we resolve an external model.
/// History always uses the immutable revision retained by the session.
pub fn load_json_job(path: &Path) -> Result<LoadedBundle> {
    let path = path.canonicalize()?;
    let mut job: Job = serde_json::from_slice(&std::fs::read(&path)?)?;
    job.migrate_image_assets()?;
    job.validate_document()?;
    let (mut model, model_blob) = if let Some(reference) = &job.model_path {
        let source = path.with_file_name(reference);
        let blob = ModelBlob::from_path(&source)
            .context("Restore the referenced model file next to the JSON or open its OMP bundle")?;
        let mut model = blob.parse_with_step_options(job.settings.step_import)?;
        if job.repair_imported_mesh {
            repair_imported_mesh(&mut model)?;
        }
        crate::model_sources::ModelSources::position(&job, &mut model)?;
        job.model_path = Some(source.to_string_lossy().into_owned());
        (Some(model), Some(blob))
    } else {
        anyhow::ensure!(
            !matches!(job.stock, openmill_core::StockDef::ImportedModel),
            "Imported model stock requires a model file"
        );
        (None, None)
    };
    let (stock_blob, stock_mesh) =
        if let openmill_core::StockDef::MeshFile { path: ref stock_ref } = job.stock {
            let source = if Path::new(stock_ref).is_absolute() {
                Path::new(stock_ref).to_path_buf()
            } else {
                path.with_file_name(stock_ref)
            };
            let blob = ModelBlob::from_path(&source).context(
                "Restore the referenced stock mesh file next to the JSON or open its OMP bundle",
            )?;
            let mesh = openmill_core::load_stock_mesh_bytes(&blob.ext, &blob.bytes)?;
            job.stock = openmill_core::StockDef::MeshFile {
                path: source.to_string_lossy().into_owned(),
            };
            (Some(blob), Some(mesh))
        } else {
            (None, None)
        };
    if let (Some(ref mut m), Some(ref sm)) = (&mut model, &stock_mesh) {
        if matches!(job.stock, openmill_core::StockDef::MeshFile { .. }) {
            m.stock = openmill_core::StockShape::Mesh { mesh: sm.clone() };
        }
    }
    Ok(LoadedBundle {
        job,
        model,
        model_blob,
        stock_blob,
        stock_mesh,
    })
}

pub fn load_bundle(path: &Path) -> Result<LoadedBundle> {
    let file =
        std::fs::File::open(path).with_context(|| format!("open bundle: {}", path.display()))?;
    load_bundle_reader(file).with_context(|| format!("read bundle: {}", path.display()))
}

fn load_bundle_reader<R: Read + Seek>(reader: R) -> Result<LoadedBundle> {
    let mut archive = ZipArchive::new(reader).context("not a valid .omp archive")?;
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        total = total
            .checked_add(entry.size())
            .context("Bundle size overflow")?;
        anyhow::ensure!(
            total <= 512 * 1024 * 1024,
            "Bundle exceeds the 512 MiB expanded size limit"
        );
    }

    // manifest is optional for forward-compat — fall back to scanning the
    // archive for a model file if it's missing.
    let has_manifest = archive.file_names().any(|name| name == "manifest.json");
    let manifest: Option<Manifest> = if has_manifest {
        Some(
            serde_json::from_slice(&read_text_entry(&mut archive, "manifest.json")?)
                .context("Invalid bundle manifest")?,
        )
    } else {
        None
    };
    if let Some(manifest) = &manifest {
        anyhow::ensure!(
            manifest.format_version <= FORMAT_VERSION,
            "Unsupported bundle version {}",
            manifest.format_version
        );
    }

    let job_bytes =
        read_text_entry(&mut archive, "job.json").context("bundle is missing job.json")?;
    let mut job: Job = serde_json::from_slice(&job_bytes).context("job.json parse failed")?;
    job.validate_document()?;
    if let Some(manifest) = &manifest {
        for (id, entry) in &manifest.assets {
            let result = read_text_entry(&mut archive, entry)
                .and_then(|bytes| serde_json::from_slice(&bytes).context("Invalid image asset"))
                .and_then(|image| job.assets.import(id.clone(), image));
            result.with_context(|| {
                let owner = job.operations.iter()
                    .find(|o| o.params["image_asset_id"].as_str() == Some(id))
                    .map(|o| format!("Operation '{}'", o.name))
                    .or_else(|| job.vectors.entities.iter()
                        .find(|e| e.source_image_id.as_ref() == Some(id))
                        .map(|e| format!("Vector '{}'", e.name)))
                    .or_else(|| job.relief.components.iter()
                        .find(|c| matches!(&c.source, openmill_core::ReliefSource::BitmapHeight {
                            image_asset_id, ..
                        } if image_asset_id == id))
                        .map(|c| format!("Relief '{}'", c.name)))
                    .unwrap_or_else(|| "Project".into());
                format!("{owner}: restore image {id} ({entry}) from a complete OMP")
            })?;
        }
    }
    job.migrate_image_assets()?;

    let stock_name = manifest.as_ref().and_then(|m| m.stock_file.clone());

    let model_name = manifest
        .as_ref()
        .and_then(|m| m.model_file.clone())
        .or_else(|| job.model_path.clone())
        .or_else(|| find_first_model_entry(&mut archive, stock_name.as_deref()));

    // Older projects may omit the filename from job.json.
    job.model_path = model_name.clone();
    let (mut model, model_blob) = if let Some(name) = model_name {
        let bytes =
            read_text_entry(&mut archive, &name).context("Embedded model source is missing")?;
        let ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let blob = ModelBlob {
            filename: name,
            ext,
            bytes,
        };
        let mut parsed = blob
            .parse_with_step_options(job.settings.step_import)
            .context("Cannot import model embedded in OMP bundle")?;
        if job.repair_imported_mesh {
            repair_imported_mesh(&mut parsed)?;
        }
        (Some(parsed), Some(blob))
    } else {
        (None, None)
    };

    let (stock_blob, stock_mesh) = if let Some(name) = stock_name {
        let bytes = read_text_entry(&mut archive, &name)
            .context("Embedded stock mesh source is missing")?;
        let ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let filename = Path::new(&name)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.clone());
        let blob = ModelBlob {
            filename,
            ext,
            bytes,
        };
        let mesh = openmill_core::load_stock_mesh_bytes(&blob.ext, &blob.bytes)
            .context("Cannot import stock mesh embedded in OMP bundle")?;
        (Some(blob), Some(mesh))
    } else {
        (None, None)
    };

    if matches!(job.stock, openmill_core::StockDef::MeshFile { .. }) {
        let sm = stock_mesh
            .as_ref()
            .context("Mesh file stock needs an embedded stock mesh")?;
        if let Some(ref mut m) = model {
            m.stock = openmill_core::StockShape::Mesh { mesh: sm.clone() };
        }
    }

    if matches!(job.stock, openmill_core::StockDef::ImportedModel) {
        let source = model
            .as_ref()
            .context("Imported model stock needs an embedded model")?;
        let mut positioned = source.clone();
        positioned.stock = job.stock.to_shape();
        positioned.set_transform_full(
            nalgebra::Vector3::from(job.model_position),
            job.model_rotation_deg,
            job.model_scale,
        );
        positioned
            .validate_stock()
            .context("Invalid imported model stock")?;
    }
    Ok(LoadedBundle {
        job,
        model,
        model_blob,
        stock_blob,
        stock_mesh,
    })
}

fn read_text_entry<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let mut entry = archive
        .by_name(name)
        .with_context(|| format!("missing archive entry: {name}"))?;
    anyhow::ensure!(
        entry.size() <= 256 * 1024 * 1024,
        "Bundle entry exceeds 256 MiB: {name}"
    );
    let mut buf = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut buf).context("read archive entry")?;
    Ok(buf)
}

fn find_first_model_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    stock_entry: Option<&str>,
) -> Option<String> {
    (0..archive.len()).find_map(|i| {
        archive
            .by_index(i)
            .ok()
            .map(|f| f.name().to_string())
            .filter(|n| {
                if stock_entry == Some(n.as_str()) || n.starts_with("stock/") {
                    return false;
                }
                let lc = n.to_lowercase();
                lc.ends_with(".stl")
                    || lc.ends_with(".3mf")
                    || lc.ends_with(".step")
                    || lc.ends_with(".stp")
            })
    })
}

fn sanitize_model_name(filename: &str, ext: &str) -> String {
    // Strip any directory components and force a known extension, so the
    // archive layout stays flat and predictable.
    let stem = Path::new(filename)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "model".into());
    if ext.is_empty() {
        format!("{stem}.stl")
    } else {
        format!("{stem}.{ext}")
    }
}

fn sanitize_stock_name(filename: &str, ext: &str) -> String {
    let stem = Path::new(filename)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "stock".into());
    let norm_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if norm_ext.is_empty() {
        format!("{stem}.stl")
    } else {
        format!("{stem}.{norm_ext}")
    }
}

/// Lightweight ISO-8601 timestamp without pulling in `chrono`.
/// Format: `YYYY-MM-DDTHH:MM:SSZ` (UTC, second precision).
fn chrono_iso_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // Days since civil epoch (1970-01-01). Algorithm from Howard Hinnant.
    let z = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (h, m, s) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    let (y, mo, d) = civil_from_days(z);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146097)
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 400)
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
    fn builtin_templates_keep_stock_layers_and_geometry_in_omp() {
        let dir = tempfile::tempdir().unwrap();
        for tpl in openmill_core::builtin_templates() {
            let job = openmill_core::create_job_from_template(tpl.id).unwrap();
            let path = dir.path().join(format!("{}.omp", tpl.id));
            save_bundle(&path, &job, None).unwrap();
            let reopened = load_bundle(&path).unwrap().job;
            assert_eq!(serde_json::to_value(&job.stock).unwrap(), serde_json::to_value(&reopened.stock).unwrap());
            assert_eq!(serde_json::to_value(&job.vectors.layers).unwrap(), serde_json::to_value(&reopened.vectors.layers).unwrap());
            assert_eq!(job.vectors.entities.len(), reopened.vectors.entities.len());
            for entity in &job.vectors.entities {
                let ids = std::slice::from_ref(&entity.id);
                let original = job.vectors.region(ids).unwrap().area();
                let actual = reopened.vectors.region(ids).unwrap().area();
                assert!((actual - original).abs() < 1e-8, "{}", tpl.id);
            }
        }
    }

    #[test]
    fn bundle_preserves_bitmap_assets_that_only_a_relief_references() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("relief.omp");
        let mut job = Job::default();
        let image = openmill_core::RasterImage {
            width: 2,
            height: 2,
            pixels: vec![0, 64, 128, 255],
        };
        let id = job.assets.insert(image.clone()).unwrap();
        job.relief.components.push(openmill_core::ReliefComponent {
            id: "bitmap".into(),
            name: "Bitmap relief".into(),
            enabled: true,
            combine: Default::default(),
            source: openmill_core::ReliefSource::BitmapHeight {
                image_asset_id: id.clone(),
                origin: [0.0, 0.0],
                width_mm: 30.0,
                height_mm: 30.0,
                z_height_mm: 5.0,
                base_height_mm: 0.0,
                invert: false,
            },
            tilt_fade: Default::default(),
            z_scale: 1.0,
        });
        save_bundle(&path, &job, None).unwrap();
        let reopened = load_bundle(&path).unwrap().job;
        assert_eq!(reopened.assets.get(&id).unwrap().as_ref(), &image);
        reopened
            .relief
            .bake(&reopened.vectors, &reopened.assets)
            .unwrap();
    }
    use openmill_core::{ProjectedVCarveParams, RasterImage};
    fn job_with_image() -> Job {
        let mut job = Job::default();
        let params = ProjectedVCarveParams {
            image: Some(RasterImage {
                width: 2,
                height: 1,
                pixels: vec![0, 255],
            }),
            ..Default::default()
        };
        job.operations.push(serde_json::from_value(serde_json::json!({"name":"engraving","tool_id":1,"strategy":"Projected V-Carve","params":params,"spindle_speed":12000.,"enabled":true})).unwrap());
        job
    }
    #[test]
    fn repaired_mesh_roundtrip_replays_repair_on_original_stl() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("repair.omp");
        let mut bytes = include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl").to_vec();
        // Binary STL with the first triangle duplicated.
        bytes.extend_from_within(84..134);
        bytes[80..84].copy_from_slice(&13u32.to_le_bytes());
        let blob = ModelBlob { filename: "box.stl".into(), ext: "stl".into(), bytes };
        let mut job = job_with_image();
        for repair in [false, true] {
            job.repair_imported_mesh = repair;
            save_bundle(&path, &job, Some(&blob)).unwrap();
            let loaded = load_bundle(&path).unwrap();
            assert_eq!(loaded.model_blob.unwrap().bytes, blob.bytes);
            assert_eq!(loaded.model.unwrap().mesh_orig.indices().len(), if repair { 12 } else { 13 });
        }
    }

    #[test]
    fn closed_model_stock_roundtrips_and_requires_a_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model-stock.omp");
        let mut job = job_with_image();
        job.stock = openmill_core::StockDef::ImportedModel;
        job.model_position = [3., 4., 5.];
        assert!(save_bundle(&path, &job, None).is_err());
        let blob = ModelBlob {
            filename: "part.stl".into(),
            ext: "stl".into(),
            bytes: include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl").to_vec(),
        };
        save_bundle(&path, &job, Some(&blob)).unwrap();
        let restored = load_bundle(&path).unwrap();
        assert!(matches!(
            restored.job.stock,
            openmill_core::StockDef::ImportedModel
        ));
        assert_eq!(restored.job.model_position, [3., 4., 5.]);
        assert_eq!(restored.model_blob.unwrap().bytes, blob.bytes);
    }
    #[test]
    fn bundle_preserves_embedded_image_and_model_translation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.omp");
        let mut job = job_with_image();
        job.model_position = [3., 4., 5.];
        let blob = ModelBlob {
            filename: "part.stl".into(),
            ext: "stl".into(),
            bytes: include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl").to_vec(),
        };
        save_bundle(&path, &job, Some(&blob)).unwrap();
        let restored = load_bundle(&path).unwrap();
        assert_eq!(restored.job.model_position, [3., 4., 5.]);
        let id = restored.job.operations[0].params["image_asset_id"]
            .as_str()
            .unwrap();
        assert_eq!(restored.job.assets.get(id).unwrap().pixels, [0, 255]);
        assert_eq!(restored.model_blob.unwrap().bytes, blob.bytes);
        assert!(restored.model.is_some());
    }
    #[test]
    fn bundle_deduplicates_images_and_survives_relocation() {
        use openmill_core::{geometry2d::typeset::TextSource, import::fonts::DrawingFont};
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let first = source.path().join("first.omp");
        let moved = destination.path().join("przeniesiony wzór.omp");
        let mut job = job_with_image();
        let part = source.path().join("part.stl");
        let mesh = include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl");
        std::fs::write(&part, mesh).unwrap();
        job.model_path = Some(part.to_string_lossy().into_owned());
        job.model_position = [3., 4., 5.];
        // A two-stroke V, with a six-unit cap height. Use no installed font.
        let font = source.path().join("stroke.shx");
        let mut shx = b"AutoCAD-86 shapes 1.0\r\n\x1a".to_vec();
        for value in [0u16, 86, 2, 0, 5, 86, 9] {
            shx.extend(value.to_le_bytes());
        }
        shx.extend(b"f\0\x06\x02\0V\0\x08\x03\xfa\x08\x03\x06\0");
        std::fs::write(&font, shx).unwrap();
        let mut label = TextSource::default();
        label.options.text = "VV".into();
        label.font = Some(DrawingFont::read(&font).unwrap().subset("VV").unwrap());
        let paths = label.layout(job.vectors.tolerance_mm).unwrap();
        job.vectors.add("VV", paths.clone());
        job.vectors.entities[0].source_text = Some(label.into());
        let mut copy = job.operations[0].clone();
        copy.id = openmill_core::job::new_entity_id();
        job.operations.push(copy);
        save_bundle(&first, &job, Some(&ModelBlob::from_path(&part).unwrap())).unwrap();
        let mut archive = ZipArchive::new(std::fs::File::open(&first).unwrap()).unwrap();
        assert_eq!(
            archive
                .file_names()
                .filter(|name| name.starts_with("assets/"))
                .count(),
            1
        );
        let stored: Job =
            serde_json::from_slice(&read_text_entry(&mut archive, "job.json").unwrap()).unwrap();
        assert!(stored.operations[0].params.get("image").is_none());
        assert_eq!(
            stored.operations[0].params["image_asset_id"],
            stored.operations[1].params["image_asset_id"]
        );
        drop(archive);
        std::fs::copy(&first, &moved).unwrap();
        source.close().unwrap();
        assert!(!part.exists() && !font.exists());
        let restored = load_bundle(&moved).unwrap();
        assert_eq!(restored.job.model_path.as_deref(), Some("part.stl"));
        assert_eq!(restored.job.model_position, [3., 4., 5.]);
        assert!(restored.model.is_some());
        assert_eq!(restored.model_blob.as_ref().unwrap().bytes.as_slice(), mesh);
        let entity = &restored.job.vectors.entities[0];
        assert_eq!(entity.paths, paths);
        let text = entity.source_text.as_ref().unwrap();
        assert_eq!(text.layout(restored.job.vectors.tolerance_mm).unwrap(), paths);
        assert_eq!(restored.job.document_id, job.document_id);
        assert_eq!(restored.job.operations[0].id, job.operations[0].id);
        let id = restored.job.operations[0].params["image_asset_id"]
            .as_str()
            .unwrap();
        assert_eq!(restored.job.assets.get(id).unwrap().pixels, [0, 255]);
    }
    #[test]
    fn drawing_aids_survive_history_and_omp_without_changing_cam() {
        use openmill_core::geometry2d::{Dimension, Guide, Path2};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dimensions.omp");
        let mut job = Job::default();
        job.vectors.add("arc", vec![Path2::ellipse([3., 5.], [2., 1.])]);
        let cam = job.toolpath_snapshot().unwrap();
        let mut history = crate::history::History::new(&job);
        job.vectors.guides.push(Guide { vertical: true, position_mm: -3. });
        job.vectors.dimensions.push(Dimension { start: [0., 0.], end: [25.4, 0.], inches: true });
        assert_eq!(cam, job.toolpath_snapshot().unwrap());
        assert!(history.undo(&mut job));
        assert!(job.vectors.dimensions.is_empty() && job.vectors.guides.is_empty());
        assert!(history.redo(&mut job));
        save_bundle(&path, &job, None).unwrap();
        let restored = load_bundle(&path).unwrap().job;
        assert_eq!(restored.vectors.guides, job.vectors.guides);
        assert_eq!(restored.vectors.dimensions, job.vectors.dimensions);
        assert_eq!(restored.vectors.entities.len(), 1);
        assert_eq!(restored.vectors.entities[0].paths, job.vectors.entities[0].paths);
        job.vectors.dimensions[0].end = [0., 0.];
        assert!(job.validate_document().is_err());
    }

    #[test]
    fn traced_vector_sources_survive_portable_bundle_without_bitmap_operations() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vectors.omp");
        let mut job = Job::default();
        let image = openmill_core::RasterImage {
            width: 3,
            height: 3,
            pixels: vec![0, 0, 0, 0, 255, 0, 0, 0, 0],
        };
        let source = job.assets.insert(image.clone()).unwrap();
        let mut options = openmill_core::geometry2d::trace::TraceOptions::default();
        options.picture.brightness = 10;
        options.picture.gamma = 1.4;
        options.picture.crop = vec![vec![[0.,0.],[1.,0.],[1.,1.],[0.,1.]]];
        let traced = openmill_core::geometry2d::trace::trace_image(&image, &options).unwrap();
        let id = job.vectors.add("O", traced.paths);
        job.vectors.entities[0].source_image_id = Some(source.clone());
        job.vectors.entities[0].source_trace = Some(options.clone());
        save_bundle(&path, &job, None).unwrap();
        let restored = load_bundle(&path).unwrap();
        assert_eq!(restored.job.assets.get(&source).unwrap().as_ref(), &image);
        assert_eq!(restored.job.vectors.entities[0].id, id);
        let saved = &restored.job.vectors.entities[0];
        let settings = saved.source_trace.as_ref().unwrap();
        assert_eq!(settings, &options);
        let raster = restored.job.assets.get(&source).unwrap();
        assert_eq!(openmill_core::geometry2d::trace::trace_image(&raster,settings).unwrap().paths, saved.paths);
        assert_eq!(restored.job.vectors.region(&[id]).unwrap().rings.len(), 2);
    }
    #[test]
    fn legacy_omp_migrates_embedded_model_image_and_document_ids_once() {
        let mut value = serde_json::to_value(job_with_image()).unwrap();
        for key in ["document_id", "schema_version", "assets", "vectors", "model_source_id"] {
            value.as_object_mut().unwrap().remove(key);
        }
        value["operations"][0].as_object_mut().unwrap().remove("id");
        let dir = tempfile::tempdir().unwrap();
        for manifest in [false, true] {
            let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
            let opts = SimpleFileOptions::default();
            if manifest {
                writer.start_file("manifest.json", opts).unwrap();
                let info = serde_json::json!({
                    "app":"OpenMill","format_version":1,"model_file":"old.stl","created_at":""
                });
                writer.write_all(&serde_json::to_vec(&info).unwrap()).unwrap();
            }
            writer.start_file("job.json", opts).unwrap();
            writer.write_all(&serde_json::to_vec(&value).unwrap()).unwrap();
            writer.start_file("old.stl", opts).unwrap();
            writer.write_all(include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl")).unwrap();
            let loaded = load_bundle_reader(writer.finish().unwrap()).unwrap();
            let job = loaded.job;
            assert_eq!(job.model_path.as_deref(), Some("old.stl"));
            assert_eq!(job.schema_version, openmill_core::job::SCHEMA_VERSION);
            assert!(!job.document_id.is_empty() && !job.operations[0].id.is_empty());
            assert!(job.operations[0].params.get("image").is_none());
            let id = job.operations[0].params["image_asset_id"].as_str().unwrap();
            let saved = dir.path().join("migrated.omp");
            save_bundle(&saved, &job, loaded.model_blob.as_ref()).unwrap();
            let current = load_bundle(&saved).unwrap();
            assert_eq!(current.job.state_snapshot().unwrap(), job.state_snapshot().unwrap());
            assert_eq!(current.job.assets.get(id).unwrap().pixels, [0, 255]);
            assert!(current.model.is_some());
        }
    }

    #[test]
    fn missing_image_entry_identifies_its_operation_and_archive_path() {
        let mut job = job_with_image();
        job.migrate_image_assets().unwrap();
        let id = job.operations[0].params["image_asset_id"].as_str().unwrap();
        let manifest = serde_json::json!({
            "format_version":2, "app":"OpenMill", "model_file":null, "created_at":"",
            "assets":{(id):"assets/lost.json"}
        });
        job.assets = Default::default();
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [("manifest.json", serde_json::to_vec(&manifest).unwrap()),
                             ("job.json", serde_json::to_vec(&job).unwrap())] {
            writer.start_file(name, SimpleFileOptions::default()).unwrap();
            writer.write_all(&data).unwrap();
        }
        let error = load_bundle_reader(writer.finish().unwrap()).err().unwrap();
        let message = format!("{error:#}");
        for expected in ["engraving", "assets/lost.json", id, "OMP"] {
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn malformed_future_and_incomplete_bundles_fail_without_replacing_saved_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.omp");
        let mut job = job_with_image();
        save_bundle(&path, &job, None).unwrap();
        let original = std::fs::read(&path).unwrap();
        job.model_path = Some("lost.step".into());
        assert!(save_bundle(&path, &job, None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        for manifest in [b"invalid".to_vec(),serde_json::to_vec(&serde_json::json!({"format_version":999,"app":"OpenMill","model_file":null,"created_at":""})).unwrap()] {
            let mut writer=ZipWriter::new(Cursor::new(Vec::new()));let options=SimpleFileOptions::default();
            writer.start_file("manifest.json",options).unwrap();writer.write_all(&manifest).unwrap();
            writer.start_file("job.json",options).unwrap();writer.write_all(&serde_json::to_vec(&Job::default()).unwrap()).unwrap();
            assert!(load_bundle_reader(writer.finish().unwrap()).is_err());
        }
    }
    #[test]
    #[ignore = "requires Python and cadquery-ocp; run explicitly"]
    fn step_bundle_roundtrip_preserves_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("step.omp");
        let blob = ModelBlob {
            filename: "part.STEP".into(),
            ext: "step".into(),
            bytes: include_bytes!("../../openmill-core/tests/fixtures/box_mm.step").to_vec(),
        };
        save_bundle(&path, &job_with_image(), Some(&blob)).unwrap();
        let restored = load_bundle(&path).unwrap();
        assert_eq!(restored.model_blob.unwrap().bytes, blob.bytes);
        let model = restored.model.unwrap();
        assert!((model.aabb.maxs.x - 10.).abs() < 0.01);
        assert_eq!(model.step_faces.len(), 6);
        assert!(model.step_faces.iter().all(|face| face.solid == Some(1) && face.surface == "Plane"));
    }

    #[test]
    fn mesh_file_stock_roundtrips_in_omp_and_rejects_open_or_missing_stock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mesh-stock.omp");
        let stock_bytes = include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl").to_vec();
        let stock_blob = ModelBlob {
            filename: "blank_cast.stl".into(),
            ext: "stl".into(),
            bytes: stock_bytes.clone(),
        };
        let mut job = Job::default();
        job.stock = openmill_core::StockDef::MeshFile {
            path: "local_only/blank_cast.stl".into(),
        };

        // Saving without the stock blob must fail.
        assert!(save_bundle(&path, &job, None).is_err());

        // Saving with stock blob succeeds even when no target model is loaded.
        save_bundle_with_stock(&path, &job, None, Some(&stock_blob)).unwrap();
        let restored = load_bundle(&path).unwrap();
        assert!(restored.model.is_none());
        assert_eq!(restored.stock_blob.as_ref().unwrap().bytes, stock_bytes);
        let mesh = restored.stock_mesh.as_ref().unwrap();
        assert_eq!(mesh.indices().len(), 12);
        let shape = restored.job.resolve_stock_shape(Some(mesh)).unwrap();
        assert!(matches!(shape, openmill_core::StockShape::Mesh { .. }));
        match &restored.job.stock {
            openmill_core::StockDef::MeshFile { path } => {
                assert_eq!(path, "stock/blank_cast.stl");
            }
            other => panic!("unexpected stock: {other:?}"),
        }

        // With both a part model and a mesh stock, both are preserved without colliding.
        let model_blob = ModelBlob {
            filename: "blank_cast.stl".into(),
            ext: "stl".into(),
            bytes: stock_bytes.clone(),
        };
        job.model_path = Some("blank_cast.stl".into());
        save_bundle_with_stock(&path, &job, Some(&model_blob), Some(&stock_blob)).unwrap();
        let both = load_bundle(&path).unwrap();
        assert!(both.model.is_some());
        assert!(both.stock_mesh.is_some());
        assert!(matches!(
            both.model.as_ref().unwrap().stock,
            openmill_core::StockShape::Mesh { .. }
        ));

        // Open (non-watertight) stock STL fails on load.
        let mut open_bytes = stock_bytes;
        open_bytes.truncate(84 + 10 * 50);
        open_bytes[80..84].copy_from_slice(&10u32.to_le_bytes());
        let bad_blob = ModelBlob {
            filename: "open.stl".into(),
            ext: "stl".into(),
            bytes: open_bytes,
        };
        let bad_path = dir.path().join("open-stock.omp");
        save_bundle_with_stock(&bad_path, &job, Some(&model_blob), Some(&bad_blob)).unwrap();
        assert!(load_bundle(&bad_path).is_err());
    }
}
