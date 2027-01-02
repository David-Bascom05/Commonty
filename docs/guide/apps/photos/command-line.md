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
commonty photos faces <id>
commonty photos edit <id> --person 1 --smooth 30 --eyes under=40
commonty photos edit <id> --person 1 --makeup lips=40/#a8323e/matt,blush=20 --hair strays=60,colour=50/#8a4a2a/tips
commonty photos edit <id> --person 2 --face-look evening/70
commonty photos edit <id> --face-look from:<other id>
commonty photos edit <id> --person 1 --face width=-20,jaw=-15 --nose wings=-20 --eyes size=10
commonty photos edit <id> --person 1 --ready-shape natural/60 --body legs=20
commonty photos edit <id> --person 1 --points chin=0/0.1,mouth.corner.left=-0.05/-0.03
commonty photos edit <id> --person 1 --dye 0.03,0.45,0.2,0.55,0.2/#8a4a2a/60
commonty photos trash <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `export` numbers a name that is already there instead of replacing it.
- `edit` changes only what you name, and never the original. Add `--preview look.jpg` to see it first without saving. Allow **Edit photos** when the app asks.
- `edit` with the face and body options also takes a video of up to a minute. It makes a new video beside it and prints its id, which takes about 20 times as long as the video. This needs a Linux computer that has ffmpeg.
- `faces` numbers the people in a photo from the left. `edit --person` takes that number, or `all`. Open **Portrait** in the editor once first, for its download.
- `trash` asks you in the app first.

`list` shows each photo's id, and `albums` shows each album's.
