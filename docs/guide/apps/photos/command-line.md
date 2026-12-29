---
title: Use Photos from a terminal
description: List, add, sort into albums and delete photos with the commonty command.
---

This is for Windows, macOS and Linux, not phones.

## Turn the command on

1. Turn on the `commonty` command as for [Files](../files/command-line.md#turn-the-command-on), and under **Services** in **Settings** switch on **Photos**.
2. Run `commonty photos albums`. The app asks what the program may do.
3. Choose **Read** or **Read and add**. Adding photos, changing albums and moving to Trash need the second.
4. Choose **Whole library** or **These albums**, and click **Allow**.

A program never sees hidden photos or those in Trash.

## Find photos

```
commonty photos list --limit 20
commonty photos list --search beach --from 2025-06-01 --to 2025-08-31
commonty photos list --videos
```

Each line is the photo's id, its date, whether it is a photo or a video, and its name. Newest come first. You get 100 unless you give `--limit`, up to 1,000. `--search` looks at names, captions and cameras. There are also `--photos`, `--favourites` and `--album`.

## Add photos

```
commonty photos import holiday/ --album <album>
```

It takes files and whole folders, and reads the details Google Takeout keeps beside a photo. `commonty photos albums` shows each album's id. Running it again adds the same photos a second time.

## Move photos to Trash

```
commonty photos trash <id> <id>
```

The app asks you first, unless you allowed the program everything.

## If something goes wrong

- "this program may only read Photos": in **Settings**, **Developer settings**, click **Stop** beside the program, run the command again and choose **Read and add**.
- "photos are named by their ids": copy the whole id from the list.

## Related

- [Save copies to a folder](save-copies.md)
- [Your own albums](albums.md)
