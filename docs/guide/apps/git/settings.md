---
title: Make it public
description: Let everyone read a repository and its history.
---

A private repository is only yours and opens in the Commonty app. A public one can be read and cloned by anyone on the internet, with its whole history. Copies that other people make stay theirs.

## Before you make it public

Look for passwords, tokens and private files in the code and in old commits. A file you deleted is still in the history.

## Steps

1. Open your repository, then **Settings**.
2. Choose **Access**. Beside **Who can see it**, click **Make public**.
3. Read what becomes public, and click **Make public** again.

Its releases, packages and check results become public too. Runs from before stay private. Issues and pull requests written so far are not carried over and no longer show.

## Say what it is

In **Settings**, under **General**, you can change the **Description** and the **Topics**, words that help others find it. A change is kept when you leave the field, and **Saved** shows.

## Rename it

1. Open your repository, then **Settings**, then **General**.
2. Under **Name**, type the new name and click **Rename**.

The old address stops working. In each clone, give git the new one:

```
git remote set-url origin commonty://<you>/<repo>
```

## If something goes wrong

- **Settings** is not there: the repository is another member's, or you are on a phone.

## Related

- [Delete a repository](delete.md)
