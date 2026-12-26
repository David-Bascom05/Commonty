---
title: Your own albums
description: Make albums that only you see, and put photos in them.
---

Your own albums are under **Only yours** on the Albums page. An album that other people can see is another kind: see [Share an album](share-an-album.md).

## Make an album

1. Open **Photos**, then **Albums**.
2. Under **Only yours**, type a name and click **New album**.

The page shows each album with its first photo, its name and how many photos it holds. Clicking one of your own albums does not open it.

## Put photos in it

There are two ways:

- [Import a library](import.md): its albums come with it. One with the same name as an album you have joins it.
- Use the `commonty` command on a computer, as below.

## See and change what is in it

[Turn the command on](command-line.md#turn-the-command-on) first, and choose **Read and add** when the app asks.

1. Run `commonty photos albums` to see each album's id.
2. Run `commonty photos list` to see your photos' ids.
3. Add photos, take them out, or list what is there:

```
commonty photos album-add <album> <id> <id>
commonty photos album-remove <album> <id>
commonty photos list --album <album>
```

A photo can be in many albums. Taking it out of one leaves it in your library.

## Related

- [Use Photos from a terminal](command-line.md)
- [Share an album](share-an-album.md)
