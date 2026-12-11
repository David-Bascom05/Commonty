# The lean Windows image (`windows-latest`, `windows-2025`): what
# Commonty's own Windows jobs use (lean.ps1), not GitHub's whole tool set
# (core/ci/images/windows-full, a later option). Sourced by
# windows-full/run.ps1; each stage is one boot of the VM and one layer.
switch ($stage) {
    1 {
        Inline @("& '$P\lean.ps1'")
    }
    2 {
        # after a restart, as a job would find them: every tool answers, and
        # cargo builds and links with MSVC
        Inline @("& '$P\check.ps1'")
        # the job user's: rustup and cargo write their homes (a toolchain the
        # job asks for, the registry); the VM is the job's alone
        icacls C:\rust /grant 'runner:(OI)(CI)M' /T /C /Q | Out-Null
        if ($LASTEXITCODE) { Say 'C:\rust not given to runner'; Finish 1 }
        Seal
    }
}
