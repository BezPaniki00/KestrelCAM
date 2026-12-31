# KestrelCAM (baza: OpenMill) • przekazanie projektu 01.01.2027 (Happy New Year!)

**Kreator startowy Workflow, odnowa graficzna UI (PrusaSlicer `tier_bar`, wektorowe ikony HUD, `ViewCube`), parytet reliefów Vectric Aspire 12 (32 strategie), optymalizacja NN `Rest Machining` oraz poprawka `blank_stock` (01.01.2027)** · [Audyt Aspire 12](AUDYT_POROWNAWCZY_ASPIRE_PL.md) · [Stan realizacji](STATUS_REALIZACJI_PL.md)

- `cargo test --workspace --locked -- --quiet`: **810 zaliczonych, 0 błędów, 30 pominiętych** (`openmill-core` 535+8+1+4+4+1 doc = **553**, `openmill-post` 53+55 = **108**, `openmill-sim` **6**, `openmill-ui` **143**).
- `aspire_parity_tests -- --nocapture`: **8/8 zaliczonych** — optymalizacja NN + `stay-down` w `Rest (Raster)` zmniejszyła wycofania ze **146 → 33 (−77,4%)**, zagłębienia z **3139,3 → 751,6 mm (−76,1%)** i G0 z **5050,9 → 877,9 mm (−82,6%)** przy **63,0%** oszczędności cięcia bocznego (`gouge == 0`).
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1 --quiet`): **11/11 zaliczonych** | Adapter Python: **1/1 OK**.
- Testy sprzętowe GPU (`gpu_tests::gpu_ -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych** (Vulkan, 13 profili frezów).
- `cargo check --workspace --all-targets --locked` i `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń, 0 błędów**.
- `cargo build --release --locked -p openmill-ui`: **OK** (2 min 23 s) | `package-windows.ps1 -SkipBuild -AuditOnly`: **Verified 74 files in 15 845 207 bytes**.
- Natywne testy dymne `target/release/openmill.exe --smoke-test` (`rosette-vcarve` i `projected-vcarve`): **oba `EXIT=0`, `passed=true`, 7/7 postprocesorów (`0` odrzuconych), `undo_redo_model_stock_gpu=true`**. Zweryfikowano wizualnie nowy układ nagłówka, `ViewCube` i paski `tier_bar` w `Parametry strategii`.
- Główne zmiany:
  1. **Kreator startowy Workflow (`openmill-ui/src/app/workflow_wizard.rs`)**: 5-krokowe drzewo decyzyjne (`Materiał → Osie → Tryb ustawienia → Cel → Podsumowanie`), automatyczny wybór kategorii `UiMode` i parametrów skrawania z `MaterialLibrary`, obsługa `Flip` (`G54`+`G55`), trwałe preferencje w `%APPDATA%/OpenMill/wizard_prefs.json`, pasek następnego kroku oraz 5 testów jednostkowych.
  2. **Odnowa graficzna UI (`theme.rs`, `gizmo.rs`, `design/manip.rs`, `viewcube.rs`, `menu.rs`, `panels.rs`, `sidebar.rs`, `strategy_params.rs`, `design.rs`)**: warstwowy ciemny grafit z rygorystyczną paletą szary/złoty/pomarańczowy, 9 wektorowych ikon `HudIcon` (zero glifów `□`), większy `ViewCube` (`96×96`, brak nakładania etykiet `GÓRA`/`TYŁ`), 2-wierszowy nagłówek z numerowanym paskiem etapów oraz zamiana **59** ciężkich znaczników `tier_badge` w `strategy_params.rs` na smukłe paski pionowe `tier_bar` w stylu PrusaSlicer (zachowano `tier_badge` na nagłówkach strategii i sekcji).
  3. **Parytet Vectric Aspire 12 (`relief.rs`, `relief_ops.rs`, `relief_cam.rs`, `profile_2d.rs`, `decorative_extra.rs`, `generate.rs`)**: 32. strategia `Texture`, mostki `3D Ramped Tabs`, `ReliefRoughingPattern::ThreeDRaster`, `ReliefFinishStrategy::{Raster, OffsetClimb, OffsetConventional}`, `one_way_raster`, `stepover_retract_mm`, `Rest Machining` (z optymalizacją NN, strażnikiem identycznego narzędzia i progiem/marginesem), granice `Material`/`Model`/`SelectedVectors` + offset EDT, `ZeroPlane`, `Invert Z`, `Position in Material`, `Boundary → 2D Vector`, pędzel `Smudge` + `Preserve zero plane`, oraz poprawka `run_worker` w `generate.rs` umożliwiająca generowanie strategii dekoracyjnych i proceduralnych reliefów bez zaimportowanej siatki 3D.
- **Ograniczenia i bezpieczeństwo CNC:** fizyczne testy `air-cut` na maszynach CNC/laserach i zamknięte formaty CRV3D/V3M pozostają poza zakresem repozytorium. `Cargo.lock` pozostaje nietknięty; `tools/tool_5.json`, `target/` i `dist/` nie są śledzone w Git.

# KestrelCAM (baza: OpenMill) • przekazanie projektu 25.12.2026 (E0–E15 + R2–R4)

**Domknięcie wszystkich programowych założeń E0–E15 (R1), podział widoczności `Standard` / `Zaawansowany` / `Ekspert` (R2), wskaźniki kolorystyczne kategorii z eliminacją kolorów zakazanych (R3) oraz dwujęzyczne tooltipy PL/EN (R4)** · [Stan realizacji](STATUS_REALIZACJI_PL.md) · [Audyt funkcji](AUDYT_FUNKCJI_PL.md)

- `cargo test --workspace --locked -- --quiet`: **796 zaliczonych, 0 błędów, 30 pominiętych** (`openmill-core` 535+1+4+4+1 doc = **545**, `openmill-post` 53+55 = **108**, `openmill-sim` **6**, `openmill-ui` **137**).
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1 --quiet`): **11/11 zaliczonych** (w tym `step_analytical_cad_metadata_heal_and_transformed_holes`).
- Testy sprzętowe GPU (`gpu_tests::gpu_ -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych** (Vulkan na Intel Iris Xe, 13 profili narzędzi w tym `DiamondDrag` i `FormTool`).
- Adapter Python STEP (`.venv-step\Scripts\python.exe scripts/test_step_adapter.py`): **1/1 OK**.
- `cargo check --workspace --all-targets --locked` i `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń, 0 błędów**.
- `cargo build --release --locked -p openmill-ui`: **OK** | `scripts/package-windows.ps1 -SkipBuild -AuditOnly`: **Verified 74 files in 15 695 682 bytes**.
- Zrealizowane zmiany (M1–M5):
  1. **R1 / E0.7 / E5.4 (`openmill-post/src/{arcs,fanuc,mach3,mach4,centroid}.rs`, `openmill-post/tests/xy_arcs.rs`, `openmill-ui/src/app/tabs.rs`)**: opcjonalne dopasowanie łuków `G02`/`G03` (`arcs::compress_with_options`) na wszystkich **7** postprocesorach (`GRBL`, `FluidNC`, `LinuxCNC`, `Fanuc`, `Mach3`, `Mach4`, `Centroid` — dialekt `G91.1` i numeracja bloków `N` w `Fanuc`/`Centroid`) oraz wspólna kontrolka w UI.
  2. **R1 / E1.1 / E2.1 / E2.4 (`openmill-core/src/tool_library.rs`, `openmill-ui/src/app/{tabs,sidebar}.rs`)**: `ToolLibraryDocument::apply_to_job` rozwiązujące numery `T` per maszyna i `CuttingData` z bezpieczną aktualizacją `Operation::tool_id`, odrzucaniem konfliktów `T` i zachowaniem lokalnych nadpisań `feed_rate`; sekcja `Dane skrawania (materiał × maszyna)` w zakładce Narzędzia i przycisk stosowania presetu w inspektorze operacji.
  3. **R1 / E1 / E3.4 (`openmill-ui/src/stock_cache.rs`, `openmill-core/src/import/{step.rs,step_mesh.py}`, `model.rs`, `step_import.rs`, `sidebar.rs`)**: ograniczony cache LRU `StockMaskCache` (`MAX_ENTRIES = 4`, `MAX_CACHE_BYTES = 256 MiB`); `StepImportOptions::heal_geometry` (`ShapeFix_Shape` jako opcjonalny 6. argument `step_mesh.py`), analityczne metadane ścian CAD (`area_mm2`, `axis_or_normal`, `origin_mm`, `radius_mm`), transformowane `step_face_to_hole_feature` / `detect_step_holes` oraz akcje w `Drzewie STEP`.
  4. **R1 / E3.5 / E9.3 (`openmill-core/src/{job,model,lib}.rs`, `surface/stock_sweep.rs`, `openmill-ui/src/{bundle,autosave,model_sources,import_task,generate,viewport,setup_sheet}.rs`, `app/{panels,shortcuts,sidebar}.rs`)**: pełny półfabrykat siatkowy `StockDef::MeshFile` / `StockShape::Mesh` (STL/3MF, walidacja zamkniętej bryły `ValidatedSolid::from_mesh`, `load_stock_mesh`, `StockSweep`, paczkowanie `.omp` przez `save_bundle_with_stock`, historia `ModelSources`, podgląd 3D/GPU oraz przycisk `Siatka z pliku` z jawną diagnostyką siatki otwartej).
  5. **R1 / E5 / E13 (`openmill-sim/src/collision.rs`, `openmill-core/src/strategies/{pocket_clearing,adaptive_clearing,geodesic,swarf_5axis}.rs`)**: 5-osiowa poza kinematyczna `TableTable::fk` w `CollisionChecker::check_toolpath`; wejścia `Ramp`/`Helical` od góry warstwy i naddatki `wall_stock_mm`/`floor_stock_mm`/`break_through_mm` w `PocketClearing` (+2 testy regresyjne); `wall_stock_mm` + bezpieczne łączenie `stay-down` w `AdaptiveClearing` (+1 test regresyjny); geodezyjne pole Dijkstry po siatce w `GeodesicParallel`; grupowanie klastrów ścianek wewnętrznych/kieszeni (`extract_flank_cluster_rulings`) w `Swarf5Axis` (+2 testy regresyjne).
  6. **R1 / E11 / E1.6 / E6.5 (`openmill-ui/src/app/{design,file_actions,contacts,strategy_params,tabs}.rs`)**: kontrolki `Podziel na warstwy Z` (`slice_heightfield_to_z_layers`), wieloprofilowy `Przeciągnięcie po 2 szynach` (`two_rail_sweep_multi` przy `>= 3` wektorach) oraz pełna dwujęzyczna lokalizacja diagnostyki i etykiet PL/EN.
  7. **R2 (`openmill-ui/src/app/{theme,menu,sidebar,design,tabs,strategy_params}.rs`)**: podział na kategorie `Standard` (23 strategie, 3 osie + flip), `Zaawansowany` (25 strategii, 4 osie symultaniczne i narzędzia produkcyjne) i `Ekspert` (31 strategii, 5 osi i geometria maszyny), z zachowaniem i oznaczeniem wczytanych operacji i nie-domyślnych ustawień z wyższej kategorii po przełączeniu w dół.
  8. **R3 (`openmill-ui/src/app/{theme,viewport,fixtures,gizmo,viewcube,deviation,design}.rs`, `voxel_render.wgsl`, `marching_cubes.rs`)**: wskaźniki kolorystyczne kategorii (Szary `#8A929E` / Złoty `#FACC15` / Pomarańczowy `#F97316`) oraz całkowite usunięcie kolorów miętowych, zielonkawych, turkusowych i fioletowych w całym `openmill-ui/src/**/*.{rs,wgsl}` potwierdzone testem statycznym.
  9. **R4 / M5 (`openmill-ui/src/app/tooltips.rs`, `openmill-ui/src/app/design/interaction_tests.rs`)**: centralny rejestr dwujęzycznych tooltipów PL/EN (`ALL_TIPS` dla 12 typów narzędzi, 31 strategii, narzędzi 2D, ustawień i parametrów) podążający za przełącznikiem `PL`/`EN` w nagłówku oraz testy akceptacyjne headless `egui` (`r1_two_rail_sweep_multi_and_slice_to_z_layers_ui`, `r1_xy_arcs_all_controllers_cutting_data_and_mesh_stock_ui`, `r2_strategy_picker_and_settings_visibility_across_tiers`, `r2_downgrade_to_standard_preserves_loaded_higher_tier_ops_and_settings`, `r3_tier_palette_and_full_crate_forbidden_color_audit`, `r4_bilingual_pl_en_tooltips_and_header_language_switcher`, +2 testy regresyjne UI).
- **Ograniczenia i prywatność:** fizyczne próby `air-cut` na obrabiarkach CNC/laserach i rzeczywistych sterownikach, usługi chmurowe bibliotek, natywne instalatory Linux/macOS oraz zamknięte formaty CRV3D/V3M pozostają poza zakresem kodu repozytorium. `Cargo.lock` nie był modyfikowany; `tools/tool_5.json` oraz pliki PNG w `target/audit/` pozostają poza Git.

# KestrelCAM (baza: OpenMill) • przekazanie projektu 25.12.2026

**Kompleksowy audyt narzędzi (małe BallNose/TaperedBallNose, V-Carve, bity specjalne, prace wielooperacyjne/wieloczęściowe) + profile GPU `DiamondDrag`/`FormTool` + naprawa `FormTool` w `Profile2D::OnLine` (25.12.2026)** · [Pełny raport](RAPORT_TESTOW_NARZEDZI_I_WIELOCZESCIOWYCH_PL.md)

- `cargo test --workspace --locked -- --quiet`: **758 zaliczonych, 0 błędów, 29 pominiętych** (`openmill-core` 522+1+4+4+1 doc, `openmill-post` 53+55, `openmill-sim` 3, `openmill-ui` 115).
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych**.
- Testy sprzętowe GPU (`gpu_tests::gpu_ -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych** (13 profili narzędzi w tym `DiamondDrag` i `FormTool`).
- Bloki audytowe GPU (`audit_block_{a,b,c,d}`, 37 lokalnych PNG `1280×720` w `target/audit/tool-suite-2026-12/` poza Git): **4/4 zaliczone**.
- `cargo check` i `clippy (correctness/suspicious)`: **0 ostrzeżeń** | Release: **OK** (`1 min 09 s`) | `package-windows.ps1 -SkipBuild -AuditOnly`: **Verified 74 files in 15 472 471 bytes**.
- Zrealizowane zmiany: `openmill_core::save_rgba_png`, `analyze_relief_tool_residual` (`Ø0,5 Ball`: −73,1%, `TaperedBall R0,25`: −81,5% błędu średniego vs `Ø2,0 Ball`), profile GPU `DiamondDrag`/`FormTool` (`form_knots` 16 węzłów), dopuszczenie `FormTool` w `Profile2D::OnLine`, offscreenowy renderer Vulkan `openmill-ui/src/gpu_audit_suite.rs`.
- **Ograniczenia:** testy na fizycznych maszynach CNC pozostają otwarte (wymagana próba `air-cut`).

# KestrelCAM (baza: OpenMill) • przekazanie projektu 24.12.2026

**Wydajna obróbka zgrubna reliefu (`ZLevelOffset` / `SmartRaster` / `LegacyRaster`), relief na zakrzywionym materiale (`ArchX`/`ArchY`/`Dome`), symulacja kumulatywna (Aspire-style) i audyt zewnętrznego STL (24.12.2026)** · [Pełny raport audytu](AUDYT_RELIEF_KRZYWOLINIOWY_PL.md)

- `cargo test --workspace --locked -- --quiet`: **757 zaliczonych, 0 błędów, 25 pominiętych** (`openmill-core` 521+1+4+4+1 doc, `openmill-post` 53+55 w tym E9.3, `openmill-sim` 3, `openmill-ui` 115 w tym `cumulative_simulation_preserves_prior_op_and_plays_all_sequentially`).
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych**.
- Testy sprzętowe GPU (Vulkan, `gpu_ -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych** (w tym `gpu_cumulative_roughing_then_finishing_and_curved_relief_audit`).
- Audyt zewnętrznego STL (`OPENMILL_AUDIT_STL`, `audit_external_stl_relief_planar_and_curved --release --ignored --nocapture`): **1/1 zaliczony** (`815 650` tris, `408,00 × 183,75 × 10,40 mm`, import `638 ms`, heightfield 1,0 mm `137 ms`).
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --release --locked -p openmill-ui`: **OK** (2 min 54 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly`: **Verified 74 files in 15 446 721 bytes**.
- Zrealizowane zmiany:
  1. **Wydajna obróbka zgrubna i poprawka obrysu (`openmill-core/src/strategies/relief_cam.rs`, `strategies/mod.rs`, `lib.rs`)**: `ReliefRoughingPattern::{ZLevelOffset, SmartRaster, LegacyRaster}` (domyślnie `ZLevelOffset`: 2-przebiegowy EDT Felzenszwalba–Huttenlochera + Marching Squares + Douglas–Peucker + kolejność NN + `stay-down` + wejście rampą `ramp_length_mm`), prekompilowany `SafeTipGrid`, oraz `stay-down` w `ReliefFinishing`. Na modelu 815k tris `ZLevelOffset` względem `LegacyRaster`: **−93,6% punktów**, **−86,0% wycofań**, **−88,2% przejazdów szybkich**, **−67,0% drogi skrawania**, **0 podcięć**. Wykryto i naprawiono regresję E9.3 (przycinanie wierzchołków zewnętrznego pierścienia Marching Squares do `hf.bounds_xy()`).
  2. **Szybki `Heightfield::from_model_top` (`openmill-core/src/relief.rs`)**: barycentryczna rasteryzacja trójkątów (max-Z) zamiast per-pikselowego BVH raycastu (`137 ms` dla 815k tris / 75 850 komórek).
  3. **Relief na zakrzywionym półfabrykacie (`openmill-core/src/relief_ops.rs`)**: `CurvedSubstrateKind::{ArchX, ArchY, Dome}`, `drape_heightfield_onto_curved_surface` oraz `curved_substrate_uv_patch`. Na `ArchX R=350 mm` (`crown_rise = 65,96 mm`): zgrubna `ZLevelOffset` `7 239` pkt / `0` podcięć, wykańczanie 3-osiowe `1` wycofanie / `0` podcięć, mapa 5-osiowa UV `out_of_chart = 0` / `max_tilt = 34,48°`, NC `GRBL = 7 240` linii / `LinuxCNC = 7 242` linii.
  4. **Symulacja kumulatywna Aspire-style (`openmill-ui/src/app/mod.rs`, `panels.rs`, `strategy_params.rs`)**: `select_simulation_operation`, `start_preview_all_operations` (**„Odtwórz wszystkie”**), karta **„Etapy symulacji (kumulatywne)”**, `VOXEL_REPLAY_BUDGET_PER_FRAME = 1024`, wybór `Roughing pattern` i `Ramp length` w UI. Testy Vulkan GPU (4 etapy bez resetu) potwierdziły **`reverted = 0`** i współistnienie `op0`/`op1` zarówno planarnie, jak i na łuku `ArchX R=350 mm`.
- **Ograniczenia:** odbiór wizualny nowych kontrolek w natywnym oknie Windows oraz fizyczne testy na maszynach CNC pozostają otwarte (wymagana próba `air-cut`).

**Skróty klawiszowe 2D, 3D i globalne + schowek 3D + poprawka `sculpt_mode` przy Cofnij/Ponów reliefu (24.12.2026)**

- `openmill-ui`: **114 zaliczonych, 0 błędów, 11 pominiętych** (+1 nowy test: `keyboard_shortcuts_2d_and_3d_work_and_respect_locks_and_sculpt_history`); łącznie z niezmienionymi `openmill-core`/`post`/`sim` z `f1cbadc`: **753 zaliczonych, 0 błędów, 23 pominiętych** (STEP/OCP **10/10**, GPU Vulkan **9/9**).
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --release --locked -p openmill-ui`: **OK** (1 min 04 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly`: **Verified 74 files in 15 418 116 bytes**.
- Zrealizowane zmiany:
  1. **Moduł skrótów (`openmill-ui/src/app/shortcuts.rs`, `mod.rs`)**:
     - Globalne: `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` (podczas rzeźbienia automatycznie trafiają w `relief_history`!), `Ctrl+S` / `Ctrl+O` (`.omp`), `Ctrl+Shift+S` / `Ctrl+Shift+O` (`.json`). Wszystkie skróty poza Undo/Redo są blokowane, gdy `ctx.wants_keyboard_input()` (nie psują pisania w polach tekstowych/liczbowych).
     - Tryb **2D** (`Design`): `Ctrl+A` (tylko widoczne warstwy), `Ctrl+Shift+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Ctrl+D`, `Ctrl+G`, `Ctrl+Shift+G`, `Del`/`Backspace`, `F`/`Home`, plus wcześniejsze `M`/`S`/`R`/`Esc`.
     - Tryb **3D** (`Setup`/`Sculpt`/`Manufacturing`/`Simulate`): `Ctrl+C` / `Ctrl+X` / `Ctrl+V` / `Ctrl+D` / `Del` (schowek 3D dla mocowań, operacji CAM oraz transformacji modelu 3D), `Ctrl+0` (reset transformacji), `Ctrl+A` (dopasuj model / wybierz mocowanie), `F`/`Home` (dopasuj kamerę), `1`/`7`/`3`/`5` (Iso/Góra/Przód/Prawa), `Space` (start/pauza symulacji), plus wcześniejsze `M`/`S`/`R`/`Esc`.
  2. **Podpowiedzi i ściągawka (`menu.rs`, `design/objects.rs`)**: dodano dwujęzyczne menu **„⌨ Skróty”** w nagłówku oraz podpowiedzi klawiszowe w menu Plik i na przyciskach obiektów 2D.
  3. **Poprawka błędu w rzeźbieniu (`sidebar.rs`)**: `action_relief_undo()` i `action_relief_redo()` zachowują teraz `self.sculpt_mode`, dzięki czemu `Ctrl+Y` po `Ctrl+Z` poprawnie ponawia pociągnięcie pędzla zamiast przełączać się na historię `Job`.

**Realizacja E1.1 (stabilne ID maszyn i materiałów), E3.4 (interaktywne Drzewo STEP z AABB i fokusem kamery), E15B.1 (panel deklaratywnej automatyzacji JSON) oraz testy akceptacyjne E2.4/E10.4 (24.12.2026)**

- `cargo test`: **752 zaliczonych, 0 błędów, 23 pominiętych** (`openmill-core` 518+1+4+4+1 doc, `openmill-post` 53+55, `openmill-sim` 3, `openmill-ui` 113; +3 nowe testy: `machine_identity_lookup_slug_fallback_and_duplicate_rejection`, `step_solid_aabb_tracks_distinct_solids_and_transforms`, `commands_step_tree_and_tool_library_ui_acceptance`).
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych**.
- Testy sprzętowe GPU (Vulkan, `gpu_ -- --ignored --test-threads=1 --quiet`): **9/9 zaliczonych**.
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --release --locked -p openmill-ui`: **OK** (2 min 32 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (Windows PowerShell 5.1): **Verified 74 files in 15 403 222 bytes**.
- Zrealizowane zmiany:
  1. **E1.1 (`openmill-core/src/kinematics/types.rs`, `default_machines.rs`, `machine.rs`, `material.rs`, `tabs.rs`)**: opcjonalne pole `MachineConfig::id` (z zachowaniem kompatybilności wstecznej JSON/OMP), `stable_id()`, `MachineLibrary::find_by_id_or_name()` oraz `validate_identities()` (wykrywanie pustych nazw i duplikatów ID/nazw) dla bibliotek maszyn i materiałów; wywoływane w `MachineLibrary::save_all()`. W zakładce Maszyna dodano pole `ID:` z podpowiedzią `stable_id()`.
  2. **E3.4 (`openmill-core/src/model.rs`, `openmill-ui/src/app/sidebar.rs`)**: `WorkpieceModel::step_solid_aabb(solid_id: u32)` obliczające transformowaną obwiednię bryły STEP, wyświetlanie wymiarów `W×D×H mm` w `Drzewie STEP` oraz przycisk `⌖` przybliżający kamerę na wybraną bryłę.
  3. **E15B.1 (`openmill-ui/src/app/mod.rs`, `design.rs`)**: panel **„Automatyzacja JSON (E15B)”** w zakładce Projekt 2D z edytorem kodu, ładowaniem pliku `.json`, przykładowym skryptem (`SAMPLE_COMMAND_SCRIPT`, wariant `dog_bone`) i transakcyjnym uruchamianiem (`run_command_script`, pełny rollback przy błędzie).
  4. **Testy E2.4 / E10.4 (`interaction_tests.rs`)**: test akceptacyjny obejmujący rollback E15B, 2-bryłowe Drzewo STEP + fokus kamery, tworzenie `FormTool` z polilinii (`[promień_x, wysokość_y]`) i headless render zakładek `Design`/`Tools`.
- **Ograniczenia:** odbiór wizualny nowych sekcji w natywnym oknie Windows oraz fizyczne testy maszyn CNC/laserów pozostają otwarte.

**Realizacja E15F.1 (TCP Bridge + UI transmisji CNC), E15C.1 (UI pakietów współdzielonych FNV-1a), E14.2 (rzutowanie UV na dowolną siatkę 3D + UI) oraz E1.3/E12.3 (karta ustawcza HTML: `Model scale` + `WCS Setups`) (24.12.2026)**

- `cargo test --workspace --locked -- --quiet`: **752 zaliczonych, 0 błędów, 23 pominiętych** (+4 nowe testy: `tcp_bridge_streams_gcode_verifies_wcs_and_handles_disconnect`, `from_mesh_top_projection_maps_toolpath_onto_curved_dome_trimesh`, `setup_sheet_renders_model_scale_and_wcs_setups_table`, `streamer_shared_library_uv_map_and_setup_sheet_acceptance`).
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych**.
- Testy sprzętowe GPU (Vulkan, `gpu_ -- --ignored --test-threads=1 --quiet`): **9/9 zaliczonych**.
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --release --locked -p openmill-ui`: **OK** (2 min 59 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (Windows PowerShell 5.1): **Verified 74 files in 15 372 742 bytes**.
- Zrealizowane zmiany:
  1. **E15F.1 (`openmill-post/src/streamer.rs`, `openmill-post/src/lib.rs`, `openmill-ui/src/app/mod.rs`, `tabs.rs`)**: `TcpBridgeTransport` (czysty `std::net::TcpStream` bez nowych zależności) z obsługą timeoutów i rozłączeń (`StreamState::Disconnected`), przetestowany z lokalnym serwerem mock GRBL/FluidNC (w tym jednobajtowe `?`). W zakładce Maszyna dodano zwijaną sekcję **„Transmisja CNC (GRBL / FluidNC · E15F)”** z ostrzeżeniem `air-cut`, wyborem `Loopback (test)` / `TCP Bridge`, kontrolą offsetu WCS `G54–G59` i przyciskami `? / ! / ~ / Ctrl-X`. Gdy `sim_gcode` jest puste, `current_nc_program_text()` używa zweryfikowanego `file_actions::build_nc_program(...)`.
  2. **E15C.1 (`openmill-ui/src/app/mod.rs`, `tabs.rs`)**: `action_export_shared_library` / `action_import_shared_library` z sumą kontrolną FNV-1a, odrzucaniem zmienionego pliku, automatycznym `fork_editable` dla pakietów `ReadOnly` i nieniszczącym scalaniem narzędzi; kontrolki **„Pakiet zespołu (E15C)”** w zakładce Narzędzia.
  3. **E14.2 (`openmill-core/src/toolpath/uv_map.rs`, `openmill-ui/src/app/mod.rs`, `sidebar.rs`)**: `UvSurfacePatch::from_mesh_top_projection(mesh)` budujący gładką łatę UV z górnych ścian siatki (`normal.z > 0.15`), metoda `action_map_uv_selected()` oraz przycisk **„Mapuj UV na model 3D”** z opcją wyrównania osi do normalnej i limitem rozciągnięcia.
  4. **E1.3 / E12.3 (`openmill-ui/src/setup_sheet.rs`)**: wiersz `Model scale` (gdy skala modelu ≠ 100%) oraz tabela `Machining Setups (WCS)` z aktywnym ustawieniem, stroną obróbki, offsetem `G54–G59`, zerem roboczym i osią `Flip`.
- **Ograniczenia:** transmisję TCP sprawdzono wyłącznie na lokalnym serwerze mock i trybie `Loopback` — testy na fizycznym sterowniku GRBL/FluidNC pozostają otwarte. Nie uruchamiać NC na fizycznej maszynie bez próby na sucho (`air-cut`).

**Pływający panel manipulacji 2D i 3D w stylu PrusaSlicer + trwała skala 3D `model_scale` (24.12.2026)**

- `cargo test --workspace --locked -- --quiet`: **748 zaliczonych, 0 błędów, 23 pominiętych** (+4 nowe testy: skala 3D w `job.rs`/`model.rs`, interaktywne testy headless `egui` dla gizmo 2D i 3D).
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1 --quiet`): **10/10 zaliczonych**.
- Testy sprzętowe GPU (Vulkan, `gpu_ -- --ignored --test-threads=1 --quiet`): **9/9 zaliczonych**.
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --release --locked -p openmill-ui`: **OK** (2 min 29 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (Windows PowerShell 5.1): **Verified 74 files in 15 314 471 bytes**.
- Zrealizowane zmiany:
  1. **Trwała skala 3D (`openmill-core/src/job.rs`, `openmill-core/src/model.rs`, `model_sources.rs`, `bundle.rs`, `file_actions.rs`, `app/mod.rs`, `sidebar.rs`)**: pole `Job::model_scale: [f64; 3]` (domyślnie `[1.0, 1.0, 1.0]` dla pełnej kompatybilności wstecznej JSON/OMP, walidacja `0.001..=1000.0`), `WorkpieceModel::set_transform_full(position, rotation_deg, scale)` bez dryfu (skala względem środka AABB przed obrotem Eulera), wspólna metoda `OpenMillApp::apply_model_transform(...)` odświeżająca siatkę/półfabrykat i unieważniająca starą symulację/odchyłki, oraz kontrolki skali `%` z blokadą proporcji w karcie bocznej.
  2. **Pływający pasek i interaktywne gizmo 3D (`openmill-ui/src/app/gizmo.rs`, `panels.rs`)**: pionowy pasek narzędziowy w stylu PrusaSlicer po lewej stronie widoku 3D (`↖` Wybór/Obrót kamery `Esc`, `✥` Przesuń `M`, `⤢` Skaluj `S`, `↻` Obróć `R`, `⏚` Połóż na stole `Z=0`, `⌖` Wyśrodkuj XY, `⟲` Reset), kontekstowe okienko numeryczne (mm/in, `%` i wymiary `mm`, blokada proporcji `🔒`, szybkie obroty `±45°`/`±90°`) oraz interaktywne uchwyty rzutowane na ekran (strzałki osi, kostki skali + uchwyt środkowy, pierścienie obrotu z przyciąganiem `Shift` co `15°`). Aktywne przeciąganie gizmo wstrzymuje obrót kamery.
  3. **Pływający pasek i interaktywne gizmo 2D (`openmill-ui/src/app/design/manip.rs`, `design.rs`)**: dopasowany pionowy pasek po lewej stronie płótna 2D (`↖` `Esc`, `✥` `M`, `⤢` `S`, `↻` `R`, `⌖` Środek `(0,0)`, `⇄` Odbij X, `⇅` Odbij Y), kontekstowe okienko numeryczne (`X/Y`, `W/H` z blokadą proporcji, `50%..200%`, `±15°/±45°/±90°`) oraz uchwyty bezpośrednio na obwiedni zaznaczenia (strzałki osi i środek dla Przesuń, 8 uchwytów narożnych/krawędziowych dla Skaluj, górny uchwyt obrotu dla Obróć). Respektuje zablokowane warstwy, wspiera `Shift`/`Alt` i integruje się z historią `Cofnij/Ponów`.
- **Ograniczenia:** testy automatyczne nie zastępują ręcznego odbioru wizualnego nowych pasków 2D/3D w oknie Windows (różne rozdzielczości/DPI i złożone sceny STEP).

**Realizacja E1.3 (wiele ustawień WCS), E11.3 (rzadka historia delta reliefu + 512×512), E12.4 (import meblarski CSV/JSON System 32 UI), E9.3/E10.3/E13.1 (macierz strategii + naprawa `PencilTracing`) + Audyt 24.12 (24.12.2026)**

- `cargo test --workspace --locked -- --quiet`: **744 zaliczonych, 0 błędów, 23 pominiętych**.
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1`): **10/10 zaliczonych**.
- Testy sprzętowe GPU (Vulkan, Intel Iris Xe, `gpu_ -- --ignored --test-threads=1`): **9/9 zaliczonych**.
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --locked --release -p openmill-ui`: **OK** (2 min 44 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (Windows PowerShell 5.1): **Verified 74 files in 15 273 095 bytes**.
- Zrealizowane punkty (z zachowaniem wszystkich 16 plików z Audytu 24.12 poniżej):
  1. **E1.3** (`openmill-core/src/job.rs`, `openmill-ui/src/app/sidebar.rs`): `WorkSide`, `MachiningSetup`, `Job::setups`/`active_setup`/`ensure_default_setup`/`add_setup`/`activate_setup` (+1 test) oraz karta `Ustawienia / strony obróbki (WCS)` z szybkim dodawaniem stron `Góra`/`Spód`/`Indeks` i przełączaniem G54–G59.
  2. **E11.3** (`openmill-core/src/relief_ops.rs`, `openmill-ui/src/app/mod.rs`, `sidebar.rs`): rzadka historia różnic `ReliefDelta`, `ReliefDeltaHistory`, `diff_heightfields`, `apply_sculpt_brush_with_delta` (+2 testy, w tym 512×512 gdzie pociągnięcie pędzlem zapisuje < 5% siatki) oraz przyciski `↶ Cofnij` / `↷ Ponów` w studiu rzeźbienia.
  3. **E12.4** (`openmill-ui/src/app/design.rs`): panel „Import meblarski (CSV/JSON · System 32)” rozdzielający obiekty na kolorowe warstwy `Cabinet Panels`, `Cabinet Bores`, `Cabinet Grooves`, zliczający skoki `plan_drill_bank` oraz przycisk przykładowej szafki System 32.
  4. **E9.3 / E10.3 / E13.1** (`openmill-post/tests/multiaxis_and_strategies_matrix.rs`): macierz testów integracyjnych dla `ReliefRoughing`/`ReliefFinishing` (naddatek + NC LinuxCNC/GRBL), `PhotoVCarve`/`SketchCarve`/`DiamondDragEngrave` (blokada `M3`/`M4` na wszystkich 7 postach) oraz 8 strategii wieloosiowych na szczelnej bryle kątowej L (eksport na 6 postach obrotowych i odmowa na GRBL).
  5. **Poprawka błędu `PencilTracing`** (`openmill-core/src/strategies/pencil.rs`): macierz E13.1 wykryła odwrócony próg kąta dwuściennego (`180° - threshold_deg` zamiast `threshold_deg`), brak filtru wklęsłości (współczynnik `(c2 - c1) · n1`) oraz brak ochrony przed zerową dwusieczną `n1 + n2`. Naprawiono strategię i odwrócone uzwojenie trójkątów w teście jednostkowym `concave_corner_model()`.
  6. **Test akceptacyjny UI (headless egui)** (`openmill-ui/src/app/design/interaction_tests.rs`): `multi_setup_relief_delta_and_cabinet_ui_acceptance` (setups + `.omp`, delta undo/redo reliefu, import System 32).
- **Dalej otwarte:** pełna geometria B-rep i naprawa powierzchni CAD (nie siatkowych) w STEP, ręczny odbiór nowych paneli w oknie Windows, instalatory Linux/macOS, formaty własnościowe CRV3D/V3M i integracje producentów meblarskich, usługi współdzielonej biblioteki w chmurze oraz testy na fizycznych maszynach CNC/laserze (nie uruchamiać CNC bez ręcznej weryfikacji i próby na sucho).

## Audyt 24.12.2026 · baza 4e60055 · wielokolorowa wektoryzacja w Windows

W osobnym profilu uruchomiono natywny Release przed poprawkami i po nich. Materiały lokalne znajdują się w `target/audit/color-2412/`. W obu próbach ustawiono 4 kolory łącznie z tłem.

- **pol.bmp** (120 × 80 px, szerokość 20 mm). Przy włączonym „Pomiń tło” przed poprawką pozostał tylko niebieski prostokąt. Teraz widoczne są obie połowy. Tłem może być tylko kolor mający ponad połowę pikseli brzegu. Przy motywie zajmującym większość brzegu należy wyłączyć tę opcję.
- **trzy.bmp** (120 × 80 px). Przed poprawką zaznaczenie zasłaniało kolory. Teraz żółta obwódka zachowuje widoczne RGB. Po zmianie szerokości na 60 mm zapisano z GUI **RGB-60mm.omp**. Niezależny odczyt job.json potwierdził 3 obiekty, warstwy #FF0000, #0000FF i #00FF00 oraz 4 zamknięte kontury. Czerwona ramka ma 20 × 30 mm, otwór 10 × 20 mm. Ctrl+Z cofnęło cały import. Ponowny import z wyłączonym pomijaniem tła dodał #FFFFFF. Na małej elipsie przy powiększeniu nadal widać nierówności rastra. Nie oceniano zdjęć ani dużych gradientów.
- **E3.5**. Naprawa unieważnia ścieżki i kontrolę NC. Zapis przechowuje oryginalny model oraz flagę ponowienia naprawy przy odczycie OMP/JSON. Test OMP z duplikatem trójkąta potwierdza 13 ścian bez naprawy i 12 po naprawie przy identycznych bajtach źródła. Starsze wersje mogą pominąć flagę.
- **E12.3, E14.1–2**. Po kafelkowaniu, rzucie i owinięciu program anuluje starą kontrolę NC, odświeża podgląd kodu i oznacza zależne wyniki resztek jako niedostępne. Te przekształcenia dotyczą bieżących ścieżek i trzeba je ponowić po regeneracji. Testy automatyczne nie zastępują odbioru tych paneli w oknie ani weryfikacji na maszynie. CNC nie uruchamiano.

Końcowe uruchomienia z lokalnym Pythonem STEP oraz Cargo offline

- `cargo test --locked --workspace -j 2 -- --quiet --test-threads=3` — 731 zaliczonych, 23 pominięte.
- `cargo test --locked --workspace --lib --bins --tests -- --ignored --test-threads=1 --quiet` — 22 zaliczone, w tym 10 z step_import. Łącznie 753 zaliczone, 0 błędów, 1 pominięty przykład dokumentacyjny.
- Clippy dla workspace i wszystkich celów z `-A clippy::all -D clippy::correctness -D clippy::suspicious` bez ostrzeżeń. Release i kontrola paczki `-SkipBuild -AuditOnly` przeszły (74 pliki, 15 593 332 B). Podczas prac Windows zablokował nadpisanie trwającego testu, a kompilacja rozpoczęta przed zmianą Job korzystała ze starszego rdzenia. Powyżej podano wyniki po ponowieniu na spójnej wersji.

**Realizacja E3.4/E3.5 (naprawa siatek 3D), E5.3 (regresja migracji cykli), E12.2/E12.3 (Flip/kołki bazowe/kafelkowanie UI) i E14.1/E14.2 (rzut 5-osiowy/owijanie UI) + Audyt 24.12 (24.12.2026)**

- `cargo test --workspace --locked -- --quiet`: **731 zaliczonych, 0 błędów, 23 pominiętych**.
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1`): **10/10 zaliczonych** (w tym XCAF sRGB i fallback kolorów dla przesuniętych prototypów).
- Testy sprzętowe GPU (Vulkan, Intel Iris Xe, `gpu_ -- --ignored --test-threads=1`): **9/9 zaliczonych**.
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --locked --release -p openmill-ui`: **OK** (2 min 35 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (Windows PowerShell 5.1): **Verified 74 files in 15 228 874 bytes**.
- Wprowadzone zmiany (z zachowaniem wszystkich poprawek z Audytu 24.12 poniżej):
  1. **E3.4 XCAF** (`openmill-core/src/import/step_mesh.py`): w `shape_color(sh)` dodano fallback do `sh.Located(TopLoc_Location())`, aby odzyskiwać kolory przypisane do prototypów brył/ścian w przekształconych złożeniach STEP.
  2. **E3.4 / E3.5** (`openmill-core/src/mesh_repair.rs`, `openmill-ui/src/app/mod.rs`, `sidebar.rs`): `diagnose_mesh` i `repair_mesh` (spawanie wierzchołków, usuwanie trójkątów zdegenerowanych i duplikatów, uzgadnianie orientacji ścian metodą BFS i kierowanie zamkniętych powłok na zewnątrz, +4 testy) oraz status szczelności i przycisk „Napraw siatkę 3D” w karcie Model 3D i Orientacja.
  3. **E12.2 / E12.3** (`openmill-core/src/production.rs`, `openmill-ui/src/app/design.rs`, `mod.rs`, `sidebar.rs`): `DowelPinConfig` i `generate_registration_dowels` (symetryczne względem osi obrotu X/Y i asymetryczne wobec obrotu 180° w płaszczyźnie, +1 test), sekcja „Obróbka dwustronna (Flip)” w UI (warstwy `Back Side` i `Dowels`) oraz panel „Kafelkowanie (Tiling)” dla trybu Zaawansowanego/Ekspert.
  4. **E14.1 / E14.2** (`openmill-core/src/toolpath/surface_map.rs`, `openmill-ui/src/app/mod.rs`, `sidebar.rs`): dodano `MAX_PROJECT_POINTS`, `cancellation::checkpoint()` i `finish_pass` w `project_toolpath_normal` (+2 testy), a w UI sekcję „Mapowanie 3D / Walec (E14)” (`Rzut po normalnej 5-osiowej` i `Owiń na walec`).
  5. **E5.3** (`openmill-core/src/strategies/drilling.rs`, `tapping.rs`): +2 testy regresji deserializacji i generowania ze starszych JSON-ów bez nowych pól cykli.
  6. **Testy akceptacyjne UI (headless egui)** (`openmill-ui/src/app/design/interaction_tests.rs`): test `two_sided_flip_dowels_tiling_mesh_repair_and_e14_wrap_ui_acceptance` obejmujący kołki bazowe, Flip, naprawę siatki 3D, kafelkowanie i owijanie na walec.
- **Dalej otwarte:** pełna geometria B-rep i naprawa powierzchni CAD (nie siatkowych) w STEP, ręczny odbiór nowych paneli w oknie Windows, instalatory Linux/macOS, formaty własnościowe CRV3D/V3M oraz odbiór na fizycznych maszynach CNC/laserze (nie uruchamiać CNC bez ręcznej weryfikacji i próby na sucho).

## Audyt 24.12.2026 · baza 215658e

- **740 zaliczonych testów Rust, 0 błędów**. `cargo test --locked --workspace -- --quiet --test-threads=3` dało 718 zaliczonych i 23 pominięte. `cargo test --locked --workspace --lib --bins --tests -- --ignored --test-threads=1 --quiet` potwierdziło dodatkowe 22/22 (13 STEP z OCP, w tym E7.4, oraz 9 GPU). Lista Cargo obejmuje 741 przypadków. Pozostał pominięty przykład dokumentacyjny. Osobno `scripts/test_step_adapter.py` 1/1 i Clippy wszystkich pakietów oraz celów w kategoriach correctness i suspicious bez błędów.
- **E6.1 i E8.2**. Przed poprawką złożona warstwa znikała bez komunikatu, jeden piksel należał do dwóch kolorów, a szerokość 0,48 mm była zwiększana do 1 mm. Po poprawce błąd warstwy przerywa import przed zmianą projektu. Wyspy innych kolorów są chronione przed wypełnianiem. Dwa nowe obiekty przy 9999 istniejących nie zmieniają rysunku ani zaznaczenia. Przetestowano 24-bit BMP → OMP → SVG. Limit UI to 12 kolorów łącznie z tłem.
- **E3.4 i E8.4**. Konwersja liniowych składowych OCCT na sRGB przywraca barwę bryły i ścian. Zapis i odczyt OMP sprawdzono dla pięciu szablonów, w tym warstw i pól figur. Pełna hierarchia złożeń STEP oraz naprawy B-rep pozostają otwarte.
- **E12.3**. Scalenie gubiło początek skośnego najazdu. Dodano odmowę dla nieobsługiwanej geometrii oraz metadanych. Wspólna wysokość przejazdu uwzględnia wcześniejsze maksimum. Zamiast zaokrąglania Z do 0,05 mm porównywane są faktyczne głębokości. UI nie zmienia ścieżek przy braku poprawy ani innych operacji przy pustym zaznaczonym zadaniu. Regresje G02/G03 3/3 oraz profil i kieszeń OMP przeszły w ramach serii.
- **Release**. `cargo build --release --locked -p openmill-ui -j 2` utworzyło `target/release/openmill.exe`. `scripts/package-windows.ps1 -SkipBuild -AuditOnly` potwierdził 74 pliki, 15 562 057 B w pamięci. Archiwum ZIP pozostało bez zmian. Test GUI na osobnym profilu z `proba-trasowania.png` osiągnął 100% symulacji, 616 ścieżek, 4007 punktów. Podgląd zgodny z zapisem. Wszystkie 7 plików NC zgodne według SHA-256 z próbą `vector-2312-full`. Zachowano `target/audit/audit-2412/report.json`, NC i kartę ustawień. Po podglądzie usunięto 6 plików testowych (129 560 485 B) skryptem `clean-audit.ps1`. Ponowny podgląd pusty.
- **Ograniczenia**. Natywny test Windows dotyczył monochromatycznej rozety. Kolor sprawdzono w testach kodu i aplikacji bez ręcznej obsługi okna. Sprawdzić ręcznie import wielokolorowy na docelowych grafikach oraz prześwity i kolejność na kolejnych projektach. Nie uruchamiano CNC ani lasera.

**Realizacja luk E3.4 (XCAF), E6.1 (kolor), E8.2 (kolory warstw), E8.4 (szablony/cliparty) i testów akceptacyjnych egui (23.12.2026)**

- `cargo test --workspace --locked -- --quiet`: **716 zaliczonych, 0 błędów, 23 pominiętych**.
- Testy STEP / Open CASCADE (`step_import -- --ignored --test-threads=1`): **10/10 zaliczonych** (w tym nowy `step_xcaf_extracts_solid_names_and_colors` oraz konwersja jednostek mm/cale).
- Testy sprzętowe GPU (Vulkan, Intel Iris Xe, `gpu_ -- --ignored --test-threads=1`): **9/9 zaliczonych**.
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --locked --release -p openmill-ui`: **OK** (2 min 34 s).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (Windows PowerShell 5.1): **Verified 74 files in 15 199 137 bytes**.
- Zrealizowane punkty:
  1. **E8.2** (`openmill-core/src/geometry2d/mod.rs`, `export.rs`, `openmill-ui/src/app/design.rs`): pole `VectorLayer::color: Option<[u8; 3]>` (wstecznie kompatybilne JSON), wybór koloru i reset „×” w panelu warstw, kolorowanie konturów na płótnie (z zachowaniem żółtego zaznaczenia) oraz `stroke="#rrggbb"` w eksporcie SVG (+1 test).
  2. **E6.1** (`openmill-core/src/geometry2d/trace.rs`, `trace/color.rs`, `openmill-ui/src/app/design/bitmap_trace.rs`): wielokolorowe trasowanie bitmap PNG/JPEG/BMP przez deterministyczną kwantyzację k-means RGB (`ColorRasterImage`, `trace_color_image`, 2..=12 kolorów, pomijanie koloru tła), automatyczne tworzenie kolorowych warstw wektorowych i przycisk w UI (+3 testy).
  3. **E8.4** (`openmill-core/src/templates.rs`, `openmill-ui/src/app/menu.rs`, `design.rs`): 8 parametrycznych clipartów CNC (`star_5`, `shield`, `badge_frame`, `gear_12`, `arrow_sign`, `keyhole_slot`, `heart`, `corner_rosette`) oraz 5 gotowych szablonów projektów (`signboard_vcarve`, `coaster_set`, `inlay_blank`, `rotary_cylinder`, `laser_plaque`) w menu `Plik → Nowy z szablonu` i sekcji `Biblioteka clipartów` (+2 testy).
  4. **E3.4** (`openmill-core/src/import/step_mesh.py`, `step.rs`, `model.rs`, `openmill-ui/src/app/sidebar.rs`): odczyt drzewa brył, nazw i kolorów RGB przez `STEPCAFControl_Reader` / XCAF z fallbackiem do `STEPControl_Reader` (zachowanie żywotności dokumentu `doc` podczas odczytu kolorów i strażniki `IsNull()`), `StepSolid`, `WorkpieceModel::step_solids`, zwijane „Drzewo STEP” z próbką koloru i podsumowaniem ścian w panelu Cechy 3D (+1 test integracyjny).
  5. **Testy akceptacyjne UI (headless egui)** (`openmill-ui/src/app/design/interaction_tests.rs`): 3 nowe testy obejmujące kolor warstwy + clipart + eksport SVG, dopasowanie krzywych Béziera + szablon `laser_plaque` + wielokolorowe trasowanie 24-bit BMP oraz optymalizator przejazdów G0 + `LaserMode::RasterImage` + `verify_paths()` dla ścieżki obrotowej.
- **Dalej otwarte:** pełna geometria B-rep i naprawa powierzchni STEP, interaktywny odbiór ręczny nowych paneli w oknie Windows, instalatory Linux/macOS, formaty własnościowe CRV3D/V3M, usługi współdzielonej biblioteki w chmurze oraz testy na fizycznych maszynach CNC/laserze (nie uruchamiać CNC bez ręcznej weryfikacji i próby na sucho).

**Realizacja luk E0.6, E5.2, E6.2/E8.2, E11.1–11.2, E12.3, E13.2 i E15A (23.12.2026)**

- `cargo test --workspace --locked`: **704 zaliczonych, 0 błędów, 22 pominiętych**.
- Testy sprzętowe GPU (Vulkan, Intel Iris Xe): `cargo test --locked -p openmill-ui gpu_ -- --ignored --test-threads=1` = **9/9 zaliczonych** (dodany test częściowego odczytu STL i cofania `gpu_partial_progress_stock_mesh_rewind_and_reimport_stl`).
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --locked --release -p openmill-ui`: **OK**.
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (Windows PowerShell 5.1): **Verified 74 files in 15 143 706 bytes**.
- Zrealizowane luki i integracje UI:
  1. **E0.6** (`openmill-ui/src/gpu_tests.rs`): test GPU `gpu_partial_progress_stock_mesh_rewind_and_reimport_stl` sprawdzający pełny cykl pusty półfabrykat → 100% → cofnięcie → 50% eksport/reimport binarnego STL (zgodne AABB, zamknięte krawędzie manifold, `v_100 < v_50 < v_blank`).
  2. **E5.2** (`openmill-core/src/toolpath/leads.rs`, `openmill-ui/src/app/sidebar.rs`, `openmill-ui/src/generate.rs`): opcja `LeadConfig::check_cutter_radius`, `LeadContactBounds`, `apply_leads_with_contact_bounds` i walidacja próbkująca odcinki najazdów/odjazdów pod kątem promienia narzędzia oraz wysp/otworów (`boundary_vector_ids`). Dodano 2 testy jednostkowe.
  3. **E6.2 / E8.2** (`openmill-core/src/geometry2d/bezier_fit.rs`, `openmill-ui/src/app/design.rs`): automatyczne dopasowanie kubicznych krzywych Béziera (`fit_cubic_beziers`, `fit_entity_beziers`, detekcja narożników, parametryzacja cięciwowa Schneidera, rekurencyjny podział do tolerancji) oraz przycisk w UI „Dopasuj krzywe Béziera (kopia)”. Dodano 3 testy jednostkowe.
  4. **E11.1–11.2 UI** (`openmill-ui/src/app/design.rs`): podłączono przyciski `Two Rail Sweep`, `Extrude & Weave`, `Turn / Spin 360°` i `Clip to Vector` do istniejących funkcji w `relief_ops.rs`.
  5. **E12.3 UI** (`openmill-ui/src/app/sidebar.rs`, `openmill-ui/src/app/mod.rs`): przycisk „Optymalizuj przejazdy (Z + NN)” wywołujący `merge_and_optimize_toolpaths(&paths, safe_z)`, przeliczający czas pracy (`estimate_job_timing`), resetujący odtwarzanie i raportujący oszczędność dystansu G0.
  6. **E13.2 UI** (`openmill-ui/src/app/file_actions.rs`): w `verify_paths()` podpięto `check_joint_dynamics` dla ścieżek obrotowych, zgłaszający do 5 ostrzeżeń na ścieżkę (lub log `OK`).
  7. **E15A UI** (`openmill-core/src/strategies/laser.rs`, `openmill-ui/src/app/strategy_params.rs`, `openmill-ui/src/generate.rs`): tryb `LaserMode::RasterImage` + `image_asset_id`, formularz UI „Raster Image (bitmap)” oraz dispatch do `LaserStrategy::generate_raster_image` (z testem jednostkowym).
- **Dalej otwarte:** odbiór interaktywny nowych kontrolek w oknie Windows, pełne drzewo/nazwy/kolory/B-rep STEP, wielokolorowe trasowanie bitmap, ogólne szablony projektów i biblioteka clipartów, instalatory Linux/macOS, formaty własnościowe (CRV3D/V3M) oraz testy na fizycznych maszynach CNC/laserze (nie uruchamiać CNC bez ręcznej weryfikacji i próby na sucho).

**Audyt #4 — wektoryzacja i łuki NC (23.12.2026)**

- Standardowy `target/release/openmill.exe` zbudowany przez `cargo build --release --locked -p openmill-ui`. Test GUI z `OPENMILL_SMOKE_PREVIEW_DEPTHS=1` osiągnął **100%** na tej samej bitmapie. Raport `target/audit/vector-2312-full/report.json` potwierdza zgodność podglądu z zapisem i te same 616 ścieżek. Wszystkie 7 plików NC zgodne bajtowo z próbą 40%. Po podglądzie skrypt usunął dodatkowe 129 560 485 B. Paczka `-AuditOnly` zweryfikowała 74 pliki (15 474 621 B), bez wymiany ZIP.
- **698 zaliczonych, 0 błędów, 21 pominiętych** w `cargo test --locked --workspace -- --quiet --test-threads=3`. Dodatkowo 20/20 testów STEP i GPU w `cargo test --locked --workspace --lib --bins --tests -- --ignored --test-threads=1`. Razem 718, pozostaje pominięty przykład dokumentacyjny. Oddzielny test OMP po rozszerzeniu o kieszeń także przeszedł. Instrukcja obsługi obu opcji jest w [URUCHOMIENIE_PL.md](URUCHOMIENIE_PL.md).
- E6.1–3. Nowo importowana bitmapa do trasowania ma maks. 1024 px na dłuższym boku. Stary OMP zachowuje osadzoną rozdzielczość i polilinie. Tryb automatyczny w UI łagodzi schodki i wstawia krzywe kwadratowe. Wybór motywu oraz ostrzeżenie o ramce pomagają odróżnić tło. Przy 0 px pozostaje dokładny obrys maski.
- Miniatura ze zrzutu, 350 × 75 px przy szerokości 20 mm, ciemny motyw. Dla 31 konturów próba dała 2909 jawnych segmentów bez wygładzania, 1016 w automacie (448 krzywych) i 1416 dla drobnych detali. Dawne uproszczenie polilinii 0,8 px dawało 613 segmentów bez krzywych. Pola wyniosły odpowiednio 35,2588 / 34,9850 / 35,2432 / 35,7763 mm². To pomiar miniatury. Oryginał nie był załączony.
- Test natywny Release `target/release/kestrelcam-vector.exe` z izolowanym APPDATA na `examples/rosette-vcarve/proba-trasowania.png` potwierdził podgląd i zapis, 616 ścieżek, 4007 punktów, 40% symulacji i 7 plików NC. Raport w `target/audit/vector-2312/report.json`. Usunięto 5 PPM (113 400 085 B) przez skrypt po podglądzie. Dwie dodatkowe bitmapy podlegają sprzątaniu tylko po pozytywnej weryfikacji podglądu i zapisu.
- E0.7/E5.1. Opcjonalne G02/G03 po zaokrągleniu NC, XY z I/J, stałe +Z i posuw. Domyślnie wyłączone. GRBL, LinuxCNC i FluidNC. ProgramTimer liczy długość łuków, kontrola NC próbkuje je ze skrajnymi punktami osi, terminal mapuje ruch na wiele punktów CAM. Pozostawiono G1 m.in. dla V-Carve, zmiennego Z, kontroli resztek, ruchu obrotowego i innych sterowników. Test profilu Ø20 mm z OMP w GRBL dał 3555 → 407 B (85 G1 → 1 G1 i 4 łuki), kieszeni 34 896 → 3396 B (850 G1 → 10 G1 i 40 łuków). Bez pomiaru na maszynie.
- **Dalej** sprawdzić oryginał plecionki, dokładność po zmianie skali i zewnętrzny odczyt NC. Rozszerzenia na pozostałe sterowniki wymagają osobnych testów trybu środka i walidacji. Nadal otwarte są punkty GUI i integracji z audytu #3. Nie uruchamiać CNC.

**Audyt #3 — biblioteki, panele CAM i dystrybucja (23.12.2026, baza `23c13ab`)**

- Release `target/release/openmill.exe` zbudowany. PowerShell 7.7.0, `./scripts/package-windows.ps1 -SkipBuild -AuditOnly` zweryfikował SHA-256 dla 74 plików (15 460 945 B w pamięci).
- `cargo test --locked --workspace -- --quiet --test-threads=3` zakończono z wynikiem **690 zaliczonych, 0 błędów, 21 pominiętych**. Serie składowe obejmowały 101 testów postprocesorów i 97 UI. Nie doliczać ich ponownie. Jawne testy STEP i GPU opisano w audycie #1.
- E10.1–2. Test egui przeciąga trzy pola w trybie zaawansowanym (faza, grawer, luz wkładki) i potwierdza zachowanie zaznaczenia. W Quick Engrave panel sprawdza zamknięcie konturów dla Fill i CrossHatch tą samą funkcją co generator. Zmiana wzoru po wybraniu geometrii podlega ponownej kontroli przy generowaniu.
- E15C.1. Przed poprawką import dodawał 5 z 5 materiałów, w tym 2 duplikaty. Teraz dodaje 3, a powtórzenie importu 0. Identyfikator i nazwa chronią istniejący wpis. Starsze materiały bez ID o różnych nazwach pozostają widoczne.
- E15D.1. Próba pakowania obejmowała lokalny plik `tools/tool_5.json`. [Lista](../scripts/windows-assets.txt) ogranicza zasoby do 63 przykładów i plików pomocniczych, 2 narzędzi i 1 maszyny. Plik użytkownika pozostawiono na dysku. W Windows PowerShell 5.1 parser nie wykazał błędów, polityka wykonywania zablokowała uruchomienie skryptu. Archiwum w `dist` z 09.12 jest starsze i pozostało bez zmian.
- Przegląd istniejących raportów GUI objął cztery przebiegi i 28 zgodnych nazw plików NC. Rozeta występuje dwukrotnie, projekt projected odtworzono do 40%. W trzech różnych zestawach po 7 postprocesorów naliczono 120 085 wierszy rozpoczynających ruch G1 i 0 G2/G3. Po podglądzie `clean-audit.ps1` usunięto 14 obrazów i map głębokości (287 982 115 B), zachowując raporty i NC.
- **Dalej** przeprowadzić odbiór paneli w oknie Windows, w tym import FormTool i BakedGrid/Draft/Offset/Smooth. Sprawdzić integrację dynamiki osi, optymalizacji kolejności ścieżek i rastra laserowego. Testy transmisji ograniczono do Loopback. Nie uruchamiać CNC.

**Rebranding i licencja (23.12.2026):** projekt opublikowano pod nazwą **KestrelCAM** (`BezPaniki00/KestrelCAM`, wewnętrzne crate'y `openmill-*` zachowane dla kompatybilności). Licencja: **Apache-2.0** ([LICENSE](../LICENSE)) z obowiązkową atrybucją projektu bazowego **OpenMill** (`charlatanshost/OpenMill`, [NOTICE](../NOTICE)) oraz klauzulą **No-AI-Training / TDM Opt-Out** (art. 4 ust. 3 Dyrektywy UE 2019/790 DSM).

**Audyt #2 — poprawki bezpieczeństwa CNC (23.12.2026):**
- `cargo test --workspace --locked`: **687 zaliczonych, 0 błędów, 21 pominiętych** (+2 nowe testy regresji wobec 685).
- `rustc check` **0 ostrzeżeń**, `clippy` (`correctness`/`suspicious`) **0 ostrzeżeń**, Release build **OK**, `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (PS 5.1): **Verified 73 files in 15 095 260 bytes**.
- Naprawione błędy bezpieczeństwa CNC:
  1. `openmill-core/src/strategies/relief_cam.rs` (`ReliefRoughing`, `ReliefFinishing`) i `openmill-core/src/strategies/decorative_extra.rs` (`Moulding`) — usunięto ciche obcinanie `safe_z` do `machine.travel_limits.z.1` (`0.0` na domyślnej maszynie trunnion powodowało szybkie przejazdy `G0` przez środek modelu!). Dodano walidację `safe_z.is_finite()` oraz asercje prześwitu w 3 testach.
  2. `openmill-post/src/traits.rs` + wszystkie 7 postprocesorów (`linuxcnc`, `grbl`, `fluidnc`, `fanuc`, `mach3`, `mach4`, `centroid`) — dodano wspólną funkcję `should_start_spindle(op, tool)` blokującą uruchomienie wrzeciona `M3`/`M4` dla narzędzia `DiamondDrag` oraz strategii `Diamond Drag` i `Laser Cut / Engrave` nawet przy `spindle_speed > 0`. Dodano test `all_seven_posts_never_start_spindle_for_diamond_drag_or_laser`.
  3. `openmill-core/src/strategies/decorative_extra.rs` (`Moulding`) — dodano brakujące `tp.finish_pass(pass_start)` + asercję w teście.
  4. `openmill-core/src/strategies/sketch_drag.rs` (`DiamondDragEngrave`) — dodano `tp.finish_pass(pass_start)` (w tym przy podnoszeniu w ostrych narożnikach) oraz `cancellation::checkpoint()` + test `diamond_drag_records_passes_across_corner_lifts_and_honors_cancellation`.

**Audyt #1 — audyt testów i poprawki (23.12.2026):**
- `cargo test --workspace --locked`: **685 zaliczonych, 0 błędów, 21 pominiętych** (20/20 testów ignorowanych uruchomiono jawnie + 1 ignorowany doc-test w `traits.rs`).
- Testy sprzętowe GPU (Vulkan): **8/8 zaliczonych**.
- Testy STEP/OCP: `step_import` **9/9**, `step_timeout_reaps_adapter_before_retry` **1/1**, UI `step_import_preserves_old_model_and_cam_until_success` **1/1**, `step_bundle_roundtrip_preserves_source` **1/1**, `scripts/test_step_adapter.py` **1/1**.
- Kompilator i liny: `rustc` **0 ostrzeżeń**, `clippy` (`correctness`/`suspicious`) **0 ostrzeżeń**.
- Paczka przenośna (`scripts/package-windows.ps1 -SkipBuild -AuditOnly`, PowerShell 5.1): **Verified 73 files in 15 099 652 bytes**.
- Test GUI smoke (Release, izolowane `APPDATA`): rozeta `passed=True`, `1743` ścieżki, `15 489` pkt, `100%`, `7/7` postów. `check_floor.py` na płaskim dnie: `804 730` próbek GPU, maks. resztka `0.012432 mm`.
- Naprawione błędy z audytu:
  1. `scripts/package-windows.ps1` — brakujące `Add-Type -AssemblyName System.IO.Compression` na Windows PowerShell 5.1.
  2. `openmill-ui/src/viewport.rs` — wyrównanie rysowanej ścieżki CAM do indeksu punktu przy wielu ścieżkach i postojach `MoveType::Dwell` (`toolpath_draw_vertex_count`, test regresji + korekta zaokrąglania `f32` `+ 1e-6`).
  3. `openmill-ui/src/app/mod.rs` — `step_sim_move` korzysta z `sim_progress`, aby klikanie `◀`/`▶` podczas doganiania GPU nie cofało celu.
  4. `openmill-post/src/streamer.rs` — `canonical_g_word` zachowuje `G0`/`G00` → `"G0"`, odrzuca błędne/nienumeryczne słowa `G` i normalizuje `expected_offset` (`G054` ↔ `G54`, `G59.10` ↔ `G59.1`).
  5. `scripts/smoke-test.ps1` — izolacja `APPDATA` procesu testowego do podkatalogu raportu.
  *(Dodatkowo włączono do commitu wcześniejsze 10 niezatwierdzonych plików po audycie: m.in. atomowość `shared_library.rs`, `checkpoint()` w `outline_vcarve.rs`, twardą walidację `machine_sweep.rs`, opcję `limit_to_stock_xy` i brak bocznego cięcia dla odcinków pionowych w `leads.rs`, sprawdzanie `is_cutting()` dla `LeadOut` w `verify.rs`, kompaktowe parsowanie bloków i blokadę wznowienia po `ALARM` w `streamer.rs` oraz `package-windows.ps1 -AuditOnly`.)*

**Naprawa symulacji „ruch po ruchu”, pełne testy funkcjonalne i publikacja open-source (21–22.12.2026):**
- `cargo test --workspace --locked`: **674 zaliczonych, 0 błędów, 21 pominiętych** (+3 nowe testy regresji symulacji i kolejności gałęzi `Outline V-Carve`).
- Testy sprzętowe GPU (Vulkan): **8/8 zaliczonych**.
- Testy STEP/OCP (`step_import`): **9/9 zaliczonych**; `step_bundle_roundtrip_preserves_source`: **1/1**; `scripts/test_step_adapter.py`: **1/1**.
- Release offline (`target\release\openmill.exe`, 43 964 417 B, `22.12.2026 00:11:10`).
- Testy natywne GUI (izolowane `APPDATA`):
  - `examples/rosette-vcarve/demo.omp`: `passed=True`, 1743 ścieżki, 15 489 pkt, symulacja 100%, 7/7 postów (`G0 moves=3486`, `G0 dist=10788.43 mm`, `G1 moves=12003`, `G1 dist=11927.27 mm`).
  - `examples/projected-vcarve/demo.omp`: `passed=True`, 158 ścieżek, 2828 pkt, symulacja 40%, 7/7 postów.
  - `examples/flat-bottom-vcarve/demo.omp`: `passed=True`, 72 ścieżki, 2784 pkt, symulacja 100%, 7/7 postów.
- **Poprawka symulacji**: w `openmill-core/src/strategies/outline_vcarve.rs` dodano `order_medial_chains_nearest_neighbor` (grupowanie po liczbie przejść + zachłanne porządkowanie najbliższego sąsiada zamiast surowej kolejności sweep-line z `boostvoronoi`). W `openmill-ui/src/app/mod.rs` i `openmill-ui/src/app/panels.rs` zsynchronizowano pozycję narzędzia, rysowanie ścieżki, podświetlanie G-Code, kąty osi obrotowych i licznik procentów z rzeczywistym kursorem wyfrezowanych wokseli (`displayed_sim_progress()`), dodano blokadę wyprzedzania GPU (`replay_caught_up`), adaptacyjny krok `step_playback_frame`, wyświetlanie frezu w trakcie skrawania (`carving_active`), przyciski krokowe `◀`/`▶` (`step_sim_move`) oraz zakres prędkości `0.1..=20.0`.
- **Open-source**: repozytorium publiczne pod licencją niekomercyjną `PolyForm Noncommercial License 1.0.0` (`LICENSE`), duży disclaimer WIP w `README.md`, wyczyszczone `.gitignore` i usunięte lokalne ścieżki prywatne.

**Wcześniejsze etapy — Fazy 1–4 ukończone i zweryfikowane (21.12.2026): `cargo test --workspace --locked` = 671 zaliczonych, 0 błędów, 21 pominiętych (+32 nowe testy wobec 639).** Wdrożono rdzeń oraz integrację UI dla **E4.2**, **E5.2**, **E5.5**, **E9.1–E9.2**, **E10.1–E10.2/E10.4**, **E11.1–E11.3**, **E12.1/E12.3/E12.4**, **E13.2**, **E14.2**, **E15A.1**, **E15B.1** i **E15F.1**. Nie uruchamiaj całej macierzy po każdej zmianie.

## Gdzie pracować

Katalog roboczy Windows to `<katalog-projektu>` (katalog główny repozytorium). W tym miejscu są Cargo.toml, kod, przykłady i lokalne narzędzia. Na początku nowej rozmowy sprawdź stan bieżących plików.

[AUDYT_FUNKCJI_PL.md](AUDYT_FUNKCJI_PL.md) to główny rejestr 74 pozycji E0–E15 i jednej pozycji UI. Zawiera też źródła porównawcze, strategie oraz scenariusze T01–T06. Czytaj wybrane wiersze. Etykieta „Kod” wskazuje miejsce implementacji. „GUI” lub „Test” potwierdza opisany scenariusz, nie cały dział. Historyczne logi i STATUS_REALIZACJI_PL.md mogą być starsze. Wymagania są w [specyfikacji](SPECYFIKACJA_PL.md) i [planie](PLAN_REALIZACJI_PL.md).

Program roboczy to `target\release\openmill.exe`. `Start-OpenMill.bat` kompiluje i uruchamia Release. Do odrębnych prób GUI ustaw `APPDATA` tylko w procesie testowym na katalog `target\audit\cad-e8\AppData`. W profilu użytkownika jest starszy autozapis, zachowaj go i okna użytkownika.

## E7.4 rozwiązane · odtwarzanie regresji

Na `curved_surface.step` odtworzono `CellBudget` po 500 komórkach bez prób pozycji. Łatka miała Y od 2,499999999999998 do 32,5 mm. Obie długie krawędzie nie dawały dokładnego podziału dyadycznego, a po dzieleniu krótkiej krawędzi środki nadal miały Y = 12,5 mm poza obrysem Y = 10–12. Głębokość w tych punktach była zerowa. W X 19,37 Y 10,73 pomiar z przejazdów wskazywał ok. 0,13984 mm.

[Kontrola pokrycia](../openmill-core/src/surface/coverage.rs) przy płytkim środku sprawdza dodatkowo do 9 punktów przecięcia ramek łatki i wzoru. Dokładne predykaty potwierdzają wnętrze trójkąta i przedział Z. Budżet dowodu jest wspólny dla wszystkich punktów. Próbki służą wyłącznie do odrzucenia. Akceptacja wymaga nadal dowodu dla całej łatki. Test STEP zwrócił dla X 19,188560 Y 11,0 dolną granicę 0,102124 mm po jednej komórce. Niezależne próbkowanie V90 z zapasem na odległość między próbkami dało 0,153286–0,153433 mm. Zachowano próg 0,1 mm, sprawdzenie podcięcia oraz zatrzymanie po 2 lokalnych i 3 globalnych punktach V60. Regresje przeszły w komplecie, STEP 9/9 i OMP ze STEP 1/1, rdzeń `surface::` oraz `toolpath::projection` 120/120, UI `generate::tests::` 19/19. Bez nowych plików w `target/audit`.

PowerShell 7 z otwartym katalogiem użytkownika. Pierwszą linię można pominąć we właściwym katalogu projektu.

```powershell
Set-Location -LiteralPath '<katalog-projektu>'
$env:CARGO_HOME = Join-Path (Get-Location) '.local\cargo'
$env:RUSTUP_HOME = Join-Path (Get-Location) '.local\rustup'
$env:CARGO_NET_OFFLINE = 'true'
$env:OPENMILL_PYTHON = (Resolve-Path .\.venv-step\Scripts\python.exe).Path
$cargo = Join-Path $env:CARGO_HOME 'bin\cargo.exe'
& $cargo test --locked -p openmill-core --test step_import step_curved_model_generates_cutter_checked_outline_candidates -- --ignored --exact --nocapture
```

Po zmianach w kontroli pokrycia sprawdź też regresje powierzchni i CAM. Na Windows równoległe przebudowanie uruchomionego pliku testowego UI może skończyć się błędem linkera.


```powershell
& $cargo test --locked -p openmill-core --test step_import -- --ignored --test-threads=2
& $cargo test --locked -p openmill-core --lib -- surface:: toolpath::projection --test-threads=3
& $cargo test --locked -p openmill-ui generate::tests::
& $cargo test --locked -p openmill-ui bundle::tests::step_bundle_roundtrip_preserves_source -- --ignored
& $cargo test --locked -p openmill-core --lib geometry2d::
& $cargo test --locked -p openmill-ui app::design::
& $cargo build --locked --release -p openmill-ui
```

## Co potwierdzono

| Zakres | Wynik i ograniczenia |
|---|---|
| UI, E6 | Trzy poziomy interfejsu. Trasowanie PNG/JPEG/BMP z podglądem, kontury i źródło OMP. Cztery strategie bitmapowe. [Rozeta](../examples/rosette-vcarve/demo.omp) ma łuki, detale i symulację 100%. Porównanie jakości z Aspire pozostaje oceną wizualną. |
| E6.5–6.6 | [Częściowe płaskie dno](../examples/flat-bottom-vcarve/partial.omp) po zgodzie na pominięcia. T8 Ø0,6 mm wybiera dostępne dno, T3 V90 z końcówką Ø0,4 mm wykańcza. Maksimum z 154 526 próbek GPU wyniosło 0,015872 mm przy limicie 0,02 mm. Pominięto 0,042459 mm² dna oraz 1,029376 mm² przy powierzchni. CAM rozróżnia kolory frezów, filtr i dojazdy. |
| E7 | Wybór powierzchni, kolejność operacji i opcjonalne wykończenie V90 → V75 na importowanej zamkniętej bryle przy +Z. [Próby](../examples/bitmap-strategies/README.md) dały maksima po wykończeniu 0,0845 mm na pochyłości, 0,0849 mm na kopule, 0,0814 mm na walcu. Limit 0,1 mm obejmuje zapas próbkowania poniżej 0,0089 mm. Ponowna kontrola po zaokrągleniu NC. Częściowy obrys rzutowany pozostaje zablokowany. |
| E0, E5, E13 | Wybrane testy historii, kierunku, obcinania Z, profilu, kieszeni, cykli, posuwów, osi, kolizji, odchyłek i eksportów do siedmiu postprocesorów. Brak odbioru na maszynie. |
| E8.1–2 | Łączenie, R5, szyk grupy i miarka z poprzedniego etapu. Dodano prowadnice, trwałe wymiary, blokadę tworzenia geometrii na zablokowanej lub ukrytej warstwie i edycję oryginalnych łuków oraz krzywych Béziera. Zmieniono odczyt JSON na `float_roundtrip`. Poprzednio powrót z historii zmieniał ostatnią cyfrę cosinusa 90°, przez co Ponów wykrywało pozorną edycję i czyściło stos. |

## Ostatnie dowody i dalsza kolejność

- Po E8.4 `cargo test --workspace --locked` dało 608 zaliczonych, 0 błędów, 19 pominiętych. Zestaw domyślny pomija m.in. STEP i testy GPU. Osobno w starszej wersji przeszło 8 GPU. Historyczne logi `target/audit/handoff-step*.log` dotyczą stanu sprzed poprawki E7.4. Nie sumuj liczb z różnych przebiegów.
- Cztery ostatnie serie GUI obejmują 32 przypadki, 21 symulacji na 100%, 11 oczekiwanych odmów oraz 147 sprawdzeń NC. W katalogu audytu zachowano raporty `partial-cad81`, `rest-final-ui`, `sequence-cad81`, `selection-measure`. Pełne dane można odtworzyć odpowiednio przez [angle_matrix.py](../examples/flat-bottom-vcarve/angle_matrix.py) z `--partial`, [check_rest.py](../examples/bitmap-strategies/check_rest.py), [check_sequence.py](../examples/bitmap-strategies/check_sequence.py) i [check_outline.py](../examples/bitmap-strategies/check_outline.py) z `--select`. Podaj nowy katalog wyjściowy i `--run target/release/openmill.exe`. Nie uruchamiaj wszystkich bez potrzeby.
- **Próba E8** w Windows na `target/audit/cad-e8/arc.omp` i zapisanym z GUI `cad-checked.omp`. Pomiar ukośny 3 × 4 mm = 5 mm, kąt 53,13°. Drugi pomiar 25,4 mm zapisany jako 1 cal. Po zablokowaniu pierwszej warstwy utworzono drugą i narysowano odcinek od przecięcia prowadnic (15, 8) do punktu okręgu (12, 12). Cofnięcie i ponowienie Ctrl+Z/Y, zapis i ponowne otwarcie w innej instancji poprawne. Niezależnie porównano segmenty, prowadnice i wymiar w `job.json`. Alt sprawdzony przez zdarzenia myszy w egui. W Windows szybki ruch myszy, jedno cofnięcie i ponowienie zmieniły koniec półokręgu na obróconym obiekcie. W `cad-drag.omp` niezależnie przeliczono parametry łuku i macierz. Początek (28,4 mm, 4 mm) bez zmiany, koniec (24,693559 mm, 8 mm) na prowadnicy, rewizja 1. W menu węzła doszło rozcięcie, zmiana początku, trzy domknięcia, konwersje i ustawianie stycznych. Kontrola rysunku wskazuje pierwsze przecięcie przed wypełnieniem. Testy węzłów i obszarów 10/10, zdarzeń płótna, przyciągania, miarki i OMP 10/10. Po włączeniu dokładnego odczytu JSON powtórzono STEP 9/9 i OMP z modelem 1/1.
- **Nowe narzędzia E8.2** w panelu Projekt 2D. Trasowanie ma sekcję „Edytuj obraz i kadr” i podkład. Podaj zamknięty wektor widocznej warstwy w menu kadrowania. Zachowywany jest kształt w chwili wyboru, w jednostkach szerokości obrazu. Przeszło 11 testów trasowania. „Deformacja obwiednią” przy zaznaczeniu tworzy kopie o osobnych identyfikatorach. Testy rdzenia 2/2. Figury, punkty X/Y i szkic są w Rysunku wektorowym. Łącznie 15/15 dla filtrów `app::design:: drawing_aids_survive traced_vector_sources` w UI. Potem dodano schowek w obrębie projektu, ochronę używanych konturów, kopiowanie i przenoszenie między warstwami, przycinanie maską, wydłużanie, teksturę, ostre offsety i wybór ramką. Przeszły wąskie testy obszarów i przycinania 9/9, schowka oraz zaznaczenia ramką. Przy przycinaniu kliknięciem wybierz najpierw obiekt do modyfikacji i dodaj Ctrl+klik obiekty tnące. Wynik przycinania jest polilinią. „Grupuj” łączy wybór obiektów bez zmiany ich identyfikatorów. „Przekształć zaznaczenie” skaluje, obraca i przesuwa w jednym kroku cofania. Po tych zmianach 21/21 testów UI i OMP oraz 4/4 testów przycinania w rdzeniu. Ograniczenia i pozostałe próby w E8.1 i E8.2 rejestru.
- **E8.3**. W projekcie bez zaznaczenia jest już dostępny panel „Tekst i fonty”. Naprawiono powielanie ID dla takich samych napisów. Fonty TTF/OTF korzystają z lokalnego ttf-parser 0.25.1, SHX z dotychczasowego importera. OMP zawiera geometrię użytych znaków, metryki i zastosowane pary kern, bez pliku źródłowego fontu. W próbie z Arial „AV Żółć” po zwolnieniu aplikacji i ponownym otwarciu paczki otrzymano identyczne ścieżki, zmiana na „VA” działa, brakujące „X” wymaga ponownego wczytania fontu. Sprawdź `geometry2d::typeset::`, `import::fonts::` oraz `app::design::lettering::`.
- **E8.4**. Panel „Tabliczki i arkusze” przyjmuje dane wklejone lub CSV/TSV UTF-8. Nagłówek `nazwa` i wzór `{nr} - {nazwa}` wystarczą do powtórki. „Sprawdź dane” liczy pojemność i pokazuje przykłady, a „Utwórz serię” buduje komplet i wybiera pierwszy arkusz. Testy `production::plates::` oraz `app::design::plates::` sprawdzają wymiary, błędne dane, arkusze, bibliotekę OMP i plik .omplate.
- **E8.5**. W menu Eksport → Rysunek 2D w mm można wybrać SVG, DXF, PNG i HTML do wydruku. Próby `geometry2d::export::` 3/3 oraz `--test vector_import` 4/4. Sprawdzono skalę SVG, współrzędne DXF, odstęp 300 px dla 25,4 mm przy 300 dpi i stronę HTML w mm. Bez wysłania dokumentu do drukarki. Testy UI 79 zaliczonych, 9 pominiętych, osobno OMP ze STEP 1/1. Zbudowano Release offline.
- **E0–E1**. Sprawdzono wspólne OMP, małe posuwy, zegar NC, utratę rewizji, cofanie suwaka, migrację, G55, diagnostykę i odzyskiwanie. E1.5 obejmuje odrzucenie wyniku po zmianie geometrii i późnym anulowaniu oraz przerwanie podczas obliczania resztek. Po E1 przeszło 626 testów workspace.
- **E2**. Import v1 uwzględnia maszynę, materiał i użyte numery T. Zmiany wczytanych narzędzi zapisuj w OMP lub przez Export v1. Sprawdź ręcznie edytor, szczególnie istniejące definicje Dovetail. Naprawiono Lollipop i Dovetail na CPU i GPU, a także położenie oprawki w widoku 3D. Po E2 przeszło 633 testy workspace i osobno 8/8 GPU na Intel Iris Xe.
- **E3**. STEP w Windows ma limit procesu 2 GiB. Osobno uruchomione testy importu 9/9, rdzenia `import::step::` z `--include-ignored` 6/6 i w UI `step_ -- --ignored` 2/2. Sprawdź ręcznie Shift + klik w Cechach 3D. Indeks ścian dotyczy jednej rewizji. Pełne drzewo, B-rep i naprawy są otwarte. 3MF 5/5, w tym złożenie w calach i odbicie. Bez odwołań do zewnętrznych części.
- **Stan po Fazach 1–4 (21.12.2026)**. `cargo test --workspace --locked` dało **671 zaliczonych, 0 błędów, 21 pominiętych** (+32 nowe testy wobec 639). Release offline zbudowano `21.12.2026 23:26:18` (`target\release\openmill.exe`, 43 945 230 B). `target/audit` bez zmian: 330 667 837 B (315,35 MiB). Szczegóły Fazy 4:
  - **E12.3**: [production.rs](../openmill-core/src/production.rs) — `tile_toolpath` zapisuje `machining_passes`, dodano `merge_and_optimize_toolpaths` (warstwy Z z góry w dół + zachłanne skracanie przejazdów szybkich XY).
  - **E12.4**: [cabinet.rs](../openmill-core/src/cabinet.rs) — naprawiono `plan_drill_bank`, aby nie łączył otworów o różnej średnicy (np. Ø5 i Ø35 mm) w jednym skoku głowicy System 32; dodano walidację i `finish_pass`.
  - **E13.2**: [joint_path.rs](../openmill-core/src/kinematics/joint_path.rs) — dodano `check_joint_dynamics` (`JointDynamicsLimits`, `JointDynamicsReport`, `JointDynamicsViolation`) wykrywający przekroczenia prędkości/przyspieszeń i gwałtowne obroty osi C przy osobliwości A ≈ 0°.
  - **E15A.1**: [laser.rs](../openmill-core/src/strategies/laser.rs) — blokada przypalenia krawędzi w `FillHatch` (`M3` wymaga `overscan_mm >= 0,5 mm`), `linear_energy_density_s_min_per_mm` oraz grawerowanie bitmapowe `LaserStrategy::generate_raster_image`.
  - **E15B.1**: [commands.rs](../openmill-core/src/commands.rs) — dodano `ApplyReliefTransform` (`Draft` / `Offset` / `Smooth`) oraz `ImportCabinetCsv`.
- **Stan po Fazach 1–3 (21.12.2026)** — szczegóły wcześniejszych zmian:
  - **UI (E10.1–E10.4, E11.1–E11.2, E5.2)**: podpięto `Chamfer 2D`, `Quick Engrave` i `Profile Inlay` do [mod.rs](../openmill-ui/src/app/mod.rs), [sidebar.rs](../openmill-ui/src/app/sidebar.rs), [strategy_params.rs](../openmill-ui/src/app/strategy_params.rs) i [generate.rs](../openmill-ui/src/generate.rs) (test `dispatches_chamfer_quick_engrave_and_profile_inlay_strategies`, 20/20). Dodano kontrolkę `ramp_length_mm` w `2D Pocket`, edytor punktów `(H, R)` oraz „Importuj profil z wektora 2D” dla `FormTool` w [tabs.rs](../openmill-ui/src/app/tabs.rs), a w [design.rs](../openmill-ui/src/app/design.rs) przyciski `Model 3D → Relief (BakedGrid)`, `Draft 30°`, `Offset +0.5 mm` i `Smooth`.
  - **E14.2**: [uv_map.rs](../openmill-core/src/toolpath/uv_map.rs) (`max_segment_mm`, walidacja, limit `MAX_UV_POINTS`, anulowanie, zachowanie `machining_passes`) oraz [surface_map.rs](../openmill-core/src/toolpath/surface_map.rs) (`MAX_WRAP_POINTS`, anulowanie, mapowanie `machining_passes`). Testy 7/7.
  - **E15F.1**: [streamer.rs](../openmill-post/src/streamer.rs) (`StreamState::Disconnected`, `last_acked_line()`, `verify_work_offset()`, blokada wznowienia do `soft_reset()`). Testy 3/3.
- **Stan po Fazach 1 i 2 (21.12.2026)** — szczegóły wcześniejszych zmian:
  - **E4.2**: test `narrow_slot_between_two_contours_keeps_distinct_inside_and_clean_outside`.
  - **E5.2**: [leads.rs](../openmill-core/src/toolpath/leads.rs) — przebieg O(N), `MAX_LEAD_POINTS = 2 000 000`, `max_chord_error_mm`, kontrola płaszczyzny bezpieczeństwa, `apply_leads_within_bounds` i zachowanie `machining_passes`; UI ([sidebar.rs](../openmill-ui/src/app/sidebar.rs)); [profile_2d.rs](../openmill-core/src/strategies/profile_2d.rs) — rampa omija mostki, otwory przed obrysem; [pocket_2d.rs](../openmill-core/src/strategies/pocket_2d.rs) — opcjonalne rampowanie `ramp_length_mm`.
  - **E5.5 / E13.2**: `MachineMount::SpindleHead` oraz `check_workpiece` w [machine_geometry.rs](../openmill-core/src/machine_geometry.rs), [assembly.rs](../openmill-core/src/surface/assembly.rs), [machine_sweep.rs](../openmill-core/src/surface/machine_sweep.rs), [motion_check.rs](../openmill-post/src/motion_check.rs) i UI. `finish_pass` dodano we wszystkich pozostałych strategiach.
  - **E9.1–E9.2**: `ReliefSource::BakedGrid` w [relief.rs](../openmill-core/src/relief.rs) i deterministyczny round-trip JSON.
  - **E10.1–E10.2 / E10.4**: `Chamfer2D`, `QuickEngrave` (z wyłączonym wrzecionem dla `DiamondDrag`) i `ProfileInlay` (otwarcie morfologiczne `-r/+r` + luz pasowania) w [decorative.rs](../openmill-core/src/strategies/decorative.rs), `ToolShape::form_tool_from_polyline` w [tool.rs](../openmill-core/src/tool.rs).
  - **E11.1–E11.3**: `two_rail_sweep_multi`, `extrude_and_weave`, `turn_spin_profile`, `offset_heightfield`, `apply_draft_angle`, `clip_heightfield_to_region` i `cancellation::checkpoint()` w [relief_ops.rs](../openmill-core/src/relief_ops.rs).
  - **E12.1**: nesting małych części wewnątrz otworów większych detali w [production.rs](../openmill-core/src/production.rs).
- **Następnie**: interaktywny odbiór nowych paneli GUI w Windows (`Chamfer 2D`, `Quick Engrave`, `Profile Inlay`, `FormTool` import, `BakedGrid`/Draft/Offset/Smooth), podpięcie `check_joint_dynamics` / `merge_and_optimize_toolpaths` / `LaserStrategy::generate_raster_image` do UI, audyt `E15C–E15E` (biblioteki współdzielone, dystrybucja Windows) oraz odbiory na fizycznych maszynach.

## Ograniczanie zajętości dysku

20.12 usunięto 1074 odtwarzalne pliki o łącznym rozmiarze 24 975 909 008 bajtów. Katalog `target/audit` zmalał z 23,63 GiB do około 380 MiB. Po kontroli raportu rozetki i podglądzie skryptu usunięto jeszcze trzy PPM (68 040 051 B), pozostawiając około 315 MiB. Pozostałe `target/debug` i `target/release` przyspieszają kolejne przebudowy. Pełny pomiar rozmiaru katalogu wystarczy przed i po dużym etapie.

- Jeden mały przypadek na zmianę. Przy poprawkach logiki preferuj test w pamięci. Zrzuty, eksport STL i mapy głębokości tylko do sprawdzenia konkretnego efektu. Weryfikuj przed sprzątaniem. Zachowuj mały raport, wskazanie polecenia i ewentualnie wybrany PNG. Nadpisuj własny bieżący log. Aktualizuj ten dokument i rejestr zamiast dopisywać kolejne dzienniki.
- [clean-audit.ps1](../scripts/clean-audit.ps1) domyślnie pokazuje plan dla wyników starszych niż 24 h. Uruchom `./scripts/clean-audit.ps1`, sprawdź podsumowanie, potem `./scripts/clean-audit.ps1 -Apply`. Parametr `-OlderThanHours 1` skraca okres do godziny. Nie sprzątaj podczas zapisu lub sprawdzania wyników. Plik `.keep` w katalogu wyłącza jego poddrzewo.
- Skrypt dotyczy tylko rozpoznanych danych testowych w `target/audit`. Zachowuje projekty, kod, raporty, NC, PNG, AppData, folder aktywnego OpenMill oraz `pass-direction-gui`, z którego korzysta lokalny skrypt. Po usunięciu surowych danych testy czytające PPM, STL lub F32 wymagają nowego przebiegu. Nie kasuj środowisk, ZIP, przykładów, dokumentacji ani danych użytkownika.
