---
title: Connect to a computer
description: Open a terminal from the app, or with one command.
---

![One computer, with how to connect](one.png)

## From the app

Open the computer and click **Open terminal**. It opens in a window on your desktop.

To have it in the app instead, on macOS and Linux, click **Computers settings** on the Computers page and set **Open terminal in** to **The app**. Without a terminal program on the computer, it always opens in the app.

## From your terminal

On macOS and Linux, turn the command on as for [Files](../files/command-line.md), switching on **Computers** in **Settings**, under **Services**. Then:

```
commonty computer list
commonty computer ssh <name>
commonty computer ssh <name> uname -a
```

The app asks before it lets `ssh` sign in.

## If something goes wrong

- It will not open: the computer must show as running. Commonty must be open and unlocked.

## Related

- [Stop, reset and delete](manage.md)
