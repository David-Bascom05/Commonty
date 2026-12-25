# Handoff: Music (library, player, Archive, podcasts, radio)

## What this is for
Music in Commonty: a library of the person's own songs (sealed in their account), a player, playlists, stars, the Internet Archive, podcasts, other Subsonic servers, radio. David's wishes: the first page should show things to play (the Archive, podcasts), not one big "Add songs" button; the + menu should be about playlists, not eight ways to upload; no filler text; kit parts; every action shows at once and never waits for a sync or the network; look-ups of covers and lyrics are off until the person says yes; a person's own files in a folder called `music` are never touched by the app.

## Branches and PRs (landing order)
| PR | head | base | state |
|---|---|---|---|
| #872 `music-faults` | 1787d214e | main | ready, open. Pause button under the pointer, play/pause in a row's number place, Queue/Lyrics close (button, outside, Esc), press shows at once, faster Archive start, Archive covers. Needs a test run on its own head (CI went red once on clippy; mended). Lands first. |
| #356 `music-design` | 170a538da | batch-fixes-7 | open, not draft; its base is the old batch 7 and conflicts with main are likely: rebase or merge main first. Library state, look-ups off until chosen, a person's own library takes a change however old the view, exact-shape names (a person's own `music/...` files are never read, listed, changed or freed), remove with Undo, playlists by hand, stars, volume, skip/gear icons. |
| #582 `music-radio` | bd48a3576 | music-design | draft; Radio and Listening on top of #356. Lands after #356. |
| #906 `refresh-never-holds` | 5eb49c2ed | main | merged. Movies/Music refresh never holds the library. |

## Done and tested
- Rust: `cargo test -p commonty-app-music -p commonty-music-store -p commonty-music-core -p commonty-music-play` (all pass at each head); clippy `cargo clippy -p commonty-app-music --all-targets --no-deps -- -D warnings` clean on #872 (without `--no-deps` an unrelated lint in the storage crate stops it locally).
- Real window: the Music walk, `cargo build -p commonty-app` then `WALK_SECTIONS=music xvfb-run -a target/debug/commonty-app --walk` (steps in `app/tauri/src/walk.rs`, made-up library in `walk_music.rs`); no failing steps on #872, #356, #582.
- Python: `.github/tests/test_web.py` (look rule), `test_layers.py` (apps keep nothing past a lock: use the sitting's memory and the device's `behind`), `test_api.py`; run `python3 .github/api.py` after public API changes.
- Older stores (written by commits ff7fcb581 and b5e6fb3dc) open unchanged: fixtures in `core/music/store/tests/fixtures`, test `what_the_earlier_code_wrote_opens_unchanged` (on #356 only).
- Archive start time, measured behind a proxy: press to first bytes 6.2 s before, 2.3 s cold after, microseconds when asked ahead (hover/next file). Live test: `cargo test -p commonty-app-music --lib live_archive -- --ignored --nocapture`.

## Not tested
First sound on a real sound device; the 1 s goal on a normal line; real pointer hover (the walk checks the CSS rule and focus); Music on a phone; casting with the new bar and volume (volume is disabled while casting).

## Not done
- Core saves for the library state and server login, and Subsonic keys as limited keys with a Music service (the next planned PR on #356).
- Sound path measurement (GStreamer vs the current output): not started.
- Media keys (stacked on #582).
- Extras 2 to 5: wait for David's own words.
- The first page (Archive and podcasts as real entries, offline-safe), the lyrics' late answer and the saved queue belong to other sessions.
- No Trash screen: Undo (about 12 s) is the only way back from the app.
- #872 does not queue the next Archive file in the player; a finished file goes on to the next by the page.

## Traps
- `own_file` / `hidden_from_files` in `app/core/src/apps.rs` must agree with `core/music/core/src/names.rs`; another PR (#764) moves them into one table (`names::keeper`): keep its version if it lands first.
- Ids are lowercase hex (32 for tracks, playlists, Trash marks; 24 art; 32 or 64 content): do not loosen or tighten without the fixtures.
- Disk fills on builds; deleting stale duplicate `target/debug/deps/*.rlib` frees a lot.
- A walk step runs as a global script: wrap `const` in a block.
- Page code may not use `setAttribute`; errors shown with `says(...)`; every dropped error needs a comment on its line.

## Waits for David / a second look
Whether the + menu becomes "New playlist" first (the first-page session); whether Radio stays in #582; a look at #356 after rebasing onto main.
