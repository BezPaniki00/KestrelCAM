param([switch]$Release)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path $PSScriptRoot -Parent
Set-Location -LiteralPath $projectRoot
$localCargo=Join-Path $projectRoot '.local/cargo/bin/cargo.exe'
if (Test-Path -LiteralPath $localCargo) {
    $env:CARGO_HOME=Join-Path $projectRoot '.local/cargo'
    $env:RUSTUP_HOME=Join-Path $projectRoot '.local/rustup'
    $cargoExecutable=$localCargo
} else { $cargoExecutable='cargo' }
$cargoArgs=@('run','--locked','-p','openmill-ui')
if ($Release) { $cargoArgs+='--release' }
& $cargoExecutable @cargoArgs
exit $LASTEXITCODE
