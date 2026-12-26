---
title: Use other music apps with your songs
description: Let a Subsonic app on a Linux computer play the music you keep in Commonty.
---

An app that works with Subsonic servers can play your songs, if it runs on the same computer as Commonty. This works on Linux.

Such an app can read all your music and keep its own copies. Those copies are outside Commonty's encryption.

## Turn it on

1. Open **Music** and click **Music settings**.
2. In **Settings**, under **Subsonic apps**, type your **Device PIN** and click **Turn on**.
3. In the other app, add a server. Copy in the **Address**, **User name** and **Password** shown here. Some apps take the **API key** instead.

Only apps on this computer can reach it. While Commonty is locked, they cannot look through your music.

## If the app does not trust the address

1. Type your **Device PIN**.
2. Beside **Trust this computer's certificate**, click **Trust**.
3. Connect from the other app again.

## Cut off every app

- **Turn off** stops the server. The login stays the same for when you turn it on again.
- To end every app's access for good, type your **Device PIN** and click **Replace** beside **New address and login**. Apps you still want need the new ones.

Neither takes back copies an app has already made.

## If something goes wrong

- **Not on this system yet**: this computer does not run Linux.

## Related

- [Play from your own music server](servers.md)
