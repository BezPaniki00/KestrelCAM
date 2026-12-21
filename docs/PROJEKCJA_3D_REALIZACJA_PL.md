# Projekcja 3D V-carve — kontrakt i realizacja

Dokument dotyczy E7 i przygotowania E14. **Pełna projekcja kompensowana, głębokość po normalnej i UV nie są jeszcze odebrane.** Zielony test pojedynczego kontaktu frezu nie jest potwierdzeniem gotowej operacji CAM.

## Wybór powierzchni i sprawdzenie przejazdów w Outline V-Carve

W panelu CAM po włączeniu kompensacji 3D można wskazać powierzchnię w widoku modelu. Plik OMP zawiera numer wskazanego trójkąta, odcisk źródłowej siatki i limit kąta między sąsiadami. Powiązanie działa po przemieszczeniu modelu. Po zmianie geometrii lub triangulacji wymagany jest nowy wybór. W STEP wybieramy powierzchnię na siatce po imporcie. Identyfikator ściany B-rep nie jest przechowywany.

Program łączy trójkąty przez wspólne krawędzie, odrzuca niedostępne fragmenty i sprawdza pokrycie obszaru rysunku także pomiędzy liniami cięcia. Mała przeszkoda nad środkiem wzoru może zablokować operację, nawet jeśli nie leży na osi żadnego przejazdu. Odrębne wyspy na tej samej wysokości pozostają rozdzielone. Obwiednia frezu jest sprawdzana względem całego modelu.

Po ruchu roboczym pionowe wycofanie w osi maszyny korzysta z ostatniej pozycji tego samego frezu, jeśli jego przekroje zwężają się ku końcówce. Osobno sprawdzana jest przestrzeń nad częścią roboczą, chwytem i segmentami oprawki. Dla zamkniętego półfabrykatu z siatki można wykluczyć kontakt, gdy w kolumnie do płaszczyzny ponad całym modelem nie ma żadnych trójkątów. W przeciwnym razie pozostaje sprawdzenie na siatce objętościowej z rozróżnieniem kontaktu i wyniku niepewnego.

[Przykłady OMP i skrypty kontrolne](../examples/bitmap-strategies/README.md) obejmują wybór, odtworzenie i kontrolę NC. Pomiar głębokości na osi rowka oraz wykrycie kolizji nie dowodzą usunięcia resztek w całym zadanym obszarze.

## Zaimplementowane elementy

- `surface/envelope.rs`: indeks BVH XY, f64 po konwersji siatki, wysokość górnej obwiedni i całe przedziały podparcia segmentu. Granice dziedzin trójkątów i przecięcia wysokości nakładających się płatów są analizowane przed podziałem ruchu. Przerwa nie znika dlatego, że jest węższa od kroku próbek.
- Wspólna krawędź ma kanoniczny kierunek obliczeń po obu stronach. Nie stosujemy tolerancyjnego sklejenia przedziałów, które zamknęłoby rzeczywisty otwór. Osobne zdarzenia punktowe zachowują wystający wierzchołek górnego płata.
- Indeks zwraca również surowe trójkąty pionowe i zdegenerowane w XY. Takie ściany nie tworzą podłoża do rzutu, ale mogą kolidować z frezem lub oprawką.
- Istniejący `Projected V-Carve` używa teraz tego indeksu, współdzielonego przez ścieżki jednej generacji. Wstawia granice płatów i zachowuje wąskie grzbiety; braki podłoża i skoki wysokości przerywają operację. Zachowane są `tool_id`, dane fazy narzędzia i posuwy segmentów. To nadal pionowy rzut końcówki, bez pełnej kompensacji objętości frezu.
- `geometry2d/reachability.rs`: konserwatywne otwarcie obszaru dyskiem płaskiej końcówki i certyfikat maksymalnej odległości całego obszaru od osiągalnego śladu. Solver obrysowy zgłasza błąd, jeżeli narożniki lub wąskie elementy przekraczają tolerancję. Sama liczba pominiętych gałęzi nie stanowi tego sprawdzenia.
- `surface/contact.rs`: dolna i górna granica wymaganej wysokości czubka frezu nad docelowym reliefem. Optymalizacja obejmuje całe trójkąty, także wnętrze pionowej ściany, i rzeczywisty promień na końcu części skrawającej. Obsługiwane profile kontaktu: płaski, V/stożkowy, kulowy i bull-nose. Budżet podziałów lub niepewność numeryczna powodują błąd, a nie deklarację poprawnego kontaktu.
- `surface/assembly.rs`: ciągły ruch skończonych walców i stożków ściętych trzonka/oprawki względem trójkątów i obróconych uchwytów. Dodatnia dolna granica odległości potwierdza prześwit. Nierozstrzygnięta styczność lub limit iteracji nie oznacza braku kolizji. Kontrola ruchów po postprocesorze rozróżnia kontakt chwytu i oprawki z detalem oraz z półfabrykatem. Próby obrysu +Z nie obejmują wszystkich konfiguracji kinematyki.
- `surface/residual_witness.rs`: zachowawcze sprawdzenie pozostałego materiału w wybranym punkcie dla pełnych liniowych ruchów frezów o stałej osi +Z. Podział przedziałów czasu pozwala udowodnić pozostałość także wtedy, gdy najmniejsza wysokość i odległość od punktu występują w różnych chwilach. Wynik nierozstrzygnięty nie potwierdza wykonania wzoru. Warunkiem wniosku jest przekazanie wszystkich rzeczywistych ruchów i narzędzi oraz prawidłowej wysokości pełnej kolumny materiału. Generator uwzględnia wszystkie poprzednie włączone operacje i bieżące przejazdy po zmianach parametrów wspólnych. Brak ścieżek poprzednika wymaga ponownego wygenerowania.
- `surface/stock_column.rs`, `coverage.rs` i `exact_union.rs` sprawdzają pełną kolumnę pierwotnego materiału i pokrycie obrysu. Dla przyjętych trójkątów ograniczają resztkę od góry na całej powierzchni. Ruch G0 nie służy do potwierdzenia zebrania materiału. Ograniczony budżet może pozostawić wynik nierozstrzygnięty.
- `surface/outline_finish.rs` wyznacza dodatkowe przejazdy węższego frezu V. Włączenie tej opcji wymaga potwierdzenia pokrycia. Eksport sprawdza ponownie resztki i podcięcia z zaokrąglonych ruchów NC. [Projekty testowe](../examples/bitmap-strategies/README.md#kontrola-resztek-w-outline-v-carve) dotyczą zamkniętego, importowanego półfabrykatu, ostrego frezu i stałej osi +Z. Inne rodzaje półfabrykatu, częściowy obrys rzutowany oraz oś zmienna pozostają poza tym zakresem.
- `surface/exact_union.rs`: dokładne odejmowanie wielokątów wymiernych umożliwia rozpoznanie zasłonięcia przez sumę kilku ścian bez domykania szczelin. Wynik zachowuje zależności od ścian zasłaniających.
- `surface/residual_finish.rs`: wewnętrzny planner próbuje usuwać potwierdzone pozostałości drugim narzędziem, ponawiając kontrolę po każdym przejściu. Może tworzyć sprawdzane ciągłe przejazdy między punktami. Budżet lub brak dowodu nie oznacza ukończenia.
- `surface/stock_column.rs`: dla importowanej zamkniętej bryły sprawdza ciągłość materiału pod potwierdzonym fragmentem górnej powierzchni. Dokładne przecięcia bryły z graniastosłupem wykrywają wnęki i spód; dowód jest powiązany z niemodyfikowaną migawką siatki. Można następnie sprawdzić pokrycie tego fragmentu ruchem frezu.
- `surface/motion_audit.rs`: kontrola trzonka i oprawki względem modelu oraz całego narzędzia względem uchwytów dla jednej fazy narzędzia, ze znanej pozycji startowej. Obejmuje łączniki i zachowawcze pole możliwych ruchów osi G0. Wymaga rzeczywistego profilu oprawki. Nie obejmuje dodatkowego materiału poza modelem ani makr, zmian narzędzia i granic maszyny.
- `surface/compensated_path.rs`: eksperymentalny łańcuch generator obrysów → projekcja → kontakt rzeczywistego frezu → adaptacyjny podział i ciągła kontrola odcinków. Zachowuje T, posuwy i dane faz oraz stosuje limity całej operacji. Wyniki są kandydatami: nie potwierdzają usunięcia pozostałości, prześwitu oprawki i uchwytów, ruchów między ścieżkami ani dokładności NC. Nie są podłączone do produkcyjnego eksportu.
- `surface/coverage.rs` i `surface/upper_patch.rs`: adaptacyjny dowód ograniczenia pozostałości na trójkątnym fragmencie oraz sprawdzenie, czy rzeczywista ściana siatki należy do górnej obwiedni. Niejednoznaczne ściany mogą być dzielone przy zachowaniu całego ich obszaru; otrzymane fragmenty górne nadają się do sprawdzenia pozostałości. Dokładne znaki predykatów porównują nakładające się ściany, wspólne krawędzie i nawet bardzo małe różnice wysokości. Przecinające się lub nierozstrzygnięte płaty nie są uznawane za poprawne. Można też rozpoznać całą ścianę zasłoniętą przez inny płat; przed jej pominięciem trzeba sprawdzić płat zasłaniający. Nadal potrzebne jest potwierdzenie ciągłej kolumny materiału, obsługa wszystkich trójkątów, wszystkich ruchów i podłączenie do kompletnej operacji.

## Co oznacza kompensacja

Dla górnej powierzchni siatki `S(x,y)` i zamierzonego pionowego usunięcia materiału `D(x,y)` powierzchnia docelowa ma wysokość:

`T(x,y) = S(x,y) − D(x,y)`.

Poza wybranym obszarem `D=0`. Dla idealnego ostrego wzoru V o kącie całkowitym `α` pierwsze pole projektowe ma postać:

`D = min(max(signed_distance(region), 0) / tan(α/2), flat_depth)`.

Bez płaskiego dna ostatnie ograniczenie nie występuje. Kąt projektowego reliefu i geometria rzeczywiście używanego frezu muszą być rozróżnione. Inny profil końcówki albo nieosiągalna geometria nie może po cichu zmieniać projektu.

Jeżeli `b(r)` jest wysokością najniższego materiału frezu nad czubkiem w odległości promieniowej `r`, minimalna wysokość czubka przy położeniu XY `q` spełnia:

`z_min(q) = sup_p [T(p) − b(|p.xy − q|)]`, dla punktów w rzeczywistym zasięgu części skrawającej.

Dolna granica pochodzi z osiągalnego punktu kontaktu, a górna z ograniczeń na całych podtrójkątach. Podział trwa do osiągnięcia tolerancji. Błąd arytmetyki uwzględnia współrzędne modelu i regionu, kąt V, promień i długość części skrawającej. Dla bardzo ostrego kąta lub zbyt daleko odsuniętych współrzędnych operacja zgłosi przekroczenie rozdzielczości.

Mechanizm dotyczy tego samego problemu geometrycznego co [drop-cutter opisany przez OpenCAMLib](https://github.com/aewallin/opencamlib), rozszerzonego tutaj o jawne pole zamierzonego graweru. Implementacja OpenMill jest oddzielna.

### Brak zbyt głębokiego cięcia a wykonanie projektu

Wysokość większa od `z_min` zapobiega naruszeniu powierzchni docelowej, ale może pozostawić materiał. Wzór V odwzorowany pionowo na pochyłej płaszczyźnie może mieć ściankę bardziej stromą niż ten sam pionowo ustawiony frez V. Test analityczny pokazuje wymagane podniesienie czubka; nie opisuje tego wyniku jako ukończonego reliefu.

Pojedynczy trójkątny fragment można już sprawdzić adaptacyjnie względem pozostałości `A−T`, także pomiędzy próbkami. Do odbioru potrzebne jest jeszcze zbudowanie zweryfikowanej górnej powierzchni całej bryły i zastosowanie tego sprawdzenia do całego obszaru oraz wszystkich rzeczywistych ruchów. Użytkownik musi otrzymać błąd nieosiągalności lub rzeczywistą obróbkę wykańczającą odpowiednim narzędziem/ustawieniem osi. Samo podniesienie ścieżki nie domyka E7.

## Półfabrykat i punkt odniesienia oprawki

- Prostopadłościan wokół zakrzywionego modelu zawiera dodatkowy materiał nad powierzchnią. Dostępny jest teraz jawny półfabrykat `Imported model (closed solid)` ze zweryfikowanej zamkniętej siatki. Stan materiału po dowolnych wcześniejszych operacjach nadal wymaga dokładnej kontroli.
- Rdzeń ma inicjalizator siatki materiału dla prostopadłościanu, cylindra i zweryfikowanej zamkniętej siatki. Symulacja cylindra korzysta już z maski CPU i odtwarza ją przy resecie; test odczytu GPU porównuje wszystkie komórki przed zmianą i po resecie. Punktowanie zachowuje istniejącą konwencję shadera przez przesunięcie granic siatki o pół komórki. Model jest również dostępny jako półfabrykat. Jednoelementowy cache odtwarza maskę tylko przy identycznej geometrii i siatce. Ujednolicenie próbkowania renderera, SDF i marching cubes oraz asynchroniczna inicjalizacja pozostają do wykonania.
- SDF modelu służy do pomiaru odchyłki. Nie może ponownie maskować celowego usuwania materiału wewnątrz importowanego obiektu.
- `Tool.overall_length` opisuje odległość czubka od czoła oprawki, natomiast dawny test oprawki umieszczał ją przy końcu części skrawającej i pomijał sam trzonek. Nowe API wymaga jawnego `HolderOrigin`; dane trwałe i podgląd potrzebują spójnej migracji przed przełączeniem produkcyjnego sprawdzania.
- Sprawdzenie powierzchni trójkątów wymaga śledzenia całego ruchu od znanej pozycji poza bryłą. Pojedyncza poza całkowicie wewnątrz zamkniętego obiektu może nie przecinać żadnego trójkąta i nie stanowi dowodu prześwitu.

## Kolejność pozostałych prac

1. Domknąć ciągły certyfikat obwiedni części skrawającej na całych ruchach, nie tylko w punktach kontaktu.
2. Ujednolicić próbkowanie materiału, SDF i podglądu oraz dodać anulowalną inicjalizację poza wątkiem interfejsu; cache identycznej maski już działa. Cylinder i importowany model mają już inicjalną maskę i reset CPU/GPU.
3. Włączyć kompensowany plan obrysowy, kontrolę trzonka/oprawki/uchwytów i ilości pozostałego materiału. Rozdzielanie przy przerwach musi uwzględniać cały frez oraz bezpieczne łączniki.
4. Spiąć budżet błędu krzywej 2D, teselacji STEP, f32 modelu, kontaktu, segmentacji i zapisu NC; zachować ustawienia i źródła w projekcie. Aktualne domyślne odchylenie importu STEP 0,05 mm nie może być przedstawiane jako całościowa dokładność CAM 0,01 mm.
5. Wykonać kompletne próby płaszczyzny, walca, kopuły, powierzchni swobodnej, szczeliny, uskoku i elementu nieosiągalnego. Sprawdzić NC i rzeczywisty stan materiału, a następnie normalne, walec obrotowy i UV według E14.

Wyniki bieżących testów i natywnej aplikacji są rejestrowane w [głównym dzienniku V-carve](VCARVE_REALIZACJA_PL.md). Cały cel pozostaje aktywny.
