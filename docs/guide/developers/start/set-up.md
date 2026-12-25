---
title: Set up a terminal
section: For developers
order: 201
description: Turn on Developer settings, run your first command, and keep a file in Commonty.
---

At the end of this page your terminal can use Commonty, and you have put a file in and taken it out again. You need the Commonty app on this computer, signed in. Phones have no terminal, so this is for Linux, macOS and Windows.

## 1. Let programs use Commonty

1. In the app, open **Settings**, then **This device**. If **Developer settings** isn't in the list on the left, turn it on there.
2. Open **Developer settings** and turn on **Let programs on this computer use Commonty**. The app asks for your PIN.
3. Under **Services**, turn on **Files** and **Git**. Every service starts off.
4. Open a new terminal, so it finds the new `commonty` command.

## 2. Run your first command

Make a small file and put it in Commonty:

```sh
echo "Water the beans on Friday" > garden.txt
commonty files put garden.txt
```

The app now asks whether your terminal may use Files. Choose **Allow**. The command waits for you, then goes on. It asks this once for each program and service.

List your files:

```sh
commonty files list
```

```text
          26  2026-06-11 10:00  garden.txt
```

You see the size in bytes, the date in UTC, and the name.

## 3. Take the file out again

```sh
commonty files get garden.txt copy.txt
cat copy.txt
```

```text
Water the beans on Friday
```

## If something goes wrong

- `commonty: command not found`: open a new terminal. [Install the command](../cli/install.md) says where it lives.
- `Commonty is not running, or programs on this computer may not use it`: open the app, and check step 1.
- `Files is off for programs on this computer`: turn on **Files** under **Services**.
- `Unlock Commonty to continue`: type your PIN in the app. The command goes on by itself.

## Next

- [Your first repository](../git/first-repository.md)
- [Examples](../cli/examples.md) for files, photos, mail and Git
