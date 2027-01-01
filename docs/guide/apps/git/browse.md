---
title: Read files
description: Open folders and files in the app, on any branch.
---

You read files in the app and change them with `git` on a computer.

## Open a file

1. Open a repository. **Code** shows its files, each with the last commit that changed it.
2. Click a folder to go in. The `..` row goes back up.
3. Click a file to read it.

If the folder has a README, it shows under the files. **About**, on the repository's first page, has its description, and its licence, releases, languages and contributors where it has them.

3D parts, pictures, tables and KiCad files of your own [open as what they are](previews.md).

## Find a file by name

1. Type part of its name or folder in **Go to file**.
2. Click a match, or press Enter to open the first one.

To search inside files, use [the search box](search.md).

## Look at another branch

1. Click the button with the branch's name.
2. Type in **Find a branch** if the list is long, and click a branch.

## In a file

- **Copy file** copies all of it.
- **Raw** shows it as plain text. **Lines** goes back.
- **History** lists the commits that changed it.

## If something goes wrong

- **Only the start of this file is shown.**: the file is over 1 MB. [Clone the repository](clone.md) to read all of it.
- Only a size shows, with a word that it is not text or is too big: the app cannot show it. Clone the repository to open it.
- **More files are loading…**: a large repository is still coming in. The list fills by itself.
- **No file matches**: check the spelling, and that you are on the right branch.

## Related

- [See what changed](history.md)
- [Search code and repositories](search.md)
