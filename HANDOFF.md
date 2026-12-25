# PDF editor: handoff

**For:** changing PDFs in Commonty's shared viewer (Files): pages, marks, forms, signing, redaction, retyping text, then pictures, scans, passwords, smaller files. About 60% done.

**The user's wishes:** no more drafts or mock-ups: build it into the app in small PRs, the user looks there. The original is never damaged: a save is read back first, goes through storage, and keeps the version before. A PDF is hostile: safe Rust, limits, no scripts, no network. No new library, font or model without asking. No other PDF library and no second parser; `core/pdf` has its own owner: build on it, do not change it. Kit parts only; a Save button is never the way out. Redaction makes a new file and says why. Signing says that it shows whether the PDF changed, not who signed. Text recognition waits. No attribution lines, no `queue` label, no force push, gitleaks before each push.

## Branches and PRs, in landing order
Branches are `claude/commonty-pdf-2-<name>-xaxpvj`; each is based on the one above, the first on `pdf-fixes-stack` (#1007).

| PR | name | head | state |
|---|---|---|---|
| #1053 | editor (safe saving) | `235391160` | ready |
| #1054 | pages | `52382deae` | ready; its save fix was sent for a second look |
| #1055 | highlight | `5be7368c1` | ready |
| #1056 | note | `73c88c284` | ready |
| #1057 | draw-marks | `e722359dd` | ready |
| #1058 | text | `0d87aa314` | ready |
| #1069 | forms | `acf638f91` | ready; "Not saved" after a good save is fixed here |
| #1072 | sign (drawn signature) | `01485a02a` | ready |
| #1077 | key (signing) | `cfff18072` | **draft**: changes asked for, not made |
| #1059 | `claude/commonty-pdf-guide-xaxpvj`, base main | `ff6101a68` | ready, lands last; holds the stack up to #1058 |
| none | key-wip | on #1077 | WIP: `core/pdf/edit/tests/signed.rs`; 5 of its 6 tests fail on purpose |
| none | redact | on #1077 | WIP: compiles; `redact.rs` is not built in |
| none | try-wip | on #1077 | WIP: browser checks, see its README |

Replaced and closed: #882, #908, #926, #1047, #1049, #1050.

## Tested
Core, shell and storage tests, clippy, `.github/tests` and gitleaks on the ready stack; Chromium suites; by hand `qpdf --check`, `pdfsig`, `openssl`. The app's walk (shell and Files) passed on #1072 and #1077 before the last fix in `fill.js`. Not run: that walk since, a walk of #1054 to #1058 since the save fix, the walk's other sections, GitHub's checks.

## Next steps
1. **Signing (#1077).** The list is at the top of its PR. In `core/pdf/edit/src/sign.rs`: make the key inside `sign` (`ring`'s `SystemRandom`) and drop `devkey::derived` and the PIN; return `{ list, more }` from `signatures`, reading the last 20; refuse over 1 MB, or a number over 64 bytes; compare the digest first, then whether `ring` can check it (PSS with salt as long as the hash; RSA 2048 to 8192 bits, odd exponent from 3), else `Unknown`. In `app/tauri/src/pdf.rs`: take the viewer out of memory, keep a `Cancel` there that stops when dropped (a lock drops it), add a "stop" action. In `commands.rs`: `sync_soon` after "sign" too. Then `sign.js`, `walk_pdf.rs`, `docs/design/pdf-edit.md`. The change of `signatures` needs one line in `signed.rs`, marked there.
2. **Redaction.** `cut.rs` (lines, pictures' places) is tested. `redact.rs` was never compiled; its first lines name what is missing. The design is in `docs/design/pdf-edit.md` on that branch. Needed: a test that searches raw and decoded bytes for the removed words (page, hidden text, notes, form values, metadata, earlier versions), then shell, screen (`redact.js`), walk. `Cargo.nix` must be made anew (`nix run .#cargo-nix`), as the crate now uses `image`.
3. Retyping text with the file's own font. 4. Last: #1059's guide up to forms, signing, redaction.

Small, open: say so when replaced words stay in a signed file's older part (`finish` in `marks.rs`); once Files shows a name other than the stored one (#1060, #1062), `put` in `pdf.rs` needs the stored one.

## Commands and traps
- `cargo test -p commonty-pdf-edit`; `-p commonty-shared-pdf`; `-p commonty-app pdf`; clippy on the same; `python3 .github/api.py --check` (without it: rewrites `api.txt`); `.github/tests` with `GITHUB_TOKEN` and `GH_TOKEN` unset.
- A fix goes on the PR it belongs to, as a new commit, then is merged up through every branch above.
- Object numbers can change when a file is written anew: read fields and marks again after each save.
- The window's web view and Chromium differ: try drawing in the walk too.

## Waiting
For David: the Liberation fonts (OFL, about 0.7 MB), without which text on a page has only Western European letters; text recognition. For a second look: #1054's save fix, then #1077 once changed.
