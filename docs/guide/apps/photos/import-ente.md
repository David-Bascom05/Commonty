---
title: Import from Ente
description: Bring over the originals of an Ente library, with albums and captions if you have its database.
---

This is for an Ente library you have the files of. You need, on a computer:

- the folders with the original photos and videos
- a records file, `results.jsonl`: a line for each file, with its Ente id, its owner, its title, its dates and its SHA-256
- for albums, favourites, captions and places: a dump of the Ente server's database, and your Ente master key

If you have only a folder of photos, [back up that folder](backup.md) instead.

## Steps

1. Open **Photos**, then **Import**.
2. Beside **Originals**, click **Choose folders** and pick the folders.
3. Beside **Records**, click **Choose file** and pick the records file.
4. For albums and the rest, choose the **Database dump** in the same way, and type the key in the field under it.
5. Click **Import from Ente**.

The key is used for this import only and is not kept. A file the records do not know still comes in, with its own date.

**Clear** forgets the files you picked.

## If something goes wrong

- "pick the Ente records (results.jsonl)": the import needs that file. Choose it and start again.
- "the key is not base64": copy the master key again, whole.
- For anything else, see [Import from Google Photos](import.md#if-something-goes-wrong): the page says the same there.

## Related

- [Your own albums](albums.md)
