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

- Cloudflare is only for rendezvous and address exchange: a box publishes
  its node address (direct addresses, its home relay) with its binding, as
  it does its house addresses from 0.28; a peer reads it from the signed
  boxes list. At most one Worker request per connection setup or refresh,
  never one per frame.
- Hole punching is iroh's own (QUIC, UDP). A box with a global IPv6
  address is reached on it directly.

## Relays

- Relays run on our own boxes (iroh-relay over HTTPS, on a box that accepts
  inbound connections, through its own tunnel or a forwarded port), never
  n0's public relays. They see only encrypted QUIC.
- The Cloudflare relay stays as the last resort, with frames batched.
- A node dials only relays in its own set (fleet.json `transportRelays`);
  the relays a peer names are hints, and one outside the set is never used.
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
- `proofs/model/Transport/Trust.lean` models both rules: connections and
  relay admission.

## What it must show (the tests)

- Per-frame Cloudflare traffic is 0 when a direct path works (the budget
  test, workers/budget, counts it).
- A VM test across two simulated NATs: two boxes behind different NAT
  routers exchange pieces directly after hole punching, then through a box
  relay when punching is blocked, then through the Cloudflare relay when no
  box relays.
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
