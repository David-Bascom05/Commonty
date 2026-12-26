---
title: commonty pr
section: Command line
order: 221
description: Pull requests from a terminal, answered as JSON.
---

Open, read, review and merge pull requests. Name your own repository `notes`; name another member's `bo/tool` to read it, comment and review. You merge and queue only in your own.

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## pr list

```text
commonty pr list <repo> [--state open|closed] [--search <text>] [--label <name>] [--author <name>]
```

Lists pull requests, newest first.

- `--state open|closed`: Which ones. Open, unless you say.
- `--search <text>`: Only those with this in the title, in capitals or not.
- `--label <name>`: Only those with this label.
- `--author <name>`: Only those by this member.

**Prints:** JSON: how many are `open` and `closed`, and the `items`.

**Changes nothing.**

## pr view

```text
commonty pr view <repo> <number>
```

Shows one pull request with its comments and reviews.

**Prints:** The app's answer, as JSON.

**Changes nothing.**

## pr create

```text
commonty pr create <repo> --title <text> --head <branch> [--base <branch>] [--body <text>] [--draft]
```

Opens a pull request in your own repository, from a branch you have pushed.

- `--title <text>`: Its title. Needed.
- `--head <branch>`: The branch with the changes. Needed.
- `--base <branch>`: The branch to merge into. `main`, unless you say.
- `--body <text>`: Its text.
- `--draft`: Open it as a draft.

**Prints:** The app's answer, as JSON.

**Makes a change.** A program you allowed only to read is refused.

## pr comment

```text
commonty pr comment <repo> <number> --body <text> [--path <file> --line <n> [--start <n>] [--old] | --reply <comment id>]
```

Comments on a pull request: on the whole of it, on lines of a file, or in reply to a comment on lines.

- `--body <text>`: The comment. Needed.
- `--path <file>`: The file, for a comment on its lines.
- `--line <n>`: The line, or the last of several.
- `--start <n>`: The first of several lines.
- `--old`: The line's number is in the file as it was before the change.
- `--reply <comment id>`: Answer this comment on lines.

**Prints:** The app's answer, as JSON.

**Makes a change.** A program you allowed only to read is refused.

## pr resolve

```text
commonty pr resolve <repo> <number> <comment id>
```

Marks a comment on lines resolved.

**Prints:** The app's answer, as JSON.

**Makes a change.** A program you allowed only to read is refused.

## pr diff

```text
commonty pr diff <repo> <number>
```

Shows what a pull request in your own repository changes, as git prints it. At most 4 MB: `truncated` says when there was more.

**Prints:** The app's answer, as JSON.

**Changes nothing.**

## pr review

```text
commonty pr review <repo> <number> approve | changes | comment [--body <text>]
```

Reviews another member's pull request: approve it, ask for changes, or only comment. You can't review your own.

- `--body <text>`: The review's text.

**Prints:** The app's answer, as JSON.

**Makes a change.** A program you allowed only to read is refused.

## pr edit

```text
commonty pr edit <repo> <number> [--title <text>] [--body <text>] [--add-label <name>] [--remove-label <name>] [--state open|done|notPlanned]
```

Changes a pull request. Give at least one option.

- `--title <text>`: Its new title.
- `--body <text>`: Its new text.
- `--add-label <name>`: Add this label.
- `--remove-label <name>`: Take this label off.
- `--state open|done|notPlanned`: Close it (`done` or `notPlanned`), or open it again.

**Prints:** JSON: the app's answer to each change, one a line.

**Makes a change.** A program you allowed only to read is refused.

## pr merge

```text
commonty pr merge <repo> <number> [--method merge|squash|rebase]
```

Merges a pull request, if the branch's rules allow it.

- `--method merge|squash|rebase`: How. `merge`, unless you say.

**Prints:** The app's answer, as JSON.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## pr queue

```text
commonty pr queue <repo> <number>
```

Puts a pull request in the merge queue.

**Prints:** The app's answer, as JSON.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## pr unqueue

```text
commonty pr unqueue <repo> <number>
```

Takes a pull request out of the merge queue.

**Prints:** The app's answer, as JSON.

**Makes a change.** A program you allowed only to read is refused.

## Exit codes

- `0`: done.
- `1`: not done. Standard error has one line of JSON, `{"error":{"code":…,"message":…}}`. The `code` is `locked`, `denied`, `not_found`, `refused` or `failed`; [Exit codes and errors](errors.md) says what each means.
- `3`: Git is off for programs, or its app is off. The JSON is the same.
