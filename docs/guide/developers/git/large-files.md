---
title: Large files
section: Git
order: 232
description: Keep videos, models and other big files in a repository with Git LFS.
---

A file in git is at most 100 MB. Git LFS holds larger ones, up to 5 GB each. It leaves a small pointer in git and keeps the file beside it, also on your boxes, and also encrypted when the repository is private.

You need Git LFS on the computer. Git for Windows has it. On macOS run `brew install git-lfs`. On Linux install the `git-lfs` package.

## Keep a kind of file in LFS

```sh
git init -q -b main films && cd films
git lfs install
git lfs track "*.mov"
```

```text
Updated Git hooks.
Git LFS initialized.
Tracking "*.mov"
```

Commit `.gitattributes` with the files. It tells every clone which files these are:

```sh
printf 'a long film' > garden.mov
git add .gitattributes garden.mov
git commit -q -m "Add the film"
git push -q commonty://ann/films main
```

## Check it

```sh
git lfs ls-files
```

```text
1a2b3c4d5e * garden.mov
```

A clone brings the file with it:

```sh
cd .. && git clone -q commonty://ann/films films-copy
cat films-copy/garden.mov
```

```text
a long film
```

## A large file is already in a commit

The push names it and refuses. `git lfs migrate` moves it out of the commits you have not pushed:

```sh
git init -q -b main archive && cd archive
echo "# Archive" > README.md && git add README.md && git commit -q -m "Start"
printf 'pretend this is 200 MB' > scan.tif && git add scan.tif && git commit -q -m "Add the scan"
git lfs migrate import --yes --include="*.tif"
git lfs ls-files
```

```text
…
1a2b3c4d5e - scan.tif
```

It rewrites those commits, so their ids change. Do it before anyone else has them.

## Not there

`git lfs lock` doesn't work with Commonty.
