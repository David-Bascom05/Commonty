# Handoff: public Git (git.commonty.org without an account)

**For:** a person without an account opens git.commonty.org and can find, read, clone and download public repositories, and is shown the way into the app for anything written. Members get stars; owners say who may take part. Design and mock-up: `docs/design/git-public.md`, `docs/design/mockups/git-public.html` (in #900).

**Decided by David**
- Writing without an account: not now, build nothing for it. The levels are off / people of the repository / Commonty members.
- A link that opens a repository in the app: not now. It would need `tauri-plugin-deep-link`, and on Windows and Linux `tauri-plugin-single-instance`; new libraries are David's choice.
- Clone speed: as it is in #903. No prepared packs, no edge copy.
- Going live is David's decision. Nothing is deployed.

**Pull requests**, one commit each. All open, ready, no labels, no Actions runs. They land in this order:

| PR | Branch `claude/commonty-public-git-opus-yq47zx-…` | Head | Base | Goes live with |
| --- | --- | --- | --- | --- |
| #900 visitor site | `1-site` | `c9bdb1f3` | `main` | box release, then the website's Worker (new links) |
| #901 stars | `2-stars` | `a449b16e` | `1-site` | box release, then app release |
| #902 who may take part | `3-take-part` | `16fd6150` | `2-stars` | box release, then app release |
| #903 clone speed | `4-clone` | `f4a9e050` | `3-take-part` | box release |

One box release can carry all four. No Worker has to go before it. The branch without a suffix (`9f56f7ef`) is replaced by these: do not merge it, it still has an "Anyone" level.

**Tested**, on main at `6c1e67d3` for #902 and #903, slightly older mains for #900 and #901 (then rebased without conflicts; main's changes between were Photos only)
- Each piece: tests of the Git crates and app-core, and `tests/git/site-test.sh` with a browser walk from `/`.
- Whole stack: the desktop crate's tests, its `--door-test`, `.github/tests`; nix `git-site` just before the last rebase.
- By hand: release 0.14's own code saved a repository holding stars and the setting (describe, issues, comments, merge, push, release); both were kept.
- Not tested: nix `git-vm` and `git-reach` (they need KVM), a real deployment, real phones.

**Unfinished:** nothing half-written; all is pushed. Next step: queue #900, then the others in order. The Git settings page (another agent's work) still needs rows for #902: `host.data.takes(repo, { openIssues: "people" })`, fields `openIssues`, `commentIssues`, `openPulls`, `commentPulls`, `react`, values `off`, `people`, `members`; public repositories only.

**Traps**
- `.github/tests/test_web.py` counts handmade controls and own colours; never raise `web_had.json`, use `app/web/kit`.
- An older reader drops a whole batch that has a field it does not know, so stars and the setting are written in batches of their own.
- After a change of public Rust items: `python3 .github/api.py`. A new Git action needs a row in `app/tauri/src/doortest.rs`.
- Do not share one `CARGO_TARGET_DIR` between checkouts of different versions: the libraries get mixed.
- `test_vm_plan.py` failed in the cloud container on the untouched base too.
- A repository that was public before #901 takes stars and issues only after its owner's updated app has looked at it.

**Commands**
- `cargo test --locked -p commonty-git-box -p commonty-git -p commonty-git-core -p commonty-git-view -p commonty-app-git -p commonty-app-core` (first `cargo build --locked --bins -p commonty-git-testing -p commonty-git -p commonty-git-box`, with `target/debug` on PATH)
- `nix build --no-link -L .#checks.x86_64-linux.git-site`
- `python3 -B .github/tests/test_web.py`

**Waits for David:** the releases above; one private point, told to the coordinator, best decided before the app release.
