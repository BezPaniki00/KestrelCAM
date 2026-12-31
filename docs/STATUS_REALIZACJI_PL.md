# KestrelCAM (OpenMill) — stan realizacji

1 stycznia 2027. Dokument opisuje **wdrożony kod i wyniki sprawdzeń**. Pełny zakres docelowy jest w [planie E0–E15](PLAN_REALIZACJI_PL.md); katalog Aspire opisuje wymagania, nie stan gotowości OpenMill.

Najnowszy pełny przebieg weryfikacyjny (2027-01-01) zaliczył **832 sprawdzenia automatyczne (0 błędów)** — **810** testów workspace (`openmill-core`: 535 unit + 8 `aspire_parity_tests` + 1 `bitmap_arcs` + 4 `outline_vcarve_acceptance` + 4 `vector_import` + 1 doc = **553**; `openmill-post`: 53 unit + 55 E2E = **108**; `openmill-sim`: **6**; `openmill-ui`: **143**; 30 pominiętych w przebiegu domyślnym), **11/11** testów integracyjnych STEP/Open CASCADE (`step_import --ignored`), **10/10** testów sprzętowych GPU na **Intel(R) Iris(R) Xe Graphics / Vulkan** (13 profili narzędzi w tym `DiamondDrag` i `FormTool`) oraz **1/1** test adaptera Python (`scripts/test_step_adapter.py`), przy **0 ostrzeżeniach** `cargo check` i `clippy (correctness/suspicious)`, udanej kompilacji Release `openmill-ui`, pozytywnej weryfikacji paczki `scripts/package-windows.ps1 -SkipBuild -AuditOnly` (**74 pliki / 15 845 207 B**) oraz testach dymnych natywnego binarium Release (`rosette-vcarve` i `projected-vcarve`, **7/7** postprocesorów, `passed=true`). Wdrożono **Kreator startowy Workflow**, **gruntowną odnowę graficzną UI** (m.in. pionowe paski kategorii `tier_bar` w stylu PrusaSlicer i wektorowe ikony bez glifów `□`), **parytet reliefów i strategii dekoracyjnych Vectric Aspire 12** (32 strategie: `Standard` 24 / `Zaawansowany` 26 / `Ekspert` 32, optymalizacja NN w `Rest Machining` −77,4% wycofań, obsługa półfabrykatu bez modelu 3D — zob. [AUDYT_POROWNAWCZY_ASPIRE_PL.md](AUDYT_POROWNAWCZY_ASPIRE_PL.md)) oraz wszystkie programowe założenia **E0–E15**. Próby na fizycznych maszynach CNC/laserach (`air-cut`), usługi współdzielonej biblioteki w chmurze, natywne instalatory Linux/macOS oraz zamknięte formaty własnościowe CRV3D/V3M pozostają poza zakresem kodu repozytorium.

## Wdrożone zmiany E0

- Odwracanie bloków cięcia przebudowuje podejścia i wycofania. Posuw przypisany do segmentu pozostaje przypisany do tego segmentu po odwróceniu.
- Ograniczenia Z przycinają segmenty w punktach przecięcia z granicami. Wycięte fragmenty rozdzielają bloki, więc nie powstaje ruch tnący przez pominięty obszar.
- Spring pass ma własne podejście i wycofanie oraz zachowuje zmniejszony posuw podczas eksportu i symulacji.
- Wejścia i wyjścia rampą/łukiem mają dopasowane przejazdy. Poprawiono również kierunek łuku wyjściowego.
- Przebudowa połączeń wymaga stałej osi narzędzia. Niewspierana zmiana osi zwraca błąd i nie zmienia ścieżki częściowo.
- Błędne typy parametrów są zgłaszane. Brakujące pola starszych projektów uzupełniają rzeczywiste wartości domyślne, również wewnątrz zagnieżdżonych ustawień.
- Naddatek operacji ma pierwszeństwo przed duplikatem w parametrach strategii. Posuwy operacji są rozwiązywane przed transformacjami; postprocesor nie nadpisuje ich ponownie.
- Undo/redo odtwarza model, pozycję i półfabrykat oraz ponownie ładuje dane GPU. Kolejne importy spod tej samej ścieżki zachowują oddzielne rewizje źródła.
- Sześć postprocesorów odrzuca niefinitywne współrzędne, niepoprawną oś i nieprawidłowe posuwy. Eksport w calach przelicza XYZ oraz posuw G94 z wewnętrznych mm.
- Standardowy GRBL emituje XYZ i odrzuca ścieżki wymagające osi obrotowych. Zgodność zakresu osi sprawdzono z [dokumentacją GRBL](https://github.com/gnea/grbl/wiki).
- Eksport prototypowego gwintowania gwintownikiem jest zablokowany: dotychczasowy przebieg nie zapewniał odwrócenia wrzeciona i zsynchronizowanego wycofania. Nie wolno traktować zwykłego G1/G0 jako gotowego cyklu gwintowania.
- Symulacja GPU usuwa materiał również wewnątrz docelowego modelu. SDF nie maskuje już zbyt głębokiego cięcia. Dla nieruchomego frezu GPU korzysta z dokładnego profilu osiowego zamiast stosu kul.
- Cargo.lock jest utrzymywany; skrypty budowania i testowania korzystają z `--locked`.

## Wdrożona podstawa E1

- `ProjectDocument` zachowuje zgodność z API `Job`; dokument ma wersję schematu, identyfikator projektu, identyfikatory operacji oraz rewizje źródła modelu.
- Starszy JSON otrzymuje brakujące identyfikatory i pola. Nieznana przyszła wersja schematu jest odrzucana.
- `AssetStore` przechowuje niezmienne bitmapy współdzielone przez `Arc`. Operacje wskazują je przez `image_asset_id`; stara bitmapa osadzona w parametrach jest migrowana podczas otwierania projektu.
- Historia oraz znaczniki aktualności generacji zapisują stan z odwołaniami, bez pikseli. Zmiana odwołania do obrazu unieważnia wynik. Obie rewizje obrazu pozostają dostępne dla undo/redo.
- Test obrazu 512×512 użytego w dwóch operacjach sprawdza snapshot poniżej 16 kB i współdzielenie tego samego źródła w pamięci.
- OMP v2 zapisuje wspólny obraz raz w `assets/`, a źródło STEP/STL/3MF wewnątrz archiwum. Otwieranie OMP v1 pozostaje obsługiwane.
- Odczyt zgłasza uszkodzony manifest, brakujące zasoby i nieznaną przyszłą wersję. Limit rozpakowanego archiwum wynosi 512 MiB, a pojedynczego wpisu 256 MiB.
- JSON, OMP i autosave korzystają z atomowego zastąpienia pliku po zakończeniu zapisu. Test błędu zapisu potwierdza zachowanie poprzedniego projektu.
- Autosave jest przenośnym OMP ze źródłem modelu. Zachowano odczyt starego `autosave.json`.
- Historia czeka na rzeczywistą przerwę w edycji suwaka. Edycja po undo tworzy nową gałąź i nie może zostać nadpisana przez redo.
- Półfabrykat `StockDef::MeshFile` (`StockShape::Mesh`) obsługuje rzeczywiste siatki STL/3MF z walidacją zamkniętej bryły (`ValidatedSolid::from_mesh`), zapisem w paczkach `.omp`, historią `ModelSources` oraz kolizjami `StockSweep`.

## Sprawdzenia

Polecenia uruchamiane w środowisku offline Windows PowerShell 5.1 z katalogu projektu (`.local\cargo`, `.local\rustup`, `CARGO_NET_OFFLINE=true`, `OPENMILL_PYTHON=.venv-step\Scripts\python.exe`):

```powershell
.local\cargo\bin\cargo.exe test --workspace --locked -- --quiet
.local\cargo\bin\cargo.exe test --locked -p openmill-core --test step_import -- --ignored --test-threads=1 --quiet
.local\cargo\bin\cargo.exe test --locked -p openmill-ui gpu_tests::gpu_ -- --ignored --test-threads=1 --quiet
.venv-step\Scripts\python.exe scripts/test_step_adapter.py
.local\cargo\bin\cargo.exe check --workspace --all-targets --locked
.local\cargo\bin\cargo.exe clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious
.local\cargo\bin\cargo.exe build --release --locked -p openmill-ui
.\scripts\package-windows.ps1 -SkipBuild -AuditOnly
```

Testy automatyczne obejmują rdzeń (`openmill-core`), wszystkie **7** postprocesorów (`openmill-post`: GRBL, FluidNC, LinuxCNC, Fanuc, Mach3, Mach4, Centroid), import STEP z Open CASCADE, symulację CPU/kinematyczną (`openmill-sim`), zapis/odczyt, odzyskiwanie, historię, testy headless `egui` UI oraz sprzętowe GPU Vulkan. Testy GPU i STEP są jawnymi bramkami `--ignored`; zwykły przebieg bez GPU przechodzi w trybie bezgłowym.

- Najnowszy przebieg (01.01.2027): **810** testów workspace (`0` błędów, `30` pominiętych), **11/11** STEP/OCP, **10/10** GPU Vulkan (**Intel Iris Xe**, 13 profili narzędzi w tym `DiamondDrag` i `FormTool`), **1/1** adapter Python, `cargo check` i `clippy (correctness/suspicious)` **0 ostrzeżeń**, kompilacja Release, weryfikacja paczki Windows (**74 pliki / 15 845 207 B**) i natywne testy dymne Release GUI (`rosette-vcarve` i `projected-vcarve`, **7/7** postprocesorów) **OK**.
- Sprawdzenie na fizycznej obrabiarce (`air-cut`): **niewykonane** (poza zakresem testów automatycznych w repozytorium).

Cargo.lock SHA-256 przy zamknięciu wcześniejszej partii E0/E1: `9D93157D461AB2E70E3980B75862EAE10569AB2D08E2168E7A14F3500D320BE7` (`Cargo.lock` pozostaje niezmodyfikowany i chroniony flagą `--locked`).

## Wdrożone zmiany E0–E15 oraz podział UI (R1–R4, 25 grudnia 2026)

- **E0.7 / E5.4 — łuki `G02`/`G03` (`xy_arcs`) na wszystkich 7 sterownikach (`openmill-post`, `tabs.rs`):** rozszerzono opcjonalne dopasowanie łuków płaskich XY (`arcs::compress_with_options`) na `Fanuc`, `Mach3`, `Mach4` i `Centroid` (obok `GRBL`, `FluidNC`, `LinuxCNC`), z obsługą dialektu `G91.1` (GRBL/FluidNC/LinuxCNC/Mach3/Mach4) oraz numeracji bloków `N` i pominięcia `G91.1` w `Fanuc`/`Centroid`. Przełącznik `Łuki XY G02/G03 (0.01 mm)` jest dostępny dla wszystkich 7 postprocesorów w zakładce Maszyny.
- **E1 / E2 — `ToolLibraryDocument::apply_to_job` i ograniczony cache LRU (`tool_library.rs`, `stock_cache.rs`, `tabs.rs`, `sidebar.rs`):**
  - Dodano `ToolLibraryDocument::apply_to_job` rozwiązujące numery `T` i dane skrawania `CuttingData` dla pary `(maszyna, materiał)` z bezpieczną aktualizacją `Operation::tool_id`, odrzucaniem konfliktów numerów `T` przed mutacją oraz zachowaniem lokalnych nadpisań `feed_rate`. W UI dodano sekcję `Dane skrawania (materiał × maszyna)` (chip load, `Vc`, krok Z/XY, przypisania `T`) oraz przycisk stosowania presetu do operacji.
  - Rozbudowano `StockMaskCache` do ograniczonego cache LRU (`MAX_ENTRIES = 4`, `MAX_CACHE_BYTES = 256 MiB`) z kontrolą rozmiaru pamięci i ewakuacją najrzadziej używanych wpisów.
- **E3.4 — leczenie geometrii STEP (`ShapeFix_Shape`), metadane CAD i ekstrakcja otworów (`step.rs`, `step_mesh.py`, `model.rs`, `sidebar.rs`):**
  - Dodano `StepImportOptions::heal_geometry` przekazywane jako opcjonalny 6. argument do `step_mesh.py` (pełna zgodność wsteczna z 5 argumentami i `scripts/test_step_adapter.py`).
  - Wzbogacono `StepFace` o analityczne właściwości CAD (`area_mm2`, `axis_or_normal`, `origin_mm`, `radius_mm`), a `WorkpieceModel` o `step_face_to_hole_feature` i `detect_step_holes` uwzględniające pełną transformację modelu (z odrzuceniem niejednorodnego skalowania promieniowego) oraz akcje w panelu `Drzewo STEP`.
- **E3.5 / E9.3 — rzeczywisty półfabrykat siatkowy `StockDef::MeshFile` (`job.rs`, `model.rs`, `stock_sweep.rs`, `bundle.rs`, `autosave.rs`, `model_sources.rs`, `viewport.rs`, `generate.rs`, `sidebar.rs`):**
  - Dodano `StockShape::Mesh { mesh: Arc<TriMesh> }`, `load_stock_mesh` / `load_stock_mesh_bytes` (STL/3MF z walidacją szczelności `ValidatedSolid::from_mesh`), obsługę w `StockSweep`, paczkowanie w archiwach `.omp` (`save_bundle_with_stock`), historię `ModelSources` (`remember_stock`/`restore_stock`), renderowanie bryły i obwiedni w 3D/GPU oraz przycisk `Siatka z pliku` z jawnym komunikatem błędu dla otwartych siatek.
- **E5 / E13 — rozwój strategii CAM i kinematyki kolizji `openmill-sim` (`collision.rs`, `pocket_clearing.rs`, `adaptive_clearing.rs`, `geodesic.rs`, `swarf_5axis.rs`):**
  - `CollisionChecker::check_toolpath` w `openmill-sim` stosuje rzeczywistą 5-osiową pozę kinematyczną z `TableTable::fk`, wykrywając kolizje pochylonej oprawki i narzędzia z detalem oraz elementami maszyny.
  - `PocketClearing` rozpoczyna wejścia `Ramp`/`Helical` od góry warstwy skrawania (`top_z`) i respektuje `wall_stock_mm`, `floor_stock_mm` oraz `break_through_mm`.
  - `AdaptiveClearing` respektuje `wall_stock_mm` (prześwit radialny wokół ścianek/występów) i ogranicza wycofania szybkie przez bezpieczne łączenie `stay-down` w warstwie.
  - `GeodesicParallel` wyznacza geodezyjne pole odległości na grafie siatki metodą Dijkstry (z orientacją normalnych powierzchni i kompensacją `wall_stock_mm`), zachowując fallback Z dla siatek zdegenerowanych.
  - `Swarf5Axis` uzupełnia skan radialny o wykrywanie klastrów ścianek bocznych (`extract_flank_cluster_rulings`), obejmując wewnętrzne kieszenie i podcięcia.
- **E11 / E1.6 / E6.5 w UI (`design.rs`, `file_actions.rs`, `contacts.rs`, `strategy_params.rs`, `tabs.rs`):**
  - Dodano przyciski `Podziel na warstwy Z` (`slice_heightfield_to_z_layers`) oraz wieloprofilowe `Przeciągnięcie po 2 szynach` (`two_rail_sweep_multi` dla `>= 3` zaznaczonych wektorów).
  - Przetłumaczono komunikaty weryfikacji, kolizji i wszystkie etykiety paneli na dwujęzyczne PL/EN (`tr(lang, pl, en)`).
- **R2 — podział widoczności `Standard` / `Zaawansowany` / `Ekspert` (`theme.rs`, `menu.rs`, `sidebar.rs`, `design.rs`, `tabs.rs`, `strategy_params.rs`):**
  - `UiMode::{Standard, Advanced, Expert}` rozdziela funkcje 3-osiowe + obróbkę dwustronną (`Standard`: 23 strategie), 4-osiowe symultaniczne i zaawansowane narzędzia produkcyjne (`Zaawansowany`: 25 strategii) oraz 5-osiowe i geometrię maszyny (`Ekspert`: 31 strategii).
  - Wyższe opcje i strategie są ukryte w niższym trybie, natomiast wczytane w projekcie istniejące operacje oraz nie-domyślne ustawienia z wyższej kategorii pozostają widoczne, edytowalne i wyraźnie oznaczone kolorowym znacznikiem kategorii.
- **R3 — kolory kategorii i czysta paleta przemysłowa (`theme.rs`, `viewport.rs`, `voxel_render.wgsl`, `marching_cubes.rs`, `fixtures.rs`, `gizmo.rs`, `viewcube.rs`, `deviation.rs`, `design.rs`):**
  - Wprowadzono oznaczenia kategorii: Szary `#8A929E` (**Standard**), Złoty `#FACC15` (**Zaawansowany**) i Pomarańczowy `#F97316` (**Ekspert**).
  - Usunięto wszystkie kolory miętowe, zielonkawe, turkusowe i fioletowe ze wszystkich plików `.rs` i `.wgsl` w `openmill-ui` (zweryfikowane testem statycznym `r3_tier_palette_and_full_crate_forbidden_color_audit`).
- **R4 — dwujęzyczne tooltipy PL/EN (`tooltips.rs`, `interaction_tests.rs`):**
  - Utworzono centralny rejestr `ALL_TIPS` obejmujący wszystkie 12 typów narzędzi (`ToolShape`), 31 strategii CAM, narzędzia 2D, ustawienia maszyny/konfiguracji i parametry operacji; etykiety i tooltipy reagują natychmiastowo na przełącznik `PL` / `EN` w nagłówku.

## Wcześniejsze wdrożenia bazowe E3, E5, E7–E15 (grudzień 2026)

- **E5 — 2D Profile (`Profile2D`) i 2D Pocket (`Pocket2D`):** profilowanie z mostkami i rampami, wybieranie kieszeni z wyspami (offsetowe/rastrowe) oraz weryfikacja dyskiem (`swept_disk_fits`).
- **E3 — nieblokujący import STEP i tolerancja teselacji:** `import_step_reader_cancellable`, `ModelImportTask` w tle z anulowaniem i kontrolą defleksji.
- **E7 — uszczelnienie `surface/`, budżet błędu (`ErrorBudget`) i kompensowana projekcja `Outline V-Carve` (`OutlineSurfaceProjection`):** spięcie `verify_error_budget` z weryfikacją i eksportem.
- **E8 — silnik CAD 2D:** odciążenia narożników (`Fillet`/`DogBone`/`TBone`), szyki, tekst jednoliniowy/obrysowy/na łuku, import czcionek TTF/SHX (`import/fonts.rs`), wielokolorowe trasowanie bitmap, dopasowanie krzywych Béziera i szablony/cliparty.
- **E9 / E11 — reliefy parametryczne i rzeźbienie 3D:** `ReliefDocument`, `ReliefRoughing` (`ZLevelOffset` / `SmartRaster` / `LegacyRaster`), `ReliefFinishing`, krzywoliniowe podłoża `ArchX`/`ArchY`/`Dome`, interaktywny pędzel 3D i rzadka historia delta (`ReliefDeltaHistory`).
- **E10 — strategie dekoracyjne i bity specjalne:** `Fluting`, `VCarveInlay`, `ProfileInlay`, `Chamfer2D`, `QuickEngrave`, `PrismCarving`, `Moulding`, `PhotoVCarve`, `DiamondDragEngrave` (bez wrzeciona) oraz `SketchCarve` i `FormTool` (w tym profile GPU i `Profile2D::OnLine`).
- **E12 — produkcja:** wieloarkuszowy nesting (z umieszczaniem w otworach), obróbka dwustronna z kołkami bazowymi, kafelkowanie i optymalizacja przejazdów, import meblarski CSV/JSON + System 32.
- **E13 / E14 — wieloosiowość i mapowanie UV:** dokładny sweep zmiennej osi 5-osiowej na GPU (`voxel.rs`), rzut po normalnych (`project_toolpath_normal`), wrap cylindryczny (`wrap_toolpath_cylinder`) oraz ogólne mapowanie UV (`map_toolpath_uv`).
- **E15A–E15F — rozszerzenia i dystrybucja:** proces laserowy (`LaserStrategy`, `RasterImage`), transakcyjne API skryptów JSON (`commands.rs`), pakiety bibliotek FNV-1a (`SharedLibraryPackage`), skrypt pakowania Windows (`package-windows.ps1`) oraz streamer GRBL/FluidNC (`GrblStreamer<T>`, `TcpBridgeTransport`).

## Podsumowanie etapów E0–E15

| Etap | Status |
|---|---|
| E0 | **Zrealizowane i zweryfikowane automatycznie.** Poprawki torów, budżetu czasu, symulacji GPU oraz opcjonalnych łuków `G02`/`G03` na wszystkich **7** postprocesorach. Odbiór na fizycznych maszynach CNC pozostaje poza zakresem repozytorium. |
| E1 | **Zrealizowane i zweryfikowane automatycznie.** `ProjectDocument`, `AssetStore`, przenośne `.omp`, autosave, kooperacyjne anulowanie, `MachiningSetup` (WCS), powiązanie z `ToolLibraryDocument::apply_to_job` oraz ograniczony cache LRU `StockMaskCache` (`4` wpisy / `256 MiB`). |
| E2 | **Zrealizowane i zweryfikowane automatycznie.** Wszystkie 12 kształtów narzędzi (w tym `TaperedBallNose`, `DiamondDrag`, `FormTool`), `HolderOrigin`, stabilne ID materiałów, `ToolLibraryDocument v1` oraz automatyczne rozwiązywanie `T` i `CuttingData` per maszyna/materiał w kodzie i UI. |
| E3 | **Zrealizowane i zweryfikowane automatycznie.** Nieblokujący import STEP z XCAF (nazwy i kolory sRGB), `ShapeFix_Shape` (`heal_geometry`), analityczne metadane ścian CAD i wykrywanie otworów po transformacji (`step_import` **11/11**), naprawa siatek 3D (`mesh_repair.rs`) oraz pełny półfabrykat `StockDef::MeshFile` (STL/3MF). |
| E4–E7 | **Zrealizowane i zweryfikowane automatycznie.** Geometria i edytor CAD 2D, import SVG/DXF, trasowanie jedno- i wielokolorowe z krzywymi Béziera, V-Carve 2D i kompensowane 3D (`OutlineSurfaceProjection`), `2D Profile`/`2D Pocket`, `ErrorBudget` oraz pełna kontrola kolizji i odchyłek. |
| E8–E12 | **Zrealizowane i zweryfikowane w rdzeniu, UI (R2/R3/R4) i testach E2E.** CAD 2D z TTF/SHX i clipartami, reliefy i rzeźbienie 3D wraz z podziałem na warstwy Z i wieloprofilowym `Two Rail Sweep`, strategie dekoracyjne E10 oraz produkcja E12 (nesting, flip/kołki, kafelkowanie, System 32). |
| E13–E15 | **Zrealizowane w kodzie i zweryfikowane automatycznie.** Kinematyka kolizji 5-osiowych w `openmill-sim`, ulepszone strategie (`AdaptiveClearing`, `PocketClearing`, `GeodesicParallel`, `Swarf5Axis`, `PencilTracing`), dokładny sweep 5-osiowy GPU, mapowanie po normalnych/walcu/UV, laser E15A, skrypty JSON E15B, pakiety FNV-1a E15C, paczkowanie Windows E15D oraz streamer E15F (`Loopback` / `TcpBridge`). |

Granice zakresu (poza kodem repozytorium): fizyczne próby `air-cut` na obrabiarkach CNC, laserach i rzeczywistych sterownikach sprzętowych, zewnętrzne usługi chmurowe bibliotek, natywne instalatory Linux/macOS oraz zamknięte formaty własnościowe CRV3D/V3M.
