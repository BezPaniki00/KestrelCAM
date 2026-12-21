# OpenMill — analiza specyfikacji i plan realizacji

Wersja 1.0, 6 listopada 2026. Dokument planuje kolejne prace; opisane poniżej etapy nie zostały przez samo utworzenie planu wdrożone.

Realizacja została rozpoczęta. [Bieżący stan kodu, testów i pozostałych prac](STATUS_REALIZACJI_PL.md) opisuje poprawki E0 oraz wdrożoną podstawę E1; pozostałe punkty tego planu nadal są wymaganiami do wykonania.

Podstawa:

- [Specyfikacja produktu](SPECYFIKACJA_PL.md).
- [Szczegółowy katalog Aspire 12.5](ASPIRE_12_5_KATALOG_FUNKCJI_I_NARZEDZI_PL.md): 31 działów i 640 punktów obejmujących funkcje, parametry, odmiany oraz częściowo powtarzające się ustawienia.
- [Dotychczasowy audyt i raport testów](RAPORT_TESTOW_PL.md).
- Aktualne źródła czterech modułów Rust oraz importera STEP.

## 1. Decyzja o kolejności

Najpierw stabilizujemy podstawę i dostarczamy kompletny przebieg **obraz → edytowalne obrysy → obrysowy V-carve → rzut na zakrzywiony STEP → symulacja i sprawdzenie → kod NC**. Następnie rozszerzamy CAD, reliefy i produkcję. Dokładne grawerowanie po normalnych i UV wymaga osobnej warstwy geometrii i walidacji wieloosiowej.

Kolejność wynika z zależności: narzędzia i trwałe dane projektu są potrzebne strategiom; obrysy i poprawne offsety są potrzebne V-carvingowi; pełna geometria frezu i przejścia są potrzebne wiarygodnej projekcji oraz symulacji. Poszczególne panele interfejsu powstają razem z działającym silnikiem danej funkcji.

640 punktów katalogu nie oznacza 640 niezależnych zadań. Powtarzające się wybory narzędzia, wysokości i pola posuwu będą miały wspólną implementację. Odbiór będzie prowadzony według zdolności użytkowych i testów, z odnośnikiem do punktów katalogu.

## 2. Wnioski z porównania specyfikacji z kodem

| Obszar | Obecny stan | Konsekwencja dla planu |
|---|---|---|
| Silnik CAM | 15 dostępnych strategii po ostatnim rozszerzeniu, w tym strategie uproszczone | zachować zgodność projektów i wyniki referencyjne; rozwijać stopniowo |
| Postprocesory | sześć implementacji | dodać jawne możliwości sterowania i sprawdzanie rzeczywistych wynikowych ruchów |
| STEP | Open CASCADE w Pythonie, wynik jako siatka, wywołanie synchroniczne | najpierw przenieść import poza wątek GUI; później zachowywać dane powierzchni CAD |
| Dokładność STEP | domyślna defleksja liniowa 0,05 mm | nie gwarantuje żądanej dokładności 0,01 mm z domyślnych ustawień projektu |
| Dokładność geometrii | pozycje ścieżki są f64, siatka i zapytania parry3d są f32 | oddzielić geometrię obliczeniową od renderowania i kontrolować błąd konwersji |
| V-carve z obrazu | pole odległości bitmapy i raster | zachować jako osobny tryb; dodać wektoryzację i solver obrysowy |
| Projekcja | najwyższe trafienie w −Z, pionowa oś frezu, stały maksymalny krok próbek | wprowadzić kontrolę ciągłości podłoża i rozdzielić projekcję Z, normalną oraz UV |
| Dane projektu | Job bez pełnego dokumentu CAD; parametry strategii jako nazwa i JSON | potrzebne identyfikatory, wersje schematu, selekcje geometrii, transformacje i migracje |
| Biblioteka narzędzi | geometria i presety w Tool; materiał presetu jako tekst; id powiązane z numerem T | oddzielić tożsamość frezu, zestaw skrawania i przypisanie do maszyny |
| Biblioteka geometrii | brak m.in. pełnego Form Tool, Tapered Ball Nose i geometrii zęba gwintującego z katalogu | rozwijać wspólną obwiednię frezu dla CAM, CPU, GPU i podglądu |
| Przekształcenia ścieżki | odwracanie samych punktów tnących, filtrowanie punktów Z | poprawić przed oparciem na nich nowych strategii |
| Parametry operacji | część błędów dekodowania jest zastępowana wartościami domyślnymi | domyślne wartości stosować do brakujących pól migracji, a błędne dane zgłaszać |
| Naddatki i posuwy | częściowo zdublowane między Operation i JSON strategii | ustalić źródło pierwszeństwa; rozwiązać ustawienia przed generacją i weryfikacją |
| Undo i stan modelu | historia Job oraz osobne obiekty robocze/GPU | odtwarzać całość przez jeden kontrolowany mechanizm aktualizacji stanu |
| Testy | raport opisuje 173 zaliczone testy; pełny przebieg GUI/GPU niepotwierdzony | jest baza regresji, ale potrzebne są testy interfejsu, GPU, tolerancji i integracji maszyny |

Szczególnie do sprawdzenia na początku jest `inject_stock_to_leave`: obecnie wstawia wartość operacji tylko wtedy, gdy JSON nie ma tego pola. Parametry domyślne strategii zwykle już je zawierają. Zmiana pola operacji może więc nie mieć oczekiwanego pierwszeństwa. Analogicznie posuwy do eksportu i do estymacji/weryfikacji powinny pochodzić z tego samego rozwiązanego zestawu ustawień.

## 3. Uzupełnienia potrzebne w specyfikacji wykonawczej

| ID | Doprecyzowanie | Przyjęta zasada / etap |
|---|---|---|
| D01 | Co oznacza „gotowe” | osobno implementacja, testy automatyczne, GUI/GPU, walidacja na danej maszynie; E0 |
| D02 | Jeden model jednostek i układów | mm wewnętrznie; nazwane transformacje projekt → ustawienie → WCS → maszyna; E1 |
| D03 | Dokładność całego przebiegu | budżet błędu importu, aproksymacji, generacji, projekcji i postprocesora; E0/E3/E4/E7 |
| D04 | Powiązanie operacji z geometrią | identyfikatory obiektów i rewizje źródeł; E1 |
| D05 | Warunki nieaktualności wyników | zależności od geometrii, narzędzia, materiału, ustawienia i parametrów; E1 |
| D06 | Biblioteka a operacja | geometria frezu → dane skrawania materiał/maszyna → kopia ustawień operacji; E2 |
| D07 | Rodzaje V-carvingu | raster bitmapy, obrysowy V-carve, Photo i Sketch jako osobne strategie; E6/E10 |
| D08 | Rodzaje odwzorowania powierzchni | projekcja Z, stała głębokość normalna i UV/cylinder mają jawne różne kryteria; E7/E14 |
| D09 | Kolizja a celowe grawerowanie | rozróżnić dozwolony obszar usuwania materiału, naddatek i naruszenie poza rowkiem; E5/E7 |
| D10 | Możliwości sterownika | osie, jednostki, cykle, wymiana narzędzi, TCP i posuwy sprawdzane przed eksportem; E5/E13 |
| D11 | Formaty własnościowe i usługi Vectric | osobny rejestr zależności od dokumentacji/interfejsu; E15, bez obietnicy automatycznej zgodności |
| D12 | Wielkość projektów i pamięć | zestawy wzorcowe, budżet pamięci, cache, anulowanie i pomiary na wskazanej konfiguracji; E0/E1/E3 |

Przykład budżetu dokładności: jeśli projekt wymaga `τ = 0,01 mm`, suma konserwatywnie oszacowanych błędów kolejnych przybliżeń nie może przekroczyć τ. Import z siatką o ustawionej defleksji 0,05 mm wymaga ponownej, dokładniejszej tessellacji, zapytań do powierzchni CAD albo jawnego zgłoszenia braku wymaganej dokładności. Sam zapis punktów jako f64 nie poprawia już utraconej geometrii.

## 4. Docelowa architektura realizacji

### 4.1. Zachowujemy istniejące cztery moduły

| Moduł | Plan rozbudowy |
|---|---|
| `openmill-core` | dokument projektu/CAD, geometria 2D, narzędzia, reliefy, strategie, odwzorowanie powierzchni, walidacja i kontrakty z adapterem CAD |
| `openmill-post` | opis możliwości sterownika, emisja kodu, walidacja przekształceń i testy wynikowych ruchów |
| `openmill-sim` | bryły narzędzi/oprawek, usuwanie materiału, kontrola dozwolonego obszaru obróbki i kolizji |
| `openmill-ui` | edytor 2D/3D, biblioteki, operacje, zarządzanie zadaniami, podgląd i raporty |

Nie jest potrzebne przepisanie aplikacji od początku. Nowe obszary będą wydzielane w moduły, a dotychczasowe strategie otrzymają adapter do nowych danych.

### 4.2. Model danych

- **ProjectDocument** — wersja schematu, obiekty CAD, warstwy, arkusze, komponenty, ustawienia i operacje.
- **Asset** — model/obraz/font lub inne źródło identyfikowane niezależnie od ścieżki na dysku; źródło w OMP oraz cache danych pochodnych.
- **GeometryEntity** — trwały identyfikator w ramach dokumentu, geometria i transformacja; selekcje operacji wskazują te obiekty.
- **ToolDefinition** — geometria frezu, ostrza i metadane; identyfikator niezależny od numeru T.
- **ToolAssembly** — frez, wysunięcie, chwyt i oprawka użyte w operacji.
- **CuttingData** — parametry dla `ToolId × MaterialId × MachineId`.
- **MachineToolAssignment** — przypisanie frezu/zespołu do numeru T w konkretnej maszynie.
- **Operation** — typowane parametry, selekcje, ustawienie, narzędzie i jawne lokalne nadpisania.
- **GenerationContext** — rewizja projektu, budżet tolerancji, anulowanie, postęp i rozwiązane parametry.
- **OperationResult** — ścieżka, źródłowe zależności, statystyki, ostrzeżenia i wynik weryfikacji.

Modele siatkowe i B-rep mogą współistnieć. Widok GPU jest danymi pochodnymi; nie staje się źródłem dokładnej geometrii CAD. Identyfikatory powierzchni STEP są powiązane z rewizją importu. Reimport musi odtworzyć zgodność selekcji albo wyraźnie je unieważnić.

### 4.3. Wspólny przebieg generowania

```text
Źródła i selekcje
  → walidacja jednostek, geometrii, narzędzia i parametrów
  → rozwiązanie ustawień operacji
  → geometria obróbki i kompensacja frezu
  → ścieżka strategii i podział głębokości
  → odwzorowanie na powierzchnię oraz orientacja narzędzia
  → bezpieczne łączniki, wejścia i wyjścia
  → kinematyka i geometria rzeczywistych ruchów maszyny
  → weryfikacja oraz symulacja
  → postprocesor i kontrola błędu wynikowego kodu
  → eksport z informacją o użytej rewizji
```

Kolejność nie pozwala dopisywać niezweryfikowanych wejść/wyjść już po kontroli. Ewentualne późniejsze przekształcenie ruchu wymusza ponowne sprawdzenie. Eksport używa tego samego rozwiązania posuwów, narzędzia, układów i kinematyki co weryfikacja i estymacja czasu.

## 5. Etapy i zależności

Rozmiar jest względny: **M** — średni, **L** — duży, **XL** — etap wymagający większych prac algorytmicznych i osobnych prototypów. Nie jest to oszacowanie terminów kalendarzowych.

| Etap | Zakres | Wymaga | Rozmiar | Wynik użytkowy |
|---|---|---|---|---|
| E0 | stabilizacja i kryteria jakości | stan obecny | L | wiarygodna baza i testy niebezpiecznych przejść |
| E1 | dokument projektu, układy, zapis i historia | E0 | L | jeden spójny stan aplikacji i migracje |
| E2 | biblioteka narzędzi/materiałów/maszyn | E1 | L | poprawna geometria i presety w operacjach |
| E3 | import STEP jako zadanie i warstwa CAD | E1 | L | nieblokujący import z kontrolą dokładności |
| E4 | geometria 2D i minimalny edytor | E1 | XL | edytowalne obrysy, import SVG/DXF, offsety i wyspy |
| E5 | wspólny CAM 2D/2.5D | E2, E4 | L | poprawne profile, kieszenie, zejścia i łączniki |
| E6 | wektoryzacja i obrysowy V-carve | E4, E5 | XL | obraz zamieniany na właściwy V-carve na płaszczyźnie |
| E7 | projekcja Z, kontakt frezu i odbiór przebiegu | E2, E3, E6 | XL | pierwszy kompletny przebieg na zakrzywionym STEP |
| E8 | pełniejszy CAD 2D, tekst i układ | E4, E7 | L | samodzielne projektowanie napisów i grafiki |
| E9 | model reliefowy i podstawowy CAM 3D | E1, E2, E4, E7 | XL | własne komponenty i obróbka reliefów |
| E10 | strategie dekoracyjne i pozostałe narzędzia | E5, E6, E8, E9 | XL | inlay, prism, moulding, photo/sketch, form i drag |
| E11 | zaawansowane modelowanie i rzeźbienie | E9, E10 | XL | sweep, weave, sculpt, segmenty i warstwy modelu |
| E12 | produkcja, nesting i wiele ustawień | E8, E10 | XL | arkusze, dwie strony, kafle, szablony i części meblarskie |
| E13 | walidacja i rozwój wieloosiowości | E2, E3, E5, E7 | XL | zweryfikowane 3+2/4/5 osi dla opisanych maszyn |
| E14 | głębokość normalna i odwzorowanie UV | E3, E7, E13 | XL | grawerowanie na powierzchniach z kontrolą kierunku i deformacji |
| E15 | rozszerzenia, dystrybucja i integracje | bramki odpowiednich funkcji | XL, podprojekty | laser, automatyzacja, wymiana danych i wygodna instalacja |

E2, E3 i E4 mają części niezależne po ustaleniu E1. Podobnie E8/E9 oraz późniejsze E12/E13 mogą być rozwijane jako oddzielne strumienie. Tabela określa zależności integracyjne, a nie obowiązek czekania z każdą linią kodu na zakończenie wszystkich wcześniejszych numerów.

Zależności pierwszego przebiegu użytkowego:

```mermaid
flowchart LR
    E0["E0 Stabilizacja"] --> E1["E1 Dokument i układy"]
    E1 --> E2["E2 Narzędzia"]
    E1 --> E3["E3 STEP i powierzchnie"]
    E1 --> E4["E4 Geometria 2D"]
    E2 --> E5["E5 CAM 2D"]
    E4 --> E5
    E5 --> E6["E6 Obrysy i V-carve"]
    E3 --> E7["E7 Projekcja Z i odbiór M1"]
    E6 --> E7
    E2 --> E7
```

## 6. Sposób realizacji i odbiór poszczególnych etapów

### E0. Stabilizacja obecnego programu

Realizacja:

1. Utrwalić wersje zależności, źródła i zestaw projektów wzorcowych. Dla aplikacji desktopowej włączyć kontrolowane utrzymywanie Cargo.lock.
2. Rozdzielić statusy: funkcja istnieje / testy automatyczne zaliczone / sprawdzono GUI-GPU / sprawdzono daną maszynę.
3. Naprawić `apply_direction`: odwrócić przebieg cięcia razem z poprawnym wejściem, wyjściem i otaczającymi ruchami; zachować role posuwów.
4. Zastąpić filtrowanie punktów w `apply_z_range` przycinaniem segmentów i rozdzielaniem bloków. Nie wolno łączyć punktów ruchem tnącym przez wykluczony obszar.
5. Ujednolicić pierwszeństwo naddatków i posuwów. Złe wartości parametrów zgłaszać zamiast cicho resetować.
6. Sprawdzić odtwarzanie modelu, półfabrykatu, ścieżek i GPU po undo/redo i zmianie źródła.
7. Domknąć test startu GUI i test GPU na zapisanym projekcie. Odróżniać brak możliwości przechwycenia okna w narzędziu testowym od błędu renderera.
8. Dodać początkową kontrolę zgodności eksportu z możliwościami sterownika.

Odbiór: wszystkie obecne testy nadal przechodzą; dodatkowe przypadki wykazują poprawne przejścia po zmianie kierunku i zakresu Z. Projekt odtworzony po undo ma spójny stan CPU/GPU. Nie ma eksportu z nieobsługiwanym ruchem lub niepoprawnymi danymi. GUI/GPU ma jawny wynik testu, nie domniemanie wynikające z kompilacji.

### E1. Dokument projektu, trwałe dane i historia

Realizacja:

1. Dodać wersjonowanie Job i migrator dotychczasowego JSON/OMP.
2. Wprowadzić identyfikatory obiektów, źródeł, operacji, materiałów i maszyn.
3. Oddzielić dokument użytkownika od cache siatek, ścieżek, miniatur i tekstur GPU.
4. W OMP umieszczać źródła zasobów; zamiast kopiowania dużej bitmapy w każdej operacji użyć odwołania do Asset.
5. Ujednolicić układy współrzędnych i semantykę wysokości bezpiecznych, strony i osi obrotowej.
6. Zmiany dokumentu wykonywać komendami z odwróceniem dla undo/redo. Odtwarzanie przebiega przez jeden mechanizm aktualizacji danych pochodnych.
7. Zależności i rewizje mają określać aktualność wyników bez serializacji całego obrazu/projektu w każdej klatce GUI.
8. Zapis atomowy, odzyskiwanie, przenoszenie projektu i selekcje geometrii mają działać na tych samych danych.
9. Niewdrożony jeszcze typ półfabrykatu, np. rzeczywisty MeshFile, ma być oznaczony jako nieobsługiwany zamiast cicho zastępowany innym.

Odbiór: stare przykłady otwierają się po migracji; OMP działa po przeniesieniu i usunięciu ścieżek do oryginalnych zasobów; jednostki i pozycje są zachowane; każda istotna zmiana unieważnia zależne wyniki, a zmiana zaznaczenia lub koloru widoku ich nie kasuje.

### E2. Biblioteka narzędzi, materiałów i maszyn

Realizacja:

1. Wdrożyć rozdział ToolDefinition, ToolAssembly, CuttingData i MachineToolAssignment.
2. Zmigrować obecne numery i presety; materiał opisany dawniej tekstem otrzymuje jawne przyporządkowanie.
3. Najpierw dopracować płaski, kulisty, bull-nose, V-bit, grawerski i stożkowy kulisty. Obecny TaperedMill nie jest automatycznie Tapered Ball Nose.
4. Wprowadzić jawne nazwy kątów pełnych i jednostronnych, średnic i promieni; usunąć niejednoznaczność pól przy imporcie.
5. Wspólna definicja obwiedni frezu, chwytu i oprawki zasila CAM, kontrolę kontaktu, podgląd i GPU.
6. Wdrożyć zestawy materiał/maszyna, numer T per maszyna, lokalne nadpisania operacji oraz obliczanie chip load.
7. Dodać grupy, kopiowanie, import/eksport własnego jawnego formatu, metadane i wzorce nazw.
8. Zachować istniejące Lollipop, Dovetail i TaperedMill jako narzędzia OpenMill, bez wymuszania nazw z Aspire.
9. Geometrię Form, Diamond Drag i rozbudowanych frezów gwintujących dopiąć do odpowiednich procesów w E10. Model procesu laserowego powstaje w E15A.

Odbiór: ten sam ToolId może mieć inny numer T na dwóch maszynach i różne dane skrawania dla materiałów. Zmiana operacji nie modyfikuje niejawnie biblioteki. Profil frezu w CPU i GPU jest zgodny w ustalonej tolerancji, a round-trip zapisu zachowuje parametry i ich znaczenie.

### E3. STEP, zadania importu i adapter CAD

Realizacja:

1. Użyć istniejącego importera Open CASCADE; dodać asynchroniczny worker z postępem, anulowaniem, timeoutem i kontrolowanym zakończeniem procesu.
2. Udostępnić tolerancję w UI i powiązać ją z budżetem dokładności projektu.
3. Wynik importu ma zawierać metadane źródła, jednostki, rewizję, obwiednie i siatkę; kolejne rozszerzenie dodaje identyfikację brył/powierzchni i zachowanie B-rep w adapterze.
4. Ustanowić interfejs zapytań do powierzchni niezależny od szczegółów Python/OCP.
5. Uporządkować wiele brył, ich położenia oraz wybór geometrii obrabianej.
6. Ograniczać dane wejściowe i wynik, mierzyć zużycie pamięci oraz stosować limity procesu tam, gdzie pozwala platforma. Limit trójkątów po meshingu nie zastępuje kontroli pamięci samego meshera.
7. Po imporcie zbudować indeks przestrzenny i cache zapytań, nie blokując rysowania GUI.
8. Rozszerzyć testy 3MF o jednostki, instancje i transformacje; nie traktować prostego 3MF jako dowodu obsługi całego formatu.

Odbiór: walce, powierzchnie swobodne i złożenia zachowują wymiary i położenia. Anulowanie nie pozostawia częściowo podmienionego projektu. Użytkownik widzi tolerancję i status zadania. OMP zawiera dane potrzebne do ponownego otwarcia.

### E4. Geometria 2D i minimalny edytor

Realizacja:

1. Wprowadzić geometrię f64: punkty, linie, łuki, Béziery, otwarte krzywe i zamknięte regiony z wyspami.
2. Ustalić regułę wypełnienia, kierunki obrysów i tolerancje łączenia.
3. Przed pełną integracją wykonać porównawczy prototyp offsetów, operacji logicznych i przecięć. Wybrać rozwiązanie na podstawie testów trudnej topologii i kosztu integracji; nie zakładać, że obecne siatki 3D zastąpią silnik 2D.
4. Zaimplementować SVG i podstawowy DXF z jawnym zakresem obsługiwanych encji. Geometrię nieobsługiwaną raportować.
5. Dostarczyć edytor: selekcja, pozycja, rozmiar, obrót, podstawowe kształty, węzły, warstwy i undo.
6. Dodać walidację przecięć, duplikatów, niedomknięć i degeneracji.
7. Aproksymację krzywych wykonywać z ograniczeniem błędu i zachowaniem źródłowej krzywej.

Odbiór: przypadki zagnieżdżone, dotykające, prawie styczne i bardzo wąskie nie zmieniają niejawnie topologii. Import mm/cale ma poprawną skalę. Profil otwarty, obszar z otworem i wieloskładnikowy znak pozostają różnymi strukturami.

### E5. Wspólny CAM 2D/2.5D

Realizacja:

1. Dodać profile wewnątrz/zewnątrz/po linii i kieszenie z wyspami.
2. Wspólny planer przejść głębokościowych, naddatków, kolejności i bezpiecznych połączeń.
3. Dodać mostki, rampy oraz wejścia/wyjścia, ponownie sprawdzane po przekształceniach.
4. Migracja istniejących wierceń i gwintowania do wspólnego rozwiązania ustawień bez utraty dotychczasowych parametrów.
5. Zdefiniować obszar dozwolonego usuwania materiału oraz wynikający z operacji cel obróbki.
6. Postprocesor deklaruje osie, cykle, jednostki, posuwy, TCP, wymianę narzędzi i inne wymagane możliwości.
7. Testować kod wynikowy przez odczyt i porównanie rzeczywistych ruchów, a nie wyłącznie przez obecność napisów G0/G1.

Odbiór: kieszeń z wyspą, profil z mostkami, rampy i wiercenie generują prawidłowe ruchy bez łączników tnących przez pusty/wykluczony obszar. Sterowanie bez danej osi lub cyklu otrzymuje obsługiwane rozwinięcie albo jawny błąd.

### E6. Obraz → wektory → obrysowy V-carve

Realizacja:

1. Przetwarzanie obrazu: próg/kolory, odszumianie, skala i podgląd wyniku.
2. Trasowanie granic, rozpoznanie wnętrz i otworów, uproszczenie/dopasowanie krzywych w tolerancji.
3. Wynik jest zwykłą edytowalną geometrią 2D dokumentu.
4. Osobny solver V-carve wyznacza przebieg narzędzia i głębokość z geometrii obszaru oraz frezu. Prototyp porównuje podejścia oparte na osi medialnej/diagramie odległości i offsetach.
5. Uwzględnić ostry i płaski czubek, maksymalną głębokość, wiele zejść, narożniki oraz wyspy.
6. Płaskie dno i narzędzia wybierające korzystają z kieszeni i obróbki resztek E5.
7. Obecny raster bitmapy zachować pod jednoznaczną nazwą. Photo i Sketch pozostają oddzielnymi strategiami E10.

Odbiór: litery O/A/R, gwiazda, klin, wąska szczelina i zagnieżdżone kontury dają przewidywalne rowki dla różnych kątów i średnic końcówki. Szerokość/głębokość na figurach analitycznych mieści się w przyjętej tolerancji. Zmiana rozdzielczości bitmapy nie zmienia skali fizycznej projektu.

### E7. Projekcja Z i pierwszy kompletny przebieg

Realizacja:

1. Zastosować ścieżkę obrysowego V-carve z E6 do modelu STEP/STL.
2. Udostępnić wybór geometrii docelowej i obszaru grawerowania.
3. Kontrolować ciągłość podłoża na całych segmentach. Oprócz adaptacyjnego próbkowania analizować granice przecinanych płatów/trójkątów, aby nie przeoczyć reprezentowanego w modelu otworu węższego od kroku próbek.
4. Przy braku podłoża, uskoku lub niejednoznacznym przejściu rozdzielać ścieżkę bezpiecznym łącznikiem albo kończyć operację błędem zależnie od jawnej polityki użytkownika.
5. Użyć pełnej obwiedni narzędzia/oprawki. Celowe wycięcie rowka rozróżniać od naruszenia powierzchni poza dozwolonym obszarem.
6. Dokładność projekcji i konwersji źródła uwzględniać w budżecie tolerancji.
7. Wszystkie końcowe podejścia, wyjścia i przejazdy zweryfikować w układach maszyny.
8. Domknąć w GUI import, edycję, generację, symulację, zapis, odczyt i eksport.

Odbiór: ten sam znak na płaszczyźnie, walcu, kopule i powierzchni z przerwą; testy kolizji, granic i zapis/odczyt. Każda zaakceptowana kombinacja narzędzia i modelu ma wynik testu. Tryb nadal mierzy głębokość w Z; zachowanie szerokości po powierzchni i głębokość normalna są osobnym E14. Nie przypisujemy mu tych własności na podstawie wyglądu podglądu.

### E8. Pełniejszy CAD 2D, tekst i organizacja

Realizacja: dodać pozostałe narzędzia edycji/naprawy, fillets, dog-bone/T-bone, tekst i fonty jednoliniowe, kerning, tekst po krzywej, dopasowanie, konwersję na obrysy, szyki, deformację, wymiarowanie, kadrowanie i edycję bitmap. Następnie szablony projektu, zmienne, seryjne tabliczki, arkusze i lokalne biblioteki grafiki. Rozbudowywać import/eksport publicznych formatów według zestawów zgodności.

Odbiór: użytkownik tworzy projekt napisu i ornamentu bez zewnętrznego edytora. Edycje przechodzą przez historię; ścieżki przeliczają się po zmianie tekstu i geometrii. Fonty i formaty mają opisany zakres obsługi oraz sposób odtwarzania zasobów projektu.

### E9. Reliefy i podstawowy CAM 3D

Realizacja: model komponentów i poziomów z Add/Subtract/Merge/Low/Multiply; kształty z wektorów, bitmap i widocznego złożenia; wysokość/podstawa, tilt/fade, materiały, bake i granice. Oddzielić parametry tworzenia od próbkowanej reprezentacji wysokości. Rozdzielczość, pamięć oraz dokładność tej reprezentacji muszą mieć zdefiniowany związek z tolerancją. Dodać zgrubną i wykańczającą obróbkę reliefu z kompensacją narzędzia i resztkami. Uzupełnić rzeczywisty półfabrykat z siatki zamiast fallbacku.

Odbiór: składanie i edycja komponentów są powtarzalne po zapisie; granice i wysokości mają poprawną semantykę. Rough/finish usuwa naddatek i nie narusza powierzchni poza tolerancją. Wynik weryfikowany jest niezależnie od renderowania.

### E10. Dekoracyjny CAM i kompletowanie narzędzi

Realizacja: fazowanie, Quick Engraving, Diamond Drag, Fluting, Texture, Prism, profilowe Inlay, VCarve Inlay, Moulding, Photo i Sketch. Każda strategia korzysta ze wspólnego dokumentu, bibliotek, geometrii i łączników. Form Tool otrzymuje edytor/import profilu oraz wspólną bryłę roboczą. Rozbudować Single/Multi-Point Thread Mill o rzeczywistą geometrię zęba i ograniczenia skoku/długości. Zachować rozróżnienie procesu skrawania, przeciągania i lasera.

Odbiór: osobny wzorzec dla każdej strategii; wkładka/kieszeń są sprawdzane parami, a photo/sketch nie są tylko inną nazwą rastera progowego. Nieobsługiwana kombinacja frezu i strategii jest odrzucana przed generacją.

### E11. Zaawansowane modelowanie

Realizacja: Two Rail Sweep, wiele przekrojów, Extrude and Weave, Turn/Spin, pędzle rzeźbiące i ich presety, wygładzanie, offset, emboss/draft, clipping/replace, przekroje, segmentowanie i slicing. Operacje na dużych modelach wykonywać jako zadania; historia przechowuje sensowne komendy lub różnice bloków, zamiast całych wielkich buforów po każdym ruchu pędzla.

Odbiór: projekty wzorcowe zawierają zmienne przekroje, przeplot, rzeźbienie i rozłożenie na części. Wyniki po zapisie i ponownym przeliczeniu są zgodne z ustaloną tolerancją; zmiany rozdzielczości nie są ukrytą zmianą wymiarów.

### E12. Produkcja, nesting i wiele ustawień

Realizacja: nesting rzeczywistych kształtów, arkusze i ilości, części w otworach, dwustronność, kafelkowanie, przenoszenie ścieżek, szablony z selektorem geometrii, raporty i estymacja czasu. Zaimplementować transformacje między stronami i ustawieniami oraz reguły stocku po poprzednich operacjach. Dodać import meblarski z udokumentowanymi mapowaniami, etykiety i Drill Bank z kontrolą możliwości maszyny.

Odbiór: wieloarkuszowe zadanie bez kolizji rozmieszczonych części i z zachowanymi elementami wewnętrznymi; dwustronny projekt zachowuje pozycję po odwróceniu; program kafelkowany składa się w poprawny wynik. Integracja meblarska jest odbierana na rzeczywistych plikach wymiany, nie jedynie na obecności listy nazw dostawców.

### E13. Walidowana wieloosiowość OpenMill

Realizacja: zachować 3+2, 4+1 i obecne strategie jako bazę regresji; rozwinąć planowanie orientacji, ciągłość IK, osobliwości, limity prędkości/przyspieszeń osi, zmiany ustawienia i kontrolę oprawki/mocowań na ruchach. Dodać porównanie ruchów symulatora i postprocesora. Stopniowo poprawiać uproszczone strategie adaptive/geodesic/swarf bez deklarowania pełnej równoważności przed testami.

Odbiór: dla jawnie opisanych modeli maszyn występują zgodne wyniki FK/IK, brak niedozwolonych skoków osi i poprawne przeliczenie jednostek/posuwów. Każda kombinacja strategia–kinematyka–post ma status obsługi. Przejście testu matematycznego nie nadaje automatycznie statusu walidacji fizycznej maszyny.

### E14. Projekcja po normalnych i UV

Realizacja:

1. Najpierw stała głębokość wzdłuż normalnej na wybranym płacie, ze sprawdzaniem orientacji i kolizji.
2. Następnie lead/tilt i dopasowanie do możliwości zweryfikowanej kinematyki E13.
3. W osobnym trybie odwzorowanie cylindryczne: promień, oś, szew i pozycja wzoru.
4. Dopiero potem UV na powierzchniach ogólnych z pomiarem rozciągnięcia, kontrolą szwu i ciągłości normalnych.
5. Rozwiązać kontakt pełnego frezu i szerokość rowka po powierzchni. Przy zbyt dużej krzywiźnie, samoprzecięciu odsunięcia lub niemożliwej orientacji jawnie przerwać lub zaproponować dozwolony podział operacji.

Odbiór: odrębne testy głębokości Z, normalnej i szerokości powierzchniowej. Zamknięcie wzoru na walcu nie daje podwójnego cięcia ani skoku na szwie. Złożone powierzchnie mają raport deformacji i udokumentowane ograniczenia.

### E15. Rozszerzenia i dystrybucja — oddzielne podprojekty

- **E15A — Laser:** osobny model procesu mocy/prędkości, kerf, wypełnienia, obraz, sketch, przejścia/powtórzenia, overscan, symulacja przypalenia i właściwe możliwości postprocesora. Zależy od E2/E4/E5; nie wymaga czekania na UV.
- **E15B — Automatyzacja:** publiczne API komend dokumentu i operacji, skrypty, rejestrowane zadania oraz odpowiedniki dostarczanych gadżetów. Bazuje na E1/E8 i odpowiednich strategiach E10/E12; parser danych nie wykonuje skryptów z plików projektu.
- **E15C — Biblioteki współdzielone:** lokalny import/eksport wcześniej w E2; następnie format udostępniania, wersjonowanie, kopie, uprawnienia i tryb tylko do odczytu. Integracja z usługami zewnętrznymi wymaga ich faktycznego interfejsu, nie samego podobieństwa UI.
- **E15D — Dystrybucja i pomoc:** instalator Windows, kontrola zależności CAD, diagnostyka, dokumentacja użytkownika, skróty i przykłady; Linux/macOS dopiero po osobnej kompilacji i testach. Pierwszy pakiet Windows jest wymagany już przy kamieniu M1; to podprojekt rozwijany przez całą realizację.
- **E15E — Pozostała wymiana danych:** dodatkowe filtry, formaty producentów i formaty własnościowe. Dla CRV3D/V3M i podobnych wymagana jest osobna ocena dostępnego, udokumentowanego sposobu odczytu. Do czasu jej wyniku pozycje mają status warunkowy. Podstawą produktu pozostają własny OMP i sprawdzone formaty wymiany.
- **E15F — Wysyłanie programu do maszyny:** oddzielny adapter transmisji dla opisanych sterowników, z jednoznaczną obsługą start/stop, statusów, jednostek i zer. Eksport pliku pozostaje samodzielną funkcją. Testy transmisji wymagają zgodnej konfiguracji sprzętowej.

Odbiór każdego podprojektu osobno. Oznaczenia płatnych modułów Aspire w katalogu opisują produkt referencyjny; nie ustalają modelu płatności OpenMill.

## 7. Kamienie milowe

| Kamień | Wymagane etapy | Co można pokazać i odebrać |
|---|---|---|
| M0 — stabilna podstawa | E0–E2 | poprawne przejścia, zapis/undo, narzędzia i presety materiał/maszyna |
| M1 — cel użytkownika, wariant 3-osiowy | E3–E7 oraz podstawa M0 | bitmapa i SVG → obrysy → V-carve → zakrzywiony STEP → symulacja/weryfikacja → OMP/NC; pakiet Windows |
| M2 — projektowanie i dekoracyjny CAM | E8–E10 | tekst, grafika, podstawowe reliefy, inlay i pozostałe strategie dekoracyjne |
| M3 — modelowanie i produkcja | E11–E12 | zaawansowane reliefy, rzeźbienie, segmenty, nesting, dwie strony i powtarzalne zadania |
| M4 — zaawansowane powierzchnie | E13–E14 | zweryfikowane odwzorowanie normalne i cylindryczne/UV dla opisanych maszyn |
| M5 — rozszerzenia | podprojekty E15 | laser, skrypty, biblioteki, dodatkowe formaty i transmisja, odbierane niezależnie |

M1 nie wymaga gotowej biblioteki chmurowej, całego rzeźbienia ani wszystkich importerów. Wymaga natomiast zamknięcia pełnego przebiegu, poprawności ruchu i jawnego zakresu tolerancji.

## 8. Pokrycie wszystkich działów poprawionego katalogu

| Dział katalogu | Etapy realizacji | Uwagi |
|---:|---|---|
| 1 | E1, E8, E12 | projekt, ustawienia, arkusze i strony |
| 2 | E1, E3, E4, E8, E15D, E15E | źródła, formaty, druk; własnościowe warunkowo |
| 3 | E0, E4, E8, E11, E15D | widoki i interakcje wraz z silnikami funkcji |
| 4 | E4, E8 | rysowanie i wymiary |
| 5 | E4, E8 | węzły i naprawa |
| 6 | E4, E8, E14 | geometria, transformacje i rozwijanie |
| 7 | E8, E12 | tekst i tabliczki |
| 8 | E6, E8, E9, E10 | bitmapy, obrysy, relief, photo/sketch |
| 9 | E1, E8, E9, E12, E15C | warstwy, arkusze i biblioteki |
| 10 | E12 | nesting |
| 11 | E9 | podstawowe komponenty |
| 12 | E11 | sweep, extrude, weave i obrót profilu |
| 13 | E9, E11 | komponenty i ich modyfikacje |
| 14 | E11 | rzeźbienie |
| 15 | E11 | slicing i segmentowanie |
| 16 | E12, E13, E14, E15B | ustawienie obrotowe, wrap i gadżety |
| 17 | E1, E2, E5, E7 | wspólne ustawienia CAM |
| 18 | E5, E6, E7, E9, E10, E12, E13 | wszystkie rodziny strategii |
| 19 | E1, E5, E8, E12, E15B | ścieżki, selekcje, szablony i kafle |
| 20 | E0, E5, E7, E9, E12, E13, E15A | symulacja, kontrola, estymacja i raporty |
| 21 | E2, E15C | biblioteka lokalna i współdzielona |
| 22 | E2, E10, E15A | wszystkie rodziny narzędzi i proces laserowy |
| 23 | E1, E2, E5, E10, E15A | geometria, dane skrawania i parametry procesu |
| 24 | E2 | nazwy i metadane |
| 25 | E1, E2, E13 | materiały, maszyny i możliwości |
| 26 | E0, E5, E13, E15A, E15F | postprocesory i eksport/transmisja |
| 27 | E15A | laser |
| 28 | E12, E15E | produkcja meblarska, kompensacja i drill bank |
| 29 | E10, E12, E14, E15B | gadżety i API |
| 30 | E0, E15C, E15D, E15F | pomoc, instalacja, usługi i transmisja |
| 31 | E0–E15 | zachowanie rozróżnienia Aspire / obecny i docelowy OpenMill |

Na początku E0 powstanie rejestr wymagań z trwałym ID: źródło, funkcja, etap, zależności, kryterium odbioru, test i status. Punkty powtarzające się będą wskazywać wspólną implementację; opcje warunkowe pozostaną jawnie oznaczone.

## 9. Zestaw testów odbiorczych

| Grupa | Obowiązkowe przypadki | Dowód odbioru |
|---|---|---|
| Migracje i zapis | stare JSON/OMP, brak zasobu, przeniesienie, kilka operacji współdzielących obraz | zgodne dane po otwarciu, brak niejawnych fallbacków |
| Jednostki i układy | mm/cale, WCS, obrót i przesunięcie, dwie strony | znane punkty i wymiary w każdym układzie |
| Narzędzia | V/Engraving/Tapered Ball, naroża, form, zęby gwintów i oprawka | zgodne przekroje i obwiednie CPU/GPU/CAM |
| Geometria 2D | wyspy, otwarte krzywe, styczność, degeneracje, duplikaty | poprawna topologia i ograniczenie błędu |
| V-carve | litery z otworami, klin, narożniki, różne czubki i kąty | analityczne pomiary głębokości/szerokości, nie tylko porównanie obrazków |
| Powierzchnie | rampa, walec, kopuła, siodło, uskok, otwór węższy niż krok próbek | kontrola całego segmentu i poprawne rozdzielenie ruchu |
| Ruch | odwrócony kierunek, clipping Z, wiele bloków i wejścia | brak nieplanowanych ruchów tnących i zachowane role posuwu |
| Kolizje i materiał | celowy rowek, naruszenie poza rowkiem, chwyt, oprawka, mocowanie | rozróżnienie poprawnej obróbki i kolizji |
| Kod NC | każdy obsługiwany post/tryb, jednostki i rzeczywiste pozycje po IK | odczyt kontrolny ruchów w tolerancji i brak nieobsługiwanych poleceń |
| GUI/GPU | import, edycja, anulowanie, undo, symulacja i eksport | wykonany scenariusz na wskazanym sprzęcie oraz zgodność CPU/GPU |
| Wydajność | zestawy małe/średnie/duże o zapisanej liczbie obiektów i trójkątów | raport czasu, pamięci, responsywności i anulowania |
| Integracja sprzętowa | konkretna maszyna i konfiguracja sterownika | osobny protokół sprawdzenia; nie wynika z samego testu postprocesora |

Testy regresji i instalacji należy automatyzować. Weryfikacja interfejsu i testy sprzętowe mają własne protokoły. Liczba testów jest wskaźnikiem zakresu, a nie miarą uzyskanej zgodności z Aspire.

## 10. Pierwsza kolejka zadań do implementacji

| Kolejność | Zadanie | Główne miejsca w kodzie | Kryterium zakończenia |
|---:|---|---|---|
| 1 | utrwalenie bazy, zestawu danych i rejestru wymagań | workspace, testy, dokumentacja | odtwarzalny build i lista rozstrzygniętych zakresów |
| 2 | poprawne odwracanie kierunku | `strategies/transforms.rs`, `toolpath/leads.rs` | poprawne wejście/wyjście i posuwy po odwróceniu |
| 3 | clipping zakresu Z i podział bloków | `strategies/transforms.rs`, typy ścieżki | brak łączników tnących przez wycięty fragment |
| 4 | jednolite pierwszeństwo parametrów | `generate.rs`, `job.rs`, eksport i estymacja | naddatek/posuw w operacji daje ten sam wynik we wszystkich częściach aplikacji |
| 5 | poprawna obsługa błędnych parametrów | dispatch, edytory strategii, migracje | brak cichej zmiany złej wartości na domyślną |
| 6 | pełne odtworzenie stanu po undo i reimportach | `app/mod.rs`, `history.rs`, `file_actions.rs` | zgodność Job, geometrii i GPU oraz aktualności wyników |
| 7 | zamknięcie testu GUI/GPU i eksportu | UI, `openmill-sim`, `openmill-post` | udokumentowany przebieg i wynik na sprzęcie referencyjnym |
| 8 | schemat dokumentu, zasobów, układów i rewizji | `job.rs`, `model.rs`, `bundle.rs`, historia | stare projekty migrują i dają poprawne selekcje/pozycje |
| 9 | rozdzielenie narzędzia, danych skrawania i numeru T | `tool.rs`, `material.rs`, konfiguracje maszyn | poprawne dwa materiały i dwie maszyny dla jednego frezu |
| 10 | importer STEP jako zadanie z tolerancją | `import/step.rs`, adapter, UI zadań | GUI działa w czasie importu, anulowanie nie zmienia projektu |
| 11 | prototyp rdzenia geometrii 2D | nowy moduł geometrii i testy | wybrane rozwiązanie offsetów/operacji logicznych przechodzi trudne przypadki |
| 12 | pierwsze pionowe wycinki produktu | geometria 2D → CAM → UI → zapis | użytkownik otwiera i edytuje obrys, generuje profil i V-carve |

## 11. Sposób prowadzenia prac

- Każde zadanie obejmuje dane, silnik, integrację UI, zapis i właściwy test w zakresie, którego rzeczywiście dotyczy.
- Zmiany schematu otrzymują migrację i projekt referencyjny przed szerokim użyciem w kolejnych funkcjach.
- Algorytmy wysokiego ryzyka najpierw przechodzą mały prototyp: geometria 2D, obrysowy V-carve, kompensacja frezu na powierzchni oraz UV.
- Po zaliczeniu testów etapu nie powtarzamy szerokich testów bez nowej zmiany lub nierozstrzygniętego problemu; kolejne wdrożenia uruchamiają odpowiedni zestaw regresji.
- Kod GPU, podgląd i raport nie mogą ukrywać różnic względem geometrii wykorzystanej przez CAM.
- Nieobsługiwana funkcja ma widoczny status; nie zostaje zastąpiona podobną operacją z inną semantyką.
- Każdy kamień milowy dostarcza działający projekt demonstracyjny, instrukcję, raport testów i listę aktualnych ograniczeń.
- Terminy kalendarzowe i dobór bibliotek wymagają pomiarów prototypów oraz ustalenia zasobów wykonawczych. Kolejność i kryteria odbioru opisane tutaj obowiązują niezależnie od wielkości zespołu.
