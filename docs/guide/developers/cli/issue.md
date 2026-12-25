---
title: commonty issue
section: Command line
order: 222
description: Issues from a terminal, answered as JSON.
---

Open, read and change issues, in your own repositories (`notes`) and in other members' (`bo/tool`).

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## issue list

```text
commonty issue list <repo> [--state open|closed] [--search <text>] [--label <name>] [--author <name>]
```

Lists issues, newest first.

- `--state open|closed`: Which ones. Open, unless you say.
- `--search <text>`: Only those with this in the title, in capitals or not.
- `--label <name>`: Only those with this label.
- `--author <name>`: Only those by this member.

**Prints:** JSON: how many are `open` and `closed`, and the `items`.

**Changes nothing.**

## issue view

```text
commonty issue view <repo> <number>
```

Shows one issue with its comments.

**Prints:** The app's answer, as JSON.

**Changes nothing.**

## issue create

```text
commonty issue create <repo> --title <text> [--body <text>]
```

Opens an issue.

- `--title <text>`: Its title. Needed.
- `--body <text>`: Its text.

**Prints:** The app's answer, as JSON.

**Makes a change.** A program you allowed only to read is refused.

## issue comment

```text
commonty issue comment <repo> <number> --body <text>
```

Comments on an issue.

- `--body <text>`: The comment. Needed.

**Prints:** The app's answer, as JSON.

**Makes a change.** A program you allowed only to read is refused.

## issue edit

```text
commonty issue edit <repo> <number> [--title <text>] [--body <text>] [--add-label <name>] [--remove-label <name>] [--state open|done|notPlanned]
```

Changes an issue. Give at least one option.

- `--title <text>`: Its new title.
- `--body <text>`: Its new text.
- `--add-label <name>`: Add this label.
- `--remove-label <name>`: Take this label off.
- `--state open|done|notPlanned`: Close it (`done` or `notPlanned`), or open it again.

**Prints:** JSON: the app's answer to each change, one a line.

**Makes a change.** A program you allowed only to read is refused.

## Exit codes

- `0`: done.
- `1`: not done. Standard error has one line of JSON, `{"error":{"code":…,"message":…}}`. The `code` is `locked`, `denied`, `not_found`, `refused` or `failed`; [Exit codes and errors](errors.md) says what each means.
- `3`: Git is off for programs, or its app is off. The JSON is the same.
