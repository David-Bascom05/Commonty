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
commonty photos trash <id>
commonty photos restore <id>
commonty photos favourite <id> <id>
commonty photos archive <id> <id>
commonty photos hide <id>
commonty photos similar --kind series
commonty photos compare <id> <id>
commonty photos propose --keep <id> <id> <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `export` numbers a name that is already there instead of replacing it.
- `trash` and `hide` ask you in the app first.
- `restore` takes back only what this program moved to Trash since you unlocked the app.
- `similar` lists what [Clean up](clean-up.md) found, group by group.
- `propose` moves nothing. What it proposes waits in **Photos**, **Clean up**, **Proposed**, for you to approve.
- `favourite --off` takes photos out of Favourites.

`list` shows each photo's id, and `albums` shows each album's.
