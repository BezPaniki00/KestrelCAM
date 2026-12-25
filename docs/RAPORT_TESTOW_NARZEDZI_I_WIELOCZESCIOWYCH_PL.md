# Raport testów narzędzi, małych BallNose, V-Carve i prac wieloczęściowych (25.12.2026)

> [!CAUTION]
> **Ostrzeżenie bezpieczeństwa CNC (`air-cut`)**
> Testy obejmują weryfikację numeryczną, eksport NC oraz sprzętową symulację GPU Vulkan. **NIE uruchamiaj wygenerowanego G-code na fizycznej maszynie CNC bez ręcznej weryfikacji zakresu Z, kolizji oprawki/mocowań oraz próby na sucho (`air-cut`).**

> [!NOTE]
> Zrzuty ekranu `1280×720` PNG z tego audytu generowane są **wyłącznie lokalnie** (nie są przechowywane w repozytorium Git) do katalogu wskazanego zmienną środowiskową `OPENMILL_AUDIT_OUT_DIR` (domyślnie `target/audit/tool-suite-2026-12/`).

## 1. Zmiany wdrożone w ramach audytu

1. **`openmill-core/src/lib.rs`:** helper `save_rgba_png` (wykorzystuje istniejącą zależność `image`, brak zmian w `Cargo.lock`).
2. **`openmill-core/src/strategies/relief_cam.rs`:** `ReliefResidualReport` i `analyze_relief_tool_residual(...)` (pomiar średniego błędu, P95 i maksimum nieusuniętego materiału w wąskich zagłębieniach reliefu) + test jednostkowy `residual_analyzer_shows_micro_ballnose_clears_narrow_v_groove_better`.
3. **`openmill-ui/src/voxel.rs`, `voxel_render.wgsl`, `viewport.rs`, `gpu_tests.rs`:** prawdziwy stożkowy profil `DiamondDrag` (`shape_id = 2`, zgodny z `v_surface`) oraz 16-węzłowy profil osiowo-symetryczny `FormTool` (`shape_id = 7`, `form_knots: [[f32; 4]; 8]`) — zweryfikowane w `gpu_static_cutter_profiles_match_cpu_and_do_not_hide_gouges` (13/13 profili).
4. **`openmill-core/src/strategies/profile_2d.rs`:** naprawa luki wykrytej przez test C8 — dopuszczenie `ToolShape::FormTool` (Ogee, Roundover, Cove) dla `ProfileSide::OnLine` z pełną walidacją `validate_profile()`.
5. **`openmill-ui/src/gpu_audit_suite.rs`:** offscreenowy renderer Vulkan `1280×720` (`OffscreenVoxelRenderer`) z przekrojami poprzecznymi oraz 4 zestawy testowe (`audit_block_a_relief_tool_combinations`, `audit_block_b_vcarve_patterns`, `audit_block_c_special_bits`, `audit_block_d_multipart_and_multiop`).
6. **Ważna uwaga API (`Drilling5Axis` vs `ThreadMilling`):** `Drilling5Axis` wymaga osi `hole.axis` skierowanej **na zewnątrz** otworu (`+Z`), natomiast `ThreadMilling` wymaga wektora skierowanego **w głąb** otworu (`-Z`).

## 2. Blok A — Kombinacje frezów na reliefie (`OPENMILL_AUDIT_STL`, `815 650` trójkątów)

- Model: `408,00 × 183,75 × 10,40 mm`, import STL `626 ms`.
- Wycinek szczegółowy ROI: centralne `70 × 55 mm`, `pixel_size = 0,25 mm`, objętość GPU `192 × 160 × 48`.

### Analiza błędu resztkowego ROI (`31 758` próbek)

| Narzędzie | Średni błąd | P95 | Maks. błąd | Redukcja średniego vs `Ø2,0` |
|---|---:|---:|---:|---:|
| `Ø2,0 Ball` | 0,2660 mm | 1,1629 mm | 3,1248 mm | — |
| `Ø1,0 Ball` | 0,1434 mm | 0,6201 mm | 2,7041 mm | −46,1% |
| `TaperedBallNose R0,5 / 5,4°` | 0,1360 mm | 0,5988 mm | 2,6753 mm | −48,9% |
| `Ø0,5 Ball` | **0,0715 mm** | **0,2881 mm** | **1,8473 mm** | **−73,1%** |
| `TaperedBallNose R0,25 / 5,4°` | **0,0493 mm** | **0,2278 mm** | 1,9031 mm | **−81,5%** |

### Macierz kombinacji A1–A7 (`gouges = 0`, `reverted = 0`, NC: `GRBL` / `LinuxCNC` / `FluidNC`)

| ID | Etapy | Punkty (ost.) | Wycofania (ost.) | Przejazdy szybkie (ost.) | Droga skrawania (ost.) | Usunięte woksele |
|---|---|---:|---:|---:|---:|---:|
| A1 | `Ø6 Flat` → `Ø2,0 Ball` | 16 370 | 1 | 19,9 mm | 7 452,2 mm | 742 071 |
| A2 | `Ø6 Flat` → `Ø3,0 Ball` → `Ø1,0 Ball` | 31 961 | 1 | 19,9 mm | 13 083,8 mm | 765 124 |
| A3 | `Ø6 Flat` → `Ø2,0 Ball` → `Ø0,5 Ball` | 51 937 | 1 | 19,9 mm | 18 441,3 mm | 767 531 |
| A4 | `Ø6 BullNose R1` → `TaperedBall R0,5` | 31 961 | 1 | 19,9 mm | 13 052,6 mm | 752 802 |
| A5 | `Ø6 Flat` → `Ø2,0 Ball` → `TaperedBall R0,25` | 51 937 | 1 | 19,9 mm | 18 386,1 mm | 759 288 |
| A6 | `Ø6 Flat` → `Ø1,5 Ball (0°)` → `Ø1,0 Ball (90°)` | 21 825 | 1 | 19,5 mm | 9 523,7 mm | 762 114 |
| A7 | `Ø6 Flat` → `Ø2,0 Ball` → `TaperedBall R0,5` (`ArchX R=350 mm`) | 28 498 | 1 | 79,3 mm | 48 547,1 mm | 372 049 |

- Dla A7: `crown_rise = 65,96 mm`, mapa 5-osiowa UV `out_of_chart = 0`, `max_stretch = 1,598×`, `max_anisotropy = 2,697×`.

## 3. Blok B — Wzory V-Carve (`B1–B5`)

- **B1** monogram „KA”: `V-bit 30°` (`3 178` pkt, `8,012 mm`), `V-bit 60°` (`1 613` pkt, `3,718 mm`), `V-bit 90°` (`1 069` pkt, `2,147 mm`).
- **B2** rozeta z wyspą: `V-bit 60°` ostry (`5 064` pkt, `6,079 mm`), `tip=0,4 mm` z `allow_partial_outline` (`4 464` pkt, `5,733 mm`).
- **B3** płaskie dno (`Ø4 Flat` + `V-bit 90°`): `320` ścieżek, `6 216` pkt.
- **B4** intarsja `VCarveInlay`: `Female` (`1 959` ścieżek / `24 318` pkt), `Male` (`417` ścieżek / `7 524` pkt).
- **B5** wypukły łuk: `ProjectedVCarve` (`1 554` pkt, wycentrowany `(-18, -12)`) + `OutlineVCarve` z projekcją (`795` pkt).

## 4. Blok C — Bity specjalne (`C1–C8`)

- **C1** `TaperedMill` (`tip Ø1`, `5°/str.`): `2 257` pkt, `0` podcięć, `GRBL`/`LinuxCNC` OK.
- **C2** `BullNose` (`Ø8 R2`): `1 430` pkt, `0` podcięć, `GRBL`/`LinuxCNC` OK.
- **C3** `Lollipop` (`Ø6/Ø3`): `overhang_intact = true`, `chamber_carved = true`.
- **C4** `Dovetail` (`Ø12`, szer. `6`, `15°`): `lip_intact = true`, `bottom_carved = true`.
- **C5** `ThreadMill` (`M10×1,5`): `ΔZ / 360° = 1,5000 mm`, `171` pkt, `LinuxCNC`/`Fanuc`/`GRBL`/`FluidNC` OK.
- **C6** `Drill` (`118°`/`180°`, 5 cykli): usunięta objętość GPU `1 428,13 mm³`.
- **C7** `DiamondDrag` (`90°`, `tip=0,1`): **0× `M3`/`M4` na wszystkich 7 postach**.
- **C8** `FormTool` (`Ogee` + `Roundover R4`): `Profile2D::OnLine` + profil 16-węzłowy GPU OK.

## 5. Blok D — Praca 5-operacyjna i arkusz wieloczęściowy (`D1–D2`)

- **D1** tabliczka 5-op (`120 × 70 × 14 mm`, `reverted = 0` na każdym etapie):
  - Op 1 `Ø6 Flat` zgrubna: `1` ścieżka / `127` pkt → `18 330` wokseli
  - Op 2 `Ø1,0 Ball` wykańczająca: `1` ścieżka / `1 962` pkt → `37 726` wokseli
  - Op 3 `V-bit 60°` gwiazda (`flat_bottom=3,5`): `1 755` ścieżek / `13 185` pkt → `41 742` wokseli
  - Op 4 `Drill Ø5 Peck` (4 narożniki): `4` ścieżki / `36` pkt → `48 270` wokseli
  - Op 5 `Ø4 Flat` wycięcie z 4 mostkami: `1` ścieżka / `237` pkt → `185 166` wokseli
  - NC: `LinuxCNC = 20 833`, `FluidNC = 19 071`, `Fanuc = 19 071`, `GRBL = 17 309` linii; `.omp` round-trip OK; HTML Setup Sheet `4 422 B`.
- **D2** arkusz wieloczęściowy (3 detale, 6 operacji na `160 × 80 × 12 mm`): `71 827` usuniętych wokseli, `reverted = 0`.

## 6. Odtwarzanie i weryfikacja końcowa

```powershell
$env:OPENMILL_AUDIT_STL = '<sciezka-do-modelu.stl>'
$env:OPENMILL_AUDIT_OUT_DIR = 'target/audit/tool-suite-2026-12'
cargo test -p openmill-ui --release --locked audit_block_a_relief_tool_combinations -- --ignored --nocapture
cargo test -p openmill-ui --release --locked audit_block_b_vcarve_patterns -- --ignored --nocapture
cargo test -p openmill-ui --release --locked audit_block_c_special_bits -- --ignored --nocapture
cargo test -p openmill-ui --release --locked audit_block_d_multipart_and_multiop -- --ignored --nocapture
```

- `cargo test --workspace --locked`: **758 zaliczonych, 0 błędów, 29 pominiętych**.
- `step_import --ignored`: **10/10** | `gpu_tests::gpu_ --ignored`: **10/10** | `audit_block_{a,b,c,d}`: **4/4**.
- `cargo check` i `clippy (correctness/suspicious)`: **0 ostrzeżeń** | Release: **OK** (`1 min 09 s`) | `package-windows.ps1 -SkipBuild -AuditOnly`: **Verified 74 files in 15 472 471 bytes**.
