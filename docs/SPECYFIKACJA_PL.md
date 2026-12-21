# OpenMill — pełna specyfikacja funkcjonalna i plan rozwoju

Wersja 1.0, 6 listopada 2026. Podstawa: lokalne źródła OpenMill 0.1.0 oraz publiczna dokumentacja Vectric Aspire 12.5. To specyfikacja niezależnej implementacji. Nie zakłada zgodności z zamkniętymi formatami ani kopiowania kodu Vectric.

## 1. Zakres i oznaczenia

Produkt docelowy łączy projektowanie 2D i reliefowe 3D klasy Aspire, istniejący wieloosiowy CAM OpenMill oraz import STEP i grawerowanie grafiki na zakrzywionych powierzchniach.

- **B** — funkcja obecna w bazowym kodzie; sama obecność nie oznacza pełnej walidacji technologicznej.
- **C** — funkcja częściowa lub uproszczony algorytm.
- **N** — nowa funkcja objęta bieżącą implementacją.
- **P** — wymaganie docelowe, jeszcze niewdrożone.

Rozdział 2 kataloguje publicznie udokumentowane rodziny funkcji Aspire 12.5; rozdział 3 opisuje rzeczywisty fundament OpenMill; rozdziały 4–9 definiują całość rozwijanego produktu. Wszystkie wymagania P są częścią specyfikacji, a nie deklaracją dostarczenia ich w tej zmianie. „Pełna” oznacza zakres funkcjonalny, nie specyfikację wewnętrznych algorytmów zamkniętego programu ani gwarancję identycznego wyniku.

## 2. Katalog funkcji Vectric Aspire 12.5

Szczegółowe rozwinięcie punkt po punkcie, w tym typy frezów, pola biblioteki, parametry operacji i moduły dodatkowe: [ASPIRE_12_5_KATALOG_FUNKCJI_I_NARZEDZI_PL.md](ASPIRE_12_5_KATALOG_FUNKCJI_I_NARZEDZI_PL.md).

### A01. Projekt, materiał, widoki, pliki

Projekt jednostronny, dwustronny i obrotowy; rozmiar i grubość materiału, jednostki mm/cale, początek XY, odniesienie Z, orientacja i oś obrotu, rozdzielczość modelowania. Arkusze: tworzenie, edycja, przełączanie i zarządzanie. Szablony projektów, zmienne dokumentu i obliczenia w polach liczbowych. Widoki 2D/3D, powiększanie, dopasowanie, obracanie, ustawienia widoczności i wyglądu, skróty, cofanie/ponawianie. Konfiguracja maszyny, migracja ustawień, pomoc i samouczki. Źródła: [Job Setup](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Job%20Setup%20Rotary/index.html), [Document Variables](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/document-variables/index.html).

Pliki własne CRV3D/CRV oraz szablony CRVT3D/CRVT. Import projektowych danych DXF, DWG, EPS, AI, PDF i SketchUp; import bitmap BMP/JPG/TIF/GIF/PNG. Eksport rysunku do obsługiwanych formatów wektorowych i PDF; eksport modelu STL oraz obrazów podglądu. Przy imporcie należy uwzględniać ograniczenia formatu, wersji i reprezentacji, np. wektory z PDF nie są tym samym co skan. Źródła: [File Types](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/file-types/index.html), [Import Bitmap](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/import-bitmap/index.html).

### A02. Rysunek i edycja wektorowa

Tworzenie linii, polilinii, łuków, krzywych, szkiców odręcznych, okręgów, elips, prostokątów, wielokątów, gwiazd i tekstur wektorowych. Wprowadzanie wymiarów numerycznych i myszą; przyciąganie do geometrii, siatki i prowadnic; pomiary i wymiarowanie. Selekcja pojedyncza, wielokrotna i według cech; grupowanie, rozgrupowanie, kopiowanie, usuwanie, wyrównanie, przesuwanie, skalowanie, obrót, odbicie i deformowanie. Źródło: [Drawing & Layout Tools](https://www.vectric.com/products/aspire/).

Edycja węzłów i uchwytów, dodawanie/usuwanie punktów, zmiana punktu startowego i kierunku, rozcinanie, zamykanie i łączenie końców. Łączenie linią, krzywą lub przesunięciem punktów; przycinanie nożyczkami, wydłużanie, dopasowywanie łuków i krzywych, upraszczanie. Walidacja duplikatów, przecięć i wad wektorów. Źródło: [Node Editing](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/node-editing-mode/index.html).

Offset otwartych i zamkniętych krzywych, narożniki ostre/zaokrąglone, scalanie i odejmowanie obszarów, granica wektorów, nakładanie/rozplatanie, zaokrąglenia zwykłe, dog-bone i T-bone. Szyk prostokątny, kołowy i kopie wzdłuż krzywej. Źródło: [Offset Vectors](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Offset%20Vectors/index.html).

### A03. Napisy, bitmapy, warstwy i układ produkcyjny

Napisy z fontów systemowych i fontów jednoliniowych, wysokość, rozstaw liter i wierszy, wyrównanie i automatyczne dopasowanie. Tekst na łuku/krzywej oraz zamiana na krzywe; produkcja serii tabliczek z danymi zmiennymi. Źródło: [Create Text](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Create%20Text/index.html).

Bitmapy jako podkład, korekta jasności, kontrastu, gamma i koloru; kadrowanie według wektorów, obramowanie i wektoryzacja. Warstwy z nazwą, kolorem, widocznością, blokadą i przenoszeniem elementów. Biblioteka clipartów 2D/3D. Źródła: [Layer Management](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Layer%20Management/index.html), [Bitmap Import](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/import-bitmap/index.html).

Nesting rzeczywistych kształtów na arkuszach lub w granicy: odstęp wynikający z narzędzia i luzu, margines, dozwolone obroty i odbicia, części w otworach, liczba kopii, wypełniacze, projekty dwustronne. Wynik wiąże geometrię z arkuszem i kolejnością produkcji. Źródło: [Nest Parts](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Nest%20Parts/index.html).

### A04. Modelowanie reliefowe 3D

Tworzenie komponentów z zamkniętych wektorów: profile okrągłe, kątowe, płaskie, gładkie i własne. Sterowanie wysokością bazową, kątem i ograniczeniem wysokości. Łączenie komponentów przez dodawanie, odejmowanie i scalanie. Drzewo komponentów, poziomy, kolejność, widoczność i własności materiału. Źródło: [Create Shape](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Create%20Shape/index.html).

Przeciągnięcie przekroju między dwiema prowadnicami, wiele przekrojów i zmienne skalowanie; wyciągnięcie i przeplatanie profili po krzywych. Obrót profilu i tworzenie kształtów Turn and Spin. Źródła: [Two Rail Sweep](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Two%20Rail%20Sweep/index.html), [Extrude and Weave](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Extrude%20and%20Weave/index.html), [Turn and Spin](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Turn%20and%20Spin/index.html).

Komponent z jasności bitmapy, tekstury, płaszczyzna zerowa, komponent z widocznego modelu i utrwalenie złożenia. Skalowanie wysokości, przesunięcie reliefu, pochylenie i wygaszanie, emboss, draft, zastępowanie powierzchni poniżej poziomu i przycinanie poziomów. Źródło: [Component from Bitmap](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/create-component-from-bitmap/index.html).

Rzeźbienie pędzlem: dodawanie, usuwanie, wygładzanie, rozmazywanie, mieszanie i sterowanie siłą/rozmiarem; wygładzanie komponentów. Wycinanie, dzielenie i czyszczenie fragmentów; granice i przekroje z modelu. Źródło: [Sculpting](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Sculpting/index.html).

Import wielu komponentów i modeli, pozycjonowanie/orientowanie modelu dla obróbki jednostronnej, dwustronnej lub obrotowej. Dzielenie na warstwy do materiału o ograniczonej grubości oraz segmentowanie dużych modeli na części. Eksport STL. Źródło: [3D Segmenting](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Segment%203D%20Model/index.html).

### A05. Obróbka 2D i 2.5D

Profil po, wewnątrz i na zewnątrz krzywej, głębokość startowa i docelowa, wiele zejść, kierunek frezowania, kompensacja, naddatek, kolejność, mostki, rampy i wejścia/wyjścia. Otwarty lub zamknięty kontur. Źródło: [2D Profile](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/uiProfileMachineForm/index.html).

Kieszenie rastrowe i offsetowe, wyspy, kąt rastra, naddatek, profil końcowy, wiele narzędzi do wybierania resztek i rampy. Źródło: [Pocketing](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/uiPocketMachineForm/index.html).

Wiercenie pojedyncze i peck z kontrolą wycofania oraz obsługa drill bank w płatnym Advanced Machining Module. Frezowanie gwintów z parametrami średnicy, skoku i głębokości. Źródła: [Drilling](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Drilling%20Toolpath/index.html), [Thread Milling](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/ThreadMillingStrategy/index.html).

Fazowanie, żłobienie/fluting, teksturowanie i szybkie grawerowanie. Profilowanie wkładek i kieszeni inlay z uwzględnieniem promienia narzędzia. Źródło: [Toolpath index](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/page/single-page/index.html).

### A06. Obróbka dekoracyjna

V-carving pomiędzy granicami wektorowymi z głębokością wynikającą z szerokości i geometrii narzędzia. Ograniczenie głębokości, płaskie dno, wiele przejść i narzędzia wybierające; kolejność wektorów i ostrzenie naroży. Ścieżki można rzutować w Z na model, zachowując pierwotną głębokość poniżej jego powierzchni i ograniczenie materiałem. Źródło: [V-Carve](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/VCarve%20Toolpath%20Creator/index.html).

VCarve Inlay: osobno kieszeń i wkładka, dopasowanie z głębokością wklejenia i luzami. To odrębny proces od zwykłego profilowania inlay. Źródło: [VCarve Inlay](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/VCarve%20Inlay%20Toolpath/index.html).

Prism carving: wypukłe litery i formy ze skośnymi ściankami. Photo V-Carve: tonalny obraz realizowany rowkami o zmiennej głębokości. Sketch Carving: styl szkicowy z kontrastu bitmapy lub modelu, kontrola grubości linii, granic i głębokości. Źródła: [Prism](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Prism%20Carving%20Toolpath/index.html), [Photo V-Carve](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/PhotoVCarveStrategy/index.html), [Sketch Carving](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/SketchCarvingForm/index.html).

### A07. Obróbka modeli 3D, obrotowa i laser

Zgrubna 3D z zejściami Z, granicą obróbki, naddatkiem i strategiami wybierania. Wykańczanie 3D rastrem lub offsetem, kąt, stepover, ograniczenie obszaru i obróbka resztek. Źródła: [3D Rough](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Rough%20Machining%20Toolpath/index.html), [3D Finish](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Finish%20Machining%20Toolpath/index.html).

Moulding prowadzi przekrój wzdłuż prowadnicy, z osobnym wybieraniem materiału i kontrolą próbkowania. Projekty obrotowe obejmują import i rozwinięcie modelu, owijanie wektorów oraz ścieżek wokół osi. Nie należy utożsamiać tego z ogólnym symultanicznym frezowaniem 5-osiowym. Źródła: [Moulding](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/uiExtrudedToolpathForm/index.html), [Vector Unwrapper](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Vector%20Unwrapper/index.html).

Opcjonalny Laser Module udostępnia cięcie/wypełnienie, obróbkę obrazu i grawerowanie szkicowe. Wymaga odpowiedniego modułu i postprocesora. Nie jest automatycznie funkcją każdej instalacji Aspire. Źródło: [Laser Cut and Fill](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Laser%20Cut%20-%20Fill/index.html).

### A08. Narzędzia, ścieżki, symulacja i produkcja

Baza narzędzi z grupami, geometrią, parametrami skrawania, jednostkami i ustawieniami materiał/maszyna; narzędzia standardowe i profilowe. Źródło: [Tool Database](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Tool%20Database/index.html).

Drzewo ścieżek: tworzenie, edycja, kopiowanie, usuwanie, widoczność, kolejność, przeliczanie, szablony, dobór wektorów według cech, szyki i scalanie. Podział pracy na kafle dla części większych niż pole maszyny. Źródło: [Tiling](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/toolpath-tiling-manager/index.html).

Podgląd usuwania materiału, odtwarzanie i reset symulacji, kolor narzędzia/wycięcia i materiału, podgląd wybranych lub wszystkich operacji, obraz wyniku. Szacowanie czasu z uwzględnieniem posuwów i współczynnika maszyny. Arkusze ustawień. Źródło: [Preview Toolpaths](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Preview%20Toolpaths/index.html).

Postprocesory do sterowań CNC, konfiguracja maszyny i eksport pojedynczych lub połączonych ścieżek, zmiany narzędzi, jednostki i rozszerzenie pliku. Gadgets rozszerzają automatyzację; dostępność zależy od wersji i platformy. Źródła: [Post-Processor Content](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/post-processor-content/index.html), [Vectric Gadgets](https://gadgets.vectric.com/).

Aspire 12.5 dodaje m.in. edycję tekstu, węzłów, zaokrągleń i przycinanie w widoku 3D, podgląd Sketch Carving oraz ulepszenia wizualizacji materiału. Katalog należy aktualizować po zmianie wersji referencyjnej. Źródło: [Aspire](https://www.vectric.com/products/aspire/).

## 3. Audyt fundamentu OpenMill

### 3.1. Architektura

| Moduł | Rzeczywista odpowiedzialność |
|---|---|
| `openmill-core` | geometria trójkątowa parry3d/nalgebra, import, narzędzia, materiał, projekt, strategie, kinematyka A/C, SDF i weryfikacja |
| `openmill-post` | sześć postprocesorów, posuw G93/G94, obsługa operacji i zmian narzędzi |
| `openmill-sim` | kolizje narzędzia i oprawki oraz prymitywy symulacji |
| `openmill-ui` | aplikacja desktopowa egui/wgpu, symulacja GPU, biblioteki, zapis i generowanie w tle |

### 3.2. Istniejące funkcje

| ID | Funkcja bazowa | Stan i granice |
|---|---|---|
| OM01 | STL ASCII/binarny, 3MF | B; geometria do CAM jest siatką, nie modelem parametrycznym |
| OM02 | Półfabrykat prostopadłościenny i walcowy | B; `MeshFile` w definicji projektu ma zastępczą implementację prostopadłościenną — C |
| OM03 | Pozycja XYZ, reset i centrowanie | B; brak ogólnego edytora brył CAD |
| OM04 | 3+2 Indexed, 4+1 Indexed | B; rastry w położeniu indeksowanym |
| OM05 | Adaptive Clearing | C; warstwowy raster z krokiem od kąta zaangażowania, nie pełne trochoidy |
| OM06 | Pocket Clearing | C; uproszczona reprezentacja kieszeni i raster |
| OM07 | Contour Parallel | B; poziomowe kontury siatki |
| OM08 | Surface Normal 5-Axis | B; wzory Parallel/Scallop/Spiral/Rotary, lead i tilt |
| OM09 | Swarf 5-Axis | C; ograniczony model powierzchni prostokreślnych |
| OM10 | Geodesic Parallel | C; przybliżenie powierzchniowe, nie pełny solver geodezyjny CAD |
| OM11 | 5-Axis Pencil Tracing | B/C; wykrywanie wklęsłych styków na siatce |
| OM12 | 5-Axis Drilling | B; cykle drill/counterbore/peck/chipbreak/bore i lista otworów |
| OM13 | Tapping | B; kierunek gwintu i tryb rigid/floating |
| OM14 | Thread Milling | B; liniowo aproksymowana helisa, gwint wewnętrzny/zewnętrzny |
| OM15 | Simultaneous 4-Axis | B; obecne w kodzie, pominięte w liczbie strategii w README |
| OM16 | Simultaneous 5-Axis Roughing | B/C; warstwowy raster z ograniczonym pochyleniem |
| OM17 | Naddatki, kierunek, zakres Z, spring pass, cusp height | B/C; część pól zastrzeżona na przyszłość, filtrowanie Z wymaga oceny ciągłości |
| OM18 | Wejścia i wyjścia plunge/ramp/arc | B; wspólne przekształcenia po generacji |
| OM19 | Automatyczne otwory/kieszenie i wybór ściany | B/C; heurystyki siatkowe, nie rozpoznawanie cech STEP |
| OM20 | Dziewięć geometrii narzędzia, oprawki, presety, chłodziwo | B; biblioteka JSON, podgląd profilu, własny kod po zmianie |
| OM21 | Biblioteka maszyn i kinematyka table-table | B; zakresy XYZ/A/C, pivot, jednostki, offset, postprocesor |
| OM22 | LinuxCNC, GRBL, Fanuc, Mach3, Mach4, Centroid | B; rzeczywiście sześć, README wymienia głównie trzy |
| OM23 | Generacja w tle i anulowanie | B/C; anulowanie między operacjami, nie w środku strategii |
| OM24 | Widok planu i symulacja wokselowa GPU | B; marching cubes, ghost/X-ray i znaczniki kolizji |
| OM25 | Weryfikacja i szacowanie czasu | B/C; limity z IK, posuwy, próbki oprawki; nie pełna analiza ciągłej objętości wszystkich kolizji |
| OM26 | JSON, OMP, autosave, undo/redo | B; cechy wykryte w UI nie są osobnym polem `Job`; nie wszystkie dane opisane w README są utrwalane |
| OM27 | Raport HTML i eksport obrobionego półfabrykatu STL | B |
| OM28 | Edytor grafiki, tekst, nesting, reliefy, V-carving | P; brak w bazie |

Źródłem tej tabeli są lokalne pliki `job.rs`, `model.rs`, `import/`, `strategies/`, `verify.rs`, `openmill-post/src/lib.rs`, `openmill-ui/src/app/`, `generate.rs`, `bundle.rs`. Stare README nie jest dowodem poprawności funkcji. Wyniki faktycznych uruchomień i znalezione błędy opisuje osobny `RAPORT_TESTOW_PL.md`.

## 4. Specyfikacja docelowego produktu

### 4.1. Projekt i dane (PRJ)

1. **PRJ01 B/P** — projekt z jednoznaczną wersją schematu, jednostkami wewnętrznymi mm, układami WCS, półfabrykatem, modelem, grafiką i uporządkowanymi operacjami.
2. **PRJ02 B/P** — JSON do integracji oraz samowystarczalny OMP z modelem, grafiką i parametrami. Odtworzenie projektu nie może wymagać oryginalnej ścieżki obrazu.
3. **PRJ03 B/P** — cofanie/ponawianie, odzyskiwanie i zapis atomowy; po zmianie geometrii lub parametrów ścieżka staje się nieaktualna i wymaga przeliczenia.
4. **PRJ04 P** — arkusze, strony obróbki, nesting, szablony projektu/operacji, zmienne i powiązania z grafiką.
5. **PRJ05 B/P** — każdy błąd zawiera operację, przyczynę i sposób poprawy; błędne parametry nie mogą być zastępowane po cichu domyślnymi.

### 4.2. CAD 2D/3D (CAD)

1. **CAD01 P** — kompletny zestaw A02/A03 z selekcją, warstwami, przyciąganiem i jednostkami. Dane wejściowe muszą zachować skalę i topologię.
2. **CAD02 P** — fonty systemowe i jednoliniowe, tekst po krzywej, zamiana na obrysy i seryjne tabliczki.
3. **CAD03 N/P** — import PNG/JPEG/BMP, próg jasności, odwrócenie, rzeczywisty rozmiar, pozycja i obrót; kolejne etapy: pełna wektoryzacja obrysów z wyspami, redukcja węzłów, edycja i krzywe Béziera.
4. **CAD04 P** — reliefy i komponenty A04, warstwy wysokości, operacje add/subtract/merge, rzeźbienie, sweep, extrude, tekstury, przekroje i segmentowanie.
5. **CAD05 B/P** — zachowanie importowanych źródeł; oddzielenie geometrii konstrukcyjnej od siatki podglądu i siatki obliczeniowej.

### 4.3. CAM (CAM)

1. **CAM01 B** — zachować wszystkie 14 bazowych strategii OpenMill i sześć postprocesorów.
2. **CAM02 P** — dodać rodziny A05–A07: prawdziwy profil 2D, kieszeń z wyspami, mostki, fluting, tekstury, moulding, inlay, prism, photo/sketch carving i rest machining.
3. **CAM03 N/P** — bieżąca nowa strategia „Projected V-Carve” tworzy zmienną głębokość z zachowawczego pola odległości od tła bitmapy, następnie prowadzi raster. Pełny V-carving zamkniętych obrysów, medial axis, narożniki i wybieranie płaskiego dna są osobnym wymaganiem P.
4. **CAM04 B/P** — narzędzie, geometria, obroty, posuw skrawania/zagłębiania, chłodziwo, zejścia, naddatki, granice, kierunek, tolerancja, przejścia i wysokość bezpieczna.
5. **CAM05 P** — szablony z regułami wyboru geometrii, kafelkowanie, nesting, scalanie zgodnych operacji i optymalizacja przejazdów.
6. **CAM06 B/P** — symulacja materiału, oprawki i mocowania; raport naddatku/podcięcia i statystyki czasu, długości, liczby przejść i zmian narzędzi.
7. **CAM07 P** — moduł lasera jako oddzielne rozszerzenie z profilem mocy/prędkości i właściwym postprocesorem.

## 5. Import STEP (STEP)

### Wymagania bieżące

| ID | Wymaganie i kryterium odbioru |
|---|---|
| STEP01 N | Okno importu przyjmuje `.step`/`.stp`, bez względu na wielkość liter |
| STEP02 N | Parser Open CASCADE odczytuje STEP z bryłami/powierzchniami; błąd odczytu lub brak geometrii kończy import komunikatem |
| STEP03 N | Jednostki źródłowe są konwertowane do mm przez jądro CAD; test porównuje znany wymiar |
| STEP04 N | Tessellacja uwzględnia położenia elementów złożenia i orientację ścian; CAM otrzymuje trójkąty |
| STEP05 N | Konfigurowalna tolerancja liniowa i kątowa, dodatnie wartości, ograniczenie rozmiaru wyniku |
| STEP06 N | Import nie uruchamia komend zawartych w pliku, nie używa interpolowanej komendy powłoki; pliki tymczasowe są unikalne i sprzątane |
| STEP07 N | Jawna zależność Python + cadquery-ocp; wykrywanie lokalnego środowiska lub wskazanego interpretera, czytelny komunikat gdy brak zależności |
| STEP08 N | OMP zapisuje źródłowy STEP; ponowne otwarcie używa tego samego importera |
| STEP09 N | Nieudany import pozostawia poprzedni model i jego metadane; udany usuwa nieaktualne ścieżki i wykryte cechy |
| STEP10 P | Drzewo złożenia, wybór brył, kolory, nazwy, B-rep w pamięci, identyfikatory powierzchni, rozpoznawanie cech i leczenie geometrii |

Bieżący import STEP dostarcza siatkę do istniejącego silnika. Nie jest edytorem parametrycznym ani bezpośrednim frezowaniem powierzchni NURBS. Docelowy adapter B-rep nie powinien wymagać zmiany interfejsów postprocesorów.

## 6. Obraz → V-carve → powierzchnia zakrzywiona (PROJ)

### 6.1. Przebieg użytkownika

1. Zaimportuj model STL/3MF/STEP i ustaw pozycję, półfabrykat oraz maszynę.
2. Dodaj operację „Projected V-Carve”, wybierz frez typu Chamfer/Engraving z rzeczywistym kątem wierzchołkowym i średnicą końcówki.
3. Wczytaj obraz; ustaw próg/odwrócenie, szerokość w mm, rozstaw linii, pozycję XY i obrót. Ustaw maksymalną głębokość oraz maksymalne zejście na przejście.
4. Wybierz rzutowanie pionowe na górną powierzchnię albo obróbkę na płaszczyźnie odniesienia; ustaw wysokość bezpieczną, krok próbkowania i limit nachylenia powierzchni.
5. Wygeneruj, obejrzyj ścieżkę 3D, uruchom symulację, zweryfikuj i wyeksportuj kod wybranego sterowania.
6. Zapisz OMP; ponowne otwarcie odtwarza obraz z parametrów operacji i źródłowy model.

### 6.2. Geometria i parametry

- **PROJ01 N** — bitmapa przechowywana w parametrach operacji jako maska odcieni szarości wraz z wymiarem w pikselach; rozdzielczość i liczba próbek są limitowane. Biel to tło, czerń to obszar grawerowania. Jawny próg i odwrócenie.
- **PROJ02 N** — raster ma jawną skalę mm/piksel, zgodną proporcję obrazu i odwrócenie osi Y z obrazu do układu maszyny. Translacja i obrót odbywają się w XY przed raycastem.
- **PROJ03 N** — każdy czarny odcinek w wierszu jest oddzielną ścieżką. Dwuwymiarowa transformata odległości wyznacza odległość `D` do środka najbliższego białego piksela, również poza obrazem. Przy kroku piksela `s`, zachowawczy promień wynosi `r = max(0, D − sqrt(2)/2) * s`. Dla efektywnej szerokości `w=2*r`, średnicy końcówki `t` i kąta wierzchołkowego `α`: `d = max(0, (w − t)/(2*tan(α/2)))`. Głębokość zmienia się wzdłuż ścieżki; jest ograniczana parametrem maksymalnym, a przekroczenie geometrii frezu jest odrzucane. To przybliżenie rastrowe z marginesem od tła.
- **PROJ04 N** — zbyt wąski rowek dla płaskiej końcówki zgłasza błąd; narzędzie innego typu, niepoprawny kąt, ujemne/NaN parametry lub zerowy posuw są odrzucane.
- **PROJ05 N** — rzut w kierunku −Z wybiera najwyższe trafienie siatki. Wysokość końcówki wynosi `z_powierzchni − d`. To pionowa głębokość, nie stała głębokość mierzona normalnie.
- **PROJ06 N** — punkt bez trafienia, powierzchnia zbyt stroma lub zejście poniżej dna modelu kończą generowanie błędem; nie powstaje łącznik tnący przez dziurę ani poza modelem.
- **PROJ07 N** — próbki na długich odcinkach mają ograniczony krok. Każdy osobny rowek/przejście zaczyna się dojazdem na bezpiecznym Z, zagłębieniem z posuwem i kończy pionowym wycofaniem przed ruchem XY.
- **PROJ08 N** — wielokrotne zejścia respektują maksymalny przyrost głębokości; wszystkie ruchy jałowe są powyżej maksimum modelu i półfabrykatu.
- **PROJ09 N** — orientacja narzędzia w bieżącej strategii pozostaje +Z, kompatybilna z obróbką 3-osiową. Nie należy interpretować jej jako 5-osiowego grawerowania po normalnych.
- **PROJ10 P** — rzutowanie z dowolnej płaszczyzny, stała głębokość normalna, orientacja po normalnej z lead/tilt, ograniczenia IK i kolizje całej obwiedni frezu.
- **PROJ11 P** — prawdziwe owijanie UV/cylindryczne z kontrolą szwu, rozciągnięcia i odwzorowania szerokości. To oddzielny tryb od rzutu Z.
- **PROJ12 P** — kompensacja bryły frezu na krzywiźnie, adaptacyjne próbkowanie błędu cięciwy, obróbka ścian/undercut i wybór powierzchni przy wielokrotnych przecięciach.

Raster szerokościowy jest pierwszą użyteczną implementacją obrazu do rowków V o zmiennej głębokości. Nie zachowuje wszystkich narożników jak pełny solver obrysowy Aspire. Na krzywiźnie rzut Z zmienia rzeczywistą szerokość mierzoną po powierzchni; dokładne zachowanie szerokości wymaga PROJ10–12. Symulacja i weryfikacja nie zastępują testu technologicznego.

## 7. Integracja, wydajność i niezawodność

| ID | Wymaganie |
|---|---|
| INT01 B/N | Nowe strategie przechodzą przez wspólny dispatch, worker, podgląd, symulację i postprocesory |
| INT02 N | Parametry nowej strategii dekodowane z błędem, bez cichego resetu do domyślnych |
| INT03 N | Zmiana parametrów obrazu nie wymaga trzymania zewnętrznego pliku; zapis i odczyt są zgodne |
| INT04 N | Import obrazu/modelu jest transakcyjny: najpierw walidacja i odczyt, potem zmiana projektu |
| INT05 B/P | Kolejka generacji, anulowanie wewnątrz operacji, postęp, identyfikacja generacji zapobiegająca przyjęciu starego wyniku |
| INT06 N/P | Limity pikseli, punktów i tolerancji chronią przed niekontrolowaną alokacją; docelowo budżet pamięci i cache geometrii |
| INT07 P | STEP w osobnym procesie roboczym z postępem i anulowaniem, aby duży model nie blokował GUI |
| INT08 B/P | Windows jako środowisko testowane; docelowo Linux/macOS i pakiety zawierające zależności |

## 8. Plan testów i kryteria odbioru

### T01. Baza

Uruchomić dotychczasowe testy wszystkich czterech crate'ów przed zmianami, zachować surowy log, liczbę i wynik. Następnie build/check całego workspace. Nie uznawać analizy statycznej za wykonany test ani testów CPU za sprawdzoną symulację GPU.

### T02. Import STEP

Plik poprawny: prostopadłościan o znanych wymiarach, krzywizna walca, wiele brył z przesunięciem, jednostki mm i cale. Negatywne: uszkodzony/niedostępny/pusty STEP, brak OCP, niepoprawna tolerancja. Odczyt przez ścieżkę i przez bajty OMP, nazwa Unicode/spacje; wielokrotny import nie współdzieli plików tymczasowych.

### T03. Bitmapa i V-carve

Obraz biały, czarny, kilka odcinków, otwory/białe przerwy, różne szerokości i znane kąty 60°/90°. Sprawdzić obliczoną głębokość, ograniczenie geometrią, płaską końcówkę, skalę, Y, obrót, próg i odwrócenie. Odrzucać nieprawidłowe rozmiary maski i parametry niefinitywne. Przejścia wielogłębokościowe nie przekraczają dopuszczalnego zejścia.

### T04. Projekcja

Płaszczyzna pozioma, rampa, zakrzywiony walec; porównać `z+d` z oczekiwaną wysokością. Próbkowanie pośrednie musi wykrywać krzywiznę i brak podłoża. Geometria z otworem, stroma ściana, wyjście poza model i zbyt mała wysokość bezpieczna muszą zwracać błąd. Sprawdzić dojazd/wycofanie, brak przecinania pustych obszarów i poprawny posuw wejścia.

### T05. Integracja

Nowa operacja przechodzi JSON/OMP, dispatch i generację w tle. Wygenerowane ścieżki przechodzą przez sześć postprocesorów w obsługiwanej konfiguracji. Eksport wyłączonej operacji jest pomijany. Nieudany import nie podmienia metadanych. Istniejące projekty i strategie zachowują zgodność.

### T06. Ocena wyniku

W raporcie oddzielić testy zaliczone, błędy bazowe naprawione, ograniczenia środowiska i testy niewykonane. Kryterium dostarczenia bieżącej zmiany: brak regresji bazowych testów, nowe testy STEP/projekcji zakończone powodzeniem, kompilacja aplikacji oraz instrukcja instalacji/importu. Uruchomienie rzeczywistej maszyny CNC i pełne pokrycie Aspire są poza zakresem tej zmiany.

## 9. Etapy dalszego rozwoju

Szczegółowa kolejność, zależności, sposób wykonania, pokrycie katalogu i kryteria odbioru znajdują się w [PLAN_REALIZACJI_PL.md](PLAN_REALIZACJI_PL.md). Istniejący importer STEP i rastrowy Projected V-Carve są punktem wyjścia opisanym w raporcie testów.

1. **M0 — stabilna podstawa:** poprawne przekształcenia ruchów, dokument projektu, układy współrzędnych, migracje, historia oraz biblioteka narzędzi/materiałów/maszyn.
2. **M1 — główny przebieg użytkowy:** nieblokujący STEP, geometria 2D, profil/kieszeń, wektoryzacja obrazu, obrysowy V-carve i zweryfikowana projekcja Z na zakrzywiony model; pakiet Windows.
3. **M2 — projektowanie i dekoracyjny CAM:** pełniejszy edytor 2D, tekst, podstawowe reliefy, inlay, prism, photo/sketch, moulding i pozostałe narzędzia.
4. **M3 — modelowanie i produkcja:** zaawansowane komponenty, rzeźbienie, sweep/weave, segmentowanie, nesting, arkusze, kafle, szablony i obróbka dwustronna.
5. **M4 — zaawansowane powierzchnie:** zweryfikowana wieloosiowość, kontakt pełnego frezu, projekcja normalna i mapowanie cylindryczne/UV dla opisanych maszyn.
6. **M5 — rozszerzenia:** laser, automatyzacja, współdzielone biblioteki, dodatkowa wymiana danych, transmisja do sterownika i rozwój dystrybucji; odbierane jako oddzielne podprojekty.

Każdy etap ma osobny zestaw testów geometrycznych i projektów referencyjnych. Priorytetem jest poprawna geometria i jawne ograniczenia, następnie wygoda pracy i szybkość.
