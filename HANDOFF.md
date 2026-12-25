# Handoff: faster VM test builds in CI

**Aim.** VM tests in CI should be quick. The owner's wishes: shipped binaries stay as they are; security, speed and release tests use the shipped build; no budget loosened and no test dropped; anything expensive may be stored if it is the right thing, stored efficiently (publishing is the coordinator's step); a full runner image reaches no box unless its full test passed on that recipe. Now: small PRs to main, one finished feature each.

## Branches and PRs (all prefixed `claude/commonty-ci-fast-vm-899r4b`)

| PR | Branch suffix | Head | Base | State |
|---|---|---|---|---|
| #448 test-only faster build | (none) | merged | | done |
| #485 test relay stand-in | -relay-standin | merged | | done |
| #484 test firmware | -test-firmware | e2ebde4 | | closed, main does it |
| #488 relay: closed socket | -relay-drop | b580e4fea | main | **ready**, needs a second look (deployed Worker) |
| #467 image before crates | -images-first | c054f2cae | main | draft, conflicts with main |
| #649 stored slim root | -stored-root | 30cbdd928 | ci-queue-reuse | draft, stale |
| #653 shared installed box | -fixture | 43628d6d6 | ci-queue-reuse | draft, stale |

Only #488 can land now; none of the others depends on it.

## Tested, and not
- #488: merges clean into main; 85 Worker and socket tests pass on that merge (`node --test *.test.mjs` in `workers/storage`). Not tried on Cloudflare.
- #649, #653: 229 CI script tests, `vm-builds` and `docs-links` passed on the old base. Neither ever ran on GitHub or in a VM.
- #467: passed its CI script tests on its old base only.
- Before-timings are from queue run 51147674101. After-timings were never taken.

## Unfinished, and the next step
- **#649, #653** sit on #613, closed unmerged; main has since redone `vm.yml` and `actions/vm-test`. Do not rebase the whole branch: take only the last commit of each (30cbdd928: root pin and timing in `tests/prebuilt.sh`; 43628d6d6: `tests/fixture.sh` and the idea of one install per run) and redo it on main, if still wanted.
- **#467**: redo f744bc05d on main and check it still helps.
- **Stored layers**: `stored.json` and `prebuilt-root.json` are not published. Agreed: one run on a KVM machine makes both.
  `core/ci/images/ubuntu-full/stored.sh make <dir>` (about 8 GiB memory; an estimated 150 GiB disk, never run through). The root pin needs #649's script: `tests/prebuilt.sh make <dir> ci-vm-ubuntu ci-ubuntu-root`; run only the root upload it prints and commit only `prebuilt-root.json`.

## Traps and commands
- Cloud containers have no KVM: no VM test or image build in a VM runs there.
- A clean text merge can break a composite action: `steps.<id>` of a step that moved away is silently empty.
- On the old base a test forbade `continue-on-error` in VM test jobs.
- Show shipped builds unchanged by comparing derivation paths with main's.
- `python3 -m unittest discover -s .github/tests -p '*.py'`
- `nix build --no-link .#checks.x86_64-linux.vm-builds .#checks.x86_64-linux.docs-links`
- `nix run nixpkgs#gitleaks -- git -c .gitleaks.toml --log-opts=origin/main..HEAD .`

## Waits for a decision or a second look
- #488's second look.
- Whether the stored root and shared box are still worth redoing on the new workflow; measure first.
