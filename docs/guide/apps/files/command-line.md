---
title: Add, fetch and delete files
description: Use the commonty command on a computer to move files in and out.
---

You get files from your computer into Files, and back, with one command each. This is for Windows, macOS and Linux, not phones.

## Turn the command on

Do this once on each computer.

1. Open the menu at the top right, choose **Settings**, then **Developer settings**.
2. Switch on **Let programs on this computer use Commonty**.
3. Type your PIN if asked, and click **Turn on**.
4. Under **Services**, switch on **Files**.

The first time a program uses Files, the app asks you. Check the program's path, then choose **Allow**, or **Deny**.

## Add a file

```
commonty files put report.pdf
commonty files put report.pdf Work/2026/report.pdf
```

The second form chooses the name in Files. A `/` in the name makes folders. Putting a file under a name that exists replaces it.

## See what is there

```
commonty files list
commonty files list Work/
```

Each line is the size in bytes, the time and the name.

## Search

```
commonty find garden wall
commonty find invoice --in files,mail
```

This looks in Files, Mail and Photos, or only in those after `--in`. Each needs its own switch under **Services**, and asks you the first time. Each line is the app, the id, the date, the title and what stands under it.

## Fetch a file

```
commonty files get Work/2026/report.pdf
commonty files get Work/2026/report.pdf copy.pdf
commonty files get Work/notes.txt -
```

The first form writes `report.pdf` in the folder you are in, over any file of that name there. A `-` prints the file instead.

## Delete a file

```
commonty files delete Work/2026/report.pdf
```

The app asks you before it deletes, unless you allowed the program everything. The file goes to **Trash** in Files, where you can [put it back](arrange.md).

## If something goes wrong

- The command does not run: Commonty must be open and unlocked, and both switches above must be on. Open a new terminal after turning it on.
- You chose **Deny** by mistake: lock Commonty, unlock it and run the command again.
- The file is not found: names are exact, capitals included. Run `commonty files list` to copy the name.

## Related

- [Find and open a file](find-and-open.md)
- [Give a program storage with a bucket](buckets.md)
- [Your files as a folder on Linux](file-manager.md)
