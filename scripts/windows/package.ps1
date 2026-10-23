# Release packaging is explicit and uses a certificate already trusted by recipients.
[CmdletBinding()]
param([string]$CertificateThumbprint, [string]$Publisher = 'CN=Jayden H')
$ErrorActionPreference = 'Stop'
throw 'GUI-only Windows installers are disabled during the independent Service refactor. Use build-service-dev.py for isolated development artifacts; the installed Service/migration package is not implemented yet.'
$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$configuration = Get-Content -LiteralPath (Join-Path $projectRoot 'src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json
$version = "$($configuration.version).0"
& (Join-Path $PSScriptRoot 'build-identity.ps1') -CertificateThumbprint $CertificateThumbprint -Publisher $Publisher -Version $version
$previousPublisher = $env:ORIS_WINDOWS_PUBLISHER
try {
    $env:ORIS_WINDOWS_PUBLISHER = $Publisher
    Push-Location $projectRoot
    try {
        & pnpm.cmd tauri build --target x86_64-pc-windows-msvc --config src-tauri/tauri.windows-identity.conf.json
        if ($LASTEXITCODE -ne 0) { throw 'Windows application packaging failed.' }
    } finally { Pop-Location }
} finally {
    $env:ORIS_WINDOWS_PUBLISHER = $previousPublisher
}
