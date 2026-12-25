# Handoff: Dictation (speech to text typed into any app)

**What it is for.** Speak instead of typing: words typed into any app, meetings, notes, recordings in Files, subtitles in Movies, helpers
between a member's own devices. Design: `docs/design/dictation.md` (on the branches below, not yet on main), `docs/design/listen.md`.
**The user's wishes:** first words within 1 s of being spoken, the finished sentence within 1 s of its end, on four cores without a graphics
card; clean-up and the heavier recogniser never make anyone wait and never overwrite typed text (they only replace the history entry);
no graphics-chip work for now; one listener library for Translate and Dictation; no new library or model without asking; the floating
always-on-top window is David's decision (it is a bar inside the app's one window); nothing deployed, no labels by me, no GitHub runs by me.

## Branches and PRs, in landing order
| # | branch | head | base | state |
|---|---|---|---|---|
| 366 | `dictation-design` | `d87323248` | main | ready: all of Dictation (Qwen3-ASR engine, recorder, screens, Wayland/X11/Windows/macOS typing and hotkeys, helpers, meetings, Files/Movies). Land first |
| 983 | `listen-desktop` | `9e7591377` | main | ready (the landing agent also pushed to it): `core/listen`, libcommonty_listen for Linux over our own ONNX Runtime |
| 970 | `dictation-streaming` | `0c23d6784` | `dictation-design` | ready after 366 and 983: words while speaking, via the library. Retarget to main when 366 lands |
| 1005 | `listen-ci` | `448f4315a` | `listen-desktop` | **draft**: CI jobs for Windows and the Macs, never run (workflow change: hand merge) |
`dictation-joined` equals 366's head (a convenience branch); `dictation-platforms` is closed (#655, inside 366).

## Done and tested
- Cargo tests (voice, runtime, engine, recorder, app-core, dictation crate), clippy `-D warnings`, `.github` tests, gitleaks; Nix checks `ai`
  (engine with the real small models, recorder, helper, portals against a stand-in desktop, X11 against a private Xvfb), `cargo-nix`,
  `docs-links`, `listen` (3 exports, no network, refuses a non-model). Commands: `nix build .#checks.x86_64-linux.<name>`; Cargo needs a
  Nix shell for tpm2/alsa/webkit (the `app` crate does not build in a plain container).
- Measured on four cores, no graphics card, 73 LibriSpeech sentences: Qwen3-ASR 4.35 % word errors; streaming 8-bit pack 6.00 %; a word
  appears 0.54 s median (worst 0.84 s) after it was spoken; the sentence is final 0.09 s after its end; first words 0.8 s median (worst 1.8 s).
- The streaming model's 8-bit files are the sherpa-onnx project's release files (hashes in `docs/design/listen.md`, per-file sources and licence).

## Not tested / unfinished
- The full Nix `app` check (about 35 min; CI runs it). A real microphone, real typing into real apps, GNOME's own dialogs, any GPU path
  (`sh tests/dictation-gpu.sh` on a laptop), Windows and macOS (compile only), Android (not started: needs an SDK).
- #1005 has never run; expect small fixes (list of static libraries, MSVC flags). `listen.cpp` was made portable there; tell Translate's session.
- **Next steps:** (1) host the 8-bit files and switch `core/voice/src/models.rs` roles Hearing* to the pack's names, sizes, hashes (until then
  Dictation downloads the 617 MB fp32 set from Hugging Face); (2) run #1005 by hand and fix; (3) Android input method; (4) the heavier
  Whisper second look and Qwen partial words on a graphics card are not built.

## Faults, traps
- Streaming words only work where `libcommonty_listen` is found (the app wrapper has it from 970) and only for English and Chinese; other
  languages must be pinned in Settings. Recorder asks Qwen once a second instead where a pass is under 1.1 s.
- A helper test hung once in about 1,500 runs and was never found; every wait in that path is bounded and prints a state dump if it recurs.
- The app check will build ONNX Runtime from source on a cold cache (about an hour).
- Test downloads once raced on one temp file name (fixed); `87105074c` does not exist in this repository.

## Waits for David or a second look
The always-on-top window; hosting and licence sign-off of the 8-bit files (training-data licence unchecked); whether Dictation's 617 MB
fp32 default should switch before hosting; hand merge of 1005.
