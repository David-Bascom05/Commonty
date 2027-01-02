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
commonty photos select <id> --point 0.4,0.6 --preview selected.jpg
commonty photos edit <id> --remove <selection>
commonty photos trash <id>
```

- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version.
- `export` numbers a name that is already there instead of replacing it.
- `edit` changes only what you name, and never the original. Add `--preview look.jpg` to see it first without saving. Allow **Edit photos** when the app asks.
- `select` finds the thing at a place, in a box or inside a line, and prints the selection to use with `edit --remove`. Look at the preview first: the thing is pink, and its shadow or reflection, which goes with it, is blue. Add `--keep-shadow` to leave it.
- `select <id> --words "the red car"` finds everything the words name, in English. `--ready` takes `subject`, `background`, `people`, `behind` (the people further off), `sky`, or `others --but 0.4,0.6` for everyone but the person there. Both need a model you download once: in Photos, edit a photo, open **Remove** and press **Find**.
- `edit --spot 0.4,0.6` takes out dust, a mark or a wire there. `edit --put-back` undoes the last thing taken out.
- `edit --background-blur 60 --subject <selection>` blurs what is behind the thing you selected. `--background '#ffffff'` puts a colour there, `--background-photo <id>` another photo.
- `edit --sharper 100` makes a blurred photo clearer. Details the photo does not hold stay lost: nothing is made up.
- `select <id> --selection <selection> --cutout dog.png` saves the thing by itself, with nothing behind it.
- `trash` asks you in the app first.

`list` shows each photo's id, and `albums` shows each album's.
