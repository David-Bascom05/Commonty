---
title: Your first repository
section: Git
order: 230
description: Push a repository to Commonty with git, and clone it again.
---

In this tutorial you make a repository, push it to Commonty, and clone it. It uses your own git.

You need a terminal that can use Commonty, with **Git** turned on. [Set up a terminal](../start/set-up.md) does that. We write `ann` for the username: use yours.

## 1. Make a repository

```sh
mkdir garden && cd garden
git init -q -b main
echo "# Garden" > README.md
git add README.md
git commit -q -m "Start the garden notes"
```

## 2. Push it

```sh
git remote add origin commonty://ann/garden
git push -u origin main
```

```text
To commonty://ann/garden
 * [new branch]      main -> main
branch 'main' set up to track 'origin/main'.
```

There is nothing to create first. The first push makes the repository, and it is private: your boxes hold it encrypted.

## 3. Look at it

```sh
commonty git list
```

```text
ann/garden  private  
```

It is in the app too, under **Git**.

## 4. Clone it

On another of your devices, or in another folder:

```sh
cd ..
git clone -q commonty://ann/garden garden-copy
cat garden-copy/README.md
```

```text
# Garden
```

You now have a repository in Commonty and a clone of it. Fetch, pull and push work as you know them.
