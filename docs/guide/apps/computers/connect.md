---
title: Connect to a computer
description: Open a terminal from the app, or with one command.
---

![One computer, with how to connect](one.png)

## From the app

Open the computer and click **Open terminal**. It opens in a window on your desktop.

To have it in the app instead, on macOS and Linux, click **Computers settings** on the Computers page and set **Open terminal in** to **The app**. Without a terminal program on the computer, it always opens in the app.

## Open a website or program

On macOS and Linux you can open what runs on the computer, such as a site you are building, without making it public.

1. Open the computer and click **Open website or program**.
2. Click **Open** beside it. It opens in your browser. For anything else, such as a database, click **Copy address** and use that on this device.
3. If it is not in the list, type its number under **Another port** and click **Open**.

It stays open until you click **Disconnect** or Commonty locks.

## Open its desktop

On macOS and Linux you can use a computer with windows and a mouse.

1. Open the computer and click **Open desktop**.
2. The first time, click **Install desktop**, unless you made the computer with one. It takes a few minutes and about 1 GB of the computer's disk.

What is open there stays open when you leave the page or Commonty locks. **End desktop** closes all of it.

To bring text over, copy it here, click **Paste text**, then paste it there. The other way, copy it there and click **Copy text**. There is no sound.

## From your terminal

On macOS and Linux, turn the command on as for [Files](../files/command-line.md), switching on **Computers** in **Settings**, under **Services**. Then:

```
commonty computer list
commonty computer ssh <name>
commonty computer ssh <name> uname -a
```

The app asks before it lets `ssh` sign in.

Every device of your account opens your computers. One you made with an earlier version opens on your other devices once the device you made it on has been on, with the computer running.

## If something goes wrong

- It will not open: the computer must show as running. Commonty must be open and unlocked.

## Related

- [Stop, reset and delete](manage.md)
