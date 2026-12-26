---
title: commonty computer
section: Command line
order: 227
description: List your computers and open a shell on one.
---

See your computers, and log in to one with your system's own ssh. Your key stays in the app, which signs each login.

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## computer list

```text
commonty computer list
```

Lists your computers.

**Prints:** One computer a line: its name, its state, and the login and address, as `user@address`.

**Changes nothing.**

## computer ssh

```text
commonty computer ssh <name> [<command>...]
```

Opens a shell on a computer, or runs one command there. What follows the name goes to ssh as it is. Not on Windows yet.

**Prints:** What ssh prints. It ends with ssh's exit code.

**Makes a change.** A program you allowed only to read is refused.

## computer connect

```text
commonty computer connect <name>
```

Carries standard input and output to a computer's SSH port. `ssh` runs it for you when it can reach the computer only through the app.

**Prints:** What the computer's SSH server sends.

**Makes a change.** A program you allowed only to read is refused.

## Exit codes

- `0`: done.
- `1`: not done. Standard error says why, after `commonty:`.
- `3`: this service is off for programs, or its app is off. The message names the setting.
- `computer ssh` ends with ssh's own code: the remote command's, or 255 when ssh could not connect.
