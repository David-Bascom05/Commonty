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
commonty photos edit <id> --exposure 0.5
commonty photos edit <id> --cover 0.1,0.2,0.3,0.05
commonty photos select <id> --point 0.4,0.6 --preview selected.jpg
commonty photos edit <id> --remove <selection>
commonty photos cutout <id> <selection> --outline "#FFFFFF"
commonty photos trash <id>
commonty photos restore <id>
commonty photos favourite <id> <id>
commonty photos hide <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `export` numbers a name that is already there instead of replacing it.
- `collage` arranges the photos for you. `--of <collage>` changes one you have. `collages --templates` and `collages --sizes` list what you can choose, and `stickers` lists the stickers.
- `trash` and `hide` ask you in the app first.
- `restore` takes back only what this program moved to Trash since you unlocked the app.
- `favourite --off` takes photos out of Favourites.
- `edit` changes only what you name, and never the original. `--cover` hides a part: how far from the left and the top it starts, how wide and how high it is, each from 0 to 1. `--text` and `--sticker` put something on, `--at` says where. Add `--preview look.jpg` to see it first without saving. Allow **Edit photos** when the app asks.
- `select` finds the thing at a place, in a box or inside a line, and prints the selection to use with `edit --remove`. Look at the preview first.
- `cutout` keeps what you selected as a sticker, and prints its name.
- `edit --spot 0.4,0.6` takes out dust, a mark or a wire there. `edit --put-back` undoes the last thing taken out.

`list` shows each photo's id, and `albums` shows each album's. `fonts` lists the fonts text can be set in.
