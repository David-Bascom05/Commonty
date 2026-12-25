# Box addresses, homes and copies

Decided by David on 2026-12-19, after an audit found that the promise "IP
addresses are never stored" held for phones and computers but not for
boxes: the unlock Worker kept each admin box's address, the storage Worker
kept boxes' direct and relay addresses and a keyed hash of each box's
address for homes, and the controller kept a keyed digest of each box's
/24.

The promise, as the privacy policy says it:

> Cloudflare sees a box's address while it is connected, like any network
> provider. We never store addresses, never tell Cloudflare which boxes
> share a home, and never let it see which boxes hold copies of the same
> thing.

A keyed hash that a Worker computes with a key the Worker holds counts as an
address: Cloudflare holds the key and the rows, and there are only 2^32 IPv4
addresses. So a Worker keeps an address-derived value only when the key
comes from somewhere Cloudflare never stores, or not at all.

## What Cloudflare still sees

- Every box's address while it is connected: its tunnel, its relay socket,
  its Worker requests. Cloudflare could group boxes by address itself from
  live traffic; we never do it for it and never store it.
- Public sites' traffic (Cloudflare ends TLS on the tunnels), and which
  front box served a request (Front doors, below), which says nothing about
  where copies are.
- That a box went quiet.
- How many allowance tokens each account was issued, never where they were
  spent.
- Anything sent through the Cloudflare relay. So what would group boxes is
  sealed to the asker there, and replicas never use it.

## Unlock

os.md, Unlock. The Worker still decides "home" by the same address, or the
same router behind the same provider, but it keeps only keyed hashes whose
key the box gives with each request and the Worker never writes:

- `place = SHA-256("commonty unlock place v1\0" ‖ the TPM's half, as hex)`.
  The box unseals its half at boot and at every check-in already; nothing
  new is kept and no secret is shared between boxes.
- The Worker keeps `HMAC-SHA256(place, "ip\0" ‖ address)`, and the same for
  the router (`"mac\0"`) and the provider's number (`"asn\0"`), in `home:`,
  `pending:` and `approved:`. A request without a place is refused.
- A thief cannot make another address's hash match: the hash is a MAC under
  the box's key. Losing the hashes costs one approval.
- The admin's status shows, for a waiting box, whether its address, router
  and provider are the ones at home, and its country: never an address.

## Reach records and the reach book

transport.md, Finding each other. The storage Worker keeps no `addrs:` or
`relay:` rows and its boxes list carries no addresses.

- A box signs its own reach record: its direct addresses (`commonty storage
  addrs v1`) and the relay it offers (`commonty storage relay v1`).
- A relay needs the Worker's voucher: at bind, the Worker checks the relay
  names the address the bind came from and returns `commonty storage relay
  vouch v1` signed with its key over the box's key, the relay and the time.
  It stores nothing. Readers use a relay only with a voucher under 30 days
  old, as well as the other-home check they already do.
- Every box keeps the reach book: the newest valid record of each box the
  signed boxes list names, in memory and on its disk. It pulls the book from
  two boxes at random at start and hourly, and answers others' pulls. A box
  that did not answer, or whose own record the book lacks, is asked again
  after 5 s, 15 s, a minute, 5 minutes, an hour, then every 6 hours, each up
  to half as long again at random, until it answers; and at once when it asks
  this box something, once an hour at most (`book_asks.rs`). So boxes started
  together know each other within a minute, and one that is off for days
  costs each other box at most ten relay frames the first day and four a day
  after. A boxes list not heard is asked for again after 30 s, doubling to
  half an hour; the list and book on the disk count meanwhile.
  A record is the signing box's own word, so a box passing others' on can
  only withhold them or hand older ones; readers take the newest.
- A device takes the book from a box over the transport, or, the first
  time, through that box's Cloudflare mailbox, sealed to the device's seal
  key. A box with nothing cached does the same with its own seal key.
  Devices and boxes keep the book on disk, so they find each other while
  Cloudflare is down.
- A box signs no address others refuse. A reader checks the signature over the
  whole list, hands it on whole and uses only the addresses it takes
  (`Record::reachable`): one odd address, a VPN's or a carrier's, cuts no box
  off. A list is refused whole only for its shape: more than four, one longer
  than 64 characters or with a comma (one signature would fit two readings),
  or none that can be used.
- A reader keeps records only of boxes the signed list names (and its own),
  at most 4,096, and takes a record's addresses and relay each on its own,
  the newer by when the box signed it. A time more than five minutes ahead
  of the reader's clock is refused, as are addresses older than three days;
  the Worker vouches only for a relay signed now. What runs out while held
  is neither used nor handed out (addresses after three days, a relay after
  three days or 30 days after its voucher). A box that offers no relay any
  more signs that it offers none, which clears an older one wherever the
  book is held; a box's own record replaces what was held for it.
- Members' devices and the fleet's boxes get whole records (Op::Reach, sealed
  to the asker's one-time X25519 key); never the Worker. A guest with a pass
  is to get relays only, once guests' own app flow exists (transport.md, Not
  yet): the box serves no guest today, and the Worker no longer tells guests
  anything.

## Homes

storage.md, Placement. Boxes and devices work out homes themselves; nothing
about homes reaches Cloudflare.

- Observers: any box that accepts a transport connection from a box of the
  fleet sees the address it came from. It keeps, in memory only and for 24
  hours, which box came from which address (an IPv4 address, or an IPv6
  /56). Nothing of it is written.
- Statements, signed by the observer's network key, with no address in
  them:
  - `commonty home same v1`: boxes A and B came from one address within the
    window. The observer is neither.
  - `commonty home with v1`: box A reached the observer from the
    observer's own house network (a private address). It only makes the
    observer itself less independent.
  - `commonty home saw v1`: the observer saw box A connect.
  - The owner's own name for a box's home (`commonty storage home v1`,
    signed by one of its devices) goes to the boxes (Op::Home), never the
    Worker, and travels in the reach book; it overrides the observed home.
    The storage Worker signs regions only, every home as unknown.
- No statement ever says two boxes are apart. Homes are the linked groups of
  statements of the last 14 days (`core/storage/store/src/homes.rs`). A
  group is a home of its own only when a trusted observer outside it saw
  one of its boxes: on the boxes, the boxes of the Worker's signed list
  (each bound by a TPM key the fleet's admin named); on a device, the
  owner's own boxes. A group seen only by untrusted boxes, boxes that vouch
  for each other included, is in the shared unknown home, as is a box
  nobody saw. So a lying observer can only merge homes, which spreads pieces
  less, never further than is true; boxes saying they saw each other cannot
  pass for separate homes; a box cannot place itself; a box that moves
  leaves its old home after 14 days. The owner's
  signed order can set an observer aside.
- Statements travel in the reach book, box to box and box to device, and
  are sealed whenever they pass through Cloudflare. Every box and device
  computes the same homes from the same statements, offline too.
- Homes are fully automatic (David, 2026-12-19): these observed homes are
  what placement, repair and storage's protection use; an owner's pin only
  overrides them. A home's id is a hash of the smallest box key in it, so it
  stays while the group does; a merge or a split renames a side, which
  protection takes as a migration.
- Regions stay the storage Worker's word: the country, or the US Census
  region, read from what Cloudflare says of a box's connection. Regions say
  nothing about which boxes share a home.

## Repair

storage.md, Repair. The storage Worker grants repair leases and runs spot
checks, and from stripe records it could learn which boxes never share a
stripe. So it never sees a stripe:

- A piece is named to the Worker only by an id made from its signed
  fingerprint (`BLAKE3-derive_key("commonty repair piece v1",
  fingerprint)`): the Worker cannot tell which pieces belong together, and
  only boxes holding a sibling can make it.
- Leases, receipts and spot checks name that id and a disk place. The
  Worker's rules stay: one lease a piece, never to any disk of the
  claimant, a receipt per rebuild (`commonty storage receipt v3`: owner,
  id, place, generation). Checks that need the sibling list are the
  boxes'.
- The committing box tells the Worker the rebuilt piece's Merkle root and
  length, kept with the lease: the Worker's spot checks ask the target
  disk to prove a block of `ids/<id>`, which the box finds by the receipt
  beside the copy. A box that says it no longer keeps it is not counted
  either way (only its keep record, which names the stripe, could say why).
  The Worker no longer lists or reads stripe records.
- Each box's repair round reads a random block of its siblings' copies
  against the owner-signed fingerprints (one round in eight on average),
  as well as their headers.
- The Worker's generations start again at one under the new ids (never a
  number a claimant chose). Receipts v2 are not read; the holder lists'
  generations carry over, and a box's claim names the newest it knows of
  either, so a claim is never refused for the restart.

## Copies across homes

control-plane.md, compute.md. Spreading copies over homes matters more than
anything else here, and the controller must not learn where copies are:

- The controller does not place anything that is spread over homes. Boxes
  say their free capacity in the reach book (each box applies its own 60%
  rule and opt-outs); placement is a fixed function of the book, the homes
  and a random id per copy, so every box and device computes the same
  answer. A member's always-on service is placed by the member's device,
  which signs the choice; a fleet service by the boxes. A box runs a copy
  only where the function names it; one that will not is placed around.
- Copies talk box to box over the transport, directly or through box
  relays, never the Cloudflare relay: heartbeats, standby replication and
  taking over a lost copy are theirs.
- Front doors: every healthy box's tunnel serves every public site and
  public Git, and the box that takes a request forwards it to a copy over
  the transport. Mail fetchers reach the Worker's hold the same way. Which
  box Cloudflare picks says nothing about where copies are.
- Allowance on others' boxes is paid with anonymous one-time tokens: the
  users Worker issues an account's month in one batch (VOPRF, the `voprf`
  crate), a box takes a copy for a token, and boxes have tokens checked for
  reuse in fixed-size hourly batches padded with dummies. Stamps for asking
  someone to be a friend (people.md) are the same tokens under a key of their
  own, five at a time and thirty a month, checked while an ask waits.
- The controller keeps releases, rollouts, jobs and CI (nothing spread over
  homes), the registry and admin orders. It has no home for a box.
  "Reduced redundancy: every copy in one home" is the boxes' and the app's.

### How it is built

`core/storage/net/src/copies.rs`, `replica.rs`, `front.rs`.

- Room: each box signs `commonty storage room v1` (cores and memory free
  after its reserve and what its copies take, whether it hosts for others,
  the fleet services it can run) every round into its own reach record. A
  room older than an hour is not placed on; boxes that hold copies pull the
  book from two others every five minutes, so a box that is gone is placed
  around within the hour.
- Placement is `homes::place` over the book: homes first, then any box.
  Fleet services (public Git, the mail fetchers; `commonty.storage.copies`)
  are worked out by every box from the book alone; a box that is named runs
  the service (storage writes `fleet-copies.json`, the control agent starts
  and stops the unit) or, short of room, signs `commonty copies decline v1`
  into the book and is placed around. A member's device signs `commonty
  copies place v1` and hands it to each box named (`Op::Place`), never
  through the Cloudflare relay (the box refuses it there); a box that is not
  the member's asks for allowance tokens first; the 60% rule and opt-outs
  are the box's own. A newer placement reaches a box left out, which lets
  go.
- Copies beat to each other on `commonty/copies/1`, a connection per pair:
  liveness, the first live copy in placement order as primary, the
  primary's state (at most 32 KiB a beat) on to the standbys, and a newer
  placement passed on. A path through a relay named by a host (a relay
  behind a tunnel) is closed before anything is said on it.
- Front doors: every box's tunnel carries every public site to
  `127.0.0.1:7495`; a box that runs the site's service passes the bytes to
  it, any other forwards the connection on `commonty/front/1` to a copy. The
  controller routes `git.<domain>` to every healthy box with an origin, not
  to where copies are, and no longer places replicated services: what it
  placed before is let go.
- Allowance tokens (`core/accounts/worker/src/allowance.rs`,
  `core/storage/net/src/allowance.rs`, `core/accounts/client/src/tokens.rs`):
  a token is one unit (250 millicores and 512 MiB) for a month. A box that
  asks for tokens names the month's key as it read it; the device takes its
  month's batch only under that key (checked by the DLEQ proof), so the
  users Worker cannot give one account a key of its own. The users Worker
  keeps a per-account "issued for month M" and the spent tokens' hashes,
  never which account a token was issued to. Boxes send 64-entry batches
  hourly, padded with dummies, signed and named by their entry in the
  storage Worker's current list; a token not checked within three hours
  refuses its copy, and a box whose checks keep failing takes no new copy.
- The box's status says "reduced redundancy: every copy in one home" (or
  short of copies) for what it runs; the device's `commonty-storage fleet
  place` says it for what it placed.

## Migration

- Unlock: boxes send their place first (an old Worker ignores it); then the
  Worker requires it and the signed `forget-addresses` order deletes every
  `home:`, `pending:` and `approved:` row. Running boxes write theirs again
  at the next check-in; a box that was off needs one approval.
- Storage: boxes and the app read the reach book first; then the Worker
  stops keeping addresses, and its sweep deletes `addrs:`, `relay:`,
  `where:` and `named:` rows. The fleet's owner's devices sign their homes
  again as statements.
- Mixed releases: a box that asks older boxes for the book, which they do
  not know, would send all its repair through the Cloudflare relay
  (docs/internal/cloudflare-budget.md). For the release
  after the reach book's and the one after, a box or app still reads the
  addresses an old Worker's list carries, as each box signed them
  (`arbiter::legacy_reach`), takes them into its book (they are the box's
  own records) and hands them on; the book's newer word wins. A relay such
  a list names is never taken: it carries no Worker voucher.
  A new box never publishes its own address to a Worker, not even an old
  one during a mixed rollout (David, 2026-12-21): old boxes reach upgraded
  ones through the capped Cloudflare relay, slower, never a flood, and all
  boxes are rolled out together. The Worker that stops listing addresses
  deploys only after every box runs a release that answers Op::Reach.
- Controller: nodes lose their `home` on load; join codes and challenges
  keep their per-network counts in memory only. Replicated services move to
  the boxes one box at a time (Mixed releases, below).
- The Durable Objects are SQLite with 30 days of point-in-time recovery, so
  a deleted row is gone for good 30 days after the sweep.

## Mixed releases

The Workers deploy as soon as main passes, hours before a box takes the
release, and boxes take it one at a time and may go back. So every order
works, with boxes of 0.46 beside boxes of this release under either kind of
Worker, for as long as any of them is about:

- Repair leases. The storage Worker takes a piece by its id and, from a box
  of 0.46, by its stripe's name (`<bundle>.<k>-<m>.<piece>`), and answers
  each with the receipt it reads (v3, v2). A box of this release under a
  storage Worker of 0.46 is refused an id as no lease at all, and only then
  names the stripe. The two kinds count generations apart: a box writes a
  generation above any the list says, and a claim that names less than the
  last rebuild is refused for an hour after it, not for ever. If both kinds
  rebuild one piece at once there is a copy too many, which the owner's keep
  record lets go of; never one too few. The Worker's own checks cover
  rebuilds named by id only, and count nothing a box of 0.46 cannot answer.
- Git and mail. A box says that it starts them on its own by a capability in
  its signed release (`copies:boxes`), which a controller of any release
  takes. The controller lets go of a box's placement only on that word, and
  keeps placing two on the boxes that have not said it; a release without it
  (a rollback) puts the box back among them. A box that boots back into 0.46
  by itself hears no plan until its next update: the last placement stays in
  its journal, which that agent reads, and starts them.
- Public sites are routed to a box of 0.46 where the controller placed them,
  and to a box of this release at its front door once it answers. A joined
  box's tunnel is pointed at the front door (7495) or at Git (7490) as its
  release says; a pinned box's by hand, when it suits: a front door whose
  tunnel still goes to 7490 is used while that box holds a copy.
- Without `ALLOWANCE_SEED` the users Worker gives and checks no tokens, so
  no box takes a copy it must be paid for; the release train says so and
  goes on.
- Going back. The controller can be put back to 0.46, or to any version
  since, as long as nothing newer than that version is in its state: it opens
  what this one saved (`control-way-back` builds the released one and runs it
  on such a state). For that alone each box is written with `home`, empty, and
  the train empties the name in the pinned boxes' settings instead of taking
  it out. The older controller then takes all boxes for one home: what stands
  stays where it is, a lost copy goes to the first box with room, never to one
  that has a copy, but possibly into the same home as the other, and it says
  "reduced redundancy: every instance in one home" throughout, whether it is
  so or not. The storage Worker cannot go back once boxes took its dated list
  (docs/internal/releases.md, Workers).
- Older devices read every home as unknown from the storage Worker and
  spread pieces over boxes, as they do for boxes of no known home.

What goes in a later pull request, once every box runs this release: the
storage Worker's stripe leases and v2 receipts, the fallback to them
(`arbiter.rs`, `stripe_lease_name`), `Receipt::stripe`, and the uncounted
"bad" answer; the controller's own placement of replicated services, its
probes and `copies:boxes`; the empty `home` it writes for each box
(`Node::legacy_home`, `no_home`), the emptied one in the pins (`workers.py`)
and `control-way-back`; 7490 in `tunnel_port`; the agent's `remembered`
and `read_by_0_46`; `arbiter::legacy_reach`; the `released` flake input and
`storage-mixed`.

## Tests

- Mixed releases: `storage-mixed` runs the boxes, device and
  Worker of the release before (`flake.nix`, `released`) beside this tree's:
  every box lost in turn under the old Worker,
  under the new one, and after each old box is updated in place, with the
  relay's budget held throughout. `control-vm` runs the released agent on a
  journal this one wrote and back. The controller's tests take every order
  of six updates and rollbacks over three boxes.
- A canary in every Worker's tests: requests come from distinctive
  addresses and carry them in records; after each suite no KV value,
  Durable Object row or request a Worker makes holds them in any spelling
  (dotted, hex, IPv6 full or short, /24, /56), nor any hash of them a Worker
  can make with keys it holds, nor a home statement or home id.
- The controller's saved state holds no address, digest or home.
- `cf-connecting-ip` is read only on the lines `tests/no-addresses.sh`
  allows, and every Worker deploy turns Workers Logs and Logpush off.
- VM tests: two NAT homes: homes come out right with no home data on any
  Worker; with the Workers stopped, devices and boxes still reach each
  other from the book; copies land in different homes, a public site keeps
  serving while one copy's box is stopped, and replica traffic never uses
  the Cloudflare relay.

## Order

Each a pull request with the canary and its VM test:

1. Unlock: the place key, the hashes, `forget-addresses`.
2. Reach records and the reach book; the Worker's `addrs:` and `relay:`
   rows go; sealed first contact; the relay voucher.
3. Observer statements and the homes module; `where:` keeps regions only,
   `named:` goes.
4. Repair with piece ids.
5. Placement by boxes and devices, copies box to box, front doors,
   allowance tokens; the controller's homes go.

The privacy policy's wording (above) goes with the public site (PR 319).
