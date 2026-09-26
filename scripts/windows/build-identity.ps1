# Build and sign with an existing certificate. Never creates or trusts certificates.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$CertificateThumbprint,
    [string]$Publisher = 'CN=Jayden H',
    [string]$Version = '0.1.0.0'
)
$ErrorActionPreference = 'Stop'
if ($CertificateThumbprint -notmatch '^[0-9A-Fa-f]{40}$') { throw 'Use an existing certificate SHA-1 thumbprint.' }
if ($Version -notmatch '^\d+\.\d+\.\d+\.\d+$') { throw 'Version must contain four numeric components.' }
foreach ($tool in @('makeappx.exe', 'signtool.exe')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "Missing $tool. Use a Windows SDK developer shell." }
}
$certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$CertificateThumbprint"
if ($certificate.Subject -ne $Publisher -or -not $certificate.HasPrivateKey) { throw 'Certificate subject must match Publisher and contain a private key.' }
$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$staging = Join-Path $projectRoot '.native-build/windows-identity'
$assets = Join-Path $staging 'Assets'
$output = Join-Path $projectRoot 'src-tauri/resources/windows-identity'
New-Item -ItemType Directory -Force -Path $assets, $output | Out-Null
$template = Get-Content -LiteralPath (Join-Path $projectRoot 'src-tauri/native/windows/identity.appxmanifest') -Raw
$escapedPublisher = [System.Security.SecurityElement]::Escape($Publisher)
$manifest = $template.Replace('__PUBLISHER__', $escapedPublisher).Replace('__VERSION__', $Version)
[System.IO.File]::WriteAllText((Join-Path $staging 'AppxManifest.xml'), $manifest, [System.Text.UTF8Encoding]::new($false))
foreach ($icon in @('StoreLogo.png', 'Square150x150Logo.png', 'Square44x44Logo.png')) {
    Copy-Item -LiteralPath (Join-Path $projectRoot "src-tauri/icons/$icon") -Destination (Join-Path $assets $icon) -Force
}
$package = Join-Path $output 'OrisIdentity.msix'
& makeappx.exe pack /o /d $staging /nv /p $package
if ($LASTEXITCODE -ne 0) { throw 'Identity package creation failed.' }
& signtool.exe sign /fd SHA256 /sha1 $CertificateThumbprint /s My $package
if ($LASTEXITCODE -ne 0) { throw 'Identity package signing failed.' }
$metadata = @{ name = 'JaydenH.ORIS'; publisher = $Publisher; version = $Version; applicationId = 'OrisDesktop' } | ConvertTo-Json
[System.IO.File]::WriteAllText((Join-Path $output 'identity.json'), $metadata, [System.Text.UTF8Encoding]::new($false))
Write-Output "Built signed identity package: $package"
