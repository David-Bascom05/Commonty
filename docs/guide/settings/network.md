---
title: Network
description: Reach your computers and game servers from other programs on this device.
---

Your computers, sites and game servers are on private networks. Open **Settings**, then **Network** to see yours, with the devices and servers on each.

## Let every program reach them

A game or a browser needs this to open an address that ends in `.internal`.

1. Under **This device**, beside **Join through the system**, click **Turn on**.
2. Read what it allows, and click **Allow**.
3. Allow it when your system asks.

**Turn off** ends it. Windows and macOS do not offer this, and the row says "This device joins in the app". Use a forward there.

## Forward one port

This brings one port of one server to this device, for a program that can open `localhost`.

1. Under **Forwards**, type the server's **Name**, such as `db.blog.internal`, and its **Port**.
2. Click **Forward**.
3. Open the `localhost` address in the list.

To end it, click **Remove** beside it.

## If something goes wrong

- A forward says it waits for the name: check the name, and that the server is running.

## Related

- [Connect to a game server](../apps/games/connect.md)
- [Connect to a computer](../apps/computers/connect.md)
