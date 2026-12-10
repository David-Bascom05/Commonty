# GitHub's helpers and toolset as this Windows needs them (plan.ps1):
# Windows 11 x64 taken for Server 2025 x64, the template's own system,
# and Visual Studio Community in place of Enterprise.
param([string]$Helpers, [string]$Toolset, [string]$Build)
$ErrorActionPreference = 'Stop'

# idempotent: plan.ps1 runs it again before Visual Studio
$install = "$Helpers\InstallHelpers.ps1"
if (-not (Select-String -Quiet -SimpleMatch 'Commonty (compat.ps1)' $install)) {
# later definitions win: dot-sourced after GitHub's own
@'

# Commonty (compat.ps1): Windows 11 x64 runs the windows-2025 template
function Test-IsWin25 { (Get-CimInstance -ClassName Win32_OperatingSystem).Caption -match '2025|Windows 11' }
function Test-IsWin11 { $false }
'@ | ForEach-Object { [IO.File]::AppendAllText($install, $_) }
}

# Community's bootstrapper: aka.ms has `vs/<version>/postGRO-<channel>/`
# links for Enterprise only (Community's lead to Bing); the plain channel
$vs = "$Helpers\VisualStudioHelpers.ps1"
# VSIXInstaller: per machine and closing what holds Visual Studio's files;
# with /quiet alone it never finished in the build VM
$text = [IO.File]::ReadAllText($vs) -replace 'postGRO-\$\{Channel\}', '$${Channel}'
$text = $text -replace "@\('/quiet', ", "@('/quiet', '/admin', '/shutdownprocesses', "
# and waited for itself only: Start-Process -Wait waits for every process it
# leaves behind too, and one of those never ends in the build VM
$at = $text.IndexOf('VSIXInstaller.exe')
$wait = $text.IndexOf('-Wait -PassThru', [Math]::Max($at, 0))
if ($at -ge 0 -and $wait -gt $at) {
    $text = $text.Substring(0, $wait) + "-PassThru`r`n            `$process.WaitForExit()" + $text.Substring($wait + '-Wait -PassThru'.Length)
}
# .NET's own writes: the profile GitHub's scripts load can shadow cmdlets' parameters
[IO.File]::WriteAllText($vs, $text)

$t = [IO.File]::ReadAllText($Toolset) | ConvertFrom-Json
$t.visualStudio.edition = 'Community'
# Enterprise's alone
$enterprise = @('Microsoft.VisualStudio.Component.TestTools.CodedUITest', 'Microsoft.VisualStudio.Component.TestTools.WebLoadTest',
    'Microsoft.VisualStudio.Component.CodeMap', 'Microsoft.VisualStudio.Component.LiveUnitTesting',
    'Microsoft.VisualStudio.Component.IntelliTrace.FrontEnd', 'Microsoft.VisualStudio.Component.DependencyValidation.Enterprise')
$t.visualStudio.workloads = @($t.visualStudio.workloads | Where-Object { $enterprise -notcontains $_ })
# SSIS's extension: its 537 MB installer (not a VSIX) never finished in the build VM
$t.visualStudio.vsix = @($t.visualStudio.vsix | Where-Object { $_ -ne 'SSIS.MicrosoftDataToolsIntegrationServices' })
[IO.File]::WriteAllText($Toolset, ($t | ConvertTo-Json -Depth 100))

# MSYS2's pacman checks its own CA bundle, and runs in the same script as the
# installer: the stage's CA into MSYS2's store as soon as it is there
# (run.ps1 adds it in later stages and takes it out at the end of each)
if ($Build) {
    $msys = "$Build\Install-Msys2.ps1"
    $text = [IO.File]::ReadAllText($msys)
    $at = $text.IndexOf('Remove-Item $installerPath')
    if ($at -lt 0) { throw "Install-Msys2.ps1 no longer removes its installer where compat.ps1 adds the CA" }
    if (-not $text.Contains('Commonty (compat.ps1)')) {
        $trust = @'
# Commonty (compat.ps1): the stage's CA in MSYS2's own store
    Copy-Item $env:SSL_CERT_FILE 'C:\msys64\etc\pki\ca-trust\source\anchors\commonty-stage.crt'
    & 'C:\msys64\usr\bin\bash.exe' -c 'PATH=/usr/bin; update-ca-trust'
    if ($LastExitCode -ne 0) { throw "update-ca-trust failed with exit code $LastExitCode" }
    
'@
        [IO.File]::WriteAllText($msys, $text.Substring(0, $at) + $trust + $text.Substring($at))
    }
}
