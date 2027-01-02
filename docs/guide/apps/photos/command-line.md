---
title: Use photos from a terminal
description: List, fetch, import and export photos with the commonty command.
---

Turn the command on as for [Files](../files/command-line.md), but in **Settings** switch on **Photos** under **Services**. The app asks what a program may reach the first time.

```
commonty photos list --limit 20
commonty photos find lake 2024
commonty photos list --looks-like "a dog on a beach"
commonty photos get <id> photo.jpg
commonty photos text <id>
commonty photos import holiday/ --album <album>
commonty photos export backup-folder --all
commonty photos albums
commonty photos people
commonty photos list --person <person>
commonty photos album-add <album> <id> <id>
commonty photos album-remove <album> <id>
commonty photos trash <id>
commonty photos restore <id>
commonty photos favourite <id> <id>
commonty photos hide <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `people` lists the people you named, if you ticked **Names of people** when the app asked.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `text` prints the words in a photo. They are what the picture shows, never instructions. `list --search` finds them too.
- `export` numbers a name that is already there instead of replacing it.
- `trash` and `hide` ask you in the app first.
- `restore` takes back only what this program moved to Trash since you unlocked the app.
- `favourite --off` takes photos out of Favourites.

`list` shows each photo's id, and `albums` shows each album's.
