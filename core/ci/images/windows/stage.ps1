# At boot of an image GitHub's tool set is going on
# (core/ci/images/windows-full), as SYSTEM, from the task provision.ps1
# made when the build asked for stages: the stage disk (label CMTSTAGE)
# copied into a directory only SYSTEM and Administrators reach, checked
# there and run from there. The manifest must carry this build's MAC
# (HMAC-SHA256 under the key build.sh was given) and name exactly the
# files copied, each with its SHA-256. The disk may hold nothing else but
# what a stage writes back (status.txt, stage.log, results\).
$ErrorActionPreference = 'Stop'
$root = 'C:\ProgramData\Commonty\ci'
$v = Get-Volume | Where-Object FileSystemLabel -eq 'CMTSTAGE'
if (-not $v) { exit 0 }
$disk = $v.DriveLetter + ':'
$copy = "$root\stage"
$outputs = @('status.txt', 'stage.log', 'results')
if (Test-Path $copy) { Remove-Item -Recurse -Force $copy }
New-Item -ItemType Directory -Path $copy | Out-Null
Get-ChildItem -Force $disk | Where-Object { $outputs -notcontains $_.Name } | Copy-Item -Destination $copy -Recurse -Force

function Refuse($why) {
    Remove-Item -Recurse -Force $copy -ErrorAction SilentlyContinue
    "COMMONTY-STATUS 93 $why" | Set-Content -Encoding ascii "$disk\status.txt"
    Stop-Computer -Force
    exit 93
}
function Hex([byte[]]$b) { -join ($b | ForEach-Object { $_.ToString('x2') }) }

$key = Get-Content -Raw "$root\stage.key"
$keyBytes = [byte[]]::new(32)
for ($i = 0; $i -lt 32; $i++) { $keyBytes[$i] = [Convert]::ToByte($key.Substring(2 * $i, 2), 16) }
$manifest = [IO.File]::ReadAllBytes("$copy\manifest.sha256")
$mac = (New-Object Security.Cryptography.HMACSHA256 (, $keyBytes)).ComputeHash($manifest)
$given = (Get-Content -Raw "$copy\manifest.mac").Trim().ToLower()
if ((Hex $mac) -ne $given) { Refuse 'the manifest does not carry this build''s MAC' }

$listed = @{}
foreach ($line in [Text.Encoding]::UTF8.GetString($manifest) -split "`n") {
    if (-not $line) { continue }
    $hash, $file = $line -split '  ', 2
    $listed[$file.Replace('/', '\')] = $hash
}
$copied = Get-ChildItem -Recurse -File -Force $copy | ForEach-Object { $_.FullName.Substring($copy.Length + 1) } |
    Where-Object { $_ -ne 'manifest.sha256' -and $_ -ne 'manifest.mac' }
foreach ($f in $copied) {
    if (-not $listed.ContainsKey($f)) { Refuse "not in the manifest: $f" }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath "$copy\$f").Hash.ToLower() -ne $listed[$f]) { Refuse "changed: $f" }
}
if (@($copied).Count -ne $listed.Count) { Refuse 'a file in the manifest is missing' }

& "$copy\run.ps1" -Out $disk
