---
title: Clone a repository
description: Get a copy of a repository onto a computer.
---

1. Open the repository and click **Clone**.
2. Copy an address:
   - **Commonty app**: your own repositories. You can push to it. Needs [the setup for pushing](first-push.md).
   - **HTTPS**: public repositories. Anyone can use it, for reading only.
3. In a terminal, run `git clone` with that address.

```
git clone commonty://<you>/<repo>
```

## If something goes wrong

- A push is refused after cloning with HTTPS: set the remote to the **Commonty app** address.
