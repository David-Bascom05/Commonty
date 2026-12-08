# Shared content

This is the content protocol for the access records in [Accounts](accounts.md),
used by Files and private Git. An access record, service and opaque thing ID
name a namespace. An organisation's namespace belongs to its stable names-log
identity, not its founder's personal storage root. A member leaving does not
move the namespace or require that member's device to remain online.

## Authority and ordering

A current account way signs each head change. The users Worker checks its
current signed names/access state, pending-removal restrictions and operation
policy, then orders the change with compare-and-swap on the previous ciphertext
hash. It signs the accepted namespace, predecessor, sequence, ciphertext hash,
logical manifest commitment, protected-settings commitment, keyset, epoch,
generation and names/access positions. Head reads have a fresh signed nonce;
absence is authenticated too. A cached old head cannot answer a new challenge.
A sequence cannot wrap, a tombstone cannot be resurrected, and changes cannot
move backward in accepted policy positions or a keyset's generation.

Devices independently check the writer's signature and permissions against the
signed names/access prefixes at the accepted positions. The Worker's ordering
signature is not a substitute for that permission check. It is needed to tell
an accepted pre-revocation write from a revoked writer backdating a new one.
This uses Cloudflare's ordering/freshness trust; it is not a claim that a
compromised ordering authority cannot fork history. Persisted observed heads
and signed conflicting receipts are the evidence for such a fork.

Editing requires Write. Re-encryption also requires Write, and preserves the
logical commitment exactly. A reader cannot publish a purported re-encryption:
unchanged plaintext hashes alone do not prove the ciphertext opens, and would
otherwise give a reader availability control. Export-only accounts retain
reads and credential/MLS maintenance; remaining authorized writers rewrite
content. Permanent namespace deletion requires Owner. Owner succession and
account recovery remain the access protocol's operations; losing the last
working writer does not grant a reader mutation authority.

For private Git, the protected commitment covers the canonical repository
metadata files. After creation, changing it requires Manage. Its last accepted
settings change retains a separate signed authorization and ordering receipt,
so a later Write-only content commit cannot impersonate a settings change.
Clients recompute both commitments after decrypting. Invalid ciphertext or a
mismatched commitment is rejected, not interpreted as an empty repository.

## Encryption and storage

Each encrypted manifest has a random salt, canonical filenames and metadata,
and keyed content identifiers. The logical commitment includes that salt, so
the public digest is not a plaintext filename/content dictionary. Placement
and ciphertext identifiers are outside the logical commitment: re-encryption
can change them while preserving the exact logical manifest.

The actual key comes from the current checked MLS exporter, scoped again to
the namespace, keyset, epoch and generation. Content is chunked, compressed,
padded and authenticated using the existing storage crypto. Each sealed chunk
has two data pieces and one parity piece on three independently identified
disks. Two pieces reconstruct it. Piece digests and the encrypted manifest's
accepted digest are checked before use. Encrypted manifests have replicated
copies; an accepted content head is published after the needed blobs are
stored. A failed compare-and-swap leaves unreferenced ciphertext, not a partial
accepted update. Such ciphertext belongs to the cleanup/repair accounting.

Storage boxes accept shared paths separately from personal root ownership,
and do not learn who reads or writes them (Who reads and writes, below).
Plaintext filenames, Git packs and encryption keys never go to boxes.
Authorization to use shared storage is never evidence that the requester owns
the serving box. The private account-to-owned-box/place mapping is a
different protocol in Accounts. Relays must not append origin-IP or private
home-location hints to requests.

Namespace discovery is an authenticated, bounded page of opaque IDs for a
service-wide reader. A narrower reader gets IDs from the checked grant keysets
and learns no directory of other namespaces. Content heads and index pages are
loaded lazily; the Worker does not load every manifest or content head at cold
start. Boxes store the ciphertext, not the Worker.

## Who reads and writes

Decided with Photos (photos.md, Prerequisite): a box serving a shared
namespace does not learn which account or device reads or writes it.

- Reads are signed with the namespace's reader key: an Ed25519 key whose seed
  is derived from the current content key (the MLS exporter key of the
  namespace's key set, epoch and generation, scoped to the namespace). Everyone
  holding that key signs as the same reader; nobody else can.
- A current writer's device names the reader key's public half at the users
  Worker (`content/reader`), signed by its way and by the reader key itself.
  The Worker keeps one per namespace for the key set's current epoch, takes a
  later generation or the same one again, never an earlier one, and never a
  generation past the key set's MLS log. Readers name nothing; after a key
  change a reader's device waits until a writer has opened the namespace.
- A box asks the Worker for the namespace's gate (`content/gate`) with a fresh
  challenge and nothing about the requester: the current reader key, the key
  set epoch and whether the namespace was deleted, signed with the names key.
  It keeps the answer 30 seconds. A read signed by any other key is refused.
- Writes carry a ticket from the Worker (`content/ticket`). The device asks
  with its way, naming a one-off key and the box; the Worker checks Write
  (Owner for a delete ticket), account policy and that the namespace is not
  deleted, and signs a ticket naming the namespace, key set epoch, the one-off
  key, the box and an expiry ten minutes on. The ticket names no account or
  way. The box registers it once, from that key only, and takes puts from that
  key while the ticket is unexpired and its epoch is the gate's.
- Removing a member, or a device, moves the key set to a new epoch or
  generation. The gate then shows no reader key until a remaining writer names
  the new one, and the old epoch's tickets stop: within 30 seconds a removed
  member's reads and writes are refused at every box.
- The ordered head (Authority and ordering) still carries the writer's
  signed request; only devices and the Worker see it, and devices still
  check the writer's signature and permissions.
- Cloudflare's users Worker still learns who, as it does today. A box can
  link everything signed with one reader key (one namespace's readers) or one
  ticket (one write session), and sees sizes, timing and network addresses:
  this is not traffic anonymity, which is later.
- A writer could name a reader key not made from the content key and spoil
  reads, as it could already spoil content. Committing the reader key in the
  MLS log, so devices and boxes check it, is later.

The model is `proofs/model/Accounts/WhoHidden.lean`; the test from end to end
is `boxes_learn_no_one_and_a_removed_member_reads_nothing_once_the_key_moves`
(`core/accounts/keys/tests/keys.rs`).

## Device persistence and recovery

MLS private state is device-sealed and written durably before publishing a
commit or a key package whose private half it contains. A persistence error
stops publication. The app loads this state only under its unlocked session
and idle/agent authorization guard, and drops it before releasing that guard.

Exporter-key archives contain historical content keys but no old device's MLS
provider/leaf state. They are sealed under a domain-separated personal storage
generation key with account/device binding, and replicated in the account's
personal storage namespace. They are not plaintext Files entries or agent
read results. A new shared write requires two recovery-envelope replicas.
A read can continue when an additional backup cannot be written.

An approved new device or an account restored with its recovery key already
receives the personal generation ring. It can open these archives and merge
nonconflicting historical keys. Import rejects conflicting known keys as a
whole. It grants no current ACL permission and does not restore an old leaf's
identity. The device must join or restart MLS through current membership
checks before writing; a restarted group uses a new generation at the log's
end. The existing root-only recovery waiting/contestation rules still apply.

## Completion checks

Production organisation gates stay closed until app and stock Git paths use
these namespaces, narrow folder/repository grants route correctly, offline
conflicts and resumable rewrite/repair are exercised, and the affected extracted
policy proofs and runtime security tests pass. The integration checks include
cross-account reads, one-disk loss, founder departure, revoked-device refusal,
read-versus-write-versus-Manage boundaries, and recovery without an old MLS
provider. This document does not claim a proof of the cryptographic libraries,
physical erasure of a malicious box's old copies, or secrecy of already copied
plaintext from a former reader.
