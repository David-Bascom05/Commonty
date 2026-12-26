---
title: Limits
section: Computers
order: 246
description: Sizes, how many, which boxes can host one, what the network refuses, and what isn't there yet.
---

## One computer

- **Name:** lowercase letters, digits and `-`, at most 40. No two of yours share one, those in Trash included.
- **Cores:** from a quarter to 64, in quarters.
- **Memory:** from 0.5 GB to 512 GB, in halves.
- **Disk:** from 16 GB to 1,024 GB, in whole GB.
- **Image:** NixOS.
- **GPU:** none.

What one box has free now can be less. **New computer** shows the most you can have.

## How many

At most 16, game servers and those in Trash included.

## Which boxes

A box can host computers when it has an Intel or AMD processor that can run virtual machines, and 12 GB of memory or more. It keeps 4 GB of memory for itself and gives the rest to computers, game servers and [workflows](../ci/index.md). It promises each core twice, as most computers are idle most of the time. A box with less memory keeps your files, but hosts none.

- **My hardware only:** your own boxes, and never another. These can hold at most half of the cores and memory of all your boxes together, stopped ones included.
- **Any box:** yours first, then other members'. On theirs you get 2 cores and 4 GB of memory in all, or as much as your own boxes have if that is more. What you run on your own boxes comes off that, and so do game servers and stopped computers on theirs. **Computers settings**, **Allowance** shows what is used and what is free.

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
