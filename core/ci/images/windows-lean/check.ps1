# The lean image's tools after a restart, as a job finds them (plan.ps1,
# stage 2): each answers, and cargo builds and links a crate with MSVC
$ErrorActionPreference = 'Stop'
# Rust as a job has it: the image's toolchains, a cargo home of its own
$env:Path += ';C:\rust\cargo\bin'; $env:RUSTUP_HOME = 'C:\rust\rustup'
$env:CARGO_HOME = 'C:\Windows\Temp\commonty-check-cargo'
function Check([string]$exe, [string[]]$arguments) {
    & $exe @arguments
    if ($LASTEXITCODE) { throw "$exe $arguments exited $LASTEXITCODE" }
}
Check 'rustc' @('--version'); Check 'cargo' @('--version'); Check 'cargo' @('clippy', '--version')
Check 'rustfmt' @('--version')
Check 'node' @('--version'); Check 'npm.cmd' @('--version')
Check 'python' @('--version'); Check 'python' @('-m', 'pip', '--version')
Check '7z' @('i'); Check 'git' @('--version')
Check 'C:\Program Files\Git\bin\bash.exe' @('-c', 'echo "bash $BASH_VERSION"')
Check 'pwsh' @('-NoProfile', '-Command', '$PSVersionTable.PSVersion.ToString()')
Set-Location C:\Windows\Temp
Check 'cargo' @('new', '--vcs', 'none', 'commonty-check')
Set-Location commonty-check
Check 'cargo' @('build')
Set-Location ..
Remove-Item -Recurse -Force commonty-check, $env:CARGO_HOME
