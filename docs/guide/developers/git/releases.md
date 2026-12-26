---
title: Releases
section: Git
order: 235
description: Publish a version of your project with its files.
---

A release is a tag with a name, notes and files, such as the programs you built.

## Publish one

Push a tag first, then make the release on it:

```sh
git init -q -b main kite && cd kite
echo "# Kite" > README.md && git add README.md && git commit -q -m "First version"
git remote add origin commonty://ann/kite
git tag v1.0.0
git push -q origin main v1.0.0
echo "a built program" > kite-linux.tar.gz
commonty git release kite v1.0.0 --name "Kite 1.0" --notes "It flies." kite-linux.tar.gz
commonty git releases kite
```

```text
v1.0.0  2026-06-11 10:00  Kite 1.0  
              16  kite-linux.tar.gz
```

Add `--draft` or `--prerelease` to mark it so. A release holds up to 1,000 files, each at most 5 GB.

## Download a file

```sh
commonty git release-download kite v1.0.0 kite-linux.tar.gz downloaded.tar.gz
cat downloaded.tar.gz
```

```text
a built program
```

## Delete one

```sh
commonty git release-delete kite v1.0.0
```

The app asks first. The files go with it. The tag stays: delete that with `git push origin :v1.0.0`.
