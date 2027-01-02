---
title: Use photos from a terminal
description: List, fetch, import and export photos with the commonty command.
---

Turn the command on as for [Files](../files/command-line.md), but in **Settings** switch on **Photos** under **Services**. The app asks what a program may reach the first time.

```
commonty photos list --limit 20
commonty photos get <id> photo.jpg
commonty photos get <id> --format avif --size 2048
commonty photos import holiday/ --album <album>
commonty photos export backup-folder --all
commonty photos albums
commonty photos album-add <album> <id> <id>
commonty photos album-remove <album> <id>
commonty photos edit <id> --exposure 0.5
commonty photos edit <id> --raw plain
commonty photos trash <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version, and `--developed` for a camera's raw file developed from its sensor's data.
- `get` and `export` take `--format jpeg`, `png`, `tiff` or `avif`, and `--size` for the longer side in pixels. Your own photos stay as they are.
- `export` numbers a name that is already there instead of replacing it.
- `edit` changes only what you name, and never the original. Add `--preview look.jpg` to see it first without saving. Allow **Edit photos** when the app asks.
- `trash` asks you in the app first.

`list` shows each photo's id, and `albums` shows each album's.
