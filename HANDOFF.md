# Handoff: Photos editor, viewer and map

**For:** the photo viewer (zoom, arrows, details), the editor (rotate, undo, markup, colours) and a faster map. Design: `docs/design/photos.md`.

**The owner's wishes and decisions**
- Zoom the photo itself with a normal pinch or wheel, never the whole app; 100 % is one picture pixel to one screen pixel. "Fit" instead of a percentage while all of it shows.
- Arrows on the photo; details under it, reached by scrolling, with real metadata.
- A way out of the editor that is not Save, Android's back included. Revert undoes everything, stays in the editor and can itself be undone.
- Own colours saved in the account; the eyedropper takes exactly the pixel clicked and copies its HEX.
- Nothing lost silently; the original never changes. Menus rather than pop-ups on pop-ups; phone width too. No drafts or mock-ups to approve: he looks once it is in the app.
- One finished feature is one small PR to main.

## Pull requests, in landing order

All open and ready, none merged. Each is based on the one before; only #802 points at main. When one lands, point the next at main. Never force-push.

| PR | Branch `claude/…` | Head | What |
|---|---|---|---|
| #802 | `photos-rotate` | `3cbd29eee` | Rotate, angle dial, undo, question on leaving |
| #803 | `photos-marks` | `70a66cf4f` | Move, resize, delete marks; saved colours (new account record) |
| #804 | `photos-opacity` | `852721000` | Opacity, in the sealed record `photos/marks/<id>` |
| #805 | `photos-markup` | `147f0b7e6` | Markup toolbar, colour menu, eyedropper |
| #1011 | `photos-draft` | `f96159126` | Unsaved edits outlive a lock (sealed, this device only) |
| #1012 | `photos-apart` | `7b62268ee` | Asks when another device edited the same photo |
| #1013 | `photos-back` | `ac29b67b3` | Android back leaves the editor as the X does |
| #1014 | `photos-zoom` | `aef51dfa5` | A touchpad pinch zooms only the photo; "Fit" |
| #1015 | `photos-details` | `f7de5d547` | Lens, exposure, size, nearest town |
| #800 | `photos-map` | `4907fc6c6` | Faster map; base main, independent, lands after #803 |

Older parts are in main (#771, #801). #876 was replaced by #771. No WIP branch.

## Tested
- Photos walk on #1015, so on the whole stack: 106 screens, no errors.
- Rust tests of `commonty-photos-core`, `-store` and `commonty-app-photos` on #1015; page tests, repository checks and gitleaks on #804 and on #1011 to #1015.
- #804: the library code of 0.13 and 0.14 run over one made-up account; they never open or change the marks' record. That program was a throwaway and is not in the repository.
- The stack merged cleanly with main at `1ee82ccb2`.

**Not tested:** a real touchpad's pinch, Android's back gesture (the Kotlin compiles; its test was not run), an eyedropper click and paste, #800 on today's main. #1011 to #1014 were walked only as part of the whole stack.

## Next steps
1. Land the stack in order.
2. Once #803 is in main, merge main into #800. Conflicts: the lists in `.github/tests/test_checks_run.py` and `.github/tests/test_web.py`; keep both sides. Test and push.
3. Small PR after #803: `colours::read` reads one copy. After two devices save at once, read through `b.update(name, join, |_| Ok(None))` as `marks::read` does; until then the other's colours show only after the next change.
4. Not started: saved edits are not drawn in the viewer or the grid, only in the edited export; Android back from the viewer leaves the app.

## Traps
- `e2e_album::a_photo_from_before_chunk_keys_goes_into_an_album` fails as root. Run the test binary as an ordinary user; it passes.
- The walk's timing steps (photo open, map's first visit under 300 ms, video start) miss when anything else runs. Repeat alone. The map's first visit measured 130 to 443 ms.
- Worktrees that share one `CARGO_TARGET_DIR` can mix up crates: touch the sources, build one at a time, and don't switch a worktree while it builds.
- A new test file goes in `tests/default.nix` and `.github/tests/test_checks_run.py`; after a change to a crate's public items run `python3 .github/api.py`.
- The built-in map names 611 towns; elsewhere the details show coordinates.

## Commands
```
node --test tests/web/photos_editor.test.mjs app/web/shared/photo/look.test.mjs
cargo test -p commonty-photos-core -p commonty-photos-store -p commonty-app-photos
python3 .github/api.py --check; python3 .github/tests/test_web.py; python3 .github/tests/test_checks_run.py
cargo build --profile test -p commonty-app --bins
WALK_SECTIONS=photos xvfb-run -a -s "-screen 0 1600x1000x24" dbus-run-session -- target/debug/commonty-app --walk
```
The walk needs its own `HOME` and XDG folders, and `WALK_VIDEO` and `WALK_VIDEO_HEVC` set to sample videos.

## Waits for the owner or a second look
- Second look at stored data: #803, #804, #1011, #1012.
- The owner: the look of the toolbar and colour menu (#805), once in the app, and the three hardware tries above.
