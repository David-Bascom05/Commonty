---
title: Clone a repository
description: Get a copy of a repository onto a computer.
---

A clone is a full copy that you can read and change with `git`.

## Steps

1. Open the repository in **Git** and click **Clone**.
2. Click the copy button beside an address:
   - **Commonty app**: for your own repositories. You can push to it. It needs [the setup for pushing](first-push.md#once-on-each-computer).
   - **HTTPS**: for public repositories. Anyone can clone with it, without Commonty.
3. In a terminal, run `git clone` with that address:

```
git clone commonty://<you>/<repo>
```

## If something goes wrong

- There is no **HTTPS** address: the repository is private.
- There is no **Commonty app** address: the repository is another member's. Clone it with **HTTPS**. To change it, [fork it](fork.md) first.
- A push is refused after you cloned your own repository with **HTTPS**: run `git remote set-url origin commonty://<you>/<repo>`.

## Related

- [Push your code](first-push.md)
- [Fork a repository](fork.md)
