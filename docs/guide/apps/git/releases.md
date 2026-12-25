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
3. Make a new release from the tag, with a **Name** and **Notes**, and click **Publish release**.

To attach files, or publish a package, use a terminal:

```
commonty git release <repo> v1.0.0 app.zip --name "First"
commonty git package-publish <repo> npm <file>
```

Published packages show under **Packages**.

## If something goes wrong

- The page says to push a tag first: there is none yet.
