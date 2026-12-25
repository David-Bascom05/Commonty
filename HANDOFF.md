# Handoff: one logo

## What it was for
Every logo and icon comes from one source, the in-app mark (David: "standardize on the inside the app one and organize it so that all places pull from one logo"). Source: `app/logo/logo.svg`; `app/logo/README.md` says how everything else is made from it. Generated files are committed, and a check fails on any difference or on a stray or default icon.

## Branches and PRs
- #444 "One logo, one source": branch `one-logo`, head `c307f82e`, base `unit-promises`. The PR shows closed, not merged, but its head is in `main` ("Merge #444", landed through a batch). Nothing left to land, nothing unpushed.

## Done and tested
- On earlier heads: `.#checks.x86_64-linux.app` (passed on `537d2f9b`), `.#android-apk`, `.#commonty-app`, `.#installer`, and deb, rpm and AppImage built as `app.yml` builds them.
- On `c307f82e`: the logo, cargo-nix, shipped-features, git-site and scripts checks, `.github/tests`, the API, icon and docs-link checks, the site Worker's tests, gitleaks. The app builds were not rerun after the last two merges.
- Not tested: Windows and macOS bundles; icons on a real phone, Windows PC or Mac (launcher, icon cache after an update, menu bar).

## Unfinished
Nothing in the plan. Next step is only the look at real devices.

## Known faults and traps
- After editing the logo run `app/logo/make.sh`, then `nix build .#checks.x86_64-linux.logo`. Never `nix flake check`.
- An Android notification's small icon must be `R.drawable.ic_stat_logo`; the launcher icon shows as a white blob, and the check rejects it.
- `commonty-app-device`'s `the_status_is_read_from_memory_under_load` failed once (35 ms, limit 20 ms) with another build running; not reproduced, cause not found. Unproven lead: unlocked, `status()` reads `shared/protection.json` from disk on every call. Not from this work.
- That suite run by hand needs what `app/package.nix` `preCheck` sets (`COMMONTY_CLI`, `NODE`, `COMMONTY_MAIL_WORKER`) and `ssh-keygen`.

## Waiting on David
- The before and after picture, `docs/design/logo/icons.png`.
- Whether to fix the `status()` disk read in its own PR (asked, not answered).
