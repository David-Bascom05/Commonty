# Box ownership protocol

This describes the concrete enrollment and moderation protocol. Its Rust
primitive is `core/accounts/worker/src/ownership.rs`. Enrollment must validate
the complete protocol, including current credentials, transport and box
possession; calling the group proof alone is not enrollment authorization.

## Statement and construction

Each device independently generates a random nonzero Ristretto scalar `x` and
registers `P = xG` with its current account signing credential and a Schnorr
proof of possession. The registration binds the fleet, account, device and
revision. The secret is protected on that installed client. It is not derived
from an account generation shared with revoked devices. Revocation removes
that device's public point from the next current roster.

The authority constructs the full, sorted, unique roster of eligible current
device points and their stable account IDs. The account ID is the original
names-log identity, preserved through renames and recovery-root replacement.
For entry `i`, `Q_i` is the Ristretto hash of a domain, fleet and account ID.
An admin epoch has public key `Y = yG`; only protected admin clients hold `y`.

An owner samples a fresh nonzero `r` and sends `C1 = rG, C2 = Q_i + rY`.
The proof is an OR of the following simultaneous relations, one per roster
entry: knowledge of `x,r` such that `P_i = xG`, `C1 = rG`, and
`C2 - Q_i = rY`. A branch has challenge `c` and responses `zx,zr`.
Verification reconstructs the three commitments as `zxG-cP_i`, `zrG-cC1`,
and `zrY-c(C2-Q_i)`. The sum of branch challenges must equal the Fiat–Shamir
hash of all reconstructed commitments and the complete statement. The same
`zr` in both encryption equations is necessary: otherwise an owner could
prove membership while encrypting someone else's identity.

The transcript includes the domain/version, fleet, full canonical roster,
roster revision, admin epoch and public key, both ciphertext points, box
signing key, lifecycle revision, operation digest, fresh authority challenge
and expiry. The box separately signs that transcript and proof digest.
Replay protection is stateful at the authority; a context hash alone does
not consume a nonce. Every point is canonically decoded; public keys and
ciphertext components must be nonidentity. Every scalar is canonical.

The construction uses generalized Schnorr/Chaum–Pedersen relations and the
[CDS proof-of-partial-knowledge OR composition](https://people.csail.mit.edu/rivest/voting/papers/CramerDamgardSchoenmakers-ProofsOfPartialKnowledge.pdf).
The encrypted-membership relation follows the same principle as the
[Cramer–Gennaro–Schoenmakers encrypted-ballot proofs](https://crypto.ethz.ch/publications/files/CrGeSc97.pdf).
Security relies on the discrete-log/DDH assumptions in Ristretto and the
random-oracle model for Fiat–Shamir, plus correct implementation and randomness.
These references do not constitute an independent audit of this implementation.
Lean authorization proofs do not prove these cryptographic assumptions.

The proof is `64 + 96*n` bytes. The implementation explicitly refuses a full
roster above 4096 current device keys with `RosterTooLarge`; it never selects
or silently truncates an anonymity set. This bounds an enrollment proof at
393280 bytes. It is validated at enrollment/control, not put in the 16 KiB
job authorization envelope. Increasing this limit requires measurement and
protocol/resource review; it is an observable fleet capacity limit.

## Identity resolution and credential changes

An admin computes `Q = C2-yC1` locally and matches it to the public account
roster. Equal `Q` values group boxes across fresh ciphertext randomness,
renames and account-root changes. No public owner key image or group tag is
published. A contextual Chaum–Pedersen opening proof can bind an identified
box to a specific signed moderation action. That targeted disclosure is
intentional; the ordinary directory remains encrypted.

A ban covers the complete current encrypted box **and job** registry, including
offline boxes and paused boxes. For a targeted record the admin proves the
opening equals the target account point. For every other record it proves
non-equality without disclosing the other account: sample nonzero `t`, set
`z=t*y` and `V=t(C2-Qtarget)-z*C1`. Require `V` nonidentity and prove the two
linear relations `tY-zG=0` and `t(C2-Qtarget)-z*C1=V` with a generalized
Schnorr proof. In the prime-order group the first relation gives `z=t*y`, so
an equal plaintext would force `V=0`; a distinct plaintext makes `V` uniform
over nonidentity points. The transcript binds all public points, both
commitments, exact signed moderation action, full registry revision and
record key/revision. The server checks the exact complete sorted partition
before changing anything. A concurrent enrollment or lifecycle change makes
the partition stale and the whole ban must be recomputed. This algebraic
argument is separate from the discrete-log/random-oracle security assumptions.

The public encryption epoch includes the current admin client's signed
authorization and key-possession proof. Clients check that authorization
against the historical signed accounts prefix before encrypting. A Worker
signature alone cannot substitute an encryption key the Worker knows.

Each admin device has an individually revocable protected recipient key.
Current admins receive independently encrypted epoch-key grants. Promotion
requires grants for historical epochs; demotion blocks further record access
and key grants. A membership change requires a fresh admin encryption epoch
before further enrollment. An old copied epoch key or decrypted record cannot
be revoked retroactively. Admin-key compromise can expose old ownership and
is part of the accepted threat model. No file decryption key is included.

The owner keeps `r` in its encrypted owner record. Another current device can
recover that record and prove the same ciphertext with its own currently
registered privacy key. A revoked device may know the old `r`, but its device
point is absent from the current roster. A pause, retire, resume or job consent
proof binds that exact operation and lifecycle revision. Retire is terminal.

## Live metadata boundary

Enrollment must not reuse a named account session, cookie, authorization
header or connection. Device privacy keys are prepublished separately from
enrollment, and requests use common enrollment windows and padded bodies.
These measures reduce timing signals; they do not prove traffic anonymity.

The installed client uses Arti 0.48.0 with app-owned state/cache directories,
a fresh isolated Tor client for each request, exit-side DNS and authenticated
TLS to the configured users hostname. It has no direct fallback, cookies or
redirect following. Ownership submissions are padded to 600000 bytes and
released on common 30-second windows; other request bodies use 4096-byte
buckets. It fetches the public log from zero with common page sizes rather
than exposing a named client's unique cached suffix. Tor bootstrap, circuit
construction and network delay can still separate arrivals. No dummy-user
cover traffic or guaranteed batch anonymity is claimed. Linux and Android
dependency wiring is separate from desktop macOS/Windows; each supported
app target must pass its build/test checks before exposing this flow.

The full roster is derived from checked signed history, not a caller-chosen
subset, and saved count/head pins reject rollback or an extended fork through
that prefix. Freshness still assumes honest Cloudflare ordering/checkpoints.
A new or recovered client without a recent inherited pin can be shown a
valid old/forked prefix by an actively malicious ordering authority, shrinking
its anonymity set. There is no independent checkpoint witness/gossip in this
protocol. Recent inherited pins should be retained across recovery; the UI
must show the eligible-account count and explain a singleton before enrollment.
These protections address a stored-data thief and a live metadata observer
under that ordering assumption, not an actively equivocating Cloudflare.

An independently routed encrypted transport is necessary to hide the
originating IP from the users backend. Relaying through another
Cloudflare-fronted service does **not** hide it from Cloudflare. A privacy
transport must use an independent proxy/anonymity path, encrypt end to end to
the pinned destination, and refuse rather than silently fall back to a direct
named connection. Relay operators remain untrusted for contents. Hiding the
network association nevertheless requires a noncolluding path: a colluding
relay/backend or global observer can correlate timing and traffic. A singleton
roster has no membership anonymity, and small or changing rosters leak
intersection information. These limits must be visible before enrollment.

The backend also sees box keys, ciphertext lengths, lifecycle times, chosen
services, reachability and authenticated job-submitter keys. A client's own
storage traffic can reveal placement; encrypting moderation records does not
hide all application access patterns. No implementation may advertise this
protocol as protection against all colluding infrastructure or a global
traffic observer.

## Ordered enforcement

Account bans and extensions are signed accounts-log policy actions. A ban
retains authentication and safe credential maintenance, blocks new content,
jobs and fleet participation, and admits existing-data reads and internal
repair until its shared deadline. A signed ban timestamp is bounded at live
acceptance; the unsigned legacy log timestamp cannot move its deadline.

A terminal signed purge action names the exact next target-policy revision
and a time after the deadline. An accepted extension invalidates an earlier
purge proposal. Once purge is ordered, further extensions refuse explicitly:
they cannot promise to recover bytes already authorized for deletion. Boxes
erase only against that accepted terminal action, never a local grace timer.
The ordering authority must serialize these decisions. Clients pin the log
prefix and fresh signed checkpoints; a fork/withholding authority remains an
explicit Cloudflare ordering/freshness assumption.

Short controller receipts carry only opaque box keys, lifecycle epochs,
grant digests, exact request scope, submitter key, policy revision, expiry and
a controller-chosen single-use nonce. Admin commands additionally carry the
current admin client's signature over the exact action and checked accounts
revision. Neither a receipt nor admin role replaces the independent OS
release signature.

Owner-only job targets use a scoped proof of equality between the registered
job ciphertext and target box ciphertext: prove knowledge of `ra,rb` with
`C1a=raG`, `C1b=rbG`, and `C2a-C2b=raYa-rbYb`. Fiat–Shamir binds both admin
epoch keys/ciphertexts, exact action and immutable enrollment scopes, job key,
box lifecycle revision, current registry/names positions, execution-minute
bound and the consuming controller nonce. This reveals a contextual same-owner
relationship, not a named identity; overlapping jobs may link target groups.
The job key also signs the request. Owner-only billing is unlimited, while
each execution is bounded to 1–10080 minutes. Box control enrollment instead
uses the current enrolled box signature over its exact control scope. Neither
request can revive a paused, retired or revoked subject. Complete signed
lifecycle snapshots include job subjects as well as boxes, so a submitter ban
can stop a job running on somebody else's innocent box.
