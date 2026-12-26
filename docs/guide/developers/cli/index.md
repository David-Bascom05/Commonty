---
title: Use the command line
section: Command line
order: 210
description: What the commonty command does, how it asks you, and where each command is explained.
---

`commonty` lets you, your scripts and your tools use the Commonty app from a terminal. The app does the work. The command holds no key and signs in to nothing, so it works only while the app is open and unlocked.

## The commands

- [commonty git](git.md): repositories, workflows, runs, releases, packages, caches, secrets.
- [commonty pr](pr.md), [issue](issue.md) and [queue](queue.md): pull requests, issues and the merge queue.
- [commonty files](files.md): list, get, put and delete files.
- [commonty mail](mail.md): list, read and send mail.
- [commonty photos](photos.md): find, import, export and sort photos.
- [commonty computer](computer.md): list your computers and open a shell on one.

Cloning and pushing use git itself: see [Your first repository](../git/first-repository.md).

`commonty` on its own prints a list of them.

## What a program may do

The first time a program uses a service, the app asks you. A program is your terminal, your editor or your script's interpreter, not each command it runs. With **Allow** you choose one of these:

- **Ask every time**: each run asks, even to read. Photos asks only the first time, then before risky steps.
- **Allow reads only**: reading works. Every change is refused.
- **Allow, ask before risky steps**: the usual choice. Deleting, making public, merging and sending mail ask each time.
- **Allow everything**: nothing asks.

The reference marks each command with what it does: changes nothing, makes a change, or asks first.

You see every program in **Settings**, **Developer settings**, **Programs**. **Stop** beside one ends its connections and makes it ask again.

> **Allowing a terminal allows what you run in it.** A script you start from an allowed terminal has the same rights. Read a script before you run it.

## With a key

A program can use `commonty git`, `pr` and `issue` with a [limited key](../api/limited-keys.md#a-key-for-repositories) instead, for the repositories you chose. The app then doesn't ask: the key says what the program may do.

## What the command can't do

Some things are only in the app: devices, passkeys, members, invites, boxes, your PIN and your recovery key. No command reads your passwords.

## Next

- [Install the command](install.md)
- [Examples](examples.md)
- [Exit codes and errors](errors.md)
