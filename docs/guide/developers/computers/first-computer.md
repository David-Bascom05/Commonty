---
title: Your first computer
section: Computers
order: 241
description: Make a computer, log in, run a web page on it and open that page on your laptop.
---

In this tutorial you make a computer, log in to it from your terminal, start a small web server on it, and read its page from your own device.

You need a terminal that can use Commonty, with **Computers** turned on: [Set up a terminal](../start/set-up.md) shows where. You also need `ssh`, which Linux and macOS have already. Logging in doesn't work from Windows yet.

## 1. Make it

1. In the app, open **Computers** and choose **New computer**.
2. Name it `workshop`. NixOS is the only image for now.
3. Leave the cores, memory and disk as they are, or make them smaller.
4. Under **Runs on**, choose **My hardware only** if you have a box that can host computers. With **Any box** it may run on another member's box, which is less secure than your own.
5. Choose **Create**.

Its page says **Starting**, then **Running**. If the window says **No room right now**, [Limits](limits.md) says what a box needs.

## 2. Find it from the terminal

```sh
commonty computer list
```

```text
workshop             running   ann@workshop.ann.internal
```

That is its name, its state, and your login and its address.

## 3. Run a command on it

```sh
commonty computer ssh workshop echo "Hello from the workshop"
```

```text
Warning: Permanently added 'workshop.ann.internal' (ED25519) to the list of known hosts.
Hello from the workshop
```

The first line is ssh remembering this computer. It says so once.

There was no key to make and no password. Your key stays in the app, which signs each login.

Leave the command out, `commonty computer ssh workshop`, and you get a shell on the computer. Type `exit` to leave it.

## 4. Put a page on it

```sh
commonty computer ssh workshop 'mkdir -p site && echo "The beans are up" > site/index.html'
commonty computer ssh workshop ls site
```

```text
index.html
```

## 5. Serve it, and open it here

This starts a web server on the computer, and carries your device's port 8080 to it for as long as it runs:

```sh
commonty computer ssh workshop -L 8080:localhost:8000 'cd site && nix run nixpkgs#python3 -- -m http.server --bind localhost 8000'
```

The first run downloads Python. When it says `Serving HTTP`, open `http://localhost:8080` in your browser and read `The beans are up`. Press Ctrl+C in the terminal to stop.

Nobody else can open that page. It went from your browser, through your own login, to the computer.

## 6. Stop it

On the computer's page in the app, choose **Stop**. A stopped computer keeps its disk and uses no cores or memory. **Start** brings it back.

## Next

- [Copy files and code](files.md) onto it
- [Install software](system.md) that stays
- [Reach what runs on it](ports-and-names.md)
