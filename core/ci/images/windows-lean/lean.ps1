# What Commonty's own Windows jobs use (.github/workflows/app.yml), as the
# install user, through the stage's replay server: the newest of each at
# recording time, pinned by the lock from then on. Git and Git Bash and
# PowerShell 7 come with the base (core/ci/images/windows).
#   Visual Studio 2022 Build Tools, the C++ workload with its recommended
#     components (MSVC, the Windows SDK; GitHub's windows-2025 has 2022)
#   Rust: rustup in C:\rust, stable, MSVC host, clippy and rustfmt; C:\rust
#     is read-only to jobs (not C:\'s inherited rights, which let Users
#     create files); a job gets its own RUSTUP_HOME seeded from it and its
#     own CARGO_HOME, and C:\rust\cargo\bin on its PATH (plan.ps1, Seal)
#   Node.js, the newest LTS; Python 3, the newest release; 7-Zip
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$tmp = 'C:\temp'
New-Item -ItemType Directory -Force $tmp | Out-Null

function Get-File([string]$url, [string]$name) {
    $file = Join-Path $tmp $name
    Write-Host "downloading $url"
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $file
    $file
}
# waited for by itself: Start-Process -Wait also waits for what it leaves running
function Invoke-Installer([string]$file, [string[]]$arguments) {
    Write-Host "running $file $arguments"
    $p = Start-Process -FilePath $file -ArgumentList $arguments -PassThru
    $p.WaitForExit()
    if ($p.ExitCode -notin 0, 3010) { throw "$file exited $($p.ExitCode)" }
}
function Add-MachinePath([string]$dir) {
    $path = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    if (($path -split ';') -notcontains $dir) { [Environment]::SetEnvironmentVariable('Path', "$path;$dir", 'Machine') }
}
function Get-GitHubAsset([string]$repo, [string]$pattern) {
    $release = Invoke-RestMethod -UseBasicParsing "https://api.github.com/repos/$repo/releases/latest"
    $asset = $release.assets | Where-Object name -match $pattern | Select-Object -First 1
    if (-not $asset) { throw "no asset matching $pattern in $repo's latest release" }
    $asset
}

$vs = Get-File 'https://aka.ms/vs/17/release/vs_buildtools.exe' 'vs_buildtools.exe'
Invoke-Installer $vs @('--quiet', '--wait', '--norestart', '--nocache',
    '--add', 'Microsoft.VisualStudio.Workload.VCTools', '--includeRecommended')

New-Item -ItemType Directory -Force 'C:\rust' | Out-Null
icacls C:\rust /inheritance:r /grant:r '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' | Out-Null
if ($LASTEXITCODE) { throw 'C:\rust not made read-only' }
$env:RUSTUP_HOME = 'C:\rust\rustup'; $env:CARGO_HOME = 'C:\rust\cargo'
$rustup = Get-File 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' 'rustup-init.exe'
Invoke-Installer $rustup @('-y', '--no-modify-path', '--profile', 'minimal', '--default-toolchain', 'stable',
    '--default-host', 'x86_64-pc-windows-msvc', '-c', 'clippy', '-c', 'rustfmt')

$lts = (Invoke-RestMethod -UseBasicParsing 'https://nodejs.org/dist/index.json') | Where-Object { $_.lts } | Select-Object -First 1
$node = Get-File "https://nodejs.org/dist/$($lts.version)/node-$($lts.version)-x64.msi" 'node.msi'
Invoke-Installer 'msiexec.exe' @('/i', $node, '/qn', '/norestart')

$python = (Invoke-RestMethod -UseBasicParsing 'https://www.python.org/api/v2/downloads/release/?is_published=true&pre_release=false') |
    Where-Object { $_.name -match '^Python 3\.\d+\.\d+$' } |
    ForEach-Object { [version]($_.name -replace '^Python ', '') } | Sort-Object -Descending | Select-Object -First 1
$py = Get-File "https://www.python.org/ftp/python/$python/python-$python-amd64.exe" 'python.exe'
Invoke-Installer $py @('/quiet', 'InstallAllUsers=1', 'PrependPath=1', 'Include_test=0', 'Include_launcher=1')

$sevenZip = Get-GitHubAsset 'ip7z/7zip' '^7z\d+-x64\.msi$'
$msi = Get-File $sevenZip.browser_download_url '7zip.msi'
Invoke-Installer 'msiexec.exe' @('/i', $msi, '/qn', '/norestart')
Add-MachinePath 'C:\Program Files\7-Zip'

Remove-Item -Recurse -Force $tmp
