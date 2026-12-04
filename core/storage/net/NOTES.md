# Storage over the network: notes

## Keys

Requests are signed with Ed25519 (`ed25519-dalek`), not with the box's P-256
TPM key that unlock and alerts use:

- The owner's side already signs stripe records with an Ed25519 key derived
  from the master key; requests from the owner's devices use that key, so a
  box needs only the owner's public key to tell the owner from anyone else.
- A box signs every answer, and repair sends thousands of requests a round.
  A TPM signs a few times a second, one caller at a time (`/run/commonty-tpm.lock`).
- The box's storage key is a file on the encrypted data dataset, so it is
  unreadable while the disks are locked; the TPM still guards the dataset.
- The TPM key vouches for it: before the server starts, `os/services/storage/bind.sh`
  signs "commonty storage key v2, name, key, time" with the TPM key through
  lib.sh's `sign`. Owners (`tpm=` in a box's spec, from fleet/boxes/<name>.key) and
  the Worker (`BOXES`: name to TPM key) take a box's network key only with
  that signature, and bindings only move forward: an older one, or one naming
  a key that was replaced, is refused (`tpm::take`, the Worker's `bind`).
- WebCrypto has Ed25519 in Workers and in Node, so the Worker verifies the
  same signatures without libraries.

## Who may do what on a box

| Key | May |
| --- | --- |
| Owner | everything |
| Another box | read pieces, records and receipts; send a piece (filed only when an owner-signed record holds its fingerprint, else kept aside a day), a newer owner-signed record, or a receipt the Worker signed; never delete |
| The Worker | list and read records, spot checks |
| Any other key | leave one small join request, read its answer, clear both |

Every request names the box it is for, carries a time (two minutes either
way) and a nonce (refused twice; a box takes nothing signed at or before the
second it started, so a restart forgets no nonce that matters), and every
answer is signed by the box and bound to the request. On the house network
requests go inside Noise (NX, X25519, ChaChaPoly, BLAKE2s, the `snow`
crate): the box's Noise key is its own, derived from its seed and signed by
its Ed25519 key, which the caller already knows. Names are plain segments; a remote read never takes
more than asked for, or than a piece's header says.

## The relay, and what the free plan allows

A box dials out to its own Durable Object (WebSocket, hibernation API) and
proves its key, once per signed connect; senders post signed requests to `/relay/send/<box>`; the
Worker checks the request's head signature only (hashing megabytes is not
for a 10 ms Worker). Single-use connects: each must be newer than the last.

Cloudflare's free plan (read 2026-12-03):

| Limit | Free | Source |
| --- | --- | --- |
| Worker requests | 100,000 a day | developers.cloudflare.com/workers/platform/limits/ |
| Worker CPU | 10 ms a request | same |
| Request body | 100 MB | same |
| Durable Objects | SQLite-backed only | developers.cloudflare.com/durable-objects/platform/limits/ |
| WebSocket message received by a DO | 32 MiB | same |
| DO requests | 100,000 a day (incoming WebSocket messages count 20:1) | developers.cloudflare.com/durable-objects/platform/pricing/ |
| DO duration | 13,000 GB-s a day | same |
| DO rows written | 100,000 a day; 5 GB stored | same |
| Hibernation | no duration charged while idle | developers.cloudflare.com/durable-objects/best-practices/websockets/ |
| Egress | none listed | the four pages above |

What it means for repair: each relayed request is one Worker request and one
DO request. A piece of a 16 MB bundle at 2+1 is about 8 MB and goes in one
message, so 100,000 requests a day carry at most about 800 GB in pieces, and
less in practice: a read is one request per 8 MiB part, plus the small ones
(exists, headers, records). Duration is the tighter limit: a DO is billed at
128 MB while it waits, so 13,000 GB-s is about 28 hours of one busy object a
day, shared by every box. At a home upload of 10 MB/s, the relay could move
about 1 TB a day before duration runs out, if nothing else used it. So:

- The relay is fine for checks, records, and repairing a few files.
- Rebuilding a whole box (terabytes) through it is not: repair is throttled
  (`repair_rate`), direct routes come first (boxes on one network talk
  straight, `peers[].addrs`), and a box that cannot be repaired within the
  limits shows as "repair falling behind" in the Worker's alerts.
- Leases, receipts and reports write a few rows per box a day; spot checks
  write once per box checked per round, not per check.

Measured on this laptop, with `serve.mjs` standing in for Cloudflare
(`cargo run --release --example throughput`), 64 MiB each way, direct
inside Noise:

```
direct  1 MiB blobs: put  218 MB/s, get  782 MB/s
direct  8 MiB blobs: put  246 MB/s, get  685 MB/s
relay   1 MiB blobs: put  187 MB/s, get  213 MB/s
relay   8 MiB blobs: put  274 MB/s, get  145 MB/s
```

The relay's own cost is small; through Cloudflare the home connection's
upload is the limit. Not measured against real Cloudflare (nothing deployed).

## Receipts

Holder lists are unsigned. A lease binds its target when granted (never the
claimant's own place); the commit signs the next generation for that target.
A box drops its own copy only when the newest trusted receipt names another
place and that copy checks out in full. Boxes take receipts from each other
only when signed by the Worker's key (`worker_key`).

## The Worker's own writes

Per key it keeps the newest second taken and the nonces taken in it (one row,
written with each message from the owner or a bound box; strangers write
nothing; the alarm drops rows past the freshness window). Leases and
receipts: one row per grant or commit. Boxes: a row when a report changes,
or once a day; one per box per spot-check round. Bindings: when a box's key
or binding time changes.

## Spot checks

Half take a rebuild the Worker committed: the receipt names the box, which
must prove that piece whatever records it serves. The rest take a record a
box serves (it keeps one only while it holds pieces of the stripe): it must
prove every piece it answers for, and at least one. Holder lists are never
used to blame a box.

## The VM test

`tests/storage` runs the storage module on light boxes with a software TPM,
a TPM key made as enrolment makes it, and an encrypted ZFS dataset at /data,
not on installed and enrolled boxes: the `enrolled` fixture is one box, and
four installs (several GB and minutes each, one at a time) would make the
test far heavier than what it checks. The disk layout, unlock and Secure
Boot are covered by their own tests.

## Not done

- One owner per box.
