# Historical GUI-only unregistration compatibility. New installs use the native controller.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidateSet('Register', 'Unregister')][string]$Action,
    [Parameter(Mandatory = $true)][string]$InstallDirectory
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($Action -eq 'Register') {
    throw 'GUI-only identity registration is disabled. Use the independent Service installation controller.'
}
function Get-CheckedDirectory([string]$Path) {
    $full = [System.IO.Path]::GetFullPath($Path)
    if ($full.StartsWith('\\?\')) { $full = $full.Substring(4) }
    if ($full.Length -lt 3 -or $full[1] -ne ':' -or $full[2] -ne [char]92) {
        throw 'Identity owner must be on an absolute local drive.'
    }
    $item = Get-Item -LiteralPath $full -Force
    if (-not $item.PSIsContainer) { throw 'Identity owner directory is invalid.' }
    $cursor = $item
    while ($null -ne $cursor) {
        if (($cursor.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw 'Identity owner directory cannot contain aliases.'
        }
        $cursor = $cursor.Parent
    }
    return $item.FullName.TrimEnd([char]92)
}
$installRoot = Get-CheckedDirectory $InstallDirectory
if (Test-Path -LiteralPath (Join-Path $installRoot 'oris-service.exe')) {
    throw 'This legacy helper cannot unregister an independent Service package.'
}
$metadataFile = Join-Path $installRoot 'windows/identity.json'
if (-not (Test-Path -LiteralPath $metadataFile -PathType Leaf)) { exit 0 }
$metadata = Get-Content -LiteralPath $metadataFile -Raw | ConvertFrom-Json
if ($metadata.name -ne 'JaydenH.ORIS' -or $metadata.applicationId -ne 'OrisDesktop') {
    throw 'Legacy identity metadata is invalid.'
}
$expectedVersion = ([Version]$metadata.version).ToString()
$null = [Windows.Management.Deployment.PackageManager, Windows.Management.Deployment, ContentType = WindowsRuntime]
$manager = [Windows.Management.Deployment.PackageManager]::new()
$candidates = @($manager.FindPackagesForUser('') | Where-Object {
    $_.Id.Name -eq $metadata.name -and $_.Id.Publisher -eq $metadata.publisher -and
    ('{0}.{1}.{2}.{3}' -f $_.Id.Version.Major, $_.Id.Version.Minor, $_.Id.Version.Build, $_.Id.Version.Revision) -eq $expectedVersion
})
if ($candidates.Count -gt 1) { throw 'Ambiguous legacy registration; no package was removed.' }
foreach ($package in $candidates) {
    # A different version/location belongs to another installation. Missing
    # native metadata fails closed; never fall back to name/publisher deletion.
    $external = Get-CheckedDirectory $package.EffectiveExternalLocation.Path
    if (-not [String]::Equals($external, $installRoot, [StringComparison]::OrdinalIgnoreCase)) { continue }
    $manifestPath = Join-Path $package.InstalledLocation.Path 'AppxManifest.xml'
    [xml]$manifest = Get-Content -LiteralPath $manifestPath -Raw
    $namespaces = [System.Xml.XmlNamespaceManager]::new($manifest.NameTable)
    $namespaces.AddNamespace('a', 'http://schemas.microsoft.com/appx/manifest/foundation/windows10')
    $apps = $manifest.SelectNodes('/a:Package/a:Applications/a:Application', $namespaces)
    if ($apps.Count -ne 1 -or $apps[0].GetAttribute('Id') -ne 'OrisDesktop' -or
        $apps[0].GetAttribute('Executable') -ne 'oris-desktop.exe') { continue }
    Remove-AppxPackage -Package $package.Id.FullName
}
