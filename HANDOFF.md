# Handoff: Uptime (service status)

**What it is for.** A public page at `commonty.org/status` and a Status page in the app saying whether each service works. Design: `docs/design/uptime.md` (on the PR's branch).

**The user's decisions.** Never show boxes, or anything telling how many homes there are. Not an app: it sits in the menu under the person's picture. Status is a service like any other: the control plane places three instances on three boxes (different homes if that can be told, not required), moves one that loses its box, takes the reports and decides. Full history is kept. Typed states and errors. No Cloudflare status service, no second copy with its own key. Admins see box health in the app. Keep it small.

## Branches and PRs
| PR | Head | Base | State |
|---|---|---|---|
| #622 | `uptime-control` 53902b88 | `main` | draft: finished and tested, but now conflicts with main |
| #436 | `uptime` 817d295b | `main` | closed, replaced by #622 |

Only #622 is to land. It was held on purpose: it changes the box release and live services, so it goes in right after the box release that was being tested without it. Going live needs the user's yes.

**Next step.** When the coordinator says so: rebase the one commit onto main, once. At 201 commits behind, conflicts were in `app/web/app.js`, `app/web/kit/header.js` (the menu: keep both sides) and `tests/default.nix` (keep both). Then regenerate `Cargo.nix` and `api.txt`, run the checks, mark ready.

**Rollout order.** 1. users, mail and storage Workers. 2. controller (`core/control/worker/deploy.sh` adds bindings to those three; the upload should be refused if they are not there). 3. box release.

## Tested, on 53902b88 or one commit before it
- Checks: app, worker, repository rules, control, control-worker, scripts, cargo-nix, accounts, accounts-worker, mail, docs-links, storage-config. A dry run of the sign-in, mail and network question against local Workers behaved as intended (table in #622).
- The app walk held all steps but one: `ProjectsStatusPainted` (paint under 50 ms), a screen #622 does not touch. Unexplained. Earlier heads also failed other timing steps here, none on Status screens; main walked clean once on the same machine.
- **Not tested:** the deploy script and Cloudflare's refusal; a box release reporting to the new controller; anything on real boxes or Android.

## Traps and commands
- `nix --extra-experimental-features 'nix-command flakes' build -L .#checks.x86_64-linux.<name>`; the app check takes over an hour, run it alone.
- Repository rules: `env -u GH_TOKEN -u GITHUB_TOKEN nix develop -c python3 -B -m unittest discover -s .github/tests -p 'test_*.py'` (one test refuses to run where a token is set).
- After API or dependency changes: `python3 .github/api.py`, `nix run .#cargo-nix`.
- Mail tests refuse to store on a disk over 90% full: `export TMPDIR=/dev/shm` in `app/package.nix` `preCheck`, not committed.
- One storage test (`a_contained_ffmpeg_has_tcp_streams...`) needs IPv6.
- Screens may add nothing the kit has (`test_web`); a class `.st` once restyled Git's icons.

## Open for a decision or a second look
- #622 needs a second look (live services, box release).
- Time nobody checked shows as "Not checked" and is left out of the percentage. An earlier wish was to count a missing check as downtime; confirm which the user wants.
- Gaps left: the admin box list and the late hand-in have not been seen on real boxes.
- A review of #612, #713, #641, #647 and #667 was asked for once and never done.
