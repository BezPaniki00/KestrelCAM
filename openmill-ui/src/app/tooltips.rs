//! Centralized bilingual (PL/EN) tooltip and tier registry across all 4 UI domains:
//! 1) Tool shapes, geometric parameters & ToolLibrary v1
//! 2) 2D Design tools, bitmap tracing, nesting, relief & production panels
//! 3) Setup, stock, WCS, machine kinematics, G53, streamer, STEP & fixtures
//! 4) CAM Operation Inspector, E14/Tiling/Deviation & all 31 strategies.

use super::theme::{strategy_tier, Lang, UiMode};
use openmill_core::ToolShape;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SettingTip {
    pub tier: UiMode,
    pub label_pl: &'static str,
    pub label_en: &'static str,
    pub tip_pl: &'static str,
    pub tip_en: &'static str,
}

impl SettingTip {
    #[allow(dead_code)]
    #[inline]
    pub(super) const fn label(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Pl => self.label_pl,
            Lang::En => self.label_en,
        }
    }

    #[inline]
    pub(super) const fn tip(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Pl => self.tip_pl,
            Lang::En => self.tip_en,
        }
    }
}

const fn tip(
    tier: UiMode,
    label_pl: &'static str,
    label_en: &'static str,
    tip_pl: &'static str,
    tip_en: &'static str,
) -> SettingTip {
    SettingTip {
        tier,
        label_pl,
        label_en,
        tip_pl,
        tip_en,
    }
}

/// Complete registry of bilingual setting & tool tooltips keyed by stable identifier.
pub(super) const ALL_TIPS: &[(&str, SettingTip)] = &[
    // ── 1. Tool Shapes (all 12 ToolShape variants) ──────────────────────────
    (
        "tool_shape_flat_end",
        tip(
            UiMode::Standard,
            "Frez walcowy (Flat End)",
            "Flat End Mill",
            "Frez walcowy o płaskim czole do kieszeni, konturów 2D i zgrubnej obróbki 3D.",
            "Square-end cylindrical cutter for 2D pockets, profiles, and 3D roughing.",
        ),
    ),
    (
        "tool_shape_ball_end",
        tip(
            UiMode::Standard,
            "Frez kulisty (Ball End)",
            "Ball End Mill",
            "Frez z półkulistym końcem o promieniu R = D/2 do gładkiego wykańczania powierzchni 3D.",
            "Hemispherical cutter (R = D/2) for smooth 3D surface and relief finishing.",
        ),
    ),
    (
        "tool_shape_bull_nose",
        tip(
            UiMode::Standard,
            "Frez torusowy (Bull Nose)",
            "Bull Nose Mill",
            "Frez walcowy z zaokrąglonym narożem; łączy sztywność czoła z trwałością promienia.",
            "Corner-radius end mill combining flat-bottom efficiency with stronger rounded corners.",
        ),
    ),
    (
        "tool_shape_chamfer_mill",
        tip(
            UiMode::Standard,
            "Frez stożkowy / grawerski V-Bit",
            "Chamfer / V-Bit Mill",
            "Narzędzie stożkowe do fazowania krawędzi oraz precyzyjnego grawerowania V-Carve.",
            "Angled conical cutter for edge chamfering and V-Carve engraving.",
        ),
    ),
    (
        "tool_shape_drill",
        tip(
            UiMode::Standard,
            "Wiertło (Drill)",
            "Twist Drill",
            "Wiertło kręte lub nawiertak o zadanym kącie wierzchołkowym do cykli wiercenia osiowego.",
            "Standard twist or center drill with defined point angle for axial hole cycles.",
        ),
    ),
    (
        "tool_shape_tapered_mill",
        tip(
            UiMode::Standard,
            "Frez stożkowy płaski (Tapered)",
            "Tapered End Mill",
            "Frez o stożkowych bokach i płaskiej końcówce do ścian pochylonych i głębokich kieszeni.",
            "Conical-side flat-tip cutter for drafted walls and deep narrow pockets.",
        ),
    ),
    (
        "tool_shape_tapered_ball_nose",
        tip(
            UiMode::Standard,
            "Frez stożkowy kulisty",
            "Tapered Ball Nose",
            "Sztywny frez stożkowy ze stycznym końcem kulistym do dokładnych płaskorzeźb i form 3D.",
            "Rigid conical cutter with tangent ball tip for fine 3D reliefs and molds.",
        ),
    ),
    (
        "tool_shape_lollipop",
        tip(
            UiMode::Standard,
            "Frez kulowy podcinający (Lollipop)",
            "Lollipop Undercut Mill",
            "Kula robocza na węższej szyjce umożliwiająca obróbkę podcięć i zaokrągleń od spodu.",
            "Spherical head on a reduced neck for undercuts and back-chamfering.",
        ),
    ),
    (
        "tool_shape_dovetail",
        tip(
            UiMode::Standard,
            "Frez jaskółczy ogon (Dovetail)",
            "Dovetail / T-Slot Mill",
            "Frez poszerzany ku dołowi do rowków teowych i połączeń na jaskółczy ogon.",
            "Undercutting angled cutter for dovetail joints and T-slot channels.",
        ),
    ),
    (
        "tool_shape_thread_mill",
        tip(
            UiMode::Standard,
            "Frez do gwintów (Thread Mill)",
            "Thread Mill",
            "Frez jedno- lub wielozębny do frezowania gwintów wewnętrznych i zewnętrznych ruchem śrubowym.",
            "Single- or multi-form cutter for helical internal and external thread milling.",
        ),
    ),
    (
        "tool_shape_diamond_drag",
        tip(
            UiMode::Standard,
            "Rylec diamentowy (Diamond Drag)",
            "Diamond Drag Engraver",
            "Narzędzie sprężynowe z końcówką diamentową pracujące bez obrotów wrzeciona.",
            "Spring-loaded diamond tip for scratch engraving with spindle stopped.",
        ),
    ),
    (
        "tool_shape_form_tool",
        tip(
            UiMode::Standard,
            "Frez kształtowy (Form Tool)",
            "Form / Molding Cutter",
            "Frez profilowy opisany własną krzywą (wysokość, promień) od końcówki w górę.",
            "Custom profile cutter defined by monotonic (height, radius) pairs from the tip up.",
        ),
    ),
    // ── Tool Geometric Fields & Library ─────────────────────────────────────
    (
        "tool_id",
        tip(
            UiMode::Standard,
            "Numer narzędzia (T)",
            "Tool Number (T)",
            "Numer T używany w kodzie NC (np. T1 M06) oraz w skojarzeniach z maszyną.",
            "T-number emitted in NC output (e.g. T1 M06) and matched per machine.",
        ),
    ),
    (
        "tool_name",
        tip(
            UiMode::Standard,
            "Nazwa narzędzia",
            "Tool Name",
            "Czytelna etykieta narzędzia widoczna w drzewie operacji i karcie ustawczej.",
            "Human-readable tool label shown in the operations tree and setup sheet.",
        ),
    ),
    (
        "tool_diameter",
        tip(
            UiMode::Standard,
            "Średnica robocza",
            "Cutting Diameter",
            "Zewnętrzna średnica części skrawającej narzędzia w milimetrach.",
            "Maximum cutting diameter of the tool tip or head in millimetres.",
        ),
    ),
    (
        "tool_flute_length",
        tip(
            UiMode::Standard,
            "Długość robocza (ostrza)",
            "Flute Length",
            "Wysokość części skrawającej (rowków) ograniczająca bezpieczną głębokość frezowania.",
            "Axial length of cutting flutes governing maximum safe engagement depth.",
        ),
    ),
    (
        "tool_corner_radius",
        tip(
            UiMode::Standard,
            "Promień naroża",
            "Corner Radius",
            "Promień zaokrąglenia krawędzi freza torusowego (od 0 do połowy średnicy).",
            "Toroidal corner radius on a bull-nose cutter (0 to half diameter).",
        ),
    ),
    (
        "tool_tip_diameter",
        tip(
            UiMode::Standard,
            "Średnica wierzchołka",
            "Tip Diameter",
            "Płaska średnica samego czubka freza stożkowego lub grawerskiego.",
            "Flat diameter at the very tip of a chamfer or tapered cutter.",
        ),
    ),
    (
        "tool_taper_angle",
        tip(
            UiMode::Standard,
            "Kąt stożka",
            "Taper Angle",
            "Kąt całkowity V-bitu lub kąt pochylenia ścianki na stronę dla freza stożkowego.",
            "Included V-angle for chamfer mills or per-side wall taper angle.",
        ),
    ),
    (
        "tool_point_angle",
        tip(
            UiMode::Standard,
            "Kąt wierzchołkowy",
            "Point Angle",
            "Całkowity kąt stożka wiertła (typowo 118° dla stali lub 135° dla stopów twardych).",
            "Included drill point angle (typically 118° general-purpose or 135°).",
        ),
    ),
    (
        "tool_tip_radius",
        tip(
            UiMode::Standard,
            "Promień końcówki",
            "Tip Radius",
            "Promień kulistego czubka freza stożkowego kulistego lub diamentu grawerskiego.",
            "Spherical tip radius for tapered ball-nose or diamond drag tools.",
        ),
    ),
    (
        "tool_side_angle_deg",
        tip(
            UiMode::Standard,
            "Kąt pochylenia boku",
            "Side Taper Angle",
            "Kąt pochylenia krawędzi bocznej mierzony od osi narzędzia na jedną stronę.",
            "Per-side conical flank angle measured from the tool axis.",
        ),
    ),
    (
        "tool_neck_diameter",
        tip(
            UiMode::Standard,
            "Średnica szyjki",
            "Neck Diameter",
            "Zredukowana średnica przewężenia nad kulą roboczą umożliwiająca podcinanie.",
            "Reduced neck diameter above the spherical head for undercut clearance.",
        ),
    ),
    (
        "tool_width",
        tip(
            UiMode::Standard,
            "Wysokość części tnącej",
            "Cutting Width",
            "Wysokość stożka roboczego freza jaskółczy ogon mierzona od czoła w górę.",
            "Axial height of the dovetail cutting cone measured from the bottom face.",
        ),
    ),
    (
        "tool_angle",
        tip(
            UiMode::Standard,
            "Kąt podcięcia",
            "Dovetail Angle",
            "Kąt pochylenia podcinającego boku od osi narzędzia na stronę.",
            "Inward undercut angle from the tool axis per side.",
        ),
    ),
    (
        "tool_pitch",
        tip(
            UiMode::Standard,
            "Skok gwintu",
            "Thread Pitch",
            "Skok gwintu [mm] odpowiadający posuwowi osiowemu na jeden pełny obrót śrubowy.",
            "Thread pitch [mm] matching axial advance per helical revolution.",
        ),
    ),
    (
        "tool_num_teeth",
        tip(
            UiMode::Standard,
            "Liczba zębów gwintownika",
            "Number of Teeth",
            "Liczba rzędów zębów na frezie do gwintów (1 dla jednozębnego).",
            "Number of axial tooth profiles on the thread mill (1 for single-point).",
        ),
    ),
    (
        "tool_spring_preload_mm",
        tip(
            UiMode::Standard,
            "Skok docisku sprężyny",
            "Spring Preload Travel",
            "Maksymalny roboczy ugięcia sprężyny rylca diamentowego przy zagłębieniu.",
            "Maximum rated spring compression travel for the diamond drag engraver.",
        ),
    ),
    (
        "tool_form_profile",
        tip(
            UiMode::Standard,
            "Profil freza kształtowego",
            "Form Cutter Profile",
            "Monotoniczna tabela punktów (wysokość mm, promień mm) definiująca zarys ostrza.",
            "Monotonic list of (height mm, radius mm) knots defining the form profile.",
        ),
    ),
    (
        "tool_overall_length",
        tip(
            UiMode::Standard,
            "Długość całkowita (wysięg)",
            "Overall Stickout Length",
            "Całkowity wysięg narzędzia od czoła oprawki do czubka używany w kontroli kolizji.",
            "Total stickout from holder face to tool tip used for holder collision checks.",
        ),
    ),
    (
        "tool_shank_diameter",
        tip(
            UiMode::Standard,
            "Średnica chwytu",
            "Shank Diameter",
            "Średnica części mocowanej w tulejce lub oprawce.",
            "Diameter of the cylindrical shank clamped in the collet or holder.",
        ),
    ),
    (
        "tool_flutes",
        tip(
            UiMode::Standard,
            "Liczba ostrzy (piór)",
            "Flute Count",
            "Liczba ostrzy skrawających wykorzystywana do wyliczania posuwu na ząb.",
            "Number of cutting flutes used to calculate chip load and feed rates.",
        ),
    ),
    (
        "tool_presets",
        tip(
            UiMode::Standard,
            "Presety skrawania",
            "Cutting Presets",
            "Zapisane zestawy obrotów, posuwu, zagłębienia i kroku bocznego przypisane do narzędzia.",
            "Saved RPM, feed, plunge, and step-over presets attached to the tool.",
        ),
    ),
    (
        "tool_chip_load",
        tip(
            UiMode::Advanced,
            "Posuw na ząb (fz)",
            "Chip Load (fz)",
            "Grubość wióra przypadająca na jedno ostrze podczas obrotu [mm/ząb].",
            "Feed per tooth per revolution [mm/tooth] used to derive cutting feed.",
        ),
    ),
    (
        "tool_cutting_speed_vc",
        tip(
            UiMode::Advanced,
            "Prędkość skrawania (Vc)",
            "Cutting Speed (Vc)",
            "Liniowa prędkość obwodowa ostrza [m/min] dla wybranego materiału.",
            "Surface cutting speed [m/min] for the active workpiece material.",
        ),
    ),
    (
        "tool_cutting_data",
        tip(
            UiMode::Advanced,
            "Dane skrawania (materiał × maszyna)",
            "Material & Machine Cutting Data",
            "Parametry fz, Vc, ap i ae automatycznie dobierane dla pary materiał i maszyna.",
            "Per-material and per-machine chip load, Vc, step-down, and stepover rules.",
        ),
    ),
    (
        "tool_machine_assignment_t",
        tip(
            UiMode::Advanced,
            "Numer T dla maszyny",
            "Per-Machine T-Number",
            "Przypisuje narzędziu właściwy numer gniazda w magazynie wybranej maszyny.",
            "Maps this tool to its magazine T-slot number on the selected machine.",
        ),
    ),
    (
        "tool_library_export_v1",
        tip(
            UiMode::Advanced,
            "Eksport biblioteki v1",
            "Export ToolLibrary v1",
            "Zapisuje narzędzia wraz z danymi skrawania i numerami T do przenośnego pliku JSON.",
            "Exports tools, cutting data, and machine T-assignments to ToolLibrary v1 JSON.",
        ),
    ),
    (
        "tool_library_import_v1",
        tip(
            UiMode::Advanced,
            "Import biblioteki v1",
            "Import ToolLibrary v1",
            "Wczytuje narzędzia i dane skrawania z biblioteki v1 dla aktywnej maszyny i materiału.",
            "Imports tools and resolves cutting data for the active machine and material.",
        ),
    ),
    (
        "tool_shared_library",
        tip(
            UiMode::Advanced,
            "Paczka zespołowa (E15C)",
            "Shared Team Package",
            "Synchronizuje współdzieloną bibliotekę narzędzi, maszyn i szablonów w trybie tylko do odczytu lub scalania.",
            "Imports or exports shared team tool, machine, and template packages.",
        ),
    ),
    (
        "tool_change_gcode",
        tip(
            UiMode::Advanced,
            "Własny G-code wymiany narzędzia",
            "Tool-Change G-Code",
            "Sekwencja G-code wstawiana przy zmianie narzędzia zamiast domyślnego M06.",
            "Custom G-code sequence emitted on tool changes instead of default M06.",
        ),
    ),
    // ── 2. 2D Design Tools & Panels ─────────────────────────────────────────
    (
        "design_select",
        tip(
            UiMode::Standard,
            "Wybór i edycja obiektów",
            "Select & Edit",
            "Zaznacza wektory, umożliwia przesuwanie, skalowanie, obrót i edycję węzłów.",
            "Selects vectors for moving, scaling, rotating, and node editing.",
        ),
    ),
    (
        "design_line",
        tip(
            UiMode::Standard,
            "Linia (odcinek)",
            "Line Segment",
            "Rysuje pojedynczy odcinek między dwoma wskazanymi punktami z przyciąganiem.",
            "Draws a straight segment between two snapped points.",
        ),
    ),
    (
        "design_polyline",
        tip(
            UiMode::Standard,
            "Łamana (Polyline)",
            "Polyline",
            "Tworzy ciąg odcinków otwartych lub domknięty wielokąt.",
            "Draws a multi-segment open polyline or closed polygon.",
        ),
    ),
    (
        "design_circle",
        tip(
            UiMode::Standard,
            "Okrąg",
            "Circle",
            "Rysuje okrąg przez środek i promień lub średnicę.",
            "Draws a circle by center and radius or diameter.",
        ),
    ),
    (
        "design_rectangle",
        tip(
            UiMode::Standard,
            "Prostokąt",
            "Rectangle",
            "Rysuje prostokąt z opcjonalnym promieniem zaokrąglenia naroży.",
            "Draws a rectangle with optional corner fillet radius.",
        ),
    ),
    (
        "design_polygon",
        tip(
            UiMode::Standard,
            "Wielokąt foremny",
            "Regular Polygon",
            "Tworzy wielokąt foremny o zadanej liczbie boków i promieniu.",
            "Creates a regular polygon with configurable side count and radius.",
        ),
    ),
    (
        "design_star",
        tip(
            UiMode::Standard,
            "Gwiazda",
            "Star",
            "Tworzy gwiazdę o regulowanej liczbie ramion oraz promieniu wewnętrznym i zewnętrznym.",
            "Creates a star with configurable points and inner/outer radii.",
        ),
    ),
    (
        "design_arc",
        tip(
            UiMode::Standard,
            "Łuk",
            "Arc",
            "Rysuje łuk kołowy przechodzący przez zadane punkty lub kąty.",
            "Draws a circular arc from start, end, and bulge/center points.",
        ),
    ),
    (
        "design_bezier",
        tip(
            UiMode::Standard,
            "Krzywa Béziera",
            "Bezier Curve",
            "Rysuje płynną krzywą sześcienną z punktami kontrolnymi stycznymi.",
            "Draws smooth cubic Bezier splines with editable control handles.",
        ),
    ),
    (
        "design_freehand",
        tip(
            UiMode::Standard,
            "Rysunek odręczny",
            "Freehand Sketch",
            "Rejestruje ruch kursora jako płynnie uproszczoną ścieżkę wektorową.",
            "Captures pointer strokes as smoothed vector curves.",
        ),
    ),
    (
        "design_clipart",
        tip(
            UiMode::Standard,
            "Biblioteka clipartów",
            "Clipart Library",
            "Wstawia gotowe kształty geometryczne i ozdobne bezpośrednio na arkusz 2D.",
            "Inserts built-in geometric and decorative vector motifs into the 2D canvas.",
        ),
    ),
    (
        "design_lettering",
        tip(
            UiMode::Standard,
            "Napisy i typografia",
            "Lettering / Text",
            "Tworzy edytowalne napisy wektorowe, napisy na łuku oraz układy blokowe.",
            "Creates editable vector text, text-on-arc, and boxed layouts.",
        ),
    ),
    (
        "design_font_ttf_shx",
        tip(
            UiMode::Standard,
            "Czcionki TTF / SHX",
            "TTF / SHX Fonts",
            "Obsługuje czcionki obrysowe TrueType/OpenType oraz jednośladowe czcionki grawerskie SHX.",
            "Supports outline TrueType/OpenType fonts and single-stroke SHX engraving fonts.",
        ),
    ),
    (
        "design_layers",
        tip(
            UiMode::Standard,
            "Warstwy 2D",
            "2D Layers",
            "Organizuje wektory na warstwach z kontrolą widoczności, koloru i blokady edycji.",
            "Organizes vectors into layers with visibility, color, and lock toggles.",
        ),
    ),
    (
        "design_svg_dxf_import",
        tip(
            UiMode::Standard,
            "Import SVG / DXF",
            "SVG / DXF Import",
            "Wczytuje rysunki wektorowe SVG i DXF z zachowaniem skali i warstw.",
            "Imports SVG and DXF drawings preserving layers and dimensions.",
        ),
    ),
    (
        "design_dxf_unitless",
        tip(
            UiMode::Advanced,
            "Jednostka DXF bez jednostek",
            "Unitless DXF Unit",
            "Wymusza interpretację współrzędnych (mm/cal) w plikach DXF pozbawionych nagłówka jednostek.",
            "Selects assumed units (mm/inch) when a DXF file omits INSUNITS.",
        ),
    ),
    (
        "design_import_partial",
        tip(
            UiMode::Expert,
            "Częściowy import (pomiń nieobsługiwane)",
            "Partial Import (Omit Unsupported)",
            "Importuje rozpoznane krzywe z SVG/DXF nawet jeśli plik zawiera nieobsługiwane prymitywy.",
            "Imports supported geometry while skipping unsupported SVG/DXF entities.",
        ),
    ),
    (
        "design_flatten_elevation",
        tip(
            UiMode::Expert,
            "Spłaszcz niezerową wysokość DXF do XY",
            "Flatten Nonzero DXF Elevation to XY",
            "Rzutuje obiekty DXF o niezerowej współrzędnej Z na płaszczyznę roboczą XY.",
            "Projects DXF entities with nonzero Z elevation onto the 2D XY plane.",
        ),
    ),
    (
        "trace_load",
        tip(
            UiMode::Standard,
            "Trasowanie bitmapy",
            "Bitmap Tracing",
            "Konwertuje obraz rastrowy na czyste ścieżki wektorowe do grawerowania lub wycinania.",
            "Vectorizes a bitmap image into clean closed contours for carving or profiling.",
        ),
    ),
    (
        "trace_threshold",
        tip(
            UiMode::Advanced,
            "Próg binaryzacji",
            "Trace Threshold",
            "Próg jasności (0–255) oddzielający tło od obiektu pierwszego planu.",
            "Luminance cutoff (0–255) separating foreground from background.",
        ),
    ),
    (
        "trace_speck_filter",
        tip(
            UiMode::Advanced,
            "Usuń drobne szumy do (px)",
            "Remove Specks Up To",
            "Odrzuca drobne izolowane wyspy mniejsze niż zadana liczba pikseli.",
            "Filters out small isolated noise islands below the pixel area limit.",
        ),
    ),
    (
        "trace_fill_holes",
        tip(
            UiMode::Expert,
            "Wypełnij otwory do (px)",
            "Fill Holes Up To",
            "Zamyka drobne wewnętrzne prześwity w trasowanej masce przed utworzeniem wektorów.",
            "Closes small interior pinholes in the foreground mask before vectorizing.",
        ),
    ),
    (
        "trace_outline_smoothing",
        tip(
            UiMode::Advanced,
            "Wygładzanie konturu (px)",
            "Outline Smoothing (px)",
            "Promień wygładzania schodkowego brzegu pikseli przed dopasowaniem krzywych.",
            "Corner smoothing radius applied to pixelated boundaries before curve fitting.",
        ),
    ),
    (
        "trace_multicolor",
        tip(
            UiMode::Standard,
            "Wielokolorowe warstwy (2–12)",
            "Multi-Color Layers (2–12)",
            "Kwantyzuje obraz do 2–12 kolorów i tworzy osobną warstwę wektorów dla każdego z nich.",
            "Quantizes the bitmap into 2–12 colors and creates one vector layer per color.",
        ),
    ),
    (
        "trace_invert",
        tip(
            UiMode::Standard,
            "Odwróć maskę",
            "Invert Foreground",
            "Zamienia obszar jasny z ciemnym podczas trasowania.",
            "Swaps foreground and background polarity when tracing.",
        ),
    ),
    (
        "design_gizmo",
        tip(
            UiMode::Standard,
            "Gizmo transformacji 2D",
            "2D Transform Gizmo",
            "Interaktywne uchwyty przesuwania, skalowania i obrotu zaznaczonych wektorów.",
            "Interactive canvas handles for moving, scaling, and rotating selected vectors.",
        ),
    ),
    (
        "design_corner_relief",
        tip(
            UiMode::Standard,
            "Podcięcia naroży (Fillet / Dog-Bone / T-Bone)",
            "Corner Relief (Fillet / Dog-Bone / T-Bone)",
            "Dodaje zaokrąglenia lub podcięcia pod wpusty, aby prostokątne czopy pasowały mimo promienia freza.",
            "Adds fillets or dog-bone/T-bone overcuts so square tenons seat cleanly.",
        ),
    ),
    (
        "design_array",
        tip(
            UiMode::Standard,
            "Szyk prostokątny i kołowy",
            "Rectangular / Circular Array",
            "Powiela zaznaczone wektory w siatce wierszy/kolumn lub po okręgu.",
            "Duplicates selected vectors in a grid or radial pattern.",
        ),
    ),
    (
        "design_align_distribute",
        tip(
            UiMode::Standard,
            "Wyrównanie i rozkład",
            "Align & Distribute",
            "Wyrównuje zaznaczone obiekty do krawędzi, osi lub środka materiału.",
            "Aligns and spaces selected vectors relative to each other or the stock.",
        ),
    ),
    (
        "design_mirror",
        tip(
            UiMode::Standard,
            "Odbicie lustrzane",
            "Mirror Vectors",
            "Odbija zaznaczone wektory względem osi X lub Y.",
            "Mirrors selected vectors horizontally or vertically.",
        ),
    ),
    (
        "design_nesting",
        tip(
            UiMode::Advanced,
            "Nesting wieloarkuszowy",
            "Multi-Sheet Nesting",
            "Automatycznie układa elementy na jednym lub wielu arkuszach z odstępem na frez.",
            "Packs parts across one or multiple sheets honoring cutter clearance.",
        ),
    ),
    (
        "design_two_sided_flip",
        tip(
            UiMode::Standard,
            "Obróbka dwustronna (Flip)",
            "Two-Sided Machining (Flip)",
            "Odbija geometrię lub ścieżki dla drugiej strony materiału przy zachowaniu osi obrotu.",
            "Flips geometry and toolpaths for the reverse side around X or Y.",
        ),
    ),
    (
        "design_registration_dowels",
        tip(
            UiMode::Standard,
            "Kołki bazujące (Dowels)",
            "Registration Dowels",
            "Generuje symetryczne otwory pod kołki pozycjonujące płytę po odwróceniu na drugą stronę.",
            "Generates symmetric dowel bore circles for accurate two-sided flip alignment.",
        ),
    ),
    (
        "design_serial_plates",
        tip(
            UiMode::Advanced,
            "Tabliczki seryjne (.omplate / CSV)",
            "Serial Plates (.omplate / CSV)",
            "Generuje serię tabliczek znamionowych z automatyczną numeracją i podmianą pól z CSV.",
            "Batch-generates serialized nameplates from templates and CSV records.",
        ),
    ),
    (
        "design_cabinet_cutlist",
        tip(
            UiMode::Advanced,
            "Rozkrój szafek (CSV/JSON · System 32)",
            "Cabinet Cutlist (System 32)",
            "Importuje listę formatek meblowych i generuje wiercenia System 32 oraz nuty.",
            "Imports cabinet cutlists and builds System 32 bore banks and dado grooves.",
        ),
    ),
    (
        "design_relief_create_bake",
        tip(
            UiMode::Standard,
            "Komponent reliefu 3D i wypiekanie",
            "3D Relief Component & Bake",
            "Tworzy wypukły kształt z wektorów lub bitmapy i scala stos warstw do siatki 3D.",
            "Builds heightfield shapes from vectors/bitmaps and bakes them into the scene.",
        ),
    ),
    (
        "design_relief_draft_offset_smooth",
        tip(
            UiMode::Advanced,
            "Pochylenie, odsunięcie i wygładzenie reliefu",
            "Relief Draft / Offset / Smooth",
            "Dodaje pochylenie ścian (draft), przesuwa powierzchnię w Z lub wygładza detale rzeźby.",
            "Applies draft angles, Z offsets, or Gaussian smoothing to the active relief.",
        ),
    ),
    (
        "design_relief_two_rail_sweep",
        tip(
            UiMode::Advanced,
            "Przeciągnięcie po dwóch prowadnicach",
            "Two-Rail Sweep",
            "Tworzy profilowany relief między dwiema krzywymi prowadzącymi z użyciem przekrojów.",
            "Sweeps one or more cross-section profiles between two drive rails.",
        ),
    ),
    (
        "design_relief_extrude_weave",
        tip(
            UiMode::Advanced,
            "Wyciągnięcie i splot (Extrude & Weave)",
            "Extrude & Weave",
            "Wyciąga profil wzdłuż wektorów z opcją przeplatania koszykowego w punktach przecięcia.",
            "Extrudes profiles along rails with optional basket-weave under/over crossings.",
        ),
    ),
    (
        "design_relief_turn_spin",
        tip(
            UiMode::Advanced,
            "Obrót 360° (Turn / Spin)",
            "Turn / Spin 360°",
            "Obraca profil 2D wokół osi tworząc symetryczną bryłę płaskorzeźby.",
            "Revolves a 2D profile 360° around its axis to build a domed or turned relief.",
        ),
    ),
    (
        "design_relief_clip",
        tip(
            UiMode::Advanced,
            "Przytnij relief do wektora",
            "Clip Relief to Vector",
            "Zeruje wysokość reliefu poza (lub wewnątrz) zaznaczonego konturu wektorowego.",
            "Masks the active heightfield outside or inside the selected vector boundary.",
        ),
    ),
    (
        "design_relief_slice_z",
        tip(
            UiMode::Advanced,
            "Podziel relief na warstwy Z",
            "Slice Relief to Z Layers",
            "Dzieli gruby model reliefu na plasterki o zadanej grubości warstwy do obróbki z cienkich płyt.",
            "Slices a tall relief heightfield into fixed-thickness Z slabs for stacked machining.",
        ),
    ),
    (
        "design_json_script",
        tip(
            UiMode::Advanced,
            "Automatyzacja JSON (E15B)",
            "JSON Command Script",
            "Wykonuje wsadowe polecenia tworzenia wektorów, operacji i eksportu z deklaratywnego JSON.",
            "Executes declarative JSON commands for automated geometry, CAM, and export.",
        ),
    ),
    // ── 3. Setup, Machine & Global Settings ─────────────────────────────────
    (
        "stock_fixed_box",
        tip(
            UiMode::Standard,
            "Półfabrykat: Stały blok",
            "Stock: Fixed Box",
            "Prostopadłościenna formatka o zadanej szerokości X, głębokości Y i wysokości Z.",
            "Rectangular blank with explicit width, depth, and height dimensions.",
        ),
    ),
    (
        "stock_bounding_box",
        tip(
            UiMode::Standard,
            "Półfabrykat: Otoczka modelu (Margines)",
            "Stock: Bounding Box + Margin",
            "Blok dopasowany do obwiedni zaimportowanego modelu z naddatkiem po każdej osi.",
            "Rectangular block grown around the imported part AABB by per-axis margins.",
        ),
    ),
    (
        "stock_cylinder",
        tip(
            UiMode::Standard,
            "Półfabrykat: Walec",
            "Stock: Cylinder",
            "Okrągły wałek o zadanej średnicy i długości, przydatny także w obróbce 4-osiowej.",
            "Cylindrical blank with specified diameter and height, ideal for rotary work.",
        ),
    ),
    (
        "stock_imported_model",
        tip(
            UiMode::Standard,
            "Półfabrykat: Z modelu 3D",
            "Stock: Imported Model",
            "Traktuje sam wczytany model zamknięty jako półfabrykat (np. odlew przed obróbką wykańczającą).",
            "Uses the imported closed part mesh directly as the initial stock volume.",
        ),
    ),
    (
        "stock_mesh_file",
        tip(
            UiMode::Advanced,
            "Półfabrykat: Siatka z pliku (STL/3MF)",
            "Stock: Mesh File (STL/3MF)",
            "Wczytuje oddzielny zamknięty plik STL/3MF odlewu lub półfabrykatu i zapisuje go w paczce .omp.",
            "Loads a separate closed watertight STL/3MF stock mesh and embeds it in .omp bundles.",
        ),
    ),
    (
        "stock_material",
        tip(
            UiMode::Standard,
            "Materiał półfabrykatu",
            "Stock Material",
            "Wpływa na wygląd podglądu 3D oraz automatyczny dobór parametrów skrawania Vc/fz.",
            "Controls 3D stock shader appearance and material cutting-data presets.",
        ),
    ),
    (
        "work_origin",
        tip(
            UiMode::Standard,
            "Punkt zerowy programu (G54)",
            "Work Origin (G54)",
            "Położenie zera obróbki względem rogu, środka półfabrykatu lub zera modelu.",
            "Places the NC work coordinate zero at stock corner, center, or model origin.",
        ),
    ),
    (
        "wcs_setups",
        tip(
            UiMode::Standard,
            "Ustawienia / strony obróbki (WCS)",
            "Setups / Machining Sides (WCS)",
            "Zarządza bazowaniami (G54–G59) dla strony górnej, dolnej (flip) oraz indeksowanej.",
            "Manages WCS setups (G54–G59) for top, bottom flip, and indexed sides.",
        ),
    ),
    (
        "wcs_top_bottom",
        tip(
            UiMode::Standard,
            "+ Góra / + Dół (Flip)",
            "+ Top / + Bottom Setup",
            "Dodaje bazowanie z góry lub odwrócone z dołu dla obróbki dwustronnej 3-osiowej.",
            "Adds a top or flipped bottom setup for two-sided 3-axis machining.",
        ),
    ),
    (
        "wcs_indexed",
        tip(
            UiMode::Expert,
            "+ Strona indeksowana (5-osiowa)",
            "+ Indexed Setup",
            "Dodaje bazowanie pod kątem A/C dla obróbki wielostronnej na maszynie 4/5-osiowej.",
            "Adds an indexed rotary setup for multi-sided machining.",
        ),
    ),
    (
        "machine_controller",
        tip(
            UiMode::Standard,
            "Postprocesor / Kontroler",
            "Post-Processor / Controller",
            "Wybiera dialekt G-code dopasowany do sterownika CNC (GRBL, FluidNC, LinuxCNC, Fanuc, Mach3/4, Centroid).",
            "Selects the G-code dialect matching your CNC controller.",
        ),
    ),
    (
        "machine_program_number",
        tip(
            UiMode::Standard,
            "Numer programu NC",
            "NC Program Number",
            "Numer O-programu używany w nagłówkach sterowników przemysłowych (np. Fanuc O0001).",
            "O-program number emitted in industrial controller headers (e.g. Fanuc).",
        ),
    ),
    (
        "machine_work_offset",
        tip(
            UiMode::Standard,
            "Domyślny układ WCS",
            "Default Work Offset",
            "Aktywny kod przesunięcia bazy (G54–G59.3) zapisywany w nagłówku NC.",
            "Active fixture offset code (G54–G59.3) emitted in the NC header.",
        ),
    ),
    (
        "machine_units",
        tip(
            UiMode::Standard,
            "Jednostki programu NC",
            "NC Output Units",
            "Wybiera tryb milimetrowy (G21) lub calowy (G20) w generowanym kodzie G-code.",
            "Switches generated NC coordinates between millimetres (G21) and inches (G20).",
        ),
    ),
    (
        "machine_xy_arcs",
        tip(
            UiMode::Standard,
            "Łuki G02/G03 w XY (0,01 mm)",
            "XY Arcs G02/G03 (0.01 mm)",
            "Dopasowuje współpłaszczyznowe odcinki XY do łuków G02/G03 skracając kod i wygładzając ruch.",
            "Fits planar XY segments into G02/G03 circular arcs within 0.01 mm chord tolerance.",
        ),
    ),
    (
        "machine_mach3_dwell_ms",
        tip(
            UiMode::Advanced,
            "Postój G4 w milisekundach",
            "G4 Dwell in Milliseconds",
            "Dla Mach3/4 zapisuje parametr P postoju G04 w milisekundach zamiast w sekundach.",
            "Outputs Mach3/4 G04 P dwell times in milliseconds instead of seconds.",
        ),
    ),
    (
        "machine_mach3_inverse_time",
        tip(
            UiMode::Advanced,
            "Czas odwrotny G93 (Mach3/4)",
            "G93 Inverse Time Feed",
            "Włącza tryb posuwu G93 dla płynnych ruchów symultanicznych z osiami obrotowymi.",
            "Enables G93 inverse-time feedrate for synchronized linear + rotary moves.",
        ),
    ),
    (
        "machine_centroid_inverse_seconds",
        tip(
            UiMode::Advanced,
            "G93 w sekundach odwrotnych (Centroid)",
            "Centroid Inverse Seconds",
            "Sterownik Centroid interpretuje G93 F jako odwrotność czasu w sekundach zamiast minut.",
            "Outputs Centroid G93 feedrate in inverse seconds rather than inverse minutes.",
        ),
    ),
    (
        "machine_planner_min_feed",
        tip(
            UiMode::Advanced,
            "Minimalny posuw planera",
            "Planner Minimum Feed",
            "Zabezpiecza przed zbyt niską wartością F podczas bardzo krótkich segmentów G93.",
            "Clamps minimum programmed feedrate on very short G93 segments.",
        ),
    ),
    (
        "machine_rigid_tapping",
        tip(
            UiMode::Advanced,
            "Sztywne gwintowanie (G84 / M29)",
            "Rigid Tapping",
            "Używa zsynchronizowanego cyklu gwintowania wrzeciona zamiast kompensacji oprawką.",
            "Emits synchronized rigid tapping cycles rather than floating-holder feeds.",
        ),
    ),
    (
        "machine_linear_limits",
        tip(
            UiMode::Standard,
            "Limity osi liniowych X / Y / Z",
            "Linear Axis Travel Limits",
            "Zakres przejazdów maszyny [mm], maksymalny posuw szybki i czas wymiany narzędzia.",
            "Machine travel bounds [mm], rapid feedrate, and tool-change duration.",
        ),
    ),
    (
        "machine_rotary_a",
        tip(
            UiMode::Advanced,
            "Oś obrotowa A (4-osiowa)",
            "A Rotary Axis (4-Axis)",
            "Konfiguruje oś uchylną/obrotową A, jej zakres kątowy i maksymalną prędkość kątową.",
            "Configures the 4th rotary/tilt A-axis limits and maximum angular feedrate.",
        ),
    ),
    (
        "machine_rotary_c",
        tip(
            UiMode::Expert,
            "Oś obrotowa C (5-osiowa)",
            "C Rotary Axis (5-Axis)",
            "Konfiguruje drugą oś obrotową C dla pełnej kinematyki 5-osiowej typu stół-stół.",
            "Configures the 5th rotary C-axis limits and maximum angular feedrate.",
        ),
    ),
    (
        "machine_pivot_offset",
        tip(
            UiMode::Expert,
            "Odsunięcie punktu obrotu (Pivot Offset)",
            "Rotary Pivot Offset",
            "Wektor przesunięcia między punktem przecięcia osi A/C a zerem stołu maszyny.",
            "Vector offset from the A/C trunnion pivot intersection to the table datum.",
        ),
    ),
    (
        "machine_g53_travel",
        tip(
            UiMode::Advanced,
            "Kontrola zakresu maszynowego G53",
            "G53 Machine Travel Limits",
            "Weryfikuje, czy wszystkie przejazdy mieszczą się w fizycznych limitach osi maszyny.",
            "Checks posted NC coordinates against physical G53 machine axis limits.",
        ),
    ),
    (
        "machine_geometry_bodies",
        tip(
            UiMode::Expert,
            "Geometria kolizyjna maszyny",
            "Machine Collision Geometry",
            "Bryły korpusu, kołyski A, stołu A/C i głowicy wrzeciona kontrolowane przed kolizją.",
            "Machine frame, A-cradle, A/C table, and spindle-head collision bodies.",
        ),
    ),
    (
        "machine_streamer",
        tip(
            UiMode::Advanced,
            "Streamer CNC / Mostek TCP (E15F)",
            "CNC Streamer / TCP Bridge",
            "Wysyła zweryfikowany program NC bezpośrednio do sterownika przez TCP lub tryb testowy.",
            "Streams verified G-code directly to a CNC controller over TCP or dry-run loopback.",
        ),
    ),
    (
        "settings_safe_z",
        tip(
            UiMode::Standard,
            "Bezpieczna wysokość Z (Safe Z)",
            "Safe Z Height",
            "Wysokość bezpiecznych przejazdów szybkich G00 ponad mocowaniami i detalem.",
            "Height for rapid G00 retracts clear of clamps and workpiece features.",
        ),
    ),
    (
        "settings_clearance_z",
        tip(
            UiMode::Standard,
            "Wysokość dojazdu (Clearance Z)",
            "Clearance Z Height",
            "Poziom przejścia z szybkiego dojazdu G00 w kontrolowane zagłębianie robocze.",
            "Plunge transition plane above stock top before feed engagement begins.",
        ),
    ),
    (
        "settings_tolerance",
        tip(
            UiMode::Standard,
            "Tolerancja linearyzacji",
            "Linearization Tolerance",
            "Maksymalny błąd cięciwy [mm] przy aproksymacji łuków i powierzchni 3D.",
            "Maximum chordal deviation [mm] when linearizing curves and 3D surfaces.",
        ),
    ),
    (
        "settings_step_deflection",
        tip(
            UiMode::Standard,
            "Dokładność siatki STEP (liniowa / kątowa)",
            "STEP Tessellation Deflection",
            "Gęstość trójkątów podczas importu plików CAD STEP (mniejsza wartość = gładsze łuki).",
            "Linear and angular chordal deflection used when tessellating STEP solids.",
        ),
    ),
    (
        "settings_step_heal_geometry",
        tip(
            UiMode::Advanced,
            "Naprawa geometrii B-rep (ShapeFix)",
            "Heal STEP B-Rep Geometry",
            "Uruchamia Open CASCADE ShapeFix_Shape przed siatkowaniem w celu naprawy luk w ścianach.",
            "Runs Open CASCADE ShapeFix_Shape prior to tessellation to repair broken B-rep faces.",
        ),
    ),
    (
        "model_transform",
        tip(
            UiMode::Standard,
            "Pozycja, obrót i skala modelu",
            "Model Position, Rotation & Scale",
            "Ustawia położenie modelu w przestrzeni roboczej bez utraty oryginalnej siatki.",
            "Positions, rotates, and scales the part without degrading the original source mesh.",
        ),
    ),
    (
        "model_mesh_repair",
        tip(
            UiMode::Standard,
            "Diagnostyka i naprawa siatki STL/3MF",
            "Mesh Diagnostics & Repair",
            "Scala duplikaty wierzchołków, usuwa zdegenerowane trójkąty i ujednolica orientację ścian.",
            "Welds duplicate vertices, removes degenerate triangles, and fixes winding.",
        ),
    ),
    (
        "fixture_add",
        tip(
            UiMode::Standard,
            "Mocowania (Blok / Walec)",
            "Fixtures (Block / Cylinder)",
            "Dodaje bryły zacisków i podpór, które są sprawdzane pod kątem kolizji z oprawką i frezem.",
            "Adds clamp or support bodies checked against tool and holder collisions.",
        ),
    ),
    (
        "fixture_pose_z",
        tip(
            UiMode::Standard,
            "Położenie XYZ i obrót Z mocowania",
            "Fixture XYZ & Z-Rotation",
            "Ustawia pozycję zacisku w układzie projektu oraz obrót w płaszczyźnie stołu.",
            "Sets clamp center in project space and rotation around the vertical Z axis.",
        ),
    ),
    (
        "fixture_tilt_xy",
        tip(
            UiMode::Advanced,
            "Pochylenie X/Y mocowania",
            "Fixture X/Y Tilt",
            "Pochyla bryłę mocowania wokół osi X i Y dla ukośnych zacisków lub imadeł.",
            "Tilts the fixture body around X and Y axes for angled clamps or vises.",
        ),
    ),
    // ── 4. CAM Inspector, Shared Controls & Strategy Parameters ─────────────
    (
        "op_name",
        tip(
            UiMode::Standard,
            "Nazwa operacji",
            "Operation Name",
            "Nazwa wyświetlana w drzewie operacji, w komentarzach G-code oraz karcie ustawczej.",
            "Display name shown in the operation tree, NC comments, and setup sheet.",
        ),
    ),
    (
        "op_strategy",
        tip(
            UiMode::Standard,
            "Strategia obróbki",
            "Machining Strategy",
            "Algorytm generujący ścieżkę narzędzia dla tej operacji.",
            "CAM algorithm used to generate toolpaths for this operation.",
        ),
    ),
    (
        "op_tool",
        tip(
            UiMode::Standard,
            "Narzędzie operacji",
            "Operation Tool",
            "Wybiera frez lub wiertło z biblioteki projektu przypisane do tej operacji.",
            "Selects the cutter or drill from the project tool list for this operation.",
        ),
    ),
    (
        "op_preset",
        tip(
            UiMode::Standard,
            "Preset narzędzia / materiału",
            "Tool / Material Preset",
            "Wypełnia obroty, posuw i parametry skrawania z zapisanego presetu narzędzia.",
            "Applies RPM, feed, and depth defaults from a saved tool preset.",
        ),
    ),
    (
        "op_rpm",
        tip(
            UiMode::Standard,
            "Obroty wrzeciona (RPM)",
            "Spindle Speed (RPM)",
            "Prędkość obrotowa wrzeciona wysyłana w poleceniu S… M03.",
            "Spindle rotation speed emitted as S… M03.",
        ),
    ),
    (
        "op_feed",
        tip(
            UiMode::Standard,
            "Posuw roboczy (F)",
            "Cutting Feedrate (F)",
            "Prędkość poziomego skrawania [mm/min]; 0 używa domyślnej wartości ze strategii.",
            "Lateral cutting feedrate [mm/min]; 0 keeps the strategy's default.",
        ),
    ),
    (
        "op_plunge",
        tip(
            UiMode::Standard,
            "Posuw zagłębiania",
            "Plunge Feedrate",
            "Prędkość osiowego wejścia w materiał [mm/min]; 0 stosuje połowę posuwu roboczego.",
            "Axial plunge feedrate [mm/min]; 0 falls back to half the cutting feed.",
        ),
    ),
    (
        "op_stock_to_leave",
        tip(
            UiMode::Standard,
            "Naddatek na wykończenie",
            "Stock to Leave",
            "Warstwa materiału [mm] pozostawiona po obróbce zgrubnej dla późniejszego wykończenia.",
            "Material allowance [mm] left on walls/surfaces for a subsequent finishing pass.",
        ),
    ),
    (
        "op_coolant",
        tip(
            UiMode::Standard,
            "Chłodzenie",
            "Coolant",
            "Steruje kodami M07 (mgła), M08 (ciecz) lub M09 (wyłączone) podczas operacji.",
            "Selects flood (M08), mist (M07), air, or disabled (M09) coolant mode.",
        ),
    ),
    (
        "op_gcode_command",
        tip(
            UiMode::Expert,
            "Własny G-code operacji",
            "Raw Operation G-Code",
            "Dowolny blok G-code wstrzykiwany po uruchomieniu wrzeciona i chłodzenia (np. sondowanie).",
            "Custom G-code block injected after spindle start and coolant (e.g. probing).",
        ),
    ),
    (
        "op_leads_basic",
        tip(
            UiMode::Standard,
            "Dobiegi i wybiegi (Leads)",
            "Lead-In / Lead-Out",
            "Łukowe lub styczne wejście i zejście z materiału zmniejszające ślad na ściance.",
            "Arc or tangent entry/exit transitions to avoid plunge marks on finished walls.",
        ),
    ),
    (
        "op_leads_advanced",
        tip(
            UiMode::Advanced,
            "Ograniczenia i kontrola dobiegu",
            "Advanced Lead Constraints",
            "Pilnuje obrysu półfabrykatu XY, promienia freza oraz błędu cięciwy łuku dobiegu.",
            "Clamps leads inside XY stock, checks cutter radius, and limits arc chord error.",
        ),
    ),
    (
        "cam_tiling",
        tip(
            UiMode::Advanced,
            "Kafelkowanie (Tiling)",
            "Toolpath Tiling",
            "Dzieli długi program ponad pole robocze maszyny na kolejne strefy z zakładką.",
            "Splits oversized toolpaths into overlapping tiles sized to the machine table.",
        ),
    ),
    (
        "cam_optimize_rapids",
        tip(
            UiMode::Standard,
            "Optymalizuj przejazdy jałowe (Z + NN)",
            "Optimize Rapids (Z + NN)",
            "Porządkuje ścieżki metodą najbliższego sąsiada ograniczając czas pustych przejazdów.",
            "Reorders cutting passes with nearest-neighbor sorting to cut rapid travel time.",
        ),
    ),
    (
        "cam_e14_wrap",
        tip(
            UiMode::Advanced,
            "Owiń na walec (E14 Wrap)",
            "Wrap onto Cylinder (E14)",
            "Przekształca płaską ścieżkę XY na ruch obrotowy wokół osi X lub Y dla obróbki 4-osiowej.",
            "Wraps planar XY toolpaths onto a cylindrical radius around X or Y for 4-axis work.",
        ),
    ),
    (
        "cam_e14_normal",
        tip(
            UiMode::Expert,
            "Rzut po normalnej 5-osiowej (E14)",
            "5-Axis Normal Projection",
            "Rzutuje ścieżkę na siatkę 3D ustawiając oś narzędzia prostopadle do lokalnej normalnej.",
            "Projects toolpaths onto the 3D mesh aligning the tool axis with surface normals.",
        ),
    ),
    (
        "cam_e14_uv_map",
        tip(
            UiMode::Expert,
            "Mapuj UV na model 3D (E14.2)",
            "UV Map onto 3D Surface",
            "Mapuje wzór 2D na dowolną powierzchnię swobodną z kontrolą rozciągania UV i normalnej.",
            "Maps 2D contours onto freeform 3D surfaces with stretch limits and normal tilt.",
        ),
    ),
    (
        "sim_deviation_tolerance",
        tip(
            UiMode::Standard,
            "Tolerancja mapy odchyłek",
            "Deviation Heatmap Tolerance",
            "Próg ±mm dla mapy weryfikacji: niebieski = naddatek, srebrnoszary = w tolerancji, czerwony = podcięcie.",
            "±mm tolerance band for Verify shading: blue = excess, silver-gray = in tolerance, red = overcut.",
        ),
    ),
    (
        "cam_depth_controls",
        tip(
            UiMode::Advanced,
            "Kontrola głębokości (naddatki i przebicie)",
            "Depth & Stock Allowances",
            "Pozwala osobno ustawić przebicie dolne oraz naddatek na ścianach i dnie.",
            "Configures break-through depth plus separate wall and floor stock allowances.",
        ),
    ),
    (
        "cam_break_through_mm",
        tip(
            UiMode::Advanced,
            "Przebicie na wylot",
            "Break-Through",
            "Dodatkowe zagłębienie poniżej spodu detalu zapewniające czyste odcięcie krawędzi.",
            "Extra axial depth past the bottom of the stock or feature for clean cut-through.",
        ),
    ),
    (
        "cam_floor_stock_mm",
        tip(
            UiMode::Advanced,
            "Naddatek na dnie",
            "Floor Stock Allowance",
            "Naddatek materiału pozostawiany na poziomych półkach i dnach kieszeni.",
            "Material thickness left on flat horizontal floors and pocket bottoms.",
        ),
    ),
    (
        "cam_wall_stock_mm",
        tip(
            UiMode::Advanced,
            "Naddatek na ścianach",
            "Wall Stock Allowance",
            "Promieniowy naddatek pozostawiany przy pionowych i skośnych ścianach.",
            "Radial material allowance left along vertical and drafted side walls.",
        ),
    ),
    (
        "cam_entry_mode",
        tip(
            UiMode::Advanced,
            "Tryb wejścia w materiał",
            "Entry Mode (Plunge / Ramp / Helical)",
            "Wybiera wejście pionowe, po rampie ukośnej lub spiralne (helikalne) chroniące czoło freza.",
            "Selects axial plunge, angled ramp, or helical spiral entry to protect cutter corners.",
        ),
    ),
    (
        "cam_cut_direction",
        tip(
            UiMode::Advanced,
            "Kierunek frezowania",
            "Cut Direction",
            "Współbieżne (Climb), przeciwbieżne (Conventional) lub dwukierunkowe (Mixed).",
            "Climb, conventional, or mixed bidirectional cutting direction.",
        ),
    ),
    (
        "cam_z_range",
        tip(
            UiMode::Advanced,
            "Zakres wysokości Z (Z-Range)",
            "Z-Range Limits",
            "Ogranicza generowanie ścieżki do wybranego przedziału wysokości od Z-min do Z-max.",
            "Restricts toolpath generation between explicit top and bottom Z limits.",
        ),
    ),
    (
        "cam_spring_pass",
        tip(
            UiMode::Advanced,
            "Przejście wygładzające (Spring Pass)",
            "Spring Pass",
            "Dodatkowy przejazd na końcowym wymiarze kompensujący ugięcie narzędzia.",
            "Extra zero-stock finishing pass to remove tool-deflection taper.",
        ),
    ),
    (
        "cam_cusp_height",
        tip(
            UiMode::Advanced,
            "Wysokość grzebienia (Cusp Height)",
            "Scallop / Cusp Height",
            "Automatycznie wylicza krok boczny na podstawie zadanej chropowatości grzbietów po frezie kulistym.",
            "Computes step-over automatically from target surface scallop height.",
        ),
    ),
    (
        "cam_hole_vertical",
        tip(
            UiMode::Standard,
            "Otwory pionowe (XYZ)",
            "Vertical Holes",
            "Położenie, średnica i głębokość otworów obrabianych pionowo wzdłuż osi Z.",
            "Center, diameter, and depth of vertical holes machined along +Z.",
        ),
    ),
    (
        "cam_hole_tilted_axis",
        tip(
            UiMode::Expert,
            "Pochylona oś otworu (5-osiowa)",
            "Tilted 5-Axis Hole Vector",
            "Składowe X/Y wektora osi otworu kierujące wrzeciono pod kątem 3+2 lub 5-osiowym.",
            "Non-vertical X/Y axis components orienting the spindle for tilted holes.",
        ),
    ),
    (
        "cam_step_features",
        tip(
            UiMode::Advanced,
            "Cechy CAD ze STEP",
            "STEP CAD Features",
            "Rozpoznaje otwory cylindryczne i ściany bezpośrednio z analitycznych metadanych STEP.",
            "Extracts exact cylindrical bores and faces directly from STEP CAD metadata.",
        ),
    ),
    // ── Strategy-specific parameters ────────────────────────────────────────
    (
        "strategy_outline_projection",
        tip(
            UiMode::Standard,
            "Rzutuj obrys V-Carve na model 3D",
            "Project Outline V-Carve onto 3D Surface",
            "Rzutuje grawerunek wektorowy na zakrzywioną powierzchnię 3D z zachowaniem kąta ostrza.",
            "Projects V-carve medial strokes onto a 3D surface with contact compensation.",
        ),
    ),
    (
        "strategy_outline_accuracy",
        tip(
            UiMode::Advanced,
            "Dokładność i kompensacja V-Carve",
            "Outline V-Carve Accuracy & Compensation",
            "Próbkowanie ścieżki, tolerancja styku, zapas uniesienia i drugi frez wykańczający.",
            "Sample spacing, contact tolerance, lift margin, and secondary finishing bit.",
        ),
    ),
    (
        "strategy_projected_raster",
        tip(
            UiMode::Advanced,
            "Dokładność rastra bitmapy",
            "Projected V-Carve Raster Accuracy",
            "Krok wiersza w pikselach, krok próbkowania na modelu i maksymalne nachylenie ściany.",
            "Pixel row step, surface sampling pitch, and maximum wall slope limit.",
        ),
    ),
];

/// Returns tooltip metadata for each of the 12 [`ToolShape`] variants.
#[allow(dead_code)]
pub(super) fn tool_shape_tip(shape: &ToolShape) -> &'static SettingTip {
    let key = match shape {
        ToolShape::FlatEnd { .. } => "tool_shape_flat_end",
        ToolShape::BallEnd { .. } => "tool_shape_ball_end",
        ToolShape::BullNose { .. } => "tool_shape_bull_nose",
        ToolShape::ChamferMill { .. } => "tool_shape_chamfer_mill",
        ToolShape::Drill { .. } => "tool_shape_drill",
        ToolShape::TaperedMill { .. } => "tool_shape_tapered_mill",
        ToolShape::TaperedBallNose { .. } => "tool_shape_tapered_ball_nose",
        ToolShape::Lollipop { .. } => "tool_shape_lollipop",
        ToolShape::Dovetail { .. } => "tool_shape_dovetail",
        ToolShape::ThreadMill { .. } => "tool_shape_thread_mill",
        ToolShape::DiamondDrag { .. } => "tool_shape_diamond_drag",
        ToolShape::FormTool { .. } => "tool_shape_form_tool",
    };
    lookup(key).expect("all 12 ToolShape variants are registered in ALL_TIPS")
}

/// Returns bilingual description and tier for any of the 31 CAM strategies in `STRATEGIES`.
#[allow(dead_code)]
pub(super) fn strategy_tip(strategy: &str) -> SettingTip {
    let tier = strategy_tier(strategy);
    match strategy {
        "2D Profile" => tip(
            tier,
            "Profil 2D",
            "2D Profile",
            "Frezowanie po konturze (na zewnątrz, wewnątrz lub po linii) z mostkami utrzymującymi i rampą.",
            "Contours outside, inside, or on vector paths with optional holding tabs and ramps.",
        ),
        "2D Pocket" => tip(
            tier,
            "Kieszeń 2D",
            "2D Pocket",
            "Wybiera całe wnętrze zamkniętych konturów 2D z automatycznym omijaniem wysp.",
            "Clears closed 2D pocket regions with automatic island detection.",
        ),
        "Chamfer 2D" => tip(
            tier,
            "Fazowanie 2D",
            "Chamfer 2D",
            "Prowadzi frez stożkowy po krawędzi wektora na zadaną szerokość i głębokość fazy.",
            "Runs a chamfer cutter along 2D edges to a target chamfer width and tip offset.",
        ),
        "Fluting" => tip(
            tier,
            "Rowkowanie (Fluting)",
            "Fluting",
            "Frezuje ozdobne żłobki wzdłuż otwartych ścieżek z płynnym wejściem i wyjściem rampowym.",
            "Carves decorative flutes along open vectors with ramped entry and exit.",
        ),
        "Outline V-Carve" => tip(
            tier,
            "Grawerowanie V-Carve",
            "Outline V-Carve",
            "Wypełnia wektory zmienną głębokością freza V, opcjonalnie z płaskim dnem lub rzutem 3D.",
            "Carves between vector boundaries by varying V-bit depth, with optional flat-bottom clearing or 3D projection.",
        ),
        "Projected V-Carve" => tip(
            tier,
            "Rzutowany V-Carve (Bitmapa)",
            "Projected V-Carve",
            "Graweruje rastry linii z odcieni szarości bitmapy z możliwością rzutowania na bryłę 3D.",
            "Engraves grayscale bitmap shading lines with optional 3D surface projection.",
        ),
        "V-Carve Inlay" => tip(
            tier,
            "Intarsja V-Carve (Inlay)",
            "V-Carve Inlay",
            "Tworzy spasowane gniazdo i wkładkę (męską i żeńską) o tym samym kącie stożka.",
            "Generates matching female pocket and male plug paths for tight wood inlays.",
        ),
        "Profile Inlay" => tip(
            tier,
            "Intarsja profilowa",
            "Profile Inlay",
            "Wycina kieszeń i wkładkę frezem walcowym z zadanym luzem montażowym i zaokrągleniem.",
            "Creates straight-wall pocket and plug contours with controlled glue clearance.",
        ),
        "Quick Engrave" => tip(
            tier,
            "Szybkie grawerowanie",
            "Quick Engrave",
            "Płytkie trasowanie obrysu lub wypełnienia kreskowego (np. do rylca diamentowego).",
            "Shallow outline or cross-hatch fill engraving, suited for drag and micro cutters.",
        ),
        "Photo V-Carve" => tip(
            tier,
            "Foto V-Carve",
            "Photo V-Carve",
            "Tworzy ukośne linie o zmiennej głębokości odtwarzające kontrast zdjęcia.",
            "Engraves angled parallel grooves whose depth tracks image luminance.",
        ),
        "Sketch Carve" => tip(
            tier,
            "Szkic (Sketch Carve)",
            "Sketch Carve",
            "Kreskuje ciemne strefy bitmapy adaptacyjnym odstępem linii.",
            "Hatches dark bitmap regions with adaptive spacing to reproduce tonal sketches.",
        ),
        "Texture" => tip(
            tier,
            "Tekstura (Texture)",
            "Texture",
            "Generuje proceduralną teksturę ręcznego dłutowania (nakładające się żłobki o zmiennej głębokości i długości).",
            "Generates procedural hand-carved gouge textures with overlapping varied depth and length strokes.",
        ),
        "Prism Carving" => tip(
            tier,
            "Rzeźba pryzmatyczna",
            "Prism Carving",
            "Wypukłe fazowanie liternictwa i kształtów o ostrym grzbiecie na krawędziach.",
            "Carves raised prismatic beveled ridges along closed letterforms and shapes.",
        ),
        "Moulding" => tip(
            tier,
            "Listwy profilowe (Moulding)",
            "Moulding",
            "Przeciąga profil przekroju wzdłuż krzywej prowadzącej w przestrzeni 3D.",
            "Sweeps a 2D cross-section profile along drive rails to form moldings.",
        ),
        "Diamond Drag" => tip(
            tier,
            "Grawerowanie rylcem diamentowym",
            "Diamond Drag",
            "Rysowanie bez włączania wrzeciona z kontrolowanym dociskiem sprężynowym w Z.",
            "Spindle-off drag engraving using controlled spring compression depth.",
        ),
        "Laser Cut / Engrave" => tip(
            tier,
            "Cięcie / Grawerowanie laserowe",
            "Laser Cut / Engrave",
            "Steruje mocą lasera (S/M3/M4) w wektorowym cięciu lub rastrowym grawerowaniu.",
            "Outputs vector cutting or raster grayscale engraving with laser power modulation.",
        ),
        "Relief Roughing" => tip(
            tier,
            "Obróbka zgrubna reliefu",
            "Relief Roughing",
            "Szybko wybiera warstwami nadmiar materiału ponad wypukłą płaskorzeźbą 3D.",
            "Multi-level raster or offset roughing over a baked 3D relief heightfield.",
        ),
        "Relief Finishing" => tip(
            tier,
            "Wykańczanie reliefu",
            "Relief Finishing",
            "Dokładne przejścia frezem kulistym lub stożkowym odwzorowujące detale reliefu 3D.",
            "Fine ball-nose raster or offset finishing across a 3D relief surface.",
        ),
        "Adaptive Clearing" => tip(
            tier,
            "Obróbka adaptacyjna 3D",
            "Adaptive Clearing",
            "Zgrubne usuwanie materiału ze stałym obciążeniem bocznym i bezpiecznym łączeniem w warstwie.",
            "High-efficiency roughing maintaining controlled step-over, wall stock, and stay-down links.",
        ),
        "Contour Parallel" => tip(
            tier,
            "Wykańczanie warstwicowe (Z-Level)",
            "Contour Parallel",
            "Poziome przejścia wokół ścianek modelu na stałych wysokościach Z lub wg wysokości grzebienia.",
            "Constant-Z waterline finishing around steep 3D part walls.",
        ),
        "Pocket Clearing" => tip(
            tier,
            "Czyszczenie kieszeni 3D",
            "Pocket Clearing",
            "Wybiera rozpoznane kieszenie 3D z wejściem rampowym lub helikalnym i naddatkami.",
            "Clears detected 3D pockets with ramp/helical entry and wall/floor stock.",
        ),
        "5-Axis Drilling" => tip(
            tier,
            "Wiercenie (3-osiowe / 5-osiowe)",
            "Drilling (Vertical / 5-Axis)",
            "Wierci otwory pionowe (Standard) lub pochylone pod dowolnym kątem osi (Ekspert).",
            "Drills vertical holes in Standard mode or tilted multi-axis holes in Expert mode.",
        ),
        "Tapping" => tip(
            tier,
            "Gwintowanie otworów",
            "Tapping",
            "Cykl gwintowania G84/sztywnego dla otworów pionowych lub osiowych wieloosiowych.",
            "Generates synchronized or floating tapping cycles along hole axes.",
        ),
        "Thread Milling" => tip(
            tier,
            "Frezowanie gwintów",
            "Thread Milling",
            "Frezuje gwinty wewnętrzne lub zewnętrzne ruchem śrubowym zgodnie ze skokiem.",
            "Mills internal or external threads via helical interpolation matching pitch.",
        ),
        "4+1 Indexed" => tip(
            tier,
            "Obróbka indeksowana 4+1",
            "4+1 Indexed",
            "Indeksuje oś obrotową A na wybrane kąty i obrabia każdą stronę jak w 3 osiach.",
            "Indexes the rotary A-axis to discrete angles and machines each side in 3-axis.",
        ),
        "Simultaneous 4-Axis" => tip(
            tier,
            "Obróbka symultaniczna 4-osiowa",
            "Simultaneous 4-Axis",
            "Płynna obróbka obrotowa z ciągłym obrotem osi A wzdłuż walca lub wzdłuż osi X/Y.",
            "Continuous 4-axis rotary machining with synchronized A-axis rotation.",
        ),
        "3+2 Indexed" => tip(
            tier,
            "Obróbka indeksowana 3+2",
            "3+2 Indexed",
            "Ustawia kąty A i C dla danej orientacji, blokuje osie i obrabia płasko 3-osiowo.",
            "Tilts A and C rotary axes to a fixed 3+2 orientation and cuts in the tilted plane.",
        ),
        "Surface Normal 5-Axis" => tip(
            tier,
            "Wykańczanie 5-osiowe po normalnej",
            "Surface Normal 5-Axis",
            "Prowadzi narzędzie wzdłuż powierzchni 3D z ciągłym pochyleniem osi (lead/tilt) od normalnej.",
            "Follows 3D surfaces with continuous 5-axis tool orientation and lead/tilt angles.",
        ),
        "Swarf 5-Axis" => tip(
            tier,
            "Obróbka bokiem freza (Swarf 5-Axis)",
            "Swarf 5-Axis",
            "Kładzie bok walcowego freza wzdłuż ścianek pochylonych i powierzchni prostokreślnych.",
            "Cuts ruled flanks and pocket walls using the side flute of the cutter.",
        ),
        "Geodesic Parallel" => tip(
            tier,
            "Ścieżki geodezyjne 5-osiowe",
            "Geodesic Parallel",
            "Generuje równoległe przejścia o stałym kroku powierzchniowym wzdłuż siatki 3D.",
            "Extracts iso-geodesic loops with constant surface-distance spacing and 5-axis normals.",
        ),
        "5-Axis Pencil Tracing" => tip(
            tier,
            "Wykańczanie naroży (5-Axis Pencil)",
            "5-Axis Pencil Tracing",
            "Wyszukuje wklęsłe naroża i bruzdy czyszcząc resztki po większym frezie.",
            "Traces concave valleys and corners to clean residual stock.",
        ),
        "Simultaneous 5-Axis Roughing" => tip(
            tier,
            "Zgrubna symultaniczna 5-osiowa",
            "Simultaneous 5-Axis Roughing",
            "Wielokierunkowa obróbka zgrubna z wielu pochylonych kierunków dojścia.",
            "Multi-orientation 5-axis roughing across complex undercuts and steep geometry.",
        ),
        _ => tip(
            tier,
            "Operacja CAM",
            "CAM Operation",
            "Parametry wybranej strategii obróbki.",
            "Parameters for the selected machining strategy.",
        ),
    }
}

pub(super) fn lookup(key: &str) -> Option<&'static SettingTip> {
    ALL_TIPS.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

#[inline]
pub(super) fn tip_for(key: &str, lang: Lang) -> &'static str {
    lookup(key).map(|entry| entry.tip(lang)).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_tips_have_distinct_nonempty_bilingual_labels_and_tooltips() {
        let mut seen = HashSet::new();
        for &(key, entry) in ALL_TIPS {
            assert!(seen.insert(key), "Duplicate tooltip key: {key}");
            assert!(!entry.label_pl.trim().is_empty(), "{key}: empty label_pl");
            assert!(!entry.label_en.trim().is_empty(), "{key}: empty label_en");
            assert!(!entry.tip_pl.trim().is_empty(), "{key}: empty tip_pl");
            assert!(!entry.tip_en.trim().is_empty(), "{key}: empty tip_en");
            assert_ne!(entry.tip_pl, entry.tip_en, "{key}: PL and EN tooltip must be distinct");
        }
    }

    #[test]
    fn covers_all_12_tool_shapes_and_all_31_strategies() {
        let shapes = [
            ToolShape::FlatEnd { diameter: 6.0, flute_length: 20.0 },
            ToolShape::BallEnd { diameter: 6.0, flute_length: 20.0 },
            ToolShape::BullNose { diameter: 6.0, corner_radius: 1.0, flute_length: 20.0 },
            ToolShape::ChamferMill { tip_diameter: 0.2, diameter: 6.0, taper_angle: 90.0, flute_length: 12.0 },
            ToolShape::Drill { diameter: 5.0, point_angle: 118.0, flute_length: 30.0 },
            ToolShape::TaperedMill { tip_diameter: 1.0, taper_angle: 5.0, flute_length: 20.0 },
            ToolShape::TaperedBallNose { tip_radius: 0.5, side_angle_deg: 5.0, flute_length: 20.0 },
            ToolShape::Lollipop { diameter: 6.0, neck_diameter: 4.0, flute_length: 20.0 },
            ToolShape::Dovetail { diameter: 10.0, width: 4.0, angle: 30.0, flute_length: 15.0 },
            ToolShape::ThreadMill { diameter: 6.0, pitch: 1.25, num_teeth: 1, flute_length: 18.0 },
            ToolShape::DiamondDrag { included_angle_deg: 120.0, tip_radius_mm: 0.1, spring_preload_mm: 1.0, flute_length: 10.0 },
            ToolShape::FormTool { name: "Ogee".into(), profile: vec![(0.0, 1.0), (5.0, 3.0)], flute_length: 10.0 },
        ];
        assert_eq!(shapes.len(), 12);
        let mut labels = HashSet::new();
        for s in &shapes {
            let entry = tool_shape_tip(s);
            assert!(labels.insert(entry.label_en));
            assert_ne!(entry.tip(Lang::Pl), entry.tip(Lang::En));
        }

        assert_eq!(super::super::STRATEGIES.len(), 32);
        for strategy in super::super::STRATEGIES {
            let st = strategy_tip(strategy);
            assert_eq!(st.tier, strategy_tier(strategy));
            assert!(!st.label(Lang::Pl).is_empty());
            assert!(!st.label(Lang::En).is_empty());
            assert_ne!(st.tip(Lang::Pl), st.tip(Lang::En));
        }
    }

    #[test]
    fn lookup_responds_to_lang_toggle() {
        let pl = tip_for("stock_mesh_file", Lang::Pl);
        let en = tip_for("stock_mesh_file", Lang::En);
        assert!(pl.contains("STL/3MF"));
        assert!(en.contains("STL/3MF"));
        assert_ne!(pl, en);
    }
}
