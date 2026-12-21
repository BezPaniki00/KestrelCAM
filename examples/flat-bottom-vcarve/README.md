# Outline V-Carve z płaskim dnem i wyspą

Otwórz [demo.omp](demo.omp), przejdź do **Obróbka CAM** i wygeneruj ścieżki. W **Symulacja i NC** przesuń suwak do 100%. Na bloku 10 × 20 × 5 mm powinna zostać prostokątna wyspa o wymiarach 2 × 4 mm. Dno leży na Z 4,5 mm. T8 wybiera materiał frezem płaskim Ø1,5 mm, T3 wykańcza ściany i resztki frezem V 90° z ostrym końcem.

[Zapis ścieżek](toolpaths.json) i siedem programów NC w tym katalogu to dane do analizy symulacji. W przykładzie występują dwie fazy narzędziowe i 72 ścieżki. Pliki nie przeszły odbioru na rzeczywistej maszynie.

## Obróbka częściowa dwoma narzędziami

W [przykładzie dwóch pól](partial.omp) przewężenie i oddzielna szczelina mają po 0,12 mm. Frez V 90° ma końcówkę Ø0,4 mm. W **Obróbka CAM** opcja **Obrabiaj tylko dostępne miejsca** jest w tym przykładzie włączona. W nowych operacjach domyślnie obowiązuje pełny obrys. Po wyłączeniu opcji program zatrzymuje generowanie, gdy frez nie mieści się w zadanej tolerancji.

1. Wygeneruj wszystkie ścieżki i wybierz **Pokaż wynik obróbki**. Na 100% widać dwa osobne pola. Między nimi materiał pozostaje nienaruszony.
2. Sprawdź zmianę narzędzi. T8 Ø0,6 mm wybiera dno, T3 wykańcza skosy i resztki. Poziom dna to Z 4,5 mm przy powierzchni Z 5 mm.
3. Odczytaj ostrzeżenie w CAM, panelu symulacji, karcie HTML lub komentarzu NC. Szacowane pominięcia wynoszą 1,029376 mm² u góry i 0,042459 mm² na dnie. To pola w dwóch różnych przekrojach. Ich rzuty mogą się pokrywać, dlatego nie należy ich sumować.

Kontrola próbek GPU objęła 154 526 punktów dostępnego dna. Maksymalna pozostałość wyniosła 0,015872 mm przy limicie 0,02 mm. Oddzielnie sprawdzono 354 próbki w pominiętych narożnikach. Wartości pól wynikają z geometrii planu. Nie są pomiarem objętości pozostałego materiału. Tryb częściowy działa na płaszczyźnie. Całkowity brak miejsca na wymagane dno nadal zatrzymuje generowanie.

## Próby kątów, limitów i figur

Z katalogu głównego projektu uruchom wersję Release z polskimi komunikatami. [Skrypt](angle_matrix.py) wymaga Pythona z NumPy, działającego GPU i pustej ścieżki docelowej dla każdej serii. Pliki OMP tworzy na podstawie lokalnego [demo.omp](demo.omp). Dla każdej próby używa osobnego katalogu ustawień. Programy NC służą wyłącznie do porównania wyników.

```powershell
$stamp = Get-Date -Format yyyyMMdd-HHmmss
$scriptPath = "examples/flat-bottom-vcarve/angle_matrix.py"
$appPath = "target/release/openmill.exe"
python $scriptPath "target/audit/angles-$stamp" --run $appPath
python $scriptPath "target/audit/figures-$stamp" --patterns --run $appPath
python $scriptPath "target/audit/partial-$stamp" --partial --run $appPath
```

W celu ponownej analizy zapisanych danych zastąp `--run $appPath` opcją `--check`, zachowując ścieżkę poprzedniej próby. Bez tych opcji skrypt tylko przygotuje projekty. Do sprawdzeń uruchom Pythona z włączonymi asercjami.

| Zestaw | Oczekiwany wynik |
|---|---|
| Szczelina, pierścień i pierścień z płaskim dnem dla 30°, 60°, 90°, 120° | 12 poprawnych projektów. W pierścieniach końcówki mają odpowiednio Ø0, Ø0,2, Ø0,4 oraz Ø0,1 mm. |
| Głębokość dokładnie 1 mm oraz dno 0,50096 mm | 2 poprawne projekty. Głębokości odczytane z NC wynoszą 1,0000 i 0,5009 mm. |
| Zbyt mały limit operacji, średnica i długość ostrza | 3 odmowy. Wymagany 1 mm przekracza każdą z badanych granic o 0,002 mm. |
| Szczelina 0,12 mm i ostre narożniki dla końcówki Ø0,2 mm | 2 odmowy. W pierwszej próbie brakuje miejsca w całym obrysie, w drugiej tylko we fragmentach. |
| Trzonek na granicy kontaktu z modelem | 1 odmowa eksportu, ponieważ nie można potwierdzić odstępu. |
| Opcja `--patterns` | 6 poprawnych projektów z ostrym frezem 90°. Litery O, A, R z odcinków, gwiazda, klin i cztery zagnieżdżone prostokąty. |
| Opcja `--partial` | 5 poprawnych projektów i 4 odmowy. Próby przewężenia dla kątów 60°, 90°, 120°, dwie fazy, pierścień bez pominięć, pełny obrys, brak miejsca, limit głębokości i niedostępne dno. |

Dla 20 poprawnych projektów skrypt porównuje punkty, numery narzędzi, ruchy G0/G1, poziomy kolejnych zejść i siedem programów metrycznych. Odczytuje z GPU wszystkie próbki końcowej powierzchni. W szczelinie i pierścieniu odniesieniem jest odległość od brzegu podzielona przez tangens połowy kąta frezu, ograniczona przez szerokość końcówki i zadane dno. Dla wielokątów sprawdzana jest odległość od najbliższego odcinka z wypełnieniem parzystym. Szczyt między próbkami może różnić się od próbkowanego maksimum o połowę przekątnej komórki dla frezu 90°. Dopuszczalny błąd głębokości w próbkach wynosi 0,005 mm. Dla operacji z płaskim dnem dopuszczalna wysokość resztki wynosi 0,02 mm.

## Odtworzenie pomiaru na Windows

W katalogu głównym projektu po zbudowaniu wersji Release wykonaj w PowerShell poniższe polecenia. Skrypt wymaga Pythona 3.11 z NumPy.

```powershell
$out = "target/audit/floor-" + (Get-Date -Format yyyyMMdd-HHmmss)
$env:OPENMILL_SMOKE_PREVIEW_DEPTHS = '1'
try {
    $app = Start-Process -FilePath ./target/release/openmill.exe -WindowStyle Hidden -Wait -PassThru -ArgumentList '--smoke-test','examples/flat-bottom-vcarve/demo.omp',$out
    if ($app.ExitCode -ne 0) { throw "OpenMill zakończył test z błędem" }
    python examples/flat-bottom-vcarve/check_floor.py $out
} finally {
    $env:OPENMILL_SMOKE_PREVIEW_DEPTHS = $null
}
```

[Kontrola dna](check_floor.py) dotyczy tylko tej geometrii, numerów narzędzi i układu współrzędnych. Porównuje ruchy XYZ i narzędzia w siedmiu programach metrycznych. Sprawdza obwiednię frezu względem wyspy i zewnętrznych ścian. Dla siatki o kroku 0,005 mm dolicza połowę przekątnej komórki do odległości od toru narzędzia. Do oszacowania maksymalnej wysokości resztek wykorzystuje wyłącznie odcinki na końcowym poziomie dna. Następnie odczytuje osobno głębokości próbek z podglądu GPU. Oba wyniki muszą się mieścić w tolerancji 0,02 mm. Kontrola nie uwzględnia bicia narzędzia, ugięcia ani dynamiki maszyny.
