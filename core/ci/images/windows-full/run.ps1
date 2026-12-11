# In the provisioning VM, as SYSTEM, from the stage task provision.ps1
# made (STAGES): one stage of GitHub's Packer template (plan.ps1), run the
# way Packer runs it: each script copied in and started as the `installer`
# administrator through a scheduled task (Packer's elevated provisioner), its
# environment set first. The network is the build's replay server
# (replay.py): every name resolves to it (dns.ps1) and its CA is trusted
# until the stage ends. Ends by powering off: the restart between stages.
# $P: the stage's files, copied and checked by stage.ps1; $Out: the stage
# disk, where only the status, log and results go.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$P = $PSScriptRoot
$status = "$Out\status.txt"
$log = "$Out\stage.log"
$stage = [int](Get-Content "$P\stage")
$work = 'C:\Windows\Temp\commonty-stage'
$caVariables = 'NODE_EXTRA_CA_CERTS', 'REQUESTS_CA_BUNDLE', 'SSL_CERT_FILE', 'PIP_CERT'
# and curl's config (.curlrc) for the stage, in $work too
$stageVariables = $caVariables + 'CURL_HOME'
New-Item -ItemType Directory -Force -Path $work | Out-Null
# each line also to the first serial port, which the host shows as it comes
$serial = New-Object IO.Ports.SerialPort 'COM1', 115200
try { $serial.Open() } catch { $serial = $null }
function Say($text) {
    $line = "commonty-stage ${stage}: $text"
    Write-Host $line
    Add-Content -Encoding utf8 $log $line
    if ($serial) { try { $serial.WriteLine("$(Get-Date -Format HH:mm:ss) $line") } catch { } }
}

# the stage's end, once: `exit` from a function plan.ps1 (dot-sourced)
# called leaves only plan.ps1, so run.ps1 checks $script:ended after it
$script:ended = $null
function Finish([int]$code) {
    if ($null -ne $script:ended) { exit $script:ended }
    $script:ended = $code
    Say "exit $code"
    # results: the files a stage hands back (the software report, test results)
    foreach ($r in $script:results) {
        if (Test-Path $r) { Copy-Item -Recurse -Force $r "$Out\results\" -ErrorAction SilentlyContinue }
    }
    $left = Trust-Off | Select-Object -Last 1
    if ($left) { Say "left in the image: $left"; if ($code -eq 0) { $code = 91 } }
    "COMMONTY-STATUS $code" | Set-Content -Encoding ascii $status
    Stop-Computer -Force
    exit $code
}

# keytool on one JDK's store under the stage's alias; its exit code (what it
# says on stderr, such as its warnings, is not an error of the stage's)
function Keytool($store, [Parameter(ValueFromRemainingArguments)] $rest) {
    $keytool = Join-Path $store.Directory.Parent.Parent.FullName 'bin\keytool.exe'
    $ErrorActionPreference = 'Continue'
    & $keytool -alias commonty-stage -storepass changeit -keystore $store.FullName @rest 2>&1 | Out-Null
    $LASTEXITCODE
}

# MSYS2's store: the anchor, and its bundles rebuilt from the anchors
$msysAnchor = 'C:\msys64\etc\pki\ca-trust\source\anchors\commonty-stage.crt'
function Msys-Trust {
    & 'C:\msys64\usr\bin\bash.exe' -c 'PATH=/usr/bin; update-ca-trust' 2>&1 | Out-Null
    $LASTEXITCODE
}

# the stage's trust and names taken away again; says what is still there
function Trust-Off {
    $ErrorActionPreference = 'Continue'
    Get-ChildItem Cert:\LocalMachine -Recurse | Where-Object { $_.Subject -like '*Commonty image build*' } | Remove-Item -ErrorAction SilentlyContinue
    foreach ($name in $stageVariables) { [Environment]::SetEnvironmentVariable($name, $null, 'Machine') }
    foreach ($store in Get-ChildItem -ErrorAction SilentlyContinue 'C:\hostedtoolcache\windows\Java_*\*\x64\lib\security\cacerts') {
        Keytool $store -delete | Out-Null
    }
    if (Test-Path $msysAnchor) { Remove-Item -Force $msysAnchor; Msys-Trust | Out-Null }
    if ($script:dns) { Stop-Process -Id $script:dns.Id -Force -ErrorAction SilentlyContinue }
    Get-NetAdapter | ForEach-Object { Set-DnsClientServerAddress -InterfaceIndex $_.ifIndex -ResetServerAddresses -ErrorAction SilentlyContinue }
    Clear-DnsClientCache
    Get-ScheduledTask -TaskName 'commonty-stage-*' -ErrorAction SilentlyContinue | Unregister-ScheduledTask -Confirm:$false -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
    $left = @()
    if (Get-ChildItem Cert:\LocalMachine -Recurse | Where-Object { $_.Subject -like '*Commonty image build*' }) { $left += 'the CA' }
    foreach ($name in $stageVariables) { if ([Environment]::GetEnvironmentVariable($name, 'Machine')) { $left += $name } }
    foreach ($store in Get-ChildItem -ErrorAction SilentlyContinue 'C:\hostedtoolcache\windows\Java_*\*\x64\lib\security\cacerts') {
        if ((Keytool $store -list) -eq 0) { $left += "the CA in $($store.FullName)" }
    }
    if (Test-Path $msysAnchor) { $left += $msysAnchor }
    $body = ((Get-Content "$P\ca.crt") | Where-Object { $_ -notmatch '-----' }) -join ''
    foreach ($bundle in 'C:\msys64\usr\ssl\certs\ca-bundle.crt', 'C:\msys64\etc\pki\ca-trust\extracted\pem\tls-ca-bundle.pem') {
        if ((Test-Path $bundle) -and (((Get-Content $bundle) | Where-Object { $_ -notmatch '-----' }) -join '').Contains($body)) { $left += "the CA in $bundle" }
    }
    if (Test-Path $work) { $left += $work }
    if (Get-ScheduledTask -TaskName 'commonty-stage-*' -ErrorAction SilentlyContinue) { $left += 'a script task' }
    $left -join ', '
}

trap { Say "failed: $_"; Finish 1 }
New-Item -ItemType Directory -Force -Path "$Out\results" | Out-Null
$script:results = @()

# C: to the end of the stage's disk (stage-vm.sh's may be bigger than the
# stage before's). Setup put WinRE's partition right after C:: WinRE is
# turned off (reagentc /disable keeps its image in System32\Recovery) and its
# partition goes; not turned on again, since GitHub's Invoke-Cleanup.ps1
# deletes C:\Recovery, where it would go
$c = Get-Partition -DriveLetter C
if ((Get-Disk -Number $c.DiskNumber).LargestFreeExtent -gt 1GB) {
    $after = @(Get-Partition -DiskNumber $c.DiskNumber | Where-Object { $_.Offset -gt $c.Offset })
    if ($after.Count -gt 1 -or ($after.Count -eq 1 -and $after[0].Type -ne 'Recovery')) { Say "a partition other than WinRE's after C:"; Finish 1 }
    if ($after.Count -eq 1) {
        reagentc /disable | Out-Null
        if ($LASTEXITCODE -ne 0) { Say 'reagentc /disable failed'; Finish 1 }
        Remove-Partition -DiskNumber $c.DiskNumber -PartitionNumber $after[0].PartitionNumber -Confirm:$false
    }
    Resize-Partition -DriveLetter C -Size (Get-PartitionSupportedSize -DriveLetter C).SizeMax
}

# names: all to the replay server
$script:dns = Start-Process -PassThru -WindowStyle Hidden powershell.exe -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$P\dns.ps1", '127.0.0.1', '10.0.2.100'
Get-NetAdapter | ForEach-Object { Set-DnsClientServerAddress -InterfaceIndex $_.ifIndex -ServerAddresses 127.0.0.1 }
Clear-DnsClientCache
$resolved = $false
for ($i = 0; $i -lt 60 -and -not $resolved; $i++) {
    try { $resolved = (Resolve-DnsName -DnsOnly -Type A github.com -ErrorAction Stop).IPAddress -contains '10.0.2.100' } catch { Start-Sleep 1 }
}
if (-not $resolved) { Say 'no name resolution'; Finish 90 }

# trust the replay server for the stage
Import-Certificate -FilePath "$P\ca.crt" -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
# programs with a certificate store of their own (Node, Python's requests,
# pip, OpenSSL's): every connection of the stage is the replay server's, so
# its CA alone
foreach ($name in $caVariables) { [Environment]::SetEnvironmentVariable($name, "$work\ca.crt", 'Machine') }
# Java's own stores (sdkmanager, Gradle, Maven): the CA in every JDK GitHub's
# scripts put in the tool cache, under an alias of its own, taken out again
# at the end (an environment variable would print itself before `java -version`)
foreach ($store in Get-ChildItem -ErrorAction SilentlyContinue 'C:\hostedtoolcache\windows\Java_*\*\x64\lib\security\cacerts') {
    if ((Keytool $store -importcert -noprompt -file "$P\ca.crt") -ne 0) { Say "the CA did not go into $($store.FullName)"; Finish 1 }
}
Copy-Item "$P\ca.crt" "$work\ca.crt"
# curl on schannel (Windows', ghcup's) checks revocation, which the stage's
# CA has none of: every connection of the stage is the replay server's
[IO.File]::WriteAllText("$work\.curlrc", "ssl-no-revoke`n")
[Environment]::SetEnvironmentVariable('CURL_HOME', $work, 'Machine')
# MSYS2's own store (pacman), once MSYS2 is there (compat.ps1 adds it the
# first time, in the same script as the installer)
if (Test-Path 'C:\msys64\usr\bin\bash.exe') {
    Copy-Item "$P\ca.crt" $msysAnchor
    if ((Msys-Trust) -ne 0) { Say 'the CA did not go into MSYS2'; Finish 1 }
}

# Packer's install user: an administrator; a new password each stage, kept
# by SYSTEM only for the stage
$bytes = New-Object byte[] 32
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$password = [Convert]::ToBase64String($bytes) + 'a1!'
if (-not (Get-LocalUser installer -ErrorAction SilentlyContinue)) {
    New-LocalUser -Name installer -Password (ConvertTo-SecureString $password -AsPlainText -Force) -PasswordNeverExpires | Out-Null
    Add-LocalGroupMember -Group Administrators -Member installer
} else {
    Set-LocalUser installer -Password (ConvertTo-SecureString $password -AsPlainText -Force)
}

$SRC = "$P\runner-images\images\windows"
$script:n = 0
$IF = 'C:\image'
$TEMP = 'C:\temp'
$HS = 'C:\Program Files\WindowsPowerShell\Modules'
$VARS = @{ IMAGE_FOLDER = $IF; TEMP_DIR = $TEMP }

# one script, as Packer's elevated powershell provisioner runs it: a
# scheduled task as the install user, highest privileges, its own output
function Invoke-AsInstaller([string]$name, [string]$body, [hashtable]$vars, [int[]]$valid = @(0)) {
    $script:n++
    $path = "$work\script_$($script:n).ps1"
    $out = "$work\script_$($script:n).out"
    $envs = ($vars.GetEnumerator() | ForEach-Object { "`$env:$($_.Key) = '$($_.Value)'" }) -join "`n"
    @"
`$ProgressPreference = 'SilentlyContinue'
# in the user's home, as Packer's sessions are (a task starts in System32,
# whose programs then come before PATH's: WSL's bash before Git's)
Set-Location `$env:USERPROFILE; [Environment]::CurrentDirectory = `$env:USERPROFILE
# the machine's PATH as it is now, as Packer's new session for each script has it
`$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
$envs
`$env:NODE_EXTRA_CA_CERTS = '$work\ca.crt'; `$env:REQUESTS_CA_BUNDLE = '$work\ca.crt'; `$env:SSL_CERT_FILE = '$work\ca.crt'; `$env:PIP_CERT = '$work\ca.crt'
# as Packer's: no handler of ours around it (a script's own
# `$ErrorActionPreference = 'SilentlyContinue'` lets exceptions pass, as
# Install-PostgreSQL.ps1's probing needs); a terminating error exits 1
$body
exit `$LASTEXITCODE
"@ | Set-Content -Encoding utf8 $path
    Say "provisioner: $name"
    # with the install user's profile, as Packer's runs are: GitHub's scripts
    # put what later ones need there (Configure-PowerShell.ps1: PowerHTML)
    # output caught by the process, not by PowerShell: PowerShell's own
    # redirection turns what a program writes to stderr (pip's warnings) into
    # errors, which Packer's runs never see
    $action = New-ScheduledTaskAction -Execute 'cmd.exe' -Argument "/c powershell.exe -ExecutionPolicy Unrestricted -File `"$path`" > `"$out`" 2>&1"
    $task = "commonty-stage-$($script:n)"
    Register-ScheduledTask -TaskName $task -Action $action -User installer -Password $password -RunLevel Highest -Force | Out-Null
    Start-ScheduledTask -TaskName $task
    do { Start-Sleep 5 } while ((Get-ScheduledTask -TaskName $task).State -eq 'Running')
    # powershell.exe's exit code, through cmd.exe's
    $c = [int](Get-ScheduledTaskInfo -TaskName $task).LastTaskResult
    Unregister-ScheduledTask -TaskName $task -Confirm:$false
    if (Test-Path $out) { Get-Content $out | Add-Content -Encoding utf8 $log }
    if ($valid -notcontains $c) { Say "provisioner failed: $name ($c)"; Finish 1 }
}

function Scripts([hashtable]$vars, [string[]]$names, [int[]]$valid = @(0)) {
    foreach ($s in $names) { Invoke-AsInstaller $s "& '$SRC\scripts\build\$s'" $vars $valid }
}
function Inline([string[]]$lines, [hashtable]$vars = @{}) {
    Invoke-AsInstaller 'inline' ($lines -join "`n") $vars
}
function Results([string[]]$paths) { $script:results += $paths }

# the image's last stage (plan.ps1): the jobs' environment (its machine PATH
# and variables) into guest.json, which the executor gives every step (it
# clears its own); then nothing of the build may stay that runs as SYSTEM or
# an administrator from a disk a job could bring: the stage task, its
# script, the build key, the stage's copy, the install user and its
# profile; checked gone, or the image fails
function Seal([string[]]$Path = @(), [Collections.IDictionary]$Homes = @{}) {
    $guest = 'C:\ProgramData\Commonty\ci\guest.json'
    $g = [IO.File]::ReadAllText($guest) | ConvertFrom-Json
    $have = @($g.path -split ';')
    $machine = @([Environment]::GetEnvironmentVariable('Path', 'Machine') -split ';') + $Path |
        ForEach-Object { [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') } |
        Where-Object { $_ -and ($have -notcontains $_) } | Select-Object -Unique
    $g.path = (@($have) + @($machine)) -join ';'
    # no directory a step's PATH searches, nor a file in one, may be
    # writable by the job user (runner) or a group it is in: a program
    # planted there could run as SYSTEM, which runs programs from them too
    $sids = @('S-1-1-0', 'S-1-5-11', 'S-1-5-32-545', 'S-1-5-4', 'S-1-5-3', 'S-1-5-2', 'S-1-2-0', 'S-1-2-1',
        (Get-LocalUser runner).SID.Value)
    $write = 0x2 -bor 0x4 -bor 0x40 -bor 0x10000 -bor 0x40000 -bor 0x80000 -bor 0x40000000 -bor 0x10000000
    $writable = @()
    foreach ($dir in ($g.path -split ';' | Where-Object { Test-Path -PathType Container $_ })) {
        foreach ($item in @(Get-Item -Force $dir) + @(Get-ChildItem -Force -File $dir -ErrorAction SilentlyContinue)) {
            $acl = Get-Acl -LiteralPath $item.FullName
            foreach ($ace in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
                if ($ace.AccessControlType -eq 'Allow' -and $sids -contains $ace.IdentityReference.Value -and
                    ([int]$ace.FileSystemRights -band $write)) { $writable += "$($item.FullName) ($($ace.IdentityReference.Value))"; break }
            }
        }
    }
    if ($writable) { Say "writable by jobs on the steps' PATH: $(($writable | Select-Object -First 20) -join ', ')"; Finish 93 }
    $g | Add-Member -Force -NotePropertyName homes -NotePropertyValue ([pscustomobject]$Homes)
    # the system's own names the executor passes itself, and the stage's
    $skip = @('Path', 'USERNAME', 'TEMP', 'TMP', 'ComSpec', 'PATHEXT', 'OS', 'windir', 'DriverData',
        'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE', 'PROCESSOR_IDENTIFIER', 'PROCESSOR_LEVEL',
        'PROCESSOR_REVISION') + $stageVariables
    $vars = [Environment]::GetEnvironmentVariables('Machine')
    $jobEnv = [ordered]@{}
    foreach ($k in ($vars.Keys | Sort-Object)) {
        if ($skip -notcontains $k) { $jobEnv[$k] = [Environment]::ExpandEnvironmentVariables($vars[$k]) }
    }
    $g | Add-Member -Force -NotePropertyName env -NotePropertyValue ([pscustomobject]$jobEnv)
    [IO.File]::WriteAllText($guest, ($g | ConvertTo-Json -Depth 5), (New-Object Text.UTF8Encoding $false))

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

. "$P\plan.ps1"
if ($null -ne $script:ended) { exit $script:ended }
Finish 0
