# Handoff: buckets, S3 and limited keys

**For:** S3-style buckets in Commonty with limited keys, and our own CI build cache as their first real use. Design: `docs/design/buckets.md`.
**Owner's decisions:** the cache's box and home upload line are the owner's to choose; large spaces wait for an OK; no deploys or live changes; no new libraries; author David Bascom, no attribution lines; no `queue` label.

## In `main` already
Limited keys, S3 on your own computer, public buckets and the box program that serves them, keys that ask before deleting (#451, #452, #489, #706).

## Open, in landing order
| PR / branch | head | base | state |
|---|---|---|---|
| #799 `buckets-tried`: bucket folders in Files | 570059ff3 | `main` | ready |
| #844 `buckets-search`: search over bucket names | 823376ff9 | `buckets-tried` | draft, not built |
| no PR, `buckets-asks-devices`: a key's question on your other devices | 535b36d66 | old `buckets-tried` | WIP |
| #697 `ci-cache`: the build cache | 9a9ed0150 | `main` | draft, waits for a box |
| #838 `buckets-folder-plan`: folder to bucket, plan only | 118b7df30 | `main` | waits for the owner |

## Tested
- #799: buckets, app unit tests, docs-links, no-addresses, repository tests, gitleaks pass. One walk step fails: `ProjectsStatusPainted` (80 ms, limit 50), untouched by it.
- #844: full checks passed before the last two merges; on this head only repository tests, api listings, gitleaks.
- #697: buckets, buckets-config, scripts, docs-links, no-addresses, repository tests pass.
- Never tried: a real device, box or tunnel; s3fs (needs FUSE).

## Unfinished: next step
- #844: run the checks, mark ready. After #799 is squashed or changed, merge it in again.
- `buckets-asks-devices`: merge `buckets-tried` (conflicts in `walk.rs`: keep both sides' steps and `World` fields), run all checks, open a small PR on `buckets-tried`.
- Not built: S3 for a private bucket on your own box; the 20 GB image in the cache; large spaces.

## Traps
- `mail_on_a_box_*` tests fail on a nearly full disk; use a memory disk for `TMPDIR`.
- `a_file_is_taken_while_a_sync_has_the_client` is a race on `main`; #1042 fixes it.
- Walk timing steps miss on a slow VM. Once the movie player page stopped answering at `PlayerSeekBackWhileStarting`; cause not found.
- To walk one section, add `export WALK_SECTIONS=files` in `app/package.nix` locally; never commit it.
- One private point, told to the coordinator.

## Build and test
- `nix build .#checks.x86_64-linux.{buckets,app,docs-links,no-addresses}` (app: about 1.5 h). #697 also `buckets-config`, `scripts`.
- `env -u GH_TOKEN -u GITHUB_TOKEN python3 -B -m unittest discover -s .github/tests -q`
- `python3 -B .github/api.py --check`; `gitleaks git --config .gitleaks.toml`

## Waits for a decision
- The box for the cache (#697, which also wants a second look: box service, CI write key, deletes).
- Whether a box may write into one bucket but never delete (needs a new kind of writer).
- #838's choice. Large spaces.
