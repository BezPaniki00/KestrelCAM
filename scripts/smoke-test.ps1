param([string]$Bundle='examples/projected-vcarve/demo.omp',[string]$Output='docs/realizacja/gui-final',[string]$VectorSource='',[switch]$NoBuild)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path $PSScriptRoot -Parent
Set-Location -LiteralPath $projectRoot
$localCargo=Join-Path $projectRoot '.local/cargo/bin/cargo.exe'
if (Test-Path -LiteralPath $localCargo) {
    $env:CARGO_HOME=Join-Path $projectRoot '.local/cargo'
    $env:RUSTUP_HOME=Join-Path $projectRoot '.local/rustup'
    $cargoExecutable=$localCargo
} else {$cargoExecutable='cargo'}
if (-not $NoBuild) {
    & $cargoExecutable build --locked -p openmill-ui
    if ($LASTEXITCODE -ne 0) {exit $LASTEXITCODE}
}
$bundlePath=(Resolve-Path -LiteralPath $Bundle).Path
$outputPath=$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
New-Item -ItemType Directory -Path $outputPath -Force | Out-Null
$reportPath=Join-Path $outputPath 'report.json'
if (Test-Path -LiteralPath $reportPath) {Remove-Item -LiteralPath $reportPath}
$smokeArgs=@('--smoke-test',('"'+$bundlePath+'"'),('"'+$outputPath+'"'))
$executable=Join-Path $projectRoot 'target/debug/openmill.exe'
$previousVectorSource=$env:OPENMILL_SMOKE_VECTOR_SOURCE
$previousAppData=$env:APPDATA
$smokeAppData=Join-Path $outputPath 'AppData'
New-Item -ItemType Directory -Path $smokeAppData -Force | Out-Null
try {
    $env:APPDATA=$smokeAppData
    if ($VectorSource) {$env:OPENMILL_SMOKE_VECTOR_SOURCE=(Resolve-Path -LiteralPath $VectorSource).Path}
    else {Remove-Item -LiteralPath Env:OPENMILL_SMOKE_VECTOR_SOURCE -ErrorAction SilentlyContinue}
    $process=Start-Process -FilePath $executable -ArgumentList $smokeArgs -WorkingDirectory $projectRoot -WindowStyle Hidden -RedirectStandardOutput (Join-Path $outputPath 'stdout.log') -RedirectStandardError (Join-Path $outputPath 'stderr.log') -PassThru
} finally {
    if ($null -eq $previousAppData) {Remove-Item -LiteralPath Env:APPDATA -ErrorAction SilentlyContinue}
    else {$env:APPDATA=$previousAppData}
    if ($null -eq $previousVectorSource) {Remove-Item -LiteralPath Env:OPENMILL_SMOKE_VECTOR_SOURCE -ErrorAction SilentlyContinue}
    else {$env:OPENMILL_SMOKE_VECTOR_SOURCE=$previousVectorSource}
}
$deadline=[DateTime]::UtcNow.AddSeconds(100)
while (-not $process.HasExited -and [DateTime]::UtcNow -lt $deadline) {Start-Sleep -Milliseconds 250;$process.Refresh()}
if (-not $process.HasExited) {Stop-Process -Id $process.Id;throw 'GUI smoke test exceeded 100 seconds'}
if (-not (Test-Path -LiteralPath $reportPath)) {throw 'GUI did not write a report; inspect stderr.log'}
$report=Get-Content -LiteralPath $reportPath -Raw | ConvertFrom-Json
if (-not $report.passed) {throw ($report | ConvertTo-Json -Depth 10)}
$report | ConvertTo-Json -Depth 10
exit 0
