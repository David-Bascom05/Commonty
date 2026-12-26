---
title: Merge a pull request
description: Take a proposed change into your code.
---

Only the owner of the repository can merge, in the app on a computer.

## Steps

1. Open your repository, then **Pull requests**, and click one.
2. Look at **Checks**, which shows how its workflows went.
3. Beside the discussion it says **Ready to merge** or **Not ready to merge**, with the reason.
4. Choose how:
   - **Merge commit** keeps every commit and adds one that joins them.
   - **Squash and merge** makes one commit of them all.
   - **Rebase and merge** puts the commits on top of the branch, one after another.
5. Click **Merge**.

The branch stays. [Delete it](branches.md#delete-a-branch) when you no longer need it.

## If something goes wrong

- It has conflicts with its base: in your clone, merge the base branch into the pull request's branch, settle the conflicts and push.
- **A draft does not merge**: the person who opened it clicks **Ready for review** first.
- It says another number merges first: this pull request builds on that one. Merge the other first.
- The app says "its branch moved since": someone pushed new commits. Read them, then merge again.

## Related

- [Review a pull request](review.md)
- [What a failed check means](../../developers/ci/failures.md)
