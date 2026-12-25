# The operating system

Status: built in part. What is and is not yet is listed at the end.

This page covers what every box does before any service runs on it: boot,
disks, access, updates and health.

## Goals

- Boxes recover without anyone present.
- The fleet grows to other machines in other homes.
- It stays up as close to always as possible.
- Anyone can eventually join, and a hostile box cannot harm anything beyond
  what it was handed.
- No rented servers and no paid services.

**Admin boxes** are built. Boxes belonging to other people are designed under
Other people's boxes, and not built.

The OS knows nothing about placement, failover or storage across boxes. It
gives each box an identity and an owner, reports what the box has, and runs
what a signed release says.

## Hardware

- x86_64 or ARM. Nothing in the OS is tied to one of them.
- UEFI, Secure Boot with our own keys, TPM 2.0.
- Wired Ethernet, needed to unlock the disks at boot.
- At least 4 threads, 8 GB memory and a 128 GB system disk.
- Storing members' files needs at least 2 GiB of memory (storage.md, Bounded hardware work); a box below that is never given storage.
- Set to power on again after a power cut. Nothing on the machine says whether
  it is, so this is checked by hand; the installer reminds the admin.
- A box takes its whole disk: no desktop, no dual boot.

ARM counts as supported only once an ARM machine has installed, unlocked,
updated and rolled back. A Raspberry Pi has no TPM and is not covered for now.

## Build

- One OS definition for every box.
- A small facts file per box: disks, unlock, network.
- Services are NixOS modules beside the OS, in the same system and released,
  rolled out and rolled back with it, each turned on per box: by its facts
  now, by placement later. What every box shares is the base: boot, disks,
  unlock, access, updates, alerts.
- Adding a box changes no code.

## Disks

- ZFS with its own encryption. Each pool has one encrypted root holding
  everything, and a check fails if anything sits outside it.
- No RAID inside a box: storage keeps its copies across disks and boxes. The
  system disk is a pool of its own (`tank`); every other disk is a pool of its
  own too (`data0`, `data1`, ...), encrypted the same way, opened after boot
  and mounted at `/disks/<pool>`. Given more than one system disk, the first is
  the system's and the rest are data disks.
- A data disk that fails or is pulled out hurts only its own pool: the box
  keeps running and boots without it, the report says which pool is missing,
  and storage repairs its pieces elsewhere. Its readers and writers get errors,
  not a hang (failmode=continue), and storage stops touching it. A pool that
  lost its disk can never be unmounted or synced, so a box with one stops
  without touching it: once every service is down, the other filesystems are
  synced one by one and the box powers off or restarts straight away, within a
  minute (the `dead-disk` VM test).
- A data disk that comes back while the box runs is taken back without a
  restart. A udev event, and a timer every ten minutes, look only at the box's
  own data disks: a suspended pool is cleared; one the box booted without is
  imported from that disk alone and unlocked as at boot. It is then mounted and
  storage restarted, which treats the disk as after any restart: repair drops
  only copies that nothing still pins. A scrub then reads every block against
  its checksum. Nothing is formatted or forced. A disk brought back three times
  in a day is left out, and the report says so, as it does when a disk is there
  but does not answer, or ZFS will not let go of a suspended pool: a restart
  brings that one back (the `disk-back` VM test).
- Space is shared within the system pool, with some reserved so a full pool
  cannot stop services starting or an update installing.
- The system stays on disk between boots. It is not erased at each boot.
- Compressed swap in memory, none on disk.
- Encrypted copies sent off site are only trusted once restoring them has been
  tested.

Storage across boxes is a separate layer that runs on top of ZFS. It starts at
2 data + 1 parity, kept as one setting.

## Unlock

Admin boxes need two halves to make the disk key:

- one sealed in the box's TPM, released only under its own signed boot;
- one held by a Cloudflare Worker, released to that TPM only when the box
  appears to be at home, or after approval. A box marked stolen gets nothing.

What the TPM asks for is the Secure Boot state and the key that signed the boot,
not which kernel: a release with another kernel, signed on the box as every one
is, opens the disks too, and so does the one before it.

The signed boot is read from the TPM's SHA-256 measurements. Some older firmware
keeps only SHA-1 ones and cannot switch; such a machine uses those, the install
says so, and its file records it. Forging them would need a second preimage of
SHA-1, which no known attack gives, and the other half is still needed.

Home is the same internet address, or the same router behind the same internet
provider. The box reports its router, so the router alone proves nothing. The
Worker keeps none of the three, only keyed hashes of them under a key the box
derives from its TPM half and gives with each request ([addresses.md](addresses.md),
Unlock), so it never holds an address.

The Worker changes rarely and is separate from the other Workers. A running box
checks every ten minutes, and before it restarts itself, that it could unlock
again: its TPM still opens its own half under the boot it is running (the half
goes nowhere), and the Worker says it keeps the other half and would give it
(not marked stolen). It raises an alert if not, saying which. The recovery
key can open the disks without the Worker (see Recovery).

The early boot gets its network address automatically, so a box that moves can
still ask for approval.

**The TPM.** Whatever talks to the TPM (the unlock, enrolling, the report, the
rollout question, storage's vouching, systemd's own setup) does it from the first
CPU, one at a time. On AMD's processors with a GPU built in, the early boot
brings the GPU up (amdgpu, with its firmware) before it uses the TPM: one
firmware TPM (Ryzen 5 7520U, Insyde BIOS V1.28, started through ACPI)
corrupted what ran on its second core whenever the GPU driver had not brought
the GPU up, as in every early boot, and never once it had. The install's probe
records such a GPU among the box's early-boot drivers.

Between install and first boot the box opens with a one-time key held in its
TPM's own storage under no condition, because the signed boot it will be tied to
does not exist yet. It is never written to a disk. Until the box enrols, whoever
has the whole machine can open it. Enrolling replaces the disk key, so the
recovery copy changes too, and erases the one-time key from the TPM.

A data disk that is not there while the box enrols cannot be moved to the new
key then. The box keeps that disk's old key two ways on its boot partition:
encrypted to the recovery key (`recovery-<pool>.age`), and under a pad only the
box's two halves make (`left-<pool>`). Enrolling and the box's checks name the
disk, and the first hourly run that sees it, with the unlock service
answering, moves it to the box's key and removes both files.

## Access

- SSH on admin boxes, with a key held in the admin's laptop TPM behind a PIN,
  and the offline spare. The admin has root.
- Remotely, through a separate Cloudflare tunnel on each box, which no fleet
  service can change or delete. At home, over the local network.
- Over the network, keys only: no password login.
- Each admin box has its own keyboard password, for repair by someone standing at
  it. It does not work over the network.
- The firewall blocks incoming connections by default. At home only SSH is open;
  the tunnel connects outward. A service declares any port it needs.

## Secrets

- A secret is made on the box whenever possible, and never leaves it. The box's
  identity key and the key that opens its secrets file are made in its TPM.
- A secret sent to a box, such as its tunnel credential or keyboard password
  hash, is encrypted to that box alone, committed to the repository and
  delivered by a release.
- No secret is shared between boxes.
- The admin edits secrets with a key behind the laptop TPM PIN. The offline spare
  can open them too.
- The repository is public, so old ciphertext stays public. If a key that opens
  it leaks, every secret it covered is replaced, not just the key.

## Alerts

A box looks at itself every five minutes: a list of named checks, signed with
its TPM key, sent to a Cloudflare Worker of its own when the list changes and at
least every ten minutes besides. Each box in the admin's signed list has an
owner; addresses are the Worker's secret, never in the repository.

Only real problems are mailed, each once when it starts and once when it has
stayed mended for an hour (a check that comes and goes is one problem, and a
rollout it stops is mailed once, again after an admin resumes it), with a daily
reminder while it stays: a box silent for twenty minutes,
an update that failed or rolled back and a paused rollout, a disk or storage
problem, a box running on its battery, and the Cloudflare plan past half of a
free limit. Everything else (an
update, a restart that comes back well, a check that fails for less than eight
minutes, another service down, a reboot loop, the weekly summary) goes only to
the history admins read in the app. Admins choose mail or app-only for each kind
(the signed `alert-prefs` order); the defaults are as above.

A box whose settings name no other box storing with it asks the storage Worker's
signed list who does, and keeps the last list read with its time. "ONE COPY
ONLY" is said only of a list that was read and names no other box; a list none
of whose entries check out names none. A fetch that fails changes nothing: after
a day without a list the report says that the list of boxes could not be
fetched, a check of its own that never stops a rollout.

A box with a battery and no mains or USB-C supply online says it runs on the
battery, within moments of the change (a udev event). After two minutes of it
the box's owner is mailed, once, and once when the mains has been back two
minutes. A silent box's mail says since when, and what the battery had if it
was last on it. Power never stops a rollout, and a box on battery installs no
release until the mains is back. It still goes back from a release that fails.
A box on battery for a day that has not taken a release is left out of its
wave, and the admin told; if it was the whole wave, the next one starts with
nothing yet proven, and must itself prove the release before the one after. A box without a battery says nothing of power. The service
watches the boxes in the admin's published list only: a box a member added is
not in it, so its owner is not mailed. In the app, the row of a box you added
says it is on battery, with what is left, and since when it has not been
reached.

## Releases

- Boxes pull releases from a self-hosted git, with a second source for the same
  signed files if it is down. SSH is the last way in.
- Admin boxes prepare a release. The admin's own device checks and signs it,
  with the same kind of key as for SSH. The signing key is never on a box.
- Before signing, the device shows the commit and the changes, and confirms that
  two admin boxes built identical results.
- The offline spare key can sign too, and boxes trust it from the start. The same
  spare logs in over SSH and opens secrets.
- A box refuses a release older than the one it has, except for a fresh,
  authorized rollback order (Admin rollback). Rolling back never lowers the
  highest release or command sequence it has accepted.
- Boxes find the newest release through a signed file naming it, in a release
  of its own, not through "latest" or GitHub's API
  ([publishing](../internal/releases.md)).

## Bad releases

A new release is on trial until the box proves it healthy. Otherwise the box
returns to the previous one by itself.

- A release that leaves the kernel and early boot alone is switched to without
  becoming what the box boots, with a timer set to switch back. A hang or restart
  during the trial lands on the old one.
- A release that changes them gets two tries at booting well, after which the
  boot loader goes back by itself.
- Healthy means: SSH, local disks, the Nix daemon, the disk check and the update
  timer are running, and the tunnel where the box has one; pools healthy; a
  release can still be fetched; the tunnel is connected; the clock is not
  behind the release.
- A network check counts against a release only if it passed just before the
  switch.
- A release still on trial that cannot open the disks restarts after half an
  hour, using up a try. One that never reached a running system may only have met
  an outage, so it is offered once more before it counts as failed.
- Both the new and the previous release can unlock the disk.
- A release that failed is not tried again.
- No update starts without room for both releases.
- A release that never finishes booting rolls back, and the watchdog covers
  hangs (see Memory and hangs). A watchdog restart is a restart: during a trial
  that left the boot alone it lands on the release before, which then counts as
  failed; during a trial boot it uses up a try.
- A broken service raises an alert and does not roll back the OS. Services may
  add their own checks later.

## Memory and hangs

A box restarts itself when it hangs, and sheds services, never its core, when
memory runs short.

**Watchdog.** systemd feeds the machine's own watchdog every few seconds and
the machine restarts if that stops for 30 seconds. Exactly one timer is armed:
one the firmware describes loads by itself; otherwise the first of QEMU's, the
ACPI-described, AMD's and Intel's that finds its timer, and no other. A second
driver is not harmless: Intel's lifts the chipset's reboot guard while it loads,
and a box restarted by the watchdog was seen to restart again mid-boot that way
(in QEMU). ARM boards load theirs from the firmware's description. With none,
the kernel's software watchdog stands in: it catches a stuck system, not a dead
kernel. The timer is armed in the first two seconds of the early boot, before
the disks are opened, so a hang there restarts the box too and a release on
trial uses up a try; waiting to unlock still feeds it. A kernel oops, soft or
hard lockup, and systemd itself crashing restart the box rather than leave it
limping or frozen. A failed early boot restarts by itself, and one waiting to
unlock waits on purpose. A restarted box unlocks as after any restart. Each boot
notes why the last one ended: the kernel crashed (its log, kept by the firmware
through the restart and put back together, early boot included), the watchdog
fired (the timer says so), it never shut down (a power cut, crash or hang), or
cleanly. For the first hour after any but the last the report says so, which
also keeps the box from counting as healthy on a release for that hour. A restart that hangs is
forced after ten minutes.

**ZFS cache.** A sixteenth of memory, at least 256 MiB and at most 1 GiB, set
at boot from the memory the box has. Caching buys little here: pieces are
written once and rarely read, and the devices reading them keep their own
cache. Memory left to ZFS's default (up to half) is memory services cannot use.

**The core keeps a reserve.** The base system (SSH, journald, the update agent,
unlock and enrolment, the report, the box's own tunnel) runs in `system.slice`, which
keeps 256 MiB however short memory is and is the last place memory is taken
from up to 384 MiB; the admin's sessions keep 64 MiB. Its named services are
the last the kernel would kill, and systemd-oomd never looks at them. SSH's
listener is; what an admin runs in a session is not: a session at the core's
score once made a 7.7 GB import the one process the kernel spared.

**Services are shed.** Commonty's services run in `commonty.slice`, with no
memory limit each: in normal running a service may use all the memory there
is. systemd-oomd watches only that slice, and acts only when the whole box is
short: swap 80% full, or the slice stalled on memory half the time for 20
seconds. It then kills the service using the most. The order:

1. Any service but storage.
2. Storage, only once nothing else in the slice is left to kill.
3. Never the core.

A killed service is restarted after 5 seconds, then waits longer each time up to
5 minutes. Restarted 5 times in an hour, it is left down and the box runs
without it; it is tried again each hour, and the report says which service,
how often it failed, how many of those were kills for memory, and what does its
job meanwhile.

Restarting is recovery; what keeps the job done while a service is down:

| Service             | While it is down                                             |
|---------------------|--------------------------------------------------------------|
| Storage             | The other boxes serve its pieces (2 + 1), and repair rebuilds what it held if it stays away. Its writes are a temporary file flushed and renamed, and leftovers are cleared at start, so a kill loses nothing written. |
| Mail                | The mail Worker holds members' mail until a box takes it.    |
| Git and its tunnel connector | The other boxes serve the public repositories, and their connectors carry the git site. Private repositories live in storage, so nothing is lost. |
| Updates, alerts, SSH, unlock, the box's own tunnel | Never shed: they are the core, in the reserve. |
| A service on one box only (any added before failover exists) | Nothing: it is restarted and reported, and down until it runs again. |

## Update order and reboots

- Releases go out in waves (Updates in waves): the boxes the signed release
  lists first, then a tenth of the other boxes, then everyone, a day apart.
  One box restarts at a time.
- A box asks the alerts Worker whether its wave has started, with its TPM key,
  as it reports, carrying the release as the admin signed it: the Worker takes
  the release's number, first wave and urgency from that signature, never from
  the box, and keeps nothing for a question it refuses. If it cannot read the
  answer, it waits. It asks only once nothing else holds it (the restart
  window), and an answer to wait says when asking again could change it.
- Healthy on a release means its report says it keeps that release or a newer
  one, nothing is on trial, it has booted what it keeps, and no check fails
  but the 80% space warning. Storage counts; trouble it had before the release
  holds health back but is not blamed on the release.
- A box reboots by itself only when the kernel or early boot changed, in a
  nightly window, after confirming it can unlock again. The window is 3 to 5 in
  the morning where the box is: the install records its time zone.
- A release is not healthy until the box has booted it. One that needed no
  restart is switched to and kept, then restarted into once in the next window.
  If that boot fails, the boot loader goes back, the release counts as failed
  and the box keeps the one before.
- A box that is offline holds the others' restarts for a day a release at
  most, and one that has not taken the release holds nobody: it takes it whenever it can.
  Only a box seen to fail on it pauses the rollout (Updates in waves).
- A release can be signed for all boxes at once, for urgent fixes.
- The admin can have one box update now: `commonty update <box>` starts its
  `commonty-update-now`, the timer's update without the window, holding the
  same lock so only one runs. A release that needs a restart is restarted into
  at once, and one switched to is restarted into to prove it boots. Nothing
  else is skipped: the signature, room for both releases, confirming the disks
  unlock again, the trial and going back, and the box's wave. A box whose wave
  has not started, or whose rollout is paused, waits; there is no override for
  one box. A fix that cannot wait is signed urgent.
- Old and new releases must work side by side.

## Admin rollback

Designed 2026-12-06. A first CLI implementation uses the existing offline
release-signing keys and creates a new signed release selecting older artifacts.
It persists monotonic authorization and withdrawal state and starts immediately.
The current-account-admin authority bridge, app controls and automated target
compatibility checks are still required; the complete operation below is not
yet available. See [the implementation limits](../internal/releases.md#explicit-rollback-and-a-paused-rollout).

- Any current Commonty admin can order a rollback to a named, previously
  signed release. The app shows the target and that boxes may restart.
- The order is signed, bound to the fleet, target artifacts and affected
  release, and has a strictly increasing sequence. A box verifies the
  admin's current authority through the fleet's trust chain. The Worker
  cannot invent an order or turn an old one into a new authorization.
- A rollback starts immediately, including any necessary reboot. It waits
  for neither the nightly window nor the day between rollout waves. It
  keeps signature, disk-unlock, capacity and target-compatibility checks,
  and reports a box that cannot carry it out.
- Boxes already on the target do nothing. Offline boxes take the current
  applicable order when they reconnect; an obsolete order cannot undo a
  subsequent authorized release. The withdrawn release stays blocked.
- Software goes back, never members' files. Releases must retain a usable
  rollback target and keep persistent formats compatible with it. An OS
  rollback is not a ZFS snapshot restore of users' data.
- The action and each box's outcome are reported to admins. A failure on
  one box does not silently count as success for the fleet.

## Reporting and alerts

Each box sends a report signed with its TPM key to a Cloudflare Worker, which
emails an inbox outside Commonty.

| Alert          | When                                                |
|----------------|-----------------------------------------------------|
| Box silent     | No report for 15 minutes (it reports every 5)       |
| Low space      | Warning at 80% full, urgent at 90%                  |
| Disk trouble   | Errors or an unhealthy pool                         |
| Service        | A unit fails, or restarts 3 times in an hour        |
| Shed           | A service left down after failing again and again   |
| Restart        | For an hour after the watchdog, or a restart without shutting down |
| Update         | A rollback, or a rollout that stops                 |
| Unlock         | Waiting at boot, or the box could not unlock again  |
| Remote access  | The tunnel is down                                  |
| Storage        | Pieces that cannot be rebuilt, or have nowhere to go |

A box waiting at boot to unlock says so itself, signed with its TPM key, every
five minutes while it waits, when it can reach the Worker.

One email when a problem starts, a daily reminder, and one when it clears. A
weekly "all well" email shows the path still works. Reports carry box and unit
names and numbers only.

## Recovery

Two keys are kept on paper, together, in two safe places away from the boxes:
the **recovery key**, which opens disks, and the **offline spare**. They are
separate so each can be replaced alone. Whoever takes both has everything.

- Each box keeps its disk key, encrypted to the recovery key, on its boot
  partition. A copy is also in the repository.
- When the Worker cannot be reached, or a moved box cannot ask for approval, the
  admin opens that box's copy on the laptop and types the disk key at the box.
- The recovery key itself is never typed into a box.
- If a box dies and its disk survives, its disk key reads it in another machine.
- Recovery is tested when each box is installed.

## Installation

The old USB installer is not carried over.

- One installation engine with two front ends. A command line comes first, so
  boxes can be set up while the rest is built.
- A graphical installer is built **last**. It should look and work as well as
  Ubuntu's, and do everything needed on the machine: keyboard, network, disks,
  box name, password, firmware checks with guidance, progress, and clear errors
  with a retry. The admin still approves from the laptop.
- The installer can set up Wi-Fi, but an admin box needs a cable to unlock until
  Wi-Fi at boot exists.
- Nothing is erased until every check passes and the named disks are confirmed.
  A failed install can be run again.
- A machine holding data is not installed over until that data is backed up
  elsewhere and a restore has been tested. The install refuses disks that hold
  anything unless the admin says where the backup is and that a restore worked
  (`--backed-up <where> --restore-tested`), or that nothing on them is worth
  keeping (`--nothing-to-keep`). It cannot check either: it shows what was said.
- The installer looks for newer firmware for the machine and shows what it
  found on its screen and to the admin's command, which says to update by hand
  before installing.
- An install counts as working only after succeeding from an empty disk in a VM
  and on real hardware.

The command-line flow: the admin sets the firmware by hand, boots
the stock NixOS installer carrying the admin's SSH key, and runs one command from
the laptop on the same network. After the key fingerprint on the box's screen is
compared, nixos-anywhere and disko install it. The first boot sets up the Secure
Boot keys and both unlock halves, then reboots to prove it unlocks alone.

One command does all of it. A stick it writes carries a ticket good for a week;
the installer makes its own SSH key and answers with a keyed hash of it, so the
admin's machine finds it and trusts it with nothing read off a screen. The box
makes its SSH key during the install and sends back the public half. Left to
people: the firmware settings, booting the stick, confirming what is erased, and
pushing the box's files. Without a ticket, the fingerprint is compared by hand;
the box's screen shows it. This is for the admin's own boxes; other people's
boxes join from the app (Other people's boxes).

Before the self-hosted git and two admin builders exist, boxes pull from the
second source and the laptop stands in as a builder. Signing shows when this
exception is in use.

The unlock Worker reads a signed list of boxes, so adding one does not change its
code.

## What depends on Cloudflare

Unlock, remote access, rollout waves, alerts, and boxes joining and leaving.
Everything made there is declared ([cloudflare.md](cloudflare.md)). During an
outage, running boxes keep running, but updates pause, no box joins or leaves,
and a rebooted admin box stays locked until its disk key is typed in; another
person's box waits until the outage ends. Losing the account would mean doing
that on each reboot until all of these are replaced.

## Carried over from the old system

To be ported and trimmed rather than rewritten: the two-half unlock, the signed
release format, the two-box build check, the update agent's rollback guard, and
the Worker that mails.

## Other people's boxes

Status: designed 2026-12-05, revised with David 2026-12-06; not built.

Any member can add a box of their own. It runs the same OS as an admin box,
but nobody logs in to it, its owner included, and nothing about it is in the
repository. No box is trusted: a joined box gets only what it is handed, as
any box does.

### Joining

- A member adds their own box from the app ("Add a box"). Nothing waits on an
  admin.
- The box connects outward to the control Worker and asks for a code, which
  it shows on its screen. The member enters that code in the app, which
  shows it back; one of the member's devices signs the request, and the
  Worker checks it against the names log. Nothing reaches the box from
  outside: there is no server on the box to pair with.
- The Worker keeps the box's key, a key the owner's app made to control
  that box, and the ownership record sealed to each current admin, never the
  account. One more copy, with the owner's storage space, is sealed to the
  box itself, so it tells its owner's devices of itself from its first look
  ([feed.md](feed.md), Between boxes). The owner keeps a sealed "this box is mine" record
  ([accounts.md](accounts.md), Ownership and moderation).
- The app writes the installer stick. The member boots the machine from it,
  confirms on the machine's screen which disks are erased, and adds it by
  the code both show.
- An admin can remove any box without first identifying its owner, and any
  current admin can identify the owner when investigating abuse.
- Joining the fleet by bringing a qualifying box, without an invite, comes
  later on top of this (accounts.md, Who joins).

### One image for every box

- Every box of a supported architecture installs and runs the same signed
  image for that architecture. No box is built on its own. Installation,
  local facts, Secure Boot, TPM enrollment and rollback must work without a
  per-box rebuild.
- The box works out its own hardware at install and boot: the image carries
  the drivers for any supported machine and loads what it finds. The TPM
  bank, time zone and ZFS host id are found or made on the box.
- disko applies one generic layout (Disks) to the disks the installer
  picks: a system pool, and a data pool when there are other disks.
- The box keeps its partitions' ids and the rest of its facts on its own
  disk, not in the repository.
- Services are turned on by what the box has and, later, by placement. No
  per-box file turns them on.

### Secrets

- Made on the box, in its TPM: its identity key, the key that opens its
  secrets, its half of the disk key.
- Anything that must come from outside, such as its tunnel credential, is
  encrypted to that box's key alone and delivered by the boxes Worker, never
  committed to the repository.
- No secret is shared between boxes, as for admin boxes.

### No login

- No SSH, no keyboard password, no console login, for anyone: not the owner,
  not an admin.
- The screen shows the box's name, whether it is joined and healthy, and the
  code to confirm it. Nothing typed there does anything else.
- A broken box is not repaired by hand: it rolls back, or is retired and
  installed again. Its pieces are rebuilt elsewhere meanwhile (storage.md,
  Repair).

### What the owner can do

From the app only, authorized by one of the owner's current devices. The
ownership identity stays stable across recovery-key replacement; authority
follows the checked account chain, including revocation and hand-over.
Commands are bound to the box and purpose and protected against replay.
The protocol must preserve ownership privacy when checking that authority,
and define freshness and offline behavior; a key seen only at joining is
not sufficient authority forever.

- See its status, health and usage: up or down, checks, release, disks, space
  used and given, CI jobs run.
- Pause or retire it: notice that the box is going offline, not a request
  the fleet can grant or delay. Stop assigning new jobs and pieces at once,
  and start moving or rebuilding every member's pieces elsewhere without
  the ordinary missing-box delay. The box may disappear immediately.
- Any remaining availability helps copying finish, but correctness never
  depends on the owner waiting or running jobs finishing. Show progress and
  warn of pieces still at risk or insufficient capacity; never require the
  person to wait. Pause permits a later authenticated resume; retirement
  revokes the box permanently.
- Local erasure is separate from fleet retirement. Only a reachable,
  cooperating box can confirm erasure. Do not claim a disconnected or
  hostile box erased itself, or make remote wiping a safety dependency.
- No limits on how much disk or CI time the fleet uses. A box gives all it
  has, or is paused.
- Never: reading what it holds, running commands on it, or changing its
  software. Those are not there to grant.

### Updates in waves

Built 2026-12-08 (workers/alerts, `Fleet.rollout`; proofs/model/Fleet/Waves.lean).

- A release rolls out in waves: the first wave is the boxes the signed
  release lists (today every admin box), then a tenth of the other boxes the
  alerts Worker knows (at least one), then everyone.
- The waves are fixed when the rollout begins, at the first question about
  the release. The tenth are picked from each box's key and the release
  number, so each release picks different boxes and nobody chooses them.
- One box restarts at a time, whatever its wave: a file's pieces lie on
  several boxes, and two away at once can leave it unreadable. A box asks
  right before it restarts. The next goes once that one has reported from its
  new boot that it is healthy on the release, or has gone back. One that has
  not restarted after 20 minutes has lost its turn and asks again an hour
  later. Nor does any go while another has been silent for 20 minutes. No box
  holds up the others for more than a day a release, only the time it was away
  counted: then it is passed over, and the owners are told, as they are of a
  turn not used. Its first turn has a day of its own; passed over after that,
  it no longer holds anyone up until the next release.
- A restart that only proves a boot asks for its turn alone, whatever the
  newest release is, and waits while the release it proves is paused. If it
  cannot ask, it goes by itself after three nights and as many more as its
  place in the release's order, so no two listed boxes choose the same night;
  one that cannot read its place never does. A new release is never started
  without an answer.
- The next wave starts a day after the one before began, once nine in ten of
  that wave's weighed boxes have been healthy on the release for a full day,
  with fresh reports throughout; a reboot or a gap starts the day again.
  Weighed: reachable (reported in the last 15 minutes) and on or trying the
  release. A box that is offline, or has not taken the release, is not
  weighed, so it never blocks a wave. Elapsed time is not success: some box
  must have been healthy on it for a day, in that wave or one before.
- A box that is silent is noted as waiting, never as a failure. When it
  comes back it takes the release as soon as its wave has started.
- A box enrolled after the rollout began is in no wave: it takes the release
  when it asks.
- Only an observed failure pauses the rollout, across all hardware: a box
  that took the release and fell back (its trial failed, or the boot loader
  went back), or came back on it with a check newly failing. The pause is
  kept until an admin resumes the rollout (`commonty alerts resume-rollout`)
  or publishes a newer release, and every admin is mailed. The affected box
  goes back by itself; boxes that updated stay on the release unless an admin
  orders a rollback (Admin rollback). A hostile box's assertion can pause a
  rollout, never roll other boxes back.
- Health checks apply to the box's actual role: no SSH requirement on a box
  with no login. Storage regressions count; a capacity warning does not.
- Nothing polls Cloudflare. A box's failure reaches the Worker with its
  report, and is sent again with each report until the pause is mailed. A
  question reads no other box, except once per release (failures seen before
  it began), when a wave is due to end, that wave's boxes, at most once an
  hour, and when a box may go, whether another is away. An answer to wait says
  when to ask again: the end of the wave's day, an hour, or five minutes for
  another box's restart.
- Joined boxes are not listed in the release: they learn their wave from the
  alerts Worker, which takes the first wave from the release as the admin
  signed it.
- An urgent fix can be signed for every box at once, skipping the waves and
  the turns; a paused rollout still holds it.

### Unlock

The same two halves and the same unlock Worker as for admin boxes. What
changes:

- The Worker learns the box from the boxes Worker's records, not from the
  admin's signed list.
- Home is where the box was when it joined. Approval for a box away from home
  comes from the owner's app, not the admin.
- The owner or an admin can mark it stolen; it then gets nothing.
- No recovery copy of its disk key exists and nobody types one in. A box that
  cannot unlock waits; if it never can, it is installed again and repair
  rebuilds what it held.

### Outside traffic

- Each box has its own outbound Cloudflare tunnel. Nothing reaches it from
  outside otherwise; incoming connections stay blocked.
- Tunnels are declared and made by apply, never by hand
  ([cloudflare.md](cloudflare.md)). Joining adds the box's tunnel; removing or
  retiring it deletes it.
- The tunnel carries the services the box runs. No SSH goes through it.

### The repository's fleet folder

- `fleet/fleet.json` stays the trust root: admin, release and secrets-editor
  keys, service public keys and service addresses.
- `fleet/boxes`, `fleet/secrets` and `fleet/recovery` hold admin boxes only,
  while they move over. They go once admin boxes join the same way.
- A joined box never appears in the repository or a release.

### Removing a box

An admin's removal, or a retire, revokes the box across the boxes Worker,
unlock, alerts, its tunnel and DNS record, storage placement and CI. Each
service stops accepting it once it has the checked revocation; durable
removal records, freshness requirements and retries prevent a restart or
partial failure from restoring its authority. No claim of instantaneous
revocation at disconnected peers is made.

Banning an account makes all its boxes count as unavailable immediately:
stop assignments, revoke their fleet participation and trigger repair
without the usual waiting period. Assume a bad actor will unplug them at
once; do not wait for draining, acknowledgement or erasure. Ownership
resolution is performed in an authorized admin app, not by adding a readable
account-to-box directory to the backend. The signed ban/removal actions may
reveal the particular association being acted on; that does not justify
storing the whole directory in plaintext.

Files still depend on the available pieces and capacity: departure notice
cannot guarantee recovery when too few pieces remain. The banned member's
own files remain downloadable and repairable until their export deadline,
30 days by default, extendable by any current admin (accounts.md, Bans and
download access; storage.md, Removing a member).

### Not covered here

- Boxes going dark: storage handles it (storage.md, Repair).
- Service placement, instance counts, failover and load balancing:
  [control-plane.md](control-plane.md).

### What is to be proved

To be modelled in Lean, like storage's and git's rules:

1. A box runs only authorized signed artifacts. Only a fresh authorized
   rollback permits older software; replay never lowers its security state.
2. Once a service takes a box's revocation, it never accepts that box again;
   dissemination and freshness bounds are explicit, including restarts.
3. The managed OS exposes no login to a joined box, its owner and admins
   included. This does not prove the absence of all software vulnerabilities
   or prevent physical owners replacing their hardware's software.
4. Only the owner's devices pause, resume or retire a box, and only an admin
   or the owner removes one.
5. Accepted departure notices stop assignments and trigger repair without
   relying on the departing box. Copies are verified before redundant copies
   are deleted; durability assumptions state how many pieces may disappear.
6. A wave starts only after the one before has been observed healthy for a
   day. A serious release-related failure pauses the entire rollout and
   alerts admins; healthy updated boxes roll back only on an admin order.
   Only an urgent release or explicit rollback bypasses the day-long waves.
7. No secret meant for one box opens on another.
8. Ownership records are readable only by the owner and current admins; a
   record not signed by one of the named account's devices is found out by
   the admins who open it. Live traffic is not in scope (accounts.md,
   Ownership and moderation).

### Open

- The minimum hardware for joining.
- Joining the fleet by hardware: what counts as a qualifying box.
- The exact signed rollback format, persistent-format compatibility checks
  and rollout health/cohort rules. The product behavior above is settled.

### Implementation and checks

Build and validate in independently reviewable steps; do not mark the whole
design built when only a part works.

1. Admin rollback and rollout control: signed/replay-safe commands, durable
   pause and withdrawal state, immediate restart, per-box outcomes, and a
   VM test covering healthy boxes, failed boxes and an offline box returning.
2. Bans and extensions: account-log rules, authentication, app, relay and box
   permissions together. Test an actual download after ban, refused uploads
   and jobs, repair during export, expiry, an extension racing cleanup, stale
   replicas and restart. Update the affected Lean models and extracted proofs.
3. Ownership and joining: the code shown on both screens, the device-signed
   record sealed to each current admin, re-sealing when admins change, and
   removal of a box whose record does not check out.
4. Shared images, local facts and lifecycle: install, boot, enroll, update and
   roll back without rebuilding per box; test immediate disconnection on
   departure and ban, and no-login configuration. Connect CI controls when
   the CI service exists; a design for that future service is not running CI.
5. Cloudflare reconciliation: import current resources and test a plan and
   interrupted/retried apply, concurrent joining/removal and credential
   delivery. Keep real fleet rollout separate from implementation tests.

## Later

- Service levels: owner's boxes only, admin boxes only, any box.
- Storage software for 2 + 1 across boxes.
- Placement, failover and voting.
- Network, sign-in, services, mail server, data migration, off-site backups.
- What access automated agents have, compared with the admin.

## First milestone

One box definition that builds in a VM, installs from nothing, survives a reboot
unlocked, takes a signed update and rolls back a bad one. It is installed from
the command line.

## Built and not yet

Built (tested in virtual machines): everything above except what follows.

Not yet:

- Complete account-admin fleet rollback. The initial release-key CLI rollback,
  the day-long waves and the durable whole-rollout pause are implemented; the
  authority bridge, automated compatibility checks and joined boxes (who are
  in the later waves) remain.
- The graphical installer.
- The self-hosted git and the two admin builders: boxes pull from the second
  source, and the laptop stands in as the only builder.
- ARM, beyond building a box's system.
- Other people's boxes, and everything under Later.
- Storage's alert for history taking a lot of room: only the owner's devices
  can see history, so it is shown by `commonty-storage status` there, not
  mailed. Boxes report only pieces that are missing.
- Whether a machine powers on after a power cut cannot be read; it stays a
  check by hand.
