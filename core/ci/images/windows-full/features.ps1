# In place of GitHub's Install-WindowsFeatures.ps1 (Server's
# Install-WindowsFeature): the toolset's features this client edition has,
# as optional features. Containers and Hyper-V are Server's or Pro's and
# are left out where the edition has none. .NET 3.5 (NetFx3) is left out:
# Windows takes it from Windows Update, which the build's network cannot
# carry (its client checks Microsoft's own certificates).
$ErrorActionPreference = 'Stop'
$have = (Get-WindowsOptionalFeature -Online).FeatureName
foreach ($name in 'Microsoft-Windows-Subsystem-Linux', 'VirtualMachinePlatform', 'HypervisorPlatform', 'Client-ProjFS',
    'NetFx4-AdvSrvs', 'Containers', 'Microsoft-Hyper-V-All') {
    if ($have -notcontains $name) { Write-Host "not in this edition: $name"; continue }
    Write-Host "Activating Windows Optional Feature '$name'..."
    Enable-WindowsOptionalFeature -Online -FeatureName $name -All -NoRestart | Out-Null
}
