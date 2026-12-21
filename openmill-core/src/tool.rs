use serde::{Deserialize, Serialize};

// ── Tool geometry ─────────────────────────────────────────────────────────────

/// Cutting-end geometry variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ToolShape {
    /// Flat-end (square-end) mill.
    FlatEnd {
        /// Cutter diameter [mm].
        diameter: f64,
        /// Length of fluted cutting region [mm].
        flute_length: f64,
    },
    /// Ball-end (ball-nose) mill — radius = diameter / 2.
    BallEnd {
        /// Cutter diameter [mm].
        diameter: f64,
        /// Length of fluted cutting region [mm].
        flute_length: f64,
    },
    /// Bull-nose (toroid / corner-radius) mill.
    BullNose {
        diameter: f64,
        corner_radius: f64,
        flute_length: f64,
    },
    /// Chamfer mill / Engraving tool.
    ChamferMill {
        /// Tip diameter [mm].
        tip_diameter: f64,
        /// Major diameter [mm].
        diameter: f64,
        /// Included taper angle [degrees] (e.g. 90 for a 45° chamfer).
        taper_angle: f64,
        flute_length: f64,
    },
    /// Standard twist drill or center drill.
    Drill {
        diameter: f64,
        /// Included point angle [degrees] (typically 118 or 135).
        point_angle: f64,
        flute_length: f64,
    },
    /// Tapered end mill (conical finishing).
    TaperedMill {
        /// Tip diameter [mm].
        tip_diameter: f64,
        /// Taper angle per side [degrees].
        taper_angle: f64,
        flute_length: f64,
    },
    /// Tapered ball-nose (conical side wall with C¹ tangent spherical tip).
    TaperedBallNose {
        /// Spherical tip radius [mm].
        tip_radius: f64,
        /// Side taper angle per side [degrees].
        side_angle_deg: f64,
        /// Length of fluted cutting region [mm].
        flute_length: f64,
    },
    /// Lollipop / Under-cutting spherical mill.
    Lollipop {
        /// Head diameter [mm].
        diameter: f64,
        /// Neck/Shank diameter [mm].
        neck_diameter: f64,
        flute_length: f64,
    },
    /// Dovetail / T-slot cutter.
    Dovetail {
        diameter: f64,
        /// Axial height of the cutting slot, measured from the bottom [mm].
        width: f64,
        /// Inward slope angle from the tool axis, per side [degrees].
        angle: f64,
        flute_length: f64,
    },
    /// Thread mill.
    ThreadMill {
        diameter: f64,
        /// Pitch of the thread [mm].
        pitch: f64,
        /// Number of teeth.
        num_teeth: usize,
        flute_length: f64,
    },
    /// Spring-loaded diamond drag engraver (operated with spindle stopped).
    DiamondDrag {
        /// Tip cone included angle [degrees] (e.g. 90° or 120°).
        included_angle_deg: f64,
        /// Tip radius [mm] (e.g. 0.05..0.25).
        tip_radius_mm: f64,
        /// Maximum rated spring preload travel [mm].
        spring_preload_mm: f64,
        flute_length: f64,
    },
    /// User-defined form / molding cutter described by an axisymmetric `(height_mm, radius_mm)` profile.
    FormTool {
        /// Profile descriptor (e.g. "Ogee", "Roundover", "Cove").
        name: String,
        /// Sorted monotonic `(height_mm >= 0, radius_mm >= 0)` pairs measured from cutter tip upward.
        profile: Vec<(f64, f64)>,
        flute_length: f64,
    },
}

/// Axial profile of a drill, from its point to the top of its flutes.
#[derive(Debug, Clone, Copy)]
pub struct DrillPoint {
    radius: f64,
    flute_length: f64,
    slope: f64,
}

impl DrillPoint {
    /// Radius increase per millimetre of axial height. Zero for a flat point.
    pub fn slope(self) -> f64 {
        self.slope
    }

    /// Height of the conical portion, limited to the cutting length.
    pub fn height(self) -> f64 {
        if self.slope == 0.0 {
            0.0
        } else {
            (self.radius / self.slope).min(self.flute_length)
        }
    }

    pub fn radius_at(self, height: f64) -> f64 {
        if self.slope == 0.0 {
            self.radius
        } else {
            (height.clamp(0.0, self.flute_length) * self.slope).min(self.radius)
        }
    }
}

impl ToolShape {
    pub fn validate_profile(&self) -> anyhow::Result<()> {
        let length = self.flute_length();
        let diameter = self.diameter();
        anyhow::ensure!(
            diameter.is_finite() && diameter > 0. && length.is_finite() && length > 0.,
            "Invalid tool diameter or flute length"
        );
        let side = |angle: f64| (0.0..90.0).contains(&angle);
        let included = |angle: f64| angle > 0. && angle < 180.;
        let valid = match *self {
            Self::FlatEnd { .. } | Self::BallEnd { .. } => true,
            Self::BullNose { corner_radius, .. } => (0.0..=diameter * 0.5).contains(&corner_radius),
            Self::Drill { .. } => self.drill_point().is_some(),
            Self::ChamferMill { tip_diameter, taper_angle, .. } => {
                (0.0..=diameter).contains(&tip_diameter) && included(taper_angle)
            }
            Self::TaperedMill { tip_diameter, taper_angle, .. } => {
                tip_diameter >= 0. && side(taper_angle)
            }
            Self::TaperedBallNose { tip_radius, side_angle_deg, .. } => {
                tip_radius > 0. && side(side_angle_deg)
            }
            Self::Lollipop { neck_diameter, .. } => {
                neck_diameter > 0. && neck_diameter <= diameter && length >= diameter * 0.5
            }
            Self::Dovetail { width, angle, .. } => {
                width > 0. && width <= length && side(angle)
                    && width * angle.to_radians().tan() < diameter * 0.5
            }
            Self::ThreadMill { pitch, num_teeth, .. } => pitch.is_finite() && pitch > 0. && num_teeth > 0,
            Self::DiamondDrag { included_angle_deg, tip_radius_mm, spring_preload_mm, .. } => {
                included(included_angle_deg) && tip_radius_mm > 0.
                    && spring_preload_mm.is_finite() && spring_preload_mm >= 0.
            }
            Self::FormTool { ref profile, .. } => {
                (2..=1024).contains(&profile.len())
                    && profile.iter().all(|(z,r)| (0.0..=length).contains(z) && r.is_finite() && *r >= 0.)
                    && profile.windows(2).all(|p| p[1].0 - p[0].0 >= 1e-9)
                    && profile.iter().any(|&(_,r)| r > 0.)
            }
        };
        anyhow::ensure!(valid, "Invalid cutter profile. Check tip, angles, radii and flute dimensions");
        Ok(())
    }

    pub fn drill_point(&self) -> Option<DrillPoint> {
        let Self::Drill {
            diameter,
            point_angle,
            flute_length,
        } = *self else {
            return None;
        };
        if !diameter.is_finite()
            || diameter <= 0.0
            || !flute_length.is_finite()
            || flute_length <= 0.0
            || !(0.0..=180.0).contains(&point_angle)
            || point_angle == 0.0
        {
            return None;
        }
        let slope = if point_angle == 180.0 {
            0.0
        } else {
            let slope = (point_angle.to_radians() * 0.5).tan();
            if slope <= 0.0 {
                return None;
            }
            slope
        };
        Some(DrillPoint {
            radius: diameter * 0.5,
            flute_length,
            slope,
        })
    }

    /// Nominal cutter diameter [mm].
    pub fn diameter(&self) -> f64 {
        match self {
            ToolShape::FlatEnd { diameter, .. }
            | ToolShape::BallEnd { diameter, .. }
            | ToolShape::BullNose { diameter, .. }
            | ToolShape::ChamferMill { diameter, .. }
            | ToolShape::Drill { diameter, .. }
            | ToolShape::Lollipop { diameter, .. }
            | ToolShape::Dovetail { diameter, .. }
            | ToolShape::ThreadMill { diameter, .. } => *diameter,
            ToolShape::TaperedMill {
                tip_diameter,
                taper_angle,
                flute_length,
                ..
            } => {
                // Return major diameter at top of flutes
                let angle_rad = taper_angle.to_radians();
                *tip_diameter + 2.0 * (*flute_length * angle_rad.tan())
            }
            ToolShape::TaperedBallNose {
                tip_radius,
                side_angle_deg,
                flute_length,
            } => {
                let alpha = side_angle_deg.to_radians();
                let h_tan = *tip_radius * (1.0 - alpha.sin());
                let r_tan = *tip_radius * alpha.cos();
                let major_r = r_tan + (*flute_length - h_tan).max(0.0) * alpha.tan();
                2.0 * major_r
            }
            ToolShape::DiamondDrag { tip_radius_mm, .. } => (*tip_radius_mm * 2.0).max(0.1),
            ToolShape::FormTool { profile, .. } => {
                let max_r = profile.iter().map(|&(_, r)| r).fold(0.0f64, f64::max);
                (2.0 * max_r).max(0.1)
            }
        }
    }

    /// Length of the fluted cutting zone [mm].
    pub fn flute_length(&self) -> f64 {
        match self {
            ToolShape::FlatEnd { flute_length, .. }
            | ToolShape::BallEnd { flute_length, .. }
            | ToolShape::BullNose { flute_length, .. }
            | ToolShape::ChamferMill { flute_length, .. }
            | ToolShape::Drill { flute_length, .. }
            | ToolShape::TaperedMill { flute_length, .. }
            | ToolShape::TaperedBallNose { flute_length, .. }
            | ToolShape::Lollipop { flute_length, .. }
            | ToolShape::Dovetail { flute_length, .. }
            | ToolShape::ThreadMill { flute_length, .. }
            | ToolShape::DiamondDrag { flute_length, .. }
            | ToolShape::FormTool { flute_length, .. } => *flute_length,
        }
    }

    pub fn is_ball(&self) -> bool {
        matches!(self, ToolShape::BallEnd { .. })
    }

    /// Cutter radius (mm) at axial height `h` above the cutter tip.
    /// `h = 0` is the cutting tip; `h = flute_length` is the top of the
    /// flute. Heights past the flute clamp to the flute-top radius —
    /// the shank above isn't a cutter.
    ///
    /// Used both by 5-axis strategies (to determine whether the tool
    /// body clears the part at each height up the flute) and by the
    /// voxel-carve shader (to remove only the volume the cutter
    /// actually sweeps — a chamfer mill near the tip is much thinner
    /// than at the flute top, and the carve must reflect that).
    pub fn cutter_radius_at(&self, h: f64) -> f64 {
        let h = h.max(0.0);
        match self {
            ToolShape::FlatEnd { diameter, .. } | ToolShape::ThreadMill { diameter, .. } => {
                diameter * 0.5
            }
            ToolShape::Drill { diameter, .. } => self
                .drill_point()
                .map_or(diameter * 0.5, |point| point.radius_at(h)),
            ToolShape::BallEnd { diameter, .. } => {
                let r = diameter * 0.5;
                if h >= r {
                    r
                } else {
                    let dh = r - h;
                    (r * r - dh * dh).max(0.0).sqrt()
                }
            }
            ToolShape::BullNose {
                diameter,
                corner_radius,
                ..
            } => {
                let major_r = diameter * 0.5;
                let cr = corner_radius.max(0.0);
                if h >= cr {
                    major_r
                } else {
                    // Toroidal corner: radius transitions from
                    // (major_r - cr) at h=0 to major_r at h=cr.
                    let dh = cr - h;
                    let arc = (cr * cr - dh * dh).max(0.0).sqrt();
                    (major_r - cr + arc).min(major_r)
                }
            }
            ToolShape::ChamferMill {
                tip_diameter,
                taper_angle,
                flute_length,
                ..
            } => {
                let max_r = self.diameter() * 0.5;
                let r = tip_diameter * 0.5 + h * (taper_angle.to_radians() * 0.5).tan();
                r.clamp(0.0, if h <= *flute_length { max_r } else { max_r })
            }
            ToolShape::TaperedMill {
                tip_diameter,
                taper_angle,
                flute_length,
            } => {
                let max_r = self.diameter() * 0.5;
                let r = tip_diameter * 0.5 + h * taper_angle.to_radians().tan();
                r.clamp(0.0, if h <= *flute_length { max_r } else { max_r })
            }
            ToolShape::TaperedBallNose {
                tip_radius,
                side_angle_deg,
                flute_length,
            } => {
                let r = tip_radius.max(0.0);
                let alpha = side_angle_deg.to_radians();
                let h_tan = r * (1.0 - alpha.sin());
                let r_tan = r * alpha.cos();
                let max_r = r_tan + (flute_length - h_tan).max(0.0) * alpha.tan();
                if h <= h_tan {
                    let dh = r - h;
                    (r * r - dh * dh).max(0.0).sqrt()
                } else {
                    (r_tan + (h - h_tan) * alpha.tan()).clamp(0.0, max_r)
                }
            }
            ToolShape::Lollipop {
                diameter,
                neck_diameter,
                ..
            } => {
                let head_r = diameter * 0.5;
                let neck_r = neck_diameter * 0.5;
                let dh = head_r - h;
                let sphere = (head_r * head_r - dh * dh).max(0.0).sqrt();
                if h < head_r { sphere } else { sphere.max(neck_r) }
            }
            ToolShape::Dovetail {
                diameter, width, angle, ..
            } => {
                (diameter * 0.5 - h.min(*width) * angle.to_radians().tan()).max(0.)
            }
            ToolShape::DiamondDrag {
                included_angle_deg,
                tip_radius_mm,
                flute_length,
                ..
            } => {
                let half_angle = (included_angle_deg * 0.5).clamp(5.0, 85.0).to_radians();
                let hc = h.min(*flute_length);
                (tip_radius_mm + hc * half_angle.tan()).max(0.05)
            }
            ToolShape::FormTool { profile, .. } => {
                if profile.is_empty() {
                    return 0.0;
                }
                if h <= profile[0].0 {
                    return profile[0].1.max(0.0);
                }
                for w in profile.windows(2) {
                    let (h0, r0) = w[0];
                    let (h1, r1) = w[1];
                    if h >= h0 && h <= h1 {
                        let t = (h - h0) / (h1 - h0).max(1e-9);
                        return (r0 + t * (r1 - r0)).max(0.0);
                    }
                }
                profile.last().map(|&(_, r)| r.max(0.0)).unwrap_or(0.0)
            }
        }
    }

    /// Build and validate a [`ToolShape::FormTool`] from a 2D CAD half-profile
    /// polyline `[[radius_x_mm, height_y_mm], ...]`.
    ///
    /// Points may be ordered bottom-to-top or top-to-bottom (reversed
    /// automatically when the first point sits above the last). Heights are
    /// shifted so the lowest vertex lies at `h = 0.0`.
    pub fn form_tool_from_polyline(
        name: impl Into<String>,
        points: &[[f64; 2]],
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            points.len() >= 2,
            "Form tool profile requires at least 2 points"
        );
        anyhow::ensure!(
            points.iter().flatten().all(|v| v.is_finite()),
            "Form tool profile coordinates must be finite"
        );
        anyhow::ensure!(
            points.iter().all(|p| p[0] >= 0.0),
            "Form tool profile radii (X) must be non-negative"
        );
        let mut pts = points.to_vec();
        if pts.first().unwrap()[1] > pts.last().unwrap()[1] {
            pts.reverse();
        }
        let y_min = pts.first().unwrap()[1];
        let profile: Vec<(f64, f64)> = pts.into_iter().map(|p| (p[1] - y_min, p[0])).collect();
        for w in profile.windows(2) {
            anyhow::ensure!(
                w[1].0 >= w[0].0,
                "Form tool profile heights (Y) must be monotonic non-decreasing (no overhangs)"
            );
        }
        let flute_length = profile.last().unwrap().0;
        anyhow::ensure!(
            flute_length > 1e-6,
            "Form tool profile must have positive flute length"
        );
        let max_r = profile.iter().map(|&(_, r)| r).fold(0.0_f64, f64::max);
        anyhow::ensure!(
            max_r > 1e-6,
            "Form tool profile must have positive cutting radius"
        );
        let shape = ToolShape::FormTool {
            name: name.into(),
            profile,
            flute_length,
        };
        shape.validate_profile()?;
        Ok(shape)
    }
}

// ── Coolant ───────────────────────────────────────────────────────────────────

/// Coolant mode requested for an operation or stored in a feed-and-speed preset.
///
/// `gcode_on()` returns the controller-specific code emitted at op start, and
/// `gcode_off()` returns the off code (always `M9` for FANUC-compatible posts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Coolant {
    #[default]
    None,
    /// Mist coolant — `M7`.
    Mist,
    /// Flood coolant — `M8`.
    Flood,
    /// Mist + flood simultaneously — `M7 M8`.
    MistFlood,
    /// Through-spindle coolant — `M88` (LinuxCNC).
    Through,
}

impl Coolant {
    pub fn label(&self) -> &'static str {
        match self {
            Coolant::None => "None",
            Coolant::Mist => "Mist (M7)",
            Coolant::Flood => "Flood (M8)",
            Coolant::MistFlood => "Mist+Flood (M7 M8)",
            Coolant::Through => "Through (M88)",
        }
    }

    /// G-code to enable this coolant mode, or `None` for `Coolant::None`.
    pub fn gcode_on(&self) -> Option<&'static str> {
        match self {
            Coolant::None => None,
            Coolant::Mist => Some("M7"),
            Coolant::Flood => Some("M8"),
            Coolant::MistFlood => Some("M7 M8"),
            Coolant::Through => Some("M88"),
        }
    }

    /// G-code to disable all coolant — `M9` on every dialect we support.
    pub fn gcode_off() -> &'static str {
        "M9"
    }
}

// ── Feed and speed preset ────────────────────────────────────────────────────

/// Saved feed-and-speed combination attached to a [`Tool`].
///
/// Picking a preset on an [`Operation`] copies these values onto the op
/// (spindle, feed, plunge, coolant). Notes are informational only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedSpeedPreset {
    pub name: String,
    /// Material this preset targets (free-form, e.g. "6061 Aluminum").
    #[serde(default)]
    pub material: String,
    /// Spindle speed [RPM].
    pub spindle_rpm: f64,
    /// Cutting feed rate [mm/min] for lateral moves.
    pub feed_rate: f64,
    /// Plunge feed rate [mm/min] for axial entry moves.
    pub plunge_rate: f64,
    #[serde(default)]
    pub coolant: Coolant,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutting: Option<crate::tool_library::PresetCut>,
}

/// Generate a small set of starter presets for a tool of `diameter_mm` with
/// `flutes` flutes. Uses the same formulas as
/// [`crate::Material::rpm_for_diameter`] / [`crate::Material::feed_rate`] for a
/// handful of common materials. Plunge rate is set to 30% of cutting feed.
pub fn starter_presets_for(diameter_mm: f64, flutes: u32) -> Vec<FeedSpeedPreset> {
    let entries: &[(&str, &str, f64, f64, Coolant)] = &[
        // (name,             material,           surface_speed m/min, chip_load mm/tooth, coolant)
        ("6061 Aluminum", "6061 Aluminum", 200.0, 0.05, Coolant::Mist),
        (
            "Mild Steel",
            "Mild Steel (1018)",
            80.0,
            0.03,
            Coolant::Flood,
        ),
        ("HDPE / Plastic", "HDPE Plastic", 300.0, 0.10, Coolant::None),
        (
            "Hardwood",
            "Hardwood (Maple/Oak)",
            350.0,
            0.12,
            Coolant::None,
        ),
        ("Brass", "Brass (360)", 120.0, 0.04, Coolant::None),
    ];

    entries
        .iter()
        .map(|(name, material, sfm, chip, coolant)| {
            let rpm = (sfm * 1000.0) / (std::f64::consts::PI * diameter_mm.max(0.1));
            let feed = chip * flutes as f64 * rpm;
            FeedSpeedPreset {
                name: (*name).into(),
                material: (*material).into(),
                spindle_rpm: rpm.round(),
                feed_rate: feed.round(),
                plunge_rate: (feed * 0.3).round().max(20.0),
                coolant: *coolant,
                notes: String::new(),
                cutting: None,
            }
        })
        .collect()
}

// ── Tool holder ───────────────────────────────────────────────────────────────

/// Axisymmetric holder silhouette as a series of (z, r) profile points.
///
/// Points are sorted by `z` (distance from spindle nose face, increasing).
/// Each pair defines the outer radius of the holder cross-section at that z.
///
/// ```text
///  z=0  ──── spindle nose ────
///  z=5      ╔════╗   r=25 mm
///  z=40     ║    ║   r=25
///  z=41     ╚══╗ ║   r=10 mm  (taper)
///  z=60        ╚═╝   r=10
/// ```
/// Explicit axial reference frame for [`ToolHolder::profile`].
///
/// `Tool::overall_length` is measured from tip to holder face, whereas the
/// legacy `holder_collision` placed `profile` z=0 at `flute_length`. Keeping
/// the convention on the holder itself prevents silent shifts across migration,
/// CPU checks, and assembly audits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HolderOrigin {
    /// Legacy convention: profile z=0 sits at the top of the cutting flutes.
    #[default]
    LegacyHolderAtFluteEnd,
    /// Holder profile z=0 sits at `Tool::overall_length` above the cutting tip.
    HolderFaceAtOverallLength,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolHolder {
    pub name: String,
    /// `(z_mm, radius_mm)` pairs defining the outer silhouette of the holder.
    /// Must be sorted by `z` (ascending).
    pub profile: Vec<(f64, f64)>,
    /// Axial origin convention for `profile`.
    #[serde(default)]
    pub origin: HolderOrigin,
}

impl FeedSpeedPreset {
    pub fn applies_to(&self, machine: &str) -> bool {
        self.cutting.as_ref().and_then(|cut| cut.machine_id.as_deref())
            .is_none_or(|id| id == machine)
    }
}

impl ToolHolder {
    pub fn validate_profile(&self) -> anyhow::Result<()> {
        anyhow::ensure!((2..=1000).contains(&self.profile.len()),
            "A finite holder needs 2..1000 axial profile points");
        anyhow::ensure!(
            self.profile.iter().all(|(z, r)| z.is_finite() && r.is_finite() && *z >= 0. && *r >= 0.)
                && self.profile.windows(2).all(|p| p[0].0 <= p[1].0),
            "Holder profile must be finite, nonnegative and sorted by height"
        );
        Ok(())
    }

    /// Linear interpolate the holder's outer radius at axial distance `z`
    /// (measured from the holder base — i.e. from the spindle nose end of
    /// the holder). Out-of-range queries clamp to the nearest profile point.
    pub fn radius_at(&self, z: f64) -> f64 {
        if self.profile.is_empty() {
            return 0.0;
        }
        let first = self.profile[0];
        let last = *self.profile.last().unwrap();
        if z <= first.0 {
            return first.1;
        }
        if z >= last.0 {
            return last.1;
        }
        for w in self.profile.windows(2) {
            let (z0, r0) = w[0];
            let (z1, r1) = w[1];
            if z >= z0 && z <= z1 {
                let dz = (z1 - z0).max(1e-9);
                let t = (z - z0) / dz;
                return r0 + t * (r1 - r0);
            }
        }
        last.1
    }
}

// ── Tool ──────────────────────────────────────────────────────────────────────

fn default_flutes() -> u32 {
    2
}

/// Complete tool definition as it would appear in a tool library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    /// Unique tool ID (matches T-number in G-code).
    pub id: u32,
    /// Human-readable name / description.
    pub name: String,
    /// Cutting geometry.
    pub shape: ToolShape,
    /// Total tool length from holder face to tip [mm].
    pub overall_length: f64,
    /// Shank diameter [mm].
    pub shank_diameter: f64,
    /// Optional holder; `None` means bare shank only.
    pub holder: Option<ToolHolder>,
    /// Number of cutting flutes — used by feed-rate math.
    #[serde(default = "default_flutes")]
    pub flutes: u32,
    /// Saved feed-and-speed combinations; the user picks one on an operation.
    #[serde(default)]
    pub presets: Vec<FeedSpeedPreset>,
    /// Index into `presets` used as the default when this tool is selected.
    #[serde(default)]
    pub default_preset: Option<usize>,
    /// Free-form G-code injected on every tool change for this tool
    /// (e.g. probing routine, axis homing). Emitted after `M6 T#`.
    #[serde(default)]
    pub tool_change_gcode: Option<String>,
    /// Persistent cutter identity is independent of the current T number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<crate::tool_library::ToolLink>,
}

impl Tool {
    pub fn holder_base_z(&self, origin: HolderOrigin) -> f64 {
        match origin {
            HolderOrigin::LegacyHolderAtFluteEnd => self.shape.flute_length(),
            HolderOrigin::HolderFaceAtOverallLength => self.overall_length,
        }
    }

    /// Convenience constructor for a flat-end mill.
    pub fn flat_end(id: u32, name: impl Into<String>, diameter: f64, flute_length: f64) -> Self {
        Tool {
            id,
            name: name.into(),
            shape: ToolShape::FlatEnd {
                diameter,
                flute_length,
            },
            overall_length: flute_length + 30.0,
            shank_diameter: diameter,
            holder: None,
            flutes: 2,
            presets: starter_presets_for(diameter, 2),
            default_preset: Some(0),
            tool_change_gcode: None,
            library: None,
        }
    }

    /// Convenience constructor for a ball-end mill.
    pub fn ball_end(id: u32, name: impl Into<String>, diameter: f64, flute_length: f64) -> Self {
        Tool {
            id,
            name: name.into(),
            shape: ToolShape::BallEnd {
                diameter,
                flute_length,
            },
            overall_length: flute_length + 30.0,
            shank_diameter: diameter,
            holder: None,
            flutes: 2,
            presets: starter_presets_for(diameter, 2),
            default_preset: Some(0),
            tool_change_gcode: None,
            library: None,
        }
    }

    /// Convenience constructor for a tapered ball-nose mill.
    pub fn tapered_ball_nose(
        id: u32,
        name: impl Into<String>,
        tip_radius: f64,
        side_angle_deg: f64,
        flute_length: f64,
    ) -> Self {
        let shape = ToolShape::TaperedBallNose {
            tip_radius,
            side_angle_deg,
            flute_length,
        };
        let major_d = shape.diameter();
        Tool {
            id,
            name: name.into(),
            shape,
            overall_length: flute_length + 30.0,
            shank_diameter: major_d,
            holder: None,
            flutes: 2,
            presets: starter_presets_for(major_d, 2),
            default_preset: Some(0),
            tool_change_gcode: None,
            library: None,
        }
    }

    /// Convenience constructor for a spring-loaded diamond drag engraver (spindle off).
    pub fn diamond_drag(
        id: u32,
        name: impl Into<String>,
        included_angle_deg: f64,
        tip_radius_mm: f64,
        spring_preload_mm: f64,
    ) -> Self {
        Tool {
            id,
            name: name.into(),
            shape: ToolShape::DiamondDrag {
                included_angle_deg,
                tip_radius_mm,
                spring_preload_mm,
                flute_length: 12.0,
            },
            overall_length: 55.0,
            shank_diameter: 6.0,
            holder: None,
            flutes: 0,
            presets: vec![FeedSpeedPreset {
                name: "Diamond Drag (Spindle OFF)".into(),
                material: "Brass / Acrylic / Anodized Aluminum".into(),
                spindle_rpm: 0.0,
                feed_rate: 1200.0,
                plunge_rate: 400.0,
                coolant: Coolant::None,
                notes: format!("Spring preload up to {spring_preload_mm:.2} mm; spindle disabled"),
                cutting: None,
            }],
            default_preset: Some(0),
            tool_change_gcode: None,
            library: None,
        }
    }

    /// Convenience constructor for an axisymmetric form / molding profile tool.
    pub fn form_tool(
        id: u32,
        name: impl Into<String>,
        profile: Vec<(f64, f64)>,
        flute_length: f64,
    ) -> Self {
        let label = name.into();
        let shape = ToolShape::FormTool {
            name: label.clone(),
            profile,
            flute_length,
        };
        let major_d = shape.diameter();
        Tool {
            id,
            name: label,
            shape,
            overall_length: flute_length + 32.0,
            shank_diameter: major_d.min(12.0).max(6.0),
            holder: None,
            flutes: 2,
            presets: starter_presets_for(major_d, 2),
            default_preset: Some(0),
            tool_change_gcode: None,
            library: None,
        }
    }
}

// ── Holder collision detection ───────────────────────────────────────────────

/// Test the **holder** silhouette against a triangle mesh at a single tool
/// pose. Returns the world-space mesh vertex that lies inside the holder
/// envelope, or `None` if there's no collision.
///
/// The holder is treated as an axisymmetric volume around the tool's local
/// `+Z` axis (pointing from the cutting tip toward the spindle nose). The
/// holder's `profile` (`(z, r)` pairs) describes the outer silhouette in
/// holder-local space; this routine offsets it by the tool's `flute_length`
/// so that `z = 0` on the profile sits at the top of the cutting region.
///
/// Implementation uses a per-vertex test in tool-local coordinates. For a
/// typical CAM mesh (tens of thousands of vertices) this is fast enough to
/// run every simulation step. Triangles whose vertices all sit outside the
/// holder envelope but whose interior straddles it are *not* caught — for
/// finely tessellated meshes this case is rare in practice.
///
/// Returns `None` immediately when the tool has no holder defined (we don't
/// guess one — explicit holder definitions only).
pub fn holder_collision(
    tool: &Tool,
    pose: &nalgebra::Isometry3<f32>,
    mesh: &parry3d::shape::TriMesh,
) -> Option<nalgebra::Point3<f32>> {
    let holder = tool.holder.as_ref()?;
    if holder.profile.is_empty() {
        return None;
    }

    // Holder lives above the cutting region according to its explicit origin.
    let z_offset = tool.holder_base_z(holder.origin) as f32;
    let z_min = z_offset + holder.profile.first().unwrap().0 as f32;
    let z_max = z_offset + holder.profile.last().unwrap().0 as f32;

    let pose_inv = pose.inverse();
    for v in mesh.vertices() {
        let local = pose_inv * *v;
        if local.z < z_min || local.z > z_max {
            continue;
        }
        let r_holder = holder.radius_at((local.z - z_offset) as f64) as f32;
        let r_vertex = (local.x * local.x + local.y * local.y).sqrt();
        if r_vertex < r_holder {
            return Some(*v);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_serde_roundtrip() {
        let tool = Tool::flat_end(1, "6mm flat", 6.0, 20.0);
        let json = serde_json::to_string(&tool).unwrap();
        let decoded: Tool = serde_json::from_str(&json).unwrap();
        assert_eq!(tool, decoded);
    }

    #[test]
    fn tool_shape_diameter_accessor() {
        assert_eq!(
            ToolShape::BallEnd {
                diameter: 8.0,
                flute_length: 24.0
            }
            .diameter(),
            8.0
        );
        assert_eq!(
            ToolShape::BullNose {
                diameter: 12.0,
                corner_radius: 1.5,
                flute_length: 30.0
            }
            .diameter(),
            12.0
        );
    }

    #[test]
    fn cutter_radius_at_flat_is_constant() {
        let s = ToolShape::FlatEnd {
            diameter: 6.0,
            flute_length: 20.0,
        };
        assert!((s.cutter_radius_at(0.0) - 3.0).abs() < 1e-6);
        assert!((s.cutter_radius_at(5.0) - 3.0).abs() < 1e-6);
        assert!((s.cutter_radius_at(20.0) - 3.0).abs() < 1e-6);
    }

    #[test]
    fn drill_point_respects_angle_and_flute_length() {
        let drill = |point_angle, flute_length| ToolShape::Drill {
            diameter: 6.0,
            point_angle,
            flute_length,
        };
        let pointed = drill(118.0, 6.0);
        let point = pointed.drill_point().unwrap();
        assert!((point.height() - 1.80258).abs() < 1e-5);
        assert_eq!(pointed.cutter_radius_at(0.0), 0.0);
        assert!((pointed.cutter_radius_at(point.height() * 0.5) - 1.5).abs() < 1e-12);
        assert_eq!(pointed.cutter_radius_at(6.0), 3.0);

        let flat = drill(180.0, 6.0);
        assert_eq!(flat.drill_point().unwrap().height(), 0.0);
        assert_eq!(flat.cutter_radius_at(0.0), 3.0);
        let short = drill(90.0, 0.4);
        assert_eq!(short.drill_point().unwrap().height(), 0.4);
        assert!((short.cutter_radius_at(6.0) - 0.4).abs() < 1e-12);

        assert!(drill(181.0, 6.0).drill_point().is_none());
        assert!(drill(118.0, 0.0).drill_point().is_none());
    }

    #[test]
    fn cutter_radius_at_ball_is_spherical_then_cylinder() {
        let s = ToolShape::BallEnd {
            diameter: 6.0,
            flute_length: 20.0,
        };
        // Tip: radius 0 (sphere bottom).
        assert!(s.cutter_radius_at(0.0).abs() < 1e-6);
        // At h = R (3 mm), the ball reaches its widest — radius = R.
        assert!((s.cutter_radius_at(3.0) - 3.0).abs() < 1e-6);
        // Above the ball, the shank is a constant cylinder of R.
        assert!((s.cutter_radius_at(10.0) - 3.0).abs() < 1e-6);
    }

    #[test]
    fn cutter_radius_at_chamfer_grows_with_taper() {
        // 45° per-side chamfer mill, tip 0.5 mm, ends up 8.5 mm major at h=4.
        let s = ToolShape::ChamferMill {
            tip_diameter: 0.5,
            diameter: 8.5,
            taper_angle: 90.0, // included angle; 45 degrees per side
            flute_length: 4.0,
        };
        // At tip the radius is half the tip diameter.
        assert!((s.cutter_radius_at(0.0) - 0.25).abs() < 1e-6);
        // 1 mm up the flute the radius grew by tan(45°) × 1 mm = 1 mm.
        assert!((s.cutter_radius_at(1.0) - (0.25 + 1.0)).abs() < 1e-6);
        // Capped at the major radius.
        assert!((s.cutter_radius_at(10.0) - 4.25).abs() < 1e-6);
    }

    #[test]
    fn holder_radius_at_interpolates_linearly() {
        let h = ToolHolder {
            name: "test".into(),
            profile: vec![(0.0, 25.0), (40.0, 25.0), (41.0, 10.0), (60.0, 10.0)],
            origin: HolderOrigin::default(),
        };
        // Midpoint between (40, 25) and (41, 10) → r = 17.5
        assert!((h.radius_at(40.5) - 17.5).abs() < 1e-9);
        // Below profile clamps to first.
        assert_eq!(h.radius_at(-5.0), 25.0);
        // Above profile clamps to last.
        assert_eq!(h.radius_at(100.0), 10.0);
    }

    #[test]
    fn holder_collision_detects_a_vertex_inside_envelope() {
        use parry3d::math::Point as PPoint;
        use parry3d::shape::TriMesh;
        let mut tool = Tool::flat_end(1, "6 flat", 6.0, 20.0);
        // 25mm-radius collar from z=20 (top of flutes) to z=60 in tool-local Z.
        tool.holder = Some(ToolHolder {
            name: "collar".into(),
            profile: vec![(0.0, 25.0), (40.0, 25.0)],
            origin: HolderOrigin::LegacyHolderAtFluteEnd,
        });
        // Mesh: a single triangle that has one vertex inside the holder
        // envelope at z=30 (above the cutting region) — should collide.
        let verts = vec![
            PPoint::<f32>::new(10.0, 0.0, 30.0), // inside (r=10 < 25)
            PPoint::<f32>::new(80.0, 0.0, 30.0), // outside (r=80)
            PPoint::<f32>::new(80.0, 80.0, 30.0),
        ];
        let tris = vec![[0u32, 1, 2]];
        let mesh = TriMesh::new(verts, tris);
        let pose = nalgebra::Isometry3::identity();
        let hit = holder_collision(&tool, &pose, &mesh);
        assert!(hit.is_some(), "should detect the inside vertex");
        let p = hit.unwrap();
        assert!((p.x - 10.0).abs() < 1e-6, "wrong vertex");
    }

    #[test]
    fn holder_collision_returns_none_with_no_holder() {
        use parry3d::math::Point as PPoint;
        use parry3d::shape::TriMesh;
        let tool = Tool::flat_end(1, "6 flat", 6.0, 20.0);
        let mesh = TriMesh::new(
            vec![
                PPoint::<f32>::new(0.0, 0.0, 30.0),
                PPoint::<f32>::new(1.0, 0.0, 30.0),
                PPoint::<f32>::new(0.0, 1.0, 30.0),
            ],
            vec![[0u32, 1, 2]],
        );
        let pose = nalgebra::Isometry3::identity();
        assert!(holder_collision(&tool, &pose, &mesh).is_none());
    }

    #[test]
    fn holder_origin_at_overall_length_offsets_holder_above_shank() {
        use parry3d::math::Point as PPoint;
        use parry3d::shape::TriMesh;
        let mut tool = Tool::flat_end(1, "6 flat", 6.0, 20.0); // overall_length = 50.0
        tool.holder = Some(ToolHolder {
            name: "ER20".into(),
            profile: vec![(0.0, 20.0), (30.0, 20.0)],
            origin: HolderOrigin::HolderFaceAtOverallLength,
        });
        let pose = nalgebra::Isometry3::identity();
        // Vertex at z=30 is on the shank (between flute=20 and overall=50) -> clear of holder
        let shank_mesh = TriMesh::new(
            vec![
                PPoint::<f32>::new(10.0, 0.0, 30.0),
                PPoint::<f32>::new(80.0, 0.0, 30.0),
                PPoint::<f32>::new(80.0, 80.0, 30.0),
            ],
            vec![[0u32, 1, 2]],
        );
        assert!(holder_collision(&tool, &pose, &shank_mesh).is_none());
        // Vertex at z=55 is inside holder (overall=50..80) -> collision
        let holder_mesh = TriMesh::new(
            vec![
                PPoint::<f32>::new(10.0, 0.0, 55.0),
                PPoint::<f32>::new(80.0, 0.0, 55.0),
                PPoint::<f32>::new(80.0, 80.0, 55.0),
            ],
            vec![[0u32, 1, 2]],
        );
        assert!(holder_collision(&tool, &pose, &holder_mesh).is_some());
    }

    #[test]
    fn tapered_ball_nose_is_c1_tangent_at_sphere_to_cone_transition() {
        let r = 1.0_f64;
        let angle = 10.0_f64;
        let shape = ToolShape::TaperedBallNose {
            tip_radius: r,
            side_angle_deg: angle,
            flute_length: 20.0,
        };
        let alpha = angle.to_radians();
        let h_tan = r * (1.0 - alpha.sin());
        let r_tan = r * alpha.cos();
        assert!(shape.cutter_radius_at(0.0).abs() < 1e-12);
        assert!((shape.cutter_radius_at(h_tan) - r_tan).abs() < 1e-12);

        // Left and right derivatives dr/dh at h_tan must both equal tan(alpha)
        let eps = 1e-7;
        let left_slope = (shape.cutter_radius_at(h_tan) - shape.cutter_radius_at(h_tan - eps)) / eps;
        let right_slope =
            (shape.cutter_radius_at(h_tan + eps) - shape.cutter_radius_at(h_tan)) / eps;
        assert!((left_slope - alpha.tan()).abs() < 1e-5);
        assert!((right_slope - alpha.tan()).abs() < 1e-5);

        // Major diameter at h = flute_length
        let major_r = r_tan + (20.0 - h_tan) * alpha.tan();
        assert!((shape.diameter() - 2.0 * major_r).abs() < 1e-9);
        assert!((shape.cutter_radius_at(25.0) - major_r).abs() < 1e-9);
    }

    #[test]
    fn form_tool_from_polyline_imports_and_validates_half_profile() {
        // Reversed input order with vertical offset y_min = 10.0
        let pts = [[6.0, 22.0], [4.0, 16.0], [1.0, 10.0]];
        let shape = ToolShape::form_tool_from_polyline("Ogee", &pts).unwrap();
        assert!((shape.flute_length() - 12.0).abs() < 1e-9);
        assert!((shape.diameter() - 12.0).abs() < 1e-9);
        assert!((shape.cutter_radius_at(0.0) - 1.0).abs() < 1e-9);
        assert!((shape.cutter_radius_at(6.0) - 4.0).abs() < 1e-9);
        assert!((shape.cutter_radius_at(9.0) - 5.0).abs() < 1e-9);
        assert!((shape.cutter_radius_at(12.0) - 6.0).abs() < 1e-9);

        // Non-monotonic height must fail
        let bad_overhang = [[1.0, 0.0], [4.0, 8.0], [3.0, 4.0], [6.0, 12.0]];
        assert!(ToolShape::form_tool_from_polyline("Bad", &bad_overhang).is_err());

        // Negative radius must fail
        let neg_r = [[-1.0, 0.0], [4.0, 10.0]];
        assert!(ToolShape::form_tool_from_polyline("Neg", &neg_r).is_err());
    }
}
