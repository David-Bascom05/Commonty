# The private network while Commonty is locked

A second reader agreed to it on 2026-12-28. Built, not released: the boxes'
side (Releases, 1), and the app's on Linux: it starts the service by itself
once everyone knows the record (The change-over). Android has the sealed key
and no service yet; Windows and Mac have neither. A device without the service
signs the record without a network key, so that it holds nobody else up.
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

- the account, the device key, the network key or none, a number, and an end;
- signed by the device key, over a domain of its own;
- signed by the network key too, so that nobody can claim a key they do not
  hold.

**It ends after 30 days.** Every unlock signs a new one with a new end, so a
device in use never meets it. A laptop not unlocked for 30 days is off the
network, on every box and device, without anybody doing anything.

**An old one never beats a newer one.** The number is the time it was signed,
in seconds, or one more than the last number **a box accepted**, whichever is
higher. Never one more than the last it signed: a device whose clock once ran
a year ahead signed a number every box refused, and would else have to go on
above it and be shut out for that year. A box says what it accepted by giving
back the record it holds. The app counts only one signed by this very device
and not more than a day ahead of its clock, so no box can push the number up.
When a box refuses a number as too far ahead, the app says that this device's
clock is wrong; once it is right, the next record is taken at once.

A record refused for its number is not gone: somebody who kept it could show it
when its time comes. The app remembers the highest it ever signed and signs
above it as soon as the clock gets there, and it replaced that record's key
long before (below). What is left: a thief with both that old record and a
copy of that old key, from that day until the device's next unlock, 30 days at
most.

A node takes only a higher
number than any it took for that device, keeps that mark on disk, and keeps it
after the record itself has ended. It refuses one numbered more than a day
ahead of its clock, or ending more than 30 days after its number. A node that
lost its marks can be told an old record at most until that one's own end,
and only while no box or device tells it the newer.

A node takes a record only with both signatures strict and no weak key. A key
that is any account's device key, any box's key, or another device's network
key is refused.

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

Three of these are changes, not what the code did already:

- `link.rs` lets a key known only by the networks ask what a computer is
  doing (`compute_now`) and talk to a game server's runner (`game`), and
  `compute_now` asks only whether the key carries one of the owner's nodes. A
  network key would pass there. Both must ask for a **device key of the
  chain**, and refuse a network key by name.
- After the change-over a device's packets come from its network key, but it
  still asks those two things by its own. So a node carries both keys
  (`rules::Node`): `carrier`, for packets, and `device`, for everything else.
  A box that holds nothing of the member lets the device key dial by the
  second, and refuses its packets
  (`after_the_change_over_packets_count_from_the_network_key_alone`).
- The records come over the feed, which refuses a network key. They get a
  protocol of their own, `commonty/net-records/1`: the box sends the owner's
  account chain and the records of the networks that key is on, then each
  newer one. Nothing can be sent up it, and it carries no names of files or
  notices.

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

## The change-over

An older box or device knows only device keys, and the service does not have
the device's. So the service does not start until everyone it must talk to
knows the new record. Until then **the app carries everything with the device
key, exactly as today**, to old and new alike: the network ends at a lock, and
nothing else is different. There is never a time when a device's node has two
carriers, or when a sender has to choose.

- **Who must know it**: the account's own devices, and each box that carries
  one of the person's nodes or a game server they join. Nobody else speaks to
  the device on these networks.
- **How a device says so**: the new app signs its record at its first unlock,
  with no network key in it. A device with a record knows the record.
- **How a box says so**: it answers on `commonty/net-records/1`. An older box
  does not have that protocol, and the dial fails.
- **The change**: once all of them do, the app makes its network key, signs it
  into its record, waits until its boxes answer that they hold that number,
  starts the service, and stops carrying those networks itself. A sender goes
  by the record it holds: with a network key in it, that key; without, the
  device key. One that has not heard yet sends to the device key for some
  seconds more. Those packets are lost and sent again, so a connection pauses
  once and does not end.
- **Back**: the app looks again at every sync. When one of them no longer knows
  the record (a box went back to the release before, a device was added with an
  older app), the app stops the service, signs a record without a network key
  and carries everything itself again. While Commonty is locked it cannot do
  that, and the device does not reach that one box or device until the next
  unlock.
- **Which boxes are asked**: those the networks' own rule would have carry one
  of the person's nodes, or the server they join, once this device has a
  network key. A box that has only an organisation's things is not asked, and
  holds nobody up.
- **Turned off meanwhile**: the switch wins over a change-over under way. A
  service that came up after it was turned off is ended, and the app carries
  everything as before.
- **The interface** passes from the app to the service, since only one program
  can hold it: the app lets go of it with the network, and the service tries
  each second until it is free.
- **A device whose own mark is far ahead**, signed while its clock was wrong,
  drops that mark itself and counts again from what its boxes accepted. It may
  do so for its own record only, never for another device's.
- **What is waited for is said**: the switch in Devices reads "Starts when Old
  phone has updated". A device that never will is removed there.

With four boxes and a few devices this lasts the days they take to update. The
rule that a node has one carrier, and its proof, stay as they are. The
organisations' networks stay with the device key for good.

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
  networks' records, the boxes' addresses, the forwards. On Linux the kernel
  holds it to that (Landlock, `app/network/src/limits.rs`), from before it
  reads anything: it opens no file of the app's or the person's, reads no other
  program's memory and starts no program. The files' limits say nothing of
  local sockets, so once its own is open it can make no other (seccomp,
  `app/network/src/limits/calls.rs`): no systemd or message bus acts for it.
  A system whose kernel cannot do that
  runs no service, and the network ends at a lock as before. (A systemd unit's
  limits would not do: many systems do not let a person's own unit have them.)
  On Android it is the VPN service in a process of its own. That process is the
  same app's to Android, so there the system would let it open the app's files.
  Its own code refuses (`app/network/src/own.rs`, on Linux too): it comes to
  every file by a plain name in its own folder, and does not start when that
  folder is not its own or holds a link, or another name for a file elsewhere.
  That is a promise of our code, weaker than the kernel's: a fault that let a
  stranger run code in the service would reach the app's files there. The
  device's key stays sealed by the keystore until the person proves it is them.
  It holds no other key, and has no call that takes one.
- **Without the hardware for the key** the app hands it over once, on the
  service's standard input as it starts it. It is in no file and no request.
- **The app talks to it over a local socket** that takes the same user only
  (checked by the kernel's word on the peer). It can ask: the state; a forward
  added or ended; a connection to a name and port, which the app's own SSH
  uses and which ends with the app's side of it, so at a lock; end. It cannot ask for the key.
- **How it is started, on Linux.** The unlocked app starts it at the
  change-over, as a scope of the person's systemd session (`systemd-run --user
  --scope`), so it outlives the app and ends at the logout. Where
  systemd is told to let a person's programs run on after it (linger), the
  service sees that they have no session left and ends by itself, within some
  10 seconds; its key stays with the hardware. No unit file is
  installed: after a restart of the computer the app, which starts at login
  and stays locked, starts it again where hardware kept the key
  (`Drive::begin`). A person who turned the app's own start at login off has
  the network back when they open Commonty. Without systemd there is no
  service, and the network ends at a lock as before. A service of another
  release than the app's is started anew by the app's next sync.
- Linux: from login to logout. Making the interface asks through polkit once
  after each start of the computer, as today. The service cannot ask, since it
  starts no program: the unlocked app does, and the service opens the interface
  as soon as it is there. So between a restart and the first unlock the forwards
  work and the interface does not.
- Android: a foreground service in a process of its own (`NetworkVpn`, Vpn.kt),
  with the system's own notice. It goes on when Commonty is swiped away, and
  Android starts it again if it had to end it. After a restart of the phone it
  is back when the person opens Commonty, or at once where they turned Android's
  "Always-on VPN" on for Commonty. Its folder is a part of the app's, since
  Android gives an app one place. It can ask nobody: the unlocked app asks for
  the VPN once, and until that is allowed the service carries the forwards
  alone, as it does when another app takes the VPN. The key is the keystore's
  or there is no service: Android keeps what a service is started with, so a
  key is never handed over so.
- **Android has one VPN at a
  time** (decided by David, 2026-12-28): with the switch on, a person's own
  networks have it, and organisations' networks work inside Commonty only. The
  Network page says so on an organisation's network on a phone: "On this phone
  it works inside Commonty only, while your private network stays on." With the
  switch off an organisation's network may have the VPN as before. Windows and Mac: the
  service of the network driver, built with it.
- **Removals while locked.** The service asks every box of the owner for the
  account's chain over `commonty/net-records/1`: at its start, when a
  connection is made anew, and every 5 minutes; a box also sends a newer one at
  once. It believes no box: it checks the chain itself, by the rule every
  device and box uses (`account::newer`), takes only one that goes on from the
  one it holds, and makes its networks from it.
  - It writes the newest to its own folder, whole and flushed, **before** it
    acts on it, and starts from that one. So a restart does not bring a
    removed laptop back.
  - One box that is silent, or shows an old chain, changes nothing: any other
    box is enough to hear of a removal, and an older chain is never taken.
  - A kept chain that cannot be read is not taken for none: the service does
    not start until the next unlock, when the app gives it the chain anew.
  - A chain without this very device ends the service and deletes its key.
- **Records while locked**: placements last 36 hours, so the service keeps
  reading them from the person's boxes. If it hears from none for 36 hours,
  computers and sites drop off its networks, as they do now.

## Lock and removal: what the person sees

One switch in Settings, Devices, on this device's row: **"Keep the private
network on while locked"**, on.

**Each person is told once** (decided 2026-12-28): at the first unlock after
the network has changed over on one of their devices, the app says in one
sentence, with that switch beside it, "Your private network now stays on while
Commonty is locked." That it was said is kept with the account, so no second
device says it again. It is said when it starts, not when the app updates.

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
  off needs no PIN: it only takes away. The service stops and the key is
  deleted at once, but **the other side is told only at the next unlock**: the
  record without a key needs the device key, which is locked. Until then, or
  until the record's 30 days end, a copy of the key that somebody already took
  still works. Removing the device ends that within minutes.
- **SSH.** Sessions the app opened itself (its terminal, and programs that log
  in through it) end at a lock: they are logged in with Commonty's SSH key.
  A program with a key of its own, over a forward or the interface, goes on.
- **Sign out.** I found no such action for the account in the app today, only
  Lock and removing a device. If one is made it ends the network: it signs a
  higher number with no key, deletes the key, and stops the service, and its
  words say so. A device is removed from another one, never from itself; once
  it hears that it was, it deletes the key too.
- **The switch turned off**, which is done unlocked: the service stops and the key is deleted at once, and the
  app signs a higher number with no key.

### Forwards while locked

A forward on 127.0.0.1 stays, as the network does. The Devices page names
each: "127.0.0.1:53211 to dev.ann.internal, port 22", with "Stays open while
locked" and a way to end it.

### Other people on the same computer

Whoever else is logged in to that computer, and every program of theirs,
reaches the network too, whether it is locked or not:

- **joined through the system: the whole network**, every name and every open
  port on it, not only the forwards. An interface belongs to the whole
  computer, not to one person's login.
- in the app only: the forwards, since 127.0.0.1 belongs to the whole computer
  too.

That is so today while Commonty is unlocked. Now it is so while it is locked,
until the person logs out of the computer. The switch in Devices says it when
the network is joined through the system: "Everyone who uses this computer
reaches your network."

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
| the network key used on storage, the feed, converting, copies, a game's runner, what a computer is doing | refused by protocol and by key | `a_network_key_gets_the_networks_and_nothing_else_a_box_offers` |
| the network key used at the storage, users and control Workers, or Git | they know device keys | a signed request to each, refused |
| a removed device's key, while its sign-in still waits its day | its device is not in the chain | refused when it dials, and an open connection with a running transfer ends |
| the laptop off while it is removed, then back | the others hold the newer chain | the same, with the laptop stopped first |
| a device's clock runs a year ahead, then is set right | numbers count from what a box accepted | `a_number_comes_from_the_clock_and_from_what_a_box_accepted_never_from_a_wrong_clock`, `one_signed_ahead_is_outdone_when_the_clock_gets_there` |
| the network is turned off while it changes over | the switch is looked at before and after the service starts | `turned_off_while_it_changes_over_it_is_off` |
| what the switch says is damaged on the disk | off, until the person turns it on; the damaged file is kept beside | `it_is_on_until_turned_off_and_what_cannot_be_read_is_left_alone` |
| a change-over that fails half way: a box not told, no service | all as it was: the device key carries, the forwards are the app's again | `a_change_over_that_does_not_work_leaves_all_as_it_was_and_the_switch_ends_it_at_once` |
| the app keeps the interface, and the service never has it | the interface goes with its network | `an_interface_is_let_go_with_its_network` |
| a box names a number the device never signed, or one far ahead | only this device's own record counts, a day ahead at most | the first of those two |
| the locked service does not hear of a removal, or forgets it | it asks every box, checks the chain itself, keeps the newest on disk | `a_removed_device_is_refused_whichever_box_is_silent_and_after_a_restart`, `damaged_files_start_nothing_and_no_older_ones_are_taken_for_them` |
| an old record said again, after the switch was turned off or the key replaced | the mark on disk | `an_old_network_key_never_comes_back`: refused, also after a restart, and after the newer one has ended |
| a laptop kept locked for good, never reported | the record's end | off every node after 30 days, open connections too |
| a record that would last for ever | number and end checked against the clock | one from the future, and one with a longer life, refused |
| an older box or device during the change-over | the app carries with the device key | a network of old and new nodes: all reach each other before, during and after, and again when one box goes back; the app and its service: `the_networks_change_over_when_all_have_updated_stay_through_a_lock_and_come_back` |
| a record signed by another device, another account, or without the network key's own word | both signatures | each refused, nothing changed |
| a locked device's record shown to a relay by another key, after its removal, or after a newer one | the chain, the record's own word, the highest number seen | `a_relay_carries_a_network_key_while_its_device_is_listed_and_no_newer_is_known` |
| a network key claimed that is a device's, a box's or another device's | refused | each |
| the key on an organisation's network while locked | the rule gives it no node there | a peer refuses its packets, with the laptop's software changed to send them |
| somebody puts this person on their game server's list while Commonty is locked, and nobody can ask them (games.md) | the service joins the person's own game servers and those the unlocked app wrote down by their yes; a yes taken back is heard within seconds, and a box of a server not said yes to is not asked anything | `anothers_game_server_is_joined_while_locked_only_by_the_persons_yes`, `the_networks_change_over_when_all_have_updated_stay_through_a_lock_and_come_back` |
| an organisation's connection left open at a lock | the device key and its transport end | the far end sees it end |
| the sealed key copied to another machine | the TPM | `a_key_kept_alone_opens_on_this_tpm_and_while_secure_boot_is_as_it_was` |
| the service reads the app's data, or holds another key | its own folder, the kernel's limits (Linux) | `it_reaches_no_file_of_the_apps_and_starts_no_program`; by its own code alone, as on Android: `its_own_code_opens_nothing_of_the_apps_where_the_kernel_would_let_it`, `the_services_code_has_no_other_way_to_a_file` |
| the app starts the service with something of its own still open: the TPM, a file | it is handed its standard input and nothing else | `it_is_handed_nothing_the_app_has_open` |
| somebody who took over the service asks another program to act for them: the person's systemd starts any program without limits, their message bus reaches the rest | once its own socket is open the service makes no other local socket (seccomp), has no way round that (io_uring), and no use of keys the kernel keeps for others | `it_reaches_no_file_of_the_apps_and_starts_no_program`: a socket beside its folder answers under the files' limits alone, and is refused after |
| Commonty opened from inside another AppImage starts that one with the key | an AppImage's own path counts only where the running program lies in its mount | `it_starts_itself_again_and_no_appimage_it_was_opened_from` |
| the person signs out, and systemd is told to let their programs linger | the service looks every 10 seconds whether they still have a session | `network-locked` |
| what works in a test does not in a person's real session | a real login, systemd and TPM: locked, closed, signed out, restarted, removed | `network-locked` (`tests/network/locked.py`) |
| another user of the computer talks to the service | the kernel's word on the peer | the socket is `commonty_agent::ipc`'s, tested there |
| the app and the service both want a phone's one VPN, and take it from each other in turn | the app keeps off the system from before the service starts until it has the networks back | `what_the_app_is_on_itself_is_in_the_app_alone_while_the_phones_vpn_is_anothers`, `a_change_over_that_does_not_work_leaves_all_as_it_was_and_the_switch_ends_it_at_once` |
| the records read by a network key tell of others' things | only its own networks' | `a_box_tells_a_network_key_of_its_networks_and_of_its_removal` |
| a box says nothing of a removal | the other boxes and the users log's signed head; a hostile box alone cannot restore a key elsewhere | two boxes, one silent |

Not covered: a hostile box that carries the owner's own computers can go on
letting a removed laptop reach those. It could already do that with them
whatever we do here.

## Releases

1. A box release: the record, the records' protocol, the relay's check, the
   two refusals in `link.rs`. Harmless alone.
2. The app, Linux and Android first. It says with its first record that it
   knows it, and changes over by itself (The change-over).
3. Windows and Mac, with their network driver.

No Worker release that I found.
