# GitHub's Packer template for windows-2025 (runner-images,
# images/windows/templates/build.windows-2025.pkr.hcl), provisioner by
# provisioner, cut into stages at its restarts: each stage is one boot of
# the VM and one layer of the image. Sourced by run.ps1. Where it differs
# (Windows 11 client, not Server 2025; a VM with Secure Boot; no Azure):
#   - compat.ps1 makes GitHub's helpers take this Windows for Server 2025
#     x64, and Visual Studio Community (Build Tools' and Community's
#     components) instead of Enterprise;
#   - Server-only steps are left out: Install-WindowsFeatures (Server's
#     Install-WindowsFeature; the client's optional features instead),
#     Docker and Compose (Windows containers need Server; Compose's own
#     test needs Docker), Service Fabric (Server);
#   - TESTSIGNING is not set (Secure Boot forbids it);
#   - Windows Update is left out: its client checks Microsoft's own
#     certificates, so it cannot be recorded, and the media is dated;
#   - Visual Studio's extensions in stage 5, VSIXInstaller run per machine and
#     (compat.ps1); no SSIS (its own installer never finished);
#   - no Sysprep: the image keeps the box's activation.
$IV = @{ IMAGE_FOLDER = $IF; TEMP_DIR = $TEMP; IMAGE_VERSION = (Get-Content "$P\image-version"); IMAGE_OS = 'win25';
    AGENT_TOOLSDIRECTORY = 'C:\hostedtoolcache\windows'; IMAGEDATA_FILE = 'C:\imagedata.json' }

switch ($stage) {
    1 {
        Inline @("New-Item -Path $IF -ItemType Directory -Force", "New-Item -Path $TEMP -ItemType Directory -Force")
        Copy-Item -Recurse "$SRC\assets", "$SRC\scripts", "$SRC\toolsets" "$IF\"
        Copy-Item -Recurse "$P\runner-images\helpers\software-report-base" "$IF\scripts\docs-gen\"
        Inline @(
            "Move-Item '$IF\assets\post-gen' 'C:\post-generation'",
            "Remove-Item -Recurse '$IF\assets'",
            "Move-Item '$IF\scripts\docs-gen' '$IF\SoftwareReport'",
            "Move-Item '$IF\scripts\helpers' '$HS\ImageHelpers'",
            "New-Item -Type Directory -Path '$HS\TestsHelpers\'",
            "Move-Item '$IF\scripts\tests\Helpers.psm1' '$HS\TestsHelpers\TestsHelpers.psm1'",
            "Move-Item '$IF\scripts\tests' '$IF\tests'",
            "Remove-Item -Recurse '$IF\scripts'",
            "Move-Item '$IF\toolsets\toolset-2025.json' '$IF\toolset.json'",
            "Remove-Item -Recurse '$IF\toolsets'")
        # ours: the helpers as this Windows needs them, the toolset's edition
        Inline @("& '$P\compat.ps1' '$HS\ImageHelpers' '$IF\toolset.json'")
        Scripts $IV @('Configure-WindowsDefender.ps1', 'Configure-PowerShell.ps1', 'Install-PowerShellModules.ps1',
            'Install-WSL2.ps1')
        Inline @("& '$P\features.ps1'")
        Scripts $IV @('Install-Chocolatey.ps1', 'Configure-BaseImage.ps1', 'Configure-ImageDataFile.ps1',
            'Configure-SystemEnvironment.ps1', 'Configure-DotnetSecureChannel.ps1')
    }
    2 {
        Inline @("Set-Service -Name wlansvc -StartupType Manual -ErrorAction SilentlyContinue",
            "if ((Get-Service -Name wlansvc -ErrorAction SilentlyContinue).Status -eq 'Running') { Stop-Service -Name wlansvc }")
        Scripts $VARS @('Install-PowershellCore.ps1', 'Install-WebPlatformInstaller.ps1')
    }
    3 {
        Inline @("& '$P\compat.ps1' '$HS\ImageHelpers' '$IF\toolset.json'")
        Scripts $VARS @('Install-VisualStudio.ps1', 'Install-KubernetesTools.ps1') @(0, 3010)
    }
    4 {
        Inline @("& '$P\compat.ps1' '$HS\ImageHelpers' '$IF\toolset.json'")
        Scripts $VARS @('Install-Wix.ps1', 'Install-AzureCli.ps1', 'Install-AzureDevOpsCli.ps1',
            'Install-ChocolateyPackages.ps1', 'Install-JavaTools.ps1', 'Install-Kotlin.ps1', 'Install-OpenSSL.ps1')
    }
    5 {
        # after Visual Studio, with compat.ps1's VSIXInstaller arguments
        Inline @("& '$P\compat.ps1' '$HS\ImageHelpers' '$IF\toolset.json'")
        Scripts $VARS @('Install-VSExtensions.ps1')
        # `bash` is Git's, as on GitHub's runners: on Windows 11 System32 has
        # WSL's launcher of that name, which comes first otherwise
        Inline @('$m = [Environment]::GetEnvironmentVariable(''Path'', ''Machine'')',
            'if ($m -notlike ''C:\Program Files\Git\bin;*'') { [Environment]::SetEnvironmentVariable(''Path'', ''C:\Program Files\Git\bin;'' + $m, ''Machine'') }')
        Scripts $VARS @('Install-ActionsCache.ps1', 'Install-Ruby.ps1', 'Install-PyPy.ps1', 'Install-Toolset.ps1',
            'Configure-Toolset.ps1', 'Install-NodeJS.ps1', 'Install-AndroidSDK.ps1', 'Install-PowershellAzModules.ps1',
            'Install-Pipx.ps1', 'Install-Git.ps1', 'Install-GitHub-CLI.ps1', 'Install-PHP.ps1', 'Install-Rust.ps1',
            'Install-Sbt.ps1', 'Install-Chrome.ps1', 'Install-EdgeDriver.ps1', 'Install-Firefox.ps1', 'Install-Selenium.ps1',
            'Install-IEWebDriver.ps1', 'Install-Apache.ps1', 'Install-Nginx.ps1', 'Install-Msys2.ps1',
            'Install-WinAppDriver.ps1', 'Install-R.ps1', 'Install-AWSTools.ps1', 'Install-DACFx.ps1', 'Install-MysqlCli.ps1',
            'Install-SQLPowerShellTools.ps1', 'Install-SQLOLEDBDriver.ps1', 'Install-DotnetSDK.ps1', 'Install-Mingw64.ps1',
            'Install-Haskell.ps1', 'Install-Stack.ps1', 'Install-Miniconda.ps1', 'Install-AzureCosmosDbEmulator.ps1',
            'Install-Zstd.ps1', 'Install-Vcpkg.ps1', 'Install-Bazel.ps1', 'Install-RootCA.ps1', 'Install-MongoDB.ps1',
            'Install-CodeQLBundle.ps1', 'Configure-Diagnostics.ps1')
        Scripts $VARS @('Install-PostgreSQL.ps1', 'Configure-DynamicPort.ps1', 'Configure-GDIProcessHandleQuota.ps1',
            'Configure-Shell.ps1', 'Configure-DeveloperMode.ps1', 'Invoke-Cleanup.ps1', 'Install-LLVM.ps1')
    }
    6 {
        Scripts $VARS @('Invoke-Cleanup.ps1')
        Invoke-AsInstaller 'RunAll-Tests.ps1' "& '$IF\tests\RunAll-Tests.ps1'" $VARS
        Inline @("if (-not (Test-Path $IF\tests\testResults.xml)) { throw '$IF\tests\testResults.xml not found' }")
        Inline @("pwsh -File '$IF\SoftwareReport\Generate-SoftwareReport.ps1'") @{ IMAGE_VERSION = $IV.IMAGE_VERSION; IMAGE_FOLDER = $IF }
        Results @('C:\software-report.md', 'C:\software-report.json', "$IF\tests\testResults.xml")
        Scripts @{ INSTALL_USER = 'installer' } @('Install-NativeImages.ps1', 'Configure-System.ps1', 'Configure-User.ps1',
            'Post-Build-Validation.ps1')
    }
    7 {
        # ours: nothing of the build may stay that runs as SYSTEM or an
        # administrator from a disk a job could bring: the stage task, its
        # script, the build key, the stage's copy, the install user and its
        # profile; checked gone, or the image fails
        Unregister-ScheduledTask -TaskName 'Commonty image stage' -Confirm:$false -ErrorAction SilentlyContinue
        Remove-Item -Force 'C:\ProgramData\Commonty\ci\stage.ps1', 'C:\ProgramData\Commonty\ci\stage.key' -ErrorAction SilentlyContinue
        Remove-Item -Recurse -Force 'C:\ProgramData\Commonty\ci\stage' -ErrorAction SilentlyContinue
        $sid = (Get-LocalUser installer -ErrorAction SilentlyContinue).SID
        Remove-LocalUser installer -ErrorAction SilentlyContinue
        if ($sid) { Get-CimInstance Win32_UserProfile | Where-Object SID -eq $sid.Value | Remove-CimInstance -ErrorAction SilentlyContinue }
        $left = @()
        if (Get-ScheduledTask -TaskName 'Commonty image stage' -ErrorAction SilentlyContinue) { $left += 'the stage task' }
        foreach ($f in 'stage.ps1', 'stage.key', 'stage') { if (Test-Path "C:\ProgramData\Commonty\ci\$f") { $left += $f } }
        if (Get-LocalUser installer -ErrorAction SilentlyContinue) { $left += 'the installer account' }
        if ($left) { Say "left in the image: $($left -join ', ')"; Finish 92 }
    }
}
