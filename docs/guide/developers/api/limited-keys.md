---
title: Limited keys
section: Programs
order: 272
description: What a limited key can do, how long it lasts, and what happens when you stop it.
---

A limited key lets one program do a few chosen things, in your name, for a time.

Today keys are for [buckets](../s3/index.md). Everything else needs no key: the app knows the program itself, as [Programs and Commonty](index.md) explains.

## What you choose

You make a key in the app, under **Files**, **Buckets**. [Address and keys](../s3/address-and-keys.md) shows how. You choose:

- **What it reaches:** one bucket, or only the names in it that start with a text you give.
- **What it may do:** read, add, replace, delete.
- **Whether it asks:** you can have it wait for your yes before it replaces or deletes.

A key lasts 30 days and may store 10 GiB.

## What a key looks like

| Part | Looks like | Secret |
| --- | --- | --- |
| The access key | `CMTY`, then 16 capital letters and digits | No. It names the key. |
| The secret | `cmty_sk_`, then 46 letters and digits | Yes. The app shows it once. |

The fixed beginning is there so that programs which look for leaked secrets can find one.

## What holds for every key

- **It is never more than you.** A key does only what you could do yourself.
- **It can't be changed.** To give a program more or less, make a new key and stop the old one.
- **It can't make keys**, share anything, change settings or remove a bucket.
- **It works on the computer that made it**, while the app is unlocked.
- **Stopping it works at once.** What the program has already read, it has.

## Keep one safe

- Give each program its own key, so you can stop one without the others.
- Put the secret in an environment variable or the program's own settings, never in a repository.
- If a secret may have got out, press **Replace** beside the key under **Files**, **Buckets**. The old one stops, and the new one may do the same.
