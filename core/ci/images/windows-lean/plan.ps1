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
        # Rust for the steps: C:\rust\cargo\bin on their PATH, a RUSTUP_HOME of
        # each job's own seeded from the image's, an empty CARGO_HOME
        Seal -Path @('C:\rust\cargo\bin') -Homes ([ordered]@{ RUSTUP_HOME = 'C:\rust\rustup'; CARGO_HOME = $null })
    }
}
