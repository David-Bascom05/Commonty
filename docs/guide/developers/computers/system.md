---
title: Install software, or reset the system
section: Computers
order: 245
description: The image a computer starts from, installing programs, what a reset keeps, and Trash.
---

## What it starts with

NixOS is the only image for now. It has git, curl, vim, tar and an SSH server. You are its administrator: `sudo` asks for no password, because there is none.

## Install a program

On the computer, for yourself:

```text
nix profile install nixpkgs#nodejs
```

Search for others at [search.nixos.org](https://search.nixos.org/packages). To use a program once without installing it:

```text
nix run nixpkgs#cowsay -- "Water the beans"
```

A project's own `flake.nix` works too, with `nix develop`.

## Two disks

- The system disk holds NixOS and every program you install. It is a quarter of the size you chose, at least 8 GB and at most 32 GB.
- The rest is `/home`: your files.

`df -h / /home` on the computer shows how full each is, and so does the computer's page.

## Reset the system, keep your files

When the system is broken, or its image has a newer version, start it afresh:

1. Open the computer's page in the app.
2. In the menu with the dots, choose **Reset system, keep my files**.
3. Choose **Reset system**. If the computer was running, it starts again by itself.

Everything in `/home` stays. Programs you installed go, those from `nix profile` too, so install them again. ssh then says that the computer's identity changed: [Log in and run commands](ssh.md) shows what to do.

## Delete, restore, purge

- **Delete**, in the same menu, stops the computer and moves it to Trash, at the bottom of **Computers**.
- **Restore** brings it back, stopped.
- **Purge** erases its disks. Nothing brings them back.
