# Commonty patch of iroh 1.6.0

Source: crates.io `iroh` version `1.6.0`.
Original crate archive SHA-256: `b47ccc5094758ea037a2b87086a36f8f1964b64a0088b3e7e01533f290f7b6ad`.
The upstream license files and original `.cargo-checksum.json` are retained;
the latter describes the unmodified upstream source, not this patched tree.

Only `src/socket.rs::StaticConfig::create_server_config` changes upstream code:
set the default Noq server configuration to 64 unaccepted incoming connections,
64 KiB subsequent packets per incoming, and 1 MiB subsequent packets total.
The initial packet is excluded from those byte counters; its count is bounded
by 64. These settings are installed before endpoint bind and retained when
ALPNs change. Existing public per-incoming config setters act too late to bound
the endpoint's preaccept queue. All wire formats and cryptography are unchanged.

`core/transport/tests/transport.rs` checks the effective config factory and a
real UDP/QUIC exchange. Root Cargo patches use this exact path, excluded from
workspace test membership. Review this tiny patch on upstream updates; remove
it when upstream exposes equivalent default endpoint configuration publicly.
