---
title: Build an app
section: Build an app
order: 280
description: What an app in Commonty is made of, what it gets for free, and where to start.
---

Photos, Mail and Pages are apps inside Commonty. This part is for whoever wants to build another.

## Before you start

An app is part of Commonty's own source, built and released with it. There are no plug-ins, and nothing to install an app from somewhere else. To build one you work in a copy of [Commonty's repository](https://github.com/David-Bascom05/Commonty), in Rust and JavaScript.

If you want a program that uses Commonty from outside, read [Programs and Commonty](../api/index.md). That is less work.

## What an app is made of

| Part | Where | What it does |
| --- | --- | --- |
| The app itself, a Rust crate | `app/<name>` | Reads, saves and answers the screen |
| Its screen | `app/web/screens/<name>` | Shows, and asks the app |
| What a box does for it, if anything | `core/<name>` | Rules and services on the boxes |

## What you don't build

The device gives every app the same tools. They encrypt what you save and keep it while there is no connection. They bring it to the person's other devices, and they lock.

## Read next

1. [A small app, line by line](example-app.md): Notes, which saves what you type
2. [The device's tools](device.md): what you call to save, read and work behind the screen
3. [The wall](the-wall.md): what an app must not use, and what happens when it goes wrong
4. [Screens and the UI kit](screens.md)
5. [Shared spaces](shared-spaces.md): what families and organisations have together
6. [Add it to Commonty](add-it.md): every file to change, and the checks
