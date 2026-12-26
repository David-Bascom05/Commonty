---
title: Connect from the game
description: Let your game reach the server, copy its address and join.
---

A server has an address on Commonty's private network, not on the internet. The game's computer must be on that network.

![A server's page, with its address](server.png)

## Let games use the network

You do this once on each computer or phone, on Linux and Android.

1. Open the menu at the top right and choose **Settings**, then **Network**.
2. Beside **Join through the system**, click **Turn on**.
3. Read what it says and click **Allow**. Your system then asks too.

Every program on the device can then reach your networks, not only games.

## Join

1. Open **Games** and click the server.
2. If it is asleep, click **Join** to wake it. Wait until it says running.
3. Beside **Address**, click **Copy**.
4. In the game, join by address and paste it. For some games, the page says where. Some games want the address and the port, the number after the colon, in two fields.

## On Windows and macOS

This is for members. Guests cannot do it.

There, only the app itself is on the network. It can pass one port on to a game that uses TCP, such as Minecraft Java Edition. Games that use UDP cannot connect this way.

1. Open the menu at the top right and choose **Settings**, then **Network**.
2. Under **Forwards**, put the server's address without the port in **Name**, and the port in **Port**.
3. Click **Forward**. The list shows an address that starts with `localhost`.
4. Join that address in the game.

## If something goes wrong

- The game finds nothing: the server must say running, Commonty must be open, and the network must be on as above.
- It says stopped, not asleep: joining does not wake it. The page says who can start it.
- The game asks for a password: ask the server's owner.

## Related

- [Invite members and make managers](invite.md)
- [Stop, start and restart](manage.md)
