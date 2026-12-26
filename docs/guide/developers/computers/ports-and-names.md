---
title: Ports and names
section: Computers
order: 244
description: Open a web server that runs on your computer, and reach one computer from another.
---

A computer takes no connections from the internet. You reach it, and what runs on it, through your own login or your private network.

## Open its port on your device

Say a web server on `workshop` listens on port 8000. This makes it answer on your device's port 8080:

```sh
commonty computer ssh workshop -N -L 8080:localhost:8000
```

Leave it running and open `http://localhost:8080`. Ctrl+C ends it. `-L` is ssh's own: your port, then where the computer should connect, then the port there. `-N` means no command.

Let the server on the computer listen on `localhost`. It needs no wider address for this.

## Open your device's port on the computer

`-R` goes the other way. A program on the computer that connects to its own port 5432 reaches port 5432 on your device:

```sh
commonty computer ssh workshop -N -R 5432:localhost:5432
```

## Names

Every computer has a name on your private network:

- `workshop.ann.internal`: the computer `workshop` of `ann`.
- `workshop.internal`: the same, from your own computers.

`commonty computer list` prints the full name. It stays the same when the computer restarts. The names work on your computers. On your own device they work once you turn on **Join through the system** in **Settings**, **Network**; `commonty computer ssh` works either way.

## One computer from another

Your computers are on one private network, so `barn` can find `workshop` by name:

```text
ping workshop.internal
```

NixOS keeps every port but 22 closed, on the private network too. To reach a server on another computer, open its port there. This lasts until that computer restarts:

```text
for t in iptables ip6tables; do sudo $t -I nixos-fw -p tcp --dport 8000 -j nixos-fw-accept; done
```

Then the server must listen on more than `localhost`. It is reached by your own devices and computers, and nobody else.

## A public address

There is none yet: a computer can't be given a web address that others can open.
