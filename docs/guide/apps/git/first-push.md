---
title: Push your code
description: Set up git once on your computer, then push to a new repository.
---

You need `git` installed on the computer, and the Commonty app open and unlocked.

## Once on each computer

1. Open the menu at the top right and choose **Settings**, then **Developer settings**.
2. Switch on **Let programs on this computer use Commonty**.
3. Type your PIN if asked, and click **Turn on**.
4. Under **Services**, switch on **Git**.
5. Open a new terminal, so that it finds the new command.

## Push

1. [Make a repository](create.md). An empty one shows two commands.
2. Click the copy button beside them.
3. In a terminal, go to your project's folder and run them:

```
git remote add origin commonty://<you>/<repo>
git push -u origin main
```

4. The app asks whether the program may use Commonty. Choose **Allow**.

![An empty repository with the two commands](empty.png)

Your files show in the app under **Code**. From then on, `git push` is enough.

## A program with a key of its own

A build server or an editor on this computer can use a key that opens only the repositories you choose, instead of the setup above. It works while Commonty is unlocked.

1. In **Git**, click **Settings** in the row at the top, then **Keys**.
2. Under **New key**, type a **Name**, and choose the repositories and what the key may do.
3. Choose the day it **Ends**, at most a year away, and click **Make key**.
4. Copy the **Secret** now. It is not shown again.

A key for one repository only can also be made in its **Settings**, under **Deploy keys**. **Revoke** ends a key.

## If something goes wrong

- git cannot find the remote helper: open a new terminal, and check that both switches above are on.
- The push does not start: open Commonty and unlock it.
- `origin` exists already: run `git remote set-url origin commonty://<you>/<repo>`.
- git says "fetch first" or "non-fast-forward": another device pushed since. Run `git pull`, then push again.
- A file is over 100 MB: keep it in Git LFS with `git lfs track`.
- The app asks about a force push, or about deleting a branch or tag: allow it only if you meant to do that.

## Related

- [Clone a repository](clone.md)
