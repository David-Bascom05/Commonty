# GitHub's tests (RunAll-Tests.ps1, stage 6) for what this image is meant to
# have (plan.ps1): the tests of what it leaves out are skipped, and the
# toolset's Windows features are the client's optional features
# features.ps1 turns on where the edition has them.
param([string]$Tests, [string]$Toolset)
$ErrorActionPreference = 'Stop'

$skip = @{
    'Docker.Tests.ps1'          = @('Docker', 'DockerCompose', 'DockerWinCred', 'DockerImages')
    'WindowsFeatures.Tests.ps1' = @('Test Signed Drivers', 'Windows Updates')
    'Tools.Tests.ps1'           = @('ServiceFabricSDK')
}
foreach ($file in $skip.Keys) {
    $path = Join-Path $Tests $file
    $lines = [IO.File]::ReadAllLines($path)
    foreach ($name in $skip[$file]) {
        $pattern = '^Describe "' + [regex]::Escape($name) + '"'
        $at = -1
        for ($i = 0; $i -lt $lines.Count; $i++) { if ($lines[$i] -match $pattern) { $at = $i; break } }
        if ($at -lt 0) { throw "no Describe `"$name`" in $file" }
        $lines[$at] = "Describe `"$name`" -Skip:`$true {"
    }
    [IO.File]::WriteAllLines($path, $lines)
}

$have = (Get-WindowsOptionalFeature -Online).FeatureName
$t = [IO.File]::ReadAllText($Toolset) | ConvertFrom-Json
$t.windowsFeatures = @('Microsoft-Windows-Subsystem-Linux', 'VirtualMachinePlatform', 'HypervisorPlatform', 'Client-ProjFS',
    'NetFx4-AdvSrvs', 'Containers', 'Microsoft-Hyper-V-All') | Where-Object { $have -contains $_ } |
    ForEach-Object { [pscustomobject]@{ name = $_; optionalFeature = $true } }
[IO.File]::WriteAllText($Toolset, ($t | ConvertTo-Json -Depth 100))
