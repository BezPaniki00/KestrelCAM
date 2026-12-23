# PowerShell 7. Dry run by default. Only generated smoke-test payloads.
[CmdletBinding()]
param(
    [ValidateRange(0, 87600)][int]$OlderThanHours = 24,
    [switch]$Apply
)
$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath (Split-Path -Parent $PSScriptRoot)).FullName
if (-not (Test-Path -LiteralPath (Join-Path $root 'openmill-ui/Cargo.toml') -PathType Leaf)) {
    throw 'OpenMill project root not found.'
}
$target = Join-Path $root 'target'
$audit = Join-Path $target 'audit'
if (-not (Test-Path -LiteralPath $audit -PathType Container)) { return }
$cutoff = [datetime]::UtcNow.AddHours(-$OlderThanHours)
$payload = @('design.ppm', 'plan.ppm', 'simulation.ppm', 'depths.f32', 'stock.stl')
$prefix = $audit + [IO.Path]::DirectorySeparatorChar
$active = @(Get-Process -Name OpenMill -ErrorAction SilentlyContinue | ForEach-Object {
    if (-not $_.Path) { throw 'Cannot identify running OpenMill instance.' }
    Split-Path -LiteralPath $_.Path
})

function Test-OpenMillAuditPath([string]$Path) {
    $full = [IO.Path]::GetFullPath($Path)
    if (-not $full.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { return $false }
    # Do not follow symlinks, directory junctions or other reparse points.
    for ($p = $full; $p -ne $root; $p = [IO.Path]::GetDirectoryName($p)) {
        if (-not $p -or ([IO.File]::GetAttributes($p) -band [IO.FileAttributes]::ReparsePoint)) {
            return $false
        }
    }
    return $true
}

foreach ($p in @($target, $audit)) {
    if ([IO.File]::GetAttributes($p) -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Refusing to clean redirected build directories.'
    }
}
$pending = [Collections.Generic.Stack[string]]::new()
$pending.Push($audit)
$files = while ($pending.Count) {
    $dir = $pending.Pop()
    if ($dir -in $active -or (Split-Path -Leaf $dir) -in @('AppData', 'pass-direction-gui')) { continue }
    if (Test-Path -LiteralPath (Join-Path $dir '.keep')) { continue }
    $entries = @(Get-ChildItem -LiteralPath $dir -Force)
    foreach ($entry in $entries) {
        if ($entry.PSIsContainer -and -not ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            $pending.Push($entry.FullName)
        }
    }
    if ($dir -eq $audit) { continue }
    # Legacy test launchers were copied to a dedicated single-file directory.
    if ($entries.Count -eq 1 -and $entries[0].Name -eq 'OpenMill.exe' -and
        (Split-Path -Parent $dir) -eq $audit -and (Split-Path -Leaf $dir) -match '^[a-z0-9-]+-bin$') {
        $items = $entries
    } else {
        $report = Join-Path $dir 'report.json'
        if (-not (Test-Path -LiteralPath $report -PathType Leaf) -or -not (Test-OpenMillAuditPath $report)) { continue }
        $info = Get-Item -LiteralPath $report
        if ($info.LastWriteTimeUtc -gt $cutoff -or $info.Length -gt 2MB) { continue }
        try { $data = Get-Content -LiteralPath $report -Raw -Encoding utf8 | ConvertFrom-Json } catch { continue }
        if ($data.passed -isnot [bool] -or $null -eq $data.log) { continue }
        $allowed = $payload
        if ($data.passed -and $data.bitmap_preview_matches_saved_paths -eq $true) {
            $allowed += @('bitmap-beginner.ppm', 'bitmap-advanced.ppm')
        }
        $items = @($entries | Where-Object { $_.Name -in $allowed })
    }
    foreach ($item in $items) {
        if (-not $item.PSIsContainer -and $item.LastWriteTimeUtc -le $cutoff -and (Test-OpenMillAuditPath $item.FullName)) {
            $item
        }
    }
}
$files = @($files | Where-Object { $null -ne $_ })
$files | Group-Object Name | ForEach-Object {
    [PSCustomObject]@{ File = $_.Name; Count = $_.Count; MiB = [math]::Round(($_.Group | Measure-Object Length -Sum).Sum / 1MB, 2) }
}
if ($Apply) {
    foreach ($file in $files) {
        if (-not (Test-OpenMillAuditPath $file.FullName)) { throw 'Path changed during cleanup.' }
        $current = Get-Item -LiteralPath $file.FullName
        if ($current.PSIsContainer -or $current.LastWriteTimeUtc -ne $file.LastWriteTimeUtc -or $current.Length -ne $file.Length) {
            throw 'Test output changed during cleanup.'
        }
        Remove-Item -LiteralPath $file.FullName -ErrorAction Stop
    }
}
[PSCustomObject]@{ Applied = $Apply.IsPresent; Files = $files.Count; Bytes = [long]($files | Measure-Object Length -Sum).Sum }
