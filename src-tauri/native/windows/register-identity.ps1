[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidateSet('Register', 'Unregister')][string]$Action,
    [Parameter(Mandatory = $true)][string]$InstallDirectory
)
$ErrorActionPreference = 'Stop'
$installRoot = [System.IO.Path]::GetFullPath($InstallDirectory)
$metadataFile = Join-Path $installRoot 'windows/identity.json'
if (-not (Test-Path -LiteralPath $metadataFile)) { exit 0 }
$metadata = Get-Content -LiteralPath $metadataFile -Raw | ConvertFrom-Json
if ($metadata.name -ne 'JaydenH.ORIS' -or $metadata.applicationId -ne 'OrisDesktop') { throw 'Identity package metadata is invalid.' }
$existing = @(Get-AppxPackage -Name 'JaydenH.ORIS' | Where-Object { $_.Publisher -eq $metadata.publisher })
if ($Action -eq 'Unregister') {
    foreach ($package in $existing) { Remove-AppxPackage -Package $package.PackageFullName }
    exit 0
}
if (-not (Test-Path -LiteralPath (Join-Path $installRoot 'oris-desktop.exe'))) { throw 'The ORIS executable is missing.' }
$packagePath = Join-Path $installRoot 'windows/OrisIdentity.msix'
if (-not (Test-Path -LiteralPath $packagePath)) { throw 'The signed identity package is missing.' }
# A previously registered version can point to a different installation directory.
# Windows requires removing that exact version before registering it again.
foreach ($package in $existing | Where-Object { $_.Version.ToString() -eq $metadata.version }) {
    Remove-AppxPackage -Package $package.PackageFullName
}
Add-AppxPackage -Path $packagePath -ExternalLocation $installRoot
