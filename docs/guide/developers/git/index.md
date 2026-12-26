---
title: Git
section: Git
order: 229
description: Keep code in Commonty with your own git: where to start, and what differs from other hosts.
---

Commonty keeps git repositories on your boxes. You use the git you have. Private repositories are encrypted before they leave your computer, so a box holds nothing it can read, unless you have it run your workflows.

## Start here

- [Your first repository](first-repository.md): push and clone in five minutes.
- [Move a repository here](move-a-repository.md): from GitHub, GitLab or any other host.

## Do one thing

- [Clone, pull and push](clone-and-push.md)
- [Large files](large-files.md)
- [Issues and pull requests](pull-requests.md)
- [The merge queue](merge-queue.md)
- [Releases](releases.md)
- [Packages](packages.md)

## Look something up

- [commonty git](../cli/git.md), [pr](../cli/pr.md), [issue](../cli/issue.md) and [queue](../cli/queue.md): every command.
- [Workflows](../ci/index.md): run your tests on every push.

## What differs from other hosts

- A private repository opens only on a computer with the Commonty app, while it is unlocked. Git needs no password. For a program that wants one, make a [limited key](../api/limited-keys.md#a-key-for-repositories).
- Only you push to a repository of your own. Other members fork a public one and open a pull request. In an organisation, everyone who may write pushes.
- Only branches and tags are kept. A push of any other ref, such as notes, is refused.
- Git LFS file locking isn't there.
- The first push makes a repository. There is no page to fill in first.
