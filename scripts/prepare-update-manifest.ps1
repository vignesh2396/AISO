<#
.SYNOPSIS
    Builds the updater manifest (latest.json) from a signed Tauri bundle.

.DESCRIPTION
    Tauri produces the installer and its .sig; the updater feed needs a small
    JSON manifest. This script assembles it. Upload the installer and
    latest.json to the release feed afterwards (same base URL).

    The signing key must be the same one whose public key is in
    tauri.conf.json, or installed apps will reject the update.

.PARAMETER Version
    Version being released. Must match tauri.conf.json.

.PARAMETER DownloadUrl
    Public URL of the installer asset.

.PARAMETER Notes
    Release notes shown in the update prompt.

.PARAMETER BundleDir
    Directory containing the installer and its .sig.

.EXAMPLE
    ./scripts/prepare-update-manifest.ps1 -Version 0.1.1 `
        -DownloadUrl "https://github.com/vignesh2396/AISO/releases/download/v0.1.1/AISO_0.1.1_x64-setup.exe" `
        -Notes "Tray mode and updater"
#>
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$DownloadUrl,
    [string]$Notes = "",
    [string]$BundleDir = "apps/desktop/src-tauri/target/release/bundle/nsis"
)

$ErrorActionPreference = "Stop"

$signatureFile = Join-Path $BundleDir "AISO_${Version}_x64-setup.exe.sig"
if (-not (Test-Path $signatureFile)) {
    throw "missing signature: $signatureFile (build with tauri.updater.conf.json and the signing key)"
}

$manifest = [ordered]@{
    version   = $Version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    platforms = [ordered]@{
        "windows-x86_64" = [ordered]@{
            signature = (Get-Content $signatureFile -Raw).Trim()
            url       = $DownloadUrl
        }
    }
}

$out = Join-Path $BundleDir "latest.json"
$json = $manifest | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText(
    (Resolve-Path $BundleDir).Path + "\latest.json",
    $json,
    [System.Text.UTF8Encoding]::new($false)
)

Write-Output "wrote $out"
Write-Output "next: upload the installer and latest.json to the release feed"
