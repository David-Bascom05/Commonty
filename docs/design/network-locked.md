# The private network while Commonty is locked

A design, not built. It is built once a second reader has agreed to it.
What it adds to: [compute.md](compute.md), Networking.

David expects the network to stay up when Commonty is closed or locked, as
other private networks do. So it does, on a person's own devices, unless they
turn that off. An organisation's network ends at a lock.

Today it cannot: the network runs on the transport, whose key is the device's
own, and a lock drops that key and closes both.

## A stolen, locked laptop

Today whoever takes a locked laptop reaches nothing with it. With this they
reach, while it is on and online, until the owner removes it from another
device:

- every open port of the owner's computers, sites, databases and game servers,
  and of their other devices. What asks for a login still asks for it. **What
  asks for none is open to the thief**: a database without a password, a page
  that trusts the network.
- the devices in the owner's home that were switched on for the network, once
  those exist: the printer, the camera, the NAS.
- the game servers of other people that the owner may join.
- the names of all these.

They do not reach files, photos, mail, passwords, Git, the account, or an
organisation's network, and cannot log in with Commonty's SSH key: all of
those need the device's own key, which stays locked.

The thief must get at the laptop's network while it is locked: by its own
programs if the screen is open or they know the system's password, else by
what the locked system lets a stranger do. A laptop whose disk is not
encrypted can be started from another system: see Where the key lies.

What the owner does: Settings, Devices, remove the laptop. Every box and
device then refuses it within minutes, whether the laptop is on or not. Who
does not want this risk turns the switch off.

## The key

Each device makes a **network key**: a fresh Ed25519 key, used as a transport
key for the private networks and nothing else. It is not derived from the
device key, and the device key is not derived from it.

The unlocked app signs a record (`kept::Rec::NetKey`):

- the account, the device key, the network key or none, and a number;
- signed by the device key, over a domain of its own;
- signed by the network key too, so that nobody can claim a key they do not
  hold.

A node takes it by the rules invite lists already follow: both signatures
strict, no weak key, the highest number wins and is kept as a mark on disk. A
key that is any account's device key, any box's key, or another device's
network key is refused.

**It counts only while the device is in its account's newest chain**, at the
root the users log holds, and the account is live there. Nothing else is asked
to end it: when the device goes from the chain, its network key goes with it,
by the same step that makes the networks (`records::networks`).

**On open connections too.** A newer chain makes new networks; `Router::set`
closes every connection whose key no longer carries a node, and the packets of
one not yet closed are checked against the networks in force one by one
(`rules::admit`).

The key is replaced at the first unlock after 7 days, so that a copy somebody
made of it ends there. Addresses come from names, not keys, so what is
connected through the network goes on.

## What takes it, and what does not

| Who | The network key gets |
|---|---|
| a box, its private networks | its own node's packets, checked one by one |
| a box, the networks' records | those of its own networks, read only |
| a box: storage, the feed, converting, copies | refused |
| a box: what a computer is doing, a game server's runner, scanning a home | refused |
| a box's Git, mail and every other service | refused: they know device keys and SSH keys |
| a box's relay | carried, as a key with no other right |
| the owner's other devices and players' servers | its own node's packets |
| the Workers: storage, users, control | refused: they check device keys |

Two of these are changes, not what the code does already:

- `link.rs` lets a key known only by the networks ask what a computer is
  doing (`compute_now`) and talk to a game server's runner (`game`), and
  `compute_now` asks only whether the key carries one of the owner's nodes. A
  network key would pass there. Both must ask for a **device key of the
  chain**, and refuse a network key by name.
- The records come over the feed, which refuses a network key. They get a
  protocol of their own, `commonty/net-records/1`: the box sends the records
  of the networks that key is on, then each newer one. Nothing can be sent up
  it, and it carries no names of files or notices.

**The relay** lets a key in by the account chain it shows. A network key shows
the chain and its signed record. The relay serves it while the chain names the
device and the record is the newest it holds, sweeps every few seconds as it
does now, and counts it as the member's own traffic. A relay forwards to any
key and cannot tell protocols apart; the far end refuses, as for guests.

## An organisation's network ends at a lock, on both sides

A network key carries a node on two kinds of network only: its owner's own,
and those of game servers a person owns. On an organisation's network, and on
those of an organisation's game servers, the node is carried by the **device
key** alone. That is in the records' rule every node computes for itself, so
the organisation's computers and the other members' devices refuse the network
key whatever the laptop's software does.

At a lock the app drops the device key and closes its transport. The far side
sees the connection end; if it does not (the laptop lost its network at that
moment), it times out as any connection does, and nothing new can be opened,
since no program has the key.

A computer that is on both an organisation's network and a person's does not
join them: a node sends and is heard on each of its networks apart, as now.

## Two carriers for one node

On those two kinds of network a device's node has two carriers: its network
key and its device key. A packet is taken from either and from no third. It is
sent to the network key where the far side knows it, else to the device key.

This is for the change-over. A box or device of an earlier release does not
know the record and keeps the device key, which answers while the app is
unlocked, as today. Nothing stops working; what is new works once both ends
have the release. The rule and its proof (`rules::admit`,
`proofs/model/Network/Admission.lean`) change from one carrier to a set of
two.

## Where the key lies

It must open with nobody there, and not on another machine.

| System | Kept | Moved to another machine |
|---|---|---|
| Linux with a TPM | sealed by the TPM, without a PIN, to the state of secure boot (PCR 7) | does not open |
| Windows with a TPM | sealed by the TPM's platform key | does not open |
| Android | the hardware keystore, usable while locked | does not open |
| Mac | the login keychain, this device only | does not open; to be tried on a real Mac |
| no TPM or keystore | not kept: held in memory from an unlock | nothing to move |

In the last case the network stays up through a lock, and ends when the
computer restarts, until the next unlock. The Devices page says so there. We
do not write the key to a plain file or to a store a password opens elsewhere.

What this does not stop, plainly:

- The key is in the service's memory while it runs: no TPM we know of does the
  handshake for us. A program running as the same user, or as the
  administrator, can take it, and use it until the next replacement or the
  removal.
- The same laptop started from another system. Sealing to secure boot's state
  stops a system started with secure boot off or with other keys, not every
  signed one. An encrypted disk is what protects here.
- A firmware update may change that state. Then the key does not open, and the
  next unlock makes a new one; the person sees nothing.

## What runs

A small service, the same program started as `network-service`. It alone runs
the router, the interface and the forwards on the two kinds of network, locked
or not, so nothing changes hands at a lock.

- **It has its own folder** and reads that alone: the sealed network key, the
  networks' records, the boxes' addresses, the forwards. It is started without
  the app's folder: on Linux as a systemd user unit that has the app's data
  made unreachable, on Android as the VPN service in a process of its own. It
  holds no other key, and has no call that takes one.
- **The app talks to it over a local socket** that takes the same user only
  (checked by the kernel's word on the peer). It can ask: the state; a forward
  added or ended; a connection to a name and port, which the app's own SSH
  uses; end. It cannot ask for the key.
- Linux: from login to logout. Making the interface still asks once, through
  polkit. Android: a foreground service with the system's own notice, and
  "always-on" if the person sets that in Android. Windows and Mac: the
  service of the network driver, built with it.
- **Records while locked**: placements last 36 hours, so the service keeps
  reading them from the person's boxes. If it hears from none for 36 hours,
  computers and sites drop off its networks, as they do now.

## Lock and removal: what the person sees

One switch in Settings, Devices, on this device's row: **"Keep the private
network on while locked"**, on.

| | Private network | Organisations | Forwards |
|---|---|---|---|
| Lock, or the idle lock | stays | ends | stay, those to an organisation end |
| Close the window, quit | stays | ends | stay, those to an organisation end |
| Lock, with the switch off | ends | ends | end |
| Log out of the computer, shut down | ends | ends | end |
| Remove this device | ends for good | ends | end |

- **The Lock menu item** says what stays: "Lock. Your private network stays
  on." With the switch off, or no network, it is "Lock".
- **The lock screen** says "Private network on" with "Turn off". Turning it
  off needs no PIN: it only takes away. It is off until the next unlock.
- **Sign out.** I found no such action for the account in the app today, only
  Lock and removing a device. If one is made it ends the network: it signs a
  higher number with no key, deletes the key, and stops the service, and its
  words say so. A device is removed from another one, never from itself; once
  it hears that it was, it deletes the key too.
- **Turned off**: the service stops and the key is deleted at once, and the
  app signs a higher number with no key.

### Forwards while locked

A forward on 127.0.0.1 stays, as the network does. The Devices page names
each: "127.0.0.1:53211 to dev.ann.internal, port 22", with "Stays open while
locked" and a way to end it.

Any program on that computer can use a forward, and so can another person
logged in to it, since 127.0.0.1 belongs to the whole computer. That is so
today while Commonty is unlocked; now it is so while it is locked.

## Removing a device ends it within minutes

1. The owner removes the laptop on another device. The account's new chain is
   written to their boxes.
2. Each box reads the chains on its disks every 5 minutes at most
   (`usersEvery`) and passes a newer one on to the other boxes and to
   whoever is connected, at once.
3. Each node that has it makes its networks anew, without the laptop: open
   connections close, and the relay's next sweep drops the key.

The laptop has no part in this, so it may be off. When it comes back, every
box refuses it.

**The limit**: a device or box that is itself cut off from every box does not
hear of the removal until it is back. A thief could reach such a device only
directly, on the same local network.

The wait of a day (or a week) after a removal is the sign-in's, at the users
Worker (accounts.md). The device leaves the chain the moment it is asked
(`Manage::Revoke` in `app/device/src/account.rs`), and the network goes by the
chain, so it does not wait.

## Threats, each with its test

| Threat | What stops it | Test |
|---|---|---|
| the network key used on storage, the feed, converting, copies, a game's runner, what a computer is doing | refused by protocol and by key | every protocol a box offers is tried with it |
| the network key used at the storage, users and control Workers, or Git | they know device keys | a signed request to each, refused |
| a removed device's key, while its sign-in still waits its day | its device is not in the chain | refused when it dials, and an open connection with a running transfer ends |
| the laptop off while it is removed, then back | the others hold the newer chain | the same, with the laptop stopped first |
| an old record said again, after the switch was turned off or the key replaced | the mark on disk | refused, also after a restart |
| a record signed by another device, another account, or without the network key's own word | both signatures | each refused, nothing changed |
| a network key claimed that is a device's, a box's or another device's | refused | each |
| the key on an organisation's network while locked | the rule gives it no node there | a peer refuses its packets, with the laptop's software changed to send them |
| an organisation's connection left open at a lock | the device key and its transport end | the far end sees it end |
| the sealed key copied to another machine | the TPM | another TPM (swtpm) does not open it |
| the service reads the app's data, or holds another key | its own folder, the unit's limits | started beside a full account, it cannot open one file of the app's |
| another user of the computer talks to the service | the kernel's word on the peer | refused |
| the records read by a network key tell of others' things | only its own networks' | compared with what its device may read |
| a box says nothing of a removal | the other boxes and the users log's signed head; a hostile box alone cannot restore a key elsewhere | two boxes, one silent |

Not covered: a hostile box that carries the owner's own computers can go on
letting a removed laptop reach those. It could already do that with them
whatever we do here.

## Releases

1. A box release: the record, the records' protocol, the relay's check, the
   two refusals in `link.rs`. Harmless alone.
2. The app, Linux and Android first. It makes a network key only once one of
   the person's boxes says it knows the record.
3. Windows and Mac, with their network driver.

No Worker release that I found.
