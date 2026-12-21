# Vectric Aspire 12.5 — szczegółowy katalog funkcjonalności i biblioteki narzędzi

Stan dokumentacji: 6 listopada 2026. Zakres: publicznie udokumentowane funkcje Aspire 12.5, dostarczane gadżety oraz oficjalne moduły dodatkowe. Angielskie nazwy pozwalają odnaleźć polecenia w interfejsie. Oznaczenia: **[L]** — płatny Laser Module, **[AM]** — płatny Advanced Machining Module, **[G]** — gadżet/skrypt.

Biblioteka narzędzi jest rozszerzalna. Konkretne rekordy frezów, producentów i wartości posuwów zależą od zainstalowanych lub własnych baz. Poniżej wyszczególniono typy, pola i działanie biblioteki; wartości technologiczne dobiera się dla konkretnego frezu, materiału i maszyny. Pola warunkowe pojawiają się dla odpowiednich typów narzędzi lub strategii.

## 1. Tworzenie i konfiguracja projektu

- Nowy pusty projekt — New.
- Nowy projekt z szablonu — New from Template.
- Projekt jednostronny — Single Sided.
- Projekt dwustronny — Double Sided.
- Projekt obrotowy — Rotary.
- Szerokość materiału X, wysokość Y i grubość Z.
- Jednostki projektowania: milimetry lub cale.
- Zero Z na górze materiału albo na stole/spodzie materiału.
- Punkt bazowy XY w narożniku lub środku projektu.
- Dodatkowe przesunięcie punktu bazowego — Use Offset.
- Zmiana rozmiaru i położenia istniejącego projektu.
- Opcjonalne proporcjonalne skalowanie istniejącej grafiki przy zmianie rozmiaru materiału.
- Wybór rozdzielczości modelowania reliefu.
- Wybór wyglądu, koloru i tekstury materiału.
- Dla projektu dwustronnego: kierunek odwrócenia materiału i zarządzanie obiema stronami.
- Kopiowanie/przenoszenie elementów na drugą stronę w odpowiednich poleceniach projektu.
- Podgląd jednej lub obu stron.
- Dla projektu obrotowego: długość i średnica materiału oraz orientacja osi obrotu.
- Wybór odniesienia Z odpowiedniego dla materiału obrotowego.
- Edycja ustawień aktywnego arkusza odpowiednio do rodzaju projektu.
- Zmienne dokumentu do użycia w obsługiwanych polach liczbowych.
- Wyrażenia arytmetyczne i przeliczanie jednostek w polach obliczeniowych.
- Szablony projektu z zapisanymi ustawieniami do kolejnych zadań.
- Notatki projektu z instrukcjami i odnośnikami.
- Automatyczne otwieranie notatki przy otwarciu pliku w opisanym trybie.
- Sprawdzanie pisowni notatek i własny słownik w obsługiwanych językach.

Źródła: [projekt jednostronny](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Job%20Setup%20Single/index.html), [dwustronny](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Job%20Setup%20Double/index.html), [obrotowy](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Job%20Setup%20Rotary/index.html), [zmienne dokumentu](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/document-variables/index.html).

## 2. Pliki, import, eksport i druk

- Otwieranie, zamykanie, zapis i zapis pod nową nazwą projektu.
- Zapis jako szablon projektu.
- Numerowane wersje pliku — Increment and Save.
- Obsługa projektów CRV3D i CRV oraz szablonów CRVT3D/CRVT zgodnie z ich przeznaczeniem.
- Import wektorów, m.in. DXF, DWG, EPS, AI, SVG i PDF, z ograniczeniami danego filtra.
- Import bitmap BMP, JPG/JPEG, PNG, GIF, TIF/TIFF.
- Pobieranie treści wektorowej i obrazów z odpowiednio przygotowanego PDF.
- Rozmieszczanie stron wielostronicowego PDF na oddzielnych warstwach podczas importu.
- Import danych SketchUp w obsługiwanym trybie 2D/3D.
- Import komponentów CRV3D, 3DCLIP i V3M.
- Import modeli 3D, m.in. STL, OBJ, 3DS, siatkowego DXF i SKP.
- Orientowanie, skalowanie i ustawienie płaszczyzny podziału importowanego modelu.
- Ponowny import modelu — Re-import — z możliwością korekty ustawień.
- Import ścieżek z innych aplikacji Vectric, np. PhotoVCarve i Cut3D.
- Eksport wybranych lub widocznych wektorów do EPS, DXF, AI, SVG lub PDF.
- Zachowanie informacji warstwowej przy odpowiednim eksporcie DXF.
- Eksport modelu do STL.
- Zapis komponentów/clipartów w obsługiwanym formacie Vectric.
- Zapis obrazu podglądu modelu lub symulacji.
- Druk widoku 2D lub 3D.
- Podgląd wydruku oraz konfiguracja drukarki i strony.
- Otwieranie folderu danych aplikacji z postprocesorami, bazami, materiałami i gadżetami.

Źródła: [menu File](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/file-menu/index.html), [typy plików](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/file-types/index.html), [import 3D](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/import-a-component-or-3d-model/index.html), [Aspire — import i rysowanie](https://www.vectric.com/products/aspire/).

## 3. Interfejs, widoki i nawigacja

- Przełączanie widoku 2D i 3D.
- Jednoczesne prezentowanie widoków w dostępnych układach.
- Zakładki Drawing, Modeling i Toolpaths.
- Zmiana układu interfejsu między projektowaniem i obróbką.
- Przypinanie paneli i automatyczne chowanie zakładek.
- Powiększanie, pomniejszanie, przesuwanie i dopasowanie widoku do materiału lub selekcji.
- Obrót modelu i standardowe kierunki patrzenia w 3D.
- Sterowanie widocznością wektorów, bitmap, komponentów, ścieżek i stref zabronionych.
- Zmiana bieżącej warstwy, arkusza i poziomu komponentów.
- Linijki, siatka i prowadnice.
- Przyciąganie do siatki, punktów oraz istniejącej geometrii.
- Mierzenie i inspekcja geometrii.
- Menu kontekstowe zależne od obiektu i trybu pracy.
- Skróty klawiaturowe.
- Cofanie i ponawianie operacji.
- Wprowadzanie dokładnej wartości podczas interaktywnego przesuwania uchwytów.
- Ustawienia tolerancji, widoczności, kolorów i zachowania interfejsu dostępne w Options.
- W wersji 12.5: edycja tekstu i węzłów, przycinanie oraz zaokrąglanie również w widoku 3D.
- Interaktywna pomoc i podpowiedzi kontekstowe.

Źródła: [Options](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/options-dialog/index.html), [funkcje Aspire 12.5](https://www.vectric.com/products/aspire/).

## 4. Tworzenie geometrii 2D

- Linia i polilinia — Draw Line: punkty i odcinki zadawane myszą lub numerycznie.
- Krzywe Béziera i odcinki krzywoliniowe.
- Szkicowanie odręczne — Freehand Drawing.
- Łuk — Draw Arc.
- Okrąg — Draw Circle: środek i średnica/promień.
- Elipsa — Draw Ellipse: położenie i wymiary osi.
- Prostokąt — Draw Rectangle: położenie, szerokość i wysokość, dostępne warianty narożników.
- Wielokąt — Draw Polygon: rozmiar, liczba boków i orientacja.
- Gwiazda — Draw Star: liczba ramion i proporcje kształtu.
- Tekstura wektorowa — Vector Texture: kierunek, rozmieszczenie, długości i zmienność wzoru.
- Tworzenie granicy otaczającej wybraną geometrię — Vector Boundary.
- Wymiarowanie projektu — Dimensions.
- Tworzenie wektorów z przekroju lub granicy modelu 3D.

Źródła: [rysowanie Aspire](https://www.vectric.com/products/aspire/), [tekstury wektorowe](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Create%20Vector%20Texture/index.html).

## 5. Zaznaczanie, edycja węzłów i naprawa wektorów

- Zaznaczanie pojedynczych obiektów, wielu obiektów i obszaru.
- Selekcja otwartych/zamkniętych wektorów oraz innych kategorii dostępnych w Object Selection Tools.
- Zaznaczanie wszystkich widocznych wektorów, otwartych wektorów, duplikatów lub elementów bieżącej warstwy.
- Usuwanie obiektów oraz wyczyszczenie zaznaczenia.
- Tryb transformacji i tryb edycji węzłów.
- Dodawanie, usuwanie i przemieszczanie węzłów.
- Edycja uchwytów krzywej Béziera.
- Zmiana charakteru połączenia na gładkie lub narożne.
- Zamiana obsługiwanych odcinków między linią, łukiem i krzywą.
- Zmiana punktu początkowego wektora.
- Odwracanie kierunku wektora.
- Rozcinanie wektora w wybranym miejscu.
- Łączenie otwartych wektorów z tolerancją odległości.
- Zamykanie/łączenie prostą linią.
- Zamykanie/łączenie gładką krzywą.
- Zamykanie/łączenie przez przesunięcie punktów końcowych.
- Przycinanie interaktywne — Interactive Vector Trim.
- Przycinanie obiektów — Trim Objects.
- Wydłużanie otwartych wektorów — Extend Vectors.
- Dopasowanie łuków i krzywych — Fit Curves to Vectors.
- Redukcja nadmiarowych węzłów w ramach dopasowania krzywych.
- Sprawdzanie nieprawidłowej geometrii — Vector Validator.
- Wskazywanie problematycznych przecięć i innych wykrywanych błędów wektorów.

Źródła: [Node Editing](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/node-editing-mode/index.html), [oficjalny indeks funkcji Design](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/page/single-page/index.html).

## 6. Operacje geometryczne i transformacje 2D

- Przesunięcie — Move Selection.
- Zmiana rozmiaru — Set Size — proporcjonalna lub w jednej osi.
- Obrót — Rotate — z wybranym środkiem.
- Odbicie lustrzane — Mirror.
- Wyrównanie obiektów wzajemnie i względem obszaru pracy.
- Grupowanie i rozgrupowanie.
- Kopiowanie, wycinanie i wklejanie.
- Szyk prostokątny — Array Copy.
- Szyk kołowy — Circular Copy.
- Kopiowanie wzdłuż wektora — Copy Along Vectors.
- Deformacja obwiednią — Distort Object.
- Offset otwartych lub zamkniętych wektorów.
- Offset z ostrymi lub zaokrąglonymi narożnikami.
- Scalanie obszarów — Weld Vectors.
- Odejmowanie obszarów — Subtract Vectors.
- Operacje na nakładających się wektorach — Overlap Vectors.
- Zaokrąglenia zwykłe — Fillets.
- Podcięcia narożników typu dog-bone i T-bone.
- Rozwijanie wektorów między geometrią płaską i obrotową — Vector Unwrapper.

Źródła: [offset](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Offset%20Vectors/index.html), [Vector Unwrapper](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Vector%20Unwrapper/index.html).

## 7. Tekst i produkcja tabliczek

- Tworzenie tekstu przy użyciu fontów systemowych TrueType/OpenType.
- Fonty jednoliniowe do grawerowania.
- Wysokość tekstu i kontrola wielkości napisu.
- Wyrównanie tekstu.
- Rozstaw liter i wierszy.
- Interaktywna korekta odstępów między znakami.
- Tekst po łuku i po wybranej krzywej — Text on a Curve.
- Dopasowanie tekstu do wskazanego obszaru.
- Zamiana tekstu na edytowalne krzywe.
- Edycja istniejących obiektów tekstowych.
- Tworzenie i edycja tekstu bezpośrednio w widoku 3D w wersji 12.5.
- Produkcja serii tabliczek — Plate Production — na podstawie danych tekstowych i układu wzorcowego.

Źródło: [Create Text](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Create%20Text/index.html).

## 8. Bitmapy i wektoryzacja

- Import obrazu jako podkładu.
- Zmiana położenia, rozmiaru i orientacji bitmapy.
- Korekta jasności, kontrastu i gamma.
- Edycja wyglądu/koloru obrazu w dostępnych trybach Edit Picture.
- Zamiana na obraz czarno-biały.
- Dodawanie obramowania obrazu.
- Kadrowanie bitmapy według wybranego wektora.
- Wektoryzacja — Trace Bitmap — dla obrazu czarno-białego lub wybranych kolorów.
- Ustawienia doboru kolorów/progu i jakości trasowania.
- Ograniczanie drobnego szumu i regulacja dopasowania wynikowych wektorów.
- Wykorzystanie bitmapy do utworzenia komponentu wysokościowego.
- Wykorzystanie bitmapy w Photo V-Carve, Sketch Carving i [L] Laser Picture.

Źródła: [Trace Bitmap](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Trace%20Bitmap/index.html), [Edit Picture](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Edit%20Picture/index.html).

## 9. Warstwy, arkusze i cliparty

- Tworzenie, nazywanie, usuwanie i porządkowanie warstw.
- Kolor, widoczność i blokowanie warstwy.
- Wybór aktywnej warstwy.
- Przenoszenie i kopiowanie obiektów między warstwami.
- Filtrowanie warstw w kontekście aktywnego arkusza.
- Tworzenie i zarządzanie wieloma arkuszami.
- Aktywny arkusz z własnymi ustawieniami materiału.
- Przenoszenie/kopiowanie obiektów i ścieżek między arkuszami.
- Przeglądanie biblioteki clipartów.
- Miniatury i dostęp do folderów z komponentami.
- Wstawianie clipartu do bieżącego projektu.
- Korzystanie z bibliotek Vectric/Design & Make i własnych komponentów.
- Łączenie wielu komponentów w projekcie Aspire.
- Zapis własnych elementów do ponownego wykorzystania.

Źródła: [warstwy](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Layer%20Management/index.html), [Clipart](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Clipart%20Tab/index.html).

## 10. Nesting — rozmieszczanie części

- Automatyczne rozmieszczanie według rzeczywistego obrysu części.
- Obszar nestingu z rozmiaru arkusza albo wybranego zamkniętego wektora.
- Odstęp wynikający ze średnicy frezu.
- Dodatkowy luz między częściami — Clearance.
- Margines od granicy — Border Gap.
- Dozwolone obracanie części.
- Krok kąta obrotu podczas dopasowania.
- Opcjonalne odbicia lustrzane.
- Umieszczanie części w otworach innych części.
- Zachowanie elementów należących do jednej części.
- Liczba kopii i rozkład na wielu arkuszach.
- Części wypełniające — Filler Part.
- Nesting projektów dwustronnych z powiązaniem obu stron.
- Zachowanie lub usunięcie oryginałów po wykonaniu układu.

Źródło: [Nest Parts](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Nest%20Parts/index.html).

## 11. Tworzenie reliefów i komponentów 3D

- Tworzenie kształtu z wektora — Create Shape.
- Profil okrągły — Round.
- Profil kątowy — Angled.
- Profil gładki — Smooth.
- Płaszczyzna — Plane.
- Profil własny — Custom.
- Wysokość, wysokość bazowa i odpowiednie parametry kształtu.
- Ograniczenie lub skalowanie do określonej wysokości.
- Komponent z bitmapy — Create Component from Bitmap.
- Komponent z widocznego złożenia — Create Component from Visible Model.
- Płaszczyzna zerowa — Create Zero Plane.
- Obszar tekstury — Create Texture Area.
- Import zewnętrznych komponentów i modeli.
- Ustawianie orientacji i płaszczyzny podziału importowanej geometrii.
- Generowanie wektora granicy komponentu.
- Generowanie wektora przekroju modelu.
- Automatyczny podgląd zmian kształtu w 3D.

Źródła: [Create Shape](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Create%20Shape/index.html), [komponent z bitmapy](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/create-component-from-bitmap/index.html), [import modeli](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/import-a-component-or-3d-model/index.html).

## 12. Przeciąganie, wyciąganie i kształty obrotowe

- Two Rail Sweep: dwie prowadnice i jeden lub wiele przekrojów.
- Dodawanie, usuwanie i przemieszczanie przekrojów na prowadnicach.
- Powiązanie odpowiadających sobie węzłów prowadnic.
- Skalowanie przekroju wraz ze zmianą szerokości między prowadnicami.
- Przeciąganie pomiędzy segmentami — Sweep between Spans.
- Wypełnienie wnętrza zamkniętej prowadnicy.
- Gładkie przejścia pomiędzy przekrojami.
- Skalowanie całego wyniku do dokładnej wysokości.
- Extrude and Weave: wyciągnięcie profilu lub komponentu po prowadnicy.
- Wiele przekrojów w wyciągnięciu.
- Ostre narożniki albo gładkie przejścia w dostępnych ustawieniach.
- Rozciągnięcie komponentu do długości prowadnicy.
- Wypełnienie prowadnicy wieloma kopiami komponentu.
- Przeplatanie nad/pod na skrzyżowaniach.
- Skalowanie przeplotu i dodanie podstawy.
- Turn: obrót przekroju wokół linii łączącej jego końce.
- Spin: obrót przekroju wokół wskazanego przez narzędzie punktu końcowego.
- Nadanie nazwy, sposobu łączenia, zastosowanie i utworzenie następnego komponentu.

Źródła: [Two Rail Sweep](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Two%20Rail%20Sweep/index.html), [Extrude and Weave](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Extrude%20and%20Weave/index.html), [Turn and Spin](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Turn%20and%20Spin/index.html).

## 13. Zarządzanie komponentami i modyfikacje reliefu

- Drzewo komponentów i poziomy.
- Nazwa, selekcja, widoczność, grupowanie i kolejność komponentów.
- Właściwości komponentu i właściwości całego poziomu.
- Łączenie przez dodawanie — Add.
- Łączenie przez odejmowanie — Subtract.
- Zachowanie wyższej powierzchni — Merge.
- Zachowanie niższej powierzchni — Low.
- Mnożenie wysokości w obszarze wspólnym — Multiply.
- Zmiana wysokości kształtu — Shape Height.
- Zmiana wysokości podstawy — Base Height.
- Zmiana łącznej wysokości uchwytami widoku 3D.
- Pochylenie — Tilt.
- Wygaszanie wysokości — Fade.
- Indywidualny materiał i kolor komponentu.
- Przesuwanie, skalowanie, obrót, odbicie i deformacja komponentu.
- Utrwalenie dynamicznych właściwości — Bake Components.
- Zmiana wysokości całego modelu — Scale Model Height.
- Offset reliefu — Offset Model.
- Wygładzanie komponentów — Smooth Components.
- Emboss: spłaszczenie wysokości z zachowaniem szczegółów reliefu.
- Dodanie pochylenia ścian — Add Draft to Model.
- Przycinanie poziomu granicą wektorową — Level Clipping.
- Zastępowanie geometrii poniżej wybranego poziomu — Replace Below.
- Czyszczenie lub dzielenie komponentu według wybranego obszaru.

Źródła: [Component Properties](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Component%20Properties/index.html), [Emboss](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Emboss%20Component/index.html), [Draft](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Add%20Draft%20to%20Model/index.html), [Level Clipping](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/level-clipping/index.html), [Replace Below](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Replace%20Below/index.html).

## 14. Rzeźbienie — Sculpting

- Wygładzanie — Smooth.
- Rozmazywanie/przesuwanie materiału — Smudge.
- Dodawanie materiału — Deposit.
- Usuwanie materiału — Remove.
- Lokalne cofanie pędzlem — Undo Brush.
- Własny pędzel z wybranego kształtu.
- Kąt pędzla i obrót dynamiczny.
- Łączenie efektu pędzla oraz ograniczenie obszaru rzeźbienia.
- Średnica pędzla.
- Siła działania — Strength.
- Gładkość pędzla — Smoothness.
- Zachowanie przezroczystości komponentu — Preserve Transparency.
- Tryby Normal, Raise i Lower.
- Podgląd całego widocznego modelu podczas pracy nad komponentem.
- Obraz nakładkowy jako wzorzec oraz regulacja jego krycia.
- Presety pędzli i narzędzi rzeźbiących.
- Zachowanie lub odrzucenie zmian przed zakończeniem pracy.

Źródło: [Sculpting](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Sculpting/index.html).

## 15. Dzielenie modelu i przygotowanie dużych prac

- Slice Model: podział reliefu na warstwy o zadanej grubości.
- Dobór liczby warstw.
- Ręczna regulacja wysokości poszczególnych cięć.
- Dodawanie i usuwanie warstw podziału.
- Tworzenie wektorów granic warstw.
- Podgląd podziału w 3D.
- 3D Segmenting: dzielenie pełnego importowanego modelu płaszczyznami na oddzielne segmenty.
- Wybór i ustawianie płaszczyzn segmentacji.
- Cofanie podziału i reorganizacja segmentów.
- Tworzenie zamknięć tylnych ścian — Backface Caps.
- Dopasowanie materiału do fragmentów.
- Automatyczne granice wektorowe segmentów.
- Ponowny import z zachowaniem ustawień segmentacji.

Źródła: [Slice Model](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Slice%20Model/index.html), [3D Segmenting](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Segment%203D%20Model/index.html).

## 16. Obróbka obrotowa

- Projekt z osią obrotową i prezentacją materiału walcowego.
- Płaski rozwinięty widok projektu i podgląd bryły obrotowej.
- Import modelu do projektu Rotary.
- Modelowanie komponentów dla obróbki obrotowej.
- Rozwijanie i owijanie odpowiednich danych projektu wokół osi.
- Obsługa odpowiedniego postprocesora z mapowaniem ruchu liniowego na obrót.
- Przegląd i symulacja obróbki obrotowej.
- [G] Przygotowanie rozkładu rowków wokół walca.
- [G] Przygotowanie rozkładu spiralnego.
- [G] Zgrubne zaokrąglanie materiału przed obróbką właściwą.

Źródła: [Rotary](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Job%20Setup%20Rotary/index.html), [Vector Unwrapper](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Vector%20Unwrapper/index.html), [gadżety](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/gadgets/index.html).

## 17. Ustawienia materiału i wspólne ustawienia CAM

- Aktywny arkusz i grubość materiału.
- Odniesienie Z dla obrabianej strony.
- Położenie modelu wewnątrz materiału.
- Odstęp nad i pod modelem — Gap Above/Below Model.
- Grubość modelu i skalowanie jego wysokości.
- Wysokość płaszczyzny modelowania — Modeling Plane Z.
- Wysokość bezpiecznych przejazdów — Clearance Z1.
- Wysokość podejścia/zagłębiania — Plunge Z2.
- Pozycja startowa/domowa XYZ — Home/Start Position.
- Wybór narzędzia z biblioteki.
- Edycja kopii parametrów narzędzia dla konkretnej ścieżki.
- Głębokość rozpoczęcia i głębokość obróbki odpowiednie dla strategii.
- Parametry przejść, posuwu i obrotów wynikające z wybranego zestawu danych skrawania.
- Selekcja geometrii ręczna lub regułami Vector Selector.
- Nazwa ścieżki.
- Rzutowanie odpowiednich ścieżek na model — Project Toolpath onto 3D Model.
- Przy rzutowaniu: zachowanie pierwotnej głębokości względem powierzchni modelu i ograniczenie dnem materiału.
- Zachowanie kolejności selekcji wektorów albo optymalizacja zgodnie z wybraną strategią.
- Granica obróbki i offset granicy w strategiach obsługujących te ustawienia.

Źródła: [Material Setup](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/material-setup-flat/index.html), [V-Carve i projekcja](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/VCarve%20Toolpath%20Creator/index.html).

## 18. Strategie frezowania — funkcje i parametry operacji

### 18.1. Profil 2D — 2D Profile Toolpath

- Prowadzenie frezu na zewnątrz, wewnątrz lub po wektorze.
- Start Depth, Cut Depth i kontrola Pass Depth.
- Jawna lista głębokości kolejnych przejść oraz narzędzia jej wyrównywania/edycji.
- Frezowanie współbieżne lub przeciwbieżne.
- Naddatek/odsunięcie konturu — Allowance Offset.
- Osobne ostatnie przejście i jego ustawienia.
- Zachowanie punktu startowego wektora lub optymalizacja punktu wejścia.
- Mostki: długość, grubość, rozmieszczenie i wariant 2D/3D.
- Rampy: Smooth, Zig Zag i Spiral.
- Wejścia/wyjścia liniowe lub kołowe z odpowiednią długością/promieniem/kątem.
- Kolejność selekcji, lewo→prawo, dół→góra lub siatka.
- Punkt startu najbliższy wybranej części obwiedni.
- Wyostrzenie narożnika zewnętrznego i obsługiwane wyostrzenie narożnika wewnętrznego 3D.
- Rzutowanie ścieżki na model 3D.
- [AM] Kompensacja promienia po stronie sterownika, przy odpowiednim postprocesorze.

Źródła: [2D Profile](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/uiProfileMachineForm/index.html), [Advanced Machining Module](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/advanced-machining-module/index.html).

### 18.2. Kieszeń — Pocketing Toolpath

- Kieszenie ograniczone zamkniętymi wektorami, z wyspami.
- Głębokość startowa, docelowa i lista głębokości przejść.
- Jedno lub wiele narzędzi wybierających.
- Wybieranie kolejno mniejszymi narzędziami obszarów pozostałych po większych.
- Strategia Offset albo Raster.
- Kąt rastra i kierunek frezowania.
- Przejście profilujące krawędź — Profile Pass.
- Naddatek kieszeni — Pocket Allowance.
- Rampy zagłębiania.
- Kolejność wektorów i projekcja na model.

Źródło: [Pocketing](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/uiPocketMachineForm/index.html).

### 18.3. V-Carve / Engraving

- Głębokość wynikająca z kąta frezu oraz szerokości i kształtu obszaru między wektorami.
- Start Depth i opcjonalny Flat Depth.
- Pełna głębokość albo ograniczenie z płaskim dnem.
- Wiele zejść w Z według Pass Depth narzędzia.
- Lista narzędzi do wybierania większych obszarów.
- Offset lub raster i kąt rastra dla wybierania materiału.
- Osobny kierunek frezowania narzędzi wybierających.
- Rampy narzędzi wybierających.
- Corner Sharpen dla obsługiwanych narzędzi i kolejności.
- Punkt startowy i kolejność wybranych wektorów.
- Rzutowanie na powierzchnię modelu.

Źródło: [V-Carve](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/VCarve%20Toolpath%20Creator/index.html).

### 18.4. Fazowanie — Chamfer

- Fazowanie wewnątrz lub na zewnątrz wektora.
- Wybór kierunku nachylenia fazy.
- Start Depth.
- Kąt fazy A, szerokość W i wysokość Cut Depth C.
- Wzajemne przeliczanie zależnych wymiarów fazy.
- Frez kątowy określający kąt albo frez zaokrąglony tworzący fazę wieloma cięciami.
- Max Cut Depth jako informacja o rzeczywistej maksymalnej głębokości narzędzia.
- Overcut przesuwający pracę z samego czubka na bok frezu V.
- Kierunek frezowania, kolejność i podgląd kierunku fazy w 2D.

Źródło: [Chamfer](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/ChamferStrategy/index.html).

### 18.5. Wiercenie — Drilling

- Pozycje wiercenia na podstawie wybranej geometrii.
- Start Depth i Cut Depth.
- Wybór wiertła/narzędzia i danych skrawania.
- Wiercenie jednym zejściem lub Peck Drilling.
- Wielkość zagłębienia na cykl wynikająca z Pass Depth.
- Wycofanie nad początek wiercenia albo nad wysokość poprzedniego przejścia.
- Odstęp wycofania — Retract Gap.
- Dwell na dnie każdego cyklu.
- Kolejność otworów i obsługiwana projekcja na model.

Źródło: [Drilling](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Drilling%20Toolpath/index.html).

### 18.6. Frezowanie gwintów — Thread Milling

- Gwint wewnętrzny lub zewnętrzny.
- Gwint prawy lub lewy.
- Start Depth, Max Depth i wynikowa długość gwintu.
- Narzędzie jedno- albo wielozębowe.
- Presety skoku dla gwintów metrycznych i calowych.
- Skok, średnica nominalna i Fit Tolerance.
- Kierunek frezowania.
- Tworzenie okręgów pomocniczych do wcześniejszego wybrania środka otworu.
- Podgląd wygenerowanego gwintu i kolejność selekcji.
- Ograniczenia skoku i długości wynikające z narzędzia wielozębowego.

Źródło: [Thread Milling](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/ThreadMillingStrategy/index.html).

### 18.7. Quick Engraving

- Grawerowanie obrysu albo wypełnianie tekstu/obszaru.
- Trzy dostępne wzory wypełniania.
- Głębokość skrawania albo wstępne ugięcie sprężyny — Depth/Pressure.
- Użycie diamentowego narzędzia przeciąganego — Diamond Drag.
- Stepover zadawany w formularzu tej operacji.
- Użycie sprężynującego ogranicznika głębokości — Nose Cone.
- Liczba przejść po wzorze.
- Szybki zapis lub Direct Output przy odpowiednim sterowaniu.

Źródło: [Quick Engrave](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Quick%20Engrave/index.html).

### 18.8. Żłobienie — Fluting

- Prowadzenie po wektorze ze zmienną głębokością.
- Start Depth i Flute Depth.
- Rampa na całej długości, na początku albo na początku i końcu.
- Długość rampy w jednostkach długości lub procentach.
- Profil rampy liniowy lub gładki.
- Sterowanie kierunkiem przez punkt startowy wektora.
- Projekcja na model 3D.

Źródło: [Fluting](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Fluting%20Toolpath/index.html).

### 18.9. Texture Toolpath

- Tekstura losowa w granicy albo wzór z zaznaczonych wektorów.
- Rampy na początku/końcu konturów w odpowiednim trybie.
- Maksymalna i minimalna głębokość rowków.
- Maksymalna i minimalna długość rowków.
- Maksymalny procent nakładania i zmienność nakładania.
- Stepover oraz kąt tekstury.
- Odsunięcie od granicy.
- Projekcja na model 3D.
- W tej strategii maksymalna głębokość tekstury wymaga samodzielnego dopasowania do narzędzia: nie jest dzielona automatycznie według zwykłego Pass Depth.

Źródło: [Texture Toolpath](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Texture%20Toolpath/index.html).

### 18.10. Moulding Toolpath

- Obróbka przekroju wzdłuż jednej lub wielu prowadnic.
- Wybór położenia ścieżki, prowadnicy i profilu.
- Narzędzie wykańczające.
- Vary Stepover dostosowujący rozstaw do przekroju.
- Skip Flat Regions przy obróbce wykańczającej.
- Osobne większe narzędzie wybierające.
- Machine Flat Regions dla narzędzia wybierającego.
- Rampy, naddatek, ostre narożniki i offset granicy.
- Automatyczny dobór granicy w obsługiwanym trybie.

Źródło: [Moulding](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/uiExtrudedToolpathForm/index.html).

### 18.11. Zgrubna obróbka 3D — 3D Rough

- Granica wynikająca z modelu, materiału lub selekcji, zgodnie z formularzem.
- Offset granicy i naddatek na wykończenie.
- Strategia Z Level.
- Strategia 3D Raster.
- Kierunek rastra i odwrócenie kierunku postępu.
- Avoid Machined Areas ograniczające powtórną obróbkę wybranych obszarów.
- Rampy zagłębiania.
- Głębokości i rozstaw wynikające z parametrów narzędzia.

Źródło: [3D Rough](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Rough%20Machining%20Toolpath/index.html).

### 18.12. Wykańczanie 3D — 3D Finish

- Wybór narzędzia i stepover.
- Granica obróbki i jej offset.
- Strategia Offset lub Raster.
- Kąt rastra i odpowiednie ustawienia kierunku.
- Stepover Retract — podniesienie między sąsiednimi przejściami w obsługiwanym trybie.
- Rest Machining — wykańczanie drobniejszym narzędziem obszarów pominiętych wcześniej.
- Minimum Detail i offset granicy obróbki resztek.

Źródło: [3D Finish](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Finish%20Machining%20Toolpath/index.html).

### 18.13. Prism Carving

- Wypukłe litery i kształty o skośnych bokach.
- Start Depth i Prism Depth.
- Automatyczne określenie głębokości pełnego pryzmatu — Set Depth for Full Prism.
- Dobór frezu i kierunku frezowania.

Źródło: [Prism Carving](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Prism%20Carving%20Toolpath/index.html).

### 18.14. Inlay profilowe

- Męska wkładka prosta — Male/Straight.
- Męska wkładka stopniowana — Male/Stepped.
- Żeńska kieszeń — Female/Pocket.
- Żeński otwór — Female/Hole.
- Korekta geometrii uwzględniająca ograniczenia promienia frezu.
- Naddatek/luz dopasowania — Inlay Allowances.
- Obsługiwana projekcja na model.

Źródło: [Inlay](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Create%20Inlay%20Toolpath/index.html).

### 18.15. VCarve Inlay

- Powiązane przygotowanie kieszeni i wkładki frezem V.
- Pocket Depth.
- Glue Gap — luz na klej.
- Surface Clearance — odstęp powierzchniowy procesu wkładki.
- Narzędzie V i narzędzia wybierające.
- Arkusz docelowy wkładki — Plug Destination Sheet.
- Granica wkładki według arkusza albo odsunięcia wektora.
- Boundary Offset.
- Osobne formularze ścieżki kieszeni i wkładki.

Źródło: [VCarve Inlay](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/VCarve%20Inlay%20Toolpath/index.html).

### 18.16. Photo V-Carve

- Przekształcenie informacji tonalnej bitmapy w ścieżkę grawerowania.
- Start Depth i Max Carving Depth.
- Stepover Retract.
- Raster, Hatch lub Selected Vectors.
- Odległość między liniami i kąt linii.
- Narzędzie oraz projekcja na model 3D.

Źródło: [Photo V-Carve](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/PhotoVCarveStrategy/index.html).

### 18.17. Sketch Carving

- Wzór szkicowy z kontrastu bitmapy lub modelu 3D.
- Start Depth i opcjonalny Flat Depth.
- Wybór obsługiwanego frezu oraz narzędzi wybierających.
- Granica z bitmapy/modelu, zaznaczonego wektora albo poziomu komponentów.
- Offset granicy.
- Line Thickness sterujące charakterem uzyskanego szkicu.
- Projekcja na powierzchnię.
- Obsługa i podgląd w widokach 2D/3D.

Źródło: [Sketch Carving](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/SketchCarvingForm/index.html).

### 18.18. [AM] Drill Bank

- Reużywalny układ wierteł zespołu wielowrzecionowego.
- Liczba pozycji poziomych i pionowych.
- Wiertło odniesienia i jego współrzędne indeksowe X/Y.
- Skok rozstawu — Pitch.
- Numery narzędzi/wierteł, z uwzględnieniem odpowiedniej numeracji układów maszyny.
- Średnica każdej pozycji i graficzny podgląd układu.
- Tolerancja rozstawu i średnicy przy dopasowywaniu wzorców.
- Wiercenie krokowe, wysokości i selekcja zgodne z obsługiwanym procesem.
- Wymagana zgodność maszyny i postprocesora z Drill Bank.

Źródło: [Drill Bank](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Drill%20Bank%20Toolpath/index.html).

## 19. Zarządzanie ścieżkami, automatyzacja i podział pracy

- Drzewo ścieżek z nazwą, typem narzędzia i widocznością.
- Edycja, duplikowanie i usuwanie ścieżki.
- Grupowanie i porządkowanie ścieżek.
- Filtrowanie według arkuszy.
- Kopiowanie/przenoszenie ścieżek na inne arkusze.
- Ponowne przeliczenie pojedynczych lub wszystkich operacji.
- Powiązanie z wybraną geometrią.
- Vector Selector: reguły automatycznego doboru wektorów, m.in. według warstwy i typu geometrii.
- Zapis wybranej ścieżki jako szablonu.
- Zapis wszystkich widocznych ścieżek jako jednego szablonu.
- Wczytanie szablonu i zastosowanie go do nowej geometrii.
- Szyk kopii ścieżki — Array Copy Toolpath.
- Scalanie zgodnych widocznych ścieżek używających tego samego narzędzia — Merged Toolpath.
- Kafelkowanie — Toolpath Tiling — dla pracy większej niż pole maszyny.
- Wymiary kafli, przesunięcia i zakładki odpowiednie dla procesu.
- Mostki — Toolpath Tabs — do utrzymania wycinanych elementów w materiale.
- Wykorzystanie wcześniej przygotowanych ścieżek z innych aplikacji Vectric.

Źródła: [menu Toolpaths](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/toolpaths-menu/index.html), [kafelkowanie](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/toolpath-tiling-manager/index.html).

## 20. Podgląd, symulacja, czas i dokumentacja warsztatowa

- Podgląd wybranej ścieżki, widocznych ścieżek albo całej pracy.
- Symulacja usuwania materiału.
- Odtwarzanie i reset stanu symulacji.
- Dobór jakości/rozdzielczości symulacji.
- Oddzielna regulacja widoczności przejazdów szybkich, zagłębień, wycofań i połączeń.
- Podgląd liniowy lub wypełniony w 2D.
- Kolorowanie materiału i wyciętych obszarów.
- Wygląd materiału i własne tekstury wizualizacyjne.
- Zapis obrazu przewidywanego wyniku.
- Szacowanie czasu dla operacji i całego projektu.
- Wykorzystanie posuwów i parametrów estymacji maszyny, w tym przyspieszeń.
- Utworzenie arkusza ustawień — Create Job Sheet — jako HTML do przeglądania i druku.
- [G] Dostosowanie szablonu arkusza ustawień.
- Keep-out Zones z zamkniętych wektorów i dodatkowym offsetem bezpieczeństwa.
- Ostrzeżenie o przecięciu strefy zabronionej przez ścieżkę.
- Uwzględnianie stref przy odpowiednich ruchach na wysokości prześwitu; wysokość powrotu Home wymaga osobnego ustawienia.

Źródła: [Preview](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Preview%20Toolpaths/index.html), [Toolpaths](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/toolpaths-menu/index.html), [Keep-out Zones](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/KeepOutZonesForm/index.html).

## 21. Biblioteka narzędzi — struktura i zarządzanie

### 21.1. Organizacja danych

- Osobna definicja geometrii fizycznego narzędzia.
- Drzewo narzędzi i grup narzędzi.
- Oddzielna lista materiałów.
- Oddzielna lista maszyn.
- Zestaw danych skrawania dla kombinacji **narzędzie × materiał × maszyna**.
- Numer narzędzia przypisany do maszyny i wspólny dla jej materiałów.
- Wybór aktywnego materiału i maszyny zmieniający pokazywane dane skrawania.
- Geometria jednego frezu może mieć wiele zestawów posuwów, obrotów i parametrów przejść.
- Narzędzie wybrane do operacji może mieć lokalnie zmienione ustawienia bez zmiany rekordu głównej bazy.

Źródło: [Tool Database](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Tool%20Database/index.html).

### 21.2. Operacje na bibliotece

- Dodanie narzędzia i wybór jego typu.
- Edycja geometrii, nazwy i notatek.
- Utworzenie grupy.
- Zmiana kolejności oraz przenoszenie do/z grup przeciąganiem.
- Kopiowanie narzędzia lub grupy.
- W opisanym działaniu Copy Tool geometria jest kopiowana bez kompletu danych skrawania; dane można następnie utworzyć lub skopiować.
- Usunięcie narzędzia razem z jego danymi dla maszyn i materiałów.
- Eksport pojedynczego narzędzia albo grupy.
- Import narzędzi do wybranej grupy lub głównego poziomu.
- Scalanie hierarchii importowanej bazy.
- Nadpisanie pasujących danych skrawania albo zachowanie ich przez nową konfigurację materiał/maszyna.
- Zatwierdzenie zmian przy OK lub odrzucenie przy Cancel.

Źródło: [Tool Database — operacje](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Tool%20Database/index.html).

### 21.3. Kopie, chmura i bazy udostępniane

- Kopia biblioteki na koncie V&Co.
- Pobranie biblioteki z konta do lokalnej instalacji.
- Wysłanie zaktualizowanej wersji biblioteki.
- Wybór wersji kopii przy migracji między głównymi wersjami oprogramowania.
- Udostępnienie bazy przez odnośnik.
- Dodanie zdalnej bazy przez jej URL.
- Odbieranie aktualizacji udostępnionej bazy.
- Dostęp do subskrybowanej bazy w trybie tylko do odczytu.
- Wybieranie narzędzi z bazy zdalnej do ścieżek.
- Kopiowanie narzędzi z bazy zdalnej do własnej bazy w celu edycji.
- Eksport narzędzia/grupy ze zdalnej biblioteki.
- Usunięcie subskrypcji lokalnej lub wycofanie udostępniania przez właściciela.

Źródła: [Remote Tool Databases](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/remote-tool-databases/index.html), [Cloud Version Selector](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-cloud-version-selector/index.html).

## 22. Typy frezów i narzędzi oraz parametry geometrii

Symbole wymiarów są zgodne z odpowiednimi diagramami narzędzi; pole **Diameter** trzeba interpretować według diagramu wybranego typu. Kąt pełny — Included Angle — i kąt jednej strony — Side Angle — mają inne znaczenie.

| Typ/odmiana | Geometria i opis pól | Główne zastosowanie |
|---|---|---|
| **End Mill** — frez walcowy/płaski | D: średnica; liczba ostrzy w definicji narzędzia | profile, kieszenie, wybieranie, płaskie powierzchnie |
| **Ball Nose** — frez kulisty | D: średnica kulistego końca; promień końca wynika z D/2 | wykańczanie 3D, reliefy, profile przestrzenne |
| **Radiused End Mill** — frez z promieniem naroża | D: średnica; R/Tip Radius: promień naroża końca | obróbka z promieniem naroża, odpowiednie strategie 3D |
| **V-Bit** — frez V | D: średnica; A/Included Angle: pełny kąt wierzchołkowy | V-carving, fazowanie, prism, inlay V |
| **Engraving** — frez grawerski z płaską końcówką | D: średnica według diagramu; A/Side Angle: kąt jednej strony; F/Flat Diameter: średnica płaskiej końcówki | drobne grawerowanie i odpowiednie strategie dekoracyjne |
| **Tapered Ball Nose** — stożkowy frez kulisty | D: średnica według diagramu; R/Tip Radius: promień kulistej końcówki; A/Side Angle: kąt jednej strony stożka | wykańczanie szczegółowych reliefów i moulding |
| **Drill** — wiertło | D: średnica; parametry cyklu wiercenia ustalane w danych skrawania i operacji | otwory i wiercenie krokowe |
| **Diamond Drag** — diament przeciągany | kąt diamentu; szerokość rysy Line Width używana przy wizualizacji znakowania | grawerowanie przez docisk, bez typowego skrawania obrotowego |
| **Form Tool / Form Cutter** — frez kształtowy | profil prawej połowy przekroju, narysowany w skali 1:1 z linii, łuków i krzywych; geometria wyznacza kształt frezu | profile ozdobne, zaokrąglające, ogee i własne formy |
| **Thread Mill — Single Point** | D: średnica po wierzchołkach; S: wysięg/szerokość części skrawającej według diagramu; H: wysokość zęba; A: kąt zęba; O: odsunięcie wierzchołka zęba od końca narzędzia | frezowanie gwintów o różnych dozwolonych skokach |
| **Thread Mill — Multi Point** | geometria D/S/H/A/O oraz długość uzębienia pomiędzy pierwszym i ostatnim wierzchołkiem; stały skok narzędzia | wydajne frezowanie gwintu zgodnego ze skokiem uzębienia |
| **[L] Laser** | definicja lasera i jego maksymalnej mocy/skali; powiązane dane procesu: moc robocza, szerokość szczeliny/linii, prędkość i przejścia | cięcie i znakowanie laserem |

Źródła: [typy i geometria biblioteki](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Tool%20Database/index.html), [pola geometryczne](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-name-format/index.html), [narzędzia do gwintów](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/ThreadMillingStrategy/index.html), [Diamond Drag](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Quick%20Engrave/index.html), [laser](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/laser-module/index.html).

### 22.1. Frez kształtowy — sposób definiowania

- Narysowanie prawej połowy profilu w rzeczywistym rozmiarze.
- Użycie linii, łuków i odcinków Béziera.
- Zaznaczenie profilu przed otwarciem biblioteki.
- Utworzenie nowego narzędzia typu Form Tool.
- Pobranie geometrii zaznaczonego profilu i jej podgląd.
- Nadanie nazwy oraz danych skrawania dla materiałów i maszyn.
- Zapis do biblioteki i ponowne użycie w obsługiwanych ścieżkach.

Źródło: [Custom Form Cutters](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Tool%20Database/index.html).

### 22.2. Znaczenie kąta i promienia

- Included Angle to pełny kąt między bokami, np. frez V 90° ma po 45° na stronę.
- Side Angle to kąt jednej strony; nie należy wpisywać w to pole pełnego kąta frezu.
- Tip Radius jest promieniem; średnica końca kulistego to dwa razy ten promień.
- Flat Diameter jest średnicą płaskiego czubka, nie jego promieniem.
- W frezie do gwintów D, S, H, A i O opisują geometrię zęba; liczba ostrzy wokół obwodu ma inne znaczenie niż liczba zębów wzdłuż osi.
- Dla narzędzia wielozębowego długość uzębienia ogranicza możliwą długość gwintu, a jego skok jest ustalony.

Źródła: [parametry narzędzi](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-name-format/index.html), [Thread Milling](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/ThreadMillingStrategy/index.html).

## 23. Wspólne dane narzędzia i dane skrawania

### 23.1. Identyfikacja i geometria

| Pole | Znaczenie | Zakres |
|---|---|---|
| Name / Name Format | nazwa lub wzorzec nazwy z wartościami parametrów | narzędzie / typ narzędzia |
| Tool Type | rodzina geometrii | narzędzie |
| Units | mm lub cale dla wymiarów geometrii | narzędzie |
| Diameter | wymiar D według rysunku wybranego typu | odpowiednie narzędzia |
| Included Angle | pełny kąt wierzchołka | odpowiednie narzędzia |
| Side Angle | kąt jednej strony | odpowiednie narzędzia |
| Tip Radius | promień końcówki/naroża według typu | odpowiednie narzędzia |
| Flat Diameter | średnica płaskiej końcówki | odpowiednie narzędzia |
| Number of Flutes | liczba ostrzy potrzebna m.in. do obliczenia chip load | narzędzie |
| Notes | opis, instrukcje i odnośniki | narzędzie |
| Custom Attributes | własne wartości organizacyjne, np. producent i numer katalogowy | narzędzie |
| Form Profile | geometria przekroju frezu kształtowego | Form Tool |
| Wymiary zęba gwintującego | D/S/H/A/O oraz dane uzębienia dla odpowiedniej odmiany | Thread Mill |

Własne atrybuty są metadanymi organizacyjnymi. Samo dodanie atrybutu o nazwie „długość” lub „chłodziwo” nie ustanawia nowej kontroli CAM ani polecenia sterownika.

Źródła: [Name Format](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-name-format/index.html), [Custom Variables](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-custom-naming-variables/index.html).

### 23.2. Dane skrawania — osobno dla materiału i maszyny

| Pole | Jednostka | Znaczenie |
|---|---|---|
| Pass Depth | mm lub cale | przyrost głębokości na przejście w strategiach, które go wykorzystują |
| Stepover | długość i odpowiedni udział średnicy | odstęp sąsiednich przejść |
| Final Pass Stepover | długość / odpowiedni udział | odstęp przejść wykańczających, szczególnie przy V-bit |
| Clearance Pass Stepover | długość / odpowiedni udział | odstęp przejść wybierających, np. do płaskiego dna przy V-bit |
| Spindle Speed | obr./min | prędkość obrotowa |
| Spindle Direction | kierunek | kierunek wrzeciona dla obsługiwanych konfiguracji |
| Feed Rate / Move Speed | mm/min, mm/s lub jednostki calowe | prędkość robocza narzędzia |
| Plunge Rate | analogiczne jednostki posuwu | prędkość zagłębiania i odpowiednich ramp |
| Chip Load | długość na ostrze | wartość obliczana z posuwu, obrotów i liczby ostrzy |
| Tool Number | liczba całkowita | numer narzędzia dla maszyny/zmieniacza; wspólny dla materiałów tej maszyny |

Chip load przy spójnych jednostkach: `f_z = F / (n × z)`, gdzie F to posuw na minutę, n — obr./min, z — liczba ostrzy. Jest to obliczenie, nie automatyczne ustalenie prawidłowych parametrów skrawania.

Pass Depth oznacza przyrost zejścia, a Cut Depth — docelową głębokość operacji. Stepover jest odstępem poprzecznym. Wykorzystanie tych pól zależy od strategii; np. Quick Engraving ustawia stepover w swoim formularzu, a Texture Toolpath ma odrębną zasadę maksymalnej głębokości.

Źródła: [Tool Database — Cutting Data](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Tool%20Database/index.html), [Quick Engrave](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Quick%20Engrave/index.html), [Texture Toolpath](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Texture%20Toolpath/index.html).

### 23.3. Tworzenie zestawów danych skrawania

- Utworzenie zestawu z wartościami początkowymi.
- Skopiowanie danych tego samego frezu z innego materiału.
- Skopiowanie danych frezu o identycznej geometrii.
- Zmiana danych po wyborze innej maszyny lub materiału.
- Niezależne utrzymywanie presetów dla tych samych geometrii używanych w różnych procesach.
- Przeliczenie wyświetlanej wartości chip load po zmianie powiązanych parametrów.

Źródło: [Cutting Data](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Tool%20Database/index.html).

### 23.4. Parametry [L] lasera

- Max Power — wartość maksymalnej mocy/skali zgodna z definicją lasera i postprocesorem; nie należy utożsamiać jej automatycznie z mocą optyczną w watach.
- Power — robocza część maksymalnej mocy dla operacji.
- Move Speed — prędkość ruchu podczas cięcia lub znakowania.
- Pass Depth i Cut Depth — przy obróbce wielopoziomowej z korektą ogniskowania.
- Number of Passes — liczba poziomów wynikająca z głębokości i Pass Depth w opisanym trybie.
- Number of Repeats — ponowne wykonanie tej samej ścieżki.
- Kerf — szerokość szczeliny wykorzystywana do kompensacji wymiaru wycinanej części.
- Line Width — szerokość linii dla odpowiedniej reprezentacji procesu.
- Stepover — odstęp linii wypełnienia.
- Maximum Burn Rate — kalibracja wyglądu przypalenia w symulacji; nie ustawia prędkości skrawania/cięcia maszyny.
- Overscan, Hatch Angle, Cross Hatch i sposób grupowania wypełnienia są ustawieniami właściwej operacji laserowej.

Źródła: [Laser Cut and Fill](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Laser%20Cut%20-%20Fill/index.html), [Laser Module — symulacja](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/laser-module/index.html), [udokumentowane pola](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-name-format/index.html).

## 24. Automatyczne nazwy i własne metadane narzędzia

- Wzorzec nazwy korzystający ze zmiennych w nawiasach `{...}`.
- Aktualizacja nazwy zgodnie z aktywną maszyną, materiałem i danymi narzędzia.
- Domyślny wzorzec nazwy dla typu narzędzia.
- Przywrócenie domyślnego wzorca.
- Zmiana nazw istniejących narzędzi danego typu: pasujących do starego wzorca albo wszystkich.
- Modyfikatory wielkich/małych liter: U i L.
- Formatowanie miejsc dziesiętnych i zer wiodących, np. `0.00`.
- Formatowanie wymiarów calowych jako ułamków — F.
- Własne zmienne Name/Value.
- Stosowanie własnych zmiennych do narzędzi lub grup oraz użycie w nazwie.

Pełny opublikowany wykaz zmiennych nazewnictwa:

| Grupa | Zmienne |
|---|---|
| Geometria | `{Tool Type}`, `{Units}`, `{Units Short}`, `{Diameter}`, `{Included Angle}`, `{Side Angle}`, `{Tip Radius}`, `{Flat Diameter}`, `{Num Flutes}`, `{Max Power}` |
| Przejścia | `{Length Units}`, `{Length Units Short}`, `{Pass Depth}`, `{Stepover}`, `{Final Pass Stepover}`, `{Clearance Pass Stepover}`, `{Num Passes}`, `{Kerf}`, `{Line Width}` |
| Prędkości i proces | `{Rate Units}`, `{Move Speed}`, `{Plunge Rate}`, `{Spindle Speed}`, `{Spindle Direction}`, `{Power}`, `{Maximum Burn Rate}`, `{Tool Number}` |
| Materiał | `{Material Name}` |
| Maszyna | `{Machine Name}`, `{Machine Model}`, `{Machine Make}`, `{Machine Controller}` |

Źródła: [Name Format](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-name-format/index.html), [Custom Naming Variables](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-custom-naming-variables/index.html).

## 25. Biblioteka materiałów i maszyn

- Dodanie, zmiana nazwy, wybór i usunięcie materiału.
- Dane skrawania powiązane z aktywnym materiałem.
- Dodanie, edycja, duplikowanie i usuwanie maszyny.
- Opcjonalne kopiowanie danych skrawania przy duplikowaniu maszyny.
- Nazwa, producent, model i identyfikacja sterownika w udostępnionych danych konfiguracji.
- Pobranie konfiguracji przez Search for Machine Online.
- Instalacja pobranego pakietu maszyny w trybie offline.
- Zestawy początkowych danych skrawania z pakietu maszyny.
- Przyspieszenia X, Y, Z i osi obrotowej do estymacji czasu.
- Jednostki przyspieszeń liniowych i kątowych.
- Powiązanie postprocesorów z maszyną.
- Wskazanie postprocesora domyślnego.
- Wybór najnowszej albo ustalonej wersji postprocesora.
- Parametry przyspieszeń opisane w Machine Configuration służą estymacji czasu, nie zmieniają wyjściowego G-code.

Źródła: [Material Management](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-material-management/index.html), [Machine Configuration Management](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/tool-database-machine-management/index.html).

## 26. Postprocesory i eksport CNC

- Lista dostarczanych i własnych postprocesorów.
- Oglądanie definicji i historii zmian postprocesora.
- Utworzenie własnej edytowalnej kopii — Customize.
- Instalacja własnego pliku postprocesora.
- Otwieranie lokalizacji pliku i zarządzanie własnymi postami.
- Aktualizacja listy postprocesorów z usług Vectric.
- Przypisanie postprocesorów do konkretnej maszyny.
- Wersjonowanie i zablokowanie wybranej wersji.
- Eksport wybranych lub odpowiednio połączonych ścieżek.
- Obsługa numerów narzędzi i wymiany narzędzi zgodnie z postprocesorem.
- Jednostki, składnia, rozszerzenie i format kodu zgodnie z wybranym postprocesorem.
- Dodanie nazwy strony do nazwy wyjściowej ścieżki.
- Direct Output, jeśli postprocesor i sterownik je obsługują.
- Dostosowanie postprocesora dla lasera.
- Obsługa właściwych poleceń ruchu dla Keep-out Zones w odpowiednim poście.

Źródło: [Post-Processor Management](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/post-processor-management/index.html).

## 27. [L] Laser Module — funkcje operacyjne

- Laser Cut and Fill.
- Cięcie na zewnątrz/prawo, wewnątrz/lewo albo po wektorze.
- Kompensacja kerf i dodatkowy Allowance.
- Hatch Fill, kąt linii, odstęp i Cross Hatch.
- Wypełnianie całości albo oddzielnych regionów.
- Opcjonalny obrys wypełnionego obszaru.
- Moc, prędkość, przejścia, powtórzenia i Overscan.
- Laser Picture — znakowanie bitmapy przez modulowanie mocy.
- Laser Sketch Engraving — szkicowy wzór znakowania.
- Symulacja przypalenia powierzchni zamiast zwykłej symulacji usuwania materiału frezem.
- Kalibracja symulacji przez Maximum Burn Rate.
- Właściwy postprocesor i obsługiwane wyjście do maszyny.

Źródła: [Laser Module](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/laser-module/index.html), [Cut and Fill](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/Laser%20Cut%20-%20Fill/index.html), [indeks strategii laserowych](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/page/single-page/index.html).

## 28. [AM] Advanced Machining Module

- Import części z programów meblarskich.
- Obsługa CabinetParts Pro, CabinetSense, KCD i Mozaik w dokumentowanym zakresie.
- Własny plik mapowania dla innych źródeł.
- Nesting sterowany szablonem.
- Automatyczne przypisanie ścieżek przez szablony i reguły selekcji wektorów.
- Powtarzalne przygotowanie arkuszy do produkcji.
- Etykiety części.
- Kody kreskowe, QR i Data Matrix na etykietach.
- Siedem standardowych rozmiarów etykiet opisanych przez producenta.
- Kompensacja narzędzia w sterowniku dla profilu przy właściwym postprocesorze.
- Korekta dopasowania lub zużycia narzędzia na maszynie bez ponownego przeliczania ścieżki.
- Obsługa Drill Bank i dedykowanej strategii dla zgodnych maszyn.

Źródła: [dokumentacja AM](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/advanced-machining-module/index.html), [pełny opis modułu](https://www.vectric.com/products/advanced-machining-module/).

## 29. Dostarczane gadżety i rozszerzenia

- [G] Celtic Weave Creator — tworzenie wzorów celtyckich/przeplotów.
- [G] Drag Knife Toolpath — ścieżka noża wleczonego.
- [G] Keyhole Toolpath — obróbka otworów/rowków typu keyhole.
- [G] Job Setup Sheet Editor — edycja arkusza ustawień.
- [G] Wrapped Fluting Layout — rozkład rowków dla obróbki obrotowej.
- [G] Wrapped Spiral Layout — rozkład spirali dla obróbki obrotowej.
- [G] Rounding Toolpath — zaokrąglanie półfabrykatu.
- Instalacja dodatkowego gadżetu.
- Przypisanie skrótu do gadżetu.
- Uruchamianie gadżetów z menu.
- Własne rozszerzenia w Lua, SDK i przykłady producenta.
- Biblioteka dodatkowych gadżetów rozwijana oddzielnie od rdzenia Aspire.

Keyhole jest funkcją gadżetu. Dokumentacja tego procesu wskazuje, że frez keyhole nie jest osobnym natywnym typem biblioteki; używa się odpowiednio przygotowanej definicji zastępczej i ustawień procesu.

Źródła: [Gadgets](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/gadgets/index.html), [oficjalna biblioteka](https://gadgets.vectric.com/).

## 30. VTransfer, pomoc i administracja

- VTransfer jako oddzielna aplikacja pomocnicza dla obsługiwanych sterowników Grbl.
- Połączenie przez port szeregowy/USB i wybór konfiguracji urządzenia.
- Przyjmowanie pliku ścieżki albo Direct Output z Aspire.
- Odczyt stanu maszyny w obsługiwanym zakresie.
- Homing, jogging i ustawianie początku XY/Z.
- Cykl płytki pomiarowej Z w zgodnej konfiguracji.
- Wykonanie programu i obsługiwane sterowanie przebiegiem pracy.
- Rejestracja/aktywacja licencji i modułów.
- Logowanie do konta V&Co dla odpowiednich usług.
- Konfiguracja pierwszego uruchomienia i migracja ustawień.
- Pomoc online i lokalna, skróty i samouczki.
- Kreator rozpoczęcia pracy — Kickstarter Wizard.
- Raportowanie awarii i diagnostyka w dokumentowanym mechanizmie.
- Dostęp do informacji o produkcie, aktualizacjach i zasobach producenta.
- Historia zmian — Release Notes — oraz wykaz nowości — What's New.
- Informacje o licencjach bibliotek zewnętrznych.
- Pomoc w edycji postprocesorów, FAQ, forum i portal użytkownika.

Źródła: [VTransfer](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/vtransfer/index.html), [Help](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/help-menu/index.html), [notatki i selekcja](https://docs.vectric.com/docs/V12.5/Aspire/ENU/Help/form/edit-menu/index.html).

## 31. Powiązanie ze specyfikacją OpenMill

- Ten dokument opisuje Aspire; nie oznacza, że wszystkie wymienione funkcje zostały zaimplementowane w OpenMill.
- Statusy B/C/N/P pozostają w `SPECYFIKACJA_PL.md`.
- Import STEP, kinematyka i strategie wieloosiowe OpenMill są wymaganiami rozwijanego produktu, a nie automatycznie funkcjami bazowego Aspire.
- Przy przenoszeniu biblioteki do OpenMill należy zachować rozdział geometrii, danych materiał/maszyna i kopii parametrów w operacji.
- W rozszerzeniu OpenMill można osobno dodać średnicę chwytu, długość roboczą, wysunięcie i profil oprawki. Takie pola należy oznaczyć jako rozszerzenie modelu danych; własny atrybut nazewniczy Aspire sam nie realizuje ich obliczeniowej obsługi.
