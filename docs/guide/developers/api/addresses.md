---
title: Local addresses
section: Programs
order: 273
description: What the app listens on, who can reach it, and the addresses a program can use.
---

Nothing here can be reached from another computer.

| Address | What answers | When |
| --- | --- | --- |
| `http://127.0.0.1:41731` | Your buckets, as S3 | Unlocked, once you have a bucket |
| `http://127.0.0.1:41732` | Your repositories, for git and the `commonty` command [with a key](limited-keys.md#a-key-for-repositories) | Unlocked, once you have a key for a repository |
| A private socket, or a named pipe on Windows | The `commonty` command and git | **Let programs on this computer use Commonty** is on |
| `commonty://ann/garden` | A repository, for git | The same |
| `workshop.ann.internal` | Your computer `workshop`, for [SSH](../computers/ssh.md) | It is running |

## The socket

- On Linux: `$XDG_RUNTIME_DIR/commonty/agent.sock`.
- On a Mac: in your own temporary folder.
- On Windows: a named pipe.

Only programs running as you can open it, and the app checks which program is asking.

Use the `commonty` command and not the socket itself. What goes over the socket changes between versions, and the app refuses a command from another version. What the command takes and prints is written down in [Commands](../cli/index.md).

`COMMONTY_AGENT` tells the command to use a socket somewhere else. It is for tests.

## Commonty in a container

By itself, nothing in a container reaches the app. The socket isn't in it, and `127.0.0.1` is the container itself. Do the work with Commonty outside, and hand the files in.
