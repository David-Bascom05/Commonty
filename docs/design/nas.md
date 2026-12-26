# A NAS

Status: design, not built. Two ways, one flow in the app: an app on the NAS
itself (first), or through a box in the same house with nothing installed.
A NAS stores for the network by one of the two, never both: the app refuses
the second for a NAS it knows by its hardware address.

## In the app

**Add a NAS**: found by the scan ([compute.md](compute.md), Devices at home) or
added by hand; then **Install the app** or **Through my box**. After that, both
look the same: the NAS, its folders (each to read, or to change too), the room
it gives, and its state. Its folders open with Files' own list and viewer.

## What both share

- **Placement.** A NAS is a place marked `nas` in the signed boxes list, in the
  home it stands in. Of one stripe, NASes together hold at most as many pieces
  as may be lost: one at 2+1. So every NAS gone at once loses no file. The
  home rule counts it with the boxes of its house. A record kept in whole
  copies (catalogs, chains) counts none that lies on a NAS.
- **Never a retained copy.** It says no to `retention_capability`, so a save
  that needs protection never counts on it: its owner can delete anything.
- **The same checks**: each piece read in full weekly, against the signed
  fingerprint; a bad one is thrown away and rebuilt elsewhere.
- **Off, slow, full.** Off or past its deadline is a place that is down, as an
  unplugged disk. Full, or past the room given, takes no new piece; it stops
  at 90% of the volume whatever the room says. A half-written piece is a
  temporary file, renamed only after its flush, and removed at the next start.
- **A flush** promises only what the NAS says. One that lies about it loses at
  most the pieces since: found by the read after every start, and rebuilt.
- **Room.** What it gives is the limit its owner sets, not the disk's size
  (`contributed` takes the whole disk today: a box is one, a NAS is not).
  Nothing measures a NAS's software, so its word is not enough: it counts for
  at most twice what it was last shown to hold by spot checks from boxes of
  other homes, and at least 100 GB.
- **Taken out**: its pieces move first, as for a box (storage.md, Removing a
  box); the app says when it may be switched off.
- **Files by the network.** A small protocol (`commonty/nas/1`: list, read a
  range, write, rename, delete) for the owner's own devices, checked as the
  home ask is (`home.rs`). Which folders, and whether they may be changed, is a
  list a device of the owner signs, like the home list. No link is followed
  out of a folder (`openat2`, beneath). A write names the size and time it
  replaces; one that changed since is kept beside, not overwritten.

## A. The app on the NAS

- **What runs**: `commonty-storage-box` in one container, for x86_64 and 64-bit
  ARM, with only storage, the network and the folders turned on. No computers,
  sites, games, builds, front door or relay. It holds no key that opens
  anything of a member.
- **How it is confined**: not privileged, no host network, no port opened, no
  Docker socket, a read-only image, no capabilities, a user of its own. It is
  given one folder for its pieces and the chosen folders, read-only unless
  changing was allowed: the NAS holds that, not only our program. It dials out.
- **Joining**: the app shows one text to paste into the NAS (a compose file
  with the folders and a code that works once, for ten minutes). The code only
  asks. The app then shows the NAS's name and key, and a device of the owner
  approves it. It joins as a box does (os.md, Joining), so no Worker learns
  whose it is. It is never in the account's chain of devices.
- **No TPM.** The storage Worker lists only boxes a TPM vouched for. A NAS
  needs a second kind of entry: vouched for by the join its owner approved,
  marked `nas`, so nobody takes it for a box. In plain words:
  - *The key can be copied*, by whoever runs the NAS or takes its disk. The
    copy can say it is that NAS: withhold pieces, and see or change what the
    owner opens in its folders. It reads no member's files. Removing the NAS
    ends the key.
  - *It can be set back* by a snapshot. Old pieces are still true or fail their
    fingerprint; what is missing is rebuilt. It must take the newest list of
    folders from a device before it answers for one, so a folder taken away
    stays away.
  - *It can be lost*, disk and all: one piece of a stripe at most.
- **Updates.** The image is a small launcher. It fetches a version from our
  release address, checks the release key's signature and that it is not older
  than the newest it ran, and starts it. One that does not answer within five
  minutes is left for the version before. The launcher itself changes only
  with a new image, by its owner's hand.

| Software | The app | |
|---|---|---|
| Synology | Container Manager, DSM 7.2 or later, models that offer it | compose, in Project |
| QNAP | Container Station 3, x86_64 and 64-bit ARM | not 32-bit ARM models |
| TrueNAS | Custom App, Install via YAML | not CORE (no Docker) |
| Unraid, OpenMediaVault | Docker; the compose plugin | to be checked when built |
| Others with Docker compose | expected to work, not promised | |
| Without containers | no: through a box | |

## B. Through a box

- **Files.** The NAS is found by step 3's scan and held by its hardware address,
  as there. A program of its own on the box (`commonty-nas`) mounts the shares
  and answers `commonty/nas/1`.
- **SMB 3.1.1 only**, signed and encrypted, by Linux's own client; no new
  library. Not NFS: most NASes let anyone in by address alone.
- **The login** is one made for Commonty on the NAS, with rights to the chosen
  folders and nothing else; the app says how, per software. The device seals it
  to that box; the box keeps it under its TPM and gives it to `commonty-nas`
  alone. The person's own login is refused where it can be told (an
  administrator, or one that sees other shares), and never asked for.
- **One folder as a disk.** The storage service reaches it only by asking
  `commonty-nas`, each ask with a deadline, never by the mount itself. A mount
  that hangs hangs that program, which is stopped and started; the box and its
  own disks go on. It counts as a place of that box: no second piece of a
  stripe that the box holds.
- **What a hostile NAS can do**: attack the box's SMB client, which is in the
  kernel. That is the one new danger of B, so it is off until a NAS is added,
  and only that NAS's hardware address is ever mounted.

| Software | SMB 3.1.1 with encryption |
|---|---|
| Synology, QNAP, TrueNAS, Unraid, OpenMediaVault | expected; each to be tried when built |
| Older ones with SMB 1 or 2 only | not supported, said plainly |

## Threats and their tests

| Threat | Test |
|---|---|
| all NASes gone at once | placement in the simulator: every stripe still whole |
| a NAS counts as the only copy, or a retained one | placement and protection tests |
| it hangs, fills, or dies in a write | A: the container stopped and its volume filled; B: a Samba server frozen mid-write, while the box's own disks answer in time |
| set back by a snapshot; a taken-away folder opened | the volume restored to an earlier state |
| a link out of a folder; another member asks | the protocol's own tests |
| an unsigned, older or broken version | the launcher against a stand-in release address |
| the login opens more than its folder | B, against Samba |
| a claim of room it does not have | spot checks against a NAS that lies |

Tests run on Docker with a plain Linux, TrueNAS and OpenMediaVault in a VM
where their licence allows. Synology, QNAP and Unraid are not tried on the real
thing, and the page that offers them says so until someone has.

## Releases

A box from before must never meet what it cannot read, so in this order:

1. Storage Worker: the `nas` entry in the boxes list, listed only to those who
   ask for it. Control Worker: a join marked `nas`.
2. Box release: placement's rule for a NAS, its spot checks and room; for B
   also `commonty-nas`.
3. App release: Add a NAS, folders, room, state.
4. The container image, and its versions in the release index.

A needs 1 to 4; B then a second box release and app release.

## For David

1. **Where people get the image.** A public registry needs an account and is
   what every NAS expects. Without one, people load a file by hand, on some
   NASes only by command line. Suggested: a registry. Nothing is published
   before you say so.
2. **What a NAS counts for**: at most twice what it was shown to hold, as
   above. Simpler is its stated room, which anyone can overstate.
3. **Its folders over a key that can be copied.** Suggested: allowed, and said
   when changing files is switched on.
