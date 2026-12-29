# Device backups

Status: designed 2026-12-20 from David's decisions and answers below. The
engine, storage's side, and backups of folders with their page are built (Built
and not yet, at the end). The readers of a running system are not in, so no
whole computer is backed up yet. What is still open for David is listed near the
end.

This page covers backing up a member's computers and phones into their own
Commonty storage, and getting them back: a whole computer onto a new
machine, a chosen folder, a phone, or one file. It sits on storage
(storage.md) for chunks, keys, dedup, placement and cleanup; on accounts
(accounts.md) for signing in on a machine that has nothing yet; on the app
(app.md) for where it runs; on the OS's installer (os.md, Installation) for
the bootable USB; and on Files as a drive (files-drive.md) for the Android
route through Seedvault.

## David's decisions (2026-12-20)

- Three things are backed up: whole computers (a full image, restorable to a
  new machine), chosen folders, and phones.
- Full images on demand ("Back up this computer now"), plus an optional
  schedule (weekly, say), off by default. After the first, only changes are
  uploaded.
- Restore: a bootable restore USB that Commonty makes, which boots a blank
  machine, signs the member in and writes the image back (bare metal); and
  single-file restore from any backup, in the app.
- Space counts against the member's own storage allowance, with dedup
  across their devices and backups. The size is shown before starting.
- Compression as strong as is practical, lossless and bit-exact on restore,
  benchmarked on real disk images (Compression).
- The box OS installer backs up the machine it is about to erase, checks the
  backup by reading all of it back against the stored fingerprints, and only
  then allows the erase (Before a box install).

## David's answers (2026-12-20)

To the questions the first draft left open:

- USB boot: restoring, and the backup before a box install, boot through
  Ubuntu's Microsoft-signed shim, its signed GRUB and its signed kernel, so
  an unchanged PC boots the stick with Secure Boot on. Installing a box still
  enrolls Commonty's own Secure Boot keys, as today (os.md, Hardware).
- Macs: chosen-folder backups only. No whole-computer Mac backups, so no
  privileged helper and no Mac restore from a backup.
- Whole-computer images are block-level for every system, Linux included:
  the used blocks of every partition, the EFI system partition too, laid out
  to dedup well. A restore keeps the disk's and partitions' ids. The
  firmware's boot entry is made again generically (or the fallback
  `\EFI\BOOT` path is used): no boot-loader code per distribution.
  Shrinking onto a smaller disk is supported per filesystem: `ntfsresize`
  for NTFS, `resize2fs` for ext4, btrfs's own resize; XFS cannot shrink, and
  the screen says so.
- Windows incrementals read the used disk again each time; no driver.
- The installer has an explicit "skip the backup" choice, with a warning and
  a confirmation; otherwise nothing is erased until the full read-back check
  passes.
- Retention is the member's to set, every number of it: it counts against
  their storage.
- The Commonty USB signs in as a temporary device: accounts gain devices
  that expire by themselves 24 hours after they were added, and the USB also
  removes itself when done.
- SMS and MMS are backed up and readable in Commonty; putting them back
  into a phone is a later version.
- Backups is not an app (David, reviewing the mockup): no Home tile. It is
  one page reached from the account menu (the initial in the header:
  Settings, Backups, Lock), like Settings, with Back to where one came
  from. The page: the device list (Computers, Phones, Old devices, Recently
  deleted) on its left, the selected device on its right with "Back up this
  computer now", "Make a restore USB", the backups table, Folders and
  Schedule tabs. The USB's installer screens are as drawn.
- Approved: the USB's programs listed under Dependencies, and the extra
  `windows` crate features. No other new library without asking.
- Compression: as Compression recommends (zstd per chunk, a level-1 probe,
  incompressible chunks stored raw, the level adapting from 3 to 19).

## Rules it keeps

From storage.md, app.md and accounts.md:

- Boxes are not trusted. They hold sealed, padded bundles and nothing else:
  no file names, no folder shapes, no sizes of single files, no device
  names. Every byte is encrypted on the member's device before it leaves.
- Only the member's devices hold keys. A machine being restored is a device
  of the member's for as long as the restore takes, and holds its keys in
  memory only.
- Dedup stays inside the member's personal space (storage.md, Key
  hierarchy): their computers, phones, Files and backups share chunks with
  each other and with nothing else.
- Nothing is lost to a bug: a backup counts only once every chunk it names
  is stored, a deletion is deliberate and confirmed, cleanup never frees a
  chunk any backup or file still names.
- Instant screens. The Backups screen draws from what the device holds; a
  running backup never blocks the window.
- Libraries only where security- or data-loss-critical or unavoidable, each
  one approved by David (Dependencies).

## Prior art

| Tool | What it is | What we take | What we leave |
| --- | --- | --- | --- |
| restic | Go, file-level, content-defined chunks (Rabin), packs, snapshots of trees, AES-256-CTR with Poly1305, zstd since repository v2 | The shape: a snapshot names a root tree; trees are blobs chunked like data; a parent snapshot lets unchanged files be skipped by size, times and inode; prune by reference from every snapshot | Its repository on our boxes: pack files and an index a box can see, a second key system, a second cleanup. Our storage already packs, encrypts and cleans up |
| Borg | Python and C, file-level, buzhash chunking with a secret chunker seed, needs `borg serve` on the far side | The chunker seed idea, and why it matters: unkeyed boundaries leak (Chunking and what boxes see) | A server process that must be trusted with repository state |
| Kopia | Go, file-level, content-defined chunks, packs, and on Windows a VSS snapshot before reading | VSS before reading open files; policies per folder; scheduled verification that reads back a share of the content | Its repository format, for the same reasons as restic |
| rustic | Rust re-implementation of restic | Nothing as a library: it would bring restic's repository beside ours. Useful to read for restic's tree format in Rust | |
| Duplicati | C#, fixed-size blocks, a local database that must match the remote | That the local database must never be the only map: ours is in storage, sealed, and a device can rebuild its view from it | Fixed blocks, and the fragile local database |
| Veeam Agent | Windows and Linux images, changed-block tracking by its own driver (veeamsnap, now blksnap, still out of the kernel), WinPE recovery media with driver injection | Images of used blocks only; recovery media that boots, finds the backup and writes it back; restoring to different hardware as a first-class case | A kernel driver of our own: signing it on Windows needs a paid certificate and Microsoft's attestation, and blksnap is not in mainline Linux |
| Macrium Reflect | Windows images, WinPE rescue media, ReDeploy for different hardware; the free edition ended in 2024 | Used-cluster images through VSS; the rescue USB as the restore path | WinPE: it needs Microsoft's kits and cannot be shipped by us |
| Clonezilla, partclone | Boot a USB, copy used blocks of each filesystem, write them back | Used blocks only, read from the filesystem's own bitmap; an offline backup from a booted USB is perfectly consistent | No dedup, no incrementals, no encryption to a key the member alone holds |
| Relax-and-Recover (ReaR) | Linux bare metal: file-level backup, plus a record of the disk layout; the rescue system recreates partitions, LUKS, LVM and filesystems, restores files and reinstalls the boot loader | The layout record, as a description shown to the member | Recreating and reinstalling per distribution: David chose block-level images for Linux too, so the disk comes back as it was and no boot loader is reinstalled |
| Time Machine | APFS local snapshots, file-level, hourly, thinned to daily then weekly; restore by reinstalling macOS and Migration Assistant | Its exclusion list, for Mac folder backups | Whole-Mac backups: David chose chosen folders only on Macs |
| Windows File History, System Image | File History copies library folders; System Image (wbadmin, VHDX) is deprecated since 2017 though still shipped; the newer Windows Backup app saves files and settings to OneDrive, no image | That Windows itself offers no supported image tool, which is why members need this | |
| Seedvault | Android's open backup transport, built into GrapheneOS, CalyxOS and LineageOS; keyed chunk ids, zstd, encrypted, restic-like snapshots | On Android, the only way to app data without root is to be the transport, which needs the ROM. Seedvault can write to any Storage Access Framework location, so to Commonty's drive (Phones) | Being a transport ourselves: it needs `android.permission.BACKUP`, a privileged permission only a ROM grants |
| Android's backup APIs | Auto Backup and key-value backup through the system's transport (Google's, or Seedvault); apps may opt out (`allowBackup=false`) and are then skipped | Nothing directly: an ordinary app cannot call them for other apps | |
| Apple's limits | iPhone: no access to other apps' data, messages or call log; only Photos, Contacts, Calendars and files the person picks. Mac: the system volume is sealed and signed by Apple; Apple Silicon boots no outside system from USB | Why Macs get folder backups (Macs) | |

What we reuse and what we build:

- Reused from storage, unchanged: content-defined chunking (FastCDC, 256
  KiB / 1 MiB / 4 MiB, already in `pipeline.rs`), keyed chunk names, a
  random key per chunk, zstd with a codec byte, Padmé padding, bundles,
  k+m pieces, placement, repair, cleanup with its write barrier, the sealed
  catalog.
- Reused from the box OS: the installer image built from NixOS
  (`os/installer`), the release signing and the signed index; the
  installer's disk checks (nothing erased until confirmed).
- Reused from the app: sign-in and approval (accounts.md), the transport to
  the boxes, the Photos backup on phones and computers (photos.md, Backup),
  the drive on Android (files-drive.md).
- Built, as our own code: the snapshot and tree format (restic's ideas in
  our sealed records), the image readers and writers for each system, the
  restore program on the USB, the phone collectors, the schedule, retention
  and checks.
- No backup library: restic, Kopia and rustic each bring a repository of
  their own beside storage's, with its own keys, index and cleanup. Two
  formats would mean two places for data loss and two sets of leaks.

## What a backup is

A backup belongs to one device and is one of three kinds:

- **Computer** (Windows and Linux): a block-level image of the disk, enough
  to rebuild the machine on new hardware: the partition table with its ids
  and the used blocks of every partition, the EFI system partition
  included. The system disk always; other internal disks are listed with
  their sizes and included when ticked; removable and network disks never.
  How a moment is frozen differs by system (Taking an image). Macs have no
  computer backups (David, 2026-12-20).
- **Folders**: chosen folders, file-level, on any computer, Macs included.
- **Phone**: what an ordinary app can reach on Android (Phones).

Each backup is a snapshot: a sealed record in the member's personal space,
at `.commonty/backups/<device>/<time>`, hidden from Files and the drive as
mail and the app's settings are. It names:

- the device, the kind, when it was taken and how long it took;
- the source: system and version, machine model, disks with sizes, the
  partition table, encryption found, the firmware's boot entries (computers);
- one entry per folder (a root tree), or per partition of an image (its
  image streams and extent map, below);
- its parent (the backup the change detection started from);
- the exclusions used, and the checks it has passed (Checks);
- what was to be in it and is not, each with the reason (`left_out`): files
  that could not be read, or changed each time they were read.

### Trees

As restic's: a directory is a tree record listing its entries (name, kind,
size, times, mode, owner and group as numbers, extended attributes, ACLs,
the file's chunks or a link target, hard-link group, sparse ranges, flags),
serialized in a stable order and itself cut into chunks like any file. A
subtree that did not change is the same chunks again, so it costs nothing.
The snapshot record carries the root's chunks; the full chunk list of the
backup is a chunked file of its own beside it, which cleanup reads (Deleting).

What each system adds to an entry: Windows file attributes and the security
descriptor; macOS flags, Finder info, resource forks as extended attributes,
and APFS clones noted so they come back as clones; Linux capabilities,
SELinux labels, POSIX ACLs and `chattr` flags. Sockets are skipped; device
nodes are recorded, not read.

### Image streams

A partition is kept as its used blocks, not as files, so that it comes back
block for block: boot records, filesystem metadata, security, links,
attributes and everything a file copy loses, on every system. The same
format serves every partition and filesystem:

- The partition table is kept whole (GPT or MBR, both copies of a GPT),
  with the disk's and every partition's ids.
- Each partition's used blocks come from a used-block map of its
  filesystem, read by our own code from the filesystem's own records:
  NTFS (`$Bitmap`; `FSCTL_GET_VOLUME_BITMAP` on a running Windows), FAT
  (the FAT itself; the EFI system partition), ext2/3/4 (block group
  bitmaps), XFS (the free-space btrees), btrfs (allocated chunks from the
  chunk and device trees), swap (its header only). LUKS: the header is kept
  as raw blocks, and the content as the opened mapping's used blocks,
  found the same way one layer down. LVM: the metadata area raw, and each
  logical volume's used blocks mapped through its segments. Anything else
  (ZFS in version one, an OEM's tools, a filesystem we do not read) is kept
  as its non-zero blocks.
- A map is believed only where it can be: the volume carries the marks of one
  filesystem and no layer below it (RAID, bcache, BitLocker), that filesystem
  was put away in order, and its records read well. Otherwise every non-zero
  block is copied, and the volume's note says why. The same holds behind the
  filesystem's end, and on an LVM disk with a volume that is not plain
  (striped, thin, RAID, a cache, over several disks) for all that no plain
  volume accounts for. The blocks of zeros among these are noted, written as
  zeros by a restore, and read back.
- To keep dedup with the member's other machines and their Files, the
  blocks are put in file order where the filesystem can be walked: a file of
  64 KiB or more gives its blocks in the file's own order (from
  `FSCTL_GET_RETRIEVAL_POINTERS` on Windows, `FIEMAP` on Linux), chunked as
  a file of its own. So a large file is the same chunks here, on another PC
  and in Files.
- Everything else (small files, metadata, used blocks no file names): in
  partition order, chunked as one stream.
- The extent map says where each range of each stream goes on the
  partition. It is sealed in the snapshot record, with the partition's
  filesystem type, label and ids, its used size, and whether it can shrink.
- Compressed, encrypted-at-file-level (EFS) and WOF files are kept as their
  raw blocks, so the image is exact; their readable content is not stored a
  second time, so the file browser offers them only as part of a whole
  restore.
- The file index: the walk that orders the blocks also writes a tree
  (Trees) naming every file with where its blocks lie in the streams, so a
  single file is restored from an image without reading the rest.

### Chunking and what boxes see

- Chunks are cut with storage's FastCDC parameters, so a file is the same
  chunks whether it came from Files, a folder backup or a computer image,
  on any of the member's devices. Dedup across devices and backups is
  storage's own: the space's sealed index maps a keyed fingerprint to the
  stored chunk (storage.md, Key hierarchy).
- FastCDC's boundaries are not keyed (Borg's seed is), so a chunk's length
  says something about its content. Boxes never see chunk lengths: chunks
  are packed into bundles of about 16 MiB, sealed, Padmé-padded and split
  into pieces before they leave. A box sees bundle sizes and their times.
- What a box learns, plainly: that an owner uploads, when, and roughly how
  much changed (a weekly burst says there is a weekly schedule); the total
  the owner stores. Not that it is a backup, which device, or anything about
  files. Accepted, as for every upload.
- Names, paths, sizes of files, the device, the layout, the extent map and
  the trees live only inside sealed records and sealed chunks.

## Compression

David asked for the strongest practical lossless compression, bit-exact on
restore, after dedup, skipping what is already compressed.

### Measured (2026-12-20)

Three real disk images, on the admin's laptop (Ryzen 7 8745HX), one thread:
an Ubuntu 24.04 cloud image, and two Windows 11 images from CI (a developer
image with Visual Studio, and the evaluation image it may share an install
history with). Only used data was measured: all-zero 4 KiB blocks were
dropped, standing in for the cluster bitmap. Each 1 MiB chunk was
compressed on its own, as storage does, and kept as it is when it saved
under 2%. Every compressed chunk was decompressed and compared byte for
byte: all were exact. Ratios are used bytes over stored bytes, from 256 MiB
(Ubuntu) and 512 MiB (Windows) of chunks picked at random.

```
                         Ubuntu   Win dev   Win eval   compress    decompress
used data                1.9 GB   13.1 GB   12.2 GB    MB/s/thread MB/s/thread
zstd 1                    3.75     1.172     1.270      690-730    1800-3400
zstd 3 (storage today)    4.05     1.185     1.292      430-460    1700-3200
zstd 9                    4.34     1.191     1.303      100-105    1900-3300
zstd 15                   4.38     1.193     1.306       24-36     2000-3700
zstd 19                   4.69     1.206     1.327        6-10     1700-2500
zstd 19, 16 MiB units     5.09     1.226     1.343        4-5       900-1500
zstd 22, 16 MiB units     5.15     1.227     1.346        3-6       1000-1400
zstd 3 + dictionary       4.03     1.185     1.290      360-400    1700-3300
zstd 19 + dictionary      4.66     1.205     1.326        8-15     1300-2400
Windows chunks kept raw          28-41% (fewer at higher levels)
```

The same 128 MiB of each image, against the strongest alternatives:

```
                          Ubuntu   Win dev   Win eval
zstd 19, per chunk         3.44     1.535     1.127     7-13 MB/s
xz -9e, per chunk          3.55     1.568     1.125     4-5 MB/s
zstd 19 long, whole 128M   3.66     1.631     1.137     3-4 MB/s, no random access
```

Dedup, 4 KiB blocks: within one image 4-6% of blocks repeat (1 MiB
aligned: under 0.1%). Across the two Windows images, 90% of the second's
distinct blocks are in the first. Two unrelated PCs share less than two
images with one history, and CDC finds less than aligned 4 KiB blocks do;
the Windows PR measures it on file-order streams. Either way, for a second
Windows machine dedup saves far more than any compression level.

### What we ship

- zstd only, per chunk, as storage does now, with the same codec byte: no
  format change, and every level decodes with the same code.
- A probe first: each chunk at level 1. Under 2% saved, it is kept as it
  is and no higher level is tried. That is a third of a Windows image
  (installers, cabinets, media already compressed), and costs nothing.
- Then the highest level, from 3 up to 19, that keeps the compressors ahead
  of the upload, measured as it runs on the cores the backup may use (all
  but one, at background priority). To boxes elsewhere, through a home
  upload of a few MB/s, that is 19; into the house at 110 MB/s it settles
  near 9 to 15 on eight threads; on battery it stays at 3. Decompressing
  is 1.7 GB/s or more a thread at every level, so restores never wait on it.
- Each chunk is decompressed and compared with its source before it is
  sealed, so a compressor bug cannot store a wrong chunk (decoding takes
  under 1% of the time compressing at 19 does).
- Not shipped, and why: dictionaries (nothing gained at 1 MiB chunks);
  levels 20 to 22 (under 1% over 19 at half the speed); LZMA (within 3% of
  zstd 19 either way, half the speed, much slower to decode, and a new C
  library); compressing whole 16 MiB bundles (3-9% more, but a read
  of one chunk would decode its bundle, and it changes storage's format);
  zstd's long-range mode (3-6% more on a whole stream, none on 1 MiB
  chunks; dedup is our long-range matcher, and it found 90%).
- Later, only if measured worth it: chunks stored at a lower level while
  the upload was fast are packed again at 19 by cleanup's repack, idle and
  on power. From the table that gains 8% on Linux and under 2% on Windows.

## Taking an image

A running system changes while it is read. Each system has its own way to
freeze a moment.

### Windows

- The app asks Volume Shadow Copy (VSS) for a snapshot set of every NTFS
  and ReFS volume on the disks being backed up, as a copy backup
  (`VSS_BT_COPY`, so other backup programs' history is untouched), with the
  writers asked to freeze and thaw as `wbadmin` does. The result is at
  least crash-consistent, which is what a power cut gives and what Windows
  and its databases recover from.
- VSS needs administrator rights. The app installs one small helper
  service the first time a computer backup is turned on (one administrator
  prompt), started on demand and asked over a local pipe whose ACL allows
  only the user's own app; it holds no key, and only makes and drops
  snapshots, reads snapshot devices and returns bytes and bitmaps.
- Used clusters come from `FSCTL_GET_VOLUME_BITMAP` on the snapshot device.
  Files Windows lists as not to back up (`FilesNotToSnapshot`,
  `FilesNotToBackup`: the page file, `hiberfil.sys`, `swapfile.sys`, shadow
  storage) have their clusters dropped from the bitmap through their
  retrieval pointers, and their names kept so restore makes them again
  empty.
- The EFI system partition is FAT32, which VSS does not cover. It is small
  and rarely written: it is read raw twice and kept when both reads match,
  else read again.
- The MSR partition holds nothing; it is recreated empty. Other partitions
  without a filesystem Windows mounts (an OEM's tools) are read raw, all-zero
  blocks skipped.
- Every backup after the first reads every used cluster again (minutes on
  an SSD, an hour or more on a large hard disk) and uploads only the chunks
  that are new: no change-tracking driver (David, 2026-12-20).
- BitLocker: the snapshot is read through the filesystem, so the image holds
  the volume's content, not BitLocker's ciphertext (which only the same
  TPM or the recovery key opens, and does not compress or dedup). The
  image is encrypted by Commonty like everything else. The restored volume
  comes back unencrypted, and the app on the restored machine says so at
  once and offers to turn BitLocker on there (with that machine's TPM).
- Not in version one: dynamic disks and Storage Spaces; the app says so and
  offers a folder backup instead.

### Macs

No image (David, 2026-12-20). A Mac's folder backups read the chosen
folders live, as on Linux without a snapshot (below): a file whose size or
times changed while it was read is read again. Reading protected folders
needs Full Disk Access, which the person grants in System Settings; the app
says which files it could not read when it is missing. No privileged
helper. Excluded as Time Machine excludes: its standard exclusion list,
items marked with the `com_apple_backup_excludeItem` attribute, caches, and
the app's own storage folder.

### Linux

Block-level, as Windows (Image streams), with a moment frozen where Linux
gives one:

- No snapshot: mainline Linux has none for ext4, XFS or btrfs on a plain
  partition or in LUKS, the common case, and one way for every disk is better
  than two. The moment is made as a running virtual machine is moved
  (`still.rs`, `running.rs`): everything in use is read while the system writes
  on, then what was written meanwhile, again and again, until little is left. For
  that little the filesystems are frozen (`FIFREEZE`), at most 10 seconds, and it
  is read into memory: a quarter of what is free, at most 512 MiB. That moment is
  the backup's, for all disks and all filesystems on them at once.
- What was written is the kernel's word: its trace event `block_rq_complete`
  names every write to the disk. It is held against the disk's own count, and if
  any of it was lost there is no backup. A disk that the kernel tells nothing of
  (a disk array, some NVMe disks with two ways to them) is refused, and so is a
  system without this trace.
- Linux cannot freeze FAT (the boot partition), a disk array's member or ZFS.
  They count as still if nothing was written there during the freeze; if
  something was, the freeze is tried again.
- **A backup that never settles is none** (decided 2026-12-28): a
  computer that writes faster than it is copied gets no backup this time, never
  one that may not start again. It is told why and what helps (pause or close
  what writes so much, or back up from the USB); the backups before stay as they
  were, and it is tried again by itself at the next time.
- The price of the first version: the disk is read twice, blocks that change
  meanwhile are uploaded more than once, and XFS is copied whole, its free space
  too, as its own records are only sure after an unmount.
- A description of the layout is kept for the screens: partition table,
  LUKS (UUID, cipher; never a key), LVM, filesystems with type, UUID and
  label, `/etc/fstab`, and the firmware's boot entries
  (`efibootmgr`), so a restore can make the boot entry again.
- Snapshots and raw reads need root: the app asks through polkit for one
  helper that runs only the snapshot, freeze and raw-read steps; it holds
  no key and returns bytes and maps. Without root, a computer backup is
  offered as a folder backup of the home folder.
- LUKS: content is read through the opened mapping, as BitLocker's is;
  the header is kept raw, so the container comes back with its UUID and
  key slots, opened with the member's old passphrase. TPM-bound unlocks
  (`systemd-cryptenroll`) do not move to a new TPM: the member types the
  passphrase once and enrolls again with the restored system's own tools.
- Not in version one: mdraid; the app says so and offers a folder backup.
- Dropped from the used map by their extents, and come back as empty
  space: swap files, `/tmp` on disk, and the app's own key file where the
  device key is kept in a file (the Linux fallback without a TPM), so a
  restored machine never holds another device's key.

A freeze ends whatever happens (`freeze.rs`): the kernel does not end one by
itself, so before the first filesystem is frozen a second process stands beside
the helper. It thaws everything when the helper ends or hangs, and always after
10 seconds, and then that freeze does not count. If it is gone itself, nothing is
frozen, or it is thawed at once. It leaves the helper's session and control group,
so what ends the one does not end the other. Tested with either of them killed, or
the helper hanging, at every step (`tests/backup/freeze.py`). Linux cannot freeze
FAT: of a mounted boot partition the caller has to know that nothing was written
there meanwhile.

### What is never backed up

On every system: the device's Commonty key. On Windows it is in the TPM
or Windows Hello and on Linux in the TPM or keyring, none of which moves; the
Linux fallback's key file is dropped from the image (above). Folder backups
also skip the Commonty drive's folder and the app's own storage. In an
image those are kept: the drive's files are the same chunks as in storage,
so they cost nothing. A restored machine's app finds a device key it cannot
open, as after a TPM is cleared, and signs in as a new device
(accounts.md, Losing things).

## Phones

### Android, honestly

An ordinary app installed from an APK can back up:

| What | How | Restore |
| --- | --- | --- |
| Photos and videos | The Photos backup (photos.md, Backup), unchanged | Already in Photos; "Download to this phone" puts them back in the gallery |
| Files in shared storage (Documents, Download, Music, a messenger's export folder) | Folders the person picks through the Storage Access Framework, kept granted; or all of shared storage with "All files access" (`MANAGE_EXTERNAL_STORAGE`), which an app outside the Play Store may ask for | Written back to the same folders |
| Contacts on the phone | `READ_CONTACTS`, kept as vCard 4 | `WRITE_CONTACTS`, into the phone's local account; contacts synced from a Google or other account come back through that account and are skipped |
| Call log | `READ_CALL_LOG` | `WRITE_CALL_LOG` |
| SMS and MMS | `READ_SMS`, kept as records Commonty shows as conversations (the backup browser's Messages view, on any of the member's devices) | Later: only the default SMS app may write messages (David, 2026-12-20: readable in Commonty first) |
| Local calendars | `READ_CALENDAR`, as iCalendar | `WRITE_CALENDAR`; synced calendars come back through their account |
| Installed apps | The list (`QUERY_ALL_PACKAGES`) and each app's APK files, which any app may read | Each app installed again through the system's installer, one confirmation each; Play Store apps can be opened in the store instead |

On Android 13 and later some of these permissions are "restricted
settings" for apps from outside a store: the person allows them from the
app's info screen first. The app walks them through it; the Android PR
checks each version on the emulator.

What it cannot back up, and why:

- Other apps' private data (`/data/data`): settings, logins, chats kept
  only in the app. Only the system's backup transport reaches them, and a
  transport needs `android.permission.BACKUP`, a privileged permission only
  a ROM grants to a system app; even then apps that opt out are skipped.
  With root, a module could install Commonty as a privileged app; we do not
  ship that.
- Saved Wi-Fi passwords, system settings, the lock screen, accounts.
- A full image: the bootloader is locked, the data partition is encrypted
  with keys held in the phone's secure hardware, and nothing outside the
  system reads it.

So a phone backup is what the person sees as theirs (photos, files,
contacts, messages, calls, the app list), not the phone's state. The
Backups screen says that in one line.

The Seedvault route, for phones running GrapheneOS, CalyxOS or LineageOS:
Seedvault backs app data up to any Storage Access Framework location, and
Commonty is one on Android (files-drive.md). Pointed at a folder in
Commonty Files, Seedvault's own encrypted backup is kept in storage with
history, and restored by Seedvault on the new phone. Commonty writes no
privileged code for it. The cost: Seedvault's own 12-word code is needed to
restore, beside Commonty's, and Commonty can neither read nor dedup it.

### iPhone

There is no Commonty app on iPhone (app.md). Were there one, Apple allows
only photos, contacts, calendars and picked files. A full iPhone backup
exists only through Apple (iCloud, or a Mac or PC over USB); backing up a
plugged-in iPhone from a Commonty computer through that USB protocol is
later, and would need a library (libimobiledevice) for David to approve.

## Running a backup

### Starting it

- "Back up this computer now" on the device's own Backups screen (and "Back
  up this phone now" on a phone). Folder backups: "Add folders", then "Back
  up now".
- The schedule is off by default. Turned on, it offers weekly (a day and an
  hour) or daily, for computer and folder backups alike; a phone's schedule
  runs when charging on Wi-Fi.
- A scheduled backup that was missed (the machine was off) runs at the next
  time the machine is on, idle and plugged in, within the day.

### The size first

Before anything is uploaded the app shows what it will cost, from a scan
that reads no file's content:

- The used size of what is chosen, less exclusions.
- The likely stored size: after compression, estimated by compressing 64
  random megabytes of the source (a few seconds), and after dedup with what
  the member stores already, known only once read (a first backup assumes
  none; later ones are measured from the last).
- What that takes of the allowance, spares included (at 2+1, 1.5 times),
  and what is left after: "About 140 GB of your 2.7 TB. 1.9 TB left after."
- If even the likely size does not fit, it says how much is short and offers
  deleting old backups; nothing starts.
- A backup that runs out of room on the way pauses with what it has, says
  so, and continues when room is made.

### While it runs

- Throttling. Scheduled backups never start on battery or a metered network
  (Windows' network cost, macOS' expensive and constrained paths,
  NetworkManager's metered flag, Android's not-metered capability). An
  on-demand backup on battery or metered asks first. Every backup pauses
  under 20% battery and resumes on power. CPU and disk at background
  priority (Windows' background mode, `ioprio` idle class and `nice` on
  Linux, the background QoS on macOS); the machine is kept awake only
  while on power. An upload speed limit is a setting, off by default.
- Progress: the phases (taking the snapshot, scanning, reading and
  uploading, checking), a bar for what is read of the total and a second for
  what is uploaded of the new, both in bytes; files or volumes done; the
  speed of each.
- The estimate of time left is the larger of what is left to read at the
  reading speed and what is new to upload at the upload speed, each a
  moving average over the last minute. It says "Estimating" for the first
  minute, and never shows a time that jumps by more than half from one
  second to the next.
- Where it shows: the Backups screen, the tray icon's menu on computers, a
  progress notification on Android. The window never waits on it.
- Stopping and resuming: "Pause" keeps what was uploaded. A backup
  stopped by the person, a reboot or a crash resumes from its last
  committed point: the snapshot is taken again (the disk moved on), and
  every chunk already stored is skipped by dedup, so only the reading is
  repeated.

- Locking the app. A lock ends the work an app does behind the window
  (layers.md): nothing begun before a lock is left running after it, and the
  window keeps nothing of the sitting past it. A backup under way is stopped
  by the lock like any other stop (its upload session and what was uploaded
  are kept), and the device's record says one was running (`running`, in the
  shared settings, set when it starts and cleared when it ends by itself or the
  member stops it). After the next unlock the schedule's look begins it again
  by itself, from what was stored: only the reading is repeated, and the page
  says so ("This backup went on by itself after you unlocked"). It begins as a
  scheduled backup may, on power and a network that costs nothing. While locked
  no key is in memory and nothing runs, so a lock timer delays a long backup
  and never ends it.
- A commit never waits for a clock. The last small pieces of a backup may be
  in a bundle nothing has closed: the commit closes it and tells the app's
  sender (storage's sync-on-save), so the backup finishes when its upload
  does. The page says "read back and matched" only when the read-back ran and
  matched, and "Not read back yet" while it has not.

### When it counts

- A backup exists once its snapshot record is committed, which happens only
  after every bundle it names is Stored on the boxes (storage.md). Before
  that the Backups screen shows it as "Uploading", never as a backup.
- Chunks uploaded for it are pinned against cleanup by storage's write
  barrier while it runs, and named by the committed record after.

## Retention and deleting

- Retention is the member's to set, every number of it, per device and
  kind, since it counts against their storage (David, 2026-12-20): keep
  the newest N, then one a week for W weeks, then one a month for M months,
  or keep everything. Offered at first: the newest four and one a month for
  twelve months, for scheduled backups; backups taken on demand kept until
  deleted (a setting too). The screen shows what a choice frees or costs.
- Never thinned, whatever the settings: the newest backup of a device, the
  newest one that passed a full check (Checks), and any the member pinned
  ("Keep this backup"). Deleting them is still possible, by hand.
- Deleting a backup is deliberate: the confirmation names the device and
  date and the size freed; on a phone it takes the phone's own prompt, as
  deleting for good does (accounts.md, Signing in). It is written as a
  deletion that syncs, so no other device brings it back.
- Thinning and deletion remove snapshot records only. The chunks go when
  storage's cleanup finds nothing naming them: no other backup's chunk
  list, no file, no Photos entry, nothing in flight. Cleanup reads every
  backup's chunk list again just before freeing, never a kept counter alone
  (photos.md's rule).
- Deleted backups wait in a "Recently deleted" list for at least 30 days,
  as the cleaning device saw them go by and whatever a clock says, before
  cleanup may touch them, so a stolen unlocked device or a bad schedule
  cannot take them quietly (and storage-retention's 90 days, once on main,
  holds what cleanup frees).
- A device removed from the account keeps its backups; they show under
  "Old devices" until the member deletes them.

## Checks

"Upload finished" proves nothing about reading it back. Three checks:

- **At commit**: completeness. Every used extent of every volume is covered
  by the extent map with no overlap; every tree entry's chunks are named;
  the sums match the scan. A backup that fails is not committed.
- **Read-back**: the device downloads the backup's chunks from the boxes,
  not its own cache, decodes them from their pieces, checks each piece
  against its signed fingerprint and each chunk against its keyed hash and
  key commitment, and rebuilds every tree. Done:
  - in full after the first computer backup and after any backup the member
    marks as one to keep, in the background on power;
  - for every other backup, the chunks it added, read back once it is
    committed (about as much as was uploaded);
  - and monthly, a random 1% of all chunks every backup names, and 20
    random files restored to memory and compared with their recorded hashes.
- **Restore test**: the Commonty USB's "Check a backup" boots, signs in,
  reads the whole image as a restore would and writes nothing. It proves the
  USB starts on this hardware, its network works, and the backup reads. The
  app suggests it after the first computer backup and every six months.

A check is kept beside the backup's record, each by itself, so devices take
nothing from each other. A box that did not answer says nothing: a check that
could not ask for every chunk, and found none bad, is not recorded.

The Backups screen shows, per backup, "Checked" with the date and kind of
the last check, or what failed. A chunk that fails is fetched from other
pieces (repair), and if it cannot be made whole the backup is marked
damaged and the next backup uploads that content again (it is no longer
skipped as known).

## Restoring single files

- Every backup of every device can be browsed in the app on any of the
  member's devices: from the trees of folder backups, and for an image
  from its file index, a tree made at backup by the same walk that puts the
  blocks in file order, naming every file with its size, times and where
  its blocks lie in the image's streams.
- A file or folder can be: restored to where it was (only on the device it
  came from; the file that stands there now is never replaced, it stays beside
  as "letter (before restore).txt", unless it is the same), saved to a chosen folder, or "Saved to Files", which stores
  no bytes again when the file's chunks are its own (files of 64 KiB and
  more, and every file of a file-level backup), and copies otherwise.
- Search by name across a device's backups, and "Versions" of a path:
  every backup holding it, with sizes and dates.
- Restoring reads only that file's chunks, nearest pieces first.

## The Commonty USB

One bootable image does three things: restore a computer, back one up with
nothing running, and install a box (Before a box install). It is the box
installer image (`os/installer`) grown, not a second pipeline.

### What is on it

- NixOS, built by the flake like the box OS, reproducibly; released with the
  app and the OS, signed with the release key, named in the signed index as
  `usb.json` beside `os.json` and `app.json` (app.md, Getting it).
- The Commonty app's Linux build in a restore mode, shown full screen by a
  Wayland kiosk (`cage`), so it is the same screens and toolkit as the app.
- Firmware for common Wi-Fi and Ethernet chips (`linux-firmware`),
  NetworkManager, and the tools the restore drives: `cryptsetup` (LUKS, and
  BitLocker's format for opening, read-only), `sgdisk`, `efibootmgr`,
  `e2fsprogs`, `xfsprogs`, `btrfs-progs`, `dosfstools`, ZFS, and `ntfs-3g`'s
  `ntfsresize` for shrinking (approved, David 2026-12-20).
- The boot chain: Ubuntu's signed shim, GRUB and kernel with its modules
  (Booting it and Secure Boot).
- Nothing of any member's: no key, no name, no ticket. Anyone may have a
  copy. It knows the fleet only from `fleet.json`'s public facts.
- About 2 GB. Everything runs from memory; nothing is written to the stick
  in restore mode, and keys never leave memory.

### Making one

- "Make a restore USB" on any computer's Backups screen: the app downloads
  the newest `usb.json` and the image, checks the release signature and the
  image's hash, lists removable disks only (with size and model), asks which,
  and writes it raw: on Windows to the physical drive (one administrator
  prompt), on macOS to the raw disk (`authopen`), on Linux through udisks2.
  It reads the stick back and compares before saying done.
- From a machine that is not the member's (their only computer died): the
  same image and its fingerprint on commonty.org's download page, for any
  image writer. The image is not secret.
- From an Android phone over USB OTG: later.

### Booting it and Secure Boot

Decided (David, 2026-12-20): the second way below. Most PCs ship with
Secure Boot on, trusting only what Microsoft's UEFI CA signed. Our box OS
uses its own keys after install (os.md, Hardware), and installing a box
still enrolls them as today; a member restoring an unchanged laptop needs
Microsoft's signature. The ways considered:

- Ask the member to turn Secure Boot off in the firmware for the restore,
  and on again after. Works on nearly every PC; the USB's first screen
  shows how, by maker.
- Boot through a distribution's signed chain: Ubuntu's Microsoft-signed
  shim, its signed GRUB and its signed kernel (which carries signed ZFS
  and most drivers), with our own system as the image the kernel starts.
  Boots with Secure Boot on or off, as Clonezilla's Ubuntu-based edition
  does. The kernel's lockdown then refuses unsigned modules, which we do
  not need.
- Our own shim, reviewed by the shim review board and signed by Microsoft:
  months, an organisation behind it, and a paid EV certificate.

So the stick's EFI partition holds Ubuntu's signed `shimx64.efi` (as
`\EFI\BOOT\BOOTX64.EFI`), its signed `grubx64.efi` and a `grub.cfg` that
starts Ubuntu's signed kernel with our NixOS initrd and system; the
kernel's modules are Ubuntu's, matching it, signed. Firmware that refuses
it (Secure Boot with Microsoft's third-party CA turned off, as on some
Secured-core PCs) gets the first way, which the stick's page and the app's
"Make a restore USB" explain by maker.

### Signing in on a blank machine

The USB is a new device, so it signs in as any new device does
(accounts.md, Signing in), its keys in memory only:

- approved from a device the member already has, by the QR code or typed
  code the USB shows;
- or a security key (CTAP2 hmac-secret over USB, as the app on Linux);
- or the account's password, if it has one;
- or the recovery key, typed (the member's last resort when every device
  is lost: the house fire case).

It is added to the account as a temporary device, "Commonty USB, <date>",
and gets the current generation, which opens every backup. Accounts gain
temporary devices for it (David, 2026-12-20):

- A temporary device is never vouched for and holds only the use power
  (accounts.md, Losing things): it reads and writes the member's storage,
  and grants, removes, redirects and witnesses nothing.
- It expires by itself 24 hours after it was added: the users Worker drops
  it by its log time, boxes and the storage Worker refuse it once the
  expiry its link names has passed by their clocks, and the member's next
  device to sync signs it out of the chain.
- When the restore, check or backup ends, it removes itself at once: a
  device's request to remove itself is done without the wait other
  removals have, since it takes nothing from anyone else.
- Until then the member's other devices show it under the account's ways
  in, with the time it expires and "Remove".

### Restoring a computer

One restore for Windows and Linux, since both are block-level images:

1. The member picks the backup (newest first, with device, date and check
   state) and the target disk. The screen names the disk by model and size
   and what is on it, and nothing is written until the member confirms, as
   the box installer does.
2. First the old partition table goes, and what stands at the disk's ends: the
   marks of a disk array or pool it was once part of. The new table is written
   last, when everything on the disk was read back, so a restore that was cut
   off leaves a disk that no system takes for a whole one. It is the source's,
   with the same disk and partition ids, so whatever names them (Windows' boot configuration,
   `/etc/fstab`, `crypttab`, the initramfs) still points right. The source
   disk must not be attached at the same time (two disks with one id); the
   restore checks.
3. Each partition's streams are written to their extents; unused space is
   left as it is (discarded on an SSD). LUKS: the header is written back,
   the member types the old passphrase to open it, and the content is
   written through the mapping. The container is opened by its place on the
   target and never by its UUID, which a clone has too; and before anything is
   written through it, it has to show what was written on the target. Files dropped at backup (page and
   hibernation files, swap files) come back empty, so the system starts
   cold, never resuming another machine's hibernation.
4. Every chunk is checked before it is written; after writing, every
   written range is read back from the disk and compared with its chunk's
   hash.
5. The firmware's boot entry is made again with `efibootmgr`, pointing at
   the same loader path on the same EFI partition the source's entry named
   (its partition id is unchanged). If the source had none or the firmware
   refuses, the fallback `\EFI\BOOT\BOOTX64.EFI` is there already, or is
   copied from the loader the source's entry named. No boot loader is
   installed and no initramfs rebuilt: no code per distribution.
6. A larger disk: the partitions keep their places and the space after the
   last is left free; the app on the restored machine offers to grow the
   last partition into it (on Windows `Resize-Partition`, then `reagentc`
   if the recovery partition moved; on Linux `growpart` and the
   filesystem's own grow).
7. A smaller disk, when the used data fits (David, 2026-12-20): each
   partition that must shrink is restored onto a device-mapper join of its
   new, smaller place and a temporary overflow in memory, at its old size;
   the filesystem's own tool shrinks it (`ntfsresize` for NTFS, `resize2fs`
   for ext4, `btrfs filesystem resize` for btrfs), moving what lay past the
   end into the smaller place; the partition table is written with the new
   sizes, keeping every id; the overflow is dropped. Checked by the
   filesystem's own check and every file of 64 KiB or more compared with
   its chunks. XFS cannot shrink, nor LVM, LUKS-wrapped or ZFS partitions in
   version one: the disk picker says which partition is why and how much
   larger a disk must be. What overflows must fit in memory, less 1 GiB;
   otherwise the screen says how much is missing.

Windows on different hardware: its own storage drivers (AHCI, NVMe) start
on almost any machine. Intel's VMD or RST RAID modes need a driver Windows
does not carry; the restore detects them and tells the member to switch the
firmware's storage mode to AHCI, or the restore stops there. Injecting
drivers, as Macrium and Veeam do, is later. Windows reactivates by itself
when the hardware is the same; on a new machine it may ask for the product
key or the Microsoft account. Windows Hello PINs, passkeys kept in Windows
Hello and other TPM-held secrets do not move to a new TPM and are set up
again. A Linux kernel carries its drivers for almost any machine; a
TPM-bound LUKS unlock is enrolled again by the member (Taking an image,
Linux).

Macs have no computer restore: a Mac's chosen folders are restored from
the app (Restoring single files).

### Backing up from the USB

"Back up this computer" on the USB reads disks with nothing running on
them, so the copy is exact, for any system the USB can read: Windows NTFS
(used clusters from NTFS's own `$Bitmap`, read by our code; BitLocker
volumes opened with the 48-digit recovery key, or kept as raw ciphertext
when the member has no key, with a warning that it is then neither
compressed, deduplicated nor readable file by file), Linux filesystems and
LUKS opened with the member's passphrase, and anything else as its non-zero
blocks. Macs are not covered (above). It is the same backup, with the same checks, as one
made from the running system.

A Windows that was shut down with Fast Startup is hibernated, not off. The
USB detects it (the hibernation file's header) and asks the member to start
Windows and choose Restart, which shuts down fully, before backing up.

## Before a box install

David (2026-12-20): the installer backs up the machine it is about to erase,
checks the backup by reading all of it back against the stored
fingerprints, and only then allows the erase.

The box installer is the Commonty USB in install mode (above), so it has
the backup engine, the sign-in and the transport already.

### What the member sees

1. The USB starts, finds the machine's disks and what is on them: "This
   machine has Windows 11 on a 512 GB disk (310 GB used) and a 2 TB disk
   with files (1.2 TB used)."
2. "Back up before installing": sign in (above). The screen then offers
   where to: their Commonty storage, with the size first as in the app;
   or this USB stick, if it is large enough; or another disk plugged in.
3. Progress, as in the app: reading, uploading, then "Checking: reading
   every byte back", with its own bar and time left.
4. "Backup checked. Every chunk was read back and matched." Only now does
   the install screen offer the disks to erase, with the existing
   confirmation by name (os.md, Installation).
5. If the check fails: "The check failed: 3 chunks did not match. Nothing
   was erased." with Retry, which uploads the failing content again and
   checks again. Past it there is only the explicit skip (8).
6. A disk that is empty (no partition table and nothing but zeros in its
   first and last megabytes, or a new disk the firmware reports blank) needs
   no backup and says so.
7. A disk that is already a Commonty box's (its pools carry the box's
   marks) holds others' encrypted pieces, which backing up would not help:
   it is erased only through the box's removal (storage.md, Removing a box,
   and os.md, Removing a box), which the screen names.
8. "Skip the backup" (David, 2026-12-20), offered on the first screen in
   plain text, never as the main button. It shows a warning naming each
   disk and what is on it ("Windows 11, 310 GB used: everything on it will
   be gone, with no copy anywhere"), then a confirmation dialog in which the
   member types the disk's size as shown ("512 GB") for each disk to erase.
   Only then is a skip permit made for those disks.

### How the erase is held back

- The install engine (`core/cli`'s install, and the graphical installer on
  top of it) erases a disk only when it holds an erase permit for that disk.
- A permit is made in two ways only: by the checker, after a full
  read-back passed and the disk itself was read and compared with the backup
  (every partition is in it or holds only zeros, every block copied is the same
  still, and nothing is in use that was not then; what a dropped file held, as
  a swap file, is not asked); or by the skip confirmation (What the member sees, 8),
  for the disks it named. A permit says which it is, and the install log
  and the box's first report say a disk was erased without a backup. A
  permit names: the disk's identity (serial number, model, size, the partition
  table's hash, and hashes of its first and last 16 MiB and of each
  partition's first MiB), the backup
  checked, the check's result over every chunk, and this boot's random
  session id. It is sealed with a key made at boot and kept in memory, so
  a permit from another boot, another USB or a file cannot be used.
- The disk is compared last, after the read-back from the boxes, which may take
  hours (`a_disk_written_to_during_the_read_back_gets_no_permit`).
- **Before any page offers to erase a disk** it must keep this too: the permit it
  acts on comes from a comparison made after the read-back, and a disk with
  anything mounted from it is refused. A page that runs on the system it would
  erase from refuses a mounted disk.
- The engine refuses one too, whatever the page did. A permit is only made for a
  disk that is held (`permit::Held`). On Linux a disk is opened so only when the
  kernel says that nothing on it is mounted or open, on any partition, and until
  it is closed nothing can be. The check, the permit and the erase or the restore
  go through that one opening: the disk is not looked for by its name again, and
  one that was let go in between needs a new check, for what was written in the
  middle of it or in an encrypted partition shows at none of the places its
  identity is taken from. (A program that runs as root and writes to the disk
  without mounting it is not kept out.) On Windows and macOS no disk is held yet,
  so none is erased or written.
- An encrypted partition on a held disk is opened with cryptsetup through a loop
  device over its place, made from the same opening (`container.rs`).
- A VM test (`tests/backup/whole-disk.py`) has root and a kernel with LVM and
  encrypted partitions: a mount, swap, an open encrypted partition and an LVM
  volume each keep a disk from being written, and nothing on a held one can be
  mounted. Then a small system with a boot partition, an encrypted partition and
  LVM is saved and put back onto a larger, used disk while its source stays
  attached, and a second machine starts by UEFI from that disk alone.
- Just before erasing, the engine reads the disk's identity again and
  compares; a disk that changed since, or is not the one named, is not
  erased. Checked again, it gets a new permit, which replaces the old.
- A restore writes over a disk by the same permit and no other way
  (`permit::Target`).
- In the code, the permit type has no public constructor: only the
  checker's successful end and the skip confirmation (which takes the typed
  answers and checks them against the disks) return one, and the erase
  function takes one.
- The admin's command-line install over SSH (`commonty stick`, nixos-anywhere)
  gets the same rule: the installer on the machine runs the backup and
  check, and the admin's command waits for the permit, sent over the
  ticket's authenticated channel, before it starts disko. Today's honour
  flags (`--backed-up <where> --restore-tested`, `--nothing-to-keep`) go;
  `--skip-backup` takes their place, with the same warning on the admin's
  terminal and the disk sizes typed back. This is a guard against
  mistakes, not against the admin, who is root on the installer.

### Reaching storage before the machine is a box

- The USB is a member's device for this, not a box: it signs the member in
  (approval, security key, password or recovery key) and reaches the boxes
  as the app does, directly in the house or through the relay, from the
  boxes list the storage Worker signs. Nothing about the machine's future
  as a box is involved yet; the box's own identity is made later, by the
  install.
- When the check has passed, the USB removes itself from the account and
  clears its keys from memory before the install starts, so the new box
  never holds a member's key.

### With no network or no storage

The first box of a new fleet has no storage to back up to, and a machine
may have no network the USB can use. Then:

- **To the USB stick or another disk.** The stick's free space is a
  partition the USB creates on first use; another disk is any disk
  plugged in that is not chosen for erasing. The installer refuses to
  erase a disk that holds the backup, and refuses a backup target that is
  among the disks to erase, comparing disk identities, not names.
- The local backup has the same format as one in storage (snapshot, trees,
  streams, sealed chunks in bundles), in a folder on that disk.
- Its key: if the member could sign in (the users Worker answered) but the
  boxes did not, it is sealed to the account's public key, as saving while
  locked is (app.md), so any of their devices opens it later. If there is no
  account yet, it is sealed to a new backup key shown as words, like the
  recovery key, typed back before the backup starts; later the app can take
  it into storage with that key.
- The check is the same full read-back, from the disk itself: read with
  `O_DIRECT` so the page cache cannot answer instead of the device, after
  the stick has been synced and its caches dropped, every chunk compared
  with its fingerprint.
- Later, "Bring in a backup from a disk" in the app uploads it into
  storage (dedup skips what is there), checks it there, and offers to
  delete the copy on the disk.

## Threats

Each threat has a test; the test names are the ones the PRs add.

| Threat | Met by | Test |
| --- | --- | --- |
| A box reads a backup | Sealed chunks, bundles and records; keys only on the member's devices | `backup_objects_open_with_no_box_key`: every object a box holds fails to open with any key a box has; a property test over random backups |
| A box learns file names, sizes or the device from what it stores | Names, sizes and layout only inside sealed records; chunks in padded bundles | `box_view_has_no_names`: the box-side store of a backup of a tree with known names contains no name, path or device string, and no object whose size equals a chunk's |
| Confirming that a member has a known file through dedup | Chunk names keyed per space; dedup inside the space only | `dedup_never_crosses_spaces`: two accounts back up the same file; no stored object is shared or equal |
| A box serves changed or old chunks | Every piece checked against its signed fingerprint, every chunk against its keyed hash and key commitment, before use and before any byte is written to a disk | `restore_refuses_altered_chunk`: a box flips a byte; restore fetches elsewhere, and with every box bad, stops without writing |
| A box rolls a backup list back to hide new backups | Heads never go back (storage.md, Anti-rollback) | `backup_list_never_rolls_back` |
| Upload finished but the data is not there | A backup counts only when every bundle is Stored; read-back checks | `backup_not_listed_until_stored`; `readback_detects_missing_piece` |
| A bug frees a chunk a backup needs | Cleanup reads every backup's chunk list again before freeing; write barrier for uploads in flight; Lean model extended | `cleanup_keeps_chunks_of_every_backup` (random sequences of backups, deletions, thinning, uploads and crashes); proof 5 extended to backup chunk lists |
| A stolen unlocked device or ransomware deletes backups | Deliberate confirmation with the device's prompt; 30 days in "Recently deleted"; deletions sync | `deleted_backup_restorable_for_30_days`; `thinning_keeps_newest_and_pinned` |
| Ransomware encrypts files, then the next backup takes them | Backups are versions: old ones stay; a mass change (over a third of files changed since the last backup) is shown before thinning removes anything older | `mass_change_holds_thinning` |
| A lost restore USB gives access | It carries no key and no name; keys live in memory only for one restore | `usb_image_contains_no_secret` (scans the built image); `usb_writes_nothing_in_restore_mode` |
| A USB left signed in | A temporary device: removes itself at the end, expires by itself after 24 hours, holds only the use power | `usb_device_removes_itself`; `temporary_device_expires_after_24h`; `temporary_device_cannot_grant` |
| A tampered USB image | Signed by the release key, checked by the app before writing, read back after | `make_usb_refuses_unsigned_image`; `make_usb_verifies_written_stick` |
| Restore writes to the wrong disk | Disks named by model and size, confirmation, removable-only when making a USB, the source disk detected by GUID | `restore_refuses_unconfirmed_disk`; `make_usb_lists_removable_only` |
| The installer erases before a checked backup exists | Erase permit only from a passed full read-back, bound to disk identity and this boot | `wipe_refused_without_permit`; `wipe_refused_when_check_fails`; `wipe_refused_after_interrupted_backup`; `permit_for_other_disk_refused`; `permit_from_other_boot_refused`; `disk_changed_after_check_refuses_wipe`; `backup_target_cannot_be_wiped`; `check_reads_device_not_cache` |
| Skipping the backup by mistake | A skip permit only after the warning and every disk's size typed back; only for the disks typed | `skip_needs_every_disk_confirmed`; `skip_permit_covers_only_named_disks` |
| A restore boots the wrong system, or none | Same disk and partition ids; the boot entry made again from the source's, or the fallback path | `restore_keeps_disk_and_partition_ids`; `restore_recreates_boot_entry` |
| Shrinking loses data | Only a filesystem's own tool shrinks; checked by its own check and files compared; XFS, LVM, LUKS and ZFS refused | `shrink_restore_matches_files`; `shrink_refused_for_xfs` |
| A restored machine holds another device's key | Device keys stay in secure hardware; the Linux fallback's key file is dropped from the image | `image_drops_device_key_file` |
| The privileged helper is abused by another program | Runs only snapshot, freeze and raw-read steps; reachable only by the user's own app (pipe ACL on Windows, polkit rule on Linux); holds no key | `helper_refuses_other_caller`; `helper_refuses_unknown_step` |
| BitLocker or FileVault content leaves the machine unencrypted | It is read through the volume and encrypted by Commonty before it leaves; nothing is written unsealed to any disk | `image_chunks_sealed_before_upload` |
| A restored Windows is left without BitLocker | The app on the restored machine shows it at once and offers to turn it on | `restored_windows_warns_bitlocker_off` |
| A hostile name in a backed-up tree (`..`, absolute paths) on restore | Paths built only below the target, as the drive's names (files-drive.md, Names) | `restore_never_escapes_target` (property test) |
| A live Linux image that is not consistent | What was written meanwhile is read again, the last of it frozen; one that does not settle is no backup; the USB for an exact copy | `live_image_that_does_not_settle_saves_nothing` |
| The schedule drains a battery or a metered plan | Never starts on battery or metered; pauses under 20% | `schedule_skips_battery_and_metered` |

## Dependencies

David's rule: libraries only where security- or data-loss-critical or
unavoidable, each new one approved by him first. For approval:

- Windows: no new crate. The `windows` crate gains features:
  `Win32_Storage_Vss` (the shadow copy requester), `Win32_System_Ioctl`
  (volume bitmap, retrieval pointers), `Win32_System_Power` (staying awake,
  battery), `Win32_System_Pipes` and `Win32_Security` (the helper's pipe and
  its ACL), and `Networking_Connectivity` (the network's cost). Some may be
  in the tree already through the drive (files-drive.md).
- macOS: no new crate. Folder backups need no helper (David,
  2026-12-20: no whole-computer Mac backups).
- Linux: no new crate. `ioctl`s (`FIEMAP`, `FIFREEZE`, `BLKGETSIZE64`)
  through `libc`, already in the tree; the snapshot tools are the system's
  (`lvcreate`).
- Android: no new library. Platform APIs from Kotlin in `app/android`, Rust
  through `jni`, as the drive.
- Shared: no backup library (Prior art). zstd and FastCDC are in the tree;
  the higher levels and the adaptive level (Compression) are the same
  crate. A dictionary per backup needs nothing new.
- The Commonty USB, not crates but programs in the image, approved as a
  set (David, 2026-12-20): `cage` (the kiosk), `linux-firmware`,
  NetworkManager, `cryptsetup`, `gptfdisk` (`sgdisk`), `e2fsprogs`,
  `xfsprogs`, `btrfs-progs`, `dosfstools`, ZFS (already in the box OS),
  `ntfs-3g` (`ntfsresize`), and Ubuntu's signed shim, GRUB and kernel
  packages. `efibootmgr` is in the installer already.
- Our own code where a library would be easy to reach for: the used-block
  maps (NTFS `$Bitmap`, FAT, ext4's group bitmaps, XFS's free-space btrees,
  btrfs's chunk tree, LUKS and LVM headers), each a few hundred lines,
  checked against the filesystem's own tools (`ntfsinfo`, `dumpe2fs`,
  `xfs_db`, `btrfs inspect-internal`) on images the tests make; the GPT
  read by us and written back as its exact bytes.

## Tests

The engine (`core/backup`, unit and property tests):

- A backup then a restore of random trees (names, attributes, hard links,
  sparse files, xattrs, ACLs) gives back every byte and attribute.
- Image streams: random partitions with random fragmentation; the
  file-order streams and the extent map rebuild the partition bit for bit,
  and every file of 64 KiB or more is its own chunks.
- Used-block maps: on loop devices, filesystems made by `mkfs.ntfs`,
  `mkfs.vfat`, `mkfs.ext4`, `mkfs.xfs`, `mkfs.btrfs`, inside LUKS and LVM,
  filled with random files; the map equals the filesystem tool's own
  account, and an image restored onto a second loop device passes `fsck`
  and gives back every file.
- Dedup: the same files in a folder backup, a computer image and Files are
  stored once (counted in the space's index).
- Incremental: a second backup after small changes reads only changed
  files (file-level) and uploads only new chunks; measured, not hoped.
- Retention: random schedules and deletions never remove the newest, the
  newest checked, or a pinned backup.
- Compression: every chunk of the benchmark corpus decompresses to the
  same bytes at every level and with every dictionary; the adaptive level
  never changes what decompresses.
- The erase permit: the tests in Threats, on a fake disk layer that counts
  writes (any write to a disk before a permit fails the test).

Through the app and VMs:

- Windows on GitHub's runners: VSS snapshot, image, single-file restore;
  in a VM, back up a Windows image from the images library (images.md),
  restore it from the USB onto a blank disk of a different size on
  different virtual hardware (SATA to NVMe), boot it, and compare files.
- Linux: the same, in VM tests, per filesystem rather than per
  distribution (the restore has no per-distribution step): ext4, LUKS with
  ext4, LVM, btrfs and XFS roots, restored onto a disk of another size,
  booted, files compared; shrinking on ext4, btrfs and NTFS.
- macOS on GitHub's runners: folder backup and single-file restore.
- Android emulator: each collector, each restore, SMS readable in the
  backup browser, the restricted-settings path.
- The USB: built image boots in a VM with Secure Boot on (signed chain) and
  off; signs in with a stand-in approving device; "Check a backup" reads
  everything and writes nothing.
- The installer: a VM with a Windows disk, booted from the USB in install
  mode; the install engine refuses to erase until the check passes; a box
  that fails a chunk during the check keeps the disk untouched.
- The window: a running backup and a check never take a frame over 16 ms
  and never hold the storage client across a step (storage's Reading on the
  device rules).

## Build plan

David (2026-12-20): the whole service is the feature, so at most three
large PRs, each finished with its own tests passing before it is merged.
Each updates this page's Built and not yet and
`docs/internal/dependencies.md` where it adds anything.

1. This design, storage for backups (backup records at
   `.commonty/backups/`, chunk lists read by cleanup, the write barrier for
   long uploads, the adaptive zstd level, reads that bypass the device's
   cache for checks, proof 5 extended), the engine (`core/backup`:
   snapshots, trees, image streams, used-block maps, retention, the size
   estimate, resume, the checks, the erase permit type), folder backups on
   all three computers, Windows and Linux block images with their helpers,
   and restoring in the app: the Backups screen, browse and single-file
   restore, delete and "Recently deleted".
2. The Commonty USB (the image from `os/installer` with Ubuntu's signed
   boot chain, the kiosk app in restore mode, `usb.json` in releases, "Make
   a restore USB", temporary devices in accounts), bare-metal restore of
   Windows and Linux with shrinking and the boot entry, "Check a backup",
   the installer's backup and full read-back before any erase with the
   explicit skip, offline backup from the USB and "Bring in a backup from a
   disk".
3. Phone backups on Android (collectors, restore, SMS readable in
   Commonty), the schedule, throttling and retention settings.

## Open

For David:

1. Live Linux images: decided, see Taking an image, Linux. One that does not
   settle is no backup, and it says so.
2. ZFS partitions are kept as their non-zero blocks in version one (no
   used-block map of our own for ZFS yet), so they cost more reading and
   cannot shrink. Enough for now?

## Built and not yet

Built (storage, `core/storage/store/src/backup.rs`; API and where it differs
in core/storage/NOTES.md, Backups):

- Backup records and chunk lists at `.commonty/backups/<device>/<time>`,
  committed only once every bundle they name is Stored; upload sessions
  whose pins are on the device's disk, survive a crash and lapse after 14
  days untouched, with synced checkpoints of an upload's chunks; a device
  never acknowledges a cleanup mark on a bundle it still needs.
- Cleanup reads every backup's chunk list (listed, recently deleted, in
  flight) again just before freeing; deletions sync; "Recently deleted" for
  at least 30 days, both watched by the cleaning device and past the date the
  deletion carries, then forgotten, once every box and device was heard.
- Adaptive zstd per chunk (probe at 1, raw under 2%, 3 to 19 from measured
  speeds, every compressed chunk decoded and compared), with no format
  change; read-back from the boxes, per chunk and per piece; sizes and the
  estimate.
- Tests: `store/tests/backups.rs`, above all `cleanup_keeps_chunks_of_every_backup`
  (random histories on two devices, crashes, and a clock that is wrong and put
  right). Proof 5 extended (`proofs/model/Storage/BackupGC.lean`); the 30 days
  proved on the code (`waiting.rs`).

Built (the engine, `core/backup`, `commonty-backup`; storage reached
through its `BackupStore` trait, with an in-memory store for tests):

- The snapshot record (versioned, one encoding per value), trees with every
  attribute listed under Trees, the full chunk list, commit (completeness,
  chunk list, every chunk stored, then the record, then the pins dropped).
- Image streams: the partition table kept whole (both GPT copies, the MBR
  and every extended boot record, the post-MBR gap), file-order streams
  for files of 64 KiB or more cut with storage's own chunker, the
  volume-order rest, the extent map, the file index; restore and
  read-back; single files from the index.
- Used-block maps by our own code: FAT12/16/32, NTFS (`$Bitmap` through
  the MFT and its run list), ext2/3/4 (group bitmaps, flex_bg,
  BLOCK_UNINIT, meta_bg), XFS (by-block free-space btrees), btrfs (chunk
  and device trees, single device), swap, LUKS1/2 (header raw, content
  through the opened mapping), LVM2 (metadata raw, linear volumes through
  their segments), ZFS and anything else as non-zero blocks. FIEMAP
  through libc (btrfs's logical addresses mapped); the
  `RetrievalPointers` trait for the Windows part.
- Putting files back (`files.rs`), the one way in for the app, the USB and the
  restore test: `restore_backup` puts every folder of a backup under a folder
  that is there, `restore_entry` one file or folder, beside what is there or
  where it was. What stood there is kept (`kept`), never replaced, in the app,
  from the USB and in the restore test alike. The answer says what came back,
  what under another name, and what not; only `Restored::whole` says that all did. It writes through no link,
  never two files to one name (on Windows `a.txt` beside `A.txt` comes back as
  `a (2).txt`), and changes a name the system cannot hold. Owners, extended
  attributes and ACLs are recorded and not put back yet.
- A whole computer (`computer.rs`): `save` takes disks as something that can be
  read, and commits one backup of all of them; `put_back` writes one disk of it
  onto one of the same size or larger, and reads all of it back. The disk is
  covered to the last byte but for free space: the partition table, each
  partition, and what lies outside every partition, where boot loaders and other
  tools leave things. A table that cannot be read, or that names what is not on
  the disk, is kept with the disk as one piece. Nothing is written before every
  chunk is known to be there, a disk with other sectors than the table counts in
  is refused, and the read-back is from the disk itself: it is made to write out
  first (`WriteAt::settle`). The disks must hold still: `save` notices a change
  only at the ends of a disk, of each partition and of what an encrypted one
  holds, and at each LVM volume's start, and then saves nothing. What a backup
  does not have is in its record (`Snapshot::left_out`): what was in swap, the
  computer's disks that were not saved, and the firmware's settings.
  Of a running Linux `still.rs` makes such a point; of a running Windows nothing
  does yet, and nobody calls
  this yet.
- Restore planning (write order, read-back, ids kept, the boot entry from
  efibootmgr's record or the fallback path, refusal while the source disk
  is attached, shrink per filesystem with the overflow in memory, XFS, LVM,
  LUKS and ZFS refused with the size needed); paths only below the target.
- Retention, the size estimate with its compression sample, resume state,
  the time-left estimate, the checks (completeness, full, added, monthly
  1% and 20 files, damage), the read path past the page cache (O_DIRECT),
  the live-image rounds, and the erase permit with its gate.
- Tests: unit and property tests in the crate, and `tests/filesystems.rs`,
  which makes each filesystem on an image file with its own mkfs and
  compares the map with `dumpe2fs`, `fsck.fat`, `ntfsinfo`, `xfs_db
  freesp`, `btrfs inspect-internal` and `cryptsetup luksDump`, then
  restores onto a second file and runs the filesystem's own check; one saves a
  whole disk with four of them, with a GPT and with an MBR that has logical
  partitions, and looks at what came back with `sfdisk` and their tools (the Nix
  check `backup` puts the tools on PATH and fails if one is missing).
  Threat tests: `restore_never_escapes_target`, `thinning_keeps_newest_and_pinned`,
  `mass_change_holds_thinning`, `image_drops_device_key_file`,
  `restore_refuses_altered_chunk`, `live_image_that_does_not_settle_saves_nothing`, every
  erase-permit test in Threats, and engine-level `restore_keeps_disk_and_partition_ids`,
  `restore_recreates_boot_entry`, `shrink_refused_for_xfs`.

Built (folder backups, `app/backup`, `commonty-app-backup`):

- `folders.rs`: the chosen folders scanned and read live, file by file. A file
  that changed while it was read is read again, up to three times. One that is
  as the parent backup has it (size and times) is not read, unless it was last
  written while that backup ran or within 3 s before: then its times may hide a
  change. What takes a file's name after the scan, a link or a pipe, is not
  read. All that was chosen and is not in the backup is in its record.
- `store.rs`: the engine's store over the storage client, which is lent for one
  step at a time, a check included (a bundle at a time). A commit waits until
  the app's uploader has brought the bundles to the boxes. A committed record is
  never written again: each check of it is a file of its own under
  `.commonty/backup-checks/<device>/<time>/`.
- `place.rs`: where an entry was, for putting it back there.
- Tests: `app/backup/tests/client.rs`, through the real storage client with
  boxes in memory: back up twice, restore on another device; a stop; a box that
  is away; damage.

Built (the Backups page, `app/tauri/src/backups.rs` and
`app/web/screens/backups`), for computers:

- Choosing folders, the size first, a backup with its progress, pause and stop,
  the read-back after it and what it said, the table with each backup's check
  and how much it left out, the schedule, going on after a lock.
- Browsing, search, versions; putting back where it was (what stands there is
  kept beside it), into a folder, or into Files, where a file's chunks are the
  member's own and none is sent again. What could not be put back is named.
- Deleting, and Recently deleted.
- The settings every device shares (`.commonty/backup-settings`): each writes
  over the version it read, and keeps what a later version of the app added.
  What two devices wrote apart is joined.
- A computer set up again (a Forgot PIN, a cleared TPM) is a new device to the
  account. A note in the app's folder (`backups-here`) says which ids it had:
  its folders, its schedule and when that last ran go along at the next look,
  which the schedule takes too, and the backups made under them stay this
  computer's (`app/backup/src/again.rs`). The old line stays: on a cloned disk
  the note is another computer's too, and the first still backs up under it. Where nothing tells that it is the
  same one, and one of its name backed up, the page says "Backups are off.
  Choose folders again."
- **Nothing is thinned.** Every backup stays until the member deletes it: the
  retention rule is built and nothing runs it, so the page has no setting for it.
- Tests: the walk draws every state of the page (`walk_backups.rs`), and
  `--door-test` makes a backup, checks it, puts it back over a changed file and
  into Files, deletes it and brings it back, with the window's own code, a real
  device and boxes that are folders on the disk (`backupstest.rs`).
- Not on the page yet, as it does not exist: whole computers, phones, "Make a
  restore USB", keeping one backup from thinning, the monthly check, an upload
  limit, background priority, the tray's progress.

Not yet: the readers of a
running system (VSS and the helper on Windows, the Linux helper), multi-device
btrfs and LUKS inside an LVM volume (kept as non-zero blocks), the USB, phones
(Build plan).
