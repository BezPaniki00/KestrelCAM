//! Builds a portable, original example and posts it to all six controllers.
//! cargo run -p openmill-post --example projected_vcarve
use anyhow::Result;
use openmill_core::*;
use openmill_post::{get_post, POST_PROCESSOR_NAMES};
use std::{io::Write, path::Path};
use zip::{write::SimpleFileOptions, ZipWriter};

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let out = root.join("examples/projected-vcarve");
    std::fs::create_dir_all(&out)?;
    let source = root.join("openmill-core/tests/fixtures/curved_surface.step");
    let mut model = import_step(&source)?;
    let mut job = Job {
        name: "OpenMill - grafika na zakrzywionym STEP".into(),
        model_path: Some("curved_surface.step".into()),
        stock: StockDef::BoundingBox { margin: [2.; 3] },
        ..Default::default()
    };
    model.stock = job.stock.to_shape();
    job.machine.name = "Demo - configure for your CNC before use".into();
    job.machine.travel_limits.z = (-200., 200.);
    let mut tool = Tool::flat_end(3, "V-bit 90 degrees, sharp tip", 6., 10.);
    tool.shape = ToolShape::ChamferMill {
        tip_diameter: 0.,
        diameter: 6.,
        taper_angle: 90.,
        flute_length: 10.,
    };
    job.tools = vec![tool];
    let (w, h) = (48, 32);
    let mut pixels = vec![255; w * h];
    for y in 5..27 {
        for x in 4..44 {
            let o = (4..20).contains(&x) && !((8..16).contains(&x) && (9..23).contains(&y));
            let m = (26..30).contains(&x)
                || (40..44).contains(&x)
                || ((30..35).contains(&x) && (y as i32 - (x as i32 - 25)).abs() < 3)
                || ((35..40).contains(&x) && (y as i32 - (44 - x as i32)).abs() < 3);
            if o || m {
                pixels[y * w + x] = 0;
            }
        }
    }
    image::GrayImage::from_raw(w as u32, h as u32, pixels.clone())
        .unwrap()
        .save(out.join("artwork.png"))?;
    let params = ProjectedVCarveParams {
        image: Some(RasterImage {
            width: w,
            height: h,
            pixels,
        }),
        width_mm: 24.,
        origin_x: 8.,
        origin_y: 12.,
        max_depth: 0.8,
        step_down: 0.4,
        ..Default::default()
    };
    let op: Operation = serde_json::from_value(
        serde_json::json!({"name":"Grafika OM na walcu","tool_id":3,"strategy":"Projected V-Carve","params":params,"spindle_speed":12000.,"enabled":true}),
    )?;
    let paths = ProjectedVCarve.generate(&model, &job.tools[0], &job.machine, &params)?;
    let issues = verify_job(&paths, &job.machine, &job.tools, Some(&model));
    anyhow::ensure!(!has_errors(&issues), "Demo verification failed: {issues:?}");
    job.operations.push(op);
    let json = serde_json::to_vec_pretty(&job)?;
    let step = std::fs::read(source)?;
    std::fs::write(out.join("job.json"), &json)?;
    std::fs::write(out.join("curved_surface.step"), &step)?;
    std::fs::write(out.join("toolpaths.json"), serde_json::to_vec(&paths)?)?;
    let mut bundle = ZipWriter::new(std::fs::File::create(out.join("demo.omp"))?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    bundle.start_file("manifest.json", options)?;
    bundle.write_all(br#"{"format_version":1,"app":"OpenMill","model_file":"curved_surface.step","created_at":"2026-11-06T00:00:00Z"}"#)?;
    bundle.start_file("job.json", options)?;
    bundle.write_all(&json)?;
    bundle.start_file("curved_surface.step", options)?;
    bundle.write_all(&step)?;
    bundle.finish()?;
    for name in POST_PROCESSOR_NAMES {
        let post = get_post(name);
        let mut code = post.header(&job.machine.post_config);
        code += &post.tool_change(&job.tools[0]);
        code += &post.op_preamble(&job.operations[0], &job.tools[0]);
        for path in &paths {
            for (line, _) in post.process_toolpath(path, &job.machine)? {
                code += &line;
            }
        }
        code += &post.op_postamble(&job.operations[0]);
        code += &post.footer();
        std::fs::write(out.join(format!("{name}.nc")), code)?;
    }
    println!(
        "Demo: {} paths, {} points, {} verifier findings. Output: {}",
        paths.len(),
        paths.iter().map(|p| p.points.len()).sum::<usize>(),
        issues.len(),
        out.display()
    );
    Ok(())
}
