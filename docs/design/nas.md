# A NAS

Status: agreed 2026-12-26, being built: the app on the NAS first, and of that
opening its folders before storing for the network. Nothing merges before a
second reader has read The NAS's key. Two ways, one flow in the app: an app on the NAS
itself (first), or through a box in the same house with nothing installed.
A NAS stores for the network by one of the two, never both: the app refuses
the second for a NAS it knows by its hardware address.

## In the app

**Add a NAS**: found by the scan ([compute.md](compute.md), Devices at home) or
added by hand; then **Install the app** or **Through my box**. After that, both
look the same: the NAS, its folders (each to read, or to change too), the room
it gives, and its state. Its folders are listed and a file is saved to the
device; Files' own viewer comes after.

## What both share

- **Placement.** A NAS is a place marked `nas` in the signed boxes list, in the
  home it stands in. Of one stripe, NASes together hold at most as many pieces
  as may be lost: one at 2+1. So every NAS gone at once loses no file. The
  home rule counts it with the boxes of its house. A record kept in whole
  copies (catalogs, chains) counts none that lies on a NAS.
- **Counted only when proved.** A piece on a NAS counts towards a file's
  protection only after the usual proof that it is there.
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
- **Files by the network.** A small protocol (`commonty/nas/1`: list and read a
  range first; write, rename and delete after) for the owner's own devices. No
  link is followed at all, in a folder or out of it. A write will name the size
  and time it replaces; one that changed since is kept beside, not overwritten.

## A. The app on the NAS

- **What runs**: `commonty-nas` (`core/nas`), one program linked with all it
  needs and nothing else in the image, for x86_64 and 64-bit ARM. It opens
  folders; storing for the network comes after, from the storage box's own
  code. No computers, sites, games, builds, front door or relay. It holds no
  key that opens anything of a member.
- **How it is confined**: not privileged, no host network, no port opened, no
  Docker socket, a read-only image, no capabilities, 512 MB of memory, and the
  user of the NAS the person names, never root. It is given a volume for its
  state and the chosen folders, read-only: the NAS holds that, not only our
  program. It dials out.
- **Joining**, the key and what no TPM means: The NAS's key, below.
- **Updates.** For now a new image, loaded by hand; what it keeps stays in the
  volume. Before a NAS stores for the network the image becomes a small
  launcher. It fetches a version from our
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

The image is a file the person downloads and loads into the NAS by hand, with
a short text for each NAS on how. It is in no registry; that comes later.

## The NAS's key

A NAS has one key of its own (Ed25519), made inside the container each time it
is let in and kept in a file in its volume (`/data/nas.json`). There is no TPM
to keep it in. It is none of the account's keys, is not made from one, and is
never in the account's chain of devices.

**How it is let in.** The app makes the text to paste. In it is a joining key
that works once and for one hour, signed by the owner's device. With it the
NAS can only wait at our boxes' relays, and only for the one device that made
the text. The app calls it there and is given the NAS's name and real key. The
person compares the code and allows it. The device then signs a **pass** for
that key: the account, the key, and an end 90 days on. No Worker takes part or
learns that there is a NAS.

**The code is what stops somebody else's use of a stolen text.** Whoever gets
hold of the text within its hour can let a machine of their own wait with it,
and the app cannot tell which of the two it called. So the app shows a code
made from the real key that answered (its first 64 bits, four groups of four),
and the NAS writes the code of its own key in its log. The app says: "Allow it
only if the NAS's log shows the same one." Another machine has another key and
so another code; making one that matches takes 2^64 tries. The app then allows
the key it showed and no other: if another answers meanwhile, it says so and
the code is looked at again. Somebody who presses Allow without comparing can
let in the wrong machine. It would then show false files under that NAS's
name, and hold the list below.

**What it is told of the owner.** The pasted text holds the account's public
key, the public key of the one device that made it, that device's signature and
the addresses of our relays: nothing of any other device. The relay looks the
account up itself.

Once let in, the NAS gets the account's chain of devices, and that **holds the
name and the public keys of every device of the owner**, the names of ones
removed since the chain was last shortened, and the public key of every device
there ever was. It cannot be given less: whom to
let into the folders is decided on the NAS, and only the chain, whose every
link is signed whole, proves that a device was removed. A list without names,
signed by one of the devices, would let a stolen laptop sign itself a newer
one and stay. It also sees when each device calls it. The page says so before
Allow: "It will hold a list of your devices, their names too, to know who may
open its folders. Whoever can get into the NAS can read that list."

 Which folders are open is an order any of the owner's devices gives the
NAS on a connection both keys have proved, with a number, the highest kept.

**What the key can do**

| Where | What it gets |
|---|---|
| a relay on our boxes | carried, while it shows a pass signed by a device in the account's newest chain |
| the owner's devices | they call it, by the key they allowed. It cannot call them |
| storage, the feed, records of the networks, Git, mail, computers, homes | refused: it is no device and no box |
| the private network | no place on it: it reaches nothing there |
| the Workers | refused: they do not know it |

Once a NAS also stores for the network it gets one right more: to be asked for
pieces, and to store those that signed records give it. That is written here
before it is built.

**What its loss gives away.** Whoever runs the NAS, or takes its disk or a
backup of that folder, can copy the key. With the copy they can

- be that NAS to the owner's devices: show false files in its folders, see
  which are opened, and receive what is written to them;
- keep the owner from reaching the real one.

They also read the list of the owner's devices, with their names, as above.
They cannot read a file, photo, mail or password of the owner, get into the
account or the network, or reach another NAS. The files *on* the NAS are open to whoever holds the NAS in any case:
Commonty does not encrypt what is in its folders. The app says this where
changing files is switched on: "Whoever can get into this NAS can see and
replace what you save there."

**How it is taken away.** Settings, the NAS, Remove. The owner's devices share
their list of NASes in the account's own sealed storage, and it goes from
there:

- no device of the owner calls it again, from its next sync. From then on a
  copy of the key reaches nobody;
- the container, if it is on, is told at once: it closes its folders and
  deletes its key;
- what is left of a copy is that our relays carry it, to nobody, until its
  pass ends: 90 days at most.

**A key taken away never comes back.** A NAS that was off when it was removed
is never told, and still has its key; so may a copy of it. So being let in
always makes a new key, also for the same account, and the old one is wiped
from the NAS's volume. The NAS proves to the app that it held the old key,
and the app takes that one off the account's list too, if it was still there.
From then on no device calls the old key.

Every device of the owner gives the NAS a pass of its own at each sync, so
that one device's removal does not cut the NAS off. A NAS that no device has
called for 90 days is let in again with a new text, and has a new key.

**Who may open its folders** is decided on the NAS, at every ask: only a
device in the newest chain of the account it has seen, which it keeps on disk.
Each device brings the chain when it calls. So a device the owner removed is
refused as soon as any other has called, and until then it can still open
them. That is also so after the NAS is set back by a snapshot or a restored
backup: it knows only the older chain until one of the owner's devices calls.

## B. Through a box

- **Files.** The NAS is found by step 3's scan and held by its hardware address,
  as there. A program of its own on the box (`commonty-share`) mounts the shares
  and answers `commonty/nas/1`.
- **SMB 3.1.1 only**, signed and encrypted, by Linux's own client; no new
  library. Not NFS: most NASes let anyone in by address alone.
- **The login** is one made for Commonty on the NAS, with rights to the chosen
  folders and nothing else; the app says how, per software. The device seals it
  to that box; the box keeps it under its TPM and gives it to `commonty-share`
  alone. The person's own login is refused where it can be told (an
  administrator, or one that sees other shares), and never asked for.
- **One folder as a disk.** The storage service reaches it only by asking
  `commonty-share`, each ask with a deadline, never by the mount itself. A mount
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

Built, for opening folders:

| Threat | Test |
|---|---|
| a stranger, a removed device or another member asks | `core/nas/tests/nas.rs` |
| a link, or a name with `..`, leads out of a folder | `core/nas/tests/nas.rs` |
| the joining text is used twice, late, by another account or by a stranger | `core/nas/tests/nas.rs` |
| the joining text tells of the owner's other devices, or another device answers it | `the_text_tells_nothing_of_the_owners_other_devices_and_waits_for_its_maker_alone` |
| a copy of the key works again after the NAS, removed while off, is let in anew | `removed_while_off_and_let_in_again_it_has_a_new_key_and_the_old_one_is_refused` |
| a relay carries a waiting NAS for an account it does not know, or by a removed device's word | `a_relay_carries_a_waiting_nas_by_the_chain_it_holds_itself` |
| a relay carries a NAS whose device was removed, or a stranger with its pass | `core/storage/net/tests/nas.rs` |
| the text given to the NAS lets it do more, by a name or a path | `core/nas/src/compose.rs` |
| the image does not run as confined, or forgets its key when the NAS is off | `core/storage/net/tests/nas_image.rs`, in real Docker (`nas-image`) |

To come, each with what it belongs to:

| Threat | Test |
|---|---|
| all NASes gone at once | placement in the simulator: every stripe still whole |
| a NAS counts as the only copy, or a retained one | placement and protection tests |
| it hangs, fills, or dies in a write | A: the container stopped and its volume filled; B: a Samba server frozen mid-write, while the box's own disks answer in time |
| set back by a snapshot; a taken-away folder opened | the volume restored to an earlier state |
| an unsigned, older or broken version | the launcher against a stand-in release address |
| the login opens more than its folder | B, against Samba |
| a claim of room it does not have | spot checks against a NAS that lies |

Tests run on Docker with a plain Linux; later also TrueNAS and OpenMediaVault in a VM
where their licence allows. Synology, QNAP and Unraid are not tried on the real
thing, and the page that offers them says so until someone has.

## Releases

A box from before must never meet what it cannot read, so in this order:

1. Box release: the relay takes a NAS's pass.
2. App release: Add a NAS, its folders.
3. The container image, as a file beside the app's downloads, and its versions
   in the release index.

That is opening folders. Storing for the network after it:

4. Storage Worker: the `nas` entry in the boxes list, listed only to those who
   ask for it.
5. Box release: placement's rule for a NAS, its spot checks and room.
6. App release: the room it gives.

B then a box release (`commonty-share`) and an app release.

## Decided (David, 2026-12-26)

- No registry, no account, nothing published: a file loaded by hand.
- A NAS counts for at most twice what it was shown to hold.
- Its folders open for reading. Changing files is off until switched on, with
  the warning above at the switch.
- No protection of anybody's files counts a piece on a NAS before the usual
  proof that the piece is there.
