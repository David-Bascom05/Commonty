---
title: Log in and run commands
section: Computers
order: 242
description: Open a shell, run one command, use its output and exit code, and keep a program running.
---

These examples use a computer named `workshop`. [Your first computer](first-computer.md) makes one.

## Open a shell

`commonty computer ssh workshop` opens a shell in your home folder on the computer. Leave it with `exit`.

In the app, **Open terminal** on the computer's page does the same. On Linux and macOS you choose where it opens, in a window on the desktop or in the app: open **Computers settings**, then **Access**.

## Run one command

```sh
commonty computer ssh workshop 'echo one > notes.txt; cat notes.txt'
```

```text
Warning: Permanently added 'workshop.ann.internal' (ED25519) to the list of known hosts.
one
```

Put the command in single quotes, so your own shell leaves it alone and the computer's reads it.

## Use its exit code

The command ends with the code the remote command ended with:

```sh
commonty computer ssh workshop 'exit 7'
echo "It ended with $?"
```

```text
It ended with 7
```

The code is 255 when ssh itself could not connect.

## Send it a script

A script on your device runs there without being copied first:

```sh
echo 'for n in 1 2 3; do echo "row $n"; done' > rows.sh
commonty computer ssh workshop bash -s < rows.sh
```

```text
row 1
row 2
row 3
```

## Give ssh an option

What follows the computer's name goes to ssh as it is. Put ssh's own options before the command:

```sh
commonty computer ssh workshop -o ConnectTimeout=10 cat notes.txt
```

```text
one
```

An option before the name doesn't work: the name comes first.

## Keep a program running after you leave

A program you start in a shell ends with that shell. Start it in `tmux`, which stays:

1. On the computer, install it: `nix profile install nixpkgs#tmux`.
2. Run `tmux`, and start your program inside it.
3. Press Ctrl+B, then D, to leave it running. `tmux attach` goes back to it.

It runs until the computer stops or restarts.

## If something goes wrong

- `Computers is off for programs on this computer`: turn on **Computers** in **Settings**, **Developer settings**, under **Services**.
- `Permission denied (publickey)`: log in from the device you made the computer with. A computer lets in only that device's key.
- `REMOTE HOST IDENTIFICATION HAS CHANGED`: after **Reset system** the computer has a new identity, and ssh refuses it because it remembers the old one. If you did reset it, make ssh forget the old one, with your own computer's address:

```sh
ssh-keygen -R workshop.ann.internal
```

If you didn't reset it, don't log in until you know why it changed.
