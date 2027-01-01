---
title: Rename a repository
description: Give a repository another name, and tell your clones.
---

## Steps

1. Open your repository, then **Settings**, then **General**.
2. Under **Name**, type the new name and click **Rename**.
3. The old address stops working. In each clone, give git the new one:

```
git remote set-url origin commonty://<you>/<repo>
```

## If something goes wrong

- The app says the name "is there already": you have a repository of that name. Type another.
- **Settings** is not there: the repository is another member's, or you are on a phone.

## Related

- [Make it public](settings.md)
