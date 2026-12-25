---
title: Limits
section: Computers
order: 246
description: Sizes, how many, which boxes can host one, what the network refuses, and what isn't there yet.
---

## One computer

- **Name:** lowercase letters, digits and `-`, at most 40. No two of yours share one, those in Trash included.
- **Cores:** from a quarter to 64, in quarters.
- **Memory:** 0.5 GB or more, in halves.
- **Disk:** from 16 GB to 1,024 GB, in whole GB.
- **Image:** NixOS.
- **GPU:** none.

What one box has free now can be less. **New computer** shows the most you can have.

## How many

At most 16, game servers and those in Trash included.

## Which boxes

A box can host computers when it has an Intel or AMD processor that can run virtual machines, and 12 GB of memory or more. It gives computers a quarter of its cores and a quarter of its memory. A box with less keeps your files as before, but hosts none.

- **My hardware only:** your own boxes, and never another. At most 60% of what a box gives computers can be held by these.
- **Any box:** yours first, then Commonty's own. There, all your computers together get 2 cores and 4 GB of memory. The room for game servers comes from the same amount.

## Network

Out to the internet, everything is open but:

- port 25. Send mail through a mail service, on port 465 or 587.
- the usual ports of mining pools (3333 to 3336, 4444, 14433, 14444, 45560 and 45700), and known pools.
- the home network the box is in, and the box itself.

From the internet, nothing comes in.

## Time

- When its box restarts, a computer that was running starts again.
- A change waits up to a day for a box that is away.

## Not there yet

- Copies of its disk on your other boxes, and moving to another box when one breaks.
- Ubuntu, Debian, Fedora and Windows.
- Changing a computer's cores, memory or disk after you made it.
- Logging in from a device other than the one that made it, and from Windows.
- Opening one in VS Code from the app.
- A public web address.
- Making, starting or stopping one from the command line. Use the app.
