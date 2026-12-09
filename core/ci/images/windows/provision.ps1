# Run once by Windows Setup's first logon (autounattend.xml), from the
# payload disk (label COMMONTY): makes the fresh install a Commonty runner
# guest, activates it when the box's own key was given, takes away what the
# install left behind (the answer file with the key and password, the
# automatic logon), writes its status to the payload disk and powers off.
$ErrorActionPreference = 'Stop'
$payload = (Get-Volume | Where-Object FileSystemLabel -eq 'COMMONTY').DriveLetter + ':'
$status = Join-Path $payload 'status.txt'
Start-Transcript -Path C:\Windows\Temp\commonty-provision.log | Out-Null
try {
    $root = 'C:\ProgramData\Commonty\ci'
    New-Item -ItemType Directory -Force -Path $root, "$root\bin", "$root\work" | Out-Null
    Copy-Item "$payload\bin\*" "$root\bin" -Force
    Copy-Item "$payload\guest.json", "$payload\boot.ps1" $root -Force
    # SYSTEM and Administrators only: the job's request carries its keys
    icacls $root /inheritance:r /grant:r 'SYSTEM:(OI)(CI)F' 'Administrators:(OI)(CI)F' | Out-Null

    # Git for Windows (the engine checks out and runs steps with its bash)
    $git = Start-Process -Wait -PassThru "$payload\git-installer.exe" -ArgumentList '/VERYSILENT', '/NORESTART', '/NOCANCEL', '/SP-', '/SUPPRESSMSGBOXES', '/COMPONENTS=gitlfs'
    if ($git.ExitCode -ne 0) { throw "Git for Windows did not install: $($git.ExitCode)" }

    # PowerShell 7 (the engine runs `shell: powershell` and `pwsh` steps
    # with pwsh, as GitHub's images have it)
    Expand-Archive -Path "$payload\pwsh.zip" -DestinationPath 'C:\Program Files\PowerShell\7' -Force
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    [Environment]::SetEnvironmentVariable('Path', "$machine;C:\Program Files\PowerShell\7", 'Machine')

    # the account a job's steps run as (runas.rs): a plain user, never
    # SYSTEM or an administrator; boot.ps1 gives it a new password each boot
    $bytes = New-Object byte[] 32
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    New-LocalUser -Name runner -Password (ConvertTo-SecureString ([Convert]::ToBase64String($bytes)) -AsPlainText -Force) -PasswordNeverExpires -UserMayNotChangePassword | Out-Null
    Add-LocalGroupMember -Group Users -Member runner

    # the job at every boot, as SYSTEM; boot.ps1 powers off when it is done
    $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -File $root\boot.ps1"
    $trigger = New-ScheduledTaskTrigger -AtStartup
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Days 1) -AllowStartIfOnBatteries
    Register-ScheduledTask -TaskName 'Commonty CI job' -Action $action -Trigger $trigger -Settings $settings -User 'SYSTEM' -RunLevel Highest -Force | Out-Null

    # an image GitHub's tool set goes on (core/ci/images/windows-full): its
    # stages at boot, from the stage disk: copied into $root (SYSTEM's and
    # Administrators' alone), then run from that copy only when its manifest
    # carries this build's MAC (HMAC-SHA256 under the build's own random key,
    # build.sh's STAGES, kept in $root) and names exactly the files copied,
    # each with its hash; that image's last stage removes the task, the
    # script, the key and the install user, and checks they are gone
    if (Test-Path "$payload\stages") {
        $key = (Get-Content -Raw "$payload\stages").Trim().ToLower()
        if ($key -notmatch '^[0-9a-f]{64}$') { throw 'stages: no build key' }
        Set-Content -NoNewline -Encoding ascii "$root\stage.key" $key
        Copy-Item "$payload\stage.ps1" "$root\stage.ps1" -Force
        $stage = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -File $root\stage.ps1"
        Register-ScheduledTask -TaskName 'Commonty image stage' -Action $stage -Trigger $trigger -Settings $settings -User 'SYSTEM' -RunLevel Highest -Force | Out-Null
    }

    # the box's own licence: activated the normal way, then the key taken
    # out of the registry (activation stays), so no job can read it
    $activation = 'not asked'
    if (Test-Path "$payload\activate") {
        cscript //nologo C:\Windows\System32\slmgr.vbs /ato | Out-Null
        $licensed = Get-CimInstance SoftwareLicensingProduct -Filter "PartialProductKey IS NOT NULL AND ApplicationID='55c92734-d682-4d71-983e-d6ec3f16059f'" |
            Where-Object LicenseStatus -eq 1
        $activation = if ($licensed) { 'activated' } else { 'not activated' }
        cscript //nologo C:\Windows\System32\slmgr.vbs /cpky | Out-Null
    }

    # every copy of the key Windows and Setup keep besides the licence
    # itself: the backup and the encoded product ids in the registry, the
    # answer file and Setup's logs (build.sh then searches the whole disk,
    # registry hives included, and throws the image away if it finds it)
    $spp = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SoftwareProtectionPlatform'
    Remove-ItemProperty $spp BackupProductKeyDefault -ErrorAction SilentlyContinue
    $nt = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    Remove-ItemProperty $nt DigitalProductId, DigitalProductId4 -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue "$nt\DefaultProductKey", "$nt\DefaultProductKey2"
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue C:\Windows\Panther, C:\Windows\System32\Sysprep\Panther,
        C:\Windows\System32\Sysprep\unattend.xml, 'C:\$WINDOWS.~BT', C:\Windows\Setup\Scripts, C:\Windows\Logs\SetupCleanupTask,
        C:\Windows\setupact.log, C:\Windows\setuperr.log, C:\Windows\inf\setupapi.offline.log
    # no BitLocker (Setup was told not to start it; make sure)
    $volume = Get-BitLockerVolume -MountPoint C: -ErrorAction SilentlyContinue
    if ($volume -and $volume.VolumeStatus -ne 'FullyDecrypted') {
        Disable-BitLocker -MountPoint C: | Out-Null
        while ((Get-BitLockerVolume -MountPoint C:).VolumeStatus -ne 'FullyDecrypted') { Start-Sleep 10 }
    }
    # no copy in memory left on the disk at shutdown
    $mm = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'
    Set-ItemProperty $mm ClearPageFileAtShutdown 1 -Type DWord
    powercfg /hibernate off
    # the logon Setup was told to make
    $winlogon = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    Set-ItemProperty $winlogon AutoAdminLogon '0'
    Remove-ItemProperty $winlogon DefaultPassword -ErrorAction SilentlyContinue
    $bytes = New-Object byte[] 32
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    Set-LocalUser runneradmin -Password (ConvertTo-SecureString ([Convert]::ToBase64String($bytes)) -AsPlainText -Force)

    $edition = (Get-CimInstance Win32_OperatingSystem).Caption
    "ok`nedition: $edition`nactivation: $activation" | Set-Content -Encoding ascii $status
} catch {
    "failed: $_" | Set-Content -Encoding ascii $status
}
Stop-Transcript | Out-Null
Copy-Item C:\Windows\Temp\commonty-provision.log $payload -ErrorAction SilentlyContinue
Remove-Item C:\Windows\Temp\commonty-provision.log -ErrorAction SilentlyContinue
Stop-Computer -Force
