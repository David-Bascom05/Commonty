# Handoff: Commonty Git CI gaps, and faster CI for this repository

State: the main work is in main. Two draft PRs are left, neither urgent.

## Purpose and the owner's wishes
- Close the gaps in Commonty Git's own CI (docs/design/ci.md); then make this repository's CI faster.
- Rules: boxes are untrusted; private CI runs only on the owner's own hardware; no secret in the clear on a box that is not the owner's; releases never read a cache others can write; no new third-party library without the owner; do not move this repository's code to Commonty Git yet.
- A run fails as soon as a job that counts fails; the queue stops by default. Fast tests; a flaky test is a bug.
- Normal pace: one finished feature = one small PR to main with its tests, merged when green.

## Branches and PRs
| PR | branch | head | base | state |
|---|---|---|---|---|
| #450, #487, #492 | git-ci-gaps, -2, -3 | | | in main |
| #576 #577 #596 #598 #607 #608 #609 #620 #623 | various | | | in main |
| #605 daily remake of prebuilt VM test parts | ci-inputs-make | 072bf602b | main | draft, a proposal |
| #656 users service split, fewer VM rebuilds | ci-accounts-wire | 8a48c46bb | batch-fixes-6 | draft, conflicts with main |
| #613 #642 #687 | | | | closed, replaced by #746 |
| #618 plan: fewer VM jobs | ci-vm-plan | 0e439e38a | | closed; a plan only |

Nothing has to land in any order.

## Tested
- #605 on main: 186 `.github` tests (1 skipped), actionlint, gitleaks. The workflow itself has never run.
- #656: tested only on its old base; no VM tests or proofs; nothing on main.

## Unfinished and next step
- #605: waits for the owner's yes to a daily workflow (it leaves artifacts; publishing stays a person's step). No image pin (`stored.json`) is in main, so it would remake the image daily: publish and pin one first (`core/ci/images/ubuntu-full/stored.sh make`, needs KVM).
- #656: recommended to close. About 150 files, only to save CI time, and main has since reorganised those crates. Its second commit does nothing without the first.
- Commonty Git: a job that needs a secret, an OIDC token or an environment still waits in the queue (ci.md). One shared cache: not decided.
- `ci-vm-windows` once ended with no result (the guest shut itself down and wrote nothing); cause never found. Extra diagnostics for it are in #642 (branch ci-windows-result), not in main.

## Traps
- The `.github` tests need `GH_TOKEN` and `GITHUB_TOKEN` unset, or `test_vm_plan` stops.
- VM tests need KVM; in a container without it they cannot run.
- Every job that checks the code out needs the `No live service` step right after it.
- Evaluating all VM tests takes much memory: one evaluation per test (about 7 GiB at most).

## Commands
    env -u GH_TOKEN -u GITHUB_TOKEN python3 -B -m unittest discover -s .github/tests -p 'test_*.py'
    python3 -B -m unittest discover -s .github/release -p 'test_*.py'
    bash tests/ci/plan-repository.sh
    nix run --inputs-from . nixpkgs#actionlint -- -shellcheck= .github/workflows/*.yml
    nix run --inputs-from . nixpkgs#gitleaks -- git --config .gitleaks.toml --log-opts=origin/main..HEAD .

## Waits for a decision
#605 (yes or no); #656 (close or redo); the shared cache.
