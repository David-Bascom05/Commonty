# Handoff: Movies player (captions, jumps, controls)

## Purpose and the user's wishes
A member tried the Movies player on Linux and said: it works well, but lacks the polish of YouTube/Netflix; captions (CC) do not show; the film's name sat in the middle of the top bar (remove); start is quick; jumps are quick but not instant.
Asked for, in order: (1) captions fixed, as a small PR of its own, proven in the real window; (2) title removed from the bar; (3) jumps feel instant (goals: 100 ms inside what is loaded, 300 ms elsewhere; bar moves at once); (4) polish against YouTube/Netflix using the kit's parts only, no new library, no explaining text; two mockups were sent before building.
Rules: author David Bascom, no attribution lines, gitleaks before each push, no GitHub runs/queue label from here, red test first, never loosen budgets or re-run to green.

## Branches / PRs (land in this order)
| # | branch | head | base | state |
|---|---|---|---|---|
| 1029 | movies-captions-m | 5bd34d57d | main | ready (replaces 753) |
| 1038 | movies-jumps-m | e8cccbc51 | movies-captions-m | ready (replaces 857) |
| - | movies-controls-wip | 304eafd61 | movies-jumps-m | WIP, no PR |
Closed: 666 (in main), 753, 755 (top bar change is already in main), 857.

## Done and tested
- 1029: compressed (zlib/header-stripped) Matroska text tracks were read as noise: cause proven with a real mkvmerge file. Unreadable tracks (bzip2, lzo, encrypted) listed as unreadable; failed reads say so; subtitle text kept on the device; more sidecar names/encodings (.ass, UTF-16, windows-1252); "hi" is the hearing-impaired flag only after a language. Tests: movies core/store unit tests, api check (`python3 .github/api.py --check`), `.github/tests/*.py`, clippy, walk steps PlayerCaptions* in the real window under Xvfb.
- 1038: pointer resting 0.4 s on the time bar asks for the conversion ahead (one at a time, 1.5 s apart, released on error/cast/close/next/lock); failed prepared stream falls back to asking normally. Walk steps PlayerJumpTimes and PlayerPrepared*. Numbers are in the PR text.
- Not tested: full-screen caption placement (Xvfb has no window manager), MP4 mov_text (said unreadable), burned-in picture subtitles, a phone/touch drag, a GPU machine, macOS/Windows, the full CI walk.

## Unfinished
- movies-controls-wip (one WIP commit, builds): icon-only buttons, keys (space/k/j/l/arrows/f/m/c/0-9/,/./<,>), +/-10 mark, hover time on the bar, speed menu, caption background style, wheel volume, spinner after 500 ms. Walk steps added: PlayerIconButtons, PlayerKeys, PlayerHoverTime, PlayerSkipMark, PlayerWheelVolume, PlayerSpeedMenu, PlayerCaptionStyle all passed earlier; PlayerSpinnerLate was fixed but NOT re-run. After resolving a merge with main the build and `node --check` pass; the walk was not re-run on this head.
- Next: run the movies walk steps on that head, fix PlayerSpinnerLate if red, use the kit's new parts (menu, icon button, slider) where they exist, then docs (list of YouTube/Netflix gaps in docs/design/movies.md) and a PR on main (or on 1038 if still open).
- Not built: preview picture over the bar (needs a backend frame action), chapter ticks, skip intro, next episode (need data), double click for full screen check.

## Traps and commands
- Build: `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only cargo build -p commonty-app`; needs libasound2-dev, WebKitGTK dev packages, mkvtoolnix for making test films. Walk: `app/check-native-ui.sh` (Xvfb); useful env WALK_SECTIONS=movies, WALK_UNTIL=<step>, WALK_RTT_MS, WALK_LIMIT.
- The walk sets WEBKIT_DISABLE_DMABUF_RENDERER=1; the walk window then hangs at far seeks now and then (known, see docs/design/app.md). A software-composited window gives slower numbers (150-250 ms near jumps) than the walk's.
- Step MoviesSeek read 101-105 ms against its 100 ms budget in some runs here (not touched by this work).
- Tried and not kept: keeping the played ranges after a jump (stalls, fragmented ranges); documented in docs/design/movies.md.
- Two app-movies e2e tests fail in a bare VM with or without these changes (no TPM/keyring).

## Waits for David / second look
- miniz_oxide 0.9 is a new direct dependency of the movies core crate (already in Cargo.lock; Cargo.nix updated): confirm.
- Cold far jump over a 120 ms relay measures 876 ms (goal 300): two round trips plus ffmpeg start; accepted or to be worked on?
- Captions in real full screen need a look on a machine with a window manager.
