---
title: Install the command
section: Command line
order: 211
description: Put commonty on your PATH, find where it lives, and take it away again.
---

The app brings the command with it. There is nothing else to download.

## Install

1. In the app, open **Settings**, then **Developer settings**.
2. Turn on **Let programs on this computer use Commonty**, and enter your PIN.
3. Under **Services**, turn on the ones you want to use.
4. Open a new terminal.

The app puts three programs in a folder of yours, and adds that folder to your PATH:

- `commonty`: the command.
- `git-remote-commonty`: lets git use `commonty://` addresses.
- `git-lfs-commonty`: lets Git LFS keep large files in Commonty.

The folder is `~/.local/bin` on Linux and macOS, and `%LOCALAPPDATA%\Commonty\bin` on Windows.

## Check it

With **Git** turned on under **Services**:

```sh
commonty git list
```

It prints your repositories. With none yet, it prints nothing.

## Update

The app updates the command when it updates itself. If a command says it is from another version of Commonty, open a new terminal.

## Take it away

Turn **Let programs on this computer use Commonty** off. The app takes the three programs and the PATH line away, and forgets every program you allowed. When you turn it on again, every service starts off.

## If a name is taken

If you already have a program called `commonty` in that folder, the app leaves it alone. **Developer settings** then says "Already taken by another program". Rename yours, then turn the switch off and on.
