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
commonty photos fonts
commonty photos collage <id> <id> <id> --size a4 --template birthday --save birthday.pdf
commonty photos collages
commonty photos album-add <album> <id> <id>
commonty photos album-remove <album> <id>
commonty photos trash <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `export` numbers a name that is already there instead of replacing it.
- `trash` asks you in the app first.
- `collage` arranges the photos for you. `--of <collage>` changes one you have. `collages --templates` and `collages --sizes` list what you can choose, and `stickers` lists the stickers.

`list` shows each photo's id, and `albums` shows each album's. `fonts` lists the fonts text can be set in.
