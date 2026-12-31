# Audyt porównawczy: Vectric Aspire 12 vs KestrelCAM (Reliefy 3D i pełna funkcjonalność)

**Data:** 2026-12-26  
**Zakres:** kompletna macierz porównawcza funkcji **Vectric Aspire 12** (ze szczególnym naciskiem na modelowanie, rzeźbienie i obróbkę reliefów 3D) względem **KestrelCAM**, wraz z wynikami ilościowych benchmarków automatycznych (`openmill-core/tests/aspire_parity_tests.rs`).

> **Uwaga bezpieczeństwa CNC:** wszystkie wygenerowane ścieżki G-code, posuwy oraz punkty zerowe `G54` wymagają weryfikacji pod konkretną maszynę/oprawkę i wykonania próbnego przejazdu **air-cut** nad materiałem przed właściwym skrawaniem.

---

## 1. Podsumowanie stanu realizacji

Wszystkie kluczowe funkcje modelowania, rzeźbienia i obróbki **reliefów 3D**, strategie **2.5D / dekoracyjne** (w tym `Texture` i mostki **3D Ramped Tabs**), **obróbka resztek (Rest Machining)**, **wykańczanie koncentryczne Offset Climb / Conventional**, **zgrubna 3D Raster**, **granice obróbki (`Material` / `Model` / `Selected Vectors` + `Offset`)**, **Zero Plane**, **Odwracanie Z (Negatyw)**, **Pozycjonowanie w materiale**, **Wyodrębnianie obrysu do wektora 2D** oraz pędzel **Smudge** z opcją **Zachowaj płaszczyznę Z=0** zostały zaimplementowane w `openmill-core` i zintegrowane z interfejsem `openmill-ui` (32 strategie CAM, podział `Standard` 24 / `Zaawansowany` 26 / `Ekspert` 32).

Dodatkowo **KestrelCAM wykracza poza możliwości Aspire** w zakresie **symultanicznej obróbki 5-osiowej**, importu brył **STEP (B-rep / `ShapeFix`)** z automatycznym wykrywaniem otworów/kieszeni oraz **kontroli kolizji kinematyki 5-osiowej FK**.

---

## 2. Szczegółowa macierz porównawcza: Aspire 12 vs KestrelCAM

### 2.1. Rysunek 2D, tekst i przygotowanie projektu

| Funkcja Vectric Aspire 12 | Status KestrelCAM | Moduł / UWAGI |
|---|---|---|
| Kształty 2D (prostokąt, koło, elipsa, wielokąt, łuk, krzywa, polilinia, szkic odręczny) | **Wdrożone** | `geometry2d`, `design/drawing.rs` |
| Edycja węzłów (Node Editing), uchwyty Béziera, dopasowanie krzywych Béziera | **Wdrożone** | `geometry2d/nodes.rs`, `bezier_fit.rs` |
| Operacje logiczne (Union/Subtract/Intersect), Offset, Trim, Join | **Wdrożone** | `geometry2d/region.rs`, `trim.rs`, `join.rs` |
| Wyrównywanie, rozkładanie, lustro, szyki prostokątne i kołowe | **Wdrożone** | `geometry2d/cad_ops.rs` |
| Filleted corners / Dogbone / T-Bone (meblarstwo) | **Wdrożone** | `geometry2d/cad_ops.rs` |
| Import / eksport SVG, DXF, PNG oraz HTML do druku 1:1 | **Wdrożone** | `geometry2d/export.rs` |
| Trasowanie bitmap (Bitmap Trace — kolor / kontrast) | **Wdrożone** | `geometry2d/trace.rs`, `design/bitmap_trace.rs` |
| Skład tekstu TTF / SHX oraz tekst po łuku | **Wdrożone** | `import/fonts`, `geometry2d/text.rs`, `typeset.rs` |
| Warstwy, grupy, przyciąganie, prowadnice, wymiary, schowek i skróty klawiszowe | **Wdrożone** | `design.rs`, `shortcuts.rs`, `manip.rs` |
| Biblioteka clipartów i szablony projektów | **Wdrożone** | `openmill-core/src/templates.rs` |
| Prowadzenie po kreatorze startowym (Decision Tree Workflow) | **Wdrożone** | `workflow_wizard.rs` |

---

### 2.2. Modelowanie 3D reliefów (Aspire Modeling)

| Funkcja Vectric Aspire 12 | Status KestrelCAM | Implementacja |
|---|---|---|
| Tworzenie kształtu z wektora (`Create Shape`: Flat, Dome, Pyramid, Concave) | **Wdrożone** | `ReliefSource::VectorShape` + `ReliefProfile` |
| Przeciąganie po dwóch szynach (`Two-Rail Sweep`, wiele przekrojów) | **Wdrożone** | `two_rail_sweep`, `two_rail_sweep_multi` + UI |
| Wyciąganie i splot (`Extrude and Weave`) | **Wdrożone** | `extrude_and_weave` + UI |
| Obrót 360° (`Turn / Spin Profile`) | **Wdrożone** | `turn_spin_profile` + UI |
| Import bitmapy jako reliefu (`Bitmap to Heightfield`) | **Wdrożone** | `ReliefSource::BitmapHeight` |
| Rzut siatki 3D na komponent reliefu (`Model 3D → BakedGrid`) | **Wdrożone** | `Heightfield::from_model_top` |
| Płaszczyzna zerowa (**Zero Plane**) | **Wdrożone** | `ReliefSource::ZeroPlane { z_mm }`, `add_zero_plane` + UI |
| Tryby łączenia komponentów (**Add / Subtract / Merge High / Merge Low / Multiply**) | **Wdrożone** | `CombineMode` + panel **Komponenty reliefu** w UI |
| **Tilt & Fade** + `Z-Scale` na komponent | **Wdrożone** | `TiltFade` + rozwijana sekcja w UI |
| **Draft Angle** (pochylenie ścianek pod formy) | **Wdrożone** | `apply_draft_angle` + UI |
| **Offset Relief** (odsunięcie powierzchni) | **Wdrożone** | `offset_heightfield` + UI |
| **Smooth Relief** (filtr Gaussa) | **Wdrożone** | `smooth_heightfield` + UI |
| **Invert Z** (negatyw / forma) | **Wdrożone** | `invert_heightfield` + UI |
| Przycinanie reliefu do wektora (`Clip to Vector`) | **Wdrożone** | `clip_heightfield_to_region` + UI |
| Dzielenie wysokiego reliefu na warstwy Z (`Slice Model`) | **Wdrożone** | `slice_heightfield_to_z_layers` + UI |
| **Model Position in Material** (luka od góry, skalowanie grubości) | **Wdrożone** | `position_relief_in_stock` + UI |
| **Create Vector Boundary** (obrys reliefu → zamknięty wektor 2D) | **Wdrożone** | `extract_relief_boundary_vectors` + UI |
| Nakładanie reliefu na podłoże krzywoliniowe (**Arch X / Arch Y / Dome**) | **Wdrożone** | `drape_heightfield_onto_curved_surface` + UI |

---

### 2.3. Interaktywne rzeźbienie 3D (Aspire Sculpting)

| Funkcja Vectric Aspire 12 | Status KestrelCAM | Implementacja |
|---|---|---|
| Pędzel **Raise** (wypuklenie) | **Wdrożone** | `SculptBrushKind::Raise` |
| Pędzel **Lower** (wgłębienie) | **Wdrożone** | `SculptBrushKind::Lower` |
| Pędzel **Smooth** (wygładzanie lokalne) | **Wdrożone** | `SculptBrushKind::Smooth` |
| Pędzel **Flatten** (spłaszczanie do wysokości punktu) | **Wdrożone** | `SculptBrushKind::Flatten` |
| Pędzel **Smudge** (rozmazywanie wzdłuż ruchu myszy) | **Wdrożone** | `SculptBrushKind::Smudge` + `sculpt_brush_ex` |
| **Preserve Transparency / Zero Plane** (blokada tła na min Z) | **Wdrożone** | `sculpt_preserve_zero` w UI i `sculpt_brush_ex` |
| Historia delta Undo / Redo podczas rzeźbienia | **Wdrożone** | `ReliefDeltaHistory` (64 kroki) |

---

### 2.4. Obróbka reliefów 3D (Roughing, Finishing, Rest Machining, Boundaries)

| Funkcja Vectric Aspire 12 | Status KestrelCAM | Implementacja |
|---|---|---|
| **3D Roughing — Z-Level Offset** (wydajna kieszeniowa per warstwa) | **Wdrożone (domyślna)** | `ReliefRoughingPattern::ZLevelOffset` (EDT + Marching Squares + NN + stay-down + rampa) |
| **3D Roughing — 3D Raster** (warstwy dopasowane do kształtu modelu) | **Wdrożone** | `ReliefRoughingPattern::ThreeDRaster` |
| **3D Roughing — Smart Raster** (przycięty do materiału) | **Wdrożone** | `ReliefRoughingPattern::SmartRaster` |
| **3D Roughing — Legacy Raster** (zygzak do porównań A/B) | **Wdrożone** | `ReliefRoughingPattern::LegacyRaster` |
| **3D Finishing — Raster ZigZag** (dowolny kąt) | **Wdrożone** | `ReliefFinishStrategy::Raster` |
| **3D Finishing — One-Way Raster** (jednokierunkowy z wycofaniem) | **Wdrożone** | `one_way_raster: bool` |
| **3D Finishing — Cross-Hatch** (drugie przejście +90°) | **Wdrożone** | `cross_hatch: bool` |
| **3D Finishing — Offset Climb** (koncentryczny od środka na zewnątrz) | **Wdrożone** | `ReliefFinishStrategy::OffsetClimb` |
| **3D Finishing — Offset Conventional** (koncentryczny od zewnątrz do środka) | **Wdrożone** | `ReliefFinishStrategy::OffsetConventional` |
| **Stepover Retract** (uniesienie Z na przejściach bocznych) | **Wdrożone** | `stepover_retract_mm` |
| **Rest Machining** (doobróbka resztek mniejszym frezem po większym) | **Wdrożone** | `rest_previous_tool_id`, `rest_threshold_mm`, `rest_margin_mm`, różnica `SafeTipGrid` + EDT margin |
| **Boundary: Material / Model / Selected Vectors** | **Wdrożone** | `ReliefBoundaryMode` + przycisk `Użyj zaznaczonych konturów` |
| **Boundary Offset** (dodatnie rozszerzenie / ujemne zwężenie) | **Wdrożone** | `boundary_offset_mm` (morfologiczne EDT) |
| Analiza resztek pod dobór frezów (`Ball` / `TaperedBall`) | **Wdrożone** | `analyze_relief_tool_residual` |

---

### 2.5. Strategie 2.5D i dekoracyjne

| Funkcja Vectric Aspire 12 | Status KestrelCAM | Strategia |
|---|---|---|
| Profile 2D (Outside / Inside / On-Line, rampy, kierunek) | **Wdrożone** | `2D Profile` |
| Mostki klasyczne (2D Tabs) i **Mostki 3D rampowe (3D Tabs)** | **Wdrożone** | `TabConfig::three_d_tabs` |
| Kieszenie 2D (Offset / Raster, wyspy) | **Wdrożone** | `2D Pocket` |
| Fazowanie 2D | **Wdrożone** | `Chamfer 2D` |
| Żłobkowanie rampowe | **Wdrożone** | `Fluting` |
| V-Carve z opcjonalnym płaskim dnem (Flat Depth + Clearance Tool) | **Wdrożone** | `Outline V-Carve` |
| Intarsja V-Carve (gniazdo + lustrzana wkładka) | **Wdrożone** | `V-Carve Inlay` |
| Intarsja profilowa | **Wdrożone** | `Profile Inlay` |
| Rzeźba pryzmatyczna | **Wdrożone** | `Prism Carving` |
| Profile ciągnięte (`Moulding Toolpath`) | **Wdrożone** | `Moulding` |
| Rzeźba ze zdjęcia (`PhotoVCarve`) | **Wdrożone** | `Photo V-Carve` |
| Szkic tonalny (`Sketch Carving`) | **Wdrożone** | `Sketch Carve` |
| Szybki grawer / rysik diamentowy (`Quick Engrave` / `Diamond Drag`) | **Wdrożone** | `Quick Engrave`, `Diamond Drag` (prawdziwy profil GPU, 0 RPM) |
| Proceduralna tekstura ręcznego dłutowania (`Texture Toolpath`) | **Wdrożone** | `Texture` (deterministyczny PRNG, sinusoidalne wejście/wyjście) |
| Cięcie i grawer laserowy | **Wdrożone** | `Laser Cut / Engrave` |

---

### 2.6. Produkcja, symulacja i obszary, w których KestrelCAM przewyższa Aspire

| Obszar | Vectric Aspire 12 | KestrelCAM |
|---|---|---|
| Obróbka dwustronna (Flip A + B, kołki bazujące) | Tak | **Tak** (`FlipAxis`, `MachiningSetup` G54/G55) |
| Kafelkowanie (Toolpath Tiling) | Tak | **Tak** (`tile_toolpath`) |
| Nesting wieloarkuszowy | Tak | **Tak** (`nest_entities_on_sheets`) |
| Obróbka 4-osiowa (Rotary / Indexed) | Tak (wrapping) | **Tak** (`4+1 Indexed`, `Simultaneous 4-Axis`) |
| **Obróbka 5-osiowa symultaniczna i 3+2** | **Brak** | **Tak** (pełna kinematyka + kolizje FK) |
| **Import CAD STEP (B-rep, `ShapeFix`, auto-otwory)** | Brak (tylko STL/OBJ/3DS) | **Tak** |
| **Symulacja kumulatywna GPU** | Tak | **Tak** (13 profili frezów w tym `DiamondDrag` i 16-węzłowy `FormTool`) |
| **Postprocesory z łukami `G02`/`G03`** | Tak | **Tak** (7: `LinuxCNC`, `GRBL`, `FluidNC`, `Fanuc`, `Mach3`, `Mach4`, `Centroid`) |

---

## 3. Zmierzone wyniki benchmarków (`openmill-core/tests/aspire_parity_tests.rs`)

Test przeprowadzony na medalionie referencyjnym **80 × 80 × 8 mm** (szeroka płaska ramka `Z=0`, kopuła + wąskie skrzyżowane rowki wywołujące kontrast resztek):

### 3.1. Zgrubna obróbka reliefu (Flat Ø6 mm, `step_over=2.5 mm`, `step_down=2.5 mm`, naddatek `0.5 mm`)

| Strategia | Punkty | Dystans cięcia | Dystans jałowy (G0) | Wycofania (`retracts`) | Redukcja vs Legacy |
|---|---:|---:|---:|---:|---|
| **`ZLevelOffset`** | **940** | **6 332.2 mm** | **1 175.7 mm** | **25** | **−87.3% wycofań, −84.9% G0, −48.4% cięcia** |
| `SmartRaster` | 5 429 | 6 209.7 mm | 1 359.3 mm | 38 | −80.7% wycofań, −82.5% G0 |
| `ThreeDRaster` | 8 128 | 9 594.7 mm | 4 400.9 mm | 75 | −61.9% wycofań, −43.3% G0 |
| `LegacyRaster` | 8 420 | 12 267.0 mm | 7 761.1 mm | 197 | baza porównawcza |

### 3.2. Wykańczanie reliefu (Ball Ø2 mm, `step_over=1.0 mm`, `sample_step=0.8 mm`)

| Strategia | Punkty | Dystans cięcia | Dystans G0 | Wycofania |
|---|---:|---:|---:|---:|
| `Raster ZigZag` | 8 183 | 6 827.1 mm | 25.0 mm | 1 |
| `Raster OneWay` | 8 343 | 8 747.1 mm | 8 425.5 mm | 81 |
| `Raster Retract (+1.5 mm)` | 8 343 | 7 067.1 mm | 25.0 mm | 1 |
| **`Offset Climb`** | **12 682** | **6 635.0 mm** | **25.0 mm** | **1** |
| `Offset Conventional` | 12 760 | 6 725.8 mm | 19.6 mm | 1 |

### 3.3. Rest Machining (`Ball Ø4 mm` → `TaperedBall R0.25 mm`, `rest_threshold=0.20 mm`, `margin=0.8 mm`)

| Tryb | Punkty | Cięcie boczne (`lat_cut`) | Zagłębienia (`plunge`) | G0 | Wycofania | Oszczędność cięcia bocznego |
|---|---:|---:|---:|---:|---:|---|
| Pełny model (`ModelBoundary`) | 4 523 | 2 909.1 mm | 1 103.8 mm | 1 159.5 mm | 46 | baza |
| **`Rest (Raster)`** | **1 479** | **1 076.0 mm** | **751.6 mm** | **877.9 mm** | **33** | **−63.0%** *(NN + stay-down: −77.4% wycofań, −76.1% plunge i −82.6% G0 względem nieuporządkowanego rastra)* |
| **`Rest (OffsetClimb)`** | **2 807** | **1 254.3 mm** | 1 755.1 mm | 3 721.6 mm | 81 | **−56.9%** |

### 3.4. Granice obróbki (Machining Limit Boundaries, `Ball Ø2 mm`, `step_over=2.0 mm`)

| Granica | Punkty | Zmiana względem `Material` |
|---|---:|---|
| `MaterialBoundary` | 3 323 | baza |
| `ModelBoundary` | 1 104 | **−66.8%** |
| `ModelBoundary + 4.0 mm` | 1 436 | −56.8% |
| `SelectedVectors (30×30 mm)` | 482 | **−85.5%** |

### 3.5. Pozostałe testy weryfikacyjne Aspire Parity

- **`Texture` (deterministyczne `seed=777`):** 605 punktów / 55 przejść sinusoidalnych, 100% wewnątrz granicy i zakresu Z `[−2.0, 0.0]`.
- **`3D Ramped Tabs` (`Profile2D`):** 8 ukośnych ruchów rampowych (`4` mostki × wjazd/zjazd), wszystkie szczyty dokładnie na `Z = −4.0 mm`.
- **Przypadki brzegowe i blank-stock (`generate.rs` + `aspire_parity_tests.rs`):** strategie dekoracyjne 2D (`Texture`, `Fluting`, `Chamfer 2D`, `Quick Engrave`, `V-Carve Inlay`, `Profile Inlay`, `Prism Carving`, `Moulding`, `Diamond Drag`, `Laser Cut / Engrave`) oraz proceduralne reliefy `Job::relief` działają bez zaimportowanej siatki 3D; identyczne narzędzie w Rest Machining jest jawnie odrzucane; pusty/płaski heightfield zwraca pustą listę obrysów wektorowych bez błędu.
- **Zero podcięć (`gouge == 0`)** na wszystkich strategiach zgrubnych, wykańczających i Rest Machining względem `tool_tip_z_on_heightfield`.

---

## 4. Uczciwa lista różnic poza zakresem kodu open-source

1. **Własnościowe formaty plików Vectric (`.crv3d`, `.v3m`, `.crv`):** nie są otwarte/udokumentowane przez producenta — KestrelCAM używa własnego przenośnego formatu `.omp` oraz otwartych standardów `STL`, `3MF`, `STEP`, `SVG`, `DXF`, `PNG`.
2. **Komercyjna biblioteka modeli Design & Make:** KestrelCAM oferuje wbudowany generator clipartów wektorowych oraz import dowolnych modeli 3D/bitmap.
3. **Fizyczne testy na realnej maszynie CNC:** wszystkie testy zostały wykonane matematycznie, na GPU (Vulkan) oraz poprzez weryfikację G-code; przed produkcją należy zawsze wykonać próbny przejazd *air-cut*.
