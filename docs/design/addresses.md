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
  - `commonty home owner v1`: the fleet's owner's device puts a box in a
    home of its own naming, by an opaque id; the name stays on its devices.
- No statement ever says two boxes are apart. Homes are the linked groups of
  statements of the last 14 days (`core/storage/core`, homes); a box
  observed with no housemate is a home of its own, a box nobody observed is
  in the shared unknown home. So a lying observer can only merge homes,
  which spreads pieces less, never further than is true; a box cannot place
  itself; a box that moves leaves its old home after 14 days. The owner's
  signed order can set an observer aside.
- Statements travel in the reach book, box to box and box to device, and
  are sealed whenever they pass through Cloudflare. Every box and device
  computes the same homes from the same statements, offline too.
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
  Worker's rules stay: one lease a piece, never to the claimant's own
  place, a receipt per rebuild. Checks that need the sibling list are the
  boxes'.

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
  reuse in fixed-size hourly batches padded with dummies.
- The controller keeps releases, rollouts, jobs and CI (nothing spread over
  homes), the registry and admin orders. It has no home for a box.
  "Reduced redundancy: every copy in one home" is the boxes' and the app's.

## Migration

- Unlock: boxes send their place first (an old Worker ignores it); then the
  Worker requires it and the signed `forget-addresses` order deletes every
  `home:`, `pending:` and `approved:` row. Running boxes write theirs again
  at the next check-in; a box that was off needs one approval.
- Storage: boxes and the app read the reach book first; then the Worker
  stops keeping addresses, and its sweep deletes `addrs:`, `relay:`,
  `where:` and `named:` rows. The fleet's owner's devices sign their homes
  again as statements.
- Mixed releases (2026-12-20: the first box on 0.46 asked 0.45 boxes for
  the book, which they do not know, and sent all its repair through the
  Cloudflare relay; docs/internal/cloudflare-budget.md). For the release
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
- Controller: nodes lose their `home` on load; join codes keep their
  per-network counts in memory only.
- The Durable Objects are SQLite with 30 days of point-in-time recovery, so
  a deleted row is gone for good 30 days after the sweep.

## Tests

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
