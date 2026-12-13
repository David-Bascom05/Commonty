# Remediated personal admission probe

Run on 2026-12-12 with `cargo run --locked -p commonty-storage --example hardware-audit`.
`results.jsonl` contains the six scenarios; `source-identifiers.json` identifies
the measured binary and source files implementing the measured fast path.
The binary was built from the working tree while unrelated remediation work
continued; these identifiers are measurement provenance, not signed release evidence.

All scenarios transferred zero payload/recovery-metadata bytes and made zero
GET/LIST/PUT/commit/certificate/receipt/latch/expiry-proof calls. Each performed
15 authority/capacity probes and used 1,741 additional tracked Rust heap bytes.
Elapsed time rounds to zero at millisecond resolution; it is not zero latency.
The largest unchanged data case previously returned 53.94 MiB of piece payload.
This measures in-process retaining holders, not physical disk reads, peak process
RSS, allocator fragmentation, kernel buffers or root-custodian/ZFS work.
