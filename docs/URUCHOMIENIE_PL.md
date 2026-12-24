# Uruchomienie i nowe funkcje OpenMill

## Gotowe środowisko w tym folderze

Kod znajduje się w `OpenMill-main/OpenMill-main`. W tym katalogu zainstalowano lokalnie Rust oraz `.venv-step` z Open CASCADE. Instalacja nie zmieniała systemowego PATH.

Uruchom z katalogu projektu:

```powershell
./scripts/run.ps1
```

W Eksploratorze plików możesz otworzyć `Start-OpenMill.bat`. Launcher domyślnie kompiluje i uruchamia szybką wersję zoptymalizowaną (**Release**) oraz zapisuje diagnostykę w `openmill.log` (tryb Debug uruchomisz przez `launch.bat --debug` albo `./scripts/run.ps1`). Wersję Release z PowerShell uruchomisz również przez `./scripts/run.ps1 -Release`.

## Na innym komputerze

W paczce przenośnej uruchom `openmill.exe` z rozpakowanego katalogu. Do importu STEP potrzebne jest także środowisko Pythona z zależnościami z `scripts/requirements-step.txt`. Polecenia kompilacji poniżej dotyczą wersji ze źródeł.

Zainstaluj Rust i odpowiedni toolchain Windows, Python 3.11/3.12 oraz sterownik GPU obsługujący wgpu. Następnie:

```powershell
python -m venv .venv-step
./.venv-step/Scripts/python.exe -m pip install -r scripts/requirements-step.txt
cargo build -p openmill-ui
cargo run -p openmill-ui
```

STEP wymaga `cadquery-ocp==7.8.1.1.post1`; STL, 3MF i obrazy działają bez Pythona. Importer szuka `.venv-step` w projekcie, katalogu roboczym lub obok programu. Własny interpreter można wskazać przez `OPENMILL_PYTHON`. Linux/macOS: `.venv-step/bin/python`.

Open CASCADE jest osobną zależnością z własną licencją. Przy dystrybucji binarnej należy dołączyć wymagane informacje licencyjne OCCT/OCP i ich zależności; lokalne środowisko programistyczne nie jest samodzielnym instalatorem.

## Gotowy przykład

Wybierz **File → Open Project (.omp)** i otwórz `examples/projected-vcarve/demo.omp`.

Przykład zawiera poziomy walec zaimportowany z STEP, bitmapę liter OM, frez V 90°, operację i ustawienia demonstracyjnej maszyny. W **Operations** wybierz operację, następnie **Generate Toolpath** albo generowanie wszystkich operacji. Wygenerowane ścieżki można obejrzeć w planie i symulacji. Przygotowane pliki NC dla sześciu sterowań są w tym samym folderze. Parametry maszyny i narzędzia trzeba dopasować do rzeczywistego stanowiska przed użyciem kodu na CNC.

Przykład można odtworzyć:

```powershell
cargo run -p openmill-post --example projected_vcarve
```

## Import STEP

**File → Import Model (STL/3MF/STEP)** przyjmuje `.step` i `.stp`. Open CASCADE przelicza jednostki na mm i tworzy siatkę trójkątową dla istniejącego CAM. Import obejmuje powierzchnie krzywe i położenia wielu brył, ale nie udostępnia edycji B-rep ani drzewa złożenia.

Domyślna tolerancja liniowa to 0,05 mm, a kątowa 0,2 rad. Ustaw je przed importem w panelu CAM / STEP. Po zmianie tolerancji zaimportuj model ponownie, żeby zobaczyć nową siatkę. Przy odczycie OMP siatka powstaje ze źródła według ustawień zapisanych w projekcie. Import modelu z menu działa w tle. W trakcie odczytu, tworzenia siatki i sprawdzania modelu możesz wybrać **Anuluj**.

Limity wynoszą 256 MiB źródła i 2 mln trójkątów. W Windows osobny proces tworzenia siatki ma limit 2 GiB. W Linuksie ograniczona jest przestrzeń adresowa. Gdy import przekracza limit, podziel model lub zwiększ tolerancję po sprawdzeniu wymaganej dokładności.

W **Cechy 3D → Wskaż ścianę** użyj **Shift + klik** na modelu STEP. Program podświetli trójkąty ściany, a w dzienniku pokaże numer bryły, numer ściany i rodzaj powierzchni. Kreska oznacza brak jednoznacznego przypisania do bryły. Numery dotyczą bieżącego importu. Wskazanie w tym trybie nie ogranicza obszaru obróbki.

## Import 3MF

OpenMill odczytuje siatki, składniki i kopie z listy `build` w jednym pliku modelu wewnątrz archiwum. Współrzędne przelicza na mm. W starszych plikach bez `build` używa obiektów nadrzędnych. Zapisz złożenie w jednej części modelu, jeśli składniki są w osobnych plikach.

## Zapis projektu i eksport NC

### Łuki G02 i G03

W **Maszyny → Post-Processor** wybierz GRBL, FluidNC albo LinuxCNC. Zaznacz **Łuki G02/G03 w XY (0,01 mm)** i kliknij **Użyj w projekcie**. Opcja jest domyślnie wyłączona. Przed eksportem sprawdź podgląd w **Symulacja i NC**. Ustawienie zapisuje się w OMP.

Dla 2D Profile i 2D Pocket postprocesor próbuje zastąpić co najmniej pięć kolejnych ruchów liniowych łukiem do 90°. Zachowuje stałe Z i posuw. Polecenia G17, G90, G91.1 i G94 określają płaszczyznę XY, bezwzględne punkty końcowe, środek I/J względem początku i posuw na minutę. Odchyłkę od polilinii CAM ogranicza mniejsza z wartości 0,01 mm i tolerancji operacji. Dokładność rysunku, ustawienia sterownika i mechanika maszyny pozostają niezależne.

G1 pozostaje przy braku dopasowania, w ruchach ze zmianą Z, programach obrotowych, przy własnych komendach operacji lub zmiany narzędzia i w zadaniach z kontrolą resztek projekcji. Kontrola NC próbuje łuk z odchyłką cięciwy do 0,0005 mm i uwzględnia ekstrema X/Y. Widok CAM nadal pokazuje polilinię. Krótszy plik nie gwarantuje krótszego cyklu.

- Zapisz projekt jako `.omp`, aby przenieść model, relief i jego obrazy w jednym pliku. Zapis `.json` może utworzyć obok projektu plik modelu `model-*.stl`, `model-*.3mf` lub `model-*.step`. Przenoś wtedy oba pliki razem.
- Eksport NC wymaga ścieżek dla każdej włączonej operacji. Po wygenerowaniu sprawdź je w zakładce **Symulacja i NC**. W tej zakładce możesz przełączyć operację i przejść do ruchu kliknięciem wiersza programu.
- W symulacji wybierz **Opcje → Czas NC**, aby odtwarzać ruchy według czasu z karty ustawczej. Początkowa zmiana narzędzia lub dojazd z poprzedniej operacji może zatrzymać wskaźnik na 0% przy rosnącym liczniku sekund. Wartość ×1 odpowiada nominalnemu czasowi bez przyspieszeń. Suwak nadal wybiera punkt ścieżki. Domyślnie działa szybki podgląd.
- Wybór punktu zerowego w **Ustawieniach** stosuje ten punkt w podglądzie i eksporcie NC. Starsze projekty po otwarciu nadal wyznaczają współrzędne NC od zera modelu. Wybierz na nowo punkt zerowy, jeśli program ma używać bazy na półfabrykacie.

W **Obróbce CAM** kliknij **Pokaż wynik obróbki**, żeby obejrzeć gotową powierzchnię. W menu **Widok** dobierzesz materiał podglądu, powiększysz miejsce frezowania i włączysz pomiary, model odniesienia lub kolory operacji. Po zatrzymaniu symulacji możesz włączyć również widok frezu.

## Najazdy i odjazdy

Dla strategii obsługujących wspólne wejścia w sekcji **Wejście / Wyjście** możesz ograniczyć przebieg osi narzędzia na najazdach i odjazdach do prostokąta XY półfabrykatu. Opcja jest domyślnie wyłączona i zapisywana w OMP. Kontrola uwzględnia połączenie z torem cięcia. Nie obejmuje promienia frezu, otworów ani dokładnego kształtu półfabrykatu. Pionowy lub zerowy odcinek przy połączeniu nie wyznacza kierunku XY. W takim przypadku zmień wejście albo wyłącz wspólne najazdy.

## Biblioteka narzędzi

- **Import v1** wczytuje z JSON narzędzia z przypisaniami T dla nazwy maszyny projektu. Pozostawia pozostałe numery w projekcie. Konflikt z używanym narzędziem lub kalibracją Z przerywa cały import. Numer T użyty w operacji, w tym do czyszczenia lub wykańczania, jest chroniony przed zmianą i usunięciem.
- Dla tego samego materiału parametry maszyny mają pierwszeństwo przed ogólnymi. W operacji wybierz preset, aby skopiować obroty, posuw roboczy, posuw wgłębny i chłodzenie. Sam import zachowuje lokalne ustawienia operacji. Zejście i krok boczny są wskazówkami do ustawienia strategii.
- Zmiany narzędzi po imporcie zapisz w OMP. **Export v1** zapisuje magazyn projektu dla aktualnej maszyny i dostępne parametry. Zachowaj źródłową bibliotekę wielu maszyn w osobnym pliku.
- Dla frezu V podaj pełny kąt wierzchołka w stopniach, dla stożkowego kąt na stronę. W **Dovetail** podaj wysokość podcięcia wzdłuż osi i kąt od osi. W starszych projektach sprawdź te dwa pola przed generowaniem ścieżek. Wcześniejsza wersja inaczej interpretowała szerokość w obliczeniach i w podglądzie.

## Własny obraz na modelu

1. Zaimportuj model i ustaw materiał oraz pozycję.
2. W bibliotece narzędzi utwórz **Chamfer Mill**. Ustaw średnicę, długość części roboczej i **Included angle** — pełny kąt wierzchołka, np. 90°. Do drobnej grafiki użyj końcówki o średnicy 0 lub odpowiednio powiększ obraz.
3. Dodaj operację **Projected V-Carve**, wybierz to narzędzie i naciśnij **Import engraving image**.
4. Obsługiwane są PNG/JPEG/BMP. Obraz jest pomniejszany do maks. 512×512 bez powiększania małych obrazów; przezroczyste tło staje się białe. Dane trafiają do projektu, więc oryginalny plik obrazu nie jest potrzebny przy ponownym otwarciu.
5. Ustaw **Width**, **Origin X/Y**, **Rotation**, próg i ewentualnie odwrócenie. Pozycja jest lewym dolnym narożnikiem obrazu przed obrotem. Y obrazu zostaje poprawnie odwrócone względem współrzędnych maszyny.
6. **Max depth** ogranicza głębokość, **Step down** — zejście na przejście. **Row step** określa odstęp wierszy rastra w pikselach; 1 daje największą gęstość.
7. Pozostaw **Project onto upper 3D surface (Z)**. **Sampling step** określa maksymalny odstęp próbek, **Max surface slope** odrzuca zbyt strome fragmenty. **Clearance above stock** jest dodawane nad najwyższą powierzchnią modelu/półfabrykatu.
8. Wygeneruj ścieżki. Brak podłoża, przekroczenie głębokości, zbyt wąski detal lub niewłaściwy frez powodują czytelny błąd. Ścieżki są unieważniane po zmianie projektu. Nowa strategia ma własne bezpieczne wejścia; wspólne dodatkowe leads należy wyłączyć.
9. Obejrzyj plan i symulację, wykonaj **Verify**, potem eksport. Zapisuj **OMP**, aby zachować model i osadzoną grafikę razem.

Wyłączenie projekcji generuje grawerowanie na płaszczyźnie **Reference Z**.

## Projekt 2D · wektoryzacja bitmap

1. W **Projekt 2D → Trasowanie bitmapy** zaimportuj oryginalny PNG, JPEG lub BMP. Dłuższy bok ma maksymalnie 1024 px. Przy ponownym otwarciu dawnego OMP pozostaje osadzona rozdzielczość. Aby odzyskać detale, ponownie zaimportuj oryginał. Oddzielny import do obróbki rastrowej zachowuje limit 512 px.
2. Dla czarnej plecionki na białym tle wybierz **Automatycznie** i sprawdź **Motyw → Ciemny**. Jeśli pojawia się ramka wokół całego obrazu, sprawdź polaryzację. Program pozostawia możliwość celowego zaznaczenia tła.
3. **Wygładź łukami i krzywymi Béziera** rozpoznaje pełne koła, elipsy o osiach zgodnych z siatką bitmapy oraz półkola z prostą średnicą. Obrót całej bitmapy obraca też łuki. Pozostałe obrysy są wygładzane lokalnie z użyciem odcinków i krzywych Béziera. Panel zlicza oba rodzaje krzywych. Ten sam mechanizm działa przy trasowaniu wielokolorowym.
4. **Automatycznie** stosuje 1 px, **Drobne detale** 0,8 px bez usuwania drobin. Przy 0 px zachowane są krawędzie pikseli po progowaniu i odszumianiu. Dopasowanie idealnego łuku wymaga odchyłki nie większej niż wybrane wygładzenie i maksymalnie 0,85 px. Program odrzuca zmianę przecinającą obrysy lub zmieniającą zagnieżdżenie otworów. Panel podaje przybliżony odpowiednik tolerancji w mm.
5. Porównaj oryginał i kontury, sprawdź prześwity i otwory, następnie wybierz **Utwórz kontury** lub **Zaktualizuj kontury**. Przelicz powiązane operacje CAM. Krzywe rysunku i kołowe ruchy G02/G03 to oddzielne funkcje.

### Trasowanie kolorowe

Ustaw szerokość całego obrazu, wybierz od 2 do 12 kolorów łącznie z tłem i kliknij **Trasuj wielokolorowo**. **Pomiń tło** usuwa kolor tylko wtedy, gdy zajmuje ponad połowę pikseli brzegu bitmapy. Przy podziale 50/50 oba kolory pozostają. Jeżeli motyw zajmuje większość brzegu, wyłącz tę opcję. Wypełnianie drobnych otworów obejmuje tylko pominięte tło.

Każdy zachowany kolor trafia na osobną warstwę. Żółta obwódka oznacza zaznaczenie, a środek linii pokazuje kolor warstwy. **Wyczyść zaznaczenie** ukrywa obwódkę. Szerokość obrysów może być mniejsza od szerokości obrazu o usunięte marginesy tła.

Jeżeli kolor przekroczy limit 100 000 krawędzi, import zgłosi błąd przed dodaniem warstw. Spróbuj zmniejszyć rozdzielczość lub usunąć drobiny. Limit rysunku wynosi 10 000 obiektów. Otwórz ponownie OMP, aby sprawdzić zapisane warstwy. SVG zachowuje ich kolory obrysu.

### Optymalizacja przejazdów G0

Polecenie dotyczy zaznaczonej operacji. Po usunięciu zaznaczenia obejmuje operacje z wygenerowanymi ścieżkami. Aplikacja zachowuje wynik wyłącznie przy skróceniu obliczonego dystansu przejazdów. Nie zastępuje skośnego najazdu pionowym zagłębieniem i pomija m.in. obróbkę z kontrolą resztek, częściowe obrysy i cykle gwintowania. Przed eksportem sprawdź kolejność oraz prześwity w symulacji. Krótszy dystans G0 sam w sobie nie potwierdza krótszego cyklu.

## Projekt 2D · od rysunku do serii tabliczek

1. Wybierz widoczną, odblokowaną warstwę. W **Rysunku wektorowym** można dodawać punkty myszą albo wpisywać X i Y. Przytrzymanie Alt wyłącza przyciąganie. **Prowadnice i wymiary** pozwalają ustawić linie odniesienia. Po dwóch kliknięciach narzędzia **Zmierz** wybierz **Zapisz wymiar**. Wymiar zachowuje współrzędne punktów z chwili pomiaru.
2. Przeciągnięcie ramki wybiera całe obiekty. Ctrl i kliknięcie zmieniają zaznaczenie. Włącz **Edytuj węzły** i kliknij węzeł prawym przyciskiem, aby rozciąć, domknąć albo odwrócić ścieżkę. Do przycięcia kliknięciem wskaż najpierw obiekt do zmiany, potem z Ctrl obiekty tnące. Wynik przycięcia jest polilinią. Ctrl+Z cofa zmianę.
3. W **Trasowaniu bitmapy** można pokazać podkład i wybrać **Edytuj obraz i kadr**. Zaznacz w menu kadrowania zamknięty obiekt z widocznej warstwy. Kadr zachowuje jego kształt z chwili wyboru. Po zatwierdzeniu konturów paczka OMP przechowuje obraz źródłowy w skali szarości i ustawienia trasowania.
4. W **Tekst i fonty** wpisz treść. Dla napisu po krzywej zaznacz obiekt z jedną ścieżką i wybierz **Po zaznaczonej krzywej**. Aby zmienić utworzony napis, użyj **Wczytaj zaznaczony napis**. Ponowne generowanie zastępuje ręczne poprawki węzłów. OMP przechowuje użyte znaki zewnętrznego fontu. Jeśli potrzebujesz kolejnych znaków, wczytaj plik fontu.
5. W **Tabliczki i arkusze** ustaw wzór `{nr} - {nazwa}`. Wklej tabelę z nagłówkiem `nazwa` i jedną wartością w każdym kolejnym wierszu. Sprawdź wielkość arkusza, odstępy i marginesy. **Sprawdź dane** pokazuje przykładowe napisy i liczbę arkuszy. **Utwórz serię** dodaje geometrię na odrębnych warstwach. Przełączanie arkuszy steruje widocznością warstw serii. Rozmiar półfabrykatu i operacje CAM pozostają bez zmian.

W **Eksport → Rysunek 2D w mm** wybierz widoczne obiekty lub zaznaczenie. SVG zachowuje łuki i krzywe oraz dopasowuje stronę do rysunku. DXF zachowuje współrzędne w milimetrach i zapisuje polilinie z tolerancją dokumentu. PNG ma rozdzielczość 300 dpi. Wariant **Do druku** tworzy samodzielny plik HTML z rysunkiem wektorowym. Przy wydruku wybierz 100% i wyłącz dopasowanie do kartki. Prowadnice oraz wymiary pomocnicze pozostają w OMP.

## Dokładny zakres algorytmu

Implementacja stosuje raster z głębokością wyliczoną z odległości od tła. Tworzy grawerunek frezem V o zmiennej głębokości, ale nie jest pełnym obrysowym V-carvingiem Aspire z osią medialną, ostrzeniem narożników i wybieraniem resztek. Margines od białych pikseli jest zachowawczy; jakość zależy od rozdzielczości i odstępu wierszy.

Rzutowanie wybiera najwyższą powierzchnię w kierunku −Z, zachowuje pionową głębokość i pionową oś frezu. Nie zachowuje stałej szerokości mierzonej po zakrzywionej powierzchni; nie obejmuje podcięć, projekcji po normalnych ani mapowania UV. Weryfikacja jest próbkowana i nie zawiera pełnej kompensacji kontaktu całej bryły frezu na krzywiźnie. Dokładniejszy tryb normalny/UV opisano w specyfikacji jako dalszy rozwój.

## Testy

W Windows polecenie `./scripts/package-windows.ps1 -SkipBuild -AuditOnly` tworzy paczkę z istniejącego Release w pamięci, odczytuje manifest i sprawdza każdą sumę SHA-256. Plik ZIP w `dist` pozostaje bez zmian. Bez `-AuditOnly` skrypt zapisuje paczkę, zastępując poprzedni ZIP. Z katalogów `machines`, `tools` i `examples` dołączane są wyłącznie pozycje z [listy zasobów](../scripts/windows-assets.txt). Przy dodawaniu przykładu do wydania dopisz jego ścieżki względem katalogu projektu, po jednej na wiersz, używając separatora `/`. Zmiany lokalne w wymienionych plikach także trafią do ZIP.

```powershell
./scripts/test.ps1 -Step
```

Przełącznik `-Step` uruchamia również testy wymagające Open CASCADE, oznaczone w kodzie jako `ignored` dla instalacji bez Pythona. Skrypt uruchamia osobno testy dokumentacji. Bez tego przełącznika testowany jest silnik bez zewnętrznego backendu CAD.

Pełny zakres produktu: `SPECYFIKACJA_PL.md`. Wyniki i ograniczenia testów: `RAPORT_TESTOW_PL.md`.

## Porządki w `target/` i optymalizacja profilu dev (2026-12-11)

- **Czyszczenie starych artefaktów:** zamknięto 9 osieroconych bezokienkowych procesów `openmill.exe` i usunięto tymczasowy katalog `target/audit/` (11 316 MB) oraz stary, rozrośnięty `target/debug/` (26 768 MB, m.in. 217 plików `.exe` ze starszymi hashami i 4 kopie `openmill-before-*.exe`).
- **Odchudzenie profilu `dev` w `Cargo.toml`:** dodano `debug = "line-tables-only"` w `[profile.dev]` oraz `debug = 0` w `[profile.dev.package."*"]` (zamiast pełnych symboli DWARF GCC dla wszystkich zależności).
- **Domyślny launcher w Release:** `launch.bat` (wywoływany przez `Start-OpenMill.bat`) uruchamia teraz `cargo run --release --locked -p openmill-ui` (a `launch.bat --debug` zachowuje tryb debugowy).
- **Zmierzony efekt:** łączny rozmiar `target/` spadł z **39,35 GB** do **2,76 GB** (`2829,0 MB`: `target/debug` `1558,9 MB`, `target/release` `1270,1 MB`), a rozmiar debugowej binarki testowej UI spadł z ~373 MB do **109,2 MB** (Release `openmill.exe`: **39,1 MB**).
