# Package OpenMill Windows x64 portable bundle + SHA256SUMS manifest (Etap E15D)
param(
    [switch]$SkipBuild,
    [switch]$AuditOnly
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

# The STEP adapter is compiled into the executable. Include its install list.
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$files = [ordered]@{'openmill.exe' = $ExePath}
foreach ($name in @('LICENSE','NOTICE','README.md','GUIDE.md','docs/URUCHOMIENIE_PL.md',
                    'docs/STATUS_REALIZACJI_PL.md','scripts/requirements-step.txt')) {
    $files[$name] = Join-Path $Root $name
}
# These folders also hold private user projects and tool definitions.
foreach ($rel in (Get-Content -LiteralPath "$PSScriptRoot\windows-assets.txt" -Encoding UTF8)) {
    if ($rel -notmatch '^(machines|tools|examples)/([a-zA-Z0-9_-]+/)*[a-zA-Z0-9_-][a-zA-Z0-9_.-]*$' -or $files.Contains($rel)) {
        throw "Invalid or duplicate package asset: $rel"
    }
    $path = Join-Path $Root $rel
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing package asset: $rel" }
    $files[$rel] = $path
}

# Build and verify in memory before touching the destination.
$buffer = [IO.MemoryStream]::new()
try {
    $archive = [IO.Compression.ZipArchive]::new($buffer, 'Create', $true)
    try {
        $lines = foreach ($name in $files.Keys) {
            $path = $files[$name]
            $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $path, $name)
            "$hash  $name"
        }
        $writer = [IO.StreamWriter]::new($archive.CreateEntry('SHA256SUMS.txt').Open())
        try { foreach ($line in $lines) { $writer.WriteLine($line) } }
        finally { $writer.Dispose() }
    } finally { $archive.Dispose() }

    $buffer.Position = 0
    $archive = [IO.Compression.ZipArchive]::new($buffer, 'Read', $true)
    try {
        $reader = [IO.StreamReader]::new($archive.GetEntry('SHA256SUMS.txt').Open())
        try { $manifest = $reader.ReadToEnd().TrimEnd() -split "\r?\n" }
        finally { $reader.Dispose() }
        if ($manifest.Count -ne $files.Count -or $archive.Entries.Count -ne $files.Count + 1) {
            throw 'Unexpected package size or manifest length'
        }
        foreach ($line in $manifest) {
            $expected, $name = $line -split '  ', 2
            $stream = $archive.GetEntry($name).Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($actual -ne $expected) { throw "Checksum mismatch for $name" }
        }
    } finally { $archive.Dispose() }
    Write-Host "Verified $($files.Count) files in $($buffer.Length) bytes"
    if (-not $AuditOnly) {
        $ZipPath = Join-Path $Root 'dist\OpenMill-windows-x64.zip'
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $ZipPath))
        [IO.File]::WriteAllBytes($ZipPath, $buffer.ToArray())
        Write-Host "Packaged portable OpenMill bundle: $ZipPath"
    }
} finally { $buffer.Dispose() }
