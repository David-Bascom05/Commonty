---
title: Use photos from a terminal
description: List, fetch, import and export photos with the commonty command.
---

Turn the command on as for [Files](../files/command-line.md), but in **Settings** switch on **Photos** under **Services**. The app asks what a program may reach the first time.

```
commonty photos list --limit 20
commonty photos get <id> photo.jpg
commonty photos import holiday/ --album <album>
commonty photos export --all --to exported
commonty photos export some-folder --album <album>
commonty photos albums
commonty photos album-add <album> <id> <id>
commonty photos album-remove <album> <id>
commonty photos trash <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `export` with `--to` makes zips of your library, as [Export](export.md) does, and asks you in the app first. Add `--year 2026` or `--album` for part of it, and `--zip-size 10GB` for larger zips. Without `--to` it saves the photos alone into a folder, and numbers a name that is already there instead of replacing it.
- `trash` asks you in the app first.

`list` shows each photo's id, and `albums` shows each album's.
