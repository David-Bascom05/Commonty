# Buckets

S3 over Files. What is built is under "Built and not yet", at the end; the rest
is the design.

## In five minutes

- A **bucket is a folder in Files** with its own keys. Private unless you
  make it public. S3 programs see it as a bucket.
- **Public:** anyone can fetch its files over HTTPS from any box, at
  `bucket--you.<sites domain>`. Files stay encrypted on the boxes; what you
  publish is a signed list of the files that are in it now, with their keys.
  Deleted files and history are not published. Making it private again stops
  new downloads; what was public may have been copied.
- **Private:** boxes cannot read it, so something you trust does the
  decrypting:
  1. the app on your computer gives programs on that computer an S3 address
     (boxes see nothing);
  2. or a box **you own**, after you switch it on for that bucket and read
     that this box can then read it;
  3. programs that encrypt by themselves (restic, rclone crypt) use either,
     and then even that box sees only their ciphertext.
  Never somebody else's box.
- **Keys** are limited keys: one bucket or part of one, chosen actions, an
  end date, a size limit; cancelled within 10 seconds. They never do more
  than you can.
- **In the app:** nothing new on Home. In Files, a folder's menu makes it a
  bucket; a bucket has a small mark and one panel: public or private,
  address, keys, size. Settings has one list of programs and keys.

**What you may want to change** (built as written unless you say):

1. A box that is switched on may also write into that bucket, signed with its
   own key, which you can take back.
2. Public pages live on the sites domain with scripts sandboxed, so a page
   someone uploads cannot act as commonty.org. No DNS record is made yet.
3. Spaces do not let members make keys until a manager turns it on.

**Before this can hold much:** today one space is one 16 MiB list (about 4,000
small files or 5 to 6 GB). Large spaces, below, changes the storage format;
you see it before it is coded.

## A bucket

- Name: 3 to 63 of `a-z 0-9 -`, no `--` (so `bucket--member` reads one way),
  one per member per name.
- It is a shared-content namespace (shared-content.md) of the Files service
  with its own key set, so grants and keys name it as a thing. Making one
  from a folder re-encrypts the folder's files into that namespace; Files
  shows it where the folder was.
- Objects are Files files. A `/` in a name is a folder in Files. Names S3
  allows and Files cannot show are listed under S3 only.
- Content type, ETag and user metadata are in the file's signed entry. The
  ETag is MD5 for a whole upload and S3's `md5-of-md5s-N` for multipart,
  because clients check it; integrity rests on the entry's own hashes.

## Public buckets

- **Making public** is a confirmed step: it says that anyone with the address
  can fetch every file in it, whether names can be listed, and that copies
  may stay after it is private again. The users Worker orders the change as
  it does a repository's (git.md, Writing in the clear), so a device that
  missed "private" publishes nothing.
- **The public list** is pages of `name, size, type, and each chunk's hash
  and key`, signed by the member's device and numbered. It never holds a key set, so
  the epoch chain, and with it history, stays closed.
- **Private again:** the order first, then boxes drop the list; new and
  changed files get new keys.
- **Serving** (any box, on the sites domain): GET and HEAD, ranges,
  `If-None-Match` and `If-Modified-Since`, ETag, the stored content type,
  `Cache-Control: immutable` when the member marks the bucket's files as never
  changing, listing only if the member turned it on. No cookie is set or read.
- **Uploaded pages** get `Content-Security-Policy: sandbox allow-scripts
  allow-forms`, `X-Content-Type-Options: nosniff`, no `Service-Worker-Allowed`
  and `Cross-Origin-Opener-Policy: same-origin`: their origin is opaque.
- **A box that alters files:** the list is signed and carries each file's
  hash; a reader who checks it can tell. A browser does not check: TLS ends
  at the box's tunnel, and this is said in the panel.
- **Abuse limits:** requests and bytes per address in memory only, never
  stored; per bucket a monthly traffic cap the member sets.
- **Report and take down:** every address has a report path. An admin signs a
  takedown of a bucket or a file's hash; boxes stop serving it. It touches
  public lists only; no box reads private data. The automatic checks of
  compute.md (Safe Browsing) apply.

## Private buckets

- **In the app:** `http://127.0.0.1:<port>`, path style, loopback only, while
  unlocked. Programs authenticate with a limited key, or for a key pair they
  are refused: S3 knows secrets.
- **On your own box:** off until switched on, with: "This box will be able to
  read and change this bucket." The device seals the bucket's file keys and
  the keys' secrets to that box, and gives it a writing key for that bucket
  alone, which readers accept while the switch is on. Switching off moves the
  bucket to a new epoch; the box may keep what it already had.
- **Presigned links** (GET and PUT, at most 7 days and never past the key's
  end) work at both addresses and for public buckets need none. A cancelled
  key ends its links.

## The S3 interface

- Signature version 4 (header, query, and the streaming forms the AWS CLI
  sends). Get, Head, Put, Delete, DeleteObjects, ListObjectsV2, CopyObject,
  multipart (create, upload, copy part, complete, abort, list), ListBuckets,
  Head/GetBucketLocation, ranges, `If-Match`, `If-None-Match`.
- Not supported, answered `501 NotImplemented`: versioning, ACLs, bucket
  policies, lifecycle, setting tags, object lock, SSE headers, website,
  select. Reading an object's tags answers that there are none, as the AWS
  CLI asks before it copies. ListObjects v1 is answered too.
- **Correct first:** an object appears only when its whole entry is committed
  by one compare-and-swap of the head; a crash leaves unreferenced pieces,
  never a partial object. Two writers: the loser retries on the new head, and
  conditional writes are checked inside that step. A retry of the same Put is
  the same object. Reads go to the head, so they see the last write.
- The key's checks come first on every request; the handler takes a
  `Permit<Bucket>` and passes the conformance kit before buckets take keys.
- Tests against real clients, in tests only: AWS CLI, rclone, restic, s3fs,
  and a Nix binary cache over HTTPS.

## Large spaces (proposed: David sees it before the code)

Today: a space's whole list is one sealed manifest of at most 16 MiB,
rewritten at every change; storage keeps about 444 bytes for ever per small
write, stops near 75,000 small writes an account and sends the whole catalog
at each sync.

- The list becomes a tree of pages by name, each about 64 KiB, sealed and
  named by its ciphertext's hash. The head names the root. A change writes
  one path of pages: its cost is its own size. A million files is three
  levels.
- History is old roots. Forgetting it is dropping roots past their keep and
  collecting pages no kept root reaches, under storage's retention rules.
- The catalog: small files share bundles; the per-write record moves into the
  same paged form, and a sync fetches the pages whose hashes changed.
- Old apps: a space states its format. A release that reads pages ships
  before any that writes them; an older one says "update the app".
- Page ends come from a hash of the name, between a smallest and a largest
  page, so equal lists make equal pages (as records' checkpoints do).
- Records' pages (records.md) do not fit: flat, keyed by random id, with no
  range read by name, and history dropped at clean-up. The Files tree is its
  own, and is not a second record store. The storage simulator takes the
  bucket operations.

## Speed, as budgets to test

| What | Budget |
| --- | --- |
| First byte of a cached public file from a box, loopback | 20 ms |
| 1,000 files of 4 KiB written, loopback | 20 s |
| One large file read | 90% of the link |
| First page of 100,000 objects listed | 200 ms |

No S3 or HTTP library beyond what the workspace has (HMAC, SHA-256, axum);
MD5 for ETags needs David's word or our own.

## Threats

| Threat | Met by |
| --- | --- |
| Guessing names | private buckets answer only signed requests, the same answer for absent and forbidden; public listing off by default |
| A stolen key | limited-keys.md |
| A public page attacking others | own domain, sandbox |
| A box serving altered files | signed list with hashes |
| A removed member's key | the access rules at every request |
| Filling someone's storage | the key's byte limit, the account's allowance |
| Harmful public files | report and signed takedown |
| Publishing to a wrong address | the list opens every file and names them all: the screen says so and asks first; HTTPS only, no redirect followed |
| A removed public bucket still served | removing it withdraws it first, and fails if it cannot |
| Something else answering a key's question | only the account's devices write the folder answers come from (agents are refused its names); an answer for another or an earlier question is dropped |

## S3 on your own box: what it needs (not built)

A box cannot write a private bucket with today's rules, and sealing it the
file keys would not be enough: the Worker gives a writing ticket only to a
member who has Write at the thing (`core/accounts/worker/src/content.rs`), and
the ticket stops being good when the list of writers changes. So it takes a
new kind of holder, which is a change to who may write and is the accounts
rules' to decide before any code here:

- The owner's device grants one box's key Write, never Delete, at one bucket,
  signed into the access record like any grant, and sealed the bucket's keys.
- The box asks for tickets with its own key; the Worker counts it among the
  bucket's writers, so granting and ending it both change the writers digest
  and every older ticket stops.
- Ending it moves the bucket to a new epoch. A box that was switched off keeps
  what it already had and can write nothing.
- Its commits name the box, so readers can tell them from a member's.
- Tests before it ships: a box writes its bucket and no other; it cannot
  delete, grant or make keys; after the switch is off its next write is
  refused and its old tickets too.

## Build

1. Limited keys (limited-keys.md).
2. Public buckets and the S3 address in the app.
3. The S3 address on an owner's own box; large spaces after David's word.

Needs the laptop: serving through real boxes and tunnels, real link speed,
s3fs (FUSE), and the sites domain's DNS records.

## Built and not yet

Built:

- The S3 interface above, signature version 4, every request checked against
  a limited key (`core/buckets`). Tested with the AWS CLI, rclone and restic
  over loopback.
- The store over Files (`core/buckets/files`): a bucket is a shared space,
  each change one commit; a write that raced another is done again on the new
  head. Tested over the real keys and commits, with the Worker and boxes in
  memory.
- The S3 address on this computer (`local.rs`, and `app/device/src/buckets.rs`
  for the device): buckets under the account's own record, keys made, replaced
  and stopped, the state sealed to the device, last use as a time. Served on
  127.0.0.1:41731 while unlocked; a lock stops it.
- A key may be made to ask before it replaces or deletes (`asking.rs`): the
  program is told to try again, the question shows on Files, Buckets, a yes
  holds for that key, step and bucket for ten minutes (the question says so:
  it is not for one file), and a day's silence or a no refuses. A question also shows on the member's other devices (Files,
  Buckets, and a line on Home), which answer it: it travels in the account's
  own hidden folder, which no bucket key or agent can write, and an answer
  counts only if it names the question whole. The serving computer looks every
  15 s; a locked one forgets its questions, and the others show them until it
  is unlocked again.
- Screens: Files, Buckets (make, remove, keys) and Settings, Programs. Files
  lists each bucket made on this device as a folder, marked, and opens its
  objects; no folder becomes a bucket yet, and search does not look in them.
- Tried in the running app on a virtual screen against a users service and
  three boxes on one machine: a bucket, a key that asks, the AWS CLI and
  rclone, a delete allowed, a lock during an upload (every upload that was
  confirmed was there and whole). Not tried on a real device or box; s3fs
  needs FUSE and is not tried.
- Public serving (`public.rs`): the signed list, the order, chunks checked
  against their hashes, ranges, conditions, caching, the page sandbox, listing,
  limits, admin takedown. Nix reads a public bucket as a binary cache.
- The users Worker orders key lists and public lists (`/v1/ordered`).
- The public list made from a bucket's space (`core/buckets/files`,
  `publish.rs`): each chunk has an opener that opens it alone, so the box holds
  no key that opens the space. An opener carries the space's salt, so only a
  space that is public as a whole may give them. It also carries the space's
  reader key, without which a box gives no piece
  (`core/storage/net/src/shared.rs`): it reads what is sealed and writes
  nothing. It changes with the key set, so a removal means publishing again.
- Publishing and withdrawing (`publish`, `withdraw`) through the Worker's
  order, and a box's asking (`Asked`).
- What a box keeps to serve them (`serving.rs`): its sites, each one's signed
  list from a directory, taken up again after a restart.
- The box's program (`commonty-bucket-box <settings.json>`), tested against real
  piece servers. It speaks plain HTTP: the sites domain's TLS stands in front.
  A device gives it a new list with `PUT /.commonty/list/<SHA-256>` on the
  site's own address: the box reads it only if the Worker's current order names
  that digest, and keeps it only if the site's member signed it.
  A box runs it once its facts name sites (`os/services/buckets`, facts
  `"buckets": {"sites": [...], "boxes": ["net:..."]}`), on 127.0.0.1, behind a
  tunnel whose token is the box secret `buckets-tunnel-token`; the tunnel's
  routes are set at Cloudflare. No box has been given either.
- Publishing from the app (Files → Buckets): make public at a site, send
  changes, make private, and the box's setting to copy. The list's signing key
  and the site are kept sealed on the device that published; another device
  does not see them. Changes are sent when asked, not by themselves. Not tried
  against a real box.

Not yet: public buckets in the app (`mockups/buckets.html` shows them), and
the device making the public list; a box running any
of it; the report path and automatic checks; s3fs; the link-speed budget, on
real boxes; buckets in the simulator. A write over Files opens the space
afresh up to three times, so many small files are far slower than the budget,
which holds for the store in memory only. The public list is one list, not
pages. The monthly cap is counted in memory. Behind a tunnel every reader has
the tunnel's address until the box's wiring passes the real one in memory.
Open multipart uploads are held in memory. An S3 request's body is held whole,
at most 128 MiB a part.
