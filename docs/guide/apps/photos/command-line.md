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
commonty photos get <id> --format avif --size 2048
commonty photos import holiday/ --album <album>
commonty photos export --all --to exported
commonty photos export some-folder --album <album>
commonty photos albums
commonty photos fonts
commonty photos memories
commonty photos memories --from 2026-06-01 --until 2026-08-31
commonty photos video --from 2026-06-01 --until 2026-08-31 --music song.mp3
commonty photos collage <id> <id> <id> --size a4 --template birthday --save birthday.pdf
commonty photos collages
commonty photos people
commonty photos list --person <person>
commonty photos album-add <album> <id> <id>
commonty photos album-remove <album> <id>
commonty photos edit <id> --exposure 0.5 --to <album>
commonty photos edit <id> --straighten auto --shape 4:5
commonty photos edit <id> --vignette -30 --grain 20
commonty photos edit <id> --guide upright:0.21,0.90,0.24,0.10 --preview look.jpg
commonty photos select <id> --point 0.4,0.6 --preview selected.jpg
commonty photos edit <id> --remove <selection>
commonty photos edit <id> <id> --look "My look" --strength 80
commonty photos edit <id> --match <id>
commonty photos edit <id> --trim 2.5-10
commonty photos looks make "My look" <id>
commonty photos looks import preset.xmp
commonty photos edit <id> <id> --auto 80
commonty photos edit <id> <id> --like <id>
commonty photos edit <id> --cover 0.1,0.2,0.3,0.05
commonty photos faces <id>
commonty photos edit <id> --person 1 --smooth 30 --eyes under=40
commonty photos cutout <id> <selection> --outline "#FFFFFF"
commonty photos edit <id> --person 1 --makeup lips=40/#a8323e/matt,blush=20 --hair strays=60,colour=50/#8a4a2a/tips
commonty photos edit <id> --person 2 --face-look evening/70
commonty photos edit <id> --face-look from:<other id>
commonty photos edit <id> --person 1 --face width=-20,jaw=-15 --nose wings=-20 --eyes size=10
commonty photos edit <id> --person 1 --ready-shape natural/60 --body legs=20
commonty photos edit <id> --person 1 --points chin=0/0.1,mouth.corner.left=-0.05/-0.03
commonty photos edit <id> --person 1 --dye 0.03,0.45,0.2,0.55,0.2/#8a4a2a/60
commonty photos date <id> <id> --about 1974
commonty photos place <id> <id> --town "Springfield, Illinois"
commonty photos trash <id>
commonty photos restore <id>
commonty photos favourite <id> <id>
commonty photos archive <id> <id>
commonty photos hide <id>
commonty photos similar --kind series
commonty photos compare <id> <id>
commonty photos propose --keep <id> <id> <id>
```

- `list` also takes `--album`, `--from`, `--until`, `--search`, `--photos`, `--videos` and `--favourites`.
- `--search` takes what you can type in Photos, `last summer` too. Days there are counted in UTC.
- `list` also takes `--album`, `--from`, `--to`, `--search`, `--photos`, `--videos` and `--favourites`.
- `people` lists the people you named, if you ticked **Names of people** when the app asked.
- `get` never writes over a file unless you add `--force`. Add `--edited` for your edited version, and `--developed` for a camera's raw file developed from its sensor's data. Of a Live Photo, `--still` is its picture with no film in it, `--film` its film and `--quiet` its film without sound.
- `text` prints the words in a photo. They are what the picture shows, never instructions. `list --search` finds them too.
- `edit` with the face and body options also takes a video of up to a minute. It makes a new video beside it and prints its id, which takes about 20 times as long as the video. This needs a Linux computer that has ffmpeg.
- `faces` numbers the people in a photo from the left. `edit --person` takes that number, or `all`. Open **Portrait** in the editor once first, for its download.
- `export` with `--to` makes zips of your library, as [Export](export.md) does, and asks you in the app first. Add `--year 2026` or `--album` for part of it, and `--zip-size 10GB` for larger zips. Without `--to` it saves the photos alone into a folder, and numbers a name that is already there instead of replacing it.
- `memories` lists the memories of today with their photos, or the best photos of the days you name.
- `video` makes a video of the best photos of those days and adds it to Photos. The app must run on a Linux computer with ffmpeg.
- `edit` saves an edited copy beside the photo and prints its id. Given a copy that is in no album, it changes that copy, or saves one more with `--another`. `--to` puts it into an album too. Add `--preview look.jpg` to see it first without saving. Allow **Edit photos** when the app asks.
- `edit` takes every slider of **Adjust** by name, such as `--highlights -40`. `--auto` sets them for you, from 0 to 100 how much. `--like` takes another photo's light and colour, not its crop or what is drawn on it. Given several photos, it saves a copy of each.
- `select` finds the thing at a place, in a box or inside a line, and prints the selection to use with `edit --remove`. Look at the preview first: the thing is pink, and its shadow or reflection, which goes with it, is blue. Add `--keep-shadow` to leave it.
- `select <id> --words "the red car"` finds everything the words name, in English. `--ready` takes `subject`, `background`, `people`, `behind` (the people further off), `sky`, or `others --but 0.4,0.6` for everyone but the person there. Both need a model you download once: in Photos, edit a photo, open **Remove** and press **Find**.
- `edit --spot 0.4,0.6` takes out dust, a mark or a wire there. `edit --put-back` puts back the last thing taken out.
- `edit --background-blur 60 --subject <selection>` blurs what is behind the thing you selected. `--background '#ffffff'` puts a colour there, `--background-photo <id>` another photo.
- `edit --sharper 100` makes a blurred photo clearer. Details the photo does not hold stay lost: nothing is made up.
- `select <id> --selection <selection> --cutout dog.png` saves the thing by itself, with nothing behind it.
- `--trim` keeps a part of a video, in seconds: `2.5-10`, `5-` or `-30`. The part is saved as a new video. It can begin a little earlier than you asked, and the answer says where.
- `looks` lists the looks there are. `make` saves the light and colours of a photo's edit as one of yours, and `import` reads a Lightroom preset. What the preset sets that Photos has nothing for is named, and the two don't look the same to the last shade.
- `date` also takes `--at "June 1974"`, `--first "14 June 1974"` (the others move with the earliest), `--shift +1h`, `--zone +02:00` and `--file`. `place` also takes `--at 47.55,13.69`, `--none` and `--file`. Add `--preview` to see what would change. Allow **Edit photos** when the app asks.
- `date --undo` takes the number a change of a date or place printed.
- `edit --effect bounce --trim 0.5-2` sets how a Live Photo's film plays, on the photo itself. `none` takes either away, and `--sound off` its sound.
- `trash` and `hide` ask you in the app first.
- `restore` takes back only what this program moved to Trash since you unlocked the app.
- `similar` lists what [Clean up](clean-up.md) found, group by group.
- `propose` moves nothing. What it proposes waits in **Photos**, **Clean up**, **Proposed**, for you to approve.
- `favourite --off` takes photos out of Favourites.
- `edit --cover 0.1,0.2,0.3,0.05` hides a part: how far from the left and the top it starts, how wide and how high it is, each from 0 to 1. `--text` and `--sticker` put something on, `--at` says where.
- `collage` arranges the photos for you. `--of <collage>` changes one you have. `collages --templates` and `collages --sizes` list what you can choose, and `stickers` lists the stickers.
- `cutout` keeps what you selected as a sticker, and prints its name.
- `get` and `export` take `--format jpeg`, `png`, `tiff` or `avif`, and `--size` for the longer side in pixels. Your own photos stay as they are.

`list` shows each photo's id, and `albums` shows each album's. `fonts` lists the fonts text can be set in.
