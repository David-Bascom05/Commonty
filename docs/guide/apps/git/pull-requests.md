---
title: Open a pull request
description: Propose the changes on a branch, so they can be discussed and merged.
---

![A pull request](pull.png)

A pull request asks to merge one branch into another. You open one from your own repository, or from [your fork](fork.md) into the original.

## Steps

1. Push your branch with `git`.
2. Open the repository, then **Pull requests**, and click **New pull request**.
3. Under **Into**, choose the branch that takes the changes. Under **From**, choose yours.
4. Check the **Title**, and say what the change does under it.
5. Tick **Draft** if it is not ready.
6. Click **Open pull request**.

## Change it afterwards

- Push more commits to the same branch. When you open the pull request in the app, it takes them as a new revision.
- **Mark as draft** stops it from being merged. **Ready for review** ends that.
- **Close** drops it without merging. **Reopen** brings it back.

## If something goes wrong

- **Pick two different branches**: **Into** and **From** are the same.
- The app says "there is nothing to compare": both branches hold the same commits. Push yours first.
- **New pull request** is not there: the repository is another member's, or you are on a phone.

## Related

- [Review a pull request](review.md)
- [Merge a pull request](merge.md)
