---
title: Bring a world from another host
description: Upload a zip of a Minecraft, Valheim or Terraria world to your server.
---

This works on a computer, for the server's owner, for these games:

- Minecraft Java Edition: plain, Paper, Fabric, Forge, NeoForge and modpacks
- Valheim, with or without mods
- Terraria, plain or with tModLoader

## Steps

1. On the other host, zip the world's folder or files. Unpacked, the world can be up to 2 GB.
2. [Start a server](start.md) of the same game.
3. For Valheim and Terraria, set the world's name in the server's **Settings** to the name of the world's file, and save.
4. If the server is asleep, click **Start**.
5. Click **Worlds**, then **Upload a world**, and choose the zip.

The server restarts with your world. The world it had is kept as a backup.

## What the zip must hold

- Minecraft: one world folder, the one with `level.dat` in it. Paper's folders for the nether and the end can be beside it.
- Valheim: both files of the world, `.db` and `.fwl`.
- Terraria: the `.wld` file. For tModLoader, add the `.twld` file too.

## If something goes wrong

- There is no **Upload a world**: the game is not one of these, or the server is not yours.
- "no Minecraft world in that zip: it holds no level.dat": zip the world's own folder.
- "that zip holds more than one world: zip the one you want": leave the others out.
- It says the world is called something else: change the world's name in **Settings** to the one it says, then upload again.

## Related

- [Back up a world and go back to it](worlds.md)
