---
title: Limited keys
description: What a limited key can do, how long it lasts, and what happens when you stop it.
---

A limited key lets one program do a few chosen things, in your name, for a time.

Keys are for [buckets](../s3/index.md) and for [repositories](#a-key-for-repositories). Everything else needs no key: the app knows the program itself, as [Programs and Commonty](index.md) explains.

## A key for a bucket

You make it in the app, under **Files**, **Buckets**. [Address and keys](../s3/address-and-keys.md) shows how. You choose:

- **What it reaches:** one bucket, or only the names in it that start with a text you give.
- **What it may do:** read, add, replace, delete.
- **Whether it asks:** you can have it wait for your yes before it replaces or deletes.

It lasts 30 days and may store 10 GiB.

## A key for repositories

Use one for a program that wants a password for git, such as a build server or an editor on this computer. In the app, open **Git**, then **Settings** in the row at the top, then **Keys**. For one repository only, make it in that repository's **Settings**, under **Deploy keys**. You choose:

- **Repositories**: which ones it reaches, with all their branches. It can always read them.
- **Write**: push commits and make branches. **Replace history** and **Delete branches** are each one more choice.
- **Issues and pull requests**: open, edit and comment. No key merges or approves.
- **Releases** and **Packages**: publish and delete them.
- **Workflows**: push changes to workflow files. They run with the repository's secrets, so writing alone doesn't allow it.
- **Ends**: 30 days from now, unless you choose another day, at most a year away.

The app then shows the secret once, with lines to copy for git and for the `commonty` command. In git the access key is the user name and the secret is the password:

```text
git clone http://CMTYEXAMPLEKEY234567@127.0.0.1:41732/ann/garden.git
```

The command reads the key from two variables:

```text
export COMMONTY_KEY=CMTYEXAMPLEKEY234567:cmty_sk_PASTE-YOUR-SECRET-HERE COMMONTY_ADDRESS=http://127.0.0.1:41732
```

In that terminal `commonty git`, `pr` and `issue` then ask by the key, and `commonty://` addresses don't work. A key can't list your repositories, start workflows, or read or set secrets.

One push with a key is at most 2 GiB. Git LFS doesn't work at this address.

## What a key looks like

| Part | Looks like | Secret |
| --- | --- | --- |
| The access key | `CMTY`, then 16 capital letters and digits | No. It names the key. |
| The secret | `cmty_sk_`, then 46 letters and digits | Yes. The app shows it once. |

The fixed beginning is there so that programs which look for leaked secrets can find one.

## What holds for every key

- **It is never more than you.** A key does only what you could do yourself.
- **It can't be changed.** To give a program more or less, make a new key and stop the old one.
- **It can't make keys**, share anything, change settings, or remove a bucket or a repository.
- **It works on the computer that made it**, while the app is unlocked.
- **Stopping it works at once.** What the program has already read, it has.

## Keep one safe

- Give each program its own key, so you can stop one without the others.
- Put the secret in an environment variable or the program's own settings, never in a repository.
- If a secret may have got out, press **Replace** beside the key, under **Files**, **Buckets** or in the **Settings** of **Git**. The old one stops, and the new one may do the same.
