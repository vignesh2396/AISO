<#
.SYNOPSIS
    Collects an AISO hardware compatibility and overhead report for this machine.

.DESCRIPTION
    Runs `aiso info`, samples telemetry for a while, measures the observer's CPU
    share and working set, and prints a markdown block suitable for
    docs/benchmarks/hardware-matrix.md.

    Read-only with respect to Windows: it never changes system settings. It only
    builds the project, writes a temporary SQLite file, and measures the process.

.PARAMETER DurationSeconds
    Measurement window length. Default 30.

.PARAMETER DbPath
    Temporary database path. Defaults to the user's temp directory.

.EXAMPLE
    ./scripts/collect-hardware-report.ps1 -DurationSeconds 30
#>
param(
    [int]$DurationSeconds = 30,
    [string]$DbPath = (Join-Path $env:TEMP "aiso-hw-report.db")
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path $cargo)) { $cargo = "cargo" }

Push-Location $repo
try {
    & $cargo build --release -p aiso --quiet
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $exe = Join-Path $repo "target\release\aiso.exe"
    if (Test-Path $DbPath) { Remove-Item $DbPath -Force }

    Write-Output '```'
    & $exe info --db $DbPath
    Write-Output '```'
    Write-Output ""

    $proc = Start-Process -FilePath $exe `
        -ArgumentList @("watch", "--db", $DbPath, "--interval", "5", "--duration", "$($DurationSeconds + 5)") `
        -PassThru
    Start-Sleep -Seconds 3

    $proc.Refresh()
    $cpuStart = $proc.TotalProcessorTime
    $windowStart = Get-Date
    Start-Sleep -Seconds $DurationSeconds
    $proc.Refresh()
    $cpuEnd = $proc.TotalProcessorTime
    $elapsed = ((Get-Date) - $windowStart).TotalSeconds
    $cores = [Environment]::ProcessorCount
    $cpuPct = (($cpuEnd - $cpuStart).TotalSeconds / $elapsed) * 100 / $cores
    $rss = $proc.WorkingSet64 / 1MB
    $peak = $proc.PeakWorkingSet64 / 1MB
    $proc.WaitForExit()

    Write-Output "| Metric | Value |"
    Write-Output "|--------|-------|"
    Write-Output ("| CPU (share of total, {0} logical cores) | {1:N2}% |" -f $cores, $cpuPct)
    Write-Output ("| Working set | {0:N1} MiB |" -f $rss)
    Write-Output ("| Peak working set | {0:N1} MiB |" -f $peak)
    Write-Output ("| Window | {0:N0} s at a 5 s sampling interval |" -f $elapsed)
}
finally {
    Pop-Location
}
