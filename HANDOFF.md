# Handoff: web hosting (sites)

**For:** a repository becomes a static website; each push that builds goes live. The user wants it "as good as Vercel". Design: `docs/design/compute.md` (leave that page alone) and `docs/design/sites.md` (on the branches).

**The user's decisions:** boxes answer visitors, no Cloudflare hosting. The way in may be Cloudflare Tunnel: one wildcard name, one rule, no video or large files. $0. "My hardware only" holds for visitors too. Abuse controls come before any site is live. New screens go straight into the app, no drafts. Ask first about data loss, new libraries, money or accounts, deploys. Nothing is deployed; no DNS, Worker or account was touched.

## Branches, in landing order (each from 2 on is built on the one before)

| # | Branch | Head | State |
| --- | --- | --- | --- |
| 1 | `claude/buckets-own-port`, PR #783, base main | `fd73773f` | ready |
| 2 | `claude/commonty-web-hosting-48wu2q`, PR #881, base main | `a056fdfd` | draft by order until #783 is in, then its CI run; no work left |
| 3 | `claude/sites-members-previews` | `29eeb848` | done, no PR |
| 4 | `claude/sites-suspend` (admins suspend a site) | `1ff5e5ae` | done, no PR; second look |
| 5 | `claude/sites-take-out` (a box that changes a site is taken out) | `e58af3eb` | no app build or walk yet; second look |
| 6 | `claude/sites-box-checks` (boxes check sites) | `c36d2bac` | as 5 |
| 7 | `claude/sites-build-log` (log on the Site tab) | `8bef51c7` | no app build or walk yet |
| 8 | `claude/sites-secrets` | `16777b5b` | WIP |
| - | `claude/abuse-address`, from main | `26edca43` | done, no PR, not deployed; second look (a live Worker's code) |
| - | `claude/report-page`, from main | `529c363e` | WIP; publish only once 4 is in, sites are live and abuse@ receives mail |

## Tested

- 2 to 4: crate tests, small Nix checks, `.github/tests`; the app build and full walk of 4 (it holds 2 and 3) passed, 683 screens. An earlier run of that walk froze once at `PlayerScrub` (Movies); the repeat, same code, passed. Cause unknown.
- 5 and 6: crate tests, and the 168 device tests on 6. 7: crate tests, the Site page test (`git-site`), scripts.
- `abuse-address`: 43 mail Worker tests.
- Not tested: VM tests with KVM (`sites-whole`, `tests/sites/speed.nix`), anything on a real box, `storage-config` and `buckets-config` on 6.

## Where it stopped: secrets for a site (8)

Written: a value for `production` and one for `preview`, sealed like CI's secrets; `site.yml` gets only the name, by a commit; the live value goes only to the live branch's runs; values are masked in logs in common encodings, and a build that writes one into its files is not deployed. Site tab, `commonty site secret-set` and `secret-delete`, and docs too. It compiles with its tests; **none of its Rust or page tests has been run**. Next: run them, fix, add a step to the app's walk, app build and walk.

After it, ordered but not begun: **cron**. `due_schedules` (`core/git/remote/src/dispatch.rs`) has no caller outside tests, so no cron line runs today. Idea: call it from the device's regular pass, first for `site.yml` only; keep the last tick in private storage so two devices do not both build; let `built_for_site` (`app/git/src/ci.rs`) take `schedule`.

Not built: the tunnel's route, taking a lying box off the tunnel, withdrawal order, the check on a pull request, automatic scanning, own domains, a list of all sites; then servers, databases, scaling, analytics.

## Commands and traps

- Crates: `cargo test -p commonty-sites -p commonty-ci-workflow -p commonty-git -p commonty-git-testing -p commonty-git-box -p commonty-app-git -p commonty-agent`. They need the tpm2-tss and systemd headers.
- Page: `nix build .#checks.x86_64-linux.git-site`. Scripts: `python3 -B .github/tests/test_*.py`, one by one. After a public API change: `python3 .github/api.py`.
- `commonty-app` builds only through Nix (30 minutes and more), then the walk (about 30). The walk measures speed: run nothing beside it. Nix sees only files git knows.
- In `core/git/testing/tests/site.rs` open a new client after each call to the agent: only the last opening may write.
- Device tests need `ssh-keygen` and the built `commonty` command on PATH.

## Waiting for David or a second look

- Second looks: 4 (storage service, admins' keys), 5 (the boxes' front door), 6 (a new signed note), `abuse-address`; #881 names its own.
- Who gets abuse@ mail: one person or all admins. `ABUSE_TO` in the mail Worker takes either; unset, mail bounces.
- Before any site is live: the sites' domain on the Public Suffix List (cookies); a DNS record and tunnel of their own for "My hardware only" sites. Both recommended.
- Own domains: 100 included, then $0.10 a month each.
- One private point, told to the coordinator.
