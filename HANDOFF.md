# Handoff: CI, leaving unchanged VM tests out (2026-12-25)

**State: finished.** All of this work is merged. Nothing is unpushed, unfinished or running.

**What it was for.** David wanted the merge queue's VM tests fast: a test whose derivation is the one at main's head is not built again, and tests should start within seconds. His decisions (2026-12-22): main runs no CI; an admin merge going untested was an allowed blind spot.

**Merged**, in this order: #440 (first skip), #466 (every check runs in some job), #502 (compare with main's head; no nightly, no signed list), #507 (one job per VM test, no planning jobs). Main has moved far since, so read `.github/workflows/vm.yml` there, not this, for how it works now.

**Tested at the time.** `.github/tests`, `.github/release`, `tests/ci/queue.sh`; for #507 also a four-test run on GitHub (three left out, the changed one built). No whole queue run was tried by this session before merging.

**Build and test.** `python3 -B -m unittest discover -s .github/tests -p 'test_*.py'` (with nix, set `VM_PLAN_NEEDS_NIX=1`), the same for `.github/release`, and `bash tests/ci/queue.sh`.

**As of 2026-12-23, worth a look.**
- After #507 the design changed again (parts, passed commits, sixteen at a time): `docs/design/ci.md`, VM tests of this repository, is the current word, and it no longer mentions the blind spot.
- Four tests in `.github/runner` failed on main (they expect the old self-hosted runner).
- Leftover branches, safe to delete: `ci/vm-matrix-show` (holds a deliberate test change, never merge it; deleting it from the session was refused), `ci/440-ready`, `ci/466-ready`.
