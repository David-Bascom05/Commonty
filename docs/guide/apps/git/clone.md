---
title: Clone a repository
description: Get a copy of a repository onto a computer.
---

A clone is a full copy that you can read and change with `git`.

## Steps

1. Open the repository in **Git** and click **Clone**.
2. Each address has its `git clone` command under it. Click the copy button beside the command:
   - **Commonty app**: for your own repositories. You can push to it. It needs [the setup for pushing](first-push.md#once-on-each-computer).
   - **HTTPS**: for public repositories. Anyone can clone with it, without Commonty.
3. Paste it in a terminal and run it:

```
git clone commonty://<you>/<repo>
```

## If something goes wrong

- There is no **HTTPS** address: the repository is private.
- There is no **Commonty app** address: the repository is another member's. Clone it with **HTTPS**. To change it, [fork it](fork.md) first.
- git says "no such repository": check the name in the address.
- A push is refused after you cloned your own repository with **HTTPS**: run `git remote set-url origin commonty://<you>/<repo>`.

## Related

- [Push your code](first-push.md)
- [Fork a repository](fork.md)
