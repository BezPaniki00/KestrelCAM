use openmill_core::geometry2d::{
    export::DrawingFormat,
    trace::{trace_image, TraceOptions},
    Curve2, Region2, VectorDocument,
};
use openmill_core::RasterImage;

// Sample both directions, including the interiors of long raster steps.
fn deviation(from: &Region2, to: &Region2) -> f64 {
    let mut worst = 0_f64;
    for ring in &from.rings {
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            for i in 0..=32 {
                let t = f64::from(i) / 32.;
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                worst = worst.max(to.boundary_distance(p));
            }
        }
    }
    worst
}

#[test]
fn small_curved_outlines_stay_within_pixel_budget_and_export_to_svg() {
    for (rx, ry, half) in [(9., 9., false), (18., 13., false), (20., 20., true), (20., 14., true)] {
        let image = RasterImage {
            width: 48,
            height: 48,
            pixels: (0..48 * 48)
                .map(|i| {
                    let x = (f64::from(i % 48) - 23.5) / rx;
                    let y = (23.5 - f64::from(i / 48)) / ry;
                    if (!half || y > 0.) && x.hypot(y) < 1. { 0 } else { 255 }
                })
                .collect(),
        };
        let mut options = TraceOptions {
            width_mm: 48.,
            tolerance_mm: 0.005,
            smooth_curves: true,
            ..Default::default()
        };
        let raw = trace_image(&image, &options).unwrap();
        options.smoothing_pixels = 0.8;
        let smooth = trace_image(&image, &options).unwrap();
        assert!(!smooth.curves_fallback);
        assert_eq!(smooth.paths.len(), 1);
        let error = deviation(&raw.region, &smooth.region).max(deviation(&smooth.region, &raw.region));
        let segments = &smooth.paths[0].segments;
        eprintln!("radii {rx}/{ry}, half {half}, max sampled error {error:.4} px, {} segments", segments.len());
        assert!(error <= options.smoothing_pixels + options.tolerance_mm);
        let mut doc = VectorDocument::default();
        doc.add("outline", smooth.paths.clone());
        let svg = String::from_utf8(doc.export_drawing(DrawingFormat::Svg, None).unwrap()).unwrap();
        if half && rx != ry {
            assert!(segments.iter().any(|s| matches!(s, Curve2::Quadratic { .. })));
            assert!(svg.contains("Q "));
        } else {
            assert!(matches!(segments.as_slice(), [Curve2::Arc { .. }]));
            assert_eq!(svg.matches("A ").count(), if half { 2 } else { 4 });
        }
    }
}
