# Device backups

Status: designed 2026-12-20 from David's decisions below; nothing built.
What is open for David is listed near the end, most important first.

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
| Relax-and-Recover (ReaR) | Linux bare metal: file-level backup, plus a record of the disk layout; the rescue system recreates partitions, LUKS, LVM and filesystems, restores files and reinstalls the boot loader | The Linux restore, whole: layout record, recreate, restore, boot loader in a chroot, same filesystem UUIDs | Its shell scripts and per-distro patches; we keep a tested list of distributions |
| Time Machine | APFS local snapshots, file-level, hourly, thinned to daily then weekly; restore by reinstalling macOS and Migration Assistant | The Mac answer: a snapshot of the Data volume, file-level; macOS itself comes from Apple at restore | Nothing else is open to us |
| Windows File History, System Image | File History copies library folders; System Image (wbadmin, VHDX) is deprecated since 2017 though still shipped; the newer Windows Backup app saves files and settings to OneDrive, no image | That Windows itself offers no supported image tool, which is why members need this | |
| Seedvault | Android's open backup transport, built into GrapheneOS, CalyxOS and LineageOS; keyed chunk ids, zstd, encrypted, restic-like snapshots | On Android, the only way to app data without root is to be the transport, which needs the ROM. Seedvault can write to any Storage Access Framework location, so to Commonty's drive (Phones) | Being a transport ourselves: it needs `android.permission.BACKUP`, a privileged permission only a ROM grants |
| Android's backup APIs | Auto Backup and key-value backup through the system's transport (Google's, or Seedvault); apps may opt out (`allowBackup=false`) and are then skipped | Nothing directly: an ordinary app cannot call them for other apps | |
| Apple's limits | iPhone: no access to other apps' data, messages or call log; only Photos, Contacts, Calendars and files the person picks. Mac: the system volume is sealed and signed by Apple; Apple Silicon boots no outside system from USB | The Mac design follows from them (macOS) | |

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

- **Computer**: everything needed to rebuild the machine on new hardware:
  its disk layout, its boot loader and every file. The system disk always;
  other internal disks are listed with their sizes and included when
  ticked; removable and network disks never. How it is read differs by
  system (Taking an image).
- **Folders**: chosen folders, file-level, on any computer.
- **Phone**: what an ordinary app can reach on Android (Phones).

Each backup is a snapshot: a sealed record in the member's personal space,
at `.commonty/backups/<device>/<time>`, hidden from Files and the drive as
mail and the app's settings are. It names:

- the device, the kind, when it was taken and how long it took;
- the source: system and version, machine model, disks with sizes, the
  partition table, encryption found, the boot loader (computers);
- one entry per filesystem or folder: a root tree, or for a Windows volume
  an image stream (below);
- its parent (the backup the change detection started from);
- the exclusions used, and the checks it has passed (Checks).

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

### Windows image streams

A Windows volume is kept as its used clusters, not as files, so that it
comes back block for block: boot records, the MFT, security, reparse
points, alternate streams, hard links, compression and everything Windows
keeps inside NTFS that a file copy loses. To keep dedup with the member's
other machines and their Files, the clusters are put in file order:

- A file of 64 KiB or more: its clusters, in the file's own order (from
  `FSCTL_GET_RETRIEVAL_POINTERS` on the snapshot), chunked as a file of its
  own. So a large file is the same chunks here, on another PC and in Files.
- Everything else (small files, the MFT, metadata, free-but-used clusters
  the bitmap marks): in volume order, chunked as one stream.
- The extent map says where each range of each stream goes on the volume.
  It is sealed in the snapshot record.
- NTFS-compressed, WOF-compressed (CompactOS) and EFS files are kept as
  their raw clusters (what is on the disk), so the image is exact; their
  readable content is not stored a second time, so the file browser offers
  them only as part of a whole restore.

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
- BitLocker: the snapshot is read through the filesystem, so the image holds
  the volume's content, not BitLocker's ciphertext (which only the same
  TPM or the recovery key opens, and does not compress or dedup). The
  image is encrypted by Commonty like everything else. The restored volume
  comes back unencrypted, and the app on the restored machine says so at
  once and offers to turn BitLocker on there (with that machine's TPM).
- Not in version one: dynamic disks and Storage Spaces; the app says so and
  offers a folder backup instead.

### macOS

- The system volume is Apple's, sealed and signed (the signed system
  volume): nobody but Apple can write a bootable one, and on Apple Silicon
  no outside system boots from USB. So a Mac is backed up as its Data
  volume, file-level, and restored onto a macOS that Apple's own Recovery
  installs (Restoring a Mac). This is Time Machine's design, and the one
  that works.
- A moment is frozen with a local APFS snapshot (`tmutil localsnapshot`),
  mounted read-only (`mount_apfs -s`) by a privileged helper the app
  registers with the system (`SMAppService`), which asks for an
  administrator once. Reading other users' and protected folders needs
  Full Disk Access, which the person grants in System Settings; the app
  says which files it could not read when it is missing. The snapshot is
  deleted when the backup ends.
- Whether `tmutil localsnapshot` and the read-only mount work for an app
  signed ad hoc, as ours is, on current macOS, is the first thing the macOS
  PR proves; Apple's snapshot entitlement for backup vendors is the
  fallback and needs a paid developer account (Open).
- FileVault: the snapshot is read through the mounted, unlocked volume, so
  FileVault is invisible to the backup, as BitLocker is.
- Excluded as Time Machine excludes: its standard exclusion list and items
  marked with the `com_apple_backup_excludeItem` attribute, caches, and the
  app's own storage folder.

### Linux

File-level from a snapshot, plus a record of the layout, as ReaR does:

- btrfs: a read-only snapshot of each subvolume being backed up
  (`btrfs subvolume snapshot -r`), deleted afterwards.
- ZFS: `zfs snapshot` of each dataset, read through `.zfs/snapshot`.
- LVM: a classic snapshot of each logical volume when its volume group has
  room (a tenth of the volume, at least 1 GiB), mounted read-only,
  removed afterwards; thin volumes take thin snapshots.
- Anything else (ext4 or XFS on a plain partition, the common case): no
  snapshot exists. The app reads the files live, re-reads any file whose
  size or times changed during its read, and marks a file it could not read
  steadily. The backup says it was taken live. For a perfectly consistent
  copy, the Commonty USB backs the machine up with nothing running (Backing
  up from the USB).
- The layout record: partition tables, LUKS containers (UUID, cipher,
  sector size; never the header's key slots), LVM, mdraid, btrfs
  subvolumes and ZFS pools and datasets with their properties, every
  filesystem's type, UUID, label and options, `/etc/fstab` and
  `/etc/crypttab`, and the boot loader found (systemd-boot, GRUB, or NixOS's
  own generations).
- Snapshot commands need root: the app asks through polkit for one helper
  that runs only the snapshot and mount steps; the reading is the app's own
  process with `CAP_DAC_READ_SEARCH` granted to that helper only for the
  run. Without root, a computer backup is offered as a folder backup of the
  home folder.
- LUKS: the snapshot is read through the opened mapping, so it is content,
  as for BitLocker and FileVault. TPM-bound unlocks (`systemd-cryptenroll`)
  are recorded and enrolled again on the new machine.
- Excluded: `/proc`, `/sys`, `/dev`, `/run`, `/tmp`, swap files, `~/.cache`,
  other mounts (network, removable, FUSE, the Commonty drive), container
  images unless asked.

### What is never backed up

On every system: the Commonty drive's folder (its files are in storage
already), the app's own storage folder and caches, and the device's
Commonty key. A restored machine signs in as a new device (Signing in on a
blank machine).

## Phones

### Android, honestly

An ordinary app installed from an APK can back up:

| What | How | Restore |
| --- | --- | --- |
| Photos and videos | The Photos backup (photos.md, Backup), unchanged | Already in Photos; "Download to this phone" puts them back in the gallery |
| Files in shared storage (Documents, Download, Music, a messenger's export folder) | Folders the person picks through the Storage Access Framework, kept granted; or all of shared storage with "All files access" (`MANAGE_EXTERNAL_STORAGE`), which an app outside the Play Store may ask for | Written back to the same folders |
| Contacts on the phone | `READ_CONTACTS`, kept as vCard 4 | `WRITE_CONTACTS`, into the phone's local account; contacts synced from a Google or other account come back through that account and are skipped |
| Call log | `READ_CALL_LOG` | `WRITE_CALL_LOG` |
| SMS and MMS | `READ_SMS` | Only the default SMS app may write messages: Commonty asks to become it for the restore, writes, then hands the role back. That means the app carries the parts Android requires of an SMS app (Open) |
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

### When it counts

- A backup exists once its snapshot record is committed, which happens only
  after every bundle it names is Stored on the boxes (storage.md). Before
  that the Backups screen shows it as "Uploading", never as a backup.
- Chunks uploaded for it are pinned against cleanup by storage's write
  barrier while it runs, and named by the committed record after.

## Retention and deleting

- Backups taken on demand are kept until the member deletes them.
- Scheduled backups are thinned, by default: the newest four, then one a
  month for twelve months; older ones go (Open, for the numbers).
- Never thinned: the newest backup of a device, the newest one that passed
  a full check (Checks), and any the member pinned ("Keep this backup").
- Deleting a backup is deliberate: the confirmation names the device and
  date and the size freed; on a phone it takes the phone's own prompt, as
  deleting for good does (accounts.md, Signing in). It is written as a
  deletion that syncs, so no other device brings it back.
- Thinning and deletion remove snapshot records only. The chunks go when
  storage's cleanup finds nothing naming them: no other backup's chunk
  list, no file, no Photos entry, nothing in flight. Cleanup reads every
  backup's chunk list again just before freeing, never a kept counter alone
  (photos.md's rule).
- Deleted backups wait in a "Recently deleted" list for 30 days before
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

The Backups screen shows, per backup, "Checked" with the date and kind of
the last check, or what failed. A chunk that fails is fetched from other
pieces (repair), and if it cannot be made whole the backup is marked
damaged and the next backup uploads that content again (it is no longer
skipped as known).

## Restoring single files

- Every backup of every device can be browsed in the app on any of the
  member's devices, from the trees (computer and folder backups, Mac and
  Linux images) or the file order of a Windows image's streams.
- A file or folder can be: restored to where it was (only on the device it
  came from), saved to a chosen folder, or "Saved to Files", which stores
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
  BitLocker's format for opening, read-only), `sgdisk`, `mkfs` for ext4,
  XFS, btrfs and FAT32, ZFS, `ntfs-3g`'s `ntfsresize` for shrinking (Open).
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

Most PCs ship with Secure Boot on, trusting only what Microsoft's UEFI CA
signed. Our box OS uses its own keys after install (os.md, Hardware), so the
installer never needed Microsoft's signature; a member restoring a laptop
does. Three ways (Open, 1):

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

The recommendation is the second, with the first as the fallback the
screen explains.

### Signing in on a blank machine

The USB is a new device, so it signs in as any new device does
(accounts.md, Signing in), its keys in memory only:

- approved from a device the member already has, by the QR code or typed
  code the USB shows;
- or a security key (CTAP2 hmac-secret over USB, as the app on Linux);
- or the account's password, if it has one;
- or the recovery key, typed (the member's last resort when every device
  is lost: the house fire case).

It is added to the account as "Commonty USB, <date>", like any device, and
gets the current generation, which opens every backup. When the restore or
check ends, it removes itself. Accounts gain one rule for this: a device's
request to remove itself is done at once, without the wait other removals
have (accounts.md, Losing things), since it takes nothing from anyone else.
If it never gets that far, the member's other devices show it under the
account's ways in with "Remove", and remind until it is gone (Open: an
expiry of its own).

### Restoring a Windows computer

1. The member picks the backup (newest first, with device, date and check
   state) and the target disk, which must be at least as large as the
   source's partitions end to end. The screen names the disk by model and
   size and what is on it, and nothing is written until the member
   confirms, as the box installer does.
2. The GPT is written as the source's, with the same disk and partition
   GUIDs, so Windows' boot configuration, which names them, still points
   right. The source disk must not be attached at the same time (two disks
   with one GUID); the restore checks.
3. Each volume's streams are written to their extents; the EFI partition and
   raw partitions likewise; the MSR is left empty. Files excluded at backup
   (page file, hibernation file) come back empty, so Windows starts cold,
   never resuming another machine's hibernation.
4. Every chunk is checked before it is written; after writing, every
   written range is read back from the disk and compared with its chunk's
   hash.
5. On a larger disk, the recovery partition is placed at the end and the
   space after C: left free; on first sign-in the app on the restored
   Windows extends C: into it (`Resize-Partition`) and registers the
   recovery environment again (`reagentc`).
6. Smaller disk: refused in version one unless C: can be shrunk offline
   with `ntfsresize` first (Open).

Different hardware: Windows' own storage drivers (AHCI, NVMe) start on
almost any machine. Intel's VMD or RST RAID modes need a driver Windows
does not carry; the restore detects them and tells the member to switch the
firmware's storage mode to AHCI, or the restore stops there. Injecting
drivers, as Macrium and Veeam do, is later. Windows reactivates by itself
when the hardware is the same; on a new machine it may ask for the product
key or the Microsoft account. Windows Hello PINs, passkeys kept in Windows
Hello and other TPM-held secrets do not move to a new TPM and are set up
again.

### Restoring a Linux computer

1. Pick the backup and the target disk, as above.
2. The layout is recreated: partitions, LUKS (the member types a new
   passphrase; the container keeps its old UUID so `crypttab` and the
   initramfs still match), LVM, mdraid, filesystems made with their old
   UUIDs and labels, btrfs subvolumes, ZFS pools and datasets. A larger
   disk grows the last partition; a smaller one fits when the used size
   does, since filesystems are made fresh.
3. Files are restored from the trees with every attribute recorded.
4. In a chroot of the restored system: the boot loader installed again
   (`bootctl install`, or `grub-install` and `grub-mkconfig`, or on NixOS
   `switch-to-configuration boot` through `nixos-enter`), the initramfs
   rebuilt (`update-initramfs`, `dracut` or `mkinitcpio`, whichever the
   system has), and TPM unlocks enrolled again with the new machine's TPM.
5. Every file is read back and compared with its hash.

Version one supports the distributions a VM test restores: Ubuntu and
Debian, Fedora, Arch and NixOS, UEFI only. Others restore their files, and
the USB says the boot loader step is untested.

### Restoring a Mac

The USB plays no part: Apple Silicon boots no outside system from USB, and
an Intel Mac's T2 chip encrypts its disk to itself.

1. macOS from Apple: a new Mac's own setup, or Recovery's "Reinstall
   macOS" on the old one.
2. Install Commonty, sign in (approval from another device, a security key,
   the password or the recovery key), and choose "Restore this Mac from a
   backup".
3. The app's privileged helper creates the backed-up users (`sysadminctl`)
   and restores their homes, `/Applications`, `/Library`, `/usr/local` and
   the rest of the Data volume, with owners, flags and attributes, as
   Migration Assistant does. Apps keep their signatures, being bit-exact.
4. Then it asks for a restart.

Keychain items held by the old Mac's Secure Enclave (the data protection
keychain, iCloud Keychain's local half) do not move to a new Mac; the
login keychain does, opened with the user's password.

### Backing up from the USB

"Back up this computer" on the USB reads disks with nothing running on
them, so the copy is exact, for any system the USB can read: Windows NTFS
(used clusters from NTFS's own `$Bitmap`, read by our code; BitLocker
volumes opened with the 48-digit recovery key, or kept as raw ciphertext
when the member has no key, with a warning that it is then neither
compressed, deduplicated nor readable file by file), Linux filesystems
mounted read-only, and anything else as its non-zero blocks. Macs are
not covered (above). It is the same backup, with the same checks, as one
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
   checks again. There is no button past it.
6. A disk that is empty (no partition table and nothing but zeros in its
   first and last megabytes, or a new disk the firmware reports blank) needs
   no backup and says so.
7. A disk that is already a Commonty box's (its pools carry the box's
   marks) holds others' encrypted pieces, which backing up would not help:
   it is erased only through the box's removal (storage.md, Removing a box,
   and os.md, Removing a box), which the screen names.

### How the erase is held back

- The install engine (`core/cli`'s install, and the graphical installer on
  top of it) erases a disk only when it holds an erase permit for that disk.
- Only the checker makes a permit, after a full read-back passed. A permit
  names: the disk's identity (serial number, model, size, the partition
  table's hash, and hashes of its first and last 16 MiB), the backup
  checked, the check's result over every chunk, and this boot's random
  session id. It is sealed with a key made at boot and kept in memory, so
  a permit from another boot, another USB or a file cannot be used.
- Just before erasing, the engine reads the disk's identity again and
  compares; a disk that changed since, or is not the one named, is not
  erased.
- In the code, the permit type has no public constructor: only the
  checker's successful end returns one, and the erase function takes one.
- The admin's command-line install over SSH (`commonty stick`, nixos-anywhere)
  gets the same rule: the installer on the machine runs the backup and
  check, and the admin's command waits for the permit, sent over the
  ticket's authenticated channel, before it starts disko. Today's honour
  flags (`--backed-up <where> --restore-tested`) go; `--nothing-to-keep`
  stays only if David keeps it (Open). This is a guard against mistakes,
  not against the admin, who is root on the installer.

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
| A USB left signed in | Removes itself at the end; other devices remind | `usb_device_removes_itself`; `stale_usb_device_reminded` |
| A tampered USB image | Signed by the release key, checked by the app before writing, read back after | `make_usb_refuses_unsigned_image`; `make_usb_verifies_written_stick` |
| Restore writes to the wrong disk | Disks named by model and size, confirmation, removable-only when making a USB, the source disk detected by GUID | `restore_refuses_unconfirmed_disk`; `make_usb_lists_removable_only` |
| The installer erases before a checked backup exists | Erase permit only from a passed full read-back, bound to disk identity and this boot | `wipe_refused_without_permit`; `wipe_refused_when_check_fails`; `wipe_refused_after_interrupted_backup`; `permit_for_other_disk_refused`; `permit_from_other_boot_refused`; `disk_changed_after_check_refuses_wipe`; `backup_target_cannot_be_wiped`; `check_reads_device_not_cache` |
| The privileged helper is abused by another program | Runs only snapshot and mount steps; reachable only by the user's own app (pipe ACL, polkit rule, `SMAppService` code-signature check); holds no key | `helper_refuses_other_caller`; `helper_refuses_unknown_step` |
| BitLocker or FileVault content leaves the machine unencrypted | It is read through the volume and encrypted by Commonty before it leaves; nothing is written unsealed to any disk | `image_chunks_sealed_before_upload` |
| A restored Windows is left without BitLocker | The app on the restored machine shows it at once and offers to turn it on | `restored_windows_warns_bitlocker_off` |
| A hostile name in a backed-up tree (`..`, absolute paths) on restore | Paths built only below the target, as the drive's names (files-drive.md, Names) | `restore_never_escapes_target` (property test) |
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
- macOS: `objc2-service-management`, for registering the privileged helper
  with `SMAppService`, from the objc2 family the app uses already. The
  alternative is the deprecated `SMJobBless` or running `tmutil` through an
  administrator prompt each time.
- Linux: no new crate. `ioctl`s through `rustix`/`libc`, already in the
  tree; the snapshot tools are the system's (`btrfs`, `zfs`, `lvcreate`).
- Android: no new library. Platform APIs from Kotlin in `app/android`, Rust
  through `jni`, as the drive.
- Shared: no backup library (Prior art). zstd and FastCDC are in the tree;
  the higher levels and the adaptive level (Compression) are the same
  crate. A dictionary per backup needs nothing new.
- The Commonty USB, not crates but programs in the image, for approval as a
  set: `cage` (the kiosk), `linux-firmware`, NetworkManager, `cryptsetup`,
  `gptfdisk` (`sgdisk`), `e2fsprogs`, `xfsprogs`, `btrfs-progs`,
  `dosfstools`, ZFS (already in the box OS), and `ntfs-3g` for
  `ntfsresize` only if shrinking is wanted. If the signed boot chain is
  chosen (Booting it), Ubuntu's signed shim, GRUB and kernel packages.
- Our own code where a library would be easy to reach for: NTFS `$Bitmap`
  reading for the USB's offline backup (one MFT record and a run list, a
  few hundred lines, checked against Windows' own bitmap in a test); the
  GPT is written by `sgdisk`, not by us.

## Tests

The engine (`core/backup`, unit and property tests):

- A backup then a restore of random trees (names, attributes, hard links,
  sparse files, xattrs, ACLs) gives back every byte and attribute.
- A Windows image stream: random volumes with random fragmentation; the
  file-order streams and the extent map rebuild the volume bit for bit,
  and every file of 64 KiB or more is its own chunks.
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
- Linux: the same, in VM tests, for Ubuntu, Debian, Fedora, Arch and NixOS,
  on ext4, LUKS with LVM, btrfs and ZFS roots.
- macOS on GitHub's runners: local snapshot, backup, single-file restore,
  "Restore this Mac" into a second user's home (a full reinstall cannot run
  there).
- Android emulator: each collector, each restore, the SMS role hand-over,
  the restricted-settings path.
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

One PR each, in this order. Each updates this page's Built and not yet and
`docs/internal/dependencies.md` where it adds anything.

1. Storage for backups: backup records at `.commonty/backups/`, chunk lists
   read by cleanup, the write barrier for long uploads, the adaptive zstd
   level per chunk, reads that bypass the device's cache for checks. The
   Lean model's proof 5 extended to backup chunk lists.
2. The engine (`core/backup`): snapshots, trees, the Windows stream format,
   retention, the size estimate, resume, the checks, the erase permit type;
   with the property tests.
3. Folder backups on all three computers, and the Backups screen: back up
   now, the size first, the schedule (off), throttling, progress and time
   left, browse and single-file restore, delete and "Recently deleted".
4. Linux computer backups: snapshots on btrfs, ZFS and LVM, live reads
   otherwise, the layout record, the polkit helper.
5. Windows computer backups: the helper, VSS, the used-cluster image in file
   order, BitLocker noted.
6. The Commonty USB: the image from `os/installer`, the kiosk app in
   restore mode, `usb.json` in releases, "Make a restore USB", the boot
   chain David picks, signing in as a temporary device (with accounts' new
   rule that a device removes itself at once), "Check a backup".
7. Linux bare-metal restore from the USB, with the distribution VM tests.
8. Windows bare-metal restore from the USB, with the VM test on different
   virtual hardware; extending C: and `reagentc` on first sign-in.
9. The installer's backup before erase: install mode, local targets (stick
   or another disk), the permit enforced in the install engine and the
   admin's command, the tests in Threats.
10. macOS: the snapshot proof first (ad hoc signing), then backups, then
    "Restore this Mac".
11. Android phone backups: collectors, restore, the SMS role.
12. Offline backup from the USB (NTFS bitmap, BitLocker by recovery key,
    Fast Startup detection), and "Bring in a backup from a disk".

## Open

For David, most important first:

1. Secure Boot for the USB: boot through Ubuntu's signed shim and kernel
   (recommended; works with Secure Boot on), ask members to turn Secure
   Boot off for the restore, or apply for our own signed shim (months,
   needs an organisation and an EV certificate).
2. Macs are restored by reinstalling macOS from Apple's Recovery and then
   restoring everything from the app, never from the USB: is that
   acceptable as "whole computer" for Macs?
3. Windows incrementals read every used cluster each time (minutes on an
   SSD, an hour or more on a large hard disk) and upload only new chunks.
   The alternative, a change-tracking driver, needs a paid code-signing
   certificate and Microsoft's attestation. Read-all for version one?
4. Should the installer keep a way to erase without a backup
   (`--nothing-to-keep`, or a typed "erase without backup") for disks with
   data nobody wants, or is backup-and-check the only way?
5. The schedule's retention numbers: the newest four and one a month for a
   year?
6. The Commonty USB as a device: removed by itself at the end and reminded
   otherwise, or should accounts gain devices that expire on their own (24
   hours)?
7. Restoring Windows to a smaller disk: support it with `ntfsresize`
   (another program on the USB), or require a disk at least as large?
8. SMS restore makes Commonty the default SMS app for a minute, which
   means carrying the parts Android requires of one. Worth it, or messages
   backed up but restored only through an SMS app's own import?
9. macOS: if snapshots need Apple's entitlement, it takes the paid
   developer account (the same question as the drive's signing).
10. Which Linux distributions besides Ubuntu, Debian, Fedora, Arch and
    NixOS must restore with their boot loader in version one.

## Built and not yet

Nothing built yet.
