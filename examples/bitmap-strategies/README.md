# Cztery sposoby grawerowania tej samej bitmapy


## Kontrola resztek w Outline V-Carve

Otwórz [kopułę](rest-dome.omp), [pochyłość](rest-incline.omp) lub [walec](rest-cylinder.omp). W **CAM** kliknij **Generuj wszystkie ścieżki**. Na dole widoku wybierz **T3** dla frezu V90 lub **T6** dla ostrzejszego V75. **Wszystkie** przywraca oba kolory, a **Dojazdy** pokazują także ruchy szybkie, wejścia pionowe i wycofania. Filtr dotyczy tylko podglądu CAM. Przejdź do symulacji i ustaw 100%, żeby obejrzeć wynik obu faz.

Przy włączonej projekcji z kompensacją zaznacz **Wykończ resztki drugim frezem V**, wybierz drugi ostry frez o mniejszym kącie i ustaw **Maks. resztka**. W przykładach limit wynosi 0,10 mm, a odstęp ścieżek 0,06 mm. Program pomija zmianę narzędzia, kiedy już potwierdził wymagany wynik. Jeśli po wykończeniu nadal zostaje za dużo materiału lub brakuje potwierdzenia pokrycia, generowanie kończy się błędem. Przy eksporcie program ponawia kontrolę z użyciem zaokrąglonych współrzędnych NC. Bez włączonego wykończenia próg służy wyłącznie do ostrzegania.

[Projekt z dwiema operacjami](sequence.omp) pokazuje wpływ kolejności. T6 pozostawia materiał, a T3 go zbiera. Kontrola uwzględnia wcześniejsze włączone operacje od początku programu. Jeżeli brakuje ich aktualnych ścieżek, wygeneruj wszystkie. Znaleziony punkt podaje dolną granicę resztki w tym miejscu. Potwierdzenie dla całego obrysu wymaga osobnego sprawdzenia powierzchni. Wynik może pozostać nierozstrzygnięty, np. po wyczerpaniu limitu obliczeń.

| Powierzchnia | Maksimum na próbkach po T3 | Po T3 i T6 |
|---|---:|---:|
| Pochyłość | 0,1600 mm | 0,0845 mm |
| Kopuła | 0,1761 mm | 0,0849 mm |
| Walec | 0,1460 mm | 0,0814 mm |

Skrypt liczy najniższe położenie stożka na całych odcinkach G1 z pliku NC. Dla obrysu 6 × 2 mm po wykończeniu porównuje wynik z nominalnym dnem w 481 601 punktach co 0,005 mm. Do wyniku dodaje poniżej 0,0089 mm na błąd między próbkami. Na płaszczyźnie wystarczył T3 z resztką 0,060 mm. Próby dotyczą zamkniętego modelu jako półfabrykatu i pionowej osi +Z. Nie obejmują ugięcia maszyny, bicia frezu ani tolerancji wykonania narzędzi. Projekty służą do symulacji.

```powershell
$stamp = Get-Date -Format yyyyMMdd-HHmmss
python examples/bitmap-strategies/check_sequence.py "target/audit/sequence-$stamp" --run target/release/openmill.exe
python examples/bitmap-strategies/check_rest.py "target/audit/rest-$stamp" --run target/release/openmill.exe
```

## Kontrola chwytu i oprawki

```powershell
$out = "target/audit/assembly-" + (Get-Date -Format yyyyMMdd-HHmmss)
python examples/bitmap-strategies/check_assembly.py $out --run target/release/openmill.exe
```

Skrypt generuje cztery osobne projekty. Przy prześwicie wymaga sprawdzenia wszystkich bloków na siedmiu postprocesorach bez niepewnych ruchów. W kolejnych próbach krótki wysięg powoduje kontakt oprawki z występem, szeroki chwyt uderza w ten sam występ, a naddatek 15 mm sięga chwytu nad płytą. Dla każdej kolizji skrypt wymaga odmowy eksportu oraz pliku `assembly-contacts.json` z częścią narzędzia, punktem ścieżki, współrzędnymi i blokiem programu. Pliki służą wyłącznie do prób w symulacji.

## Projekty bitmapowe

Obraz 24 × 24 px zawiera dwa kwadraty o jasności 0 i 96 na białym tle. Wymiary grafiki to 6 × 6 mm. Każdy projekt używa ostrego frezu V 90°.

| Projekt | Co sprawdzić w symulacji na 100% |
|---|---|
| [Raster na płycie](raster.omp) | Próg 100 obejmuje oba kwadraty. W środku obu pól głębokość dochodzi do 0,4 mm. Białe tło pozostaje nieobrobione. |
| [Projekcja na STL](project.omp) | Ten sam raster na powierzchni Z 5. Maksymalna głębokość 0,4 mm daje Z 4,6. Dodatkowe punkty wynikają z podziału odcinków przy projekcji. |
| [Photo V-Carve](photo.omp) | Linie równoległe co 0,5 mm. Czerń daje głębokość 0,4 mm, szarość około 0,268235 mm, biel 0,05 mm zgodnie z ustawionym minimum. |
| [Sketch Carve](sketch.omp) | Krawędzie schodzą do 0,35 mm, kreskowanie do 0,2 mm. Ciemniejsze pole otrzymuje drugą rodzinę kresek. |

W **Obróbka CAM** można wybrać **Raster V-Carve · 2D / 3D**. Dla pustej płyty wybierz **Płaszczyzna 2D**. Projekcja wymaga modelu. Photo i Sketch są dostępne w oknie dodawania operacji od trybu Zaawansowany. Po pierwszym imporcie obrazu program dopasowuje go do 80% dostępnej szerokości lub wysokości, zachowując proporcje. Po zmianie położenia albo obrotu można ponownie użyć przycisku **Dopasuj i wyśrodkuj**. Skontroluj głębokość, narzędzie i posuwy przed wygenerowaniem ścieżek.

## Powtórzenie prób

W katalogu głównym projektu po zbudowaniu Release uruchom w PowerShell poniższe polecenia. Wymagane są Python z NumPy, działający podgląd GPU i polskie komunikaty. Katalog wyników musi być nowy.

```powershell
$out = "target/audit/bitmap-" + (Get-Date -Format yyyyMMdd-HHmmss)
python examples/bitmap-strategies/check_bitmap.py $out --run target/release/openmill.exe
python examples/bitmap-strategies/check_bitmap.py "$out-geo" --geometry --run target/release/openmill.exe
```

Bez `--run target/release/openmill.exe` skrypt ponownie sprawdza istniejące wyniki. Porównuje rodzaj ruchu, XYZ i posuw w siedmiu programach metrycznych z wygenerowanymi ścieżkami. Odczytuje końcowe głębokości z GPU. W osobnych próbach kontroluje odmowę przy braku modelu do projekcji, wyjściu poza płytę, zejściu poniżej dna, przekroczeniu geometrii frezu i białym obrazie bez głębokości początkowej.

Wariant `--geometry` porównuje punkty każdego przejścia z niezależnym obliczeniem odległości do tła po zmianie skali, obrocie i odwróceniu maski. W [projekcie z pochyłym STL](ramp.omp) powierzchnia ma wysokość Z = 4 + 0,1X. Grawer sięga 0,4 mm pod tę powierzchnię w dwóch zejściach po 0,2 mm. Symulacja pokazuje większy ubytek, bo zaczyna od prostokątnego półfabrykatu o wysokości 5 mm. Trzy celowo błędne projekty sprawdzają limit pochylenia, szczelinę 0,02 mm i zbyt cienki model.

Projekcja zachowuje głębokość w pionie. Na pochyłościach wymaga osobnego sprawdzenia obwiedni frezu. Przykłady służą do kontroli symulacji i eksportu, bez odbioru na obrabiarce.

## Porównanie z obrysem wektorowym na powierzchni

W tych trzech projektach półfabrykat ma już kształt zaimportowanego modelu. Prostokąt 6 × 2 mm jest obrabiany frezem V 90° z kompensacją kształtu ostrza. Ustawiono zapas uniesienia 0,05 mm i tolerancję styku 0,01 mm. Dlatego rzeczywista głębokość jest mniejsza od teoretycznego 1 mm. Po wygenerowaniu powinny być widoczne trzy przejścia i trzy ciągi posuwu NC.

| Model | Ruchy | Największa głębokość końcówki względem powierzchni analitycznej | Z środka rowka na wyeksportowanej siatce |
|---|---:|---:|---:|
| [Płaszczyzna STL](flat.omp) | 33 | 0,940004 mm | 4,101562 mm |
| [Pochyłość STL](incline.omp) | 41 | 0,935012 mm | 3,593750 mm |
| [Walec STEP](cylinder.omp) | 45 | 0,964560 mm | 39,056572 mm |

Ostatnia kolumna to wysokość bezwzględna Z w pobliżu środka, zależna od rozdzielczości symulacji. Walec STEP jest przy imporcie zamieniany na siatkę. Porównanie z analitycznym promieniem 20 mm obejmuje też błąd tej aproksymacji.

```powershell
$out = "target/audit/outline-" + (Get-Date -Format yyyyMMdd-HHmmss)
python examples/bitmap-strategies/check_outline.py $out --run target/release/openmill.exe
```

Skrypt porównuje punkty z NC oraz położenie dna rowka w STL z pozycją końcówki. Dwie dodatkowe próby wymagają odmowy bez NC przy przerwie 0,02 mm i zbyt dużym pochyleniu.

## Wskazanie powierzchni w CAM

1. Wybierz **Outline V-Carve** i zaznacz **Rzutuj na powierzchnię 3D z kompensacją**. Domyślnie program wybiera najwyższą powierzchnię pod wzorem.
2. Naciśnij **Wskaż powierzchnię** i kliknij model. Na niebiesko widać połączony obszar. W trybach Zaawansowany i Ekspert suwak **Łączenie ścian** reguluje maksymalny kąt między sąsiednimi trójkątami. Domyślnie wynosi 10°. Klawisz Esc anuluje oczekujący wybór.
3. Cały wzór musi zmieścić się na dostępnym fragmencie tego obszaru. **Zmień powierzchnię** pozwala wskazać inny fragment, a **Automatycznie** przywraca domyślną projekcję. Po zmianie geometrii źródła lub sposobu podziału STEP na trójkąty wskaż powierzchnię ponownie.

Otwórz [dwie płyty z zaznaczoną prawą stroną](selected-right.omp), [walec STEP](selected-cylinder.omp) lub [kopułę STL](selected-dome.omp). Na dwóch płytach kliknij tę bez wzoru i spróbuj wygenerować ścieżki. Program powinien zgłosić wyjście poza wybór, mimo że obie powierzchnie mają identyczne nachylenie.

```powershell
$out = "target/audit/selection-" + (Get-Date -Format yyyyMMdd-HHmmss)
python examples/bitmap-strategies/check_outline.py $out --select --run target/release/openmill.exe
```

Wariant `--select` wskazuje model przez rzut punktu do widoku kamery i obsługę kliknięcia. Zapisuje `selected.omp`, ponownie otwiera plik, sprawdza cofanie i ponawianie, generuje ścieżki i porównuje 35 plików NC z pięciu udanych prób. Trzy pozostałe próby mają zakończyć się bez NC. Wybór dotyczy spójnego fragmentu siatki po imporcie, bez odwołań do identyfikatorów powierzchni CAD. Grawerowanie od góry odrzuca obszary zasłonięte przez inny płat.
