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
commonty photos edit <id> --exposure 0.5 --to <album>
commonty photos edit <id> <id> --auto 80
commonty photos edit <id> <id> --like <id>
commonty photos edit <id> --straighten auto --shape 4:5
commonty photos edit <id> --vignette -30 --grain 20
commonty photos edit <id> --guide upright:0.21,0.90,0.24,0.10 --preview look.jpg
commonty photos edit <id> <id> --look "My look" --strength 80
commonty photos edit <id> --match <id>
commonty photos edit <id> --trim 2.5-10
commonty photos looks make "My look" <id>
commonty photos looks import preset.xmp
commonty photos trash <id>
commonty photos restore <id>
commonty photos favourite <id> <id>
commonty photos hide <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `export` numbers a name that is already there instead of replacing it.
- `edit` saves an edited copy beside the photo and prints its id. Given a copy that is in no album, it changes that copy, or saves one more with `--another`. `--to` puts it into an album too. Add `--preview look.jpg` to see it first without saving. Allow **Edit photos** when the app asks.
- `edit` takes every slider of **Adjust** by name, such as `--highlights -40`. `--auto` sets them for you, from 0 to 100 how much. `--like` takes another photo's light and colour, not its crop or what is drawn on it. Given several photos, it saves a copy of each.
- `--trim` keeps a part of a video, in seconds: `2.5-10`, `5-` or `-30`. The part is saved as a new video. It can begin a little earlier than you asked, and the answer says where.
- `looks` lists the looks there are. `make` saves the light and colours of a photo's edit as one of yours, and `import` reads a Lightroom preset. What the preset sets that Photos has nothing for is named, and the two don't look the same to the last shade.
- `trash` and `hide` ask you in the app first.
- `restore` takes back only what this program moved to Trash since you unlocked the app.
- `favourite --off` takes photos out of Favourites.

`list` shows each photo's id, and `albums` shows each album's.
