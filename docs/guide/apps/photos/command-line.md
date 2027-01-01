---
title: Use photos from a terminal
description: List, fetch, import and export photos with the commonty command.
---

Turn the command on as for [Files](../files/command-line.md), but in **Settings** switch on **Photos** under **Services**. The app asks what a program may reach the first time.

```
commonty photos list --limit 20
commonty photos get <id> photo.jpg
commonty photos import holiday/ --album <album>
commonty photos export backup-folder --all
commonty photos albums
commonty photos album-add <album> <id> <id>
commonty photos album-remove <album> <id>
commonty photos edit <id> --exposure 0.5
commonty photos trash <id>
commonty photos restore <id>
commonty photos favourite <id> <id>
commonty photos hide <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version. Of a Live Photo, `--still` is its picture with no film in it, `--film` its film and `--quiet` its film without sound.
- `export` numbers a name that is already there instead of replacing it.
- `edit` changes only what you name, and never the original. Add `--preview look.jpg` to see it first without saving. Allow **Edit photos** when the app asks.
- `trash` and `hide` ask you in the app first.
- `restore` takes back only what this program moved to Trash since you unlocked the app.
- `favourite --off` takes photos out of Favourites.

`list` shows each photo's id, and `albums` shows each album's.
