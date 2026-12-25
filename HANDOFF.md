# Handoff: Git for the public, git.commonty.org (2026-12-25)

**This session built nothing.** It was started twice with the same task; the work is in the other session's four PRs below. No code, PR or run is this session's; its only commit is this file. What follows was read from those PRs, their design and trial merges, not tested here.

**Aim.** People on the internet with no account find, read and clone public repositories, and see how to take part.

**Owner's wishes and decisions**
- `/` is a door, not a list of all public repositories: search first, a small choice, how to clone, how to take part, the way into the app; the full list one page behind. Every action works there or says in one line what it needs, with a button for the next step.
- Stars as on GitHub: signed, one per member and repository, public and said to be so where given; a member can hide their list; telling the owner is off by default; apart from Watch.
- Who may take part is set per repository, for each way in on its own: off, its people, any Commonty member (default), anyone even without an account. Enforced where records are taken in and by every reader; older apps never looser.
- $0; no new library, service or font without asking. No deploy, DNS or Worker, and no live repository changed, without the coordinator. No cookies, no sign-in, no tracking.

## PRs, in landing order (all open, not drafts, no queue label)
Branches are `claude/commonty-public-git-opus-yq47zx` plus the ending.

| PR | Ending @ head ← base | What |
|---|---|---|
| #900 | `-1-site` @ c9bdb1f35 ← main | front page, visitor pages, archives, feeds, design and mock-up |
| #901 | `-2-stars` @ a449b16e5 ← #900 | stars |
| #902 | `-3-take-part` @ 16fd61503 ← #901 | who may take part, first three levels |
| #903 | `-4-clone` @ f4a9e050e ← #902 | quicker shallow clone, `--filter=blob:none` |

The branch with no ending (9f56f7ef2) is the same work before it was split, on batch-fixes-7; it has no PR.

Trial merges: #900 merges cleanly with main 499a8ddc4. The whole stack (#903) has one conflict with it, `app/web/kit/icons/star.svg`, added on both sides. With #914 (git-history-count) it also conflicts in `core/git/view/src/lib.rs` and its `api.txt`; the Git handoff (`handoff/git`) says to keep #914's counting.

## Tested, as the PRs say
`core/git/box/tests/public.rs` (stock git, a test per threat), `core/git/core/tests/collab.rs`, `app/git/src/e2e_git.rs`, the click-only walk `tests/git/walk.js`, the nix check `git-site`; release 0.14 beside #901 and #902 by hand. **Not run:** the VM tests, and any check on GitHub for the heads of #900 and #903. Nothing is deployed.

## Next steps
1. Settle the star icon conflict and #914's, then land in the order above. Live order: box release, then the website's Worker (#900), then an app release (#901, #902).
2. "Anyone, without an account": only wanted, neither designed nor built. The design goes to David with a recommendation before any code: how an issue or patch comes in from the public page, a name plainly marked as not a member, how a box cannot put words in someone's mouth, limits per repository and visitor, an approval queue, blocking, what law and abuse ask for, no CI until the owner allows that run.
3. The settings rows for who may take part belong to the Git app's settings page. The call is there: `host.data.takes(repo, { openIssues: "people" })`. Five rows: open issues, comment on issues, open pull requests, comment on and review them, react.
4. Not built: a signed count of an owner's public repositories, which would let any reader notice a hidden one.

## Good to know
- Design: `docs/design/git-public.md`, mock-up `docs/design/mockups/git-public.html`, both on #900.
- Nothing that names a repository is cached at the edge, on purpose: a purge cannot be proved. Big clones are mostly wire: 229 MB takes 1.5 s to make and about 45 s to send at 5 MB/s.
- `app/web/screens/git` is shared by the app and the site; site-only parts are in `app/site/public.js`.
- Tests: `cargo test -p <crate>` (check the passed count), the `git-site` nix check, `gitleaks git --config .gitleaks.toml`. Never `nix flake check`.

## Waits for David or a second look
The "anyone" design (2). A second look at #901 and #902, which add signed records.
