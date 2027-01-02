# Rust dependencies

What the workspace takes from crates.io, why, and what is to change. Audit of
main at 0d1934db (2026-12-14): 50 workspace crates, 109 direct external
dependencies, 1,052 resolved crates, all from crates.io.

The rule (David, 2026-12-14): remove nonsense; a library that is useful stays.
No rewrites for their own sake. What goes: dependencies nothing uses, second
copies of the same job (duplicate versions, two clients for one protocol), and
dependencies pulled in for a one-off that std or a crate we already have does
in a line or two. What gets fixed: every vulnerable, yanked or unmaintained
crate, and feature flags that pull in more than we use.

Verdicts: **Keep**, **Replace** (with what is named), **Remove** (declared but
unused, or covered by what is already there).

A new direct dependency gets a row here in the same pull request; cargo-deny
(`deny.toml`, run on every pull request) refuses advisories, licences outside
the list and sources other than crates.io.

Feature flags were checked crate by crate: no crate asks for tokio's `full`;
each feature asked for is used (clap's `env` included), and Cargo unifies
tokio's across the workspace anyway, so trimming one crate's list would
build nothing less.

Crate names drop the `commonty-` prefix. (d) dev-dependency, (b) build
dependency, (t) target-specific.

## Direct dependencies

| Dependency | Used by | For | Verdict |
|---|---|---|---|
| ab_glyph_rasterizer 0.1 | fonts | filling the outlines of words set in the shared fonts | **Keep**: in the tree through ab_glyph already, Apache-2.0, 600 lines, safe Rust |
| ab_glyph | photos-render | filling glyph outlines for text drawn into pictures | **Keep**, at 0.2.33 (0.2.32 brought the yanked owned_ttf_parser 0.25.1) |
| aes 0.9, cbc 0.2 | passwords | AES-256-CBC, the cipher of Bitwarden's EncString type 2, which the Bitwarden apps require | **Keep**: crypto; approved by David 2026-12-20 (docs/design/passwords.md); the 0.9 generation rsa 0.10 is on |
| aes-gcm 0.10 | feed, mail | AES-GCM sealing | **Keep**: crypto |
| ammonia | app-core | sanitising mail HTML before it is shown | **Keep**: untrusted-input parser, XSS |
| anyhow | cli (24 files) | error context in the admin's command | **Keep** |
| argon2 | accounts-worker, app-keystore, passwords | password hashing; Bitwarden's Argon2id for password-protected exports | **Keep**: crypto |
| axum | git-box, app | the box's HTTP git service; the app's loopback AI endpoint (app/ai) | **Keep**: parses untrusted HTTP; hyper underneath is the audited part |
| base64 0.22 | 17 crates | standard and URL-safe base64 | **Keep** (0.21 and 0.23 come in through other crates) |
| blake3 | 14 crates | content hashing, storage addressing | **Keep**: crypto, data integrity |
| block2 | app, app-keystore (t macOS) | Objective-C blocks | **Keep**: platform binding |
| bytes | feed, network, transport | `Bytes` datagrams | **Keep** in network, transport (iroh's own API type, in the tree through iroh anyway); **Remove** from feed (unused) |
| cap-std | games-runner | capability file access inside the game VM | **Keep**: path-traversal safety on untrusted mod archives |
| chacha20 0.9 | photos-import | libsodium secretstream (Ente import) | **Keep**: crypto |
| chacha20poly1305 0.10 | app-keystore, ci-client, ci-workflow, storage | AEAD | **Keep**: crypto |
| clap | cli, storage, storage-net, mail-box | argument parsing | **Keep**; features trimmed to what is used |
| cpal 0.18 | music-play | the system's audio output (ALSA, WASAPI, CoreAudio, AAudio) behind the player's `Output` | **Keep**: approved by David for Music (2026-12-20); four platform backends of our own are not reasonable. Apache-2.0; ALSA's `alsa`/`alsa-sys` (MIT/Apache-2.0) come with it on Linux |
| crypto_box 0.9 | accounts, app, ci-*, feed, storage | sealed boxes | **Keep**: crypto (no stable 0.10 yet) |
| crypto_secretbox | photos-import | libsodium secretbox (Ente import) | **Keep**: crypto (already in the tree through crypto_box) |
| ctap-hid-fido2 | app-authn (t Linux, macOS) | security keys | **Keep**: security |
| curve25519-dalek 4 | storage-net | X25519 public key for Noise | **Keep**: crypto |
| ed25519-dalek 2 | 24 crates | signatures | **Keep**: signatures; **Remove** from mail-box (unused) |
| fast_image_resize | photos-render, looks | resizing pictures within the walk's timing targets | **Keep** |
| fastcdc | storage (backup through storage's `pipeline::cut`) | content-defined chunking | **Keep**: data layout; a change of chunk boundaries is a data-format change |
| jiff 1.1 | calendar | time zones' rules, for events and their reminders | **Keep**: nobody should write zone rules by hand; already in the app through `gix`; approved 2026-12-29 (docs/design/calendar.md) |
| heifer-av1-dec 1.11.0, heifer-av1-enc 1.11.1 | photos-types | AV1, the packing of AVIF photos: reading and writing one picture. Behind photos-types' `open` and `write`; the boxes around it are ours. No unsafe code, no other crate under them. Chosen over rav1d, which a damaged file makes end the whole program, and rav1e (docs/design/photos-types.md). MIT or Apache-2.0; pure Rust, 2 MB of source | **Keep**: untrusted-input parser; approved by David 2027-01-01 (docs/design/photos.md, Photo types). Written since November 2026 by one person, so each new version is looked at first |
| jxl-oxide 0.12 | photos-types | JPEG XL photos, and through rawler the DNGs packed as it: reading one. Behind photos-types' `open`, no type of it outside; its light by eye (XYB) is made colours here, as the library cuts a packed photo to sRGB first. Its memory has a limit. Chosen over libjxl (C++, which would need the sandbox). MIT or Apache-2.0; pure Rust, 2 MB of source with its parts | **Keep**: untrusted-input parser; approved by David 2027-01-01 (docs/design/photos.md, Photo types). It does not write |
| png | pdf, photos-types (also via image) | writing a page's picture as PNG tiles (encoder only, no decoder code reached); Photos: what a PNG says of its colours, which image does not pass on, and writing 8 and 16 bits with a profile | **Keep**: already in the tree through image; at 0.18 |
| flate2 | git, photos-store, pdf, sheets, words | zlib/deflate | **Keep**: compression |
| fs2 | ci-executor | file locks, free disk space | **Replaced**: std `File::lock`/`try_lock` for the locks; free and total space through rustix's `statvfs`, as storage reads it. Unmaintained since 2018 |
| fuser 0.23 | app-files (t Linux) | Files as a folder (docs/design/files-drive.md): the FUSE protocol over `/dev/fuse`, mounted through the system's `fusermount3` with no libfuse linked (default features off). Approved by David, 2026-12-20. It brings nix 0.32 beside 0.31 | **Keep**: platform binding |
| futures-util | app, control-worker, network*, storage-net, transport*, feed | `BoxFuture`, `select`, `join_all`, `StreamExt`/`SinkExt` on websockets | **Keep** for now: in the tree through iroh and tokio-tungstenite anyway, and the sink/stream combinators on websockets are not worth rewriting; **Remove** from feed (unused) |
| getrandom 0.2 / 0.3 / 0.4 | 16 crates; 0.4 in passwords | OS randomness; 0.4's `SysRng` is what rsa 0.10's key generation takes | **Keep**; one version where the crates around it allow (movies-convert alone uses 0.3) |
| gix, gix-pack | git, git-view, git-box | reading and writing git objects and packs | **Keep**: untrusted parser, data loss |
| hex | 26 crates | hex encode/decode | **Keep** |
| hkdf 0.12 / 0.13 | accounts, feed; 0.13 in passwords | key derivation; Bitwarden's key stretching (HKDF-Expand) | **Keep**: crypto |
| hmac 0.12 / 0.13 | app-authn, cli; 0.13 in passwords | HMAC; EncString MACs, PBKDF2, access tokens | **Keep**: crypto |
| hpke 0.14 | mail | HPKE sealing of mail | **Keep**: crypto (a second HPKE, hpke-rs, comes in through openmls) |
| image | photos-types, photos-render, looks, (d) app, photos-store, pdf | decoding JPEG, PNG, WebP, GIF (pdf: JPEG only, size checked before decoding) | **Keep**: decoders of untrusted images |
| iroh, iroh-relay, noq, portmapper | transport, network-testing, transport-testing, storage-net (d) | QUIC transport, relays, port mapping | **Keep**: QUIC/TLS |
| jni, ndk-context | app, app-authn, app-keystore (t Android) | Android bindings | **Keep**: platform binding |
| jpeg-encoder | photos-types, photos-render, photos-store (d) | JPEG out | **Keep**: codec, image data |
| lepton_jpeg | photos-codecs | lossless JPEG recompression | **Keep**: compression, data loss |
| libc | agent, ai-device, backup, compute-box, games-runner, movies-convert, network*, loopback (t unix) | system calls (backup: FIEMAP, O_DIRECT, `posix_fadvise`; ai-device: seccomp) | **Keep**: platform binding |
| loro =1.21.2 | pages-engine | the merge engine of Pages: rich text, movable lists and trees, merging other devices' updates (docs/design/pages.md, Merge engine) | **Keep**: data loss and untrusted input; approved by David 2026-12-20, pinned exactly, 29 crates new to the tree with it |
| mail-builder | app-core | writing MIME messages | **Keep**: header injection and encoding |
| mail-parser | app-core | reading received mail | **Keep**: untrusted parser |
| minisign (d), minisign-verify | app-core, app | release signatures | **Keep**: signatures (minisign only makes test keys) |
| moxcms 0.8 | photos-types | colour profiles (ICC): parsing one from a photo, the tables some hold, and writing ours. Behind photos-types' `Photo` and `write`, no type of it outside; curves and matrices are worked out here. BSD-3-Clause or Apache-2.0; 1.9 MB of source, in the tree through image already, pure Rust | **Keep**: untrusted-input parser; approved by David 2027-01-01 (docs/design/photos.md, Photo types) |
| num-bigint 0.5 | app | SRP for AirPlay pairing | **Keep**: crypto arithmetic |
| objc2, objc2-foundation, objc2-app-kit, objc2-local-authentication, objc2-core-foundation, objc2-core-graphics, objc2-image-io | app, app-keystore, photos-types (t macOS, iOS) | macOS bindings | **Keep**: platform binding |
| opaque-ke 4 | accounts-worker | OPAQUE password sign-in | **Keep**: crypto |
| openmls, openmls_rust_crypto, openmls_traits | accounts-keys | MLS groups | **Keep**: MLS; at 0.9.2 / 0.6.0 (hpke-rs 0.7, libcrux fixed) |
| opus 0.3 | music-play | libopus: decoding Opus files and small copies, encoding the small copy at import | **Keep**: approved by David for Music (2026-12-20); the reference codec. MIT/Apache-2.0, over `audiopus_sys` (ISC), which links the system's libopus through pkg-config (nixpkgs' `libopus`, `libopus-dev` in CI) and builds its bundled libopus (BSD-3-Clause) with CMake where there is none, as on Android's NDK. Chosen over 0.4, whose `opusic-sys` always builds its bundled copy |
| p256 | feed, storage-net, ai-runtime | ECDSA P-256, ECIES notify seal, TPM bindings | **Keep**: crypto; at 0.14 (crypto-bigint 0.7) |
| poly1305 0.8 | photos-import | libsodium secretstream | **Keep**: crypto |
| proptest | 15 crates (d) | property tests | **Keep**: it guards storage |
| qrcode | app, passwords (d) | the sign-in QR code; in tests, what our own reader reads back | **Keep** |
| rand_chacha (d) | control-worker | a seeded RNG for a test RSA key | **Keep**, at 0.10 (rsa 0.10's); 0.3 went with rsa 0.9 |
| rand_core 0.6 | accounts, accounts-worker | `OsRng` for crypto_box and opaque-ke APIs | **Keep**: those APIs take it |
| rawler 0.9 | photos-types | cameras' raw files: reading the makers' formats (Canon, Nikon, Sony, Fujifilm, Olympus, Panasonic, Pentax, Leica, Samsung, DNG), each camera's black, white and colour matrix, and demosaicing. Behind photos-types' `open`, no type of it outside; white balance, lost highlights, brightness and colour are worked out here. Chosen over LibRaw 0.22 (C++, LGPL-2.1), whose 0.22.1 of April 2026 mended seven heap and integer overflows that a photo could reach: rawler is Rust, so such a file is an error. LibRaw reads more cameras. LGPL-2.1-only: its section 3 lets it be taken under the GPL 3, which the AGPL-3.0's section 13 joins with; the one exception in `deny.toml`. 1.5 MB of source packed. Its DNG writer can load a system's libjxl; it is never called | **Keep**: untrusted-input parser; RAW approved by David 2027-01-01 (docs/design/photos.md, Photo types). Not read: Nikon's High Efficiency files |
| rayon | photos-store, storage | parallel encode/erasure of pieces | **Keep** |
| rcgen | transport, network-testing, transport-testing, loopback, app (d) | self-signed certificates for QUIC/TLS | **Keep**: TLS |
| reed-solomon-simd | storage | erasure coding | **Keep**: data loss |
| regex | movies-core | parsing film and episode file names | **Keep** |
| reqwest | app (t desktop) | the release list over the updater's TLS | **Keep**: tauri-plugin-updater brings it anyway (unavoidable with Tauri's updater) |
| ring | app, control-worker, cli | Chromecast device auth, rustls provider; in cli, the ECDSA P-256 and P-384 checks of build provenance (shared/provenance.rs) | **Keep**: crypto |
| rsa 0.10 | control-worker, passwords, app (d) | RS256 OIDC tokens in the control Worker; RSA-OAEP organisation keys for the Bitwarden apps; a test Chromecast key in the app | **Keep**, 0.10 in both (0.9 had Marvin, RUSTSEC-2023-0071). ring would need its C cross-compiled for the Worker's wasm; ring cannot make RSA keys for the app's test |
| rustix | storage | `statvfs` | **Keep**: syscalls (storage-retention adds the `net` feature) |
| rustls, rustls-webpki | app, git-testing, network-testing, loopback (rustls-webpki d), storage-net, transport* | TLS, certificate chains | **Keep**: TLS |
| rustls-pki-types | transport | — | **Remove**: unused (rustls re-exports it) |
| rustybuzz | fonts, photos-render | text shaping for words on photos | **Keep**: unmaintained, but Public Sans kerns only in GPOS, which ab_glyph does not read; without it an export no longer matches the editor (tests/text.rs). Listed in deny.toml |
| secret-service, zvariant | app-keystore (t Linux) | the desktop keyring | **Keep**: platform binding (zbus_names/zvariant unmaintained warnings come with it) |
| security-framework | app-keystore (t macOS) | Keychain | **Keep**: platform binding |
| serde | 32 crates | (de)serialisation | **Keep**: data; **Remove** from accounts client and network-testing (unused) |
| serde_json | 37 crates | JSON | **Keep**: untrusted parser; at 1.0.157 (RUSTSEC-2026-0649, -0650, -0659 fixed) |
| serde_yaml | ci-executor, ci-workflow | reading workflow YAML | **Replaced** by yaml_serde (the YAML organisation's continuation of serde_yaml: same parser, emitter and refusals); serde_yaml was deprecated and the input is untrusted |
| sha1 0.10 / 0.11 | git, loopback; 0.11 in passwords | git object ids; the SHA-1 NSS keeps beside a trusted certificate; OAEP's SHA-1 for Bitwarden's organisation keys | **Keep**: crypto |
| sha2 0.10 / 0.11 | 19 crates; 0.11 in passwords | SHA-256/512 (0.11 is the generation hmac 0.13, hkdf 0.13 and rsa 0.10 take) | **Keep**: crypto |
| smoltcp | network | userspace TCP/IP | **Keep**: network stack; at 0.14 (heapless 0.9) |
| snow | storage-net | Noise handshake | **Keep**: crypto |
| ssh-key | 13 crates | parsing and signing SSH keys, SSHSIG (the signed model list, ai-runtime) | **Keep**: key parser, signatures; at 0.7 (crypto-bigint 0.7, curve25519-dalek 5.1) |
| symphonia 0.5 | music-play | decoding the originals (FLAC, MP3, AAC in MP4, ALAC, Vorbis, WAV, AIFF), those codecs and containers only | **Keep**: approved by David for Music (2026-12-20); a memory-safe decoder of untrusted files. MPL-2.0. At 0.5.5, not 0.6: 0.5's gapless switch is off, so the player cuts the delay and padding our own tag reader found, once |
| tar | ci-executor, ci-testing, git, git-box (d) | archives | **Keep**: untrusted archive parser |
| tauri, tauri-build (b), tauri-plugin-autostart, -dialog, -opener, -updater | app | the app | **Keep**: unavoidable |
| tempfile | 24 crates (d), transport-testing | temporary directories in tests | **Keep** |
| tiff 0.11 | photos-types | TIFF photos: reading one, whatever its packing, and writing 16 bits a colour. Behind photos-types' `open` and `write`, no type of it outside; palettes, YCbCr, planes, floats and see-through are worked out here. Its memory has a limit. MIT; pure Rust, 0.3 MB of source, with fax for scans (MIT) | **Keep**: untrusted-input parser; approved by David 2027-01-01 (docs/design/photos.md, Photo types). The image project's own |
| tokio | 12 crates | async runtime | **Keep**: unavoidable for iroh, axum |
| tokio-tungstenite, tungstenite | app, storage-net, transport-testing, control-agent, mail-box, passwords | websockets | **Keep**: untrusted frame parser; one stack (tokio-tungstenite wraps the same tungstenite) |
| tokio-util | git-box | `ReaderStream` for a download body | **Keep**: in the tree through hyper's h2 and iroh anyway; one line here |
| toml | git | reading a pushed package's Cargo.toml | **Keep**: untrusted parser |
| ttf-parser | pdf (via ab_glyph in photos-render) | outlines and widths of the TrueType and OpenType fonts a PDF carries (and Tinos, the stand-in for Times) | **Keep**: font parser of untrusted files, safe Rust (see below, unmaintained); at 0.25 |
| tracing-subscriber | network-testing, transport-testing | log output of two test programs | **Keep** |
| tss-esapi | app-keystore (t Linux) | TPM | **Keep**: platform binding, keys |
| ureq | 11 crates | blocking HTTPS | **Keep**: HTTP/TLS client parsing untrusted responses |
| voprf 0.5 | accounts-worker | anonymous allowance tokens and stamps (docs/design/people.md): RFC 9497 VOPRF, ristretto255-SHA512 (docs/design/addresses.md, Copies across homes; approved by David 2026-12-20) | **Keep**: crypto; already in the tree through opaque-ke |
| wasm-bindgen, worker | accounts-worker, control-worker (t wasm) | Cloudflare Workers | **Keep**: unavoidable |
| weezl | pdf (also via image/gif) | LZW, which PDFs use | **Keep**: decoder of untrusted data, bounded by the caller's output limit; at 0.1 |
| windows, windows-sys, windows-future | agent, app*, ci-executor, photos-types, storage (t Windows) | Windows bindings | **Keep**: platform binding |
| x509-parser 0.18 | cli | Fulcio's certificates in build provenance (shared/provenance.rs); already resolved through rcgen, no new crate | **Keep**: untrusted-input parser |
| zbus | app, app-device, app-music (t Linux) | logind (lock, sleep), whether the network is metered, the media keys | **Keep**: platform binding |
| zeroize | 12 crates | wiping secrets | **Keep**: security; **Remove** from git (unused) |
| zip | games-runner, photos-import, photos-core (d) | mod archives; a photo library's own export, read back | **Keep**: untrusted archive parser |
| zstd | backup, git, photos-import, storage, app-device | compression | **Keep**: compression |
| zxcvbn | accounts | password strength | **Keep**: security; its dictionaries are the point |

Unused internal dependency, removed with the above: ci-client's
`commonty-accounts-worker`.

## What changed (2026-12-14)

One pull request each, merged in this order:

- #256: commonty-agent's process tests find a `sleep` in the Nix build
  (the `git` check had been red since 2026-12-10).
- The `git` check's second failure: the repository list after a lock comes
  from the last complete list kept on the device.
- #257: this audit; serde_json 1.0.157, serde 1.0.230; unused declarations
  removed.
- Fixes: fs2 replaced by std's file locks and rustix's statvfs; smoltcp
  0.14 (heapless 0.9); the control Worker's RS256 on rsa 0.10; ab_glyph
  0.2.33 (off the yanked owned_ttf_parser).
- serde_yaml replaced by yaml_serde (the YAML organisation's continuation:
  same parser, emitter and refusals; a key given twice is refused, tested).
- openmls 0.9.2 (hpke-rs 0.7, libcrux fixed).
- p256 0.14 and ssh-key 0.7 (crypto-bigint 0.7 for our P-256 and SSHSIG).
- cargo-deny on every pull request (`deny.toml`, `.github/workflows/deps.yml`),
  required on main.

How the crypto changes were checked, outside the repository (scratch
harnesses linking both versions):

- rsa 0.9 and 0.10: the same PKCS#1 v1.5 signature bytes for the same key.
  In the repository: the Worker's token checked against ring.
- openmls 0.8.3 and 0.9.2 with the key sets' own configuration: rings saved
  by 0.8.3 load in 0.9.2 and derive the same exporter secret; commits,
  welcomes and messages are read across versions both ways. 0.9.2's saved
  state does not load in 0.8.3 (no downgrade; the updater refuses one).
- p256 0.13 and 0.14: public points, ECDH, the preview reduce, ECDSA (DER
  and r||s), low-s, SPKI, on 2,970 keys. In the repository: notify's
  derivations and a signature pinned as 0.13 made them.
- ssh-key 0.6 and 0.7: 768 Ed25519 SSHSIGs byte for byte; 0.6's P-256
  SSHSIGs verify in 0.7. In the repository: OpenSSH 9.6 SSHSIG vectors.

## What deny.toml still lets through, and why

- curve25519-dalek 4.1.3 (RUSTSEC-2026-0620): the AVX-512 backend is
  nightly-only in 4.x; every build is stable. Kept by crypto_box 0.9,
  opaque-ke 4 and snow 0.9 (no stable release on 5.x).
- crypto-bigint 0.5.5 (RUSTSEC-2026-0387): only under openmls_rust_crypto
  0.6's hpke-rs-rust-crypto (p256/p384/k256 0.13), whose P-curves the key
  sets' ciphersuite never reaches. Drop at openmls 0.10.
- rustybuzz and ttf-parser (unmaintained): Public Sans kerns only in GPOS,
  which ab_glyph does not read; without rustybuzz an export no longer
  matches the editor's canvas (photos-render's text test). ttf-parser
  comes with ab_glyph either way. harfrust, rustybuzz's maintained
  successor, would be a new dependency.
- chrono (unmaintained): iroh's netwatch and the `worker` crate.
- zvariant, zvariant_derive, zbus_names (unmaintained): zbus, under
  secret-service, tauri-plugin-opener and the app's logind watch.
- proc-macro-error2 (unmaintained), if reported: openmls' hax/libcrux macros.

## Duplicate versions

cargo-deny warns on each. Those that stay, and why:

- The RustCrypto 0.10 and 0.11 generations (sha2, hmac, hkdf, aes-gcm,
  digest, cipher and their families): crypto_box, opaque-ke, snow, openmls'
  providers and our ed25519-dalek 2 are on 0.10; iroh, hpke, ssh-key 0.7,
  p256 0.14 and rsa 0.10 on 0.11. ed25519-dalek 2 to 3 across 24 crates was
  left (churn, not a fix).
- rand 0.8/0.9/0.10, getrandom 0.2/0.3/0.4, rand_core: the same split, and
  iroh's.
- base64 0.21/0.22/0.23: ours is 0.22; reqwest, ureq, tauri and others
  bring 0.23.
- ureq and reqwest: reqwest is tauri-plugin-updater's; the app reads the
  release list over the updater's own TLS. ureq is everyone else's blocking
  client.
- tungstenite and tokio-tungstenite are one stack (the second wraps the
  first, same version).

## Not on main yet: storage-retention

The `storage-retention` branch has its own dependency work, not touched here:
rusqlite `=0.40.2` (bundled SQLite, `limits`), rustix gains `net`, new crates
commonty-retention, commonty-ci-evidence, commonty-ci-source-guard and a
hardware audit tool (serde, serde_json, hex, zeroize, tempfile, tokio
`test-util`), and a vendored iroh under `vendor/iroh`. To be audited against
this table when it lands.

## The ggml engine (AI, Dictation and Monty; PR #366)

- whisper.cpp v1.9.6 and llama.cpp b9999 (MIT), vendored in
  `core/ai/engine/vendor/` with one ggml (llama.cpp's, the newer; whisper.cpp
  builds against it): only what Linux, Windows and both Macs compile (x86 and
  ARM processors), with the headers and the licences, and the Vulkan backend; no other
  processor, no other graphics backend, no example, test, tool or server, no miniaudio, no stb.
  `vendor/FILES` names the exact commits and every file with its hash.
  `core/ai/engine/vendor.py` writes the folder: an update is a new commit in
  it and one run. A file is changed only by a patch in `patches/`: threads
  that wait for long sleep, no backend is ever loaded from a folder, whisper looks
  for the language in the window it is given, and a shader's bytes are written as
  text (the compiler needed 4 GB for them as numbers). The
  rule tests check the hashes; the Nix check `ai` makes the folder again from
  upstream and compares. Built from source by `core/ai/engine/build.rs`
  (CMake) and linked statically behind our own C layers (`native/shim.cpp`,
  `native/shim_llama.cpp`), as approved by David on 2026-12-20.
- To build with the graphics card (`--features vulkan`): `glslc`, the Vulkan
  headers and the SPIR-V headers, at build time only. The system's Vulkan
  loader is opened at run time; without one the processor answers.
- Its tests use `sha2` and `ureq` (already in the tree) to fetch the small
  models they run, by hash; the Nix check hands them in.
- SAM 2.1, Meta's model that finds the thing at a place in a photo (code
  and weights Apache-2.0; tiny, 156 MB, and by choice base, 324 MB, or large, 898 MB): run by this engine through a layer of our own
  (`native/shim_sam.cpp`, written from the paper and Meta's code), behind
  photos-select's `Finder`. Meta's own file, by its hash (`core/ai/engine/src/sam.rs`);
  nothing of its container is parsed, as `sam/*.table` says where each number lies.
- PP-OCRv6 small, the weights that read text in pictures (PaddlePaddle,
  Apache-2.0 for code and weights, 31 MB): not in the repository, fetched by
  commit and hash (`core/ai/models.nix`) and run on the same ggml by
  `src/net.rs`, with no runtime added ([measured](../design/photos-text.md)).
  The engine's test of it reads a picture with `png` (MIT or Apache-2.0),
  which was in the tree already.
- OWLv2 base (ensemble), Google's model that finds what words name in a photo
  (code and weights Apache-2.0, 620 MB, and its list of word pieces, OpenAI's for
  CLIP, MIT, 0.5 MB): run the same way (`native/shim_owl.cpp`, `src/owl.rs`,
  `owl.table`), Google's own files by their hashes. Taught with public picture and
  caption sets from the web; Google's card says it is meant for research.
- `cpal` 0.16 (Apache-2.0), approved 2026-12-20: the microphone in
  `core/voice/mic`, opened only while a dictation runs. On Linux it needs
  ALSA's headers at build time (`alsa-lib`, `pkg-config`; Nix: the crate's
  override).
