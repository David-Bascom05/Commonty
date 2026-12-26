---
title: commonty mail
section: Command line
order: 225
description: List, read and send mail from a terminal.
---

Read your mail, and send plain text to other members.

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## mail list

```text
commonty mail list [--unread] [--sent] [--spam] [--label <label>] [--search <text>] [--limit <n>]
```

Lists your mail, newest first.

- `--unread`: Only what you have not read.
- `--sent`: What you sent.
- `--spam`: What is in Spam.
- `--label <label>`: Only mail with this label.
- `--search <text>`: Only mail with these words.
- `--limit <n>`: At most this many.

**Prints:** One message a line: `*` when unread, its id, date (UTC), who it is from, and its subject.

**Changes nothing.**

## mail read

```text
commonty mail read <id>
```

Shows one message.

**Prints:** Who it is from and to, its date and subject, then its text, then the name of each attached file.

The message counts as read afterwards. Nothing else changes.

## mail send

```text
commonty mail send --to <member> --subject <subject> [--confirm <username>]
```

Sends plain text to another member. The text is read from standard input, at most 200 KB.

- `--to <member>`: Who it is to. Needed.
- `--subject <subject>`: Its subject. Needed.
- `--confirm <username>`: When `--to` is an alias: the member it reaches. Without it the command names that member and sends nothing.

**Prints:** Nothing.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## Exit codes

- `0`: done.
- `1`: not done. Standard error says why, after `commonty:`.
- `3`: this service is off for programs, or its app is off. The message names the setting.
