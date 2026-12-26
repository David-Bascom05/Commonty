---
title: commonty photos
section: Command line
order: 226
description: Find, import, export and sort photos from a terminal.
---

Work with your photo library. When you allow a program Photos, you also choose whether it may add photos, and whether it reaches the whole library or only some albums. Photos and albums are named by their ids, which `list` and `albums` print.

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## photos list

```text
commonty photos list [--album <id>] [--from <date>] [--to <date>] [--search <text>] [--photos | --videos] [--favourites] [--limit <n>]
```

Lists photos and videos, newest first.

- `--album <id>`: Only this album.
- `--from <date>`: Taken on this day or later, as YYYY-MM-DD.
- `--to <date>`: Taken on this day or before, as YYYY-MM-DD.
- `--search <text>`: Only those with these words in their details.
- `--photos`: Only photos.
- `--videos`: Only videos.
- `--favourites`: Only favourites.
- `--limit <n>`: At most this many. 100, unless you say.

**Prints:** One a line: its id, when it was taken, `photo` or `video`, and its name. `(more: narrow it, or raise --limit)` on standard error when there are more.

**Changes nothing.**

## photos get

```text
commonty photos get <id> [<file> | -] [--edited | --screen | --grid] [--force]
```

Saves one photo: its original, under its own name, as `<file>`, or to standard output with `-`.

- `--edited`: As you edited it.
- `--screen`: A picture the size of a screen.
- `--grid`: The small picture the grid shows.
- `--force`: Replace a file already there.

**Prints:** Nothing, or the photo's bytes with `-`.

**Changes nothing.**

## photos import

```text
commonty photos import <file or folder>... [--album <id>]
```

Adds photos and videos, and every one in the folders you name. One already in your library is not added again. Dates, places and captions are read from the files Google Takeout puts beside each photo.

- `--album <id>`: Put them in this album too.

**Prints:** How many were added and how many were already there. A file that failed is named on standard error, and the command then ends with 1.

**Makes a change.** A program you allowed only to read is refused.

## photos export

```text
commonty photos export <folder> [--album <id>] [--from <date>] [--to <date>] [--search <text>] [--all] [--edited]
```

Saves many photos into a folder, which it makes. A name already taken gets a number, so nothing is replaced.

- `--album <id>`: This album.
- `--from <date>`: Taken on this day or later, as YYYY-MM-DD.
- `--to <date>`: Taken on this day or before, as YYYY-MM-DD.
- `--search <text>`: Those with these words in their details.
- `--all`: The whole library. The app asks first.
- `--edited`: As you edited them, not the originals.

**Prints:** How many were exported, and where to.

**Changes nothing.**

## photos albums

```text
commonty photos albums
```

Lists your albums.

**Prints:** One album a line: its id, how many photos it has, and its name.

**Changes nothing.**

## photos album-add

```text
commonty photos album-add <album> <id>...
```

Puts photos in an album, at most 1,000 at a time.

**Prints:** Nothing.

**Makes a change.** A program you allowed only to read is refused.

## photos album-remove

```text
commonty photos album-remove <album> <id>...
```

Takes photos out of an album. They stay in your library.

**Prints:** Nothing.

**Makes a change.** A program you allowed only to read is refused.

## photos trash

```text
commonty photos trash <id>...
```

Moves photos to Trash, at most 1,000 at a time.

**Prints:** How many were moved.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## Exit codes

- `0`: done.
- `1`: not done. Standard error says why, after `commonty:`.
- `3`: this service is off for programs, or its app is off. The message names the setting.
