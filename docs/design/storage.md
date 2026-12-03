# Storage

Status: design, nothing built yet.

This page covers keeping everything an owner puts in their cloud, spread over
boxes in different places, readable by the owner alone. It sits on top of the
OS (os.md): each box gives it room on its ZFS data pool.

## Goals

- It stores everything: files, photos, songs, movies, git repositories, game
  data, backups. Services decide how they use it.
- Only the owner can read their data. Boxes, admin boxes included, store pieces
  they cannot read.
- Losing boxes, disks or a whole home loses nothing, up to the ratio chosen.
- It is fast enough that nobody notices it: measured, not hoped for.
- It works from one box, and says plainly that one box is not safe.
- No rented servers and no paid services.

## How it is built

- Our own thin layer, in Rust. Nothing existing fits: the systems that encrypt
  on the owner's device and spread pieces over untrusted machines are either
  barely maintained (Tahoe-LAFS), need a heavy central service (Storj) or a
  public blockchain (Sia). We copy their designs, not their code:
  Storj's for the split between owner devices and dumb piece stores, restic's
  for packing and cleaning up, Peergos's for sharing.
- A small, pure core is proved in Lean, through Aeneas. Disks, network and the
  fast paths are ordinary Rust around it.
- No encryption of our own: proven libraries only. The proofs assume them.

## Data

- A file is cut into chunks named by a fingerprint keyed to its owner.
  Identical chunks are stored once; a box learns nothing from the names.
- Small files and git repositories are packed into larger bundles first.
- Each bundle is encrypted on the owner's device, then split into k+m pieces,
  any k of which rebuild it. Every piece carries its own fingerprint, so a
  corrupted piece is found before it is used.
- Each file records its own ratio. Changing the ratio of a folder re-encodes
  its files in the background; old pieces stay until the new ones are all in
  place.
- The default ratio is 2+1, changed per folder.

## Devices

- Offline first. Each device keeps the file index and the files it has used,
  saves locally, and syncs when it can. A phone does not hold every file.
- When two devices change the same file, both versions are kept: one under its
  name, the other beside it, marked as a conflict.

## Keys

- Only the owner's devices hold the keys to their files.
- A new device is approved by one the owner already has.
- One recovery key, downloaded when the owner starts. Losing it and every
  device loses the files: nobody can reset it. Emailing a locked copy may come
  later.

## History

- Configurable per folder.
- The default keeps everything forever, and thins large files that change
  often: every version for 30 days, then one a day for a year, then one a
  month. Deleted files are kept the same way.
- Deleting something for good is possible, and needs a deliberate
  confirmation, so a bad sync or ransomware cannot do it quietly.
- An alert says when history takes a lot of room.

## Placement

- Pieces go as far apart as there is room for: different regions first, then
  homes, then boxes, then disks.
- A box's region is where Cloudflare sees its internet address. A box cannot
  set it.
- Reads come from the nearest pieces.
- With fewer places than pieces, pieces share boxes or disks, and an alert
  says so until there are enough. On one box, the ratio only protects against a
  disk failing.

## Repair

- Each piece carries a signed list of where its siblings are. Each box checks
  the siblings of the pieces it holds. A fixed rule picks one surviving holder
  to rebuild a missing piece, so it is done once.
- Rebuilding is arithmetic on encrypted pieces: the box doing it reads nothing.
  It learns where an owner's pieces are and how large, not what is in them.
- Boxes send each other encrypted pieces, through a relay, to signed requests
  only.
- A box that falls silent: files left with no spare piece are repaired after
  10 minutes, others after about a day. Pieces a returning box still holds that
  were rebuilt elsewhere are removed.
- Repair is throttled so it does not swamp a home connection.
- A Cloudflare Worker checks without tracking every piece: it asks random
  boxes to prove they hold random pieces, settles disagreements over who
  repairs, and raises an alert when a box fails its checks or repair falls
  behind. It can read nothing.

## Speed

Each of these is a test the code must pass:

| Measure | Target |
| --- | --- |
| A file already on the device | Disk speed |
| Reading from boxes in the house | What the network allows (about 110 MB/s on gigabit) |
| Reading from boxes elsewhere | What their upload allows, nearest pieces first |
| A movie starting | Under a second, anywhere |
| Saving | Done on the device at once; uploading follows |
| Listing 10,000 files | Under 100 ms, from the local index |
| Encrypting and splitting | Over 1 GB/s on a laptop: never the slow part |
| A device back after a week away | Caught up within seconds, files aside |

## Later

- Sharing with other people.
- How much a friend's box stores for others, against what it is given.
- Moving data from the old system.
- The relay between boxes.
