//! Interactive Startup Workflow Wizard & Decision Tree for KestrelCAM.
//!
//! Guides users through:
//! 1. Material (`Materiał`)
//! 2. Machine Axes / Type (`Osie / Maszyna`: 3-axis, 4-axis, 5-axis, Laser 2D)
//! 3. Setup Mode (`Tryb`: single-sided, two-sided flip, indexed, simultaneous; skipped for Laser)
//! 4. Goal / Job Type (`Cel pracy`)
//! 5. Summary & Quick Configuration (`Plan i ustawienia`: editable stock, G54, controller, tools, ops, tips)
//!
//! Strictly uses the Industrial Graphite / Safety Orange / Warm Yellow palette (no mint/green/teal/purple).

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, Rounding, Stroke, Vec2};
use openmill_core::geometry2d::VectorLayer;
use openmill_core::persistence::write_atomic;
use openmill_core::{
    Coolant, FlipAxis, Job, MachiningSetup, Material, MaterialLibrary, Operation, StockDef, Tool,
    ToolShape, WorkOriginPreset, WorkSide,
};
use openmill_post::POST_PROCESSOR_NAMES;
use serde::{Deserialize, Serialize};

use super::theme::{
    card_frame, primary_button, tier_badge, tier_bg, tier_color, tr, Lang, UiMode, ACCENT_AMBER,
    ACCENT_ORANGE, ACCENT_ORANGE_HOVER, ACCENT_YELLOW, BG_CARD, BG_ELEVATED, BORDER_SUBTLE,
    INK_DARK, TEXT_MUTED, TEXT_PRIMARY,
};
use super::{default_params_for, AppTab, OpenMillApp};

// ── Preferences Persistence ──────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct WizardPrefs {
    pub show_on_startup: bool,
}

impl Default for WizardPrefs {
    fn default() -> Self {
        Self {
            show_on_startup: true,
        }
    }
}

pub(super) fn prefs_path() -> PathBuf {
    crate::autosave::config_dir().join("wizard_prefs.json")
}

pub(super) fn load_prefs_from(path: &Path) -> WizardPrefs {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<WizardPrefs>(&s).ok())
        .unwrap_or_default()
}

pub(super) fn save_prefs_to(path: &Path, prefs: &WizardPrefs) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(prefs)?;
    write_atomic(path, &bytes)
}

pub(super) fn load_prefs() -> WizardPrefs {
    load_prefs_from(&prefs_path())
}

pub(super) fn save_prefs(prefs: &WizardPrefs) {
    let _ = save_prefs_to(&prefs_path(), prefs);
}

// ── Decision Tree Types ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum WizardStep {
    #[default]
    Material,
    Axes,
    SetupMode,
    Goal,
    Summary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum WizardMaterial {
    Softwood,
    #[default]
    Hardwood,
    Plastic,
    AluminumBrass,
    Steel,
    WaxFoam,
}

impl WizardMaterial {
    pub(super) const ALL: [Self; 6] = [
        Self::Softwood,
        Self::Hardwood,
        Self::Plastic,
        Self::AluminumBrass,
        Self::Steel,
        Self::WaxFoam,
    ];

    pub(super) fn default_material_id(self) -> &'static str {
        match self {
            Self::Softwood => "softwood",
            Self::Hardwood => "hardwood",
            Self::Plastic => "hdpe",
            Self::AluminumBrass => "al-6061",
            Self::Steel => "steel-1018",
            Self::WaxFoam => "wax",
        }
    }

    pub(super) fn variants(self) -> &'static [(&'static str, &'static str, &'static str)] {
        match self {
            Self::Softwood => &[("softwood", "Drewno miękkie / sklejka / MDF", "Softwood / Plywood / MDF")],
            Self::Hardwood => &[("hardwood", "Drewno twarde (dąb, klon)", "Hardwood (Oak / Maple)")],
            Self::Plastic => &[
                ("hdpe", "HDPE / tworzywo miękkie", "HDPE Plastic"),
                ("acetal", "Acetal (Delrin)", "Acetal (Delrin)"),
            ],
            Self::AluminumBrass => &[
                ("al-6061", "Aluminium 6061", "6061 Aluminum"),
                ("al-7075", "Aluminium 7075", "7075 Aluminum"),
                ("brass-360", "Mosiądz 360", "Brass 360"),
            ],
            Self::Steel => &[("steel-1018", "Stal konstrukcyjna (1018)", "Mild Steel (1018)")],
            Self::WaxFoam => &[("wax", "Wosk modelarski / pianka", "Machinable Wax / Foam")],
        }
    }

    pub(super) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Softwood => tr(lang, "Drewno miękkie / MDF", "Softwood / MDF"),
            Self::Hardwood => tr(lang, "Drewno twarde", "Hardwood"),
            Self::Plastic => tr(lang, "Tworzywa sztuczne", "Plastics"),
            Self::AluminumBrass => tr(lang, "Aluminium / Mosiądz", "Aluminum / Brass"),
            Self::Steel => tr(lang, "Stal konstrukcyjna", "Mild Steel"),
            Self::WaxFoam => tr(lang, "Pianka / Wosk", "Foam / Wax"),
        }
    }

    pub(super) fn subtitle(self, lang: Lang) -> &'static str {
        match self {
            Self::Softwood => tr(
                lang,
                "Sosna, sklejka, płyta MDF — szybkie posuwy",
                "Pine, plywood, MDF — faster feeds",
            ),
            Self::Hardwood => tr(
                lang,
                "Dąb, buk, klon, orzech — reliefy i V-Carve",
                "Oak, beech, maple, walnut — reliefs & V-Carve",
            ),
            Self::Plastic => tr(
                lang,
                "HDPE, Delrin, akryl — unikaj topienia wióra",
                "HDPE, Delrin, acrylic — avoid chip melting",
            ),
            Self::AluminumBrass => tr(
                lang,
                "6061, 7075, mosiądz 360 — płytkie przejścia + rampa",
                "6061, 7075, brass 360 — light passes + ramp",
            ),
            Self::Steel => tr(
                lang,
                "Stal miękka 1018 — małe WOC, sztywne mocowanie",
                "Mild steel 1018 — low WOC, rigid clamping",
            ),
            Self::WaxFoam => tr(
                lang,
                "Wosk frezerski, styrodur — szybkie testy ścieżek",
                "Machinable wax, foam — fast test cuts",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum WizardAxes {
    #[default]
    ThreeAxis,
    FourAxis,
    FiveAxis,
    Laser2D,
}

impl WizardAxes {
    pub(super) const ALL: [Self; 4] = [
        Self::ThreeAxis,
        Self::FourAxis,
        Self::FiveAxis,
        Self::Laser2D,
    ];

    pub(super) fn tier(self) -> UiMode {
        match self {
            Self::ThreeAxis | Self::Laser2D => UiMode::Standard,
            Self::FourAxis => UiMode::Advanced,
            Self::FiveAxis => UiMode::Expert,
        }
    }

    pub(super) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::ThreeAxis => tr(lang, "3 osie", "3-Axis"),
            Self::FourAxis => tr(lang, "4 osie (oś A)", "4-Axis (Rotary A)"),
            Self::FiveAxis => tr(lang, "5 osi", "5-Axis"),
            Self::Laser2D => tr(lang, "Laser 2D", "Laser 2D"),
        }
    }

    pub(super) fn subtitle(self, lang: Lang) -> &'static str {
        match self {
            Self::ThreeAxis => tr(
                lang,
                "Klasyczny ploter / frezarka XYZ (1 strona lub flip)",
                "Standard XYZ router / mill (single or two-sided flip)",
            ),
            Self::FourAxis => tr(
                lang,
                "Obróbka na walcu z osią obrotową A (4+1 lub ciągła)",
                "Rotary A-axis cylindrical work (4+1 or continuous)",
            ),
            Self::FiveAxis => tr(
                lang,
                "Pozycjonowanie 3+2 lub ciągła obróbka 5-osiowa",
                "3+2 indexed or simultaneous 5-axis machining",
            ),
            Self::Laser2D => tr(
                lang,
                "Cięcie i grawerowanie laserowe na płaskich arkuszach",
                "Laser cutting and engraving on flat sheets",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum WizardSetupMode {
    #[default]
    SingleSided,
    TwoSidedFlip,
    RotaryIndexed,
    RotarySimultaneous,
    FiveAxisIndexed,
    FiveAxisSimultaneous,
    LaserSheet,
}

impl WizardSetupMode {
    pub(super) fn modes_for(axes: WizardAxes) -> &'static [Self] {
        match axes {
            WizardAxes::ThreeAxis => &[Self::SingleSided, Self::TwoSidedFlip],
            WizardAxes::FourAxis => &[Self::RotaryIndexed, Self::RotarySimultaneous],
            WizardAxes::FiveAxis => &[Self::FiveAxisIndexed, Self::FiveAxisSimultaneous],
            WizardAxes::Laser2D => &[Self::LaserSheet],
        }
    }

    pub(super) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::SingleSided => tr(lang, "Jednostronnie (1 strona)", "Single-Sided (1 side)"),
            Self::TwoSidedFlip => tr(lang, "Dwustronnie (Flip A + B)", "Two-Sided (Flip A + B)"),
            Self::RotaryIndexed => tr(lang, "Indeksowany (4+1)", "Indexed (4+1)"),
            Self::RotarySimultaneous => tr(lang, "Symultaniczny (ciągły)", "Simultaneous (continuous)"),
            Self::FiveAxisIndexed => tr(lang, "Pozycjonowany (3+2)", "Indexed (3+2)"),
            Self::FiveAxisSimultaneous => tr(lang, "Symultaniczny 5-osiowy", "Simultaneous 5-Axis"),
            Self::LaserSheet => tr(lang, "Arkusz płaski", "Flat Sheet"),
        }
    }

    pub(super) fn subtitle(self, lang: Lang) -> &'static str {
        match self {
            Self::SingleSided => tr(
                lang,
                "Cała obróbka z góry bez przewracania materiału (G54)",
                "All machining from the top without flipping stock (G54)",
            ),
            Self::TwoSidedFlip => tr(
                lang,
                "Dwa setupy (G54 góra + G55 dół) z kołkami bazującymi",
                "Two setups (G54 top + G55 bottom) with dowel pins",
            ),
            Self::RotaryIndexed => tr(
                lang,
                "Obróbka płaszczyzn po kącie 0° / 90° / 180° / 270°",
                "Machining flat faces indexed at 0° / 90° / 180° / 270°",
            ),
            Self::RotarySimultaneous => tr(
                lang,
                "Ciągły ruch osi obrotowej A dla rzeźb, tralek i graweru",
                "Continuous A-axis motion for carvings, columns & wraps",
            ),
            Self::FiveAxisIndexed => tr(
                lang,
                "Ustawienie osi pod kątem i obróbka jak 3-osiowa",
                "Lock rotary angles and machine each tilted side",
            ),
            Self::FiveAxisSimultaneous => tr(
                lang,
                "Płynny ruch wszystkich 5 osi dla powierzchni swobodnych",
                "Fluid 5-axis motion for freeform surfaces & swarf",
            ),
            Self::LaserSheet => tr(lang, "Cięcie i grawer na płasko", "Flat sheet cut & engrave"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum WizardGoal {
    #[default]
    Relief3DFlat,
    Relief3DCurved,
    VCarveSign,
    PhotoOrEngrave,
    Inlay,
    Cut2DAndCabinetry,
    Solid3DCad,
    Moulding,
    FlipRelief3D,
    FlipMechanical3D,
    FlipPlaqueOrTray,
    RotaryRelief,
    RotaryMultiSided,
    RotaryEngrave,
    FiveAxisMultiSidedHoles,
    FiveAxisFreeform,
    FiveAxisSwarf,
    LaserCutAndEngrave,
    LaserPhotoRaster,
}

impl WizardGoal {
    pub(super) fn goals_for(axes: WizardAxes, mode: WizardSetupMode) -> &'static [Self] {
        match (axes, mode) {
            (WizardAxes::ThreeAxis, WizardSetupMode::TwoSidedFlip) => &[
                Self::FlipRelief3D,
                Self::FlipMechanical3D,
                Self::FlipPlaqueOrTray,
            ],
            (WizardAxes::ThreeAxis, _) => &[
                Self::Relief3DFlat,
                Self::Relief3DCurved,
                Self::VCarveSign,
                Self::PhotoOrEngrave,
                Self::Inlay,
                Self::Cut2DAndCabinetry,
                Self::Solid3DCad,
                Self::Moulding,
            ],
            (WizardAxes::FourAxis, WizardSetupMode::RotaryIndexed) => {
                &[Self::RotaryMultiSided, Self::RotaryEngrave]
            }
            (WizardAxes::FourAxis, _) => &[Self::RotaryRelief, Self::RotaryEngrave],
            (WizardAxes::FiveAxis, WizardSetupMode::FiveAxisIndexed) => {
                &[Self::FiveAxisMultiSidedHoles]
            }
            (WizardAxes::FiveAxis, _) => &[Self::FiveAxisFreeform, Self::FiveAxisSwarf],
            (WizardAxes::Laser2D, _) => &[Self::LaserCutAndEngrave, Self::LaserPhotoRaster],
        }
    }

    pub(super) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Relief3DFlat => tr(lang, "Relief 3D (płaska płyta)", "3D Relief (flat board)"),
            Self::Relief3DCurved => tr(lang, "Relief 3D (zakrzywiony)", "3D Relief (curved)"),
            Self::VCarveSign => tr(lang, "V-Carve / Tabliczka", "V-Carve / Signboard"),
            Self::PhotoOrEngrave => tr(lang, "Zdjęcie / Grawer", "Photo / Engraving"),
            Self::Inlay => tr(lang, "Intarsja / Inlay", "Inlay / Plug & Pocket"),
            Self::Cut2DAndCabinetry => tr(lang, "Wycinanie 2D / Kieszenie", "2D Cutout / Pockets"),
            Self::Solid3DCad => tr(lang, "Bryła 3D (STEP / STL)", "3D Solid (STEP / STL)"),
            Self::Moulding => tr(lang, "Listwy i profile (Moulding)", "Moulding / Profiles"),
            Self::FlipRelief3D => tr(lang, "Figurka / Relief 2-stronny", "Two-Sided Relief / Figure"),
            Self::FlipMechanical3D => tr(lang, "Część techniczna 2-stronna", "Two-Sided Mechanical Part"),
            Self::FlipPlaqueOrTray => tr(lang, "Dwustronna tabliczka / taca", "Two-Sided Plaque / Tray"),
            Self::RotaryRelief => tr(lang, "Rzeźba / Tralka na walcu", "Rotary Carving / Column"),
            Self::RotaryMultiSided => tr(lang, "Element wielościenny 4+1", "Multi-Sided 4+1 Part"),
            Self::RotaryEngrave => tr(lang, "Grawer na walcu", "Rotary Engraving"),
            Self::FiveAxisMultiSidedHoles => {
                tr(lang, "Korpus 3+2 i otwory pod kątem", "3+2 Body & Angled Holes")
            }
            Self::FiveAxisFreeform => tr(lang, "Powierzchnie swobodne / Formy", "Freeform Surfaces / Molds"),
            Self::FiveAxisSwarf => tr(lang, "Obróbka boczna (Swarf)", "Swarf Wall Machining"),
            Self::LaserCutAndEngrave => tr(lang, "Cięcie + grawer wektorowy", "Vector Cut & Engrave"),
            Self::LaserPhotoRaster => tr(lang, "Grawer bitmapy / zdjęcia", "Raster Photo Engraving"),
        }
    }

    pub(super) fn subtitle(self, lang: Lang) -> &'static str {
        match self {
            Self::Relief3DFlat => tr(
                lang,
                "Z-Level roughing + wykańczanie ballnose / tapered",
                "Z-Level roughing + ballnose / tapered finishing",
            ),
            Self::Relief3DCurved => tr(
                lang,
                "Płaskorzeźba nałożona na łuk lub kopułę",
                "Relief draped onto an arch or dome substrate",
            ),
            Self::VCarveSign => tr(
                lang,
                "Napisy i ramki frezem V z opcjonalnym płaskim dnem",
                "V-bit lettering & frames with optional flat bottom",
            ),
            Self::PhotoOrEngrave => tr(
                lang,
                "Photo V-Carve lub rylec diamentowy Diamond Drag",
                "Photo V-Carve or spring-loaded Diamond Drag",
            ),
            Self::Inlay => tr(
                lang,
                "Gniazdo + lustrzana wkładka (V-Carve Inlay)",
                "Socket + mirrored plug (V-Carve Inlay)",
            ),
            Self::Cut2DAndCabinetry => tr(
                lang,
                "Profile z mostkami, kieszenie i fazowanie 2D",
                "Tabbed profiles, pockets, and 2D chamfering",
            ),
            Self::Solid3DCad => tr(
                lang,
                "Adaptive Clearing, wykańczanie 3D i wiercenie otworów",
                "Adaptive Clearing, 3D finishing, and drilling",
            ),
            Self::Moulding => tr(
                lang,
                "Profile ciągnięte wzdłuż ścieżki prowadzącej",
                "Swept decorative profiles along a guide rail",
            ),
            Self::FlipRelief3D => tr(
                lang,
                "Strona A (G54) + obrót + strona B (G55)",
                "Side A (G54) + flip + side B (G55)",
            ),
            Self::FlipMechanical3D => tr(
                lang,
                "Adaptive + Contour z obu stron detalu STEP/STL",
                "Adaptive + Contour from both faces of STEP/STL",
            ),
            Self::FlipPlaqueOrTray => tr(
                lang,
                "Kieszenie i grawer po obu stronach deski",
                "Pockets and engraving on both faces of a board",
            ),
            Self::RotaryRelief => tr(
                lang,
                "Półfabrykat walcowy Ø60×150, oś A ciągła",
                "Cylindrical stock Ø60×150, continuous A-axis",
            ),
            Self::RotaryMultiSided => tr(
                lang,
                "Operacje 4+1 indeksowane na bokach wałka",
                "4+1 indexed operations around the cylinder",
            ),
            Self::RotaryEngrave => tr(
                lang,
                "Napisy i ornamenty owinięte na walcu",
                "Lettering & patterns wrapped around a cylinder",
            ),
            Self::FiveAxisMultiSidedHoles => tr(
                lang,
                "Uchylone płaszczyzny 3+2 i wiercenie 5-osiowe",
                "Tilted 3+2 faces and 5-axis hole drilling",
            ),
            Self::FiveAxisFreeform => tr(
                lang,
                "Zgrubne 5-osiowe i wykańczanie normalne do powierzchni",
                "5-axis roughing and surface-normal finishing",
            ),
            Self::FiveAxisSwarf => tr(
                lang,
                "Ścinanie bokiem frezu wzdłuż ścian pochylonych",
                "Flank milling along ruled tilted walls",
            ),
            Self::LaserCutAndEngrave => tr(
                lang,
                "Osobne warstwy cięcia i grawerowania wektorowego",
                "Separate vector cut and engrave layers",
            ),
            Self::LaserPhotoRaster => tr(
                lang,
                "Przygotowanie arkusza pod raster bitmapowy",
                "Sheet setup ready for bitmap rastering",
            ),
        }
    }

    pub(super) fn target_tab(self) -> AppTab {
        match self {
            Self::Relief3DCurved => AppTab::Sculpt,
            Self::VCarveSign
            | Self::PhotoOrEngrave
            | Self::Inlay
            | Self::Cut2DAndCabinetry
            | Self::Moulding
            | Self::FlipPlaqueOrTray
            | Self::LaserCutAndEngrave
            | Self::LaserPhotoRaster => AppTab::Design,
            Self::Relief3DFlat
            | Self::Solid3DCad
            | Self::FlipRelief3D
            | Self::FlipMechanical3D
            | Self::RotaryRelief
            | Self::RotaryMultiSided
            | Self::RotaryEngrave
            | Self::FiveAxisMultiSidedHoles
            | Self::FiveAxisFreeform
            | Self::FiveAxisSwarf => AppTab::Setup,
        }
    }

    pub(super) fn default_stock(self) -> StockDef {
        match self {
            Self::Relief3DFlat | Self::Relief3DCurved | Self::FlipRelief3D => StockDef::FixedBox {
                width: 300.0,
                depth: 200.0,
                height: 24.0,
            },
            Self::VCarveSign | Self::FlipPlaqueOrTray => StockDef::FixedBox {
                width: 300.0,
                depth: 150.0,
                height: 18.0,
            },
            Self::PhotoOrEngrave => StockDef::FixedBox {
                width: 200.0,
                depth: 150.0,
                height: 12.0,
            },
            Self::Inlay => StockDef::FixedBox {
                width: 150.0,
                depth: 150.0,
                height: 20.0,
            },
            Self::Cut2DAndCabinetry => StockDef::FixedBox {
                width: 400.0,
                depth: 300.0,
                height: 18.0,
            },
            Self::Solid3DCad | Self::FlipMechanical3D => StockDef::FixedBox {
                width: 160.0,
                depth: 120.0,
                height: 30.0,
            },
            Self::Moulding => StockDef::FixedBox {
                width: 320.0,
                depth: 100.0,
                height: 24.0,
            },
            Self::RotaryRelief | Self::RotaryMultiSided | Self::RotaryEngrave => {
                StockDef::Cylinder {
                    diameter: 60.0,
                    height: 150.0,
                }
            }
            Self::FiveAxisMultiSidedHoles | Self::FiveAxisFreeform | Self::FiveAxisSwarf => {
                StockDef::FixedBox {
                    width: 140.0,
                    depth: 140.0,
                    height: 60.0,
                }
            }
            Self::LaserCutAndEngrave | Self::LaserPhotoRaster => StockDef::FixedBox {
                width: 150.0,
                depth: 150.0,
                height: 4.0,
            },
        }
    }

    pub(super) fn default_origin(self) -> WorkOriginPreset {
        match self {
            Self::Relief3DFlat
            | Self::Relief3DCurved
            | Self::VCarveSign
            | Self::PhotoOrEngrave
            | Self::Inlay
            | Self::Moulding => WorkOriginPreset::TopCenter,
            Self::Cut2DAndCabinetry
            | Self::LaserCutAndEngrave
            | Self::LaserPhotoRaster
            | Self::Solid3DCad => WorkOriginPreset::TopFrontLeft,
            Self::FlipRelief3D | Self::FlipMechanical3D | Self::FlipPlaqueOrTray => {
                WorkOriginPreset::BottomCenter
            }
            Self::RotaryRelief
            | Self::RotaryMultiSided
            | Self::RotaryEngrave
            | Self::FiveAxisMultiSidedHoles
            | Self::FiveAxisFreeform
            | Self::FiveAxisSwarf => WorkOriginPreset::ModelOrigin,
        }
    }
}

// ── Recommendation Model ─────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub(super) struct RecommendedOp {
    pub name_pl: String,
    pub name_en: String,
    pub strategy: &'static str,
    pub tool_index: usize,
    pub params: serde_json::Value,
    pub spindle_speed: f64,
    pub feed_rate: f64,
    pub plunge_rate: f64,
    pub coolant: Coolant,
    pub stock_to_leave: f64,
}

#[derive(Debug, Clone)]
pub(super) struct WorkflowRecommendation {
    pub job_name_pl: String,
    pub job_name_en: String,
    pub ui_mode: UiMode,
    pub material_id: String,
    pub stock: StockDef,
    pub work_origin: WorkOriginPreset,
    pub post_processor: String,
    pub setups: Vec<MachiningSetup>,
    pub recommended_tools: Vec<Tool>,
    pub recommended_ops: Vec<RecommendedOp>,
    pub vector_layers: Vec<(String, [u8; 3])>,
    pub target_tab: AppTab,
    pub tips_pl: Vec<String>,
    pub tips_en: Vec<String>,
    pub next_steps_pl: [String; 3],
    pub next_steps_en: [String; 3],
}

#[derive(Debug, Clone)]
pub(super) struct ActiveWorkflowGuide {
    pub title_pl: String,
    pub title_en: String,
    pub tier: UiMode,
    pub target_tab: AppTab,
    pub next_steps_pl: [String; 3],
    pub next_steps_en: [String; 3],
}

// ── Cutting Parameter Calculation ────────────────────────────────────────────

fn round_to(val: f64, step: f64) -> f64 {
    if step <= 0.0 || !val.is_finite() {
        return val;
    }
    (val / step).round() * step
}

pub(super) fn calc_cutting_params(
    mat: &Material,
    tool: &Tool,
    is_finishing: bool,
    is_laser: bool,
) -> (f64, f64, f64) {
    if is_laser {
        return (0.0, 1200.0, 600.0);
    }
    if matches!(tool.shape, ToolShape::DiamondDrag { .. }) {
        return (0.0, 900.0, 300.0);
    }
    let dia = tool.shape.diameter().max(0.5);
    let raw_rpm = mat.rpm_for_diameter(dia);
    let rpm = round_to(raw_rpm.clamp(6000.0, 24000.0), 500.0);
    let flutes = tool.flutes.max(1);
    let scale = if is_finishing { 0.90 } else { 0.75 };
    let feed = round_to((mat.feed_rate(flutes, rpm) * scale).clamp(150.0, 4500.0), 50.0);
    let plunge = round_to((feed * 0.35).clamp(80.0, 1200.0), 25.0);
    (rpm, feed, plunge)
}

fn make_chamfer_tool(id: u32, name: &str, diameter: f64, angle_deg: f64, flute_length: f64) -> Tool {
    Tool {
        id,
        name: name.into(),
        shape: ToolShape::ChamferMill {
            tip_diameter: 0.0,
            diameter,
            taper_angle: angle_deg,
            flute_length,
        },
        overall_length: flute_length + 30.0,
        shank_diameter: diameter.max(6.0),
        holder: None,
        flutes: 2,
        presets: Vec::new(),
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    }
}

fn make_bull_nose_tool(
    id: u32,
    name: &str,
    diameter: f64,
    corner_radius: f64,
    flute_length: f64,
) -> Tool {
    Tool {
        id,
        name: name.into(),
        shape: ToolShape::BullNose {
            diameter,
            corner_radius,
            flute_length,
        },
        overall_length: flute_length + 32.0,
        shank_diameter: diameter,
        holder: None,
        flutes: 2,
        presets: Vec::new(),
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    }
}

fn make_drill_tool(id: u32, name: &str, diameter: f64, flute_length: f64) -> Tool {
    Tool {
        id,
        name: name.into(),
        shape: ToolShape::Drill {
            diameter,
            point_angle: 118.0,
            flute_length,
        },
        overall_length: flute_length + 35.0,
        shank_diameter: diameter,
        holder: None,
        flutes: 2,
        presets: Vec::new(),
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    }
}

fn coolant_for_material(material: WizardMaterial) -> Coolant {
    match material {
        WizardMaterial::AluminumBrass | WizardMaterial::Steel => Coolant::Mist,
        _ => Coolant::None,
    }
}

fn patch_json(mut base: serde_json::Value, pairs: &[(&str, serde_json::Value)]) -> serde_json::Value {
    if let Some(obj) = base.as_object_mut() {
        for (k, v) in pairs {
            obj.insert((*k).to_string(), v.clone());
        }
    }
    base
}

fn build_op(
    mat: &Material,
    material_group: WizardMaterial,
    tools: &[Tool],
    tool_index: usize,
    name_pl: &str,
    name_en: &str,
    strategy: &'static str,
    is_finishing: bool,
    is_laser: bool,
    stock_to_leave: f64,
    overrides: &[(&str, serde_json::Value)],
) -> RecommendedOp {
    let tool = &tools[tool_index];
    let (spindle_speed, feed_rate, plunge_rate) =
        calc_cutting_params(mat, tool, is_finishing, is_laser);
    let mut params = default_params_for(strategy);
    let mut merged = vec![
        ("feed_rate", serde_json::json!(feed_rate)),
        ("plunge_rate", serde_json::json!(plunge_rate)),
    ];
    if stock_to_leave > 0.0 {
        merged.push(("stock_to_leave", serde_json::json!(stock_to_leave)));
    }
    merged.extend_from_slice(overrides);
    params = patch_json(params, &merged);
    RecommendedOp {
        name_pl: name_pl.into(),
        name_en: name_en.into(),
        strategy,
        tool_index,
        params,
        spindle_speed,
        feed_rate,
        plunge_rate,
        coolant: if is_laser {
            Coolant::None
        } else {
            coolant_for_material(material_group)
        },
        stock_to_leave,
    }
}

pub(super) struct WizardState {
    pub open: bool,
    pub show_on_startup: bool,
    pub step: WizardStep,
    pub material: WizardMaterial,
    pub material_variant_id: String,
    pub axes: WizardAxes,
    pub setup_mode: WizardSetupMode,
    pub flip_axis: FlipAxis,
    pub goal: WizardGoal,
    // Editable quick-config overrides shown in Summary:
    pub stock_is_cylinder: bool,
    pub stock_w: f64,
    pub stock_d: f64,
    pub stock_h: f64,
    pub work_origin: WorkOriginPreset,
    pub post_processor: String,
    pub active_guide: Option<ActiveWorkflowGuide>,
}

impl WizardState {
    pub(super) fn new_closed() -> Self {
        let mut s = Self {
            open: false,
            show_on_startup: true,
            step: WizardStep::Material,
            material: WizardMaterial::Hardwood,
            material_variant_id: "hardwood".into(),
            axes: WizardAxes::ThreeAxis,
            setup_mode: WizardSetupMode::SingleSided,
            flip_axis: FlipAxis::FlipAroundX,
            goal: WizardGoal::Relief3DFlat,
            stock_is_cylinder: false,
            stock_w: 300.0,
            stock_d: 200.0,
            stock_h: 24.0,
            work_origin: WorkOriginPreset::TopCenter,
            post_processor: "GRBL".into(),
            active_guide: None,
        };
        s.apply_goal_defaults();
        s
    }

    pub(super) fn sync_from_job(&mut self, job: &Job) {
        if !job.machine.post_processor.is_empty() {
            self.post_processor = job.machine.post_processor.clone();
        }
    }

    pub(super) fn apply_goal_defaults(&mut self) {
        match self.goal.default_stock() {
            StockDef::Cylinder { diameter, height } => {
                self.stock_is_cylinder = true;
                self.stock_w = diameter;
                self.stock_d = diameter;
                self.stock_h = height;
            }
            StockDef::FixedBox {
                width,
                depth,
                height,
            } => {
                self.stock_is_cylinder = false;
                self.stock_w = width;
                self.stock_d = depth;
                self.stock_h = height;
            }
            _ => {
                self.stock_is_cylinder = false;
                self.stock_w = 200.0;
                self.stock_d = 150.0;
                self.stock_h = 24.0;
            }
        }
        self.work_origin = self.goal.default_origin();
    }

    pub(super) fn current_stock_def(&self) -> StockDef {
        if self.stock_is_cylinder {
            StockDef::Cylinder {
                diameter: self.stock_w.max(1.0),
                height: self.stock_h.max(1.0),
            }
        } else {
            StockDef::FixedBox {
                width: self.stock_w.max(1.0),
                depth: self.stock_d.max(1.0),
                height: self.stock_h.max(0.5),
            }
        }
    }

    pub(super) fn build_recommendation(&self) -> WorkflowRecommendation {
        let lib = MaterialLibrary::default();
        let mat_id = if lib.find_by_id_or_name(&self.material_variant_id).is_some() {
            self.material_variant_id.clone()
        } else {
            self.material.default_material_id().to_string()
        };
        let mat = lib
            .find_by_id_or_name(&mat_id)
            .unwrap_or(&lib.materials[0]);
        let is_metal = matches!(
            self.material,
            WizardMaterial::AluminumBrass | WizardMaterial::Steel
        );

        let stock = self.current_stock_def();
        let work_origin = self.work_origin;

        // Build setups
        let setups = match (self.axes, self.setup_mode) {
            (WizardAxes::ThreeAxis, WizardSetupMode::TwoSidedFlip) => vec![
                MachiningSetup {
                    id: openmill_core::job::new_entity_id(),
                    name: "Side A — Top".into(),
                    side: WorkSide::Top,
                    wcs_offset: "G54".into(),
                    work_origin,
                    flip_axis: Some(self.flip_axis),
                },
                MachiningSetup {
                    id: openmill_core::job::new_entity_id(),
                    name: "Side B — Bottom".into(),
                    side: WorkSide::Bottom,
                    wcs_offset: "G55".into(),
                    work_origin,
                    flip_axis: Some(self.flip_axis),
                },
            ],
            (WizardAxes::FourAxis, WizardSetupMode::RotaryIndexed) => vec![
                MachiningSetup {
                    id: openmill_core::job::new_entity_id(),
                    name: "Index 0° (G54)".into(),
                    side: WorkSide::Indexed,
                    wcs_offset: "G54".into(),
                    work_origin,
                    flip_axis: None,
                },
                MachiningSetup {
                    id: openmill_core::job::new_entity_id(),
                    name: "Index 180° (G55)".into(),
                    side: WorkSide::Indexed,
                    wcs_offset: "G55".into(),
                    work_origin,
                    flip_axis: None,
                },
            ],
            (WizardAxes::FiveAxis, WizardSetupMode::FiveAxisIndexed) => vec![
                MachiningSetup {
                    id: openmill_core::job::new_entity_id(),
                    name: "3+2 Top (G54)".into(),
                    side: WorkSide::Top,
                    wcs_offset: "G54".into(),
                    work_origin,
                    flip_axis: None,
                },
                MachiningSetup {
                    id: openmill_core::job::new_entity_id(),
                    name: "3+2 Tilted (G55)".into(),
                    side: WorkSide::Indexed,
                    wcs_offset: "G55".into(),
                    work_origin,
                    flip_axis: None,
                },
            ],
            _ => vec![MachiningSetup {
                id: openmill_core::job::new_entity_id(),
                name: "Setup 1 — G54".into(),
                side: WorkSide::Top,
                wcs_offset: "G54".into(),
                work_origin,
                flip_axis: None,
            }],
        };

        let mut tools = Vec::<Tool>::new();
        let mut ops = Vec::<RecommendedOp>::new();
        let mut vector_layers = Vec::<(String, [u8; 3])>::new();

        match self.goal {
            WizardGoal::Relief3DFlat | WizardGoal::Relief3DCurved | WizardGoal::FlipRelief3D => {
                tools.push(Tool::flat_end(1, "Flat Ø6 mm (Rough)", 6.0, 22.0));
                tools.push(Tool::ball_end(2, "Ball Ø2 mm (Finish)", 2.0, 12.0));
                tools.push(Tool::tapered_ball_nose(
                    3,
                    "Tapered Ball R0.5 mm (Detail)",
                    0.5,
                    5.0,
                    25.0,
                ));
                let rough_sd = if is_metal { 1.0 } else { 3.0 };
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Zgrubna reliefu (Z-Level)",
                    "Relief Roughing (Z-Level)",
                    "Relief Roughing",
                    false,
                    false,
                    0.6,
                    &[
                        ("pattern", serde_json::json!("ZLevelOffset")),
                        ("step_down", serde_json::json!(rough_sd)),
                        ("step_over", serde_json::json!(2.4)),
                    ],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    2,
                    "Wykańczająca detalu (R0.5)",
                    "Relief Finishing (R0.5)",
                    "Relief Finishing",
                    true,
                    false,
                    0.0,
                    &[("step_over", serde_json::json!(0.15))],
                ));
            }
            WizardGoal::VCarveSign => {
                tools.push(make_chamfer_tool(1, "V-Bit 90° Ø12", 12.0, 90.0, 10.0));
                tools.push(Tool::flat_end(2, "Flat Ø6 mm (Cutout / Flat)", 6.0, 22.0));
                vector_layers.push(("Ramka / Frame".into(), [249, 115, 22]));
                vector_layers.push(("Napis / Text".into(), [250, 204, 21]));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Grawer V-Carve 90°",
                    "Outline V-Carve 90°",
                    "Outline V-Carve",
                    true,
                    false,
                    0.0,
                    &[],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    1,
                    "Wycięcie tabliczki 2D",
                    "2D Sign Cutout",
                    "2D Profile",
                    false,
                    false,
                    0.0,
                    &[("step_down_mm", serde_json::json!(if is_metal { 1.0 } else { 4.0 }))],
                ));
            }
            WizardGoal::PhotoOrEngrave => {
                if is_metal || self.material == WizardMaterial::Plastic {
                    tools.push(Tool::diamond_drag(1, "Diamond Drag 90°", 90.0, 0.1, 1.5));
                    ops.push(build_op(
                        mat,
                        self.material,
                        &tools,
                        0,
                        "Grawer diamentowy (Diamond Drag)",
                        "Diamond Drag Engraving",
                        "Diamond Drag",
                        true,
                        false,
                        0.0,
                        &[],
                    ));
                } else {
                    tools.push(make_chamfer_tool(1, "V-Bit 60° Ø10", 10.0, 60.0, 12.0));
                    ops.push(build_op(
                        mat,
                        self.material,
                        &tools,
                        0,
                        "Grawer zdjęcia (Photo V-Carve)",
                        "Photo V-Carve",
                        "Photo V-Carve",
                        true,
                        false,
                        0.0,
                        &[],
                    ));
                }
                vector_layers.push(("Grawer / Engrave".into(), [250, 204, 21]));
            }
            WizardGoal::Inlay => {
                tools.push(make_chamfer_tool(1, "V-Bit 60° Ø10", 10.0, 60.0, 12.0));
                tools.push(Tool::flat_end(2, "Flat Ø3 mm (Clear)", 3.0, 14.0));
                vector_layers.push(("Gniazdo / Socket".into(), [249, 115, 22]));
                vector_layers.push(("Wkładka / Plug".into(), [250, 204, 21]));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Intarsja V-Carve Inlay",
                    "V-Carve Inlay",
                    "V-Carve Inlay",
                    true,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::Cut2DAndCabinetry | WizardGoal::FlipPlaqueOrTray => {
                tools.push(Tool::flat_end(1, "Flat Ø6 mm (Rough / Cut)", 6.0, 22.0));
                tools.push(Tool::flat_end(2, "Flat Ø3 mm (Detail)", 3.0, 14.0));
                tools.push(make_chamfer_tool(3, "Chamfer 90° Ø8", 8.0, 90.0, 8.0));
                vector_layers.push(("Kieszenie / Pockets".into(), [250, 204, 21]));
                vector_layers.push(("Wycięcie / Cutout".into(), [249, 115, 22]));
                let sd = if is_metal { 1.0 } else { 4.0 };
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Kieszeń 2D",
                    "2D Pocket",
                    "2D Pocket",
                    false,
                    false,
                    0.0,
                    &[],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Wycięcie konturu 2D",
                    "2D Profile Cutout",
                    "2D Profile",
                    false,
                    false,
                    0.0,
                    &[("step_down_mm", serde_json::json!(sd))],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    2,
                    "Fazowanie krawędzi 2D",
                    "2D Edge Chamfer",
                    "Chamfer 2D",
                    true,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::Solid3DCad | WizardGoal::FlipMechanical3D => {
                tools.push(Tool::flat_end(1, "Flat Ø6 mm (Adaptive)", 6.0, 22.0));
                tools.push(Tool::ball_end(2, "Ball Ø4 mm (Finish)", 4.0, 16.0));
                tools.push(make_drill_tool(3, "Drill Ø6 mm", 6.0, 35.0));
                let sd = if is_metal { 1.5 } else { 4.0 };
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Zgrubna adaptacyjna 3D",
                    "3D Adaptive Clearing",
                    "Adaptive Clearing",
                    false,
                    false,
                    0.3,
                    &[("step_down", serde_json::json!(sd))],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    1,
                    "Wykańczanie Contour Parallel",
                    "Contour Parallel Finishing",
                    "Contour Parallel",
                    true,
                    false,
                    0.0,
                    &[],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    2,
                    "Wiercenie otworów",
                    "Hole Drilling",
                    "5-Axis Drilling",
                    false,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::Moulding => {
                tools.push(Tool::ball_end(1, "Ball Ø6 mm (Moulding)", 6.0, 22.0));
                tools.push(Tool::flat_end(2, "Flat Ø6 mm (Cutout)", 6.0, 22.0));
                vector_layers.push(("Prowadnica / Rail".into(), [249, 115, 22]));
                vector_layers.push(("Profil / Profile".into(), [250, 204, 21]));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Profil ciągnięty (Moulding)",
                    "Moulding Sweep",
                    "Moulding",
                    true,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::RotaryRelief | WizardGoal::RotaryEngrave => {
                tools.push(Tool::flat_end(1, "Flat Ø6 mm (Rough)", 6.0, 22.0));
                tools.push(Tool::tapered_ball_nose(2, "Tapered Ball R0.5 mm", 0.5, 5.0, 25.0));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    1,
                    "Obróbka ciągła 4-osiowa",
                    "Simultaneous 4-Axis",
                    "Simultaneous 4-Axis",
                    true,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::RotaryMultiSided => {
                tools.push(Tool::flat_end(1, "Flat Ø6 mm (4+1)", 6.0, 22.0));
                tools.push(Tool::ball_end(2, "Ball Ø3 mm (Detail)", 3.0, 14.0));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Indeksowana 4+1",
                    "4+1 Indexed Machining",
                    "4+1 Indexed",
                    false,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::FiveAxisMultiSidedHoles => {
                tools.push(make_bull_nose_tool(1, "BullNose Ø6 R1 (3+2)", 6.0, 1.0, 22.0));
                tools.push(make_drill_tool(2, "Drill Ø6 mm", 6.0, 35.0));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Obróbka 3+2 indeksowana",
                    "3+2 Indexed Machining",
                    "3+2 Indexed",
                    false,
                    false,
                    0.0,
                    &[],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    1,
                    "Wiercenie 5-osiowe",
                    "5-Axis Drilling",
                    "5-Axis Drilling",
                    false,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::FiveAxisFreeform => {
                tools.push(make_bull_nose_tool(1, "BullNose Ø6 R1 (Rough)", 6.0, 1.0, 22.0));
                tools.push(Tool::ball_end(2, "Ball Ø4 mm (5-Axis Finish)", 4.0, 18.0));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Zgrubna 5-osiowa symultaniczna",
                    "Simultaneous 5-Axis Roughing",
                    "Simultaneous 5-Axis Roughing",
                    false,
                    false,
                    0.3,
                    &[],
                ));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    1,
                    "Wykańczanie normalne 5-osiowe",
                    "Surface Normal 5-Axis Finish",
                    "Surface Normal 5-Axis",
                    true,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::FiveAxisSwarf => {
                tools.push(Tool::flat_end(1, "Flat Ø6 mm (Swarf)", 6.0, 26.0));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Obróbka boczna Swarf 5-osiowa",
                    "5-Axis Swarf Machining",
                    "Swarf 5-Axis",
                    true,
                    false,
                    0.0,
                    &[],
                ));
            }
            WizardGoal::LaserCutAndEngrave | WizardGoal::LaserPhotoRaster => {
                tools.push(Tool::flat_end(1, "Laser Beam Ø0.2 mm", 0.2, 5.0));
                vector_layers.push(("Grawer / Engrave".into(), [250, 204, 21]));
                vector_layers.push(("Cięcie / Cut".into(), [249, 115, 22]));
                ops.push(build_op(
                    mat,
                    self.material,
                    &tools,
                    0,
                    "Grawer laserowy",
                    "Laser Engrave",
                    "Laser Cut / Engrave",
                    true,
                    true,
                    0.0,
                    &[],
                ));
                if self.goal == WizardGoal::LaserCutAndEngrave {
                    ops.push(build_op(
                        mat,
                        self.material,
                        &tools,
                        0,
                        "Cięcie laserowe",
                        "Laser Cut",
                        "Laser Cut / Engrave",
                        false,
                        true,
                        0.0,
                        &[],
                    ));
                }
            }
        }

        // Technological tips
        let mut tips_pl = Vec::new();
        let mut tips_en = Vec::new();
        match self.material {
            WizardMaterial::Softwood => {
                tips_pl.push("Dla sklejki rozważ frez downcut i mostki (tabs), aby ograniczyć wyrywanie forniru.".into());
                tips_en.push("For plywood, consider a downcut end mill and holding tabs to prevent tear-out.".into());
            }
            WizardMaterial::Hardwood => {
                tips_pl.push("Drewno twarde świetnie przenosi drobne detale — do reliefu warto użyć TaperedBall R0.5 lub R0.25.".into());
                tips_en.push("Hardwood holds fine details well — use TaperedBall R0.5 or R0.25 for crisp reliefs.".into());
            }
            WizardMaterial::Plastic => {
                tips_pl.push("Tworzywa: używaj frezów 1-piórowych (O-flute) i większego wióra, aby uniknąć topienia krawędzi.".into());
                tips_en.push("Plastics: prefer single-flute O-flute cutters and healthy chip load to avoid melting.".into());
            }
            WizardMaterial::AluminumBrass => {
                tips_pl.push("Aluminium/mosiądz: stosuj płytkie przejścia, wjazd rampą oraz mgłę olejową lub przedmuch powietrza.".into());
                tips_en.push("Aluminum/brass: use shallow passes, ramp entries, and mist coolant or air blast.".into());
            }
            WizardMaterial::Steel => {
                tips_pl.push("Stal: zadbaj o maksymalnie sztywne mocowanie, niskie Vc i małe WOC (15–25% średnicy).".into());
                tips_en.push("Steel: ensure rigid clamping, lower Vc, and small WOC (15–25% of diameter).".into());
            }
            WizardMaterial::WaxFoam => {
                tips_pl.push("Wosk/pianka doskonale nadaje się do szybkich prób geometrycznych przed obróbką docelową.".into());
                tips_en.push("Wax/foam is ideal for fast proof cuts before machining the final material.".into());
            }
        }
        if self.setup_mode == WizardSetupMode::TwoSidedFlip {
            tips_pl.push("Praca dwustronna (Flip): użyj asymetrycznych kołków bazujących oraz mostków mocujących na stronie B.".into());
            tips_en.push("Two-sided Flip: use asymmetric dowel pins and holding tabs on Side B.".into());
        }
        if self.axes == WizardAxes::FiveAxis {
            tips_pl.push("5 osi: przed wyjazdem na maszynę sprawdź symulację i kolizje oprawki (FK) dla wszystkich ustawień kątowych.".into());
            tips_en.push("5-axis: verify simulation and FK holder collisions across all rotary angles before cutting.".into());
        }
        if self.goal == WizardGoal::PhotoOrEngrave && is_metal {
            tips_pl.push("Diamond Drag pracuje z WYŁĄCZONYM wrzecionem (0 RPM) — ustaw docisk sprężyny ok. 0.5–1.5 mm.".into());
            tips_en.push("Diamond Drag runs with spindle OFF (0 RPM) — use ~0.5–1.5 mm spring preload.".into());
        }
        tips_pl.push("Bezpieczeństwo CNC: przed pierwszym prawdziwym skrawaniem zweryfikuj punkt zerowy G54 i wykonaj test „air-cut” nad materiałem.".into());
        tips_en.push("CNC safety: verify G54 work zero and run an elevated air-cut before real machining.".into());

        let (next_steps_pl, next_steps_en) = match self.goal.target_tab() {
            AppTab::Setup => (
                [
                    "1. Wczytaj model 3D (STL/3MF/STEP)".into(),
                    "2. Potwierdź półfabrykat i punkt G54".into(),
                    "3. Przejdź do CAM i wygeneruj ścieżki".into(),
                ],
                [
                    "1. Import a 3D model (STL/3MF/STEP)".into(),
                    "2. Confirm stock & G54 work zero".into(),
                    "3. Open CAM & generate toolpaths".into(),
                ],
            ),
            AppTab::Sculpt => (
                [
                    "1. Wczytaj relief lub utwórz z modelu".into(),
                    "2. Zastosuj podłoże krzywoliniowe (łuk/kopuła)".into(),
                    "3. Wygeneruj Z-Level Roughing + Finishing".into(),
                ],
                [
                    "1. Load a relief or init from model".into(),
                    "2. Apply curved substrate (arch/dome)".into(),
                    "3. Generate Z-Level Roughing + Finishing".into(),
                ],
            ),
            _ => (
                [
                    "1. Narysuj / zaimportuj wektory lub bitmapę".into(),
                    "2. Przypisz warstwy w zakładce CAM".into(),
                    "3. Sprawdź symulację i wyeksportuj G-code".into(),
                ],
                [
                    "1. Draw or import vectors / bitmap".into(),
                    "2. Assign layers in the CAM workspace".into(),
                    "3. Verify simulation & export G-code".into(),
                ],
            ),
        };

        let job_name_pl = format!(
            "{} · {}",
            self.goal.label(Lang::Pl),
            self.material.label(Lang::Pl)
        );
        let job_name_en = format!(
            "{} · {}",
            self.goal.label(Lang::En),
            self.material.label(Lang::En)
        );

        WorkflowRecommendation {
            job_name_pl,
            job_name_en,
            ui_mode: self.axes.tier(),
            material_id: mat_id,
            stock,
            work_origin,
            post_processor: self.post_processor.clone(),
            setups,
            recommended_tools: tools,
            recommended_ops: ops,
            vector_layers,
            target_tab: self.goal.target_tab(),
            tips_pl,
            tips_en,
            next_steps_pl,
            next_steps_en,
        }
    }
}

// ── UI Components ────────────────────────────────────────────────────────────

fn wizard_card(
    ui: &mut egui::Ui,
    selected: bool,
    tier: Option<UiMode>,
    title: &str,
    subtitle: &str,
    width: f32,
    height: f32,
    lang: Lang,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    let hovered = resp.hovered();
    let fill = if selected {
        tier.map(tier_bg).unwrap_or(BG_ELEVATED)
    } else if hovered {
        BG_ELEVATED
    } else {
        BG_CARD
    };
    let stroke_color = if selected {
        tier.map(tier_color).unwrap_or(ACCENT_ORANGE)
    } else if hovered {
        ACCENT_ORANGE_HOVER
    } else {
        BORDER_SUBTLE
    };
    let stroke_w = if selected || hovered { 1.6_f32 } else { 1.0_f32 };

    ui.painter()
        .rect(rect, Rounding::same(7.0), fill, Stroke::new(stroke_w, stroke_color));

    let inner = rect.shrink2(Vec2::new(12.0, 10.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                if let Some(t) = tier {
                    tier_badge(ui, t, lang);
                }
                ui.label(
                    egui::RichText::new(title)
                        .strong()
                        .size(14.5)
                        .color(if selected {
                            tier.map(tier_color).unwrap_or(ACCENT_YELLOW)
                        } else {
                            TEXT_PRIMARY
                        }),
                );
            });
            ui.add_space(4.0);
            ui.label(egui::RichText::new(subtitle).size(12.0).color(TEXT_MUTED));
        });
    });

    resp
}

impl OpenMillApp {
    pub(super) fn open_workflow_wizard(&mut self) {
        self.wizard.sync_from_job(&self.job);
        self.wizard.step = WizardStep::Material;
        self.wizard.open = true;
    }

    pub(super) fn apply_workflow_wizard(&mut self, create_ops: bool) {
        let rec = self.wizard.build_recommendation();
        let lang = self.lang;

        let mut job = Self::blank_job();
        job.name = tr(lang, &rec.job_name_pl, &rec.job_name_en).to_string();
        job.material_id = Some(rec.material_id.clone());
        job.stock = rec.stock.clone();
        job.work_origin = rec.work_origin;
        job.program_uses_work_origin = true;
        job.setups = rec.setups.clone();
        job.active_setup = 0;
        if !rec.post_processor.is_empty() {
            job.machine.post_processor = rec.post_processor.clone();
        }

        // Preserve existing user tools while assigning collision-free IDs to recommended tools.
        job.tools = self.job.tools.clone();
        let mut tool_ids = Vec::with_capacity(rec.recommended_tools.len());
        let mut next_id = job.tools.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        for mut tool in rec.recommended_tools.clone() {
            if let Some(existing) = job
                .tools
                .iter()
                .find(|t| t.name == tool.name && t.shape == tool.shape)
            {
                tool_ids.push(existing.id);
            } else {
                if job.tools.iter().any(|t| t.id == tool.id) {
                    tool.id = next_id;
                    next_id += 1;
                } else {
                    next_id = next_id.max(tool.id + 1);
                }
                tool_ids.push(tool.id);
                job.tools.push(tool);
            }
        }

        // Add starter vector layers for 2D / sign / inlay / laser workflows.
        for (idx, (name, color)) in rec.vector_layers.iter().enumerate() {
            job.vectors.layers.push(VectorLayer {
                id: format!("wf-layer-{}", idx + 1),
                name: name.clone(),
                visible: true,
                locked: false,
                color: Some(*color),
            });
        }

        if create_ops {
            for rop in &rec.recommended_ops {
                let tool_id = tool_ids[rop.tool_index];
                job.operations.push(Operation {
                    id: openmill_core::job::new_entity_id(),
                    name: tr(lang, &rop.name_pl, &rop.name_en).to_string(),
                    tool_id,
                    strategy: rop.strategy.to_string(),
                    params: rop.params.clone(),
                    spindle_speed: rop.spindle_speed,
                    feed_rate: rop.feed_rate,
                    plunge_rate: rop.plunge_rate,
                    coolant: rop.coolant,
                    gcode_command: String::new(),
                    stock_to_leave: rop.stock_to_leave,
                    leads: Default::default(),
                    enabled: true,
                });
            }
        }

        self.ui_mode = rec.ui_mode;
        self.replace_document(job, None, None);
        self.history.reset(&self.job);
        self.autosave.mark_saved(&self.job);
        self.refresh_viewport_stock();
        self.fit_3d_camera();
        self.design.fit = true;
        self.selected_op = (!self.job.operations.is_empty()).then_some(0);
        self.wizard.active_guide = Some(ActiveWorkflowGuide {
            title_pl: rec.job_name_pl,
            title_en: rec.job_name_en,
            tier: rec.ui_mode,
            target_tab: rec.target_tab,
            next_steps_pl: rec.next_steps_pl,
            next_steps_en: rec.next_steps_en,
        });
        self.wizard.open = false;
        self.switch_workflow_tab(rec.target_tab);
        self.log.push(format!(
            "{} {}",
            tr(lang, "Zastosowano kreator projektu:", "Applied workflow wizard:"),
            self.job.name
        ));
    }

    pub(super) fn show_workflow_guide_banner(&mut self, ctx: &egui::Context) {
        if self.smoke_test.is_some() {
            return;
        }
        let Some(guide) = self.wizard.active_guide.clone() else {
            return;
        };
        let lang = self.lang;
        let mut dismiss = false;
        let mut reopen = false;
        let mut jump_cam = false;
        let mut do_import = false;

        egui::TopBottomPanel::top("workflow_guide_banner")
            .frame(
                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 5.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    tier_badge(ui, guide.tier, lang);
                    ui.label(
                        egui::RichText::new(tr(lang, &guide.title_pl, &guide.title_en))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.separator();
                    let steps = match lang {
                        Lang::Pl => &guide.next_steps_pl,
                        Lang::En => &guide.next_steps_en,
                    };
                    for (i, step) in steps.iter().enumerate() {
                        if i > 0 {
                            ui.label(egui::RichText::new("→").color(ACCENT_ORANGE));
                        }
                        ui.label(egui::RichText::new(step).size(12.0).color(TEXT_MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("×")
                            .on_hover_text(tr(lang, "Ukryj pasek wskazówek", "Dismiss guide banner"))
                            .clicked()
                        {
                            dismiss = true;
                        }
                        if ui
                            .small_button(tr(lang, "Kreator…", "Wizard…"))
                            .clicked()
                        {
                            reopen = true;
                        }
                        if guide.target_tab == AppTab::Setup {
                            if ui
                                .small_button(tr(lang, "Importuj 3D…", "Import 3D…"))
                                .clicked()
                            {
                                do_import = true;
                            }
                        } else if ui
                            .small_button(tr(lang, "Otwórz CAM", "Open CAM"))
                            .clicked()
                        {
                            jump_cam = true;
                        }
                    });
                });
            });

        if dismiss {
            self.wizard.active_guide = None;
        }
        if reopen {
            self.open_workflow_wizard();
        }
        if do_import {
            self.action_import_model();
        }
        if jump_cam {
            self.switch_workflow_tab(AppTab::Manufacturing);
        }
    }

    pub(super) fn show_workflow_wizard_modal(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.wizard.open = false;
            return;
        }

        let lang = self.lang;
        let screen = ctx.screen_rect();

        // Dim backdrop scrim
        egui::Area::new(egui::Id::new("workflow_wizard_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, Rounding::ZERO, Color32::from_black_alpha(150));
            });

        let mut close_wizard = false;
        let mut apply_mode: Option<bool> = None; // Some(true) = full, Some(false) = settings only
        let mut toggle_lang: Option<Lang> = None;
        let mut save_prefs_now: Option<bool> = None;

        egui::Window::new("workflow_wizard_modal")
            .id(egui::Id::new("workflow_wizard_modal"))
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(760.0, 560.0))
            .frame(
                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.5_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(18.0)),
            )
            .show(ctx, |ui| {
                // Header
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(tr(
                                lang,
                                "Kreator projektu KestrelCAM",
                                "KestrelCAM Workflow Wizard",
                            ))
                            .heading()
                            .strong()
                            .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(tr(
                                lang,
                                "Odpowiedz na kilka prostych pytań — dobierzemy tryb, materiał, narzędzia i strategię.",
                                "Answer a few quick questions — we'll propose the tier, stock, tools, and starter ops.",
                            ))
                            .size(12.5)
                            .color(TEXT_MUTED),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        if ui.button(tr(lang, "Pomiń", "Skip")).clicked() {
                            close_wizard = true;
                        }
                        let next_lang = match lang {
                            Lang::Pl => Lang::En,
                            Lang::En => Lang::Pl,
                        };
                        if ui.button(tr(next_lang, "PL", "EN")).clicked() {
                            toggle_lang = Some(next_lang);
                        }
                    });
                });

                ui.add_space(10.0);

                // Step breadcrumbs
                ui.horizontal_wrapped(|ui| {
                    let is_laser = self.wizard.axes == WizardAxes::Laser2D;
                    let steps: &[(WizardStep, &str)] = if is_laser {
                        &[
                            (WizardStep::Material, tr(lang, "1. Materiał", "1. Material")),
                            (WizardStep::Axes, tr(lang, "2. Osie", "2. Axes")),
                            (WizardStep::Goal, tr(lang, "3. Cel", "3. Goal")),
                            (WizardStep::Summary, tr(lang, "4. Plan", "4. Plan")),
                        ]
                    } else {
                        &[
                            (WizardStep::Material, tr(lang, "1. Materiał", "1. Material")),
                            (WizardStep::Axes, tr(lang, "2. Osie", "2. Axes")),
                            (WizardStep::SetupMode, tr(lang, "3. Tryb", "3. Mode")),
                            (WizardStep::Goal, tr(lang, "4. Cel", "4. Goal")),
                            (WizardStep::Summary, tr(lang, "5. Plan", "5. Plan")),
                        ]
                    };
                    for (idx, (st, label)) in steps.iter().enumerate() {
                        if idx > 0 {
                            ui.label(egui::RichText::new("›").color(TEXT_MUTED));
                        }
                        let active = self.wizard.step == *st;
                        let resp = egui::Frame::none()
                            .fill(if active { ACCENT_ORANGE } else { BG_ELEVATED })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if active { ACCENT_ORANGE } else { BORDER_SUBTLE },
                            ))
                            .rounding(Rounding::same(5.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(*label)
                                        .size(12.0)
                                        .strong()
                                        .color(if active { INK_DARK } else { TEXT_MUTED }),
                                );
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            self.wizard.step = *st;
                            if *st == WizardStep::Summary {
                                self.wizard.apply_goal_defaults();
                            }
                        }
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                // Main step content area
                let content_h = 395.0;
                egui::ScrollArea::vertical()
                    .max_height(content_h)
                    .min_scrolled_height(content_h)
                    .show(ui, |ui| match self.wizard.step {
                        WizardStep::Material => {
                            ui.label(
                                egui::RichText::new(tr(
                                    lang,
                                    "W jakim materiale dzisiaj pracujesz?",
                                    "What material are you machining today?",
                                ))
                                .size(15.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                            );
                            ui.add_space(10.0);
                            let card_w = 228.0;
                            let card_h = 96.0;
                            for row in WizardMaterial::ALL.chunks(3) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    for mat in row {
                                        let selected = self.wizard.material == *mat;
                                        if wizard_card(
                                            ui,
                                            selected,
                                            None,
                                            mat.label(lang),
                                            mat.subtitle(lang),
                                            card_w,
                                            card_h,
                                            lang,
                                        )
                                        .clicked()
                                        {
                                            self.wizard.material = *mat;
                                            self.wizard.material_variant_id =
                                                mat.default_material_id().to_string();
                                            self.wizard.step = WizardStep::Axes;
                                        }
                                    }
                                });
                                ui.add_space(12.0);
                            }
                        }
                        WizardStep::Axes => {
                            ui.label(
                                egui::RichText::new(tr(
                                    lang,
                                    "Ile osi lub jaki typ maszyny używasz?",
                                    "How many axes / what machine type?",
                                ))
                                .size(15.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                            );
                            ui.add_space(10.0);
                            let card_w = 348.0;
                            let card_h = 104.0;
                            for row in WizardAxes::ALL.chunks(2) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    for ax in row {
                                        let selected = self.wizard.axes == *ax;
                                        if wizard_card(
                                            ui,
                                            selected,
                                            Some(ax.tier()),
                                            ax.label(lang),
                                            ax.subtitle(lang),
                                            card_w,
                                            card_h,
                                            lang,
                                        )
                                        .clicked()
                                        {
                                            self.wizard.axes = *ax;
                                            let modes = WizardSetupMode::modes_for(*ax);
                                            if !modes.contains(&self.wizard.setup_mode) {
                                                self.wizard.setup_mode = modes[0];
                                            }
                                            let goals =
                                                WizardGoal::goals_for(*ax, self.wizard.setup_mode);
                                            if !goals.contains(&self.wizard.goal) {
                                                self.wizard.goal = goals[0];
                                            }
                                            if *ax == WizardAxes::Laser2D {
                                                self.wizard.step = WizardStep::Goal;
                                            } else {
                                                self.wizard.step = WizardStep::SetupMode;
                                            }
                                        }
                                    }
                                });
                                ui.add_space(12.0);
                            }
                        }
                        WizardStep::SetupMode => {
                            let question = match self.wizard.axes {
                                WizardAxes::ThreeAxis => {
                                    tr(lang, "Czy obrabiasz dwustronnie (Flip)?", "Two-sided flip machining?")
                                }
                                WizardAxes::FourAxis => {
                                    tr(lang, "Jak wykorzystujesz 4. oś (oś A)?", "How do you use the 4th axis (A)?")
                                }
                                WizardAxes::FiveAxis => {
                                    tr(lang, "Jaki tryb pracy 5-osiowej?", "Which 5-axis machining mode?")
                                }
                                WizardAxes::Laser2D => tr(lang, "Tryb lasera", "Laser mode"),
                            };
                            ui.label(
                                egui::RichText::new(question)
                                    .size(15.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(12.0);
                            let modes = WizardSetupMode::modes_for(self.wizard.axes);
                            let card_w = 348.0;
                            let card_h = 128.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                for mode in modes {
                                    let selected = self.wizard.setup_mode == *mode;
                                    if wizard_card(
                                        ui,
                                        selected,
                                        Some(self.wizard.axes.tier()),
                                        mode.label(lang),
                                        mode.subtitle(lang),
                                        card_w,
                                        card_h,
                                        lang,
                                    )
                                    .clicked()
                                    {
                                        self.wizard.setup_mode = *mode;
                                        let goals =
                                            WizardGoal::goals_for(self.wizard.axes, *mode);
                                        if !goals.contains(&self.wizard.goal) {
                                            self.wizard.goal = goals[0];
                                        }
                                        self.wizard.step = WizardStep::Goal;
                                    }
                                }
                            });
                        }
                        WizardStep::Goal => {
                            ui.label(
                                egui::RichText::new(tr(lang, "Co dzisiaj robimy?", "What are we making today?"))
                                    .size(15.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(10.0);
                            let goals =
                                WizardGoal::goals_for(self.wizard.axes, self.wizard.setup_mode);
                            let cols = if goals.len() <= 2 { 2 } else { 3 };
                            let card_w = if cols == 2 { 348.0 } else { 228.0 };
                            let card_h = if cols == 2 { 112.0 } else { 94.0 };
                            for row in goals.chunks(cols) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    for g in row {
                                        let selected = self.wizard.goal == *g;
                                        if wizard_card(
                                            ui,
                                            selected,
                                            None,
                                            g.label(lang),
                                            g.subtitle(lang),
                                            card_w,
                                            card_h,
                                            lang,
                                        )
                                        .clicked()
                                        {
                                            self.wizard.goal = *g;
                                            self.wizard.apply_goal_defaults();
                                            self.wizard.step = WizardStep::Summary;
                                        }
                                    }
                                });
                                ui.add_space(10.0);
                            }
                        }
                        WizardStep::Summary => {
                            let rec = self.wizard.build_recommendation();
                            ui.horizontal_wrapped(|ui| {
                                tier_badge(ui, rec.ui_mode, lang);
                                ui.label(
                                    egui::RichText::new(tr(lang, &rec.job_name_pl, &rec.job_name_en))
                                        .size(15.5)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                            });
                            ui.add_space(8.0);

                            // Editable Quick-Config Card
                            card_frame().show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;

                                    // Material variant picker (if multiple variants exist)
                                    let variants = self.wizard.material.variants();
                                    if variants.len() > 1 {
                                        ui.label(tr(lang, "Gatunek:", "Grade:"));
                                        let cur_label = variants
                                            .iter()
                                            .find(|(id, _, _)| *id == self.wizard.material_variant_id)
                                            .map(|(_, pl, en)| tr(lang, pl, en))
                                            .unwrap_or_else(|| tr(lang, variants[0].1, variants[0].2));
                                        egui::ComboBox::from_id_salt("wizard_mat_variant")
                                            .width(150.0)
                                            .selected_text(cur_label)
                                            .show_ui(ui, |ui| {
                                                for (id, pl, en) in variants {
                                                    ui.selectable_value(
                                                        &mut self.wizard.material_variant_id,
                                                        (*id).to_string(),
                                                        tr(lang, pl, en),
                                                    );
                                                }
                                            });
                                    }

                                    // Controller picker
                                    ui.label(tr(lang, "Kontroler:", "Controller:"));
                                    egui::ComboBox::from_id_salt("wizard_post_processor")
                                        .width(115.0)
                                        .selected_text(&self.wizard.post_processor)
                                        .show_ui(ui, |ui| {
                                            for name in POST_PROCESSOR_NAMES {
                                                ui.selectable_value(
                                                    &mut self.wizard.post_processor,
                                                    (*name).to_string(),
                                                    *name,
                                                );
                                            }
                                        });

                                    // Work origin
                                    ui.label("G54:");
                                    let origin_label = |o: WorkOriginPreset| match o {
                                        WorkOriginPreset::TopFrontLeft => tr(lang, "Góra-Przód-Lewy", "Top-Front-Left"),
                                        WorkOriginPreset::TopCenter => tr(lang, "Góra-Środek", "Top-Center"),
                                        WorkOriginPreset::BottomFrontLeft => tr(lang, "Dół-Przód-Lewy", "Bottom-Front-Left"),
                                        WorkOriginPreset::BottomCenter => tr(lang, "Dół-Środek", "Bottom-Center"),
                                        WorkOriginPreset::ModelOrigin => tr(lang, "Początek układu", "Model Origin"),
                                    };
                                    egui::ComboBox::from_id_salt("wizard_work_origin")
                                        .width(135.0)
                                        .selected_text(origin_label(self.wizard.work_origin))
                                        .show_ui(ui, |ui| {
                                            for o in [
                                                WorkOriginPreset::TopFrontLeft,
                                                WorkOriginPreset::TopCenter,
                                                WorkOriginPreset::BottomFrontLeft,
                                                WorkOriginPreset::BottomCenter,
                                                WorkOriginPreset::ModelOrigin,
                                            ] {
                                                ui.selectable_value(
                                                    &mut self.wizard.work_origin,
                                                    o,
                                                    origin_label(o),
                                                );
                                            }
                                        });
                                });

                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(tr(lang, "Półfabrykat [mm]:", "Stock [mm]:"));
                                    if self.wizard.stock_is_cylinder {
                                        ui.add(
                                            egui::DragValue::new(&mut self.wizard.stock_w)
                                                .range(5.0..=1000.0)
                                                .prefix("Ø "),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut self.wizard.stock_h)
                                                .range(5.0..=2000.0)
                                                .prefix("L "),
                                        );
                                    } else {
                                        ui.add(
                                            egui::DragValue::new(&mut self.wizard.stock_w)
                                                .range(5.0..=3000.0)
                                                .prefix("W "),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut self.wizard.stock_d)
                                                .range(5.0..=3000.0)
                                                .prefix("D "),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut self.wizard.stock_h)
                                                .range(1.0..=500.0)
                                                .prefix("H "),
                                        );
                                    }
                                    if self.wizard.setup_mode == WizardSetupMode::TwoSidedFlip {
                                        ui.separator();
                                        ui.label(tr(lang, "Oś obrotu:", "Flip axis:"));
                                        ui.selectable_value(
                                            &mut self.wizard.flip_axis,
                                            FlipAxis::FlipAroundX,
                                            "Flip X",
                                        );
                                        ui.selectable_value(
                                            &mut self.wizard.flip_axis,
                                            FlipAxis::FlipAroundY,
                                            "Flip Y",
                                        );
                                    }
                                });
                            });

                            ui.add_space(8.0);

                            // Two-column tools + operations preview
                            ui.columns(2, |cols| {
                                card_frame().show(&mut cols[0], |ui| {
                                    ui.strong(tr(
                                        lang,
                                        "Proponowane narzędzia",
                                        "Recommended Tools",
                                    ));
                                    ui.add_space(4.0);
                                    let mat_lib = MaterialLibrary::default();
                                    let mat = mat_lib
                                        .find_by_id_or_name(&rec.material_id)
                                        .unwrap_or(&mat_lib.materials[0]);
                                    for t in &rec.recommended_tools {
                                        let (rpm, feed, plunge) = calc_cutting_params(
                                            mat,
                                            t,
                                            false,
                                            self.wizard.axes == WizardAxes::Laser2D,
                                        );
                                        ui.label(
                                            egui::RichText::new(&t.name)
                                                .strong()
                                                .size(12.5)
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Ø{:.2} mm · {:.0} RPM · F{:.0} · Plunge {:.0}",
                                                t.shape.diameter(),
                                                rpm,
                                                feed,
                                                plunge
                                            ))
                                            .size(11.5)
                                            .color(TEXT_MUTED),
                                        );
                                        ui.add_space(3.0);
                                    }
                                });

                                card_frame().show(&mut cols[1], |ui| {
                                    ui.strong(tr(
                                        lang,
                                        "Proponowana kolejka operacji",
                                        "Suggested Operations",
                                    ));
                                    ui.add_space(4.0);
                                    for (i, op) in rec.recommended_ops.iter().enumerate() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(format!("{}.", i + 1))
                                                    .strong()
                                                    .color(ACCENT_ORANGE),
                                            );
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    &op.name_pl,
                                                    &op.name_en,
                                                ))
                                                .size(12.5)
                                                .color(TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("[{}]", op.strategy))
                                                    .size(11.0)
                                                    .color(TEXT_MUTED),
                                            );
                                        });
                                    }
                                });
                            });

                            ui.add_space(8.0);

                            // Tips card with amber border
                            egui::Frame::none()
                                .fill(BG_ELEVATED)
                                .stroke(Stroke::new(1.0_f32, ACCENT_AMBER))
                                .rounding(Rounding::same(6.0))
                                .inner_margin(egui::Margin::same(10.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(tr(
                                            lang,
                                            "Wskazówki technologiczne",
                                            "Technological Tips",
                                        ))
                                        .strong()
                                        .color(ACCENT_YELLOW),
                                    );
                                    ui.add_space(3.0);
                                    let tips = match lang {
                                        Lang::Pl => &rec.tips_pl,
                                        Lang::En => &rec.tips_en,
                                    };
                                    for tip in tips {
                                        ui.label(
                                            egui::RichText::new(format!("• {tip}"))
                                                .size(12.0)
                                                .color(TEXT_PRIMARY),
                                        );
                                    }
                                });
                        }
                    });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);

                // Footer controls
                ui.horizontal(|ui| {
                    let mut show_startup = self.wizard.show_on_startup;
                    if ui
                        .checkbox(
                            &mut show_startup,
                            tr(lang, "Pokazuj przy uruchomieniu", "Show on startup"),
                        )
                        .changed()
                    {
                        self.wizard.show_on_startup = show_startup;
                        save_prefs_now = Some(show_startup);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.wizard.step == WizardStep::Summary {
                            if ui
                                .add(primary_button(tr(
                                    lang,
                                    "Zastosuj i rozpocznij",
                                    "Apply & Start",
                                )))
                                .clicked()
                            {
                                apply_mode = Some(true);
                            }
                            if ui
                                .button(tr(lang, "Tylko ustawienia", "Settings Only"))
                                .clicked()
                            {
                                apply_mode = Some(false);
                            }
                        }
                        if self.wizard.step != WizardStep::Material
                            && ui.button(tr(lang, "← Wstecz", "← Back")).clicked()
                        {
                            self.wizard.step = match self.wizard.step {
                                WizardStep::Material => WizardStep::Material,
                                WizardStep::Axes => WizardStep::Material,
                                WizardStep::SetupMode => WizardStep::Axes,
                                WizardStep::Goal => {
                                    if self.wizard.axes == WizardAxes::Laser2D {
                                        WizardStep::Axes
                                    } else {
                                        WizardStep::SetupMode
                                    }
                                }
                                WizardStep::Summary => WizardStep::Goal,
                            };
                        }
                    });
                });
            });

        if let Some(new_lang) = toggle_lang {
            self.lang = new_lang;
        }
        if let Some(show_on_startup) = save_prefs_now {
            save_prefs(&WizardPrefs { show_on_startup });
        }
        if let Some(create_ops) = apply_mode {
            self.apply_workflow_wizard(create_ops);
        } else if close_wizard {
            self.wizard.open = false;
        }
    }
}

// ── Unit Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::STRATEGIES;

    #[test]
    fn all_decision_tree_combinations_produce_valid_recommendations() {
        let lib = MaterialLibrary::default();
        for &material in &WizardMaterial::ALL {
            for &axes in &WizardAxes::ALL {
                for &mode in WizardSetupMode::modes_for(axes) {
                    for &goal in WizardGoal::goals_for(axes, mode) {
                        let mut ws = WizardState::new_closed();
                        ws.material = material;
                        ws.material_variant_id = material.default_material_id().to_string();
                        ws.axes = axes;
                        ws.setup_mode = mode;
                        ws.goal = goal;
                        ws.apply_goal_defaults();
                        let rec = ws.build_recommendation();

                        assert!(
                            lib.find_by_id_or_name(&rec.material_id).is_some(),
                            "unknown material_id {}",
                            rec.material_id
                        );
                        assert!(
                            rec.stock.validate().is_ok(),
                            "invalid stock for {goal:?}: {:?}",
                            rec.stock
                        );
                        assert!(
                            !rec.recommended_tools.is_empty(),
                            "no tools recommended for {goal:?}"
                        );
                        for tool in &rec.recommended_tools {
                            assert!(
                                tool.shape.validate_profile().is_ok(),
                                "invalid tool {} for {goal:?}",
                                tool.name
                            );
                        }
                        assert!(
                            !rec.recommended_ops.is_empty(),
                            "no ops recommended for {goal:?}"
                        );
                        for op in &rec.recommended_ops {
                            assert!(
                                STRATEGIES.contains(&op.strategy),
                                "strategy {} missing from STRATEGIES",
                                op.strategy
                            );
                            assert!(op.tool_index < rec.recommended_tools.len());
                            assert!(op.spindle_speed.is_finite() && op.spindle_speed >= 0.0);
                            assert!(op.feed_rate.is_finite() && op.feed_rate > 0.0);
                            assert!(op.plunge_rate.is_finite() && op.plunge_rate > 0.0);
                            let tool = &rec.recommended_tools[op.tool_index];
                            let is_drag_or_laser = axes == WizardAxes::Laser2D
                                || matches!(tool.shape, ToolShape::DiamondDrag { .. });
                            if is_drag_or_laser {
                                assert_eq!(op.spindle_speed, 0.0);
                            } else {
                                assert!(op.spindle_speed > 0.0);
                            }
                        }
                        assert!(!rec.tips_pl.is_empty() && !rec.tips_en.is_empty());
                        assert!(rec.next_steps_pl.iter().all(|s| !s.is_empty()));
                        assert!(rec.next_steps_en.iter().all(|s| !s.is_empty()));
                    }
                }
            }
        }
    }

    #[test]
    fn axes_map_to_expected_visibility_tiers() {
        assert_eq!(WizardAxes::ThreeAxis.tier(), UiMode::Standard);
        assert_eq!(WizardAxes::Laser2D.tier(), UiMode::Standard);
        assert_eq!(WizardAxes::FourAxis.tier(), UiMode::Advanced);
        assert_eq!(WizardAxes::FiveAxis.tier(), UiMode::Expert);
    }

    #[test]
    fn two_sided_flip_creates_two_setups_with_flip_axis() {
        let mut ws = WizardState::new_closed();
        ws.axes = WizardAxes::ThreeAxis;
        ws.setup_mode = WizardSetupMode::TwoSidedFlip;
        ws.flip_axis = FlipAxis::FlipAroundY;
        ws.goal = WizardGoal::FlipRelief3D;
        let rec = ws.build_recommendation();
        assert_eq!(rec.setups.len(), 2);
        assert_eq!(rec.setups[0].side, WorkSide::Top);
        assert_eq!(rec.setups[0].wcs_offset, "G54");
        assert_eq!(rec.setups[0].flip_axis, Some(FlipAxis::FlipAroundY));
        assert_eq!(rec.setups[1].side, WorkSide::Bottom);
        assert_eq!(rec.setups[1].wcs_offset, "G55");
        assert_eq!(rec.setups[1].flip_axis, Some(FlipAxis::FlipAroundY));
    }

    #[test]
    fn prefs_round_trip_in_temp_dir() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wizard_prefs.json");
        assert!(load_prefs_from(&path).show_on_startup);
        save_prefs_to(&path, &WizardPrefs { show_on_startup: false }).unwrap();
        assert!(!load_prefs_from(&path).show_on_startup);
        save_prefs_to(&path, &WizardPrefs { show_on_startup: true }).unwrap();
        assert!(load_prefs_from(&path).show_on_startup);
    }

    #[test]
    fn apply_workflow_wizard_updates_app_state_with_and_without_ops() {
        let mut app = OpenMillApp::initial_state(None, None);
        app.wizard.material = WizardMaterial::AluminumBrass;
        app.wizard.material_variant_id = "al-6061".into();
        app.wizard.axes = WizardAxes::FiveAxis;
        app.wizard.setup_mode = WizardSetupMode::FiveAxisSimultaneous;
        app.wizard.goal = WizardGoal::FiveAxisFreeform;
        app.wizard.apply_goal_defaults();
        app.wizard.post_processor = "FluidNC".into();
        app.wizard.open = true;

        app.apply_workflow_wizard(true);
        assert!(!app.wizard.open);
        assert_eq!(app.ui_mode, UiMode::Expert);
        assert_eq!(app.job.material_id.as_deref(), Some("al-6061"));
        assert_eq!(app.job.machine.post_processor, "FluidNC");
        assert!(!app.job.operations.is_empty());
        assert!(app.wizard.active_guide.is_some());
        assert_eq!(app.active_tab, AppTab::Setup);

        // Settings-only mode
        app.wizard.material = WizardMaterial::Hardwood;
        app.wizard.material_variant_id = "hardwood".into();
        app.wizard.axes = WizardAxes::ThreeAxis;
        app.wizard.setup_mode = WizardSetupMode::SingleSided;
        app.wizard.goal = WizardGoal::VCarveSign;
        app.wizard.apply_goal_defaults();
        app.wizard.post_processor = "GRBL".into();

        app.apply_workflow_wizard(false);
        assert_eq!(app.ui_mode, UiMode::Standard);
        assert_eq!(app.job.material_id.as_deref(), Some("hardwood"));
        assert_eq!(app.job.machine.post_processor, "GRBL");
        assert!(app.job.operations.is_empty());
        assert_eq!(app.active_tab, AppTab::Design);
        assert!(app.job.vectors.layers.iter().any(|l| l.id == "wf-layer-1"));
        assert!(app.job.vectors.layers.iter().any(|l| l.id == "wf-layer-2"));
        assert_eq!(app.job.vectors.layers.len(), 3); // default layer + 2 starter layers
    }
}
