# Git

Status: design, nothing built yet. Waits on accounts and sign-in.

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

## Open

- The remote's address, two offline devices pushing to one branch,
  force-pushes, going public and back, large files, offline browsing, importing
  from and mirroring to GitHub, the ratio for public repositories.

## Built and not yet

Built: nothing; repositories can already be stored as files (storage.md).

Not yet:

- `git-remote-commonty` and signed branches.
- The site and its tunnel.
- Public repositories, and private ones in the app.
- Sharing, issues and pull requests, CI.
