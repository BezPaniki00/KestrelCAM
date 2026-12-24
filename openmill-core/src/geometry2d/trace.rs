//! Trace pixel-cell boundaries into editable, physically scaled outlines.
//! Black components use 4-connectivity: a diagonal touch never becomes a
//! cutting bridge. Collinear removal is exact and cannot erase narrow gaps.
use super::{simplify::simplify_region, Affine2, Path2, Region2};
use crate::RasterImage;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};
type GridPoint = (i32, i32);
mod color;
mod picture;
mod smooth;
pub use color::{trace_color_image, ColorRasterImage, ColorTraceLayer, ColorTraceOptions};
pub use picture::{PictureEdit, PreparedPicture};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TraceOptions {
    pub threshold: u8,
    pub invert: bool,
    pub remove_specks_pixels: usize,
    pub fill_holes_pixels: usize,
    pub width_mm: f64,
    pub origin: [f64; 2],
    pub rotation_deg: f64,
    pub tolerance_mm: f64,
    /// Maximum outline approximation error measured in source pixels.
    pub smoothing_pixels: f64,
    /// Old projects keep the original polygonal tracing mode.
    pub smooth_curves: bool,
    #[serde(skip_serializing_if = "PictureEdit::is_default")]
    pub picture: PictureEdit,
}
impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            threshold: 128,
            invert: false,
            remove_specks_pixels: 0,
            fill_holes_pixels: 0,
            width_mm: 20.,
            origin: [0.; 2],
            rotation_deg: 0.,
            tolerance_mm: 0.01,
            smoothing_pixels: 0.,
            smooth_curves: false,
            picture: PictureEdit::default(),
        }
    }
}
impl TraceOptions {
    /// Separate foreground from the background and choose pixel-scale cleanup.
    /// Placement and document precision are independent of these settings.
    pub fn auto_adjust(&mut self, image: &RasterImage, preserve_details: bool) -> Result<()> {
        let pixels = self.picture.prepare(image)?;
        let mut histogram = [0_usize; 256];
        for (i, &pixel) in pixels.gray.iter().enumerate() {
            if pixels.contains(i) {
                histogram[pixel as usize] += 1;
            }
        }
        let count: usize = histogram.iter().sum();
        let sum: usize = histogram.iter().enumerate().map(|(i, n)| i * n).sum();
        let (mut lower_count, mut lower_sum) = (0, 0);
        let (mut best, mut first, mut last) = (-1., 0, 0);
        for (i, &bin) in histogram.iter().enumerate().take(255) {
            lower_count += bin;
            lower_sum += i * bin;
            let upper_count = count - lower_count;
            if lower_count == 0 || upper_count == 0 {
                continue;
            }
            let lower_mean = lower_sum as f64 / lower_count as f64;
            let upper_mean = (sum - lower_sum) as f64 / upper_count as f64;
            let score = lower_count as f64 * upper_count as f64 * (upper_mean - lower_mean).powi(2);
            if score > best {
                best = score;
                first = i;
                last = i;
            } else if score == best {
                last = i;
            }
        }
        ensure!(best >= 0., "Image contains no luminance contrast");
        let threshold = ((first + last) / 2 + 1) as u8;
        let (mut border, mut border_dark) = (0, 0);
        for (y, row) in pixels.gray.chunks_exact(image.width).enumerate() {
            for (x, &pixel) in row.iter().enumerate() {
                let i = y * image.width + x;
                if !pixels.contains(i) {
                    continue;
                }
                if x == 0
                    || x + 1 == image.width
                    || y == 0
                    || y + 1 == image.height
                    || !pixels.contains(i - 1)
                    || !pixels.contains(i + 1)
                    || !pixels.contains(i - image.width)
                    || !pixels.contains(i + image.width)
                {
                    border += 1;
                    border_dark += usize::from(pixel < threshold);
                }
            }
        }
        self.threshold = threshold;
        self.invert = border_dark * 2 > border
            || (border_dark * 2 == border
                && histogram[..threshold as usize].iter().sum::<usize>() * 2 > count);
        self.remove_specks_pixels = if preserve_details || count < 4096 {
            0
        } else {
            (count / 65_536).clamp(1, 4)
        };
        self.fill_holes_pixels = 0;
        self.smoothing_pixels = if preserve_details { 0.50 } else { 0.8 };
        self.smooth_curves = false;
        Ok(())
    }

    /// Automatic editable outlines. Keep auto_adjust available for polygon-only clients.
    pub fn auto_curves(&mut self, image: &RasterImage, preserve_details: bool) -> Result<()> {
        self.auto_adjust(image, preserve_details)?;
        self.smoothing_pixels = if preserve_details { 0.8 } else { 1.0 };
        self.smooth_curves = true;
        Ok(())
    }
}
#[derive(Debug, Clone)]
pub struct TraceResult {
    pub paths: Vec<Path2>,
    pub region: Region2,
    pub black_pixels: usize,
    pub removed_pixels: usize,
    pub filled_pixels: usize,
    pub frame_selected: bool,
    pub curves_fallback: bool,
}
pub fn trace_image(image: &RasterImage, options: &TraceOptions) -> Result<TraceResult> {
    trace_image_with_preview(image, options, |_| {})
}

/// Let the UI display the same pixels as the tracing worker, even when
/// the chosen threshold produces an empty foreground.
pub fn trace_image_with_preview(
    image: &RasterImage,
    options: &TraceOptions,
    preview: impl FnOnce(&PreparedPicture<'_>),
) -> Result<TraceResult> {
    image.validate()?;
    ensure!(
        options.width_mm.is_finite() && options.width_mm > 0. && options.width_mm <= 1e7,
        "Artwork width must be positive and at most 10000000 mm"
    );
    ensure!(
        options.smoothing_pixels.is_finite() && (0. ..=10.).contains(&options.smoothing_pixels),
        "Outline smoothing must be between 0 and 10 pixels"
    );
    ensure!(
        options
            .origin
            .into_iter()
            .chain([options.rotation_deg])
            .all(f64::is_finite),
        "Artwork placement must be finite"
    );
    let pixels = options.picture.prepare(image)?;
    preview(&pixels);
    let mask: Vec<bool> = pixels
        .gray
        .iter()
        .enumerate()
        .map(|(i, v)| pixels.contains(i) && ((*v < options.threshold) ^ options.invert))
        .collect();
    trace_mask(
        image.width,
        image.height,
        mask,
        pixels.visible.as_deref(),
        options,
    )?.ok_or_else(|| anyhow::anyhow!("Image threshold produced no filled regions"))
}

pub(super) fn trace_mask(
    width: usize,
    height: usize,
    mut mask: Vec<bool>,
    visible: Option<&[bool]>,
    options: &TraceOptions,
) -> Result<Option<TraceResult>> {
    let removed = filter_components(
        &mut mask,
        width,
        height,
        true,
        options.remove_specks_pixels,
        None,
    );
    let filled = filter_components(
        &mut mask,
        width,
        height,
        false,
        options.fill_holes_pixels,
        visible,
    );
    let black_pixels = mask.iter().filter(|v| **v).count();
    if black_pixels == 0 {
        return Ok(None);
    }
    let w = width as i32;
    let h = height as i32;
    let black = |x: i32, y: i32| {
        x >= 0 && y >= 0 && x < w && y < h && mask[(h - 1 - y) as usize * width + x as usize]
    };
    let mut edges: BTreeSet<(GridPoint, GridPoint)> = BTreeSet::new();
    for y in 0..h {
        for x in 0..w {
            if !black(x, y) {
                continue;
            }
            if !black(x, y - 1) {
                edges.insert(((x, y), (x + 1, y)));
            }
            if !black(x + 1, y) {
                edges.insert(((x + 1, y), (x + 1, y + 1)));
            }
            if !black(x, y + 1) {
                edges.insert(((x + 1, y + 1), (x, y + 1)));
            }
            if !black(x - 1, y) {
                edges.insert(((x, y + 1), (x, y)));
            }
            ensure!(
                edges.len() <= 100_000,
                "Image boundary exceeds 100000 edges; remove specks or reduce image resolution"
            );
        }
    }
    let pitch = options.width_mm / width as f64;
    let transform = Affine2::scale(pitch, pitch)
        .then(Affine2::rotate(options.rotation_deg))
        .then(Affine2::translate(options.origin[0], options.origin[1]));
    let mut rings = Vec::new();
    while let Some(&(start, next)) = edges.first() {
        edges.remove(&(start, next));
        let mut ring = vec![start];
        let mut previous = start;
        let mut current = next;
        while current != start {
            ring.push(current);
            let incoming = (current.0 - previous.0, current.1 - previous.1);
            let candidates =
                edges.range((current, (i32::MIN, i32::MIN))..=(current, (i32::MAX, i32::MAX)));
            let following = candidates
                .map(|edge| edge.1)
                .max_by_key(|point| {
                    let outgoing = (point.0 - current.0, point.1 - current.1);
                    // At a diagonal touch select a left turn, keeping each
                    // four-connected black component on its own boundary.
                    let cross = incoming.0 * outgoing.1 - incoming.1 * outgoing.0;
                    let dot = incoming.0 * outgoing.0 + incoming.1 * outgoing.1;
                    match (cross, dot) {
                        (1, _) => 3,
                        (0, 1) => 2,
                        (-1, _) => 1,
                        _ => 0,
                    }
                })
                .ok_or_else(|| anyhow::anyhow!("Broken image boundary"))?;
            edges.remove(&(current, following));
            previous = current;
            current = following;
        }
        for cycle in split_grid_cycles(ring) {
            rings.push(
                cycle
                    .into_iter()
                    .map(|p| transform.apply([p.0 as f64, p.1 as f64]))
                    .collect(),
            );
        }
    }
    let region = Region2::new(rings, options.tolerance_mm)?;
    let frame_selected = (0..w).all(|x| black(x,0) && black(x,h-1))
        && (0..h).all(|y| black(0,y) && black(w-1,y));
    let fit = options.smooth_curves && options.smoothing_pixels > 0.;
    let fitted = fit.then(|| smooth::fit(&region, transform, pitch, pitch * options.smoothing_pixels)).transpose();
    let curves_fallback = fitted.is_err();
    let (paths,region) = if let Ok(Some(outlines)) = fitted {
        outlines
    } else {
        let region = if options.smoothing_pixels > 0. {
            simplify_region(&region, pitch * options.smoothing_pixels)?.region
        } else {
            region
        };
        let paths = region.rings.iter().map(|ring| Path2::polyline(ring.clone(), true))
            .collect::<Result<Vec<_>>>()?;
        (paths,region)
    };
    Ok(Some(TraceResult {
        frame_selected,
        curves_fallback,
        paths,
        region,
        black_pixels,
        removed_pixels: removed,
        filled_pixels: filled,
    }))
}
// A hole can meet the exterior at a single pixel-grid corner. The edge walk
// then revisits that vertex. Split it into simple rings instead of inventing
// a bridge or handing a self-touching path to the medial-axis solver.
fn split_grid_cycles(walk: Vec<GridPoint>) -> Vec<Vec<GridPoint>> {
    let mut stack = Vec::new();
    let mut positions = std::collections::BTreeMap::new();
    let mut cycles = Vec::new();
    for point in walk.iter().copied().chain(walk.first().copied()) {
        if let Some(&index) = positions.get(&point) {
            let cycle = stack[index..].to_vec();
            if cycle.len() >= 3 {
                cycles.push(cycle);
            }
            for point in &stack[index + 1..] {
                positions.remove(point);
            }
            stack.truncate(index + 1);
        } else {
            positions.insert(point, stack.len());
            stack.push(point);
        }
    }
    cycles
}
fn filter_components(
    mask: &mut [bool],
    width: usize,
    height: usize,
    target: bool,
    limit: usize,
    crop: Option<&[bool]>,
) -> usize {
    if limit == 0 {
        return 0;
    }
    let mut seen = vec![false; mask.len()];
    let mut modified = 0;
    for start in 0..mask.len() {
        if seen[start] || mask[start] != target {
            continue;
        }
        let mut queue = VecDeque::from([start]);
        let mut component = Vec::new();
        let mut border = false;
        seen[start] = true;
        while let Some(index) = queue.pop_front() {
            component.push(index);
            let x = index % width;
            let y = index / width;
            border |= x == 0
                || y == 0
                || x + 1 == width
                || y + 1 == height
                || crop.is_some_and(|keep| !keep[index]);
            let mut neighbors = vec![
                x.checked_sub(1).map(|x| y * width + x),
                (x + 1 < width).then_some(index + 1),
                y.checked_sub(1).map(|y| y * width + x),
                (y + 1 < height).then_some(index + width),
            ];
            // Complementary connectivity prevents filling white background
            // connected to the image border through a diagonal opening.
            if !target {
                for dx in [-1, 1] {
                    for dy in [-1, 1] {
                        neighbors.push(
                            x.checked_add_signed(dx)
                                .zip(y.checked_add_signed(dy))
                                .filter(|(x, y)| *x < width && *y < height)
                                .map(|(x, y)| y * width + x),
                        );
                    }
                }
            }
            for neighbor in neighbors.into_iter().flatten() {
                if !seen[neighbor] && mask[neighbor] == target {
                    seen[neighbor] = true;
                    queue.push_back(neighbor);
                }
            }
        }
        if component.len() <= limit && (target || !border) {
            modified += component.len();
            for index in component {
                mask[index] = !target;
            }
        }
    }
    modified
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trace_import_keeps_more_detail_than_machining_raster() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("detail.png");
        image::GrayImage::new(1536, 384).save(&file).unwrap();
        let fine = RasterImage::from_trace_path(&file).unwrap();
        fine.validate().unwrap();
        assert_eq!((fine.width, fine.height), (1024, 256));
        assert_eq!(RasterImage::from_path(&file).unwrap().width, 512);
    }

    #[test]
    fn smooth_trace_preserves_nested_curves_polarity_and_preview() {
        use crate::geometry2d::Curve2;
        let ring = RasterImage {
            width: 96, height: 96,
            pixels: (0..96*96).map(|i| {
                let d = ((i%96) as f64-47.5).hypot((i/96) as f64-47.5);
                if (15.0..36.0).contains(&d) { 0 } else { 255 }
            }).collect(),
        };
        let mut opt = TraceOptions::default();
        opt.auto_curves(&ring, false).unwrap();
        let result = trace_image(&ring, &opt).unwrap();
        assert!(!result.frame_selected && !result.curves_fallback);
        assert_eq!(result.paths.len(), 2);
        assert!(!result.region.contains([10.,10.]));
        assert!(result.region.contains([15.,10.]));
        assert!(result.paths.iter().all(|p| p.closed &&
            matches!(p.segments.as_slice(), [Curve2::Arc { .. }])));
        let rings = result.paths.iter().map(|p|
            p.flatten(opt.tolerance_mm,Affine2::default()).unwrap()).collect();
        assert_eq!(Region2::new(rings,opt.tolerance_mm).unwrap().rings,result.region.rings);
        let serialized = serde_json::to_string(&opt).unwrap();
        assert_eq!(serde_json::from_str::<TraceOptions>(&serialized).unwrap(),opt);
        opt.invert = true;
        assert!(trace_image(&ring,&opt).unwrap().frame_selected);
        opt.invert = false;
        opt.smoothing_pixels = 0.;
        let exact = trace_image(&ring,&opt).unwrap();
        assert!(exact.paths.iter().flat_map(|p| &p.segments).all(|s| matches!(s,Curve2::Line{..})));
        assert!(result.paths.iter().map(|p| p.segments.len()).sum::<usize>()
            < exact.paths.iter().map(|p| p.segments.len()).sum::<usize>());
    }

    #[test]
    fn low_resolution_semicircle_keeps_the_straight_base() {
        let img = RasterImage {
            width: 48, height: 24,
            pixels: (0..48 * 24).map(|i| {
                let x = (i % 48) as f64 - 23.5;
                let y = 21.5 - (i / 48) as f64;
                if y > 0. && x.hypot(y) < 20. { 0 } else { 255 }
            }).collect(),
        };
        let opt = TraceOptions { width_mm: 48., smooth_curves: true, smoothing_pixels: 0.8, ..Default::default() };
        let result = trace_image(&img, &opt).unwrap();
        let ring = &result.region.rings[0];
        assert!(ring.iter().any(|&p| crate::geometry2d::distance(p, [4., 2.]) < 1e-8));
        assert!(ring.iter().any(|&p| crate::geometry2d::distance(p, [44., 2.]) < 1e-8));
        assert!(matches!(result.paths[0].segments.as_slice(),
            [crate::geometry2d::Curve2::Arc { sweep, .. }] if *sweep == std::f64::consts::PI));
        let mut turn = 0.;
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            let c = ring[(i + 2) % ring.len()];
            let u = [b[0] - a[0], b[1] - a[1]];
            let v = [c[0] - b[0], c[1] - b[1]];
            turn += (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]).abs();
        }
        assert!((turn.to_degrees() - 360.).abs() < 1e-6);
    }

    #[test]
    fn low_resolution_ellipse_respects_scale_rotation_and_budget() {
        use crate::geometry2d::Curve2;
        // Pixel spans from the small blue oval in the 120 x 80 Windows audit.
        let widths = [50,49,49,49,49,49,47,47,45,45,43,41,39,37,35,33,29,26,21,15];
        let mut img = RasterImage { width: 120, height: 80, pixels: vec![255; 120 * 80] };
        for y in 30usize..69 {
            let w = widths[y.abs_diff(49)];
            let start = (79 - y) * 120 + 85 - (w - 1) / 2 - usize::from(w == 50);
            img.pixels[start..start + w].fill(0);
        }
        let mut opt = TraceOptions {
            width_mm: 60., rotation_deg: 31., origin: [-7., 13.],
            smooth_curves: true, smoothing_pixels: 0.8, ..Default::default()
        };
        let result = trace_image(&img, &opt).unwrap();
        let [Curve2::Arc { center, radii, sweep, .. }] = result.paths[0].segments.as_slice() else {
            panic!("expected a single ellipse");
        };
        let expected = Affine2::rotate(31.).then(Affine2::translate(-7., 13.)).apply([42.75, 24.75]);
        assert!(crate::geometry2d::distance(expected, *center) < 0.001);
        assert!((radii[0] - 12.4275).abs() < 0.001 && (radii[1] - 9.9059).abs() < 0.001);
        assert_eq!(*sweep, std::f64::consts::TAU);
        opt.smoothing_pixels = 0.25;
        assert!(!trace_image(&img, &opt).unwrap().paths[0].segments.iter()
            .any(|s| matches!(s, Curve2::Arc { .. })));
        opt.smoothing_pixels = 1.;
        img.pixels[30 * 120 + 60..30 * 120 + 68].fill(255);
        assert!(!trace_image(&img, &opt).unwrap().paths[0].segments.iter()
            .any(|s| matches!(s, Curve2::Arc { .. })));
    }

    #[test]
    fn smooth_trace_preserves_one_pixel_gap_and_square_corners() {
        let stripes = image(&[".........",".###.###.",".###.###.",".###.###.","........."]);
        let mut options = TraceOptions { width_mm: 9., ..Default::default() };
        options.auto_curves(&stripes, false).unwrap();
        let result = trace_image(&stripes, &options).unwrap();
        assert_eq!(result.paths.len(),2);
        assert_eq!(result.region.area(),18.);
        assert!(!result.region.contains([4.5,2.5]));
        let diagonal = trace_image(&image(&["#.",".#"]), &options).unwrap();
        assert_eq!(diagonal.paths.len(),2);
    }
    fn image(rows: &[&str]) -> RasterImage {
        RasterImage {
            width: rows[0].len(),
            height: rows.len(),
            pixels: rows
                .iter()
                .flat_map(|row| row.bytes().map(|b| if b == b'#' { 0 } else { 255 }))
                .collect(),
        }
    }
    #[test]
    fn letter_o_retains_hole_and_exact_physical_area() {
        let result = trace_image(
            &image(&["#####", "#...#", "#...#", "#...#", "#####"]),
            &TraceOptions {
                width_mm: 10.,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.paths.len(), 2);
        assert_eq!(result.black_pixels, 16);
        assert!((result.region.area() - 64.).abs() < 1e-10);
        assert!(!result.region.contains([5., 5.]));
        assert!(result.region.contains([1., 5.]));
        assert!(result.paths.iter().all(|p| p.closed));
    }

    #[test]
    fn automatic_trace_recovers_polarity_smooths_edges_and_keeps_enclosed_detail() {
        let circle = |x: usize, y: usize| {
            let radius = (x as f64 + 0.5 - 40.).hypot(y as f64 + 0.5 - 40.);
            (12. ..24.).contains(&radius)
        };
        let normal = RasterImage {
            width: 80,
            height: 80,
            pixels: (0..6400)
                .map(|index| {
                    if index == 81 || circle(index % 80, index / 80) {
                        34
                    } else {
                        212
                    }
                })
                .collect(),
        };
        let mut inverted = normal.clone();
        inverted
            .pixels
            .iter_mut()
            .for_each(|pixel| *pixel = 255 - *pixel);
        let mut options = TraceOptions::default();
        options.auto_adjust(&normal, false).unwrap();
        assert!(!options.invert);
        let traced = trace_image(&normal, &options).unwrap();
        assert_eq!(traced.paths.len(), 2);
        assert_eq!(traced.removed_pixels, 1);
        assert!(!traced.region.contains([10., 10.]));
        assert!(traced.region.contains([10., 14.5]));
        let raw = trace_image(
            &normal,
            &TraceOptions {
                smoothing_pixels: 0.,
                ..options.clone()
            },
        )
        .unwrap();
        let vertices =
            |result: &TraceResult| result.region.rings.iter().map(Vec::len).sum::<usize>();
        assert!(vertices(&traced) * 2 < vertices(&raw));
        options.auto_adjust(&inverted, false).unwrap();
        assert!(options.invert);
        assert_eq!(
            trace_image(&inverted, &options).unwrap().paths,
            traced.paths
        );
        options.auto_adjust(&normal, true).unwrap();
        assert_eq!(trace_image(&normal, &options).unwrap().paths.len(), 3);
    }

    #[test]
    fn legacy_trace_options_keep_pixel_boundary_geometry() {
        let old: TraceOptions =
            serde_json::from_str(r#"{"width_mm": 7.5, "threshold": 129}"#).unwrap();
        assert_eq!(old.width_mm, 7.5);
        assert_eq!(old.threshold, 129);
        assert_eq!(old.smoothing_pixels, 0.);
    }
    #[test]
    fn diagonal_pixels_remain_two_outlines_without_bridge() {
        let result = trace_image(
            &image(&["#.", ".#"]),
            &TraceOptions {
                width_mm: 2.,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.paths.len(), 2);
        assert_eq!(result.region.area(), 2.);
    }
    #[test]
    fn scale_is_independent_of_bitmap_resolution() {
        let low = trace_image(&image(&["##", "##"]), &TraceOptions::default()).unwrap();
        let high = trace_image(
            &image(&["####", "####", "####", "####"]),
            &TraceOptions::default(),
        )
        .unwrap();
        assert_eq!(low.region.bounds(), high.region.bounds());
        assert_eq!(low.region.area(), high.region.area());
        assert_eq!(low.region.rings[0].len(), 4);
    }
    #[test]
    fn denoising_and_hole_fill_are_explicit_and_preserve_outside_background() {
        let result = trace_image(
            &image(&[
                ".......", ".###...", ".#.#...", ".###...", ".....#.", ".......",
            ]),
            &TraceOptions {
                remove_specks_pixels: 1,
                fill_holes_pixels: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.removed_pixels, 1);
        assert_eq!(result.filled_pixels, 1);
        assert_eq!(result.black_pixels, 9);
        assert_eq!(result.paths.len(), 1);
    }
    #[test]
    fn rotation_and_origin_apply_to_vector_coordinates() {
        let result = trace_image(
            &image(&["##"]),
            &TraceOptions {
                width_mm: 4.,
                origin: [10., 20.],
                rotation_deg: 90.,
                ..Default::default()
            },
        )
        .unwrap();
        let (low, high) = result.region.bounds().unwrap();
        assert!((low[0] - 8.).abs() < 1e-10);
        assert!((high[1] - 24.).abs() < 1e-10);
    }
    #[test]
    fn diagonal_white_connection_to_border_is_not_filled_as_an_isolated_hole() {
        let result = trace_image(
            &image(&[".##", "#.#", "###"]),
            &TraceOptions {
                fill_holes_pixels: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.filled_pixels, 0);
        assert_eq!(result.black_pixels, 7);
    }
    #[test]
    fn every_nonempty_three_by_three_bitmap_preserves_area_and_pixel_membership() {
        for pattern in 1_u16..512 {
            let image = RasterImage {
                width: 3,
                height: 3,
                pixels: (0..9)
                    .map(|i| if pattern & (1 << i) != 0 { 0 } else { 255 })
                    .collect(),
            };
            let result = trace_image(
                &image,
                &TraceOptions {
                    width_mm: 3.,
                    ..Default::default()
                },
            )
            .unwrap_or_else(|error| panic!("pattern {pattern:09b}: {error:#}"));
            let mut document = super::super::VectorDocument::default();
            let id = document.add("pattern", result.paths.clone());
            let persistent = document
                .region(&[id])
                .unwrap_or_else(|error| panic!("persistent pattern {pattern:09b}: {error:#}"));
            assert!(
                (persistent.area() - result.region.area()).abs() < 1e-9,
                "persistent pattern {pattern:09b}"
            );
            assert!(
                (result.region.area() - pattern.count_ones() as f64).abs() < 1e-10,
                "pattern {pattern:09b}"
            );
            for row in 0..3 {
                for column in 0..3 {
                    assert_eq!(
                        result
                            .region
                            .contains([column as f64 + 0.5, 2.5 - row as f64]),
                        pattern & (1 << (row * 3 + column)) != 0,
                        "pattern {pattern:09b}, pixel {column},{row}"
                    );
                }
            }
        }
    }
}
