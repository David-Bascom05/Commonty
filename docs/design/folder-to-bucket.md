# Making a folder a bucket (a plan, not built)

[buckets.md](buckets.md) says a folder's menu makes it a bucket. It is the one
step there that moves files a person already has, so it is planned on its own.

## What the person sees

In Files, a folder's menu: **Make a bucket**. One panel before anything
happens: the bucket's name, how many files and how much room, and what cannot
come along. Afterwards the folder is where it was, marked as a bucket.

## The choice to make

| | Move into a bucket (as buckets.md has it) | Serve the folder where it is |
|---|---|---|
| Files | copied into the bucket's own space, then the originals removed | not touched |
| Room | both copies until the removed ones age out of history | no more than now |
| Public, later | yes | no: the box would need the account's own keys to open them |
| A key for it | reaches that space and nothing else | a new store over the account's own files, limited by the folder's name |
| Going back | a second move | turn it off |

**Recommended: move.** A bucket stays one kind of thing, and no S3 key ever
reaches the account's own files. Serving in place is safer on the day and
worse ever after: a second kind of bucket, which cannot be public.

## The move, so that nothing can be lost

1. **Check, change nothing.** Refused, with the reason, if: a file is larger
   than a shared space takes, the list passes one space's 16 MiB (about 4,000
   files or 5 GB, until large spaces), a file has two versions waiting for
   the person, a name is one S3 cannot say, or a file of the folder is still
   waiting to be sent.
2. **Copy** into a new space, one file at a time, and write down on the device
   each file's version and hash. The folder is as before; stopping here leaves
   only a space to remove.
3. **Read back** from the boxes, not from this device's cache, and compare
   every hash.
4. **Switch.** Compare the folder again: anything added or changed since step 2
   goes back to step 2. Then mark the bucket as standing for this folder, and
   only then remove the originals, each only if it is still the version that
   was copied (compared at the moment of removing, never by name alone).
5. A crash or a lock at any point resumes from what was written down, or
   leaves both copies. Nothing is ever removed that was not read back.

A file another device changes after the switch is not removed: it stays in the
folder beside the bucket's, and Files says so. Removed originals stay in
history for as long as any deleted file does (storage.md), so a mistake can be
undone there.

## What changes for the person

- Devices with an old release do not list buckets in Files: to them the folder
  is gone. So the menu item waits until a release that lists buckets on every
  device has been out. Today only the device that made a bucket lists it,
  which has to change first.
- Phones and other devices get the files when they next open the bucket, not
  in the ordinary sync.
- Version history from before the move stays on the removed originals, not on
  the bucket's files.

## Tests before it ships

A stop at each step, then again: nothing missing. A file changed between copy
and switch; changed on another device after the switch; a box that returns
other bytes; a folder too large; a lock in the middle. Each ends with every
file in at least one of the two places, byte for byte. The same run in the
storage simulator with disks that fail.

## What it needs first

Buckets listed on every device of the account; the answer to the choice above;
large spaces, for anything but a small folder.
