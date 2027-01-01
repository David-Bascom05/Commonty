---
title: Reset a computer's system
description: Give a computer a fresh system and keep the files in its home folder.
---

Use this when the system is broken, or to get a newer version of it. The computer says so when you sign in, if there is one.

Everything in `/home` stays. Everything outside it is lost: programs you installed, settings in `/etc`, and files in other folders. Copy what you need into `/home` first.

## Steps

1. Open **Computers** from Home and click the computer.
2. Click **More**, the button with the dots, and choose **Reset system, keep my files**.
3. Click **Reset system**.

It shuts down and gets a new system. If it was running, it starts again.

## If something goes wrong

- ssh says the host identification has changed: the new system has a new key. Run `ssh-keygen -R` with the computer's address, which is at the bottom of **Connect**. Then connect again.
- The choice is not there: the computer is in **Trash**. [Restore it](delete.md#bring-it-back) first.

## Related

- [Connect to a computer](connect.md)
