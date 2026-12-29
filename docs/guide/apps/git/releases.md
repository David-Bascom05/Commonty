---
title: Releases and packages
description: Publish a version of your project.
---

## Make a release

1. Push a tag:

```
git tag v1.0.0
git push origin v1.0.0
```

2. Open the repository, then **Releases**.
3. Click **New release**, pick the tag, write a **Name** and **Notes**, and click **Publish**. **Save draft** keeps it for you until you publish it.
4. Click **Add files** on the release and pick them.

If the repository is public, the menu beside a file has **Copy link**. **Copy link to the newest** always gives the newest release's file of that name.

## Publish a package

In a terminal:

```
commonty git package-publish <repo> npm <file>
```

Published packages show under **Packages**.

## If something goes wrong

- The page says to push a tag first: there is none yet.
