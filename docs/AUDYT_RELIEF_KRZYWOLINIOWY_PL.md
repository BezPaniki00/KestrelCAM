# Audyt wydajnej obróbki zgrubnej reliefu, symulacji kumulatywnej i reliefu zakrzywionego (24.12.2026)

> [!CAUTION]
> **OSTRZEŻENIE BEZPIECZEŃSTWA CNC (`air-cut`)**
> Wygenerowane ścieżki i pliki G-code mają charakter eksperymentalny. **NIE uruchamiaj wygenerowanego NC na fizycznej maszynie CNC bez ręcznej weryfikacji zakresu Z, kolizji oprawki/mocowań oraz próby na sucho (`air-cut`).** Niniejszy audyt obejmuje testy automatyczne, geometrię, eksport NC i symulację GPU Vulkan — testy na fizycznych maszynach CNC pozostają otwarte.

## 1. Zakres wdrożenia

1. **Wydajna obróbka zgrubna reliefu (`openmill-core/src/strategies/relief_cam.rs`)**
   - `ReliefRoughingPattern::ZLevelOffset` (domyślny): 2-przebiegowa transformata odległości euklidesowej Felzenszwalba–Huttenlochera (EDT) + kontury Marching Squares + łączenie łańcuchów + uproszczenie Douglasa–Peuckera + kolejność najbliższego sąsiada (NN) + bezpieczne przejścia `stay-down` + liniowe wejścia rampą (`ramp_length_mm`).
   - `ReliefRoughingPattern::SmartRaster`: skanowanie ograniczone do wycinanego materiału na każdym poziomie Z z kolejnością NN, przejściami `stay-down` i wejściem rampą.
   - `ReliefRoughingPattern::LegacyRaster`: klasyczny zygzak zachowany do testów porównawczych A/B/C.
   - Siatka `SafeTipGrid` (dylatacja dyskowa profilu narzędzia) przyspiesza zapytania o bezpieczne Z przy zachowaniu dokładnej kontroli `tool_tip_z_on_heightfield` dla każdego emitowanego punktu.
   - **Poprawka wykryta w trakcie audytu (`E9.3`):** wierzchołki zewnętrznego pierścienia konturu interpolowane przez Marching Squares względem 1-komórkowego marginesu zerowego są teraz przycinane do `hf.bounds_xy()`, dzięki czemu zewnętrzny pierścień nigdy nie jest pomijany przez `tool_tip_z_on_heightfield(...) -> None`.
   - Obróbka wykańczająca `ReliefFinishing` korzysta z `SafeTipGrid` i bezpiecznych połączeń `stay-down` między sąsiednimi przejściami.
2. **Szybka rasteryzacja dużych modeli STL (`openmill-core/src/relief.rs`)**
   - `Heightfield::from_model_top` zamieniono z per-pikselowego raycastu BVH na barycentryczną rasteryzację trójkątów (bufor max-Z).
3. **Nakładanie reliefu na zakrzywiony półfabrykat (`openmill-core/src/relief_ops.rs`)**
   - `CurvedSubstrateKind::{ArchX, ArchY, Dome}`, `eval_z`, `crown_rise_mm`, `drape_heightfield_onto_curved_surface` oraz `curved_substrate_uv_patch` (łatka UV do obróbki 5-osiowej po normalnej powierzchni).
4. **Symulacja kumulatywna w stylu Aspire (`openmill-ui/src/app/mod.rs`, `panels.rs`, `strategy_params.rs`)**
   - Przełączanie operacji w przód (np. Op 1 → Op 2) nie kasuje materiału usuniętego przez poprzednią operację; odtwarzana jest wyłącznie brakująca delta.
   - Dodano **„Odtwórz wszystkie” / „Preview All”** (`sim_play_all`), **„Pokaż wynik op.” / „Preview Op”**, **„Resetuj materiał” / „Reset Blank”**, kartę **„Etapy symulacji (kumulatywne)”** (`✓ / ▶ XX% / ○`) oraz zwiększono budżet odtwarzania wokseli na klatkę (`64 -> 1024`).
   - W panelu parametrów `Relief Roughing` dodano wybór `Roughing pattern` oraz pole `Ramp length`.
   - Architektura GPU zachowuje `StorageTextureAccess::WriteOnly` w `voxel.rs` dla pełnej przenośności między Vulkan, DX12 i Metal — nowa operacja nadpisuje tag `op_id + 2` wyłącznie w tych wokselach, które ponownie omiata korpus narzędzia.

## 2. Środowisko i model testowy

- **Model testowy:** zewnętrzny binarny plik STL przekazywany wyłącznie przez zmienną środowiskową `OPENMILL_AUDIT_STL` (bez kopiowania do repozytorium i bez twardych ścieżek użytkownika w kodzie).
- **Tryb uruchomienia:** `cargo test -p openmill-ui --release --locked audit_external_stl_relief_planar_and_curved -- --ignored --nocapture`
- **Import STL:** `638 ms` | `815 650` trójkątów | `407 790` wierzchołków | wymiary `408,00 × 183,75 × 10,40 mm`.
- **Heightfield (krok 1,0 mm, rasteryzacja trójkątów):** `137 ms` | `410 × 185 = 75 850` komórek | `z = [0,52; 10,91] mm`.

## 3. Porównanie A/B/C obróbki zgrubnej (relief planarny)

Parametry: frez płaski Ø6 mm (`6mm Flat`), `step_over = 2,5 mm`, `step_down = 2,5 mm`, `stock_to_leave = 0,5 mm`, `ramp_length_mm = 8,0 mm`, `sample_step_mm = 1,0 mm`.

| Strategia | Czas gen. | Liczba punktów | Wycofania (`retracts`) | Ruchy robocze | Przejazdy szybkie (`rapid`) | Droga skrawania (`cut`) | Podcięcia (`gouges`) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `LegacyRaster` | 19 ms | 47 324 | 443 | 46 438 | 22 757,5 mm | 54 154,9 mm | 0 |
| `SmartRaster` | 29 ms | 16 030 (−66,1%) | 147 (−66,8%) | 15 736 | 4 484,8 mm (−80,3%) | 17 969,7 mm (−66,8%) | 0 |
| **`ZLevelOffset`** | **34 ms** | **3 037 (−93,6%)** | **62 (−86,0%)** | **2 913** | **2 694,5 mm (−88,2%)** | **17 873,2 mm (−67,0%)** | **0** |

**Wykańczanie planarne (`2mm Ball`, `step_over = 1,5 mm`, `sample_step_mm = 1,0 mm`, `stock_to_leave = 0,0 mm`):**
- Czas: `362 ms` | `50 842` pkt | **`1` wycofanie** (`stay-down`) | `50 840` ruchów roboczych | `rapid = 21,2 mm` | `cut = 53 991,7 mm` | `gouges = 0`.

## 4. Relief na zakrzywionym półfabrykacie (`ArchX`, R = 350 mm)

- **Geometria podłoża:** `ArchX { radius_mm: 350.0 }` | strzałka łuku `crown_rise = 65,96 mm` | zakres `z = [0,00; 76,31] mm`.
- **Zgrubna 3-osiowa (`ZLevelOffset`, `6mm Flat`, `step_over = 4,0`, `step_down = 5,0`, `stock = 0,5`, `ramp = 10,0`):**
  - Czas: `66 ms` | `7 239` pkt | `63` wycofania | `7 113` ruchów roboczych | `rapid = 12 699,7 mm` | `cut = 85 163,6 mm` | `gouges = 0`.
  - Wpływ poprawki przycinania pierścienia obrysowego względem stanu sprzed poprawki: liczba punktów wzrosła z `6 071` do `7 239`, a objętość usunięta po zgrubnej w symulacji GPU wzrosła z `16 272 (24,8%)` do **`17 467 (26,7%)`** (+1 195 wokseli na obwodzie).
- **Wykańczanie 3-osiowe (`2mm Ball`, `step_over = 2,0 mm`, `sample_step_mm = 1,5 mm`):**
  - Czas: `208 ms` | `25 484` pkt | **`1` wycofanie** (`stay-down`) | `25 482` ruchów roboczych | `rapid = 79,1 mm` | `cut = 42 541,4 mm` | `gouges = 0`.
- **Mapowanie 5-osiowe UV (`curved_substrate_uv_patch`, siatka `32×16`, `align_to_normal = true`):**
  - `50 842` pkt | `out_of_chart = 0` | `max_stretch = 1,598×` | `max_anisotropy = 2,697×` | `max_tilt = 34,48°`.
- **Eksport NC (obróbka zgrubna na łuku):**
  - `GRBL`: `7 240` linii | `LinuxCNC`: `7 242` linii.

## 5. Audyt kumulatywnej symulacji wokseli GPU (Vulkan, `64×32×32 = 65 536` wokseli)

W obu scenariuszach operacje odtwarzano w 4 etapach **bez resetu bufora wokseli** pomiędzy Op 0 (zgrubna) i Op 1 (wykańczająca podzielona na 0–50% oraz 50–100%).

### Scenariusz planarny

| Etap | Usunięte woksele | % objętości | Tag `op0` (zgrubna) | Tag `op1` (wykańczająca) | Cofnięte (`reverted`) |
|---|---:|---:|---:|---:|---:|
| Stan czysty (`blank`) | 0 | 0,0% | 0 | 0 | — |
| Po 100% Op 0 (zgrubna) | 8 809 | 13,4% | 8 809 | 0 | — |
| Po 50% Op 1 (nakładanie) | 14 802 | 22,6% | **7 828** | **6 974** | **0** |
| Po 100% Op 1 (pełne) | 19 912 | 30,4% | 0 | 19 912 | **0** (vs zgrubna i 50%) |

### Scenariusz zakrzywiony (`ArchX`, R = 350 mm)

| Etap | Usunięte woksele | % objętości | Tag `op0` (zgrubna) | Tag `op1` (wykańczająca) | Cofnięte (`reverted`) |
|---|---:|---:|---:|---:|---:|
| Stan czysty (`blank`) | 0 | 0,0% | 0 | 0 | — |
| Po 100% Op 0 (zgrubna) | 17 467 | 26,7% | 17 467 | 0 | — |
| Po 50% Op 1 (nakładanie) | 19 087 | 29,1% | **11 656** | **7 431** | **0** |
| Po 100% Op 1 (pełne) | 20 638 | 31,5% | 5 002 | 15 636 | **0** (vs zgrubna i 50%) |

> [!NOTE]
> Przy 100% planarnego wykańczania `op0` wynosi `0`, ponieważ frez kulisty Ø2 mm (`flute_length = 30 mm`, `step_over = 1,5 mm < 2,0 mm`) omiata 100% powierzchni XY oraz przestrzeń roboczą nad reliefem o wysokości 10,4 mm, a shader `WriteOnly` przypisuje każdemu ponownie omiatanemu wokselowi tag ostatniej operacji (`op_id + 2`). W 50% wykańczania (zarówno planarnie, jak i na łuku) oraz w 100% na łuku (`op0 = 5 002`, `op1 = 15 636`) oba tagi współistnieją, a liczba wycofanych wokseli (`reverted`) wynosi dokładnie **0**.

## 6. Wyniki pełnej serii weryfikacyjnej (offline, Cargo `--locked`)

- `cargo test --workspace --locked -- --quiet`: **757 zaliczonych, 0 błędów, 25 pominiętych** (`openmill-core` 521+1+4+4+1 doc, `openmill-post` 53+55 w tym **E9.3**, `openmill-sim` 3, `openmill-ui` 115 w tym `cumulative_simulation_preserves_prior_op_and_plays_all_sequentially`).
- `cargo test -p openmill-core --locked --test step_import -- --ignored --test-threads=1 --quiet`: **10/10 zaliczonych**.
- `cargo test -p openmill-ui --locked gpu_ -- --ignored --test-threads=1 --quiet`: **10/10 zaliczonych** (w tym `gpu_cumulative_roughing_then_finishing_and_curved_relief_audit`).
- `cargo test -p openmill-ui --release --locked audit_external_stl_relief_planar_and_curved -- --ignored --nocapture`: **1/1 zaliczony** (`10,98 s`).
- `cargo check --workspace --all-targets --locked`: **0 ostrzeżeń**.
- `cargo clippy --workspace --all-targets --locked -- -A clippy::all -W clippy::correctness -W clippy::suspicious`: **0 ostrzeżeń**.
- `cargo build --release --locked -p openmill-ui`: **OK** (`2 min 54 s`).
- `scripts/package-windows.ps1 -SkipBuild -AuditOnly`: **Verified 74 files in 15 446 721 bytes**.

## 7. Ograniczenia i otwarte ryzyka

- **Testy fizyczne CNC:** brak odbioru na rzeczywistej frezarce 3- lub 5-osiowej. Przed pierwszą obróbką wymagana jest ręczna kontrola kolizji oprawki, chwytu, mocowań, prześwitów Z i próba `air-cut`.
- **Odbiór wizualny w natywnym oknie Windows:** logika kumulatywnego przełączania operacji i kontrolki UI są pokryte testem headless `egui` oraz testami Vulkan GPU; wizualny odbiór nowych kontrolek na różnych DPI pozostaje otwarty.
- **Rozdzielczość audytu wokseli:** test sprzętowy sprawdzał objętość w siatce `64×32×32` dla stabilności i szybkości; w praktyce wyższa rozdzielczość w aplikacji daje dokładniejsze odwzorowanie drobnych detali reliefu.
- **Ograniczenia `WriteOnly` tagowania operacji:** pełne zachowanie historycznych kolorów wcześniejszej operacji w obszarach ponownie omiatanych przez korpus wyższej długości ostrza wymagałoby oddzielnego bufora lub odczytu stanu wokseli (z ograniczoną przenośnością backendów). Aktualna implementacja priorytetyzuje przenośność Vulkan/DX12/Metal i poprawność geometryczną usuwanego materiału (`reverted == 0`).
