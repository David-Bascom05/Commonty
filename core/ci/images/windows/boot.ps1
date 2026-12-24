# At every boot of the Windows guest (a scheduled task, as SYSTEM): when the
# executor booted it with a job's disks, run the job and power off;
# otherwise (the image's own builds) do nothing.
$root = 'C:\ProgramData\Commonty\ci'
$booted = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
# the runner account's password for this boot only (runas.rs reads it;
# the directory is SYSTEM's and Administrators' alone)
$bytes = New-Object byte[] 32
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$password = [Convert]::ToBase64String($bytes)
Set-LocalUser runner -Password (ConvertTo-SecureString $password -AsPlainText -Force)
Set-Content -NoNewline -Encoding ascii "$root\work\runner.password" $password
# how far this boot got, and who is shutting it down, for the host to say
# when no result arrives: in the output disk's first sector, after its kind
# and length (guest.rs, mark_sector). Names and numbers only, never anything
# of the job's
function Mark($stage) {
    for ($n = 0; $n -lt 32; $n++) {
        try { $disk = [IO.File]::Open("\\.\PhysicalDrive$n", 'Open', 'ReadWrite', 'ReadWrite') } catch { continue }
        $sector = New-Object byte[] 512
        [void]$disk.Read($sector, 0, 512)
        if ([Text.Encoding]::ASCII.GetString($sector, 0, 8) -eq 'CMTCIOU1') {
            $last = [Text.Encoding]::ASCII.GetString($sector, 16, 64).TrimEnd([char]0)
            $text = [Text.Encoding]::ASCII.GetBytes($stage.Replace('{last}', $last))
            [Array]::Clear($sector, 16, 496)
            [Array]::Copy($text, 0, $sector, 16, [Math]::Min($text.Length, 64))
            [void]$disk.Seek(0, 'Begin')
            $disk.Write($sector, 0, 512)
            $disk.Flush()
        }
        $disk.Close()
    }
}
Mark 'boot.ps1 started'
$process = Start-Process -PassThru -NoNewWindow -FilePath "$root\bin\commonty-ci-executor.exe" -ArgumentList 'guest' -RedirectStandardError "$root\work\guest.err"
# read while it runs, or Windows PowerShell has no exit code afterwards
$null = $process.Handle
$said = $false
while (-not $process.WaitForExit(2000)) {
    # event 1074: a process asked Windows to shut down or restart
    $asked = Get-WinEvent -FilterHashtable @{ LogName = 'System'; Id = 1074; StartTime = $booted } -MaxEvents 1 -ErrorAction SilentlyContinue
    if ($asked -and -not $said) {
        Mark ("shutdown asked by " + (Split-Path -Leaf ($asked.Properties[0].Value -split ' ')[0]) + "; was: {last}")
        $said = $true
    }
}
if ($process.ExitCode -ne 0) { Mark "exit $($process.ExitCode) after: {last}" }
$error_text = Get-Content -Raw -ErrorAction SilentlyContinue "$root\work\guest.err"
if ($process.ExitCode -ne 0 -and $error_text -match 'disk is missing') {
    exit 0
}
# a guest that ended without saying anything (a crash): what it printed
# goes where its output would have been, for the host to report
if ($process.ExitCode -ne 0) {
    for ($n = 0; $n -lt 32; $n++) {
        try { $disk = [IO.File]::Open("\\.\PhysicalDrive$n", 'Open', 'ReadWrite', 'ReadWrite') } catch { continue }
        $sector = New-Object byte[] 512
        [void]$disk.Read($sector, 0, 512)
        if ([Text.Encoding]::ASCII.GetString($sector, 0, 8) -eq 'CMTCIOU1') {
            [void]$disk.Read($sector, 0, 512)
            $head = [Text.Encoding]::ASCII.GetString($sector, 0, 8)
            if ($head -ne 'CMTCIERR' -and $head -ne 'CMTCIO01') {
                $text = [Text.Encoding]::UTF8.GetBytes(("exit $($process.ExitCode): " + $error_text))
                $length = [Math]::Min($text.Length, 500)
                $out = New-Object byte[] 512
                [Text.Encoding]::ASCII.GetBytes('CMTCIERR').CopyTo($out, 0)
                [BitConverter]::GetBytes([uint32]$length).CopyTo($out, 8)
                [Array]::Copy($text, 0, $out, 12, $length)
                [void]$disk.Seek(512, 'Begin')
                $disk.Write($out, 0, 512)
                $disk.Flush()
            }
        }
        $disk.Close()
    }
}
Stop-Computer -Force
