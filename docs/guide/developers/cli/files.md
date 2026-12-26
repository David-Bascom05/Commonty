---
title: commonty files
section: Command line
order: 224
description: List, get, put and delete files in Commonty from a terminal.
---

Read and write the files in your Files. A name is a path without a leading slash, such as `reports/june.csv`; there are no folders to make first.

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## files list

```text
commonty files list [<folder>]
```

Lists your files, or only those whose name starts with `<folder>`. End it with a slash to name one folder and no other.

**Prints:** One file a line: size in bytes, date (UTC) and name.

**Changes nothing.**

## files get

```text
commonty files get <name> [<file> | -] [--force]
```

Saves a file from Commonty: under its own name here, as `<file>`, or to standard output with `-`. A file already there stays as it is, and the command stops.

- `--force`: Replace a file already there.

**Prints:** Nothing, or the file's bytes with `-`.

**Changes nothing.**

## files put

```text
commonty files put <file> [<name>]
```

Puts a file into Commonty, under its own name or as `<name>`. One already there is replaced. A file is at most 4 GiB.

**Prints:** Nothing.

**Makes a change.** A program you allowed only to read is refused.

## files delete

```text
commonty files delete <name> [--dry-run]
```

Deletes a file.

- `--dry-run`: Say what it would delete, and delete nothing.

**Prints:** Nothing. With `--dry-run`, the file it would delete and its size in bytes.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## Exit codes

- `0`: done.
- `1`: not done. Standard error says why, after `commonty:`.
- `3`: this service is off for programs, or its app is off. The message names the setting.
