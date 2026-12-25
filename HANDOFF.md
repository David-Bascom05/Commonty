# Handoff: Monty W4, docs knowledge

## What it is for
Monty (docs/design/monty.md, "Docs knowledge", Build plan W4) answers questions about Commonty itself from
Commonty's own help pages, on the device, with sources, and says "I don't know" instead of guessing. David's
decisions that touch it: everything on the device, nothing synced or sent; fast; answers cite page, section and
version; a docs page is also a place ("Help: Devices"); docs text is data, never instructions.

## Branches and PRs (land in this order)
1. #379 `monty-w4`, base main: **merged**. The crate `core/monty/docs` (`commonty-monty-docs`): help pages
   (`docs/guide/*.md`, or any page with `help: true`), bundle (hash-checked), chunker, BM25 plus embedding
   index behind an `Embedder` trait, `docs.search`, cited passages, evaluation cases.
2. #398 `monty-w4-help` (head 693c0e7b), base `monty-w4`: **ready**, not merged. `help.rs` (Help manifest: a place
   per page, read-only `help.search` action mapped to request `docs.search`) and `answer.rs` (answer plan,
   citation check). Contains a temporary merge of W2; rebase onto main and drop it (W2 #378 is merged).
3. #399 `monty-w4-cov` (head 13cde688), base `monty-w4-help`: **ready**. `coverage.rs` (routines and required
   places documented, no stale `covers:`/`routine:` claims), `ask.rs` (question to outcome through a
   `Generate` trait), `hand_task`/`finish` citation rules, `docs/guide` evaluation.
4. #431 `monty-w4-w1` (head b7a069e1), base `monty-w4-cov`: **draft**. `w1.rs`, the adapter from W1's
   `commonty_monty::backend::Generate` to `ask::Generate`; contains a temporary merge of W1 (#377 is merged).
Rebase 2 to 4 onto main in that order, dropping the "Merge origin/monty-w1/w2 (temporary)" commits; regenerate
`Cargo.nix` and `core/monty/docs/api.txt`; they will conflict in `Cargo.toml`, `tests/default.nix` and
`Cargo.nix` (adjacent added lines; keep both sides).

## Done and tested
`cargo test -p commonty-monty-docs` and `cargo clippy -p commonty-monty-docs --all-targets` pass on each
branch (about 45 tests: chunking, bundle tamper checks, index reuse, fallbacks, escaping, retrieval gate at
1.0 with a stand-in embedder, contract kit on the Help manifest, scripted answers). Not tested: the nix
derivation `monty-docs` (not built in the cloud), anything with a real embedding model, the app.

## Unfinished (where I stopped, next steps)
- Rebase the three open PRs as above and run the same cargo commands.
- The bundle build step (`commonty-monty-docs-bundle <docs> <version> <out>`) exists but nothing runs it in
  the app build or ships the output.
- Add `docs.search` to agent.md's request list (the three places it names); `help::requests()` adds it for
  tests only.
- Wire the real embedder (runtime `Embed` job) behind `Embedder`; tune `min_cosine` and `min_coverage` on it
  using the `semantic: true` cases in `core/monty/docs/tests/eval/*.json` (laptop run).
- Run `coverage::check` over the real registry once every service manifest exists; add `covers:` headers to
  guide pages as routines and settings pages appear. The guide has only install and join pages today.

## Traps
- Page ids must be lower-case words joined by `-` (they become `help.<id>`); a page named `docs` is refused.
- Anchors must match `workers/site/build.mjs` `slug` (ASCII only); `{{placeholders}}` in guide pages read as
  `<name>`.
- `min_cosine` 0.5 in the tests is for the hash stand-in only. The stand-in cannot do synonyms, hence the
  `semantic` cases.
- Rebasing the stacked branches by `--onto` over the temporary merge commits goes wrong; recreate them by
  cherry-picking the W4 commits instead.

## Waits for David or a second look
Whether `docs.search` joins agent.md's list as a request; the real-model thresholds after the laptop run.
