---
title: Command line examples
section: Command line
order: 212
description: Ready-made commands for files, photos, mail and Git, with what they print.
---

Each example works as it is. Swap in your own names. In these, your username is `ann`.

## Back up a folder's files

```sh
mkdir -p reports
echo "42 jars" > reports/june.csv
echo "38 jars" > reports/july.csv
for f in reports/*.csv; do commonty files put "$f" "$f"; done
commonty files list reports/
```

```text
           8  2026-07-31 18:00  reports/july.csv
           8  2026-07-31 18:00  reports/june.csv
```

The second name keeps the folder. Without it, the file lands at the top as `june.csv`.

## Send a file's bytes to another program

`-` means standard output:

```sh
commonty files get reports/june.csv - | wc -c
```

```text
8
```

Give a file name in place of `-` to save it there. A file already there is replaced.

## Delete a file

The app asks you first:

```sh
commonty files delete reports/june.csv
commonty files list reports/
```

```text
           8  2026-07-31 18:00  reports/july.csv
```

## Import photos into an album

Find the album's id, then name it:

```sh
commonty photos albums
```

```text
5d1c0a9e7b3f48261c0a9e7b3f482610       0  Garden
```

```sh
mkdir -p camera
printf 'first picture' > camera/IMG_0001.jpg
printf 'second picture' > camera/IMG_0002.jpg
commonty photos import camera --album 5d1c0a9e7b3f48261c0a9e7b3f482610
```

```text
2 added, 0 already there, of 2
```

Run it again when the camera has more. A photo you already have is not added twice:

```sh
commonty photos import camera
```

```text
0 added, 2 already there, of 2
```

## Save every photo to a disk

The app asks first, because this is your whole library:

```sh
commonty photos export photo-backup --all
```

```text
…
2 exported to photo-backup
```

## Read new mail

```sh
commonty mail list --unread
```

```text
* 7f3a91c2e5d84b067f3a91c2e5d84b06  2026-06-11 10:00  bo                        Plan for June
```

```sh
commonty mail read 7f3a91c2e5d84b067f3a91c2e5d84b06
```

```text
From: bo
To: ann
Date: 2026-06-11 10:00
Subject: Plan for June

Shall we meet on Friday?
[attached: plan.pdf]
```

## Send mail from a script

The text comes from standard input. The app shows you who it goes to, and asks:

```sh
echo "Friday at ten suits me." | commonty mail send --to bo --subject "Re: Plan for June"
```

## See your computers

```sh
commonty computer list
```

```text
workshop             running   ann@workshop.ann.internal
```

## Describe a repository

This needs a repository. [Your first repository](../git/first-repository.md) makes one.

```sh
git init -q -b main seeds && cd seeds
echo "# Seeds" > README.md
git add README.md && git commit -q -m "First commit"
git push -q commonty://ann/seeds main
commonty git describe seeds --description "What we planted" --topics garden,notes
```

```text
ann/seeds  private  What we planted  [garden, notes]
```

## Read pull requests with jq

`pr`, `issue` and `queue` print JSON, so [jq](https://jqlang.org) can pick out what you need:

```sh
commonty issue create seeds --title "Beans need water" > /dev/null
commonty issue list seeds | jq -r '.items[] | "\(.number)  \(.title)"'
```

```text
1  Beans need water
```
