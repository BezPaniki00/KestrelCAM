//! Repeatable flat STEP/STL outline V-carve fixture with editable O/R vectors.
use openmill_core::{
    geometry2d::{
        trace::{trace_image, TraceOptions},
        Affine2, Path2,
    },
    *,
};
use openmill_post::{get_post, POST_PROCESSOR_NAMES};
use std::{io::Write, path::PathBuf};
use zip::{write::SimpleFileOptions, ZipWriter};
fn main() -> anyhow::Result<()> {
    let flat_mode = std::env::args_os()
        .nth(2)
        .is_some_and(|v| v == "--flat-bottom");
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .unwrap_or_else(|| "examples/outline-vcarve".into()),
    );
    std::fs::create_dir_all(&out)?;
    let source = include_bytes!("../../openmill-core/tests/fixtures/box_mm.stl");
    let mut model = import_stl_reader(&mut std::io::Cursor::new(source))?;
    let mut job = Job {
        name: "Outline O/R V-carve".into(),
        model_path: Some("flat_box.stl".into()),
        stock: StockDef::BoundingBox { margin: [0.; 3] },
        ..Default::default()
    };
    model.stock = job.stock.to_shape();
    job.machine.travel_limits.z = (-200., 200.);
    let mut tool = Tool::flat_end(3, "V90 6 mm sharp tip", 6., 10.);
    tool.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 6.,
        taper_angle: 90.,
        flute_length: 10.,
    };
    job.tools = vec![tool];
    let image = RasterImage {
        width: 9,
        height: 9,
        pixels: (0..81)
            .map(|i| {
                let x = i % 9;
                let y = i / 9;
                if (2..7).contains(&x) && (2..7).contains(&y) {
                    255
                } else {
                    0
                }
            })
            .collect(),
    };
    image::GrayImage::from_raw(9, 9, image.pixels.clone())
        .unwrap()
        .save(out.join("artwork.png"))?;
    let image_id = job.assets.insert(image.clone())?;
    let options = TraceOptions {
        width_mm: 6.,
        origin: [2., 2.],
        ..Default::default()
    };
    let trace = trace_image(&image, &options)?;
    let o_id = job.vectors.add("O — traced bitmap", trace.paths);
    job.vectors.entities[0].source_image_id = Some(image_id);
    job.vectors.entities[0].source_trace = Some(options);
    let r = Path2::polyline(
        vec![
            [0., 0.],
            [1., 0.],
            [1., 4.],
            [3., 4.],
            [5., 0.],
            [6., 0.],
            [4., 4.],
            [5., 5.],
            [5., 9.],
            [4., 10.],
            [0., 10.],
        ],
        true,
    )?;
    let hole = Path2::polyline(vec![[1., 6.], [4., 6.], [4., 9.], [1., 9.]], true)?;
    let r_id = job.vectors.add("R — editable outlines", vec![r, hole]);
    job.vectors.entities[1].transform = Affine2::scale(0.6, 0.6).then(Affine2::translate(2., 11.));
    let mut params = OutlineVCarveParams {
        vector_ids: vec![o_id, r_id],
        reference_z: 5.,
        step_down: 0.3,
        tolerance: 0.005,
        ..Default::default()
    };
    if flat_mode {
        job.name = "Flat-bottom V-carve with two tools".into();
        job.vectors = Default::default();
        params.vector_ids = vec![job.vectors.add(
            "Wide pocket with protected island",
            vec![
                Path2::rectangle(1., 1., 8., 18.)?,
                Path2::rectangle(4., 8., 2., 4.)?,
            ],
        )];
        job.tools
            .push(Tool::flat_end(8, "Floor clearing 1.5 mm", 1.5, 10.));
        params.flat_bottom = Some(FlatBottomParams {
            depth_mm: 0.5,
            floor_tolerance_mm: 0.02,
            clearing: Some(FlatClearingParams {
                tool_id: 8,
                feed_rate: 650.,
                plunge_rate: 150.,
                spindle_speed: 9000.,
                step_down_mm: 0.3,
                coolant: Coolant::Flood,
                ..Default::default()
            }),
        });
    }
    let region = job.vectors.region(&params.vector_ids)?;
    let paths = OutlineVCarve { region }.generate_with_clearing_tool(
        &model,
        &job.tools[0],
        job.tools.get(1),
        &job.machine,
        &params,
    )?;
    let op: Operation = serde_json::from_value(
        serde_json::json!({"name":"O/R outline V-carve","tool_id":3,"strategy":"Outline V-Carve","params":params,"spindle_speed":10000.,"enabled":true}),
    )?;
    job.operations.push(op);
    let issues = verify_job(&paths, &job.machine, &job.tools, Some(&model));
    anyhow::ensure!(!has_errors(&issues), "Verification failed: {issues:?}");
    std::fs::write(out.join("job.json"), serde_json::to_vec_pretty(&job)?)?;
    std::fs::write(out.join("toolpaths.json"), serde_json::to_vec(&paths)?)?;
    let image_assets = serde_json::to_value(&job.assets)?;
    let mut references = serde_json::Map::new();
    for id in image_assets.as_object().unwrap().keys() {
        references.insert(id.clone(), serde_json::json!(format!("assets/{id}.json")));
    }
    let manifest = serde_json::json!({"format_version":2,"app":"OpenMill","model_file":"flat_box.stl","created_at":"2026-11-06T00:00:00Z","assets":references});
    let mut compact = job.clone();
    compact.assets = Default::default();
    persistence::write_atomic_with(&out.join("demo.omp"), |file| {
        let mut zip = ZipWriter::new(file);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in [
            ("manifest.json".to_owned(), serde_json::to_vec(&manifest)?),
            ("job.json".to_owned(), serde_json::to_vec(&compact)?),
            ("flat_box.stl".to_owned(), source.to_vec()),
        ] {
            zip.start_file(name, opts)?;
            zip.write_all(&data)?;
        }
        for (id, image) in image_assets.as_object().unwrap() {
            zip.start_file(format!("assets/{id}.json"), opts)?;
            zip.write_all(&serde_json::to_vec(image)?)?;
        }
        zip.finish()?;
        Ok(())
    })?;
    for name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        let mut text = post.header(&job.machine.post_config);
        for (line, _) in openmill_post::post_operation(
            post.as_ref(),
            &job.operations[0],
            &paths,
            &job.tools,
            &job.machine,
            &mut None,
        )? {
            text.push_str(&line);
        }
        text.push_str(&post.footer());
        std::fs::write(out.join(format!("{name}.nc")), text)?;
    }
    println!(
        "{}: {} paths, {} points",
        out.display(),
        paths.len(),
        paths.iter().map(|p| p.points.len()).sum::<usize>()
    );
    Ok(())
}
