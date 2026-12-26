---
title: Save copies to a folder
description: Get your photos out of Photos as files, one or all of them.
---

You save copies with the `commonty` command on a computer. [Turn it on](command-line.md#turn-the-command-on) first.

## Save one photo

```
commonty photos get <id>
commonty photos get <id> photo.jpg
```

`commonty photos list` shows each photo's id. The first form uses the photo's own name, in the folder you are in. You get the original, byte for byte. It never writes over a file unless you add `--force`.

## Save many

```
commonty photos export holiday --album <album>
commonty photos export summer --from 2025-06-01 --to 2025-08-31
commonty photos export everything --all
```

The first word is the folder they go into. It is made if it is not there. A name that is taken gets a number, so nothing is replaced. With `--all`, the app asks you first. It also asks after each 1,000 originals a program takes.

Hidden photos and those in Trash are left out. [Unhide](hidden.md#bring-one-back) or [restore](trash.md#get-it-back) them first if you want them too.

## Save the edited version

```
commonty photos get <id> --edited
commonty photos export holiday --album <album> --edited
```

A photo you edited comes as a JPEG with the edit in it. Others come as they are.

## If something goes wrong

- An export stopped part way: run it again into a new folder. In the same folder you would get second copies.
- It says the file is already there: give another name, or add `--force` to replace it.

## Related

- [Use Photos from a terminal](command-line.md)
- [Edit a photo](edit-a-photo.md)
