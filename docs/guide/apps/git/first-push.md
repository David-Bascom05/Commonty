---
title: Push your code
description: Set up git once on your computer, then push to a new repository.
---

## Once on each computer

You need `git` installed, and Commonty's helper for it.

1. Open **Settings**, then **Developer settings**, and switch on **Let programs on this computer use Commonty**.
2. Type your PIN if asked and click **Turn on**.
3. Under **Services**, switch on **Git**.

## Push

1. Create the repository: **Git**, **New**, then **Create repository**.
2. The empty repository shows two lines. In a terminal, in your project's folder, run them:

```
git remote add origin commonty://<you>/<repo>
git push -u origin main
```

![An empty repository with the two commands](empty.png)

The first time, the app asks whether git may use Commonty. Choose **Allow**.

## If something goes wrong

- git says it cannot find a remote helper: open a new terminal, and check the switches above.
- The push is refused: Commonty must be open and unlocked.
- `origin` already exists: run `git remote set-url origin commonty://<you>/<repo>`.

## Related

- [Clone a repository](clone.md)
- [Give a program an API key](../../developers/api-keys.md)
