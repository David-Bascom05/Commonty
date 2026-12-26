---
title: Programs and Commonty
description: The ways a program can use Commonty, and which one to choose.
---

There is no Commonty server on the internet to send requests to. Your programs talk to the Commonty app on the same computer, and the app does the rest with keys only it has.

## Choose a way in

| Your program wants to | Use | How you let it in |
| --- | --- | --- |
| Read or change repositories, files, mail or photos | The `commonty` command: [Call it from a program](from-a-program.md) | You allow the program in the app, once. Python and Node are asked about at each run |
| Push and fetch code | `git`, with `commonty://` addresses: [Push your code](../../apps/git/first-push.md) | The same |
| Use git with a password, or a few repositories without being asked | git at a local address, or the command: [A key for repositories](limited-keys.md#a-key-for-repositories) | A limited key |
| Store many files, or use a program that speaks S3 | A bucket's S3 address: [Buckets](../s3/index.md) | A [limited key](limited-keys.md) |
| Run commands on your computer in Commonty | `commonty computer ssh`: [commonty computer](../cli/computer.md) | The first way |

Use the command without a key whenever you can. The app knows the program by its file, so there is no secret to store or lose.

## Look something up

- [Limited keys](limited-keys.md): what a key can do, how long it lasts, and what no key can do
- [Local addresses](addresses.md): what listens where
- [Errors](errors.md): every kind of error, in one place

## What no program can do

Some things happen only in the app, with you there: signing in, devices, PINs and recovery keys, members and invites, boxes, settings, and making keys. No command or key does them, whatever you allow. Passwords are not open to programs either.

A program can't use Commonty while the app is locked or closed.
