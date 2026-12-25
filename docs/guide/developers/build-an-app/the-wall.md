---
title: The wall
section: Build an app
order: 283
description: What an app may use, what it may not, and what core does when an app goes wrong.
---

Commonty has two sides. **Core** is what must not break: accounts and keys, storage, the network, updates, and the device's lock. **Apps** are what a person opens. The wall between them means a mistake in an app costs that app's screen, and not somebody's data.

It is there for honest mistakes. It doesn't defend against an app written to do harm: every app runs in the same process, and can read all the person's files.

## The rules

- **Whatever can hold the only copy of something is core.** Your app hands its text to the device, and says "Saved" once the device has it.
- **Core never uses an app, and an app never uses another app.** What two apps need goes into core.
- **What a person sees is gone at a lock.** Keep it in the sitting's memory, never in a `static`.
- **Threads belong to a sitting.** Start each with `behind`, so a lock ends it.
- **Never trust what comes from outside:** mail, files, web pages, other members, boxes.

A test checks the second, third and fourth rule by reading your source:

```text
python3 -B .github/tests/test_layers.py
```

When it fails it says what to do. Don't add your app to its lists of exceptions.

## When your app goes wrong

| Your app | What the device does |
| --- | --- |
| Panics when it is told of something | Leaves it out, and goes on with the others |
| Doesn't come back from being told | Waits 2 seconds, or 10 behind the screen, then goes on without it |
| Doesn't come back from a lock | Ends the whole of Commonty after 10 seconds. What was typed is on the disk first |
| Saves on every key | Writes once a second, the newest text |
| Saves more than 1 MiB as one text, or outside its own folder | Refuses |
| Keeps a long change to storage open | Reads and saves go on. Other apps' changes wait until it ends |
| Uses up the memory, or crashes the process | Nothing. All of Commonty goes with it |

So do slow work behind the screen, keep changes to storage short, and never wait inside `forget`.
