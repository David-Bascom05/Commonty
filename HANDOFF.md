# Handoff: the new Music (screens and what is behind them)

**For:** Music opens as a music service, not an uploader. Design: `docs/design/music.md`. Code: `app/web/screens/music`, `app/music`, `core/music`.

**The user's wishes:** Home full of covers to play, never an "add songs" page; where a song is from only a small note; a play button left of every song; music starts at once (under 1 s streaming, jumps too); the pause button does not flicker under the pointer; the queue closes on a press beside it; `+` makes a playlist or folder, own files to the side; search suggests while typing, with covers, typos forgiven; Music's own settings, reached as in the other apps; full window width; keyboard (space, arrows, media keys only inside the app). No draft pages: he looks in the app. Official interfaces only, no sign-ups. Asked first: possible data loss, a new library/font/model, money, an outside account or terms, deploying, a new top-level folder.

## Branches, in landing order (all unmerged, no labels)
| PR | Branch `claude/commonty-music-…` | Base | Head | State |
|---|---|---|---|---|
| #872 | `music-faults` (another session's, full name) | main | 1787d214e | ready, lands first |
| #870 | screens-wejp5m | main | d22fb444d | ready |
| #922 | search | screens-wejp5m | 9cacdf31c | ready |
| #939 | playlists | search | f6462e0e5 | ready |
| #940 | filenames | playlists | bac769b6e | ready |
| #949 | phone | filenames | eb874a08e | ready |
| #950 | saved | phone | 493bf91c2 | ready |
| #954 | focus | saved | c05a26330 | ready, top of the stack |
| none | instant | focus | 11162311e | WIP |
| none | older-app | old top 842db6616 | 2256bc825 | test only, not to land as it is |

The stack holds #872's head and main up to 02e6765c9 (with #906). It still merged cleanly with main at 499a8ddc4; that result is not tested.

## Done and tested
- At c05a26330: full walk 115 screens, no errors. Every level: Music's tests, clippy `--all-targets` for `commonty-app-music` and `commonty-music-store`, look check. gitleaks clean.
- Release 0.14 leaves `music/p/folders` and `music/p/saved` as they are (`older-app` branch, README beside the test). Run on 842db6616; stored shapes have not changed since. 0.14 has no Music app; its Files lists both files.
- Not tested: CI on any of these, a real phone, real speakers. The security read covered only an early #870.

## The user's points
- There already: covers and Home, small source note (#870); play buttons, pause without flicker, panels closing (#872, kept in #870); search (#922); `+` and "Add music" (#939).
- Half: settings are a tab of Commonty's Settings, opened from Music's sidebar. Full width was not checked again.
- Missing: the keyboard (no space, arrow or media keys), and the speed below.

## Unfinished: `instant`
Measured through the player against the Internet Archive on the stack, four records: press to sound 1.8 to 2.2 s, a jump 0.9 to 67 s. Cause: a redirect and two connections before the first byte; an accurate MP3 seek reads the whole file up to the target. The branch asks the server named in the item's metadata first (the public address if it fails), reads 64 KB parts, keeps a file's first two parts, skips the ID3 tag, and jumps by the MP3's own table (`RangeSource::far`). Unit tests pass and it compiles.
1. **Not proven faster.** The live test printed no result in two runs (stopped after 100 s and 75 s). Cause unknown: find it first. `cargo test -p commonty-app-music --lib live_press -- --ignored --nocapture`
2. The app action `catalogueWarm` exists, but the screen does not call it (meant: pointer over a cover or row, press down, record page opened).
3. No clippy, page tests or walk on this branch yet. Then a PR on #954.

Next after it: keys in `music.js`; Music's settings as its own page, as `passwordsSettings` does. Later: radio (player cannot take endless streams), free records' songs in playlists.

## Traps
- Walk: build `commonty-app`, run it in a hidden display with `WALK_SECTIONS=music` (about 5 min). The kit's menu closes when the walk resizes the window.
- `api.txt`: regenerate with `python3 -B .github/api.py`. Look check: `python3 -B .github/tests/test_web.py`; its counts only go down.
- #1045 (another session) also changes `app/music/src/music.rs`.
- Songs added before #940 stay "Untitled": their file name was never stored.

## Waits for David
- More sources: Audius (its terms) or Apple Music (99 USD a year). Now about 10,500 free records, mostly niche.
- Is Music free for everyone? If so, noncommercial records could be played too; they are left out now.
