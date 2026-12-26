---
title: Connect to a computer
description: Open a terminal from the app, or with one command.
---

![One computer, with how to connect](one.png)

You connect from Linux or macOS, on the device that made the computer.

## Once on each device

1. Open the menu at the top right and choose **Settings**, then **Developer settings**.
2. Switch on **Let programs on this computer use Commonty**.
3. Type your PIN if asked, and click **Turn on**.
4. Under **Services**, switch on **Computers**.

## From the app

1. Open **Computers** from Home and click the computer.
2. Click **Open terminal**. It opens in a window on your desktop.
3. If the app asks whether the program may use Commonty, choose **Allow**.

You are signed in as yourself, with no password. You can use `sudo` there.

## In the app itself

1. On the Computers page, click **Computers settings**.
2. Click **Access**.
3. Set **Open terminal in** to **The app**.

From now on **Open terminal** shows the terminal in the app. If your desktop has no terminal program, it opens there without this.

It keeps running while you look at other pages, and **Open terminal** brings you back to it. **Close terminal** ends it, and so does locking Commonty.

To copy, mark text with the mouse and press `Ctrl+Shift+C`. To paste, press `Ctrl+Shift+V`. On a Mac, these are `⌘C` and `⌘V`. A right click has both too.

## From your own terminal

Under **Connect** is the command, with a **Copy** button. It is on the computer's card too. These work as well:

```
commonty computer list
commonty computer ssh <name>
commonty computer ssh <name> uname -a
```

The first lists your computers. The last runs one command and comes back.

## If something goes wrong

- The app tells you to turn on Developer settings first: follow the steps at the top.
- No terminal opens: the app says why. Copy the command and run it in a terminal of your own.
- "8 terminals are open; close one first": the app holds no more than 8. Open one of the others and click **Close terminal**.
- The connection fails: the computer must say **Running**, and Commonty must be open and unlocked.
- "Permission denied": you are on another device than the one that made it.
- ssh says the host identification has changed, after a [reset](reset.md): run `ssh-keygen -R` with the computer's address, which is at the bottom of **Connect**.

## Related

- [Start, stop and restart](manage.md)
