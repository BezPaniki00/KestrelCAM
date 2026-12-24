//! Multicolor bitmap tracing via deterministic k-means RGB quantization.
//! Produces one vector trace layer per color cluster so CNC/laser workflows
//! can map colors directly to layers, tools, or laser power presets.

use super::{trace_mask, TraceOptions, TraceResult};
use crate::RasterImage;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRasterImage {
    pub width: usize,
    pub height: usize,
    /// Row-major sRGB triplets, top-left origin. Length must be `width * height * 3`.
    pub rgb: Vec<u8>,
}

impl ColorRasterImage {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.width > 0 && self.height > 0 && self.width <= 1024 && self.height <= 1024,
            "Image dimensions must be between 1 and 1024 pixels"
        );
        ensure!(
            self.rgb.len() == self.width * self.height * 3,
            "RGB buffer length does not match image dimensions"
        );
        Ok(())
    }

    /// Decode PNG, JPEG or BMP into a bounded sRGB buffer, compositing alpha onto white.
    pub fn from_path(path: &Path, max_side: u32) -> Result<Self> {
        let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(256 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader
            .decode()
            .context("Decode color artwork (PNG, JPEG or BMP)")?;
        ensure!(
            decoded.width() > 0 && decoded.height() > 0,
            "Image dimensions must be positive"
        );
        let side = max_side.clamp(1, 1024);
        let rgba = if decoded.width() > side || decoded.height() > side {
            decoded.thumbnail(side, side).to_rgba8()
        } else {
            decoded.to_rgba8()
        };
        let mut rgb = Vec::with_capacity((rgba.width() * rgba.height() * 3) as usize);
        for p in rgba.pixels() {
            let a = p[3] as u32;
            let inv = 255 - a;
            for c in 0..3 {
                rgb.push(((p[c] as u32 * a + 255 * inv + 127) / 255) as u8);
            }
        }
        Ok(Self {
            width: rgba.width() as usize,
            height: rgba.height() as usize,
            rgb,
        })
    }

    pub fn to_grayscale(&self) -> RasterImage {
        let pixels = self
            .rgb
            .chunks_exact(3)
            .map(|p| {
                ((299 * p[0] as u32 + 587 * p[1] as u32 + 114 * p[2] as u32 + 500) / 1000) as u8
            })
            .collect();
        RasterImage {
            width: self.width,
            height: self.height,
            pixels,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorTraceOptions {
    /// Target number of quantized colors (2..=12).
    pub color_count: usize,
    /// Skip a cluster only if it owns more than half of the border pixels.
    pub ignore_background: bool,
    /// Shared placement, smoothing, and despeckle options for each layer.
    pub trace: TraceOptions,
}

impl Default for ColorTraceOptions {
    fn default() -> Self {
        Self {
            color_count: 4,
            ignore_background: true,
            trace: TraceOptions {
                smooth_curves: true,
                smoothing_pixels: 0.8,
                ..Default::default()
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct ColorTraceLayer {
    pub color: [u8; 3],
    pub name: String,
    pub pixel_count: usize,
    pub trace: TraceResult,
}

fn sq_dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    dr * dr + dg * dg + db * db
}

/// Quantize an RGB image into up to `color_count` clusters and trace each layer.
pub fn trace_color_image(
    image: &ColorRasterImage,
    options: &ColorTraceOptions,
) -> Result<Vec<ColorTraceLayer>> {
    image.validate()?;
    ensure!(
        (2..=12).contains(&options.color_count),
        "Color count must be between 2 and 12"
    );
    ensure!(
        options.trace.width_mm.is_finite()
            && options.trace.width_mm > 0.
            && options.trace.width_mm <= 1e7,
        "Artwork width must be positive and at most 10000000 mm"
    );
    ensure!(
        options.trace.smoothing_pixels.is_finite()
            && (0. ..=10.).contains(&options.trace.smoothing_pixels),
        "Outline smoothing must be between 0 and 10 pixels"
    );
    ensure!(
        options
            .trace
            .origin
            .into_iter()
            .chain([options.trace.rotation_deg])
            .all(f64::is_finite),
        "Artwork placement must be finite"
    );

    let pixel_count = image.width * image.height;
    let px = |i: usize| -> [f64; 3] {
        let base = i * 3;
        [
            image.rgb[base] as f64,
            image.rgb[base + 1] as f64,
            image.rgb[base + 2] as f64,
        ]
    };

    // Deterministic furthest-point seeding starting from the darkest pixel.
    let first = (0..pixel_count)
        .min_by(|&a, &b| {
            let pa = px(a);
            let pb = px(b);
            let la = pa[0] * 0.299 + pa[1] * 0.587 + pa[2] * 0.114;
            let lb = pb[0] * 0.299 + pb[1] * 0.587 + pb[2] * 0.114;
            la.total_cmp(&lb).then_with(|| a.cmp(&b))
        })
        .unwrap_or(0);
    let mut centroids = vec![px(first)];
    let mut min_d2 = vec![f64::INFINITY; pixel_count];

    while centroids.len() < options.color_count {
        let last = *centroids.last().unwrap();
        let mut best_idx = 0usize;
        let mut best_d2 = -1.0;
        for (i, md) in min_d2.iter_mut().enumerate() {
            let d = sq_dist(px(i), last);
            if d < *md {
                *md = d;
            }
            if *md > best_d2 {
                best_d2 = *md;
                best_idx = i;
            }
        }
        if best_d2 <= 1e-6 {
            break; // Fewer distinct colors than requested.
        }
        centroids.push(px(best_idx));
    }

    let k = centroids.len();
    let mut labels = vec![0usize; pixel_count];
    for _ in 0..16 {
        let mut changed = false;
        let mut sums = vec![[0.0f64; 3]; k];
        let mut counts = vec![0usize; k];
        for (i, label) in labels.iter_mut().enumerate() {
            let p = px(i);
            let mut best_c = 0usize;
            let mut best_d = f64::INFINITY;
            for (c_idx, &cent) in centroids.iter().enumerate() {
                let d = sq_dist(p, cent);
                if d < best_d {
                    best_d = d;
                    best_c = c_idx;
                }
            }
            if *label != best_c {
                *label = best_c;
                changed = true;
            }
            sums[best_c][0] += p[0];
            sums[best_c][1] += p[1];
            sums[best_c][2] += p[2];
            counts[best_c] += 1;
        }
        for c_idx in 0..k {
            if counts[c_idx] > 0 {
                let n = counts[c_idx] as f64;
                centroids[c_idx] = [sums[c_idx][0] / n, sums[c_idx][1] / n, sums[c_idx][2] / n];
            }
        }
        if !changed {
            break;
        }
    }

    // Identify background cluster via majority vote across border pixels.
    let mut border_votes = vec![0usize; k];
    for y in 0..image.height {
        for x in 0..image.width {
            if x == 0 || y == 0 || x + 1 == image.width || y + 1 == image.height {
                border_votes[labels[y * image.width + x]] += 1;
            }
        }
    }
    // A tie or a mere plurality is not enough evidence to discard artwork.
    let half_border = border_votes.iter().sum::<usize>() / 2;
    let bg_cluster = border_votes
        .iter()
        .enumerate()
        .find(|&(_, count)| *count > half_border)
        .map(|(idx, _)| idx);

    let mut layers = Vec::new();
    for (c_idx, cent) in centroids.iter().enumerate() {
        if options.ignore_background && bg_cluster == Some(c_idx) {
            continue;
        }
        let mask: Vec<bool> = labels.iter().map(|&l| l == c_idx).collect();
        if !mask.iter().any(|&v| v) {
            continue;
        }
        // Only omitted background may be filled. Other colors own their
        // pixels, even if a small island lies entirely inside this layer.
        let fillable = (options.trace.fill_holes_pixels > 0).then(|| {
            labels.iter().map(|&l| options.ignore_background && Some(l) == bg_cluster)
                .collect::<Vec<_>>()
        });
        let Some(trace) = trace_mask(
            image.width, image.height, mask, fillable.as_deref(), &options.trace,
        ).with_context(|| format!("Cannot trace color layer {}", c_idx + 1))? else {
            continue; // Only an empty mask after despeckling is optional.
        };
        let color = [
            cent[0].round().clamp(0.0, 255.0) as u8,
            cent[1].round().clamp(0.0, 255.0) as u8,
            cent[2].round().clamp(0.0, 255.0) as u8,
        ];
        layers.push(ColorTraceLayer {
            color,
            name: format!("Color #{:02X}{:02X}{:02X}", color[0], color[1], color[2]),
            pixel_count: trace.black_pixels,
            trace,
        });
    }

    ensure!(
        !layers.is_empty(),
        "Multicolor tracing produced no foreground color layers"
    );
    layers.sort_by(|a, b| b.pixel_count.cmp(&a.pixel_count));
    Ok(layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_two_color_image() -> ColorRasterImage {
        let (w, h) = (24, 16);
        let mut rgb = vec![255u8; w * h * 3]; // white background
        // Red rectangle on left
        for y in 3..13 {
            for x in 3..10 {
                let i = (y * w + x) * 3;
                rgb[i] = 220;
                rgb[i + 1] = 30;
                rgb[i + 2] = 30;
            }
        }
        // Blue rectangle on right
        for y in 3..13 {
            for x in 14..21 {
                let i = (y * w + x) * 3;
                rgb[i] = 30;
                rgb[i + 1] = 70;
                rgb[i + 2] = 220;
            }
        }
        ColorRasterImage { width: w, height: h, rgb }
    }

    #[test]
    fn multicolor_keeps_all_layers_without_a_border_majority() {
        for stripes in [2, 3] {
            let mut rgb = Vec::new();
            for _ in 0..12 {
                for x in 0..24 {
                    rgb.extend_from_slice(&[[255, 0, 0], [0, 0, 255], [0, 255, 0]][x * stripes / 24]);
                }
            }
            let img = ColorRasterImage { width: 24, height: 12, rgb };
            let layers = trace_color_image(&img, &ColorTraceOptions::default()).unwrap();
            assert_eq!(layers.len(), stripes);
            assert!(layers.iter().all(|l| l.pixel_count == 288 / stripes));
        }
    }

    #[test]
    fn multicolor_does_not_silently_drop_complex_layers() {
        let mut img = ColorRasterImage { width: 360, height: 360, rgb: vec![255; 360*360*3] };
        for y in 2..358 {
            for x in 2..358 {
                let i = (y*360+x)*3;
                if x < 320 && x % 2 == 0 {
                    img.rgb[i..i+3].copy_from_slice(&[0,0,180]);
                } else if x > 330 {
                    img.rgb[i..i+3].copy_from_slice(&[180,0,0]);
                }
            }
        }
        let result = trace_color_image(&img, &ColorTraceOptions::default());
        assert!(result.is_err(), "partial drawing returned");
        assert!(format!("{:#}",result.unwrap_err()).contains("100000 edges"));
    }

    #[test]
    fn multicolor_hole_fill_never_covers_another_color() {
        let mut img = test_two_color_image();
        let i = (8*24+6)*3;
        img.rgb[i..i+3].copy_from_slice(&[30,70,220]);
        let mut options = ColorTraceOptions::default();
        options.trace.fill_holes_pixels = 1;
        let layers = trace_color_image(&img,&options).unwrap();
        assert_eq!(layers.iter().map(|l| l.pixel_count).sum::<usize>(),140);
        assert_eq!(layers.iter().filter(|l|l.trace.region.contains([6.5*20./24.,7.5*20./24.])).count(),1);
        img.rgb[i..i+3].fill(255);
        let filled = trace_color_image(&img,&options).unwrap();
        assert_eq!(filled.iter().map(|l|l.pixel_count).sum::<usize>(),140);
        options.ignore_background = false;
        let all = trace_color_image(&img,&options).unwrap();
        assert_eq!(all.iter().map(|l|l.pixel_count).sum::<usize>(),24*16);
    }

    #[test]
    fn multicolor_can_skip_only_despeckled_layers() {
        let mut img = test_two_color_image();
        img.rgb[75..78].copy_from_slice(&[0,255,0]);
        let mut options = ColorTraceOptions::default();
        options.trace.remove_specks_pixels = 1;
        assert_eq!(trace_color_image(&img,&options).unwrap().len(),2);
    }

    #[test]
    fn multicolor_trace_separates_red_and_blue_shapes_from_white_background() {
        let img = test_two_color_image();
        let opts = ColorTraceOptions {
            color_count: 3,
            ignore_background: true,
            trace: TraceOptions {
                width_mm: 24.0,
                smoothing_pixels: 0.0,
                ..Default::default()
            },
        };
        let layers = trace_color_image(&img, &opts).unwrap();
        assert_eq!(layers.len(), 2);
        let has_red = layers.iter().any(|l| l.color[0] > 180 && l.color[2] < 80);
        let has_blue = layers.iter().any(|l| l.color[2] > 180 && l.color[0] < 80);
        assert!(has_red && has_blue, "layers: {:?}", layers.iter().map(|l| l.color).collect::<Vec<_>>());
        for layer in &layers {
            assert_eq!(layer.pixel_count, 70);
            assert!(!layer.trace.paths.is_empty());
        }
    }

    #[test]
    fn multicolor_trace_includes_background_when_ignore_background_is_false() {
        let img = test_two_color_image();
        let opts = ColorTraceOptions {
            color_count: 3,
            ignore_background: false,
            trace: TraceOptions {
                width_mm: 24.0,
                smoothing_pixels: 0.0,
                ..Default::default()
            },
        };
        let layers = trace_color_image(&img, &opts).unwrap();
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[0].color, [255, 255, 255]);
    }

    #[test]
    fn multicolor_trace_rejects_invalid_color_count_and_bad_dimensions() {
        let img = test_two_color_image();
        for bad_count in [0, 1, 13, 64] {
            let opts = ColorTraceOptions {
                color_count: bad_count,
                ..Default::default()
            };
            assert!(trace_color_image(&img, &opts).is_err());
        }
        let bad_img = ColorRasterImage {
            width: 4,
            height: 4,
            rgb: vec![0; 10],
        };
        assert!(trace_color_image(&bad_img, &ColorTraceOptions::default()).is_err());
    }
}
