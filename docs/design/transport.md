# Transport between boxes and devices

Decided by David on 2026-12-09, after the Cloudflare budget
(docs/internal/cloudflare-budget.md) showed the relay is the part that does
not scale: every storage request a device or a box sends through it is a
Worker request and a Durable Object request. Box OS 0.28 carries a stopgap
(boxes name their house addresses; devices go there first). This page is the
real fix.

## The decision

- One transport for box to box and app to box traffic: iroh (n0, Rust,
  QUIC with hole punching), pinned at 1.6.x (MIT or Apache-2.0, minimum Rust
  1.91; ours is 1.95). No Nebula, no second system.
- Wrapped behind our own small trait (`commonty-transport`: dial a key,
  accept, a bidirectional stream), so it can be swapped.
- Members' remote computers and databases use port forwarding over the
  same connections (the app forwards local ports). A full IP network layer
  comes later, on top.

## The interface

`core/transport` (`commonty-transport`), for everything built on it
(storage, the app, SSH and forwarding, the private network):

- `NodeKey` (32 bytes, Ed25519) and `NodeAddr` (key, direct UDP addresses,
  our relays' URLs); `NodeAddr::spec` is how it is written beside a binding.
- `Trust::check(key) -> Option<Peer>`: what the signed records say a key is
  (a box or a device, its name, its owner). `Roster` holds keys checked
  elsewhere and is replaced whole on each refresh.
- `Transport`: `key`, `addr`, `dial(addr, alpn)`, `accept`, `close`.
- `Connection`: `key`, `peer`, `alpn`, `open` and `accept` a bidirectional
  stream, `send_datagram` and `recv_datagram`, `path` (direct, relayed, or
  other), `close`, `closed`.
- `iroh::IrohTransport` is the implementation; `mem::Hub` joins nodes in one
  process for tests, with the same rule.

The rule sits in the implementation, not in its callers: nothing is dialed
to a key no record names, and a connection either way whose proven key no
record names is closed with code 403 before it is handed on.

## Identity and trust

- An iroh node ID is an Ed25519 public key. A box's node ID is its storage
  key, the one its TPM key vouches for (the binding, storage/net/NOTES.md);
  a device's is its device key, which the owner's account lists.
- A peer is trusted for nothing new. Before a connection carries anything,
  the node ID it proved is checked against the signed records: the storage
  Worker's boxes list (signed by its key, each binding by the box's TPM) for
  a box, the account for a device. A key in neither is refused.
- Everything on the connection is what goes today: requests signed by their
  sender and bound to the box, answers signed by the box, pieces encrypted
  end to end by the owner. A connection only moves bytes faster.
- So no box is trusted, still. This reverses "no box-to-box channels" for
  transport only: a box may now hold a connection to another box, but takes
  nothing from it on its word (docs/design/storage.md, control-plane.md).

## Finding each other

- Addresses never rest at Cloudflare (decided by David on 2026-12-19,
  [addresses.md](addresses.md)). A box signs its own reach record (direct
  addresses and its relay); boxes keep the reach book, every box's newest
  record, and hand it to each other and to devices over the transport. A
  device's or empty box's first book comes through a box's Cloudflare
  mailbox, sealed to the asker. The storage Worker's boxes list names keys,
  not addresses. Devices and boxes keep the book on disk, so they find each
  other while Cloudflare is down.
- Hole punching is iroh's own (QUIC, UDP). A box with a global IPv6
  address is reached on it directly.

## Relays

- Relays run on our own boxes (iroh-relay over HTTPS, on a box that accepts
  inbound connections on a forwarded port), never n0's public relays. They
  see only encrypted QUIC.
- The Cloudflare relay stays as the last resort, with frames batched, and
  capped on both sides: each box and device, each sender at the Worker and
  each box's mailbox (docs/internal/cloudflare-budget.md, Per path caps).
- A node dials only relays in its own set: those the signed boxes list says
  passed (Members-only relay addresses, below), and fleet.json
  `transportRelays` if any. Before a path is chosen iroh tries every relay
  of the set, so a box need not say which one it sits on; the relays a peer
  names are hints, and one outside the set is never used.
- Whom a relay serves (`core/storage/net/src/relay_gate.rs`, decided with
  David 2026-12-09): a box by the signed boxes list; any member's device by
  its account chain, which it shows as its relay token (the signed device
  list it already gives the storage Worker's relay). The relay's own
  handshake proves the device's key; the chain must be valid, its owner a
  current member of the users log at the root in force, and the key in its
  newest link. No box signs anything for it, and any box's relay serves any
  member's device, so members without boxes of their own are not sent to
  Cloudflare.
- A relay takes the newest chain it knows per account (chains only move
  forward): the one shown, the one its box holds in that owner's space, and
  the one it kept on disk (written aside, synced, renamed). A kept chain it
  cannot read serves that account no one.
- One rule, checked on every event: a connection is live from when it is
  let in (under the same lock as the decision) until the relay says it
  ended, and every live key the state now refuses is closed: on each newer
  chain, after each refresh of the boxes list or the users log (every five
  minutes), and every two seconds besides, so one let in just before its key
  was refused is closed at the next pass.
  A revoked device can still be served by a relay that has not seen the
  newer chain yet: that costs relay bandwidth only (everything on it is
  encrypted and checked end to end), and each key is rate-limited.
- Guests (games.md, Guests) show a pass instead of a chain: their
  inviter's chain, the invite one of the inviter's devices signed (the
  thing, the link's public key, the box hosting it, until when, at most a
  day), and the link key's signature over the guest's own key. Served
  while the inviter is a member, the signing device is in the newest chain
  held for the inviter's account, the pass has not run out, and the guests
  ledger the box holds (signed by the users Worker's names key, kept by
  the box's network keeper) grants the pass's thing to a guest whose
  newest chain lists the key; one key per invite, and the per-client byte
  rate as for everyone. A relay with no ledger serves no guest. The
  ledger's word counts at once: a guest taken off is closed at the next
  sweep. The inviter's device signs the pass again while the grant holds,
  at most a day ahead. The relay cannot hold a guest to the box it
  was invited to: iroh's relay forwards to any key and has no hook per
  packet (only `on_connect`). What keeps a guest to its server is end to
  end: the host box's own check of the guest's key; any other box refuses
  it (403).
- `proofs/model/Transport/Trust.lean` models both rules: connections and
  relay admission, members' devices and guests.

## Members-only relay addresses

Decided by David on 2026-12-09: the relays behind each box's Cloudflare
tunnel gave no QUIC address discovery (UDP 7842) and no direct relay path,
so relays are boxes the internet reaches, and their addresses are said only
to members, the fleet's boxes and guests.

- Every box offers one (`commonty.storage.publicRelay`, on by default): it
  listens on TCP 443 (its own TLS) and UDP 7842 (address discovery), and
  asks its router to map both (UPnP, NAT-PMP or PCP, the `portmapper` crate
  iroh uses for its own port); only while there is no mapping does it take
  the IP its owner forwarded them at (`publicRelay.address`), or a public
  address the transport learned, at 443 and 7842. A relay is only ever
  named at a public address (never RFC 1918, CGNAT 100.64/10 or
  unique-local fc00::/7), at 443 and 7842, or at the unprivileged ports a
  router chose, recorded as its mapping (` mapped` in the record): never a
  low port of another service.
- It is a relay only once a box of another home (storage.md, Placement)
  reaches it from outside: that box connects to it as a relay client over
  the pinned TLS, admitted as a box, then does address discovery on its UDP
  port, and tells it so on `commonty/relay-check/1`. No list is kept by
  hand. Each box checks the other homes' relays each time it reads the
  signed boxes list (hourly); a pass lapses after three rounds unheard.
  A box's word is taken only from another home and only for the relay
  offered now; a lying box costs devices a try at a dead relay, nothing
  more (`core/storage/net/src/relay_check.rs`).
- The relay's address, its UDP port and the SHA-256 of its self-signed
  certificate go in the box's signed reach record (`commonty storage relay
  v1`, beside its addresses), marked checked or not. Boxes give it to
  members' devices, the fleet's boxes, and guests with a valid pass (to
  guests the relays alone, never a house address). At bind the storage
  Worker checks the relay names the address the bind came from and signs a
  voucher (`commonty storage relay vouch v1`), keeping nothing; nodes use a
  relay only with a voucher under 30 days old, so a box names a relay at
  its own address and never sends members to someone else's, and only once
  a box of another home reached that very relay, its pin at those ports.
  Never public DNS, never Let's Encrypt. A record older than three days is
  not used; boxes sign theirs again daily.
- Devices and boxes check a relay's TLS by that pin alone: iroh 1.6 takes
  a custom server certificate verifier (`CaTlsConfig::
  custom_server_cert_verifier`), so the pin is looked up by the IP the
  relay URL names (rustls gives the verifier no port) and the handshake is
  signed by the pinned certificate's key. One pin an IP: pinned relays
  naming one IP differently are all dropped, and a relay checked by roots
  is never used at a pinned IP, so a pin and a CA never stand for each
  other. The same check covers address discovery.
- A relay box reaches its own relay on its loopback (the same server, its
  own pin), so its router need not let it back in at the public address;
  the relay takes only the URLs it was started with (iroh-relay's V3
  signed URLs) and is started again when its address moves.
- The boxes list, read again (`core/storage/net/src/listed.rs`, `Reads`).
  A box goes by the storage Worker's signed list and nothing else: it takes
  a list from the Worker alone, never from another box. The Worker signs each
  answer whole, with the time it made it. A box takes such a list whole or
  not at all, never one dated before any it took, nor more than two minutes
  ahead of its clock; and once it has taken a dated one, none without a date,
  as 0.46 answers (so that Worker cannot be put back: docs/internal/
  releases.md, Workers). It reads the list hourly, and sooner
  - when the Worker's answer to its repair report (every five minutes, at
    the end of a round) says in one word that the list is not the one it has;
  - after 15 minutes without that word (a long round, or quiet mode, which
    stretches rounds to half an hour);
  - 30 seconds after a read that did not name the box itself, as for one that
    has just joined;
  - when its clock is set. A box whose clock is more than two minutes off is
    refused by the Worker and the other boxes as it is, and counts no list
    until the clock is right; it keeps what it knew and is back at that read.
    A list's day also ends by the clock that only runs forward, so a clock
    held back does not lengthen it.
  A read that settles nothing is made again after 30 seconds, doubling to the
  hour. So a box that joins is served by the others, and one that is removed
  is refused by them, about five minutes after the Worker has the new list
  and within 15 while the Worker answers. With a storage Worker of 0.46, and
  on a box of 0.46, it is the hourly read, as before.
- A box that is removed, or whose key is replaced, is on the other boxes'
  lists until that read. Until then it can:
  - read every sealed piece, stripe record, receipt, keep record and account
    record of the owners a box serves, and list them. It has no key to any of
    it. It can read the reach book: the boxes' addresses and relays;
  - write what checks out only: a piece matching the owner's signed record, a
    signed record or receipt no older than the one there; and fill the space
    kept for pieces whose record has not come (`staged_limit`);
  - be counted when copies are placed and homes worked out.
  It cannot delete anything (an owner's device alone can), and gets no lease:
  the Worker asks its own list at every claim and commit, so it rebuilds
  nothing. When a box reads the new list, it closes every connection with it,
  whichever side opened it and whatever it speaks (`Transport::drop_key`),
  refuses it from then on, and leaves it out of the reach book, copies and
  homes; its pieces are rebuilt elsewhere once it has been silent long enough
  (storage.md, Repair).
- The private networks' packets are the controller's part, not this list's: a
  box is let in for those alone by the placements the controller signs. Taking
  a box off the boxes list does not end them, and nothing does both today.
  Once the controller drops the box (an admin's `Exclude`, or a joined box
  paused, retired or removed), the other boxes hear of it when they next ask,
  within 12 hours, and a placement they hold runs out after 36 at the most.
- A box that cannot reach the storage Worker goes by the last list for 24
  hours from when the Worker made it (`FRESH_FOR`); then no box is a sibling
  any more, for new requests, the transport and every open connection alike.
  Until then an outage of Cloudflare changes nothing between boxes: they talk
  over the house network and the transport, though no lease is given and so
  nothing is rebuilt. After 24 hours each box serves its members' devices, as
  before, and works alone: boxes do not repair, pass on the feed or the reach
  book; each runs the fleet's own services (public Git, the mail fetchers, which may
  overlap) for itself; a member's service with copies elsewhere names no
  primary, so two copies never both take the lead. Nothing is dropped or
  rebuilt for it: a sibling not reached is silent, and a rebuild needs a lease.
  A box that restarts without a list it can go by (one that could not be
  written, or is older than the newest it took) is in the same place at once.
  The first good read, tried at least hourly, brings the others back within
  seconds, with nothing restarted. The price of the 24 hours: a removed box
  that keeps the Worker from a box's reach stays on its list that long.
- Zero new per-message Cloudflare traffic: one signed boxes list a box an
  hour (as before), a binding when the relay moves or once a day (for its
  voucher, nothing kept); the checks, the reach book and the relaying are
  box to box.
- Copies of one service talk box to box, directly or through box relays,
  never through the Cloudflare relay ([addresses.md](addresses.md), Copies
  across homes).

## Internal notes

- Built 2026-12-09 on branch `relay-addresses`: `RelaySpec` and the pinned
  verifier in `core/transport` (`iroh::relay_tls`, `set_pinned`; dial tries
  every relay of the set), `relay::{RelayCert, Mapping, probe,
  Relay::spawn_public}`; the record in `arbiter.rs` (`relay_message`,
  `relay_ok`, `FleetBox.relay`); guests in `relay_gate.rs` (`GuestPass`);
  the Worker's `keepRelay`, `guestPass` and `relayOk`; the app takes the
  passed relays from the list it already reads (`Net::take_relays`).
- Not yet: the guest's own app flow (the pass is made, and made again each
  day, by the inviter's device; nothing hands it over yet, as guest
  accounts themselves are not built), and a `GuestLedger` reading the
  guests ledger, which does not exist yet either.
- The tunnel relay (`transportRelay.url`, relay-<box>.<domain>) still works
  where set; nothing sets it.

## What it must show (the tests)

- Per-frame Cloudflare traffic is 0 when a direct path works (the budget
  test, workers/budget, counts it).
- A VM test across two simulated NATs: two boxes behind different NAT
  routers exchange pieces directly after hole punching, then through a box
  relay when punching is blocked, then through the Cloudflare relay when no
  box relays. Then one box's router maps its relay's ports: a box of the
  other home checks it and it becomes a relay, its address discovery gives
  the other box its NAT's address, pieces go through it when punching is
  blocked, a stranger is not served, a guest is by its pass, and a member's
  device is closed when the users log drops the member.
- The storage Worker gives a box's relay only to members, boxes and guests
  with a pass (workers/storage/worker.test.mjs).
- App to box from desktop and from Android.
- A key not in the signed records is refused before any request.

## Order

1. 0.28: the house addresses stopgap (PR #114).
2. This note; then `commonty-transport` with the trait and the iroh
   implementation, the peer check against the signed records, the relay on
   a box, and the tests above.
3. The storage client and server move onto it; the Cloudflare relay becomes
   the fallback; then the app, then port forwarding.
4. Told to the coordinator before the release it rides.
