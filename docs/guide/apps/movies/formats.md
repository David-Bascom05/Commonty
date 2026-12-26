---
title: Fix a film that does not play
description: Which files play everywhere, which need converting, and where that happens.
---

Most MP4 files play on every device. Other kinds, such as many MKV and AVI files, are converted while you watch. The file in your library is not changed.

## What converts a film

- One of your own boxes, when it is on.
- Or the computer you are watching on, if it runs Linux and has `ffmpeg`.

Without either, a film that needs converting does not play. For a film in a [shared library](share.md), only the computer you are watching on can do it.

## What the player says

- It cannot play this file: nothing you have can convert it now. Turn on your box, or [add one](../../your-boxes/add-a-box.md). Then close the player and play the film again.
- "Can't convert safely on this device": `ffmpeg` is on this computer, but nothing here can keep it contained, so it was not started. For a film of your own, turn on your box.
- The conversion stopped: the file may be damaged, or the box went away. Play it again.

## Another way

Convert the file to MP4 yourself, with H.264 video and AAC sound. [Remove the film](remove.md) and add the new file.

## Related

- [Name your files so they are read right](name-files.md)
- [Play on a TV](tv.md)
