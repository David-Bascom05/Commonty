---
title: Move a repository here
section: Git
order: 237
description: Bring a repository from GitHub, GitLab or another host, with every branch and tag.
---

This copies every commit, branch and tag. It doesn't change the repository at the old host.

In the examples the old one is at `$OLD`. Set it to your repository's address, such as `https://git.example.com/ann/pond.git`.

```sh
export OLD=https://git.example.com/ann/pond.git
```

## 1. Copy it

```sh
git clone --bare "$OLD" pond.git
cd pond.git
git push commonty://ann/pond --all
git push commonty://ann/pond --tags
```

Use `--all` and `--tags`, not `--mirror`. A mirror also pushes refs only the old host uses, and Commonty keeps branches and tags only.

If a push says a file is over 100 MB, see [Large files](large-files.md). If the repository uses Git LFS, run `git lfs fetch --all` before you push.

## 2. Check it

```sh
git ls-remote commonty://ann/pond
```

```text
1a2b3c4d	refs/heads/deep-water
1a2b3c4d	refs/heads/main
1a2b3c4d	refs/tags/v1.0
1a2b3c4d	HEAD
```

Compare it with `git ls-remote "$OLD"`.

## 3. Point your clones at it

In each clone you work in:

```sh
cd .. && git clone -q "$OLD" pond && cd pond
git remote set-url origin commonty://ann/pond
git pull
```

```text
…
Already up to date.
```

You can delete `pond.git` now.

## What doesn't come along

- Issues, pull requests, wikis and stars.
- Releases. Publish the ones you need again: [Releases](releases.md).
- Workflow secrets. No host gives them back, so set each one again with `commonty git secret-set`.
- Branch rules and who may push. Set rules again in the app, in the repository's **Settings**, under **Branch and tag rules**.

Workflow files in `.github/workflows` come with the code, but Commonty runs the ones in `.commonty/workflows`. Copy them there, then read [what is different from GitHub Actions](../ci/github-actions.md).

## Keep the old address as a copy

You can push to both for a while:

```sh
git remote add old "$OLD"
git push old main
```

```text
Everything up-to-date
```
