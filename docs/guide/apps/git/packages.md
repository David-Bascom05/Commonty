---
title: Look after packages
description: See the packages a repository publishes, download them and delete a version.
---

A repository can publish packages for npm, PyPI, Cargo and containers.

## See and use a package

1. Open the repository, then **Packages**. Each package lists its versions.
2. In a public repository, each package shows the command that installs its newest version. Copy it into a terminal.
3. In your own repository, click a file's name to save it to your Downloads folder. Containers have no files to click.

## Publish one

You publish from a terminal, with [the setup for pushing](first-push.md#once-on-each-computer). Build the package first, then give its kind and its file:

```
commonty git package-publish <repo> npm mytool-1.0.0.tgz
```

The kinds are `npm`, `pypi`, `cargo` and `oci`, for a container.

## Delete a version

1. Click the bin beside the version.
2. Click **Delete**. **Keep** leaves it.

## If something goes wrong

- **No packages yet**: nothing has been published from this repository.
- The terminal says the version "is published already": a version never changes. Give the package a new version number.

## Related

- [Publish a release](releases.md)
