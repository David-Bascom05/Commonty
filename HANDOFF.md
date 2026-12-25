# Handoff: the PDF library and viewer

**What it is for.** Commonty shows PDFs with its own code, no outside PDF library (David: "make our own pdf viewer"). The Rust crate
`core/pdf` (safe Rust, hostile-input limits, no scripts or network) parses and draws pages with its own rasteriser; `app/shared/pdf`
holds open PDFs for the window and draws tiles on a stoppable thread; `app/web/shared/pdf` is the window half (`mountPdf`). Files,
Mail attachments and a page's files open it. A second agent builds a PDF editor on the crate, so objects are kept as read (spans,
revisions). Allowed crates: flate2, weezl, image, png, ttf-parser, sha2 (dev). Fonts: Tinos (Times stand-in), Public Sans. Anything
else new goes to David first. Design: `docs/design/pdf.md`. Rules from the user: no attribution lines, gitleaks before each push,
author David Bascom, no force pushes, no `git add -A` (a pip download once put wheels into a commit).

**Branches and PRs, in the order they land**
1. #1006 `pdf-viewer-2` head `ce2ead90a`, base main: ready. One commit, the whole viewer, plus the lander's `in_one_sitting` fix.
2. #1007 `pdf-fixes-stack` head `1a1cd7faa`, base `pdf-viewer-2`: ready. Ten small drawing fixes, one commit each (TrueType Mac cmap,
   colour spaces, bold/slanted stand-in, text modes 4-7, CFF FontMatrix, annotations, ExtGState dash/cap, eight blend modes, page time
   limit in `render_page`, comparison tools). Replaces old #775 and #984-#997 (closed; their branches still hold wheels, do not reuse).
3. #571 `pages-look`: draft, not mine to finish: the Pages session owns it.
Lander groups `together-6`, `together-6b` contain the old wheel merge: the lander's to clean.

**Done and tested.** 104 PDF tests (`cargo test -p commonty-pdf -p commonty-shared-pdf`), clippy `-D warnings`, `python3 .github/api.py --check`,
`python3 -m unittest discover -s .github/tests` (one error, `test_vm_plan`, is on plain main too), gitleaks. Every fix had a test red first.
Drawing check: `core/pdf/tools/run.sh <folder of PDFs>` draws against poppler's pdftoppm (reference only): 64/87 pages right before the
fixes, 79/87 after (corpus recipe in `docs/internal/pdf-corpus.md`; none of its files is committed).
**Not tested:** `app/tauri` and `app/device` do not compile in the sandbox (no GTK/TPM): `open_pdf`, `open_mail_pdf`, `pdf`, the `pdf:`
scheme (checked only by the lander's runs), the Files/Mail window code (headless Chromium smoke only), and the walk.

**Unfinished, next steps** (nothing half-done in the tree). (a) IRS form comb dividers should be dotted, ours are solid: look at the
widget appearance streams' dash. (b) Arabic shaping (pdf.js ThuluthFeatures). (c) Pages file blocks from a shared space show a card.
(d) JBIG2, JPEG 2000, CCITT, AES-256 (needs SHA-384/512), forms, isolated/knockout groups, mesh shadings. (e) Encrypting new objects for
the editor: a public `encrypt(num, gen, bytes)` using the same per-object key as `crypt.rs`.

**Faults and traps.** `Document::size()` saturates at object number 4294967295. Soft masks fold into the clip (a later `W` is lost at
`/SMask /None`). Tiling patterns draw fills only. Type 3 glyphs ignore d1 colour limits. Any new `catch(() => {})` in `app/web` needs
a reason comment (a repo check). A command must run inside `device.in_one_sitting` (a repo test). `cargo-nix` is at
`/nix/var/nix/profiles/default/bin` (`nix run .#cargo-nix` after dependency or feature changes).

**Waits for David.** (1) CMYK JPEG is drawn wrong (the `image` crate does not give Adobe-inverted raw CMYK): needs `zune-jpeg` as a
direct dependency. (2) A mono stand-in font for Courier (and a serif choice beyond Tinos). (3) A second look at the new `app/tauri` commands
and the capability/isolation lists.
