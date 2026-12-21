param([switch]$Step,[switch]$Gpu)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path $PSScriptRoot -Parent
Set-Location -LiteralPath $projectRoot
$localCargo=Join-Path $projectRoot '.local/cargo/bin/cargo.exe'
if (Test-Path -LiteralPath $localCargo) {
    $env:CARGO_HOME=Join-Path $projectRoot '.local/cargo'
    $env:RUSTUP_HOME=Join-Path $projectRoot '.local/rustup'
    $cargoExecutable=$localCargo
} else { $cargoExecutable='cargo' }
$cargoArgs=@('test','--locked','--workspace','--all-targets')
if ($Step) { $cargoArgs+=@('--','--include-ignored','--skip','gpu_') }
& $cargoExecutable @cargoArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& $cargoExecutable test --locked --workspace --doc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if ($Step) {
    $pythonExecutable=Join-Path $projectRoot '.venv-step/Scripts/python.exe'
    if ($env:OPENMILL_PYTHON) { $pythonExecutable=$env:OPENMILL_PYTHON }
    elseif (-not (Test-Path -LiteralPath $pythonExecutable)) { $pythonExecutable='python' }
    & $pythonExecutable scripts/test_step_adapter.py
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
if ($Gpu) {
    & $cargoExecutable test --locked -p openmill-ui gpu_ -- --ignored --nocapture
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
exit 0
