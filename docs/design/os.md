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

For now only **admin boxes** are designed for. Boxes belonging to other people
come later.

The OS knows nothing about placement, failover or storage across boxes. It
gives each box an identity and an owner, reports what the box has, and runs
what a signed release says.

## Hardware

- x86_64 or ARM. Nothing in the OS is tied to one of them.
- UEFI, Secure Boot with our own keys, TPM 2.0.
- Wired Ethernet, needed to unlock the disks at boot.
- At least 4 threads, 8 GB memory and a 128 GB system disk.
- Set to power on again after a power cut.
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
- One pool for a single disk or for matching disks (mirror or RAIDZ).
  A fast system disk plus other disks gives a system pool and a data pool.
- Space is shared within a pool, with some reserved so a full pool cannot stop
  services starting or an update installing.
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

The signed boot is read from the TPM's SHA-256 measurements. Some older firmware
keeps only SHA-1 ones and cannot switch; such a machine uses those, the install
says so, and its file records it. Forging them would need a second preimage of
SHA-1, which no known attack gives, and the other half is still needed.

Home is the same internet address, or the same router behind the same internet
provider. The box reports its router, so the router alone proves nothing.

The Worker changes rarely and is separate from the other Workers. A running box
checks that it could fetch its half, and raises an alert if not. The recovery
key can open the disks without the Worker (see Recovery).

The early boot gets its network address automatically, so a box that moves can
still ask for approval.

Between install and first boot the box opens with a one-time key held in its
TPM's own storage under no condition, because the signed boot it will be tied to
does not exist yet. It is never written to a disk. Until the box enrols, whoever
has the whole machine can open it. Enrolling replaces the disk key, so the
recovery copy changes too, and erases the one-time key from the TPM.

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

Every five minutes a box says how it is: a list of named checks, signed with its
TPM key, to a Cloudflare Worker of its own. The Worker emails when a check starts
failing, when it passes again, when a box has been silent for fifteen minutes or
comes back, and once a week. Each box in the admin's signed list has an owner;
addresses are the Worker's secret, never in the repository.

## Releases

- Boxes pull releases from a self-hosted git, with a second source for the same
  signed files if it is down. SSH is the last way in.
- Admin boxes prepare a release. The admin's own device checks and signs it,
  with the same kind of key as for SSH. The signing key is never on a box.
- Before signing, the device shows the commit and the changes, and confirms that
  two admin boxes built identical results.
- The offline spare key can sign too, and boxes trust it from the start. The same
  spare logs in over SSH and opens secrets.
- A box refuses a release older than the one it has.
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
  timer are running; pools healthy; a release can still be fetched; the clock is
  not behind the release. The tunnel is built but not yet on this list (in
  progress).
- A network check counts against a release only if it passed just before the
  switch.
- A release still on trial that cannot open the disks restarts after half an
  hour, using up a try. One that never reached a running system may only have met
  an outage, so it is offered once more before it counts as failed.
- Both the new and the previous release can unlock the disk.
- A release that failed is not tried again.
- No update starts without room for both releases.
- A release that never finishes booting rolls back, and a hardware watchdog
  covers hangs where the box has one.
- A broken service raises an alert and does not roll back the OS. Services may
  add their own checks later.

## Update order and reboots

- The signed release lists the boxes, least important first.
- A box starts only after the earlier ones have reported healthy for a while,
  through a Cloudflare Worker. If it cannot read that, it waits.
- A box reboots by itself only when the kernel or early boot changed, in a
  nightly window, after confirming it can unlock again. The window is 3 to 5 in
  the morning where the box is: the install records its time zone.
- A release is not healthy until the box has booted it.
- A box that is offline and never started the release is skipped. One that
  started and went silent stops the rollout.
- A release can be signed for all boxes at once, for urgent fixes.
- Old and new releases must work side by side.

## Reporting and alerts

Each box sends a report signed with its TPM key to a Cloudflare Worker, which
emails an inbox outside Commonty.

| Alert          | When                                                |
|----------------|-----------------------------------------------------|
| Box silent     | No report for 15 minutes (it reports every 5)       |
| Low space      | Warning at 80% full, urgent at 90%                  |
| Disk trouble   | Errors or an unhealthy pool                         |
| Service        | A unit fails or keeps restarting                    |
| Update         | A rollback, or a rollout that stops                 |
| Unlock         | Waiting at boot, or the half cannot be fetched      |
| Remote access  | The tunnel is down                                  |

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
  elsewhere and a restore has been tested.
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
the box's screen shows it. This is for the admin's own boxes: a machine
installing itself for someone else is not designed.

Before the self-hosted git and two admin builders exist, boxes pull from the
second source and the laptop stands in as a builder. Signing shows when this
exception is in use.

The unlock Worker reads a signed list of boxes, so adding one does not change its
code.

## What depends on Cloudflare

Unlock, remote access, rollout order and alerts. During an outage, running boxes
keep running, but updates pause and a rebooted box stays locked until its disk
key is typed in. Losing the account would mean doing that on each reboot until
all four are replaced.

## Carried over from the old system

To be ported and trimmed rather than rewritten: the two-half unlock, the signed
release format, the two-box build check, the update agent's rollback guard, and
the Worker that mails.

## Later

- Boxes belonging to other people: joining, their unlock, and no owner login.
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

Built (tested in virtual machines; what has run on real hardware is in
`docs/internal/status.md`):

- One OS definition and a facts file per box; x86_64 boxes.
- ZFS with its own encryption under one root, reserved space, swap in memory.
- The two-half unlock: TPM half, the unlock Worker, home, approval, stolen.
- SHA-1-only TPMs.
- SSH with the admin keys, the keyboard password, the firewall, the tunnel.
- Secrets made on the box or sealed to it alone.
- Signed releases, found through the signed index; older ones refused.
- Trials, rollback after a switch or a restart, the watchdog setting.
- Signed reports to the alerts Worker: a check failing and clearing, a box
  silent, the weekly email.
- The recovery copy of each disk key, and typing a disk key at the box.
- The command-line install, from a stick with a ticket, and enrolment.

Not yet:

- Rollout order between boxes, and urgent releases: in progress.
- Alerts for a unit that keeps restarting, a box waiting at boot, the tunnel
  down and storage: in progress.
- The stronger unlock check, that the box could unlock again: in progress.
- The install refusing disks that hold data until a backup is confirmed: in
  progress.
- The tunnel in the health check: in progress.
- The daily reminder while a problem lasts.
- The self-hosted git and the two admin builders: boxes pull from the second
  source and the laptop is the only builder.
- ARM beyond evaluating a box.
- The graphical installer: last.
- Everything under Later.
