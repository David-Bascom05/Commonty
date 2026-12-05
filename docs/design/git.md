# Git

Status: being built (step 1 of Order). The API below is settled; what is
built is listed at the end.

This page covers hosting git repositories on the boxes, like GitHub, with
private repositories readable by their owner alone. It sits on storage
(storage.md): a repository is stored like any other file, encrypted on the
owner's device.

## Goals

- Private repositories that no box can read.
- Public repositories anyone on the internet can browse and clone, with no
  account.
- Built up to what GitHub does: browsing, history, collaborators, issues,
  pull requests, CI.

## How it is built

- Repositories are kept by storage. `git-remote-commonty`, written in Rust on
  gitoxide (git as a Rust library), packs a repository on the device, encrypts
  it and stores it. Branches are signed records; a push to a branch that moved
  since the device last saw it is refused, as git does.
- The site is `git.commonty.org`. It takes that name from the old system; the
  rest of the old system is left as it is.
- Repositories are named `owner/repo`. An owner is a person, and later an
  organisation.
- Boxes serve the site, through one Cloudflare tunnel every box connects to,
  so it stays up while any box is up.

## Public and private

- A public repository is published unencrypted, on purpose. Boxes show it to
  anyone and let anyone clone it. Pushing needs the owner's key.
- A private repository is never readable by a box. The app decrypts it.
- Private repositories open only in the Commonty app (app.md), on Linux,
  Windows, Mac and Android. iPhone has public repositories in Safari and no
  private access for now.
- A web page never offers sign-in.

## Order

1. Encrypted private repositories; a code browser for the owner; public
   repositories anyone can browse and clone.
2. Accounts and sign-in (accounts.md), and sharing.
3. Issues and pull requests.
4. CI.

## Decided

Defaults picked while building step 1 (2026-12-05), for David to review.

- The remote's address is `commonty://<owner>/<repo>` (`commonty::<owner>/<repo>`
  works too). It is for the owner's own repositories, private or public, read
  and write. Anyone's public repository is cloned over HTTPS:
  `https://git.commonty.org/<owner>/<repo>.git`, no account.
- Names: a repository is 1 to 100 of `a-z 0-9 . _ -`, starting with a letter
  or digit, no `..`, not ending in `.git`; lowercase only, so two never differ
  by case. Only branches (`refs/heads/`) and tags (`refs/tags/`) are kept,
  with git's own ref rules and no `@ " < > | \``.
- A repository is packs and signed records, never a file rewritten. Packs come
  from `git pack-objects` (whole, never thin) and go in with `git
  index-pack`: git is never reimplemented. Each push adds one tip record per
  ref: owner, repository, ref, a sequence number, the record it follows,
  the commit, whether it was forced, signed by one of the owner's devices
  (the account chain says which). A record counts only while the account
  lists its signer.
- The tip of a branch is its record with the highest sequence number, the
  higher record id on a tie. Every device and box folds the records it holds
  the same way, so they agree whatever order records came in, and holding
  more records never gives an older tip (proved, `proofs/model/Git`).
- A push to a branch that moved since the device last saw it is refused as
  git refuses it ("fetch first", "non-fast-forward"); git compares against
  what the helper lists, and the helper checks again against the records just
  before it writes.
- Force-push is `git push --force` (or `+ref`): the record says it was
  forced, and is signed like any other.
- Two devices pushing to one branch while apart: both pushes are kept. One
  becomes the branch (the rule above), the other is shown beside it as
  `<branch>-conflict-<8 hex>` (as storage keeps both versions of a file). A
  later push that contains the conflict's commits settles it, and so does
  deleting the conflict branch or a force-push.
- Rollback: a device remembers, per remote, the tip record it last saw of
  each ref, and refuses a remote that answers with an older one (or none). A
  box keeps every record it ever checked and folds those, so a record taken
  away or an older one put back changes nothing it serves. A box that missed
  a push serves the older tip until the owner's device reaches it again; the
  device writes a public repository to every box it reaches.
- Going public: `commonty-git public <repo>` copies its packs and records,
  unencrypted, into `git/pub/<repo>/` in the owner's space on every box the
  device reaches, with a newer repository record saying public. Going back:
  `commonty-git private <repo>` writes it into storage again, encrypted,
  leaves a newer record saying private on the boxes (they stop serving it at
  once), and deletes the public copy from every box it reaches; boxes away
  then are cleaned at the next push or `commonty-git private` run. A clone
  someone already made cannot be taken back.
- Large files: a file over 50 MB is refused at push, naming it (GitHub
  warns there). Large-file storage comes later. A public pack is kept in parts
  of 16 MB, one box request each.
- Offline browsing: a private repository is browsed from the device's own
  copy (the app keeps one per repository it opened), so it works offline; a
  push while offline is saved on the device and uploaded at the next sync,
  as storage does. Public repositories are browsed online, or from a clone.
- Importing with full history: `git clone --bare <url>`, then `git push
  --mirror commonty://<me>/<repo>` from it. Refs other than branches and
  tags are refused by name. Mirroring to GitHub: later.
- Owner names: the owner part of an address is a username. A box serves a
  public repository under a username only when the names log says that
  username's account has the repository's owner key as its root (the
  storage owner key is the account's root, accounts.md). The device is told
  its own username once: `commonty-git name <username>`.
- Public repositories are full copies on every box the device reaches; they
  are not erasure-coded (the ratio question goes away for them).
- Raw files are served with `Content-Security-Policy: sandbox` and as plain
  text or a download, never as a page, so a repository cannot run script on
  git.commonty.org. A separate origin for raw files is later.
- Search: boxes index public repositories from public data only. Code is
  indexed at the default branch's tip, files up to 384 KB, text only, at
  most 50,000 files and 100 MB of text per repository. Private repositories
  are searched on the owner's device, in the app, by the same library.

## API

What the pages use. Public pages call the box's HTTP API; the app calls the
same operations over its own repositories (private ones included) through
one window command, `git`, and gets the same shapes. JSON, camelCase. Times
are seconds since 1970. Object ids are hex. A ref may be a branch, a tag or a
commit id; it defaults to the default branch. Paths have no leading `/`.

HTTP (`https://git.commonty.org`), read-only, no sign-in, no cookies:

```
GET /<owner>/<repo>.git/info/refs?service=git-upload-pack   clone and fetch (smart HTTP, v0-v2)
POST /<owner>/<repo>.git/git-upload-pack
GET /api/v1/repos/<owner>/<repo>                         Repo
GET /api/v1/repos/<owner>/<repo>/branches                [RefInfo]
GET /api/v1/repos/<owner>/<repo>/tags                    [RefInfo]
GET /api/v1/repos/<owner>/<repo>/tree?ref=&path=         Tree
GET /api/v1/repos/<owner>/<repo>/blob?ref=&path=         Blob
GET /api/v1/repos/<owner>/<repo>/raw?ref=&path=          the file's bytes
GET /api/v1/repos/<owner>/<repo>/readme?ref=             Blob, or 404
GET /api/v1/repos/<owner>/<repo>/commits?ref=&path=&limit=&after=   CommitList
GET /api/v1/repos/<owner>/<repo>/commit/<id>             CommitDiff
GET /api/v1/users/<owner>/repos                          [Repo]
GET /api/v1/search/repos?q=&page=                        RepoHits
GET /api/v1/search/code?q=&page=&owner=&repo=            CodeHits
```

Errors are `{"error": "<plain words>"}` with 400, 404 or 500. Lists of
commits are paged by `after` (the last id shown) and `limit` (default 30, at
most 100); searches by `page` (from 1, 20 hits a page).

Shapes:

```
Repo       { owner, name, description, topics: [str], defaultBranch, public: bool,
             updated, branches: n, tags: n, cloneUrl, conflicts: [str] }
RefInfo    { name, commit: CommitSummary, conflictOf: str|null }
Person     { name, email, time }
CommitSummary { id, summary, author: Person, committer: Person, parents: [id] }
Commit     CommitSummary + { message }
CommitList { commits: [CommitSummary], next: id|null }
TreeEntry  { name, path, kind: "dir"|"file"|"link"|"submodule", mode, id, size: n|null }
Tree       { ref, commit, path, entries: [TreeEntry] }     dirs first, then by name
Blob       { ref, commit, path, id, size, binary: bool, truncated: bool,
             text: str|null, language: str|null }          text up to 1 MB
FileDiff   { path, oldPath: str|null, status: "added"|"modified"|"deleted"|"renamed",
             additions, deletions, binary: bool, truncated: bool, hunks: [Hunk] }
Hunk       { header, lines: [{ kind: "context"|"add"|"del", old: n|null, new: n|null, text }] }
CommitDiff { commit: Commit, files: [FileDiff], truncated: bool }   at most 300 files, 3,000 lines each
RepoHits   { total, page, hits: [Repo + { score }] }
CodeHits   { total, page, hits: [{ owner, repo, path, ref, score,
             lines: [{ number, text, ranges: [[start, end]] }] }] }
```

Search queries are words; `"quoted phrases"`; `owner:`, `repo:`, `path:`,
`lang:` and `topic:` narrow them. Repositories rank by name, then topics and
description, then owner, weighted by how recently they changed; code by
matches in paths and file names first, then in text, rarer words counting
more.

The app's command `git` takes `{ "do": ... }`, and answers with the shapes
above; private repositories come from the device's own copies:

```
{ do: "repos" }                                   [Repo]   the member's own, private and public
{ do: "repo", repo }                              Repo
{ do: "branches", repo } / { do: "tags", repo }   [RefInfo]
{ do: "tree", repo, ref?, path? }                 Tree
{ do: "blob", repo, ref?, path }                  Blob
{ do: "commits", repo, ref?, path?, limit?, after? }   CommitList
{ do: "commit", repo, id }                        CommitDiff
{ do: "readme", repo, ref? }                      Blob | null
{ do: "search", q, page? }                        RepoHits    own repositories
{ do: "searchCode", q, page?, repo? }             CodeHits    own repositories, private included
{ do: "describe", repo, description?, topics?, defaultBranch? }   Repo
{ do: "visibility", repo, public: bool }          Repo
```

`repo` here is the repository's name (the owner is the member). Other
members' public repositories the app shows from the HTTP API.

What the pages need besides (added 2026-12-05 with the pages):

```
Repo       + { language: str|null, commits: n }   the default branch's main language
                                                  (by bytes) and its number of commits
RepoHits / CodeHits  + { facets: { owners: { name: n }, languages: { name: n } } }
                                                  counts over all hits, not one page
GET /api/v1/search/repos?q=                       an empty q lists every public
                                                  repository, most recently changed first
GET /api/v1/repos/<owner>/<repo>/last?ref=&path=  { "<entry name>": CommitSummary }
                                                  the last commit to touch each entry of
                                                  the tree at path (the Code tab's rows)
GET /api/v1/repos/<owner>/<repo>/paths?ref=       [path]   every file, for "Go to file"
```

and in the app's command:

```
{ do: "last", repo, ref?, path? }                 as /last
{ do: "paths", repo, ref? }                       as /paths
{ do: "create", repo, description, public }       Repo     an empty repository
{ do: "rename", repo, to }                        Repo
{ do: "delete", repo }                            null     every copy the device reaches
{ do: "newBranch", repo, name, from }             RefInfo  from: a ref
{ do: "deleteBranch", repo, name }                null     never the default branch
{ do: "public", path, query }                     JSON     a GET of /api/v1/<path> on the
                                                  site, made by the app for the page
```

`public` is how the app shows other members' public repositories: the window
talks only to the app, and the app reads the site for it. `path` must be one
of the GETs above.

## Pages

The pages are one set of screens (`app/web/screens/git/`), drawn in the app
from the `git` command and on `git.commonty.org` from the HTTP API. The kit
pieces they add (repository header, file tree, code with line numbers, diff,
Markdown) are in `app/web/kit/` for any service.

The site: every GET that is not `/api/`, `/_/` or a `.git` address answers
the page (`app/web/site/git.html`), which draws the screen its address names:

```
/                                   public repositories, newest first
/search?q=&type=repos|code          search
/<owner>                            a member's public repositories
/<owner>/<repo>                     Code: the default branch
/<owner>/<repo>/tree/<path>?ref=    a folder        /<owner>/<repo>/blob/<path>?ref=   a file
/<owner>/<repo>/commits?ref=&path=  history         /<owner>/<repo>/commit/<id>        one commit
/<owner>/<repo>/branches            branches
```

`/_/` serves the page's files (`packages.git-site`: the kit, the fonts, the git
screens and `site/`); a username never has `_`. The page is sent with
`Content-Security-Policy: default-src 'self'; script-src 'self'; style-src
'self'; img-src 'self' data:; connect-src 'self'; object-src 'none';
base-uri 'none'; form-action 'none'; frame-ancestors 'none'`, and
`Referrer-Policy: no-referrer`. It loads nothing from anywhere else, has no
cookies and no sign-in, and offers only the HTTPS clone address.

## Built and not yet

Built: nothing; repositories can already be stored as files (storage.md).

Not yet:

- `git-remote-commonty` and signed branches.
- The site and its tunnel.
- Public repositories, and private ones in the app.
- Sharing, issues and pull requests, CI.
