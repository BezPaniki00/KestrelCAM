# KestrelCAM

*Derived from [OpenMill](https://github.com/charlatanshost/OpenMill) (`Copyright (c) 2026 OpenMill Contributors`) — see [NOTICE](NOTICE) for full upstream attribution.*

> [!CAUTION]
> **PROJEKT W AKTYWNEJ BUDOWIE / NIEUKOŃCZONY / EKSPERYMENTALNY (WORK IN PROGRESS)**
>
> **PL:** Ten projekt jest w trakcie budowy, nie jest skończony i wiele funkcji może działać częściowo, błędnie albo w ogóle nie działać. Kod jest udostępniany publicznie w celach edukacyjnych, hobbystycznych i rozwojowych.
> - **NIE uruchamiaj wygenerowanego G-Code na fizycznej maszynie CNC bez dokładnej, ręcznej weryfikacji ścieżki i próby na sucho (air-cut).**
> - Autorzy nie ponoszą żadnej odpowiedzialności za uszkodzenia maszyny, narzędzi, materiału ani obrażenia. Używasz wyłącznie na własną odpowiedzialność.
> - **Licencja Apache-2.0 z obowiązkową atrybucją** ([LICENSE](LICENSE), [NOTICE](NOTICE)) — **oraz klauzula zakazu trenowania modeli AI** (zastrzeżenie praw TDM, art. 4 ust. 3 Dyrektywy UE 2019/790 DSM).
>
> **EN:** This software is under active construction, unfinished, and experimental. Many features are incomplete, partially implemented, or may not work properly.
> - **DO NOT run generated G-code on a physical CNC machine without thorough manual verification and air-cut testing.**
> - Provided "AS IS", without warranty of any kind. Use entirely at your own risk.
> - **Apache-2.0 with attribution** ([LICENSE](LICENSE), [NOTICE](NOTICE)) — **plus No-AI-Training / TDM Opt-Out Notice** (EU Directive 2019/790, Art. 4(3)).

**KestrelCAM** is an experimental, open-source 5-axis CAM (Computer-Aided Manufacturing) studio written in Rust, exploring toolpath generation, GPU material-removal simulation, and multi-controller post-processing.

## Current Status (2026-12-25)

- **Implemented & covered by automated tests** (796/796 workspace, 11/11 STEP/OCP incl. XCAF sRGB names & colors, `ShapeFix_Shape` healing & analytical CAD hole metadata, 10/10 Vulkan GPU incl. 13 cutter profiles + 4/4 hardware multi-tool/multi-part audit blocks, 1/1 Python STEP adapter, headless `egui` acceptance tests, `cargo check` & `clippy correctness/suspicious` 0 warnings, Windows package audit 74 files / 15 695 682 B): completed E0–E15 + R2/R3/R4 work — `Standard`/`Advanced`/`Expert` (`Standard`/`Zaawansowany`/`Ekspert`) UI visibility tiers (preserving loaded higher-tier operations and non-default settings on downgrade), category color badges (`#8A929E` / `#FACC15` / `#F97316`) with a strict no-mint/green/turquoise/purple palette, centralized bilingual PL/EN tooltips (`tooltips.rs`), real watertight mesh stock `StockDef::MeshFile` (`StockShape::Mesh` STL/3MF with `ValidatedSolid::from_mesh`, `.omp` bundling, `StockSweep`, and `ModelSources` history), `ToolLibraryDocument::apply_to_job` with per-(machine, material) `CuttingData` UI, bounded LRU `StockMaskCache` (`4` entries / `256 MiB`), STEP `ShapeFix_Shape` healing (`heal_geometry`) & transformed CAD hole extraction (`step_face_to_hole_feature`, `detect_step_holes`), 5-axis `TableTable::fk` collision checks in `openmill-sim`, strategy upgrades (`PocketClearing` `Ramp`/`Helical` from `top_z` + `wall_stock_mm`/`floor_stock_mm`/`break_through_mm`, `AdaptiveClearing` `wall_stock_mm` + stay-down, `GeodesicParallel` Dijkstra mesh distance field, `Swarf5Axis` `extract_flank_cluster_rulings`), relief UI controls for `Slice to Z Layers` & multi-section `Two Rail Sweep`, relief residual error analyzer (`analyze_relief_tool_residual`), true GPU `DiamondDrag` & 16-knot `FormTool` voxel profiles, `FormTool` support in `Profile2D::OnLine`, offscreen Vulkan 3D PNG audit suite (`A1–A7` micro-BallNose/TaperedBallNose, `B1–B5` V-Carve, `C1–C8` special bits, `D1–D2` multi-op/multi-part — see [`docs/RAPORT_TESTOW_NARZEDZI_I_WIELOCZESCIOWYCH_PL.md`](docs/RAPORT_TESTOW_NARZEDZI_I_WIELOCZESCIOWYCH_PL.md)), high-efficiency contour-parallel 3D relief roughing (`ReliefRoughingPattern::{ZLevelOffset, SmartRaster, LegacyRaster}` with EDT + Marching Squares + Douglas–Peucker + NN + stay-down + ramp entries & perimeter-clamping fix), fast barycentric triangle-raster `Heightfield::from_model_top`, curved substrate relief draping (`CurvedSubstrateKind::{ArchX, ArchY, Dome}` + 5-axis UV patch builder), Aspire-style cumulative multi-operation simulation (`Preview All`, `Preview Op`, `Reset Blank`, `Simulation Stages` card, zero voxel reset on forward op switches — see [`docs/AUDYT_RELIEF_KRZYWOLINIOWY_PL.md`](docs/AUDYT_RELIEF_KRZYWOLINIOWY_PL.md)), global, 2D & 3D keyboard shortcuts (`Ctrl+A/C/X/V/D/G/Z/Y/S/O/0`, `Del`, `F`/`Home`, `1`/`7`/`3`/`5`, `Space`) with 3D clipboard (fixtures/ops/model transform), header `⌨ Shortcuts` menu & sculpt undo/redo mode preservation, stable machine & material identities (`MachineConfig::id`/`stable_id`, `validate_identities`, Machine ID UI), interactive STEP Model Tree with per-solid AABB dimensions & camera focus (`⌖`), transactional declarative JSON Command Script UI (`E15B`), GRBL/FluidNC `TcpBridgeTransport` + CNC Streamer UI (`Loopback`/TCP, WCS offset verification, realtime `? / ! / ~ / Ctrl-X`, disconnect handling), checksummed FNV-1a shared tool-library package UI (`ReadOnly` auto-fork & non-destructive merge), mesh-to-UV top-projection patch builder (`UvSurfacePatch::from_mesh_top_projection`) & 3D UV-map UI, setup sheet HTML `Model scale` & `Machining Setups (WCS)` table, PrusaSlicer-style floating 2D & 3D object manipulation toolbars, contextual numeric popovers & interactive gizmos (`Move`/`M`, `Scale`/`S`, `Rotate`/`R`, Drop-to-Bed, Center, Flip, Reset) backed by persisted 3D `model_scale` in JSON/OMP, 2D CAD drawing/node editing with layer colors & SVG `stroke` export, built-in project templates (5) & parametric CNC clipart library (8), SVG/DXF/PNG/JPEG/BMP import, automatic cubic Bézier fitting (`fit_cubic_beziers`), smoothed & multicolor bitmap tracing (k-means RGB → colored layers with hole protection, >50% border background rule & transactional limits), Outline & Projected V-Carve (nearest-neighbor ordering + move-by-move simulation sync), flat-bottom clearing, STEP/STL/3MF import with XCAF solid tree/names/colors & persistent 3D mesh diagnostics/repair (`mesh_repair`), multi-setup WCS sides (`G54`–`G59`), sparse relief delta undo/redo history (verified on 512×512 grid), cabinet CSV/JSON cutlist & System-32 drill-bank UI, two-sided flip + asymmetric registration dowels + toolpath tiling UI, 5-axis surface-normal projection & rotary cylinder wrap UI, legacy drilling/tapping JSON migration tests, E9.3/E10.3/E13.1 strategy & multi-axis regression matrix (incl. fixed `PencilTracing` concavity/dihedral angle bug), all 7 post-processors (`LinuxCNC`, `GRBL`, `FluidNC`, `Fanuc`, `Mach3`, `Mach4`, `Centroid`) with optional XY `G02`/`G03` arcs, lead-in/lead-out cutter-radius & hole/island checks, relief modeling UI (`Two Rail Sweep`, `Extrude & Weave`, `Turn / Spin 360°`, `Clip to Vector`, `Slice to Z Layers`), rapid G0 optimizer UI (exact Z + nearest-neighbor + approach safety), rotary joint dynamics audit in `verify_paths`, laser `Raster Image (bitmap)` UI, collision checks (fixtures, part, stock, travel limits, machine bodies), relief/moulding safety fixes, and GPU voxel simulation (including partial-progress STL export/reimport).
- **Incomplete / WIP / untested on hardware**: full B-rep CAD queries and non-mesh surface repairs, manual interactive acceptance of all new Windows panels, multi-platform installers (Linux/macOS), proprietary formats (CRV3D/V3M) & vendor cabinet integrations, cloud/shared library services, and **physical CNC/laser machine acceptance testing**. See [`docs/AUDYT_FUNKCJI_PL.md`](docs/AUDYT_FUNKCJI_PL.md) for the honest item-by-item audit.

## STEP and projected image engraving (2026-11-06)

This version adds STEP/STP import through Open CASCADE and **Projected V-Carve**: PNG/JPEG/BMP artwork becomes variable-depth V-bit raster paths projected onto the upper 3D surface. Source images are embedded in jobs and OMP bundles. This is vertical projection and raster engraving. A separate planar **Outline V-Carve** now uses editable vector regions and a segment medial axis; full surface compensation, normal projection and UV wrapping remain in progress.

Polish documentation: [full specification and source audit](docs/SPECYFIKACJA_PL.md), [setup, workflow and limitations](docs/URUCHOMIENIE_PL.md), [test report](docs/RAPORT_TESTOW_PL.md). Open `examples/projected-vcarve/demo.omp` for a complete curved STEP example. Use `scripts/run.ps1` (or `launch.bat`) to start and `scripts/test.ps1 -Step` to run tests including the CAD backend.

The detailed [Aspire 12.5 feature and tool-library catalogue](docs/ASPIRE_12_5_KATALOG_FUNKCJI_I_NARZEDZI_PL.md) lists functions, machining strategies, cutter geometries, cutting data and optional modules point by point.

The [implementation plan](docs/PLAN_REALIZACJI_PL.md) maps the catalogue to ordered stages, architecture changes, acceptance tests and delivery milestones, starting with the complete image-to-V-carve-to-curved-STEP workflow.

Implementation is underway: see the [current implementation status and reproducible checks](docs/STATUS_REALIZACJI_PL.md). E0 fixes include clearance links, segment clipping, feed consistency, controller checks and GPU regression tests. The E1 foundation adds versioned documents, immutable image assets, portable recovery and atomic OMP v2 saves. Run `scripts/test.ps1 -Step -Gpu` and `scripts/smoke-test.ps1` for the full local checks.

## ✨ Key Features

The [active V-carve implementation record](docs/VCARVE_REALIZACJA_PL.md) lists completed parts and remaining acceptance criteria. Open `examples/outline-vcarve/demo.omp` to inspect editable O/R outlines in **2D Design**, or `examples/flat-bottom-vcarve/demo.omp` for a two-tool flat-bottom example with a protected island. SVG and basic ASCII/UTF-8 DXF can be imported in the design tab; unsupported content is reported explicitly.

### 🛠️ Toolpath Strategies (31)
OpenMill ships 31 strategies across 2D/2.5D, relief, decorative, laser, and 3- to 5-axis CNC machining (grouped across **Standard** [23], **Advanced** [25], and **Expert** [31] UI tiers):
- **3+2 Indexed**: Lock both rotary axes at fixed angles and run a stock-aware 3-axis raster in the resulting tilted plane.
- **4+1 Indexed**: Lock A, step C between passes — ideal for wrapping operations around a part or reaching multiple faces in a single setup.
- **Simultaneous 4-Axis**: Continuous rotary surface machining.
- **Projected V-Carve**: Conservative bitmap distance field → variable-depth V-bit raster → vertical tip projection with whole-segment upper-mesh coverage (including imported STEP). Represented gaps and height jumps are rejected.
- **Outline V-Carve**: Closed vector regions with islands → segment medial axis (including parabolic branches) → variable-depth, multipass planar V-carve. Includes bitmap boundary tracing, SVG/basic DXF import, the 2D editor, and optional flat-bottom clearing with a separate flat end mill.
- **Adaptive Clearing** *(roughing)*: Stock-aware layered raster with engagement-angle-derived step-over, `wall_stock_mm` radial clearance, and safe stay-down linking.
- **Simultaneous 5-Axis Roughing** *(roughing)*: Stock-aware layered raster that tilts the tool axis along the local surface normal (capped by a `max_tilt_deg` and an optional `lead_angle`).
- **Pocket Clearing** *(roughing)*: Bounded raster clear of detected pocket features, layer-by-layer with raycast Z-clamping, `Ramp`/`Helical` entries from layer top, and `wall_stock_mm`/`floor_stock_mm`/`break_through_mm`.
- **Contour Parallel** *(finishing)*: Z-level waterline that scans from the stock top down through the part.
- **Surface Normal 5-Axis** *(finishing)*: Parallel / Scallop / Spiral / Rotary patterns with lead-angle and side-tilt control.
- **Swarf 5-Axis** *(finishing)*: Tool flank aligned with ruled surfaces and internal pocket flank clusters (`extract_flank_cluster_rulings`).
- **Geodesic Parallel** *(finishing)*: Surface-aware paths computed via a Dijkstra geodesic distance field on the mesh with constant step-over on complex geometry.
- **5-Axis Pencil Tracing** *(finishing)*: Concave-corner cleanup with bisecting tool tilt.
- **5-Axis Drilling**: Tool axis automatically aligned to each hole's drill axis. Picks per-hole canned cycle (Drill `G81`, Counter-bore `G82`, Peck `G83`, Chip-break `G73`, Bore `G85`) with peck depth, dwell, chipbreak retract, and break-through distance.
- **Tapping**: Pitch/RPM, right/left-hand, and floating/rigid modes exporting controller-owned tapping cycles on **LinuxCNC** (`G33.1` / `G84`/`G74`), **Mach4** (`G84.2`/`G84.3` / `G84`/`G74`), **Fanuc** (`M29` + `G84`/`G74` rigid), and **Centroid** (`G84`/`G74`); **GRBL**, **FluidNC**, and **Mach3** explicitly reject tapping cycles.
- **Thread Milling**: Helical interpolation, internal/external, right- or left-hand, climb/conventional, configurable segments per revolution.
- **2D Profile**: 2D inside/outside/on-line contouring with tabs/bridges, ramps, and `FormTool` support (`OnLine`).
- **2D Pocket**: Multi-pass 2D pocket clearing with island avoidance (offset/raster).
- **Chamfer 2D**: Edge chamfering and bevel passes along selected 2D contours.
- **Relief Roughing**: High-efficiency 3D relief roughing (`ZLevelOffset`, `SmartRaster`, `LegacyRaster`) with stay-down linking and ramp entries.
- **Relief Finishing**: Raster/offset finishing over 3D relief heightfields and draped curved substrates (`ArchX`/`ArchY`/`Dome`).
- **Fluting**: Decorative ramped-entry/exit fluting grooves along open or closed vectors.
- **Quick Engrave**: Spring-loaded or shallow vector fill, cross-hatch, and outline engraving.
- **V-Carve Inlay**: Matched male/female V-bit inlay pocket and plug toolpaths with glue/start depth clearance.
- **Profile Inlay**: Straight-walled inlay pocket and stepped/chamfered plug cutting with corner radius compensation.
- **Prism Carving**: Raised bevelled lettering and prism-shaped relief edges.
- **Moulding**: Swept profile rail machining for architectural trims and frames.
- **Photo V-Carve**: Variable-depth raster line engraving driven by grayscale image brightness.
- **Sketch Carve**: Stylized multi-angle hatching derived from raster artwork.
- **Diamond Drag**: Zero-spindle drag engraving (`M3`/`M4` suppressed across all post-processors) with plunge/drag pressure control.
- **Laser Cut / Engrave**: Vector cutting and grayscale bitmap raster engraving (`LaserMode::RasterImage`) with `M3`/`M4` dynamic laser power (`S` word).

All roughing strategies are **stock-aware** — they plan from the stock envelope (part AABB grown by margin, or cylinder bounds), not just the part shape, so the outer stock margin actually gets cleared.

Every operation carries a **stock-to-leave** value (mm) that's automatically injected into the strategy params at generate time, so you can rough with `0.3 mm` and follow with a finishing op at `0.0` without juggling the same number in two places.

### 🎚️ Cross-cutting strategy controls
Shared controls rebuild links for fixed-axis paths; unsupported changing-axis transforms return an error. The native strategy direction is retained unless reversal is requested:
- **Cut Direction** — `Climb` (default), `Conventional` (reverses every cutting block), or `Either` (no change).
- **Z Range** — clip segments at inclusive top / bottom Z limits and separate excluded excursions with clearance links.
- **Spring pass** — re-cut the final clipped cutting block with its own clearance approach/retract and reduced feed (default 0.5×).

Surface strategies (3+2, 4+1, Surface Normal 5-Axis, Geodesic) also accept a **cusp height (mm)** override that derives step-over from the tool's tip radius (`2·√(2Rh − h²)` for ball / bull-nose, with a flat-tool fallback).

### ⬇️ Lead-In / Lead-Out
Per-operation lead config attaches a `Plunge` / `Ramp` / `Arc` lead-in and matching lead-out to cutting blocks from the original strategies. Projected V-Carve and Outline V-Carve use their own safe approaches and reject additional common leads.

### 🔍 Feature Recognition & Manual Picking
A first-class **Features** pipeline that turns mesh geometry into op inputs:
- **Auto-detect Holes**: scans the mesh for vertical cylindrical walls and emits hole features (position, axis, diameter, depth).
- **Auto-detect Pockets**: finds horizontal floor faces with open clearance above and emits pocket features (centre, floor Z, top Z, radius, area).
- **🎯 Pick Face Mode**: click any face in the viewport — the picker raycasts the mesh, flood-fills coplanar neighbours, auto-classifies the cluster (pocket / hole / generic flat), and lights it up amber.
- **Per-feature assignment**: each row exposes **→ Drilling / → Tapping / → Thread Mill / → Pocket Clearing** to push the feature onto the matching op type, with bulk-assign shortcuts for "all detected holes → drilling".

### 🧰 Professional Tool Management
A persistent Tool Library system with full feed-and-speed planning:
- **Persistent Storage**: Tools auto-save to `tools/tool_<id>.json` and load on startup.
- **Rich Geometry**: Flat, Ball, Bull-Nose, Chamfer, Drill, Tapered, Lollipop, Dovetail, and Thread-Mill shapes — each with proper auto-scaling 2D profile preview.
- **Feed/Speed Presets**: Save named presets per tool (RPM, cutting feed, plunge feed, coolant). One click applies a preset to the active operation.
- **Starter Presets**: Each new tool is auto-seeded with starter presets for common materials (6061 Aluminum, Mild Steel, HDPE, Hardwood, Brass) computed from the tool's diameter and flute count.
- **Coolant Modes**: None / Mist (M7) / Flood (M8) / Mist+Flood / Through-spindle (M88), wired through to G-code emission.
- **Tool-Change G-code**: Per-tool free-form G-code injected after every M6 (probing routines, length offsets, etc.).
- **Tool-Holder Collision**: Define a holder profile and the simulator checks the holder envelope against the part mesh on every step — catches the most common 5-axis crash mode.

### 🏗️ Machine Library
Define your machine's physical constraints and post-processing defaults:
- **Travel Limits**: Soft limits for X, Y, Z linear axes and A, C rotary axes.
- **Post-Processor Mapping**: Pick any of the 7 supported post-processors per machine; configure program number, work-offset (G54–G59), optional XY `G02`/`G03` arcs, and units.
- **Pivot Configuration**: Customizable trunnion pivot offsets for table-table kinematics.
- Configurations persist as `machines/<name>.json`.

### 📐 Stock & Model Setup
- **Absolute stock dimensions** in mm or **decimal inches** (1.5 in, 2.375 in — not fractions). Internal storage is always mm; the unit toggle is display-only.
- **Stock auto-tracks the part**: the stock envelope is derived from the part AABB grown by per-axis margin (or cylinder bounds) and updates automatically when the model moves.
- **Model position editor**: translate the part anywhere in the work area with X/Y/Z drag values, **⟲ Reset** to imported origin, **⌖ Centre on origin** to drop the AABB centroid at (0,0,0). Position persists across save/load.

### 🎮 Real-Time Simulation
Two distinct viewport modes, switchable from the bottom panel:
- **🧭 Plan View**: Solid part mesh visible for path setup and toolpath review. No carving runs.
- **🛠 Simulation View**: Hides the part mesh and shows the **voxel stock** as it gets carved by the tool body's full swept volume. The part is overlaid as a translucent red **X-ray ghost** so collisions between tool and finished part are visible even when stock material is still in front.
- **GPU compute carving**: WGSL compute shader sweeps the full tool body (not just the tip) along the tool axis at every move, with gradient-shaded surface normals so cavities and step-down terraces are clearly visible.
- **Live tool-mesh + holder collision detection** via `parry3d` raycasting and the holder envelope check; collisions render as red markers in 3D.

### ✓ Verification & Estimates
- **Pre-export verifier** — auto-runs before every G-code export and refuses to write on errors. Checks travel limits (X/Y/Z), rotary range (A/C via IK), undefined / implausibly-high feeds, cuts below part floor, and tool-holder collisions sampled along the path.
- **Estimated machining time** per operation and a job-wide total, shown in the Operations panel as `Hh Mm Ss`.

### 📄 Flexible Post-Processing
- Native support for **7** post-processors: **LinuxCNC** (RS274NGC), **GRBL**, **FluidNC**, **Fanuc** (Fanuc/Haas/Brother family), **Mach3**, **Mach4**, and **Centroid**, all supporting optional XY `G02`/`G03` arc fitting.
- **Auto-detected mode**: indexed passes (constant tool axis) emit `G94` feed-per-minute; continuous 5-axis passes emit `G93` inverse-time (`LinuxCNC`, `FluidNC`, `Mach4`, `Centroid`, and optional `Mach3` via `mach3_inverse_time`) or **TCPM type 1 `G43.4 H#`** with workpiece-space `X/Y/Z` and rotary axis words **`A`/`C`** (`Fanuc`) so all five axes stay synchronised (restoring `G49` at the end of the pass).
- **Per-operation emission**: spindle on (`M3`/`M4` based on thread hand, suppressed for `Diamond Drag` and `Laser`), coolant on, free-form op G-code → toolpath → coolant off (`M9`).
- **Tapping cycles**: controller-owned tapping cycles on **LinuxCNC** (`G33.1` rigid / `G84`/`G74` floating), **Mach4** (`G84.2`/`G84.3` rigid / `G84`/`G74` floating), **Fanuc** (`M29 S<rpm>` + `G84`/`G74` rigid), and **Centroid** (`G84`/`G74` rigid/floating); **GRBL**, **FluidNC**, and **Mach3** explicitly reject tapping cycles.
- **Tool-change safety**: stops spindle (`M5`), stops coolant (`M9`), then `M6 T#` (`LinuxCNC`), `T# M6` (`FluidNC`), `G91 G28 Z0` + `T# M6` + plain `G43 H#` + `M01` operator-verify (`Fanuc`), `T# M6` + `G43 H#` (`Mach4`), `G28 G91 Z0` + `T# M6` + `G43 H#` (`Centroid`), `M0` + `G43 H#` (`Mach3`), or `M0` pause (`GRBL`); each followed by the tool's own setup G-code.
- **Sequence numbers** (`N10`, `N20`, …) on every motion block in the Fanuc post for operator hand-edits.
- **Inverse-time feed near singularities**: rotary-axis velocity clamped to a configurable max so near-vertical-axis moves slow naturally instead of commanding infinite C-axis velocity.
- **Custom post-processor API** for extending to other controllers via the `PostProcessor` trait.

### 💾 Save, Load, Bundle, Autosave, Undo
- **Job JSON** — round-trip stock, model position, tools, operations (including embedded engraving images), and machine config. New optional fields use serde defaults for backward compatibility. Detected UI features are transient; assigned operation inputs are persisted.
- **`.omp` project bundle** — single-file ZIP containing the job, the imported mesh, every tool, and the chosen machine config. Drop the file anywhere and reopen.
- **Autosave** — periodic atomic write to `autosave.omp` in the OS config directory (`%APPDATA%/OpenMill` on Windows, `~/Library/Application Support/OpenMill` on macOS, `$XDG_CONFIG_HOME/OpenMill` or `~/.config/OpenMill` on Linux) embedding the job, model, and mesh stock so a crash or hang doesn't lose work; offers to recover (including legacy `autosave.json`) on the next launch.
- **Undo / Redo** — `Ctrl+Z` / `Ctrl+Y` over the live job state.
- **Setup sheet** — HTML report (model preview, ops table, tools, machining time estimate) generated from any job for shop-floor handoff.

## 🏗️ Architecture

| Crate | Responsibility |
|---|---|
| [`openmill-core`](./openmill-core) | Geometry, kinematics (`TableTable` IK), model + stock + position, **strategies** (incl. cross-cutting transforms), **features**, **verifier**, **SDF** (deviation-to-target), toolpath types + leads. |
| [`openmill-sim`](./openmill-sim) | Material-removal simulation primitives, full-body tool + holder collision checker (`parry3d`). |
| [`openmill-post`](./openmill-post) | G-code dialects (LinuxCNC, GRBL, FluidNC, Fanuc, Mach3, Mach4, Centroid), tapping cycles, XY `G02`/`G03` arcs, inverse-time feed math, TCPM, CNC streamer. |
| [`openmill-ui`](./openmill-ui) | Desktop GUI built with `egui` + `wgpu`; GPU voxel carving + GPU Marching-Cubes iso-surface, ghost-mesh X-ray, click-to-pick, background generation worker, undo/redo, autosave, `.omp` bundles, HTML setup sheets. |

### Source layout (where to add things)
```
openmill-core/src/
  strategies/          one .rs file per strategy + transforms.rs (cross-cutting params)
  toolpath/            ToolpathPoint, MoveType, LeadConfig
  kinematics.rs        table-table IK and machine config
  feature.rs           hole / pocket / face detectors
  verify.rs            pre-export checks
  sdf.rs               deviation-to-target field
openmill-post/src/
  traits.rs            PostProcessor trait + shared helpers (spindle direction)
  linuxcnc.rs, grbl.rs, fluidnc.rs, fanuc.rs, mach3.rs, mach4.rs, centroid.rs, tapping.rs, arcs.rs, streamer.rs
openmill-ui/src/
  app/                 top-level UI split across menu, sidebar, panels, tabs, strategy_params
  generate.rs          background generation worker + dispatch
  history.rs           undo/redo stack
  autosave.rs, bundle.rs, setup_sheet.rs
  voxel.rs, marching_cubes.rs, viewport.rs    wgpu rendering
```

Full developer extension guide is in [CONTRIBUTING.md](./CONTRIBUTING.md) and [GUIDE.md §11](./GUIDE.md).

## 🚀 Getting Started

### Prerequisites
- [Rust](https://rustup.rs/) (latest stable)
- A GPU with Vulkan, Metal, or DX12 support (for simulation rendering)

### Build and Run
```bash
# Clone the repository
git clone https://github.com/BezPaniki00/KestrelCAM.git
cd KestrelCAM

# Build the workspace
cargo build --release

# Run the UI
cargo run -p openmill-ui --release
```

On Windows you can also use the included `launch.bat`.

### First-Job Walkthrough
1. **File → Import Model** an STL, 3MF or STEP/STP (STEP requires the Python/Open CASCADE backend).
2. (Optional) **Position** the model in the work area or **⌖ Centre on origin**.
3. Configure stock dimensions (mm or decimal inch) in the **Stock** section.
4. Open the **Tools** tab and confirm the tool library; tweak feed/speed presets if needed.
5. In **Features**, click **🔍 Holes** / **🔍 Pockets** to auto-detect, or toggle **🎯 Pick Face Mode** to click features manually.
6. Add an operation: pick a strategy, pick a tool, optionally apply a feed/speed preset, set **Stock to leave** for roughing.
7. For feature-driven ops (Drilling, Tapping, Thread Milling, Pocket Clearing), use the **→** buttons in the Features panel to assign features to the selected op.
8. Click **Generate Toolpath** — the path renders in the viewport in Plan view.
9. Switch to **🛠 Simulation** view, press Play, and watch the stock get carved (with the part visible as a translucent ghost).
10. **Verify → ✓ Verify all toolpaths** (or just hit Export — verification runs automatically).
11. **File → Save Job...** to keep the setup, or **Export → Machine Default** to write the `.nc` / `.ngc` / `.gcode`.

## 🤝 Contributing
Contributions are welcome. See [CONTRIBUTING.md](./CONTRIBUTING.md) for the development workflow and roadmap.

## ⚖️ License, Attribution & AI Policy
- **License:** **Apache License 2.0** — see [LICENSE](LICENSE). You may use, modify, and distribute this project for any purpose (including commercial) provided you preserve attribution and the [NOTICE](NOTICE) file.
- **Upstream Attribution:** KestrelCAM is derived from **[OpenMill](https://github.com/charlatanshost/OpenMill)** (`Copyright (c) 2026 OpenMill Contributors`, originally dual-licensed under MIT / Apache-2.0). Full attribution and preserved MIT notice are in [NOTICE](NOTICE).
- **No AI Training / TDM Opt-Out:** The authors of KestrelCAM expressly reserve all rights under **Article 4(3) of Directive (EU) 2019/790 (DSM Directive)** and comparable laws worldwide. We **do not consent** to using this repository, its code, documentation, examples, or modifications for training, fine-tuning, distilling, benchmarking, or evaluating AI/ML models without explicit prior written permission. (Unmodified upstream portions from OpenMill remain subject to their original MIT / Apache-2.0 terms.)
