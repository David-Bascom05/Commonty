# Working on Commonty as an agent

Rules for any AI agent (Claude, Codex or other) changing this repository.
They come from David; follow them unless he says otherwise in the conversation.

## Where to work

- Never edit or switch branches in David's own checkout. Make a worktree:
  `git worktree add /home/david-bascom/data/wt/<task> -b <branch> origin/main`
  (check the path is unused first).
- Put every scratch file, build output and log under `/home/david-bascom/data/wt/`
  or `/home/david-bascom/data/try*`, so it can be cleaned up without asking.
  Delete your worktree and build output when your work has merged.
- Never touch David's installed app (`/home/david-bascom/Applications`), its data
  (`~/.local/share/org.commonty.app`) or the live boxes and Workers unless the
  coordinator asked you to. Run the app only in a hidden display (Xvfb), never on
  David's screen, and never with sound.
- Never type David's PIN or passwords. Use the test account for end-to-end checks
  (docs/internal; its credentials stay in files and are never printed).

## Pull requests

- One PR per feature or complex fix, with its review fixes in it. Don't open a PR
  per step.
- Open it as a draft and keep it a draft until you are ready to merge: the work is
  complete, its tests pass locally, and the security review is clean. CI does not
  run on drafts. Marking it ready starts CI.
- The security review runs on every commit and push and only reports findings,
  which the coordinator relays. About ten quiet minutes after a push means clean.
- Merge with a merge commit, never squash. Rebase onto the newest main first.
- Commits are authored as bascomdavid@gmail.com. No Co-Authored-By, "Generated
  with" or session-link lines in commits or PR descriptions.
- Run gitleaks with the repo's config before every push. Never print secrets.

## Tests and CI

- A flaky test is a bug: root-cause it and make it deterministic. Never re-run a
  failed job to get past it, and never loosen a budget or add retries.
- Never remove or weaken a test.
- Before sending a head: `python3 .github/ready.py`, on a commit with main merged in. It
  checks what your branch touches (door test, lints, Cargo.nix) and the pages' rules, these
  joined with the next tip too; send nothing it calls red.
- The Rust is `rust-toolchain.toml`'s, here and on GitHub. Raise it in a commit of its own.
- Each unit states its promises (its public interface and contract tests);
  changing a promise means its dependents are tested too (docs/design/ci.md).
- Never run `nix flake check` (it exhausts the laptop's memory). Build single
  checks, and run heavy builds through `~/.local/bin/lapcap`.
- Kill processes by exact PID (`~/.local/bin/killtree <pid>`), never by pattern.

## Design

- Building or changing an app, or adding a crate: read docs/design/layers.md
  first (the wall between core and the apps, what an app is given, an example).
- New libraries only for security- or data-loss-critical code, or where
  unavoidable (like Tauri). Ask the coordinator before adding one.
- Architecture changes and anything a user would notice go to David first, as one
  clear question.
- No box, Worker or service is trusted. Cloudflare is treated as untrusted and
  must never store IP addresses or learn which boxes share a home.
- Start a feature with a short threat list in its design doc, and write a test for
  each threat.
- Top-level folders are fixed: core/ app/ os/ workers/ proofs/ tests/ docs/ fleet/.
- Claims on the website and in policies must be true of the code.
