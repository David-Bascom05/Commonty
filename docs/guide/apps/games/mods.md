---
title: Add mods
description: Search for mods, put them on a server and switch them off again.
---

The owner and managers add mods, on servers whose game takes them:

![Mods found, each with Add](mods.png)

- from Modrinth: Minecraft Fabric, Forge, NeoForge, Paper and the Modrinth modpack
- from Thunderstore: Valheim (BepInEx), Valheim Plus and V Rising (BepInEx)
- from ficsit.app: Satisfactory

The plain Minecraft and Valheim servers take none, so pick one of these when you [start the server](start.md).

## Add a mod

1. Open the server while it runs, and click **Mods**.
2. Type a name in the search box and press Enter.
3. Click **Add** beside the one you want. Other mods it needs are added with it. For Satisfactory these include SML, the loader all its mods use.
4. Click **Restart** to use the change.

## Switch off or remove

Under **On this server**, click **Turn off** to keep a mod but not load it, and **Turn on** to load it again. **Remove** takes it off. Restart after each change.

## What players need

Players open the server and click **Mods**. The list is under **Install these to play**, or under **On this server** where they need nothing. A line above it says what they need:

- Satisfactory: the same mods, at the same versions as on the server. A program called Satisfactory Mod Manager puts them in. **Its page** beside a mod opens its page in the browser.
- Minecraft Fabric, Forge, NeoForge and modpacks, Valheim and V Rising: some mods. Each mod's own page says which.
- Minecraft Paper: nothing. Only the server needs the mods.

## If something goes wrong

- **Mods for this game can't be added here yet.**: start another server with one of the versions above.
- **This server's box takes mods for this game after its update.**: the box has an older version. Look again later.
- The list is empty: it shows only while the server runs. Click **Start**.
- "a mod by that name is already in": remove the old one first, then add it again.
- "different versions of": a mod already there does not go together with the new one. Nothing was added. Remove one of the two.
- "has no version for a server of this game version": the mod is not made for the version your server runs. Try it again after the mod has an update.
- It says the mod is larger than the 6 MB its box takes before its update: the box has an older version. Once it is updated, a mod can be up to 256 MB.
- The server fails after a new mod: [the console](console.md) usually says which one.

## Related

- [Stop, start and restart](manage.md)
- [Use the console](console.md)
