# Rust dependencies

What the workspace takes from crates.io, why, and what is to change. Audit of
main at 0d1934db (2026-12-14): 50 workspace crates, 109 direct external
dependencies, 1,052 resolved crates, all from crates.io.

The rule (David, 2026-12-14): keep a library only where getting it wrong risks
security or data loss (crypto, TLS/QUIC, MLS, signatures, compression or
erasure coding, parsers of untrusted input where a mature, audited crate beats
ours), or where it is truly unavoidable (Tauri and the platform bindings it
needs). Everything "easy", meaning we can write it correctly with tests in a
few hundred lines at most, becomes our own code.

Verdicts: **Keep** (with the security or data reason), **Replace** (with our
own code, or with what is named), **Remove** (declared but unused, or covered
by what is already there). Verdicts marked "decided 2026-12-14" were
settled with David after the first pass.

Crate names drop the `commonty-` prefix. (d) dev-dependency, (b) build
dependency, (t) target-specific.

## Direct dependencies

| Dependency | Used by | For | Verdict |
|---|---|---|---|
| ab_glyph | photos-render | filling glyph outlines for text drawn into pictures | **Keep**: font rasterising is not small; it also takes over kerning from rustybuzz (decided 2026-12-14) |
| aes-gcm 0.10 | feed, mail | AES-GCM sealing | **Keep**: crypto |
| ammonia | app-core | sanitising mail HTML before it is shown | **Keep**: untrusted-input parser, XSS |
| anyhow | cli (24 files) | error convenience (`bail!`, `.context`) | **Replace**: a small `Error(String)` with `bail!`/`Context` of our own |
| argon2 | accounts-worker, app-keystore | password hashing | **Keep**: crypto |
| axum | git-box | the box's HTTP git service | **Keep**: parses untrusted HTTP; hyper underneath is the audited part |
| base64 0.22 | 17 crates | standard and URL-safe base64 | **Replace**: one `encoding` crate of our own (hex and base64, tested against the RFC 4648 vectors) |
| blake3 | 14 crates | content hashing, storage addressing | **Keep**: crypto, data integrity |
| block2 | app, app-keystore (t macOS) | Objective-C blocks | **Keep**: platform binding |
| bytes | feed, network, transport | `Bytes` datagrams | **Keep** in network, transport (iroh's own API type, in the tree through iroh anyway); **Remove** from feed (unused) |
| cap-std | games-runner | capability file access inside the game VM | **Keep**: path-traversal safety on untrusted mod archives |
| chacha20 0.9 | photos-import | libsodium secretstream (Ente import) | **Keep**: crypto |
| chacha20poly1305 0.10 | app-keystore, ci-client, ci-workflow, storage | AEAD | **Keep**: crypto |
| clap | cli, storage, storage-net, mail-box | argument parsing: 23 derive parsers, 153 attributes | **Replace** (decided 2026-12-14): our own small argument parser; CLI parsing is UI; done last, after the security fixes |
| crypto_box 0.9 | accounts, app, ci-*, feed, storage | sealed boxes | **Keep**: crypto (no stable 0.10 yet) |
| crypto_secretbox | photos-import | libsodium secretbox (Ente import) | **Keep**: crypto (already in the tree through crypto_box) |
| ctap-hid-fido2 | app-authn (t Linux, macOS) | security keys | **Keep**: security |
| curve25519-dalek 4 | storage-net | X25519 public key for Noise | **Keep**: crypto |
| ed25519-dalek 2 | 24 crates | signatures | **Keep**: signatures; **Remove** from mail-box (unused) |
| fast_image_resize | photos-render | resizing pictures | **Replace** (decided 2026-12-14): our own area-averaging resampler for downscaling; walk timings stay in bounds, reference images updated deliberately |
| fastcdc | storage | content-defined chunking | **Keep**: data layout; a change of chunk boundaries is a data-format change |
| flate2 | git, photos-store | zlib/deflate | **Keep**: compression |
| fs2 | ci-executor | file locks, free disk space | **Replace**: std `File::lock` (Rust 1.89) and `statvfs`/`GetDiskFreeSpaceExW` through libc and windows-sys, already dependencies; unmaintained since 2018 |
| futures-util | app, control-worker, network*, storage-net, transport*, feed | `BoxFuture`, `select`, `join_all`, `StreamExt`/`SinkExt` on websockets | **Keep** for now: in the tree through iroh and tokio-tungstenite anyway, and the sink/stream combinators on websockets are not worth rewriting; **Remove** from feed (unused) |
| getrandom 0.2 / 0.3 | 16 crates | OS randomness | **Keep**: the OS RNG; one version (movies-convert alone uses 0.3) |
| gix, gix-pack | git, git-view, git-box | reading and writing git objects and packs | **Keep**: untrusted parser, data loss |
| hex | 26 crates, ~1,300 calls | hex encode/decode | **Replace**: the `encoding` crate above, same error messages |
| hkdf 0.12 | accounts, feed | key derivation | **Keep**: crypto |
| hmac 0.12 | app-authn, cli | HMAC | **Keep**: crypto |
| hpke 0.14 | mail | HPKE sealing of mail | **Keep**: crypto (a second HPKE, hpke-rs, comes in through openmls) |
| image | photos-render, (d) app, photos-store | decoding JPEG, PNG, WebP, GIF | **Keep**: decoders of untrusted images |
| iroh, iroh-relay, noq, portmapper | transport, network-testing, transport-testing, storage-net (d) | QUIC transport, relays, port mapping | **Keep**: QUIC/TLS |
| jni, ndk-context | app, app-authn, app-keystore (t Android) | Android bindings | **Keep**: platform binding |
| jpeg-encoder | photos-render, photos-store (d) | JPEG out | **Keep**: codec, image data |
| lepton_jpeg | photos-codecs | lossless JPEG recompression | **Keep**: compression, data loss |
| libc | agent, compute-box, games-runner, movies-convert, network* | system calls | **Keep**: platform binding |
| mail-builder | app-core | writing MIME messages | **Keep** (decided 2026-12-14): building outgoing mail is header-injection and encoding territory |
| mail-parser | app-core | reading received mail | **Keep**: untrusted parser |
| minisign (d), minisign-verify | app-core, app | release signatures | **Keep**: signatures (minisign only makes test keys) |
| num-bigint 0.5 | app | SRP for AirPlay pairing | **Keep**: crypto arithmetic |
| objc2, objc2-foundation, objc2-app-kit, objc2-local-authentication | app, app-keystore (t macOS) | macOS bindings | **Keep**: platform binding |
| opaque-ke 4 | accounts-worker | OPAQUE password sign-in | **Keep**: crypto |
| openmls, openmls_rust_crypto, openmls_traits | accounts-keys | MLS groups | **Keep**: MLS; update (libcrux advisories) |
| p256 0.13 | feed, storage-net | ECDSA P-256, ECIES notify seal | **Keep**: crypto |
| poly1305 0.8 | photos-import | libsodium secretstream | **Keep**: crypto |
| proptest | 15 crates (d) | property tests | **Keep** (decided 2026-12-14): test-only, never shipped, and it guards storage |
| qrcode | app | the sign-in QR code | **Replace** (decided 2026-12-14): our own encoder, byte mode, ECC M, tested against known QR vectors |
| rand_chacha 0.3 (d) | control-worker | a seeded RNG for a test RSA key | **Remove** with rsa 0.9 (see rsa) |
| rand_core 0.6 | accounts, accounts-worker | `OsRng` for crypto_box and opaque-ke APIs | **Keep**: those APIs take it |
| rayon | photos-store, storage | parallel encode/erasure of pieces | **Replace**: `std::thread::scope` over chunks (18 `par_iter` calls) |
| rcgen | transport, network-testing, transport-testing, app (d) | self-signed certificates for QUIC/TLS | **Keep**: TLS |
| reed-solomon-simd | storage | erasure coding | **Keep**: data loss |
| regex | movies-core | parsing film and episode file names (5 patterns) | **Replace**: a hand-written matcher, tested on the existing name cases |
| reqwest | app (t desktop) | the release list over the updater's TLS | **Keep**: tauri-plugin-updater brings it anyway (unavoidable with Tauri's updater) |
| ring | app | Chromecast device auth, rustls provider | **Keep**: crypto |
| rsa 0.9 / 0.10 (d) | control-worker / app | RS256 OIDC tokens in the control Worker; a test Chromecast key in the app | **Keep** 0.10 in app tests (ring cannot make RSA keys); control-worker: see Fixes |
| rustix | storage | `statvfs` | **Keep**: syscalls (storage-retention adds the `net` feature) |
| rustls, rustls-webpki | app, git-testing, network-testing, storage-net, transport* | TLS, certificate chains | **Keep**: TLS |
| rustls-pki-types | transport | — | **Remove**: unused (rustls re-exports it) |
| rustybuzz | photos-render | text shaping for captions | **Remove** (decided 2026-12-14): unmaintained; ab_glyph's kerning only, no new dependency. Editor and export share the renderer, so they stay consistent |
| secret-service, zvariant | app-keystore (t Linux) | the desktop keyring | **Keep**: platform binding (zbus_names/zvariant unmaintained warnings come with it) |
| security-framework | app-keystore (t macOS) | Keychain | **Keep**: platform binding |
| serde | 32 crates | (de)serialisation | **Keep**: data; **Remove** from accounts client and network-testing (unused) |
| serde_json | 37 crates | JSON | **Keep**: untrusted parser; update to 1.0.157 |
| serde_yaml | ci-executor, ci-workflow | reading workflow YAML | **Replace** (decided 2026-12-14) with serde-saphyr (saphyr): deprecated and unmaintained, and the input is untrusted, so a maintained parser, swapped not added |
| sha1 0.10 | git | git object ids | **Keep**: crypto |
| sha2 0.10 | 19 crates | SHA-256/512 | **Keep**: crypto |
| smoltcp | network | userspace TCP/IP | **Keep**: network stack; update (heapless advisories) |
| snow | storage-net | Noise handshake | **Keep**: crypto |
| ssh-key | 12 crates | parsing and signing SSH keys | **Keep**: key parser, signatures |
| tar | ci-executor, ci-testing, git, git-box (d) | archives | **Keep**: untrusted archive parser |
| tauri, tauri-build (b), tauri-plugin-autostart, -dialog, -opener, -updater | app | the app | **Keep**: unavoidable |
| tempfile | 24 crates (d), transport-testing | temporary directories in tests | **Replace**: a test helper of our own (made with a random name, removed on drop) |
| tokio | 12 crates | async runtime | **Keep**: unavoidable for iroh, axum |
| tokio-tungstenite, tungstenite | app, storage-net, transport-testing, control-agent, mail-box | websockets | **Keep**: untrusted frame parser; one stack (tokio-tungstenite wraps the same tungstenite) |
| tokio-util | git-box | `ReaderStream` for a download body | **Replace**: a 20-line stream over `AsyncRead` |
| toml | git | reading a pushed package's Cargo.toml | **Keep**: untrusted parser |
| tracing-subscriber | network-testing, transport-testing | log output of two test programs | **Replace**: a small `tracing` subscriber of our own, or drop the logs |
| tss-esapi | app-keystore (t Linux) | TPM | **Keep**: platform binding, keys |
| ureq | 11 crates | blocking HTTPS | **Keep**: HTTP/TLS client parsing untrusted responses |
| wasm-bindgen, worker | accounts-worker, control-worker (t wasm) | Cloudflare Workers | **Keep**: unavoidable |
| windows, windows-sys, windows-future | agent, app*, ci-executor, storage (t Windows) | Windows bindings | **Keep**: platform binding |
| zbus | app (t Linux) | logind (lock, sleep) | **Keep**: platform binding |
| zeroize | 12 crates | wiping secrets | **Keep**: security; **Remove** from git (unused) |
| zip | games-runner | mod archives | **Keep**: untrusted archive parser |
| zstd | git, photos-import, storage | compression | **Keep**: compression |
| zxcvbn | accounts | password strength | **Keep**: security; its dictionaries are the point |

Unused internal dependency, removed with the above: ci-client's
`commonty-accounts-worker`.

## Fixes to what is kept

Advisories (`cargo audit`, 2026-12-14) and what is done about each:

- **libcrux-aesgcm, -chacha20poly1305, -kem, -secrets, -sha3** (via hpke-rs
  via openmls 0.8.3): update openmls. Group state and messages must still
  read; checked with test vectors before and after.
- **serde_json 1.0.154**: lockfile update to 1.0.157.
- **serde 1.0.229** (yanked): lockfile update to 1.0.230.
- **curve25519-dalek 4.1.3** (AVX-512 backend): 4.x enables that backend only
  when compiled with nightly; every build here is stable, so the bug is not
  reachable. 4.x stays as long as crypto_box 0.9, opaque-ke 4 and snow need
  it (none has a stable release on curve25519-dalek 5). Ignored in deny.toml
  with that reason.
- **crypto-bigint 0.5.5** (via elliptic-curve 0.13, i.e. p256 0.13 and
  ssh-key 0.6): the RustCrypto 0.11 generation (p256 0.14, ssh-key 0.7), with
  wire-format test vectors before and after.
- **rsa 0.9.10** (Marvin): control-worker signs RS256 in wasm. ring would
  need its C compiled to wasm32 in the Worker build; rsa 0.10, already in the
  tree, is the patched release, and stays in the Worker (decided 2026-12-14). PKCS#1 v1.5 signatures are deterministic, so a
  fixed key and message give the same bytes before and after.
- **heapless 0.8** (unsound, via smoltcp 0.12): smoltcp 0.14 uses heapless 0.9.
- Unmaintained, all transitive except serde_yaml and rustybuzz: chrono
  (iroh's netwatch, the `worker` crate), serde_yaml/unsafe-libyaml,
  rustybuzz/ttf-parser, zbus_names/zvariant (zbus, secret-service,
  tauri-plugin-opener), proc-macro-error2 (openmls' libcrux, hax). Those we
  cannot drop are listed in deny.toml with who brings them.

Duplicate versions: 95 crates. The RustCrypto 0.10/0.11 split is the bulk;
it collapses only as far as crypto_box, opaque-ke, snow and voprf allow.

## Not on main yet: storage-retention

The `storage-retention` branch has its own dependency work, not touched here:
rusqlite `=0.40.2` (bundled SQLite, `limits`), rustix gains `net`, new crates
commonty-retention, commonty-ci-evidence, commonty-ci-source-guard and a
hardware audit tool (serde, serde_json, hex, zeroize, tempfile, tokio
`test-util`), and a vendored iroh under `vendor/iroh`. To be audited against
this table when it lands.
