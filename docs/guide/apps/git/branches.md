---
title: Make and delete branches
description: Start a line of work of its own, and tidy it away after.
---

A branch lets you work on something without changing the main code until you merge it. You can also make one with `git` and push it.

![The branches of a repository](branches.png)

## Make a branch

1. Open your repository, then **Branches**.
2. Click **New branch**.
3. Type its **Name**, and under **From** choose the branch it starts at.
4. Click **Create branch**.

To work on it, run `git fetch` in your clone, then `git switch` with its name.

## Delete a branch

1. Click the bin on its row.
2. Click **Delete**. **Keep** leaves it.

The branch marked **Default** has no bin and cannot be deleted here.

## A branch that says it is in conflict

Two of your devices pushed different commits to the same branch. Neither is lost: one of them is kept as a branch of its own, with a badge that names the branch it conflicts with.

1. Click the branch and look at what it holds.
2. If you need it, merge it into the branch the badge names, with `git` or a [pull request](pull-requests.md).
3. Delete it.

## If something goes wrong

- **New branch** and the bins are not there: the repository is another member's, or you are on a phone.

## Related

- [Open a pull request](pull-requests.md)
