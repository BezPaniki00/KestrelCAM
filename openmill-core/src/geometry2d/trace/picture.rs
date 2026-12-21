//! Reversible edits. Crop rings are a snapshot in artwork coordinates,
//! measured in image widths from the bottom left, independent of placement.
use super::{Affine2, Region2, TraceOptions};
use crate::{geometry2d::Point2, RasterImage};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PictureEdit {
    pub brightness: i16,
    pub contrast: f64,
    pub gamma: f64,
    pub black_white: Option<u8>,
    pub border_pixels: usize,
    pub border_gray: u8,
    pub crop: Vec<Vec<Point2>>,
}
impl Default for PictureEdit {
    fn default() -> Self {
        Self {
            brightness: 0,
            contrast: 1.,
            gamma: 1.,
            black_white: None,
            border_pixels: 0,
            border_gray: 0,
            crop: vec![],
        }
    }
}

pub struct PreparedPicture<'a> {
    pub gray: Cow<'a, [u8]>,
    pub visible: Option<Vec<bool>>,
}
impl PreparedPicture<'_> {
    pub fn contains(&self, index: usize) -> bool {
        self.visible.as_ref().is_none_or(|v| v[index])
    }
}

impl TraceOptions {
    /// Local artwork coordinates to drawing mm, including any transformation
    /// applied to an already traced entity.
    pub fn picture_transform(&self, entity: Affine2) -> Affine2 {
        Affine2::scale(self.width_mm, self.width_mm)
            .then(Affine2::rotate(self.rotation_deg))
            .then(Affine2::translate(self.origin[0], self.origin[1]))
            .then(entity)
    }
    pub fn crop_to(
        &mut self,
        region: &Region2,
        entity: Affine2,
        image: &RasterImage,
    ) -> Result<()> {
        image.validate()?;
        ensure!(!region.rings.is_empty(), "Choose a non-empty closed crop");
        let inverse = self.picture_transform(entity).inverse()?;
        let mut next = self.picture.clone();
        next.crop = region
            .rings
            .iter()
            .map(|r| r.iter().map(|&p| inverse.apply(p)).collect())
            .collect();
        next.validate()?;
        next.rasterize(image.width, image.height)?;
        self.picture = next;
        Ok(())
    }
}
impl PictureEdit {
    pub(super) fn is_default(&self) -> bool {
        self == &Self::default()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (-255..=255).contains(&self.brightness)
                && (0.0..=4.0).contains(&self.contrast)
                && (0.1..=5.).contains(&self.gamma)
                && self.border_pixels <= 512,
            "Invalid picture adjustment"
        );
        ensure!(
            self.crop.iter().map(Vec::len).sum::<usize>() <= 10000
                && self.crop.iter().all(|ring| ring.len() >= 3
                    && ring
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && v.abs() <= 1e9)),
            "Invalid crop or more than 10000 crop vertices"
        );
        Ok(())
    }
    /// Even/odd scan conversion at pixel centres. Half-open intervals
    /// count vertices only once and handle islands inside cut-outs.
    fn rasterize(&self, w: usize, h: usize) -> Result<Vec<bool>> {
        let mut keep = vec![false; w * h];
        let mut xs = vec![];
        for row in 0..h {
            let y = (h as f64 - row as f64 - 0.5) / w as f64;
            xs.clear();
            for ring in &self.crop {
                let mut a = ring[ring.len() - 1];
                for &b in ring {
                    if (a[1] > y) != (b[1] > y) {
                        let t = (y - a[1]) / (b[1] - a[1]);
                        xs.push((a[0] + t * (b[0] - a[0])) * w as f64);
                    }
                    a = b;
                }
            }
            ensure!(xs.len() % 2 == 0, "Ambiguous crop");
            xs.sort_unstable_by(f64::total_cmp);
            let col = |x: f64| ((x - 0.5).ceil() as usize).min(w);
            for span in xs.chunks_exact(2) {
                keep[row * w + col(span[0])..row * w + col(span[1])].fill(true);
            }
        }
        ensure!(
            keep.iter().any(|&v| v),
            "Crop does not contain any pixel centres"
        );
        Ok(keep)
    }

    pub fn prepare<'a>(&self, image: &'a RasterImage) -> Result<PreparedPicture<'a>> {
        image.validate()?;
        self.validate()?;
        let (w, h) = (image.width, image.height);
        let visible = if self.crop.is_empty() {
            None
        } else {
            Some(self.rasterize(w, h)?)
        };
        let mut gray = Cow::Borrowed(image.pixels.as_slice());
        if self.contrast != 1.
            || self.brightness != 0
            || self.gamma != 1.
            || self.black_white.is_some()
        {
            let lut: [u8; 256] = std::array::from_fn(|i| {
                let level = (i as f64 - 127.5) * self.contrast + 127.5 + f64::from(self.brightness);
                let value =
                    (255. * (level / 255.).clamp(0., 1.).powf(1. / self.gamma)).round() as u8;
                self.black_white
                    .map_or(value, |t| if value < t { 0 } else { 255 })
            });
            gray = Cow::Owned(image.pixels.iter().map(|&v| lut[v as usize]).collect());
        }
        let b = self.border_pixels;
        if b > 0 {
            ensure!(
                2 * b < w.min(h),
                "The picture border would cover the whole image"
            );
            for (i, p) in gray.to_mut().iter_mut().enumerate() {
                let (x, y) = (i % w, i / w);
                if x < b || x >= w - b || y < b || y >= h - b {
                    *p = self.border_gray;
                }
            }
        }
        Ok(PreparedPicture { gray, visible })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry2d::trace::trace_image;

    #[test]
    fn crop_in_rotated_coordinates_protects_hole_under_invert_and_fill() {
        let img = RasterImage {
            width: 7,
            height: 5,
            pixels: vec![255; 35],
        };
        let mut opt = TraceOptions {
            width_mm: 14.,
            origin: [2., 4.],
            rotation_deg: 90.,
            invert: true,
            fill_holes_pixels: 30,
            ..Default::default()
        };
        let entity = Affine2::translate(13., -4.);
        // X = 15 - 2*row_from_bottom, Y = 2*column.
        let crop = Region2::new(
            vec![
                vec![[5., 2.], [13., 2.], [13., 12.], [5., 12.]],
                vec![[9., 6.], [11., 6.], [11., 8.], [9., 8.]],
            ],
            0.01,
        )
        .unwrap();
        opt.crop_to(&crop, entity, &img).unwrap();
        let data = opt.picture.prepare(&img).unwrap();
        assert!(data.contains(1) && !data.contains(4 * 7 + 1) && !data.contains(2 * 7 + 3));
        let result = trace_image(&img, &opt).unwrap();
        assert_eq!(result.black_pixels, 19);
        assert_eq!(result.filled_pixels, 0);
        assert!((result.region.area() - 76.).abs() < 1e-8);
        let saved = opt.clone();
        assert!(opt
            .crop_to(&crop, Affine2::translate(200., 0.), &img)
            .is_err());
        assert_eq!(opt, saved);
        opt.width_mm = 7.;
        assert_eq!(trace_image(&img, &opt).unwrap().black_pixels, 19);
    }

    #[test]
    fn gray_edits_preserve_source_and_reject_invalid_settings() {
        let img = RasterImage {
            width: 5,
            height: 3,
            pixels: vec![0, 64, 128, 192, 255].repeat(3),
        };
        let mut edit = PictureEdit {
            gamma: 2.,
            ..Default::default()
        };
        assert_eq!(edit.prepare(&img).unwrap().gray[1], 128);
        edit.gamma = 1.;
        edit.brightness = 10;
        edit.contrast = 2.;
        assert_eq!(edit.prepare(&img).unwrap().gray[2], 139);
        edit.black_white = Some(139);
        edit.border_pixels = 1;
        assert_eq!(
            &edit.prepare(&img).unwrap().gray[5..10],
            &[0, 0, 255, 255, 0]
        );
        assert_eq!(img.pixels[7], 128);
        edit.border_pixels = 2;
        assert!(edit.prepare(&img).is_err());
        edit.gamma = f64::NAN;
        assert!(edit.validate().is_err());
        let legacy: TraceOptions = serde_json::from_str("{}").unwrap();
        assert!(legacy.picture.is_default());
        assert!(!serde_json::to_string(&legacy).unwrap().contains("picture"));
    }
}
