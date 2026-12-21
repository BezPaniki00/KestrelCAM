# Package OpenMill Windows x64 portable bundle + SHA256SUMS manifest (Etap E15D)
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$env:CARGO_HOME = "$Root\.local\cargo"
$env:RUSTUP_HOME = "$Root\.local\rustup"

if (-not $SkipBuild) {
    & "$Root\.local\cargo\bin\cargo.exe" build --release --locked -p openmill-ui
    if ($LASTEXITCODE -ne 0) {
        throw "Release build failed with exit code $LASTEXITCODE"
    }
}

$ExePath = Join-Path $Root "target\release\openmill.exe"
if (-not (Test-Path $ExePath)) {
    throw "Executable not found at $ExePath (run without -SkipBuild first)"
}

$StageDir = Join-Path $Root "dist\staging\OpenMill-windows-x64"
$ZipPath = Join-Path $Root "dist\OpenMill-windows-x64.zip"

if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
New-Item -ItemType Directory -Force -Path "$StageDir\scripts","$StageDir\docs" | Out-Null

Copy-Item $ExePath "$StageDir\openmill.exe"
Copy-Item "$Root\scripts\step_to_mesh.py" "$StageDir\scripts\step_to_mesh.py" -ErrorAction SilentlyContinue
Copy-Item "$Root\README.md" "$StageDir\README.md" -ErrorAction SilentlyContinue
Copy-Item "$Root\docs\STATUS_REALIZACJI_PL.md" "$StageDir\docs\STATUS_REALIZACJI_PL.md" -ErrorAction SilentlyContinue
foreach ($dir in @("machines", "tools", "examples")) {
    $src = Join-Path $Root $dir
    if (Test-Path $src) {
        Copy-Item $src (Join-Path $StageDir $dir) -Recurse -Force
    }
}

$Hashes = Get-ChildItem -Path $StageDir -Recurse -File | ForEach-Object {
    $h = (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLower()
    $rel = $_.FullName.Substring($StageDir.Length + 1).Replace("\", "/")
    "$h  $rel"
}
Set-Content -Path "$StageDir\SHA256SUMS.txt" -Value $Hashes -Encoding UTF8

Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -Force
Write-Host "Packaged portable OpenMill bundle: $ZipPath"
