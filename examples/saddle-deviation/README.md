# Siodło z falą

[Projekt OMP](demo.omp) służy do sprawdzania mapy odchyłek. Półfabrykat ma 18,3 × 18,1 × 4 mm. Przed symulacją jego górna powierzchnia leży na Z = 0. Nad tą płaszczyzną leżą dwa narożniki modelu, więc część braku materiału istnieje już przed wierceniem. Płaskie wiertło Ø2,4 mm schodzi do Z = −3 mm.

W zakładce **Obróbka CAM** wygeneruj ścieżki. W **Symulacja i NC** przesuń suwak do 100% i wybierz **Porównaj z modelem** z tolerancją ±0,05 mm. Niebieskie i czerwone narożniki powinny występować naprzemiennie. Zielony pas oddziela naddatek od brakującego materiału. Środek otworu jest czerwony.

## Sprawdzenie automatyczne

Z katalogu głównego po zbudowaniu wersji Release w PowerShell można uruchomić poniższe polecenia. Test zapisuje zrzuty, raport i programy kontrolne w osobnym katalogu.

```powershell
$out = "target/audit/saddle-" + (Get-Date -Format yyyyMMdd-HHmmss)
$env:OPENMILL_SMOKE_DEVIATION = '1'
try {
    $app = Start-Process -FilePath ./target/release/openmill.exe -WindowStyle Hidden -Wait -PassThru -ArgumentList '--smoke-test','examples/saddle-deviation/demo.omp',$out
    if ($app.ExitCode -ne 0) { throw "OpenMill zakończył test z błędem" }
    python examples/saddle-deviation/check.py "$out/report.json"
} finally {
    $env:OPENMILL_SMOKE_DEVIATION = $null
}
```

[Skrypt](check.py) wymaga Pythona 3.11 i biblioteki standardowej. Czyta osadzony STL o znanej kolejności 2432 trójkątów. W dwóch rozdzielczościach oblicza objętości z przekrojów pionowych, z tolerancją odłożoną wzdłuż normalnej każdej ściany. Na styku trójkątów to przybliżenie. Wzorcowy otwór jest idealnym walcem. Raport OpenMill pochodzi z materiału zapisanego w wokselach. Kryterium różnicy poniżej 1% dotyczy tylko tej próby.
