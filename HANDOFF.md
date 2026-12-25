# Handoff: Translate, the app and its engine (2026-12-25)

**For:** live translation on the phone, English and Mandarin, everything on the device. **David's wishes and decisions:** a working v1 first, then improve. He tries it in the real app (no separate test app, no debug build on his phone): #606 merged, then the next signed phone release. Speak uses Android's offline voices, off by default. A talk running on screen counts as use; the other lock rules stay. Offered to phones reporting 11 GB of memory or more. No new third-party library and no publishing of model files without him. Designs: `docs/design/translator-app.md`, `translator.md`, `translator-live.md`.

## Branches and PRs
| PR | Branch | Head | Base | State |
| --- | --- | --- | --- | --- |
| #606 | `translate-app` | `540276887` | `main` | draft: conflicts with `main` |
| #414, #429, #453 | `claude/commonty-translator-incremental-kp3k2a*` | | | closed, replaced by #606 (old recogniser) |

`translate-engine` (no PR, `da788dbd5`) is older history with notes; do not merge it. #817 (voice) is another handoff and lands after #606.

## Next step
1. `git merge origin/main` into `translate-app`. At `main` `499a8ddc4` it conflicts in `.github/{app-build.sh,changes.py,units.py,workflows/app.yml,workflows/os.yml}`, `app/tauri/src/commands.rs`, `app/web/app.js`, `app/web/screens/settings/settings.js`. Keep both sides, then `nix run .#cargo-nix`, `python3 .github/api.py`, the tests; mark ready.
2. #983 (open) gives the listener one home, `core/listen`. Once on `main`: delete `core/translate/native/listen.cpp` and `onnxruntime/operators.config` (identical there) and build Android's library from `core/listen/native` with its `exports.map`. The phone's ONNX Runtime recipe and `offline.sh` stay (they differ on purpose).
3. Signed release, model files onto the phone (Choose folder), a try with a real microphone.

## Done and tested (on `540276887`, before the conflict)
Crate tests for app, app-translate, translate, app-core, app-device; CI script tests; clippy; Nix checks `translate` and `translate-kernels-cpu`; the screen walk's translate section (67 screens). The arm64 library linked on an earlier base without LTO (the full release link ran out of memory on a 16 GB machine). The five real files through the app's own service on x86 CPU with synthesised speech: load 12 s, peak 2.3 GB, 369 MB after unload, translation 1.2 to 2.4 s after a sentence ends.
**Not tested:** the Android emulator test (no KVM); microphone, echo canceller, earbuds, voice and GPU on a phone; the in-app download against a real host.

## Waits for David or a second look
- Where the model files are published: `ADDRESS` in `app/translate/src/models.rs` is empty. All are Apache-2.0: ship the licence and notices beside them and say the translator was made 4-bit.
- One private point, told to the coordinator.

## Traps
- #606's first commit adds `cmake` to `app/android.nix`; without it `main`'s Nix Android build fails (Music's codec).
- Desktop builds need ALSA headers. `.github/tests` must run with `GH_TOKEN` unset. Device tests need `ssh-keygen` and `COMMONTY_CLI`; one of them fails only as root.
- Tests in `core/translate` cannot read files outside the crate under Nix.
- The translate library refuses a machine without a GPU; the x86 run used a temporary copy with that check removed.
- A translation file re-made from the publisher's original has the same size but another sha256; the app wants the exact one in `core/translate/pack/pack.json`.
