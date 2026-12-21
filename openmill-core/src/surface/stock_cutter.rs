use crate::{tool::DrillPoint, ToolShape};
use anyhow::{ensure, Result};

/// Radius bounds over axial intervals of the modeled cutting body.
pub(super) struct CutterProfile<'a> {
    shape: &'a ToolShape,
    extrema: Vec<f64>,
    drill_point: Option<DrillPoint>,
    pub length: f64,
    pub radius: f64,
    pub can_certify_removal: bool,
}

impl<'a> CutterProfile<'a> {
    pub(super) fn new(shape: &'a ToolShape) -> Result<Self> {
        shape.validate_profile()?;
        let length = shape.flute_length();
        let nominal = shape.diameter() * 0.5;
        ensure!(
            length.is_finite() && length > 0. && nominal.is_finite() && nominal > 0.,
            "Invalid cutting geometry for stock replay"
        );

        let mut extrema = Vec::new();
        let drill_point = shape.drill_point();
        let can_certify_removal = match shape {
            ToolShape::Drill { .. } => {
                ensure!(
                    drill_point.is_some(),
                    "Invalid drill point angle for stock replay"
                );
                true
            }
            ToolShape::Lollipop { diameter, .. } => {
                extrema.push(diameter * 0.5);
                // The neck may be narrower than the head, or unfluted.
                false
            }
            ToolShape::Dovetail { .. }
            | ToolShape::DiamondDrag { .. }
            | ToolShape::ThreadMill { .. } => false,
            ToolShape::FormTool { profile, .. } => {
                extrema.extend(profile.iter().map(|(z, _)| *z));
                true
            }
            _ => true,
        };
        let mut result = Self {
            shape,
            extrema,
            drill_point,
            length,
            radius: nominal,
            can_certify_removal,
        };
        result.radius = nominal.max(result.radial_bounds(0., length).1);
        ensure!(
            result.radius.is_finite() && result.radius <= 1e9,
            "Invalid stock replay cutter radius"
        );
        Ok(result)
    }

    fn radius_at(&self, height: f64) -> f64 {
        if let Some(point) = self.drill_point {
            point.radius_at(height)
        } else {
            self.shape.cutter_radius_at(height)
        }
    }

    /// Bounds for radii at heights in [low, high], already clipped to the body.
    pub(super) fn radial_bounds(&self, low: f64, high: f64) -> (f64, f64) {
        let a = self.radius_at(low);
        let b = self.radius_at(high);
        let (mut min, mut max) = (a.min(b), a.max(b));
        for &height in &self.extrema {
            if low < height && height < high {
                let radius = self.radius_at(height);
                min = min.min(radius);
                max = max.max(radius);
            }
        }
        (min, max)
    }

    pub(super) fn possible_cut(&self, z: f64, r: f64, travel: f64) -> bool {
        let (low, high) = ((z - travel).max(0.), (z + travel).min(self.length));
        low <= high && r <= self.radial_bounds(low, high).1 + travel
    }

    pub(super) fn contains_ball(&self, z: f64, r: f64, radius: f64) -> bool {
        let (low, high) = (z - radius, z + radius);
        low >= 0. && high <= self.length && r + radius < self.radial_bounds(low, high).0
    }

    pub(super) fn narrows_towards_tip(&self) -> bool {
        match self.shape {
            ToolShape::FlatEnd { .. }
            | ToolShape::Drill { .. }
            | ToolShape::BallEnd { .. }
            | ToolShape::BullNose { .. } => true,
            ToolShape::ChamferMill { taper_angle, .. } => (0. ..180.).contains(taper_angle),
            ToolShape::TaperedMill { taper_angle, .. } => (0. ..90.).contains(taper_angle),
            _ => false,
        }
    }
}
