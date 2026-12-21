# OpenMill — analiza kodu, testy i wynik wdrożenia

Data: 6 listopada 2026. Badana baza: źródła z dostarczonego `OpenMill-main.zip`, OpenMill 0.1.0. Projekt nie zawierał repozytorium Git; bazę odtworzono z ZIP w osobnym katalogu, aby testy oryginału nie korzystały ze zmodyfikowanych źródeł.

## 1. Wynik

**173 zaliczone testy, 0 błędów:** 171 testów programu w Rust, 1 test dokumentacji i 1 test obsługi brakującej zależności Python. Jeden pierwotnie ignorowany przykład dokumentacyjny pozostaje pominięty. Wszystkie 6 testów wymagających Open CASCADE uruchomiono jawnie — nie są zaliczone wyłącznie na podstawie oznaczenia `ignored`.

Końcowa aplikacja Windows została skompilowana: `target/debug/openmill.exe`. Analiza Clippy zakończyła się kodem 0; istnieją ostrzeżenia w starszym kodzie. Nie stosowano `-D warnings` i nie należy interpretować tego jako kodu bez ostrzeżeń.

## 2. Środowisko i odtwarzalność

- Windows, Rust 1.99.1, target `x86_64-pc-windows-gnu`, lokalny Cargo/Rustup w `.local`, kompilator GCC 13.2.
- Python 3.11.15, lokalne `.venv-step`, `cadquery-ocp==7.8.1.1.post1` (Open CASCADE).
- Testy korzystają z małych, oryginalnych fixture'ów: prostopadłościan mm, prostopadłościan z jednostką calową, walec, złożenie dwóch brył oraz poziomy walec demonstracyjny.
- `scripts/make_step_fixtures.py` odtwarza źródła STEP. Plik calowy zawiera wartości 10×20×5 cali; poprawny wynik importu to 254×508×127 mm.

Wykonane polecenia:

```powershell
# Oryginał odtworzony w odrębnym katalogu:
cargo test --manifest-path .local/baseline/OpenMill-main/Cargo.toml --target-dir target --workspace --no-fail-fast

# Końcowa wersja, włącznie z testami oznaczonymi jako wymagające backendu:
cargo test --workspace --all-targets -- --include-ignored
cargo test --workspace --doc
./.venv-step/Scripts/python.exe scripts/test_step_adapter.py
cargo clippy --workspace --all-targets
cargo build -p openmill-ui
cargo run -p openmill-post --example projected_vcarve
```

Skrypt `scripts/test.ps1 -Step` obejmuje obecnie cały powyższy zestaw testów Rust/dokumentacji/brakującego backendu. Build, Clippy i generowanie przykładu są osobnymi czynnościami. Cargo uruchamiano z lokalnym `CARGO_HOME` i `RUSTUP_HOME`; końcowe uruchomienia używały pobranych już zależności w trybie offline.

## 3. Testy oryginalnej wersji

| Obszar | Wynik oryginału |
|---|---|
| openmill-core | 100 zaliczonych, 1 błąd |
| openmill-post | 39 zaliczonych |
| openmill-sim | 3 zaliczone |
| openmill-ui | 2 zaliczone |
| Dokumentacja | 1 zaliczony, 1 pominięty przykład |

Łącznie: **144/145 testów programu zaliczonych**. Błąd dotyczył `each_pass_has_unique_tool_axis` w strategii 4+1. Test wymagał zmiany pionowej osi po zmianie C przy A=0. Obrót wokół Z nie zmienia wektora +Z, więc oczekiwanie było geometrycznie błędne. Test poprawiono dla A=30°; dodano osobny test potwierdzający zachowanie pionowej osi przy A=0. Nie zmieniano z tego powodu algorytmu 4+1.

Dowód: `baseline-original.log`. Początkowe robocze logi prób kompilacji nie są podstawą tej tabeli.

## 4. Końcowe testy

| Zestaw | Zaliczone | Błędy | Co sprawdzono |
|---|---:|---:|---|
| openmill-core | 116 | 0 | bazowe strategie, geometria, kinematyka, narzędzia; nowe maski, odległości, głębokości, projekcja i walidacja |
| STEP — integracja | 5 | 0 | jednostki, krzywizny/tolerancja, położenia złożenia, bajty, Unicode/spacje, równoległe wywołania, uszkodzenia i limit trójkątów |
| openmill-post | 39 | 0 | istniejące zachowania sześciu postprocesorów |
| Nowy test całego przebiegu CAM/post | 1 | 0 | grawerowanie → weryfikacja → kod dla LinuxCNC, GRBL, Fanuc, Mach3, Mach4 i Centroid |
| openmill-sim | 3 | 0 | istniejące testy kolizji CPU |
| openmill-ui | 7 | 0 | dispatch, worker, niepoprawne parametry, nieaktualny wynik, OMP/obraz, OMP/STEP, eksport STL |
| Dokumentacja | 1 | 0 | kompilowalny przykład kinematyki |
| Brak OCP w procesie Python | 1 | 0 | jawny błąd i instrukcja instalacji, bez tworzenia pozornego wyniku |
| **Razem wykonane** | **173** | **0** | jeden przykład dokumentacyjny nadal pominięty |

Dowody: `final-tests.log`, `backend-error-test.log`, `build.log`, `clippy.log`.

### Istotne testy geometryczne

- Transformata odległości porównana z obliczeniem wyczerpującym dla wszystkich 512 masek 3×3.
- Zależność głębokości od kąta 60°/90°, odległości od tła i maksymalnego zejścia.
- Rozdzielanie ścieżek białymi przerwami, odwrócenie maski, osadzenie obrazu w JSON/OMP, pozycja i obrót.
- PNG z przezroczystością jest składany na białym tle; małe obrazy nie są powiększane.
- Projekcja na rampę porównuje głębokość z równaniem płaszczyzny.
- Projekcja na siatkę walca porównuje wysokość z równaniem analitycznym z tolerancją 0,005 mm dla użytej siatki testowej.
- Długi odcinek nad szczeliną ma prawidłowe końce, ale musi zakończyć się błędem po próbkowaniu środka.
- Brak podłoża, przekroczenie nachylenia, zejście pod dno, niewłaściwe narzędzie, niepoprawna maska, NaN i błędny posuw są odrzucane.

## 5. Wprowadzone funkcje i poprawki

1. **STEP/STP przez Open CASCADE:** tolerancja tessellacji, jednostki mm, położenia ścian/brył, orientacja trójkątów, limity danych i unikalny katalog roboczy. Źródła i importer działają również w OMP.
2. **Projected V-Carve:** import PNG/JPEG/BMP, osadzona bitmapa, próg i odwrócenie, skala/pozycja/obrót, transformata odległości, raster o zmiennej głębokości, wiele zejść, dojazdy, wejścia i wycofania.
3. **Ogólne API projekcji `project_toolpath_z`:** podział na bloki, próbkowanie pomiędzy punktami, zachowanie głębokości pionowej i posuwów, sprawdzanie braków i nachylenia podłoża. Interfejs GUI korzysta z niego w nowej strategii.
4. **Spójna geometria frezu V:** pełny kąt wierzchołka w `ChamferMill`; promień rośnie według `tan(kąt/2)`. Poprawiono obliczenie CPU, parametr symulacji GPU i podglądy profilu. `TaperedMill` nadal używa kąta na stronę zgodnie ze swoim modelem danych.
5. **Aktualność wyniku:** zmiana projektu unieważnia ścieżki; wynik workera z innego stanu jest odrzucany. Nieudany import nie podmienia metadanych poprzedniego modelu, a udany usuwa stare ścieżki.
6. **Zapis i eksport:** obraz jest częścią operacji; OMP przechowuje źródłowy STEP. Nieudane parsowanie osadzonego modelu zgłasza błąd. Eksport pomija operacje wyłączone. Odtwarzanie pozycji modelu przy odczycie JSON nie zeruje zapisanej wartości w projekcie.
7. **Weryfikacja liczb:** NaN/Infinity i niepoprawna oś narzędzia są błędem przed uruchomieniem IK/kolizji.
8. **Uruchomienie:** lokalny toolchain, poprawiony `launch.bat`, skrypty uruchomienia/testów, instrukcja PL i gotowy przykład.

## 6. Przykład użytkowy

`examples/projected-vcarve/demo.omp` zawiera STEP poziomego walca i rastrowe litery OM. Po automatycznej generacji powstało **158 ścieżek i 2252 punkty**. Weryfikator zwrócił **0 zgłoszeń** dla jawnie zdefiniowanej konfiguracji demonstracyjnej. Kod wygenerowano dla wszystkich sześciu postprocesorów. Dowód: `demo.log` oraz pliki NC w folderze przykładu.

Projekt OMP/JSON przechowuje parametry, więc po otwarciu w GUI trzeba wygenerować ścieżkę. `toolpaths.json` obok przykładu jest dodatkowym zapisem wyniku do analizy, nie automatycznie odtwarzaną pamięcią podręczną OMP.

## 7. Analiza ograniczeń i dalsze prace

### Obecna nowa funkcja

To grawerowanie rastrowe frezem V z głębokością wynikającą z bitmapy, następnie pionowy rzut na górną powierzchnię siatki. Nie jest pełnym solverem V-carvingu z obrysów, osią medialną i ostrzeniem narożników. Próg usuwa informację tonalną; nie jest to PhotoVCarve. Rozdzielczość obrazu i odstęp wierszy wpływają na wynik.

Głębokość jest mierzona w osi Z, frez pozostaje pionowy. Brak kompensacji całej geometrii frezu na lokalnej krzywiźnie, stałej szerokości po powierzchni, orientowania po normalnych, mapowania UV i obróbki podcięć. Kontrola braku podłoża jest próbkowana: szczelina węższa niż krok próbkowania może zostać pominięta. Samo przejście weryfikatora nie gwarantuje bezkolizyjności całego ruchu i stanowiska.

STEP jest zamieniany na trójkąty; drzewo złożenia, B-rep i cechy CAD nie trafiają jeszcze do edytora. Import jest synchroniczny w GUI. Ustawienie tolerancji jest dostępne w API; okno importu używa wartości domyślnych. Limit trójkątów jest kontrolowany przy zapisie wyniku, a nie jako ścisły limit pamięci samego meshera OCCT.

### Istniejący fundament OpenMill

Analiza źródeł ujawniła obszary, których zaliczone testy nie zamieniają w pełne odpowiedniki Aspire:

- `Adaptive Clearing` jest rastrem warstwowym, a część strategii powierzchniowych jest przybliżona. `StockDef::MeshFile` ma zastępczy półfabrykat prostopadłościenny.
- Import 3MF nie ma kompletnej obsługi jednostek, instancji i transformacji złożenia. Obecne testy 3MF obejmują prosty zakres, nie całą specyfikację formatu.
- Bazowe `apply_direction` odwraca punkty tnące bez przebudowy otaczających przejazdów, a `apply_z_range` usuwa punkty zamiast przycinać i rozdzielać segmenty. Wymagają dalszych testów przejść i poprawy ciągłości. Nowa strategia używa własnych wejść i omija te wspólne transformacje.
- Kontrola kolizji jest próbkowana; model kolizji CPU zawiera uproszczone obwiednie. Nie potwierdzono pełnej analizy mocowań i ciągłego ruchu całej maszyny.
- Część starszych parametrów strategii jest odczytywana z cichym powrotem do wartości domyślnych po błędzie. Nowa strategia zgłasza błąd parsowania.
- Undo/redo zapisuje stan `Job`; synchronizacja wszystkich danych geometrycznych i źródeł przy złożonych sekwencjach zmian modelu wymaga dalszej walidacji.
- Kod zawiera 14 bazowych strategii i 6 postprocesorów, mimo mniejszych liczb w starszej dokumentacji. Po rozszerzeniu strategii jest 15.

Pełny docelowy zakres, w tym pozostałe funkcje klasy Aspire, jest w `SPECYFIKACJA_PL.md` z oznaczeniami B/C/N/P. Nie został przedstawiony jako już wdrożony.

## 8. GUI i testy niewykonane

Zbudowany program uruchomiono jako proces Windows; utworzył okno **OpenMill — 5-Axis CAM** i był raportowany jako odpowiadający. Początkowy log zawierał ostrzeżenia o niedostępnej warstwie walidacyjnej Vulkan. Testowy proces zamknięto przed końcową kompilacją.

Narzędzie Computer Use dwukrotnie nie uzyskało obrazu okna (`window capture timed out: timed out waiting on channel`). Dlatego **nie potwierdzono wizualnie** końcowego renderowania, kompletnego przebiegu w GUI, odtwarzania symulacji GPU ani jakości powierzchni po symulacji. Testy worker/dispatch/OMP są testami kodu aplikacji, a nie kliknięciami w interfejsie.

Nie wykonano testu na rzeczywistej maszynie CNC, testów sprzętowych wszystkich sterowań, pełnego testu wydajności dużych STEP ani testów Linux/macOS. Pliki NC przykładu potwierdzają generowanie przez postprocesory, nie zgodność z każdą konfiguracją sterownika i maszyny.
