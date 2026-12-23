# Testing the network: transport, feed, private network

`core/transport`, `core/feed`, `core/network`, `core/loopback`, and the relay
in `workers/storage`. Written 2026-12-23.

## 1. The promises

Wrong access and lost records first.

| # | Promise | Written in |
|---|---|---|
| 1 | A key in no signed record is refused, both ways, before anything is carried | transport.md, Identity |
| 2 | A forged record changes nothing | compute.md, Networking; `kept.rs` |
| 3 | A removed member or revoked device is cut off at once, and gets no further signal or push | feed.md, What it must show |
| 4 | A signed record is never lost for coming before what it counts on | #454; **broken for two kinds, below** |
| 5 | No node can be made to use more than its share: 1,024 frames queued a connection, 10 follows a minute, 64 spaces each | feed.md; `hub.rs` |
| 6 | A change shows on another device in under 1 s on one network, under 2 s across homes | feed.md, What it must show |
| 7 | No Cloudflare traffic per message while a direct path or a box relay works | transport.md, What it must show |
| 8 | The relay stays in its caps: 200 frames a box a day, 100 a device; 1,000 a box's mailbox | cloudflare-budget.md, Per path caps |
| 9 | A follower whose box is gone moves on: 1 s, doubling to 30 s | feed.md, Following |

Not promised anywhere, and each should be. These are proposals for David:

- **Time to a direct path.** Two nodes on one network are direct within 10 s,
  and behind two ordinary NATs within 30 s.
- **Share of traffic on the relay.** None between boxes that share a network.
- **Requests a day for a quiet fleet.** `workers/budget` models it from unit
  costs. No test counts what running boxes really send.

## 2. Today

| # | What tests it | What it does not test |
|---|---|---|
| 1 | `transport.rs` (stranger, dropped key, foreign relay), `preaccept_memory.rs`, `Transport/Trust.lean` | |
| 2 | `kept.rs` forged, stale and weak-key tests; `network-vm` | junk at the decoders, except by hand-picked cases |
| 3 | `feed.rs` revoke tests, `router.rs`, `network-vm` | a revoke that crosses a partition |
| 4 | `kept.rs` early-record tests (#454); `converge.rs` (new) | |
| 5 | `feed.rs` flood test, `hub.rs` hold and ask-again tests | |
| 6 | `feed.rs` (in memory, 200 ms), `transport-nat` (2 s, through a relay) | loss, delay, a slow box |
| 7 | `transport-nat` (frames counted), `workers/budget` | one house |
| 8 | `relay_budget.rs`, `worker.test.mjs`, `budget.test.mjs` | |
| 9 | `feed.rs` moves to the next box | the backoff; a half-dead connection; what was missed after a cut |

Nothing checks **which path** two nodes on one network take. `transport-nat`
is two homes behind two NATs; `transport.rs` is loopback.

The VM tests (`transport-nat`, `network-vm`, `network-mixed-feed`) run the
real programs but not the whole space of orders and timings.

### Faults, and the test that should have caught each

| Fault | Should have caught it | Why it did not |
|---|---|---|
| Early records dropped (#454) | `kept.rs` | records were always handed over in a good order, and by one caller |
| Boxes of one house use the relay (open) | `storage-mixed-direct` (not on main) | until it, no test put two boxes on one network and looked at the path |
| Boxes echoed records until oomd killed the piece server (fdee94c8) | `feed.rs` | no test had two linked boxes with a real keeper and ran them to rest |
| A closed box socket left relay callers waiting a minute (730e6a00) | `worker.test.mjs` | no test closed a socket with a request waiting |
| No home relay for 20 s (c377e99a) | `transport.rs` | the order is inside iroh; still no test, only a smoke test |
| Found now: a new device list after a replaced recovery key was taken for forged | `kept.rs` | no test replaced a recovery key |
| Found now: an invite list sent before its placement | `kept.rs` | a small fleet fits one frame, where the keeper sorts |

A box names its house address from the route to `192.0.2.1`
(`storage/net/src/service.rs`, `lan_addrs`): only the address its default
route leaves from. `storage-mixed-direct` has to add a link route for it.
Whether that is what happens in David's house is not shown; the path test
below would tell.

## 3. Prior art

Read, not run.

- **Tailscale.** [natlab](https://pkg.go.dev/tailscale.com/tstest/natlab) is
  NATs and firewalls in memory;
  [vmtest](https://github.com/tailscale/tailscale/blob/main/tstest/natlab/README.md)
  is VMs on a made-up internet. Its
  [connectivity tests](https://github.com/tailscale/tailscale/blob/main/tstest/natlab/vmtest/connectivity_test.go)
  include a same-LAN case that asserts the path is local, not just that a
  ping works. That is the assertion we lack.
- **iroh.** [patchbay](https://github.com/n0-computer/patchbay) runs real
  binaries in network namespaces with NAT and link faults, without root.
  [iroh 0.98](https://www.iroh.computer/blog/iroh-0-98-0-getting-back-to-traversing-nats)
  says a wider patchbay matrix now reproduces regressions that had left
  connections on the relay.
- **quinn** keeps the protocol free of I/O and drives it with a
  [virtual clock and held packets](https://github.com/quinn-rs/quinn/blob/main/quinn-proto/src/tests/util.rs),
  so tests are exact and never sleep.
- **QUIC** implementations test against each other under a simulated network
  in the [interop runner](https://github.com/quic-interop/quic-interop-runner);
  **libp2p** does the same [across versions](https://libp2p.io/blog/multidim-interop/)
  and for [hole punching](https://github.com/libp2p/test-plans/tree/master/hole-punch-interop).
- **WireGuard**'s
  [netns.sh](https://github.com/WireGuard/wireguard-linux/blob/master/tools/testing/selftests/wireguard/netns.sh)
  builds NAT, roaming and MTU cases from namespaces (needs root).
- **FoundationDB** runs a whole cluster in one
  [deterministic thread](https://apple.github.io/foundationdb/testing.html);
  [turmoil](https://docs.rs/turmoil/latest/turmoil/) and
  [s2](https://s2.dev/blog/dst) do it for Rust, seeded and replayable.

## 4. What to build

Ranked by faults caught for the work and the seconds. "Every run" means the
queue; the whole network must stay under two minutes there.

1. **Records in every order** (built: `core/network/tests/converge.rs`).
   Real hubs and keepers on a paused clock; records' sources interleaved, told
   to either box. Caught: #454, the replaced key, the invite order, and two
   orders still losing records. 2 s every run; on demand
   `NETSIM_CASES=100000`. Small.
2. **Which path, on one network and across NATs**, with real iroh in
   unprivileged network namespaces: the same LAN is direct; two NATs punch;
   UDP blocked goes to the box relay; no default route; two interfaces. It
   also gives the time-to-direct numbers. Would catch the same-house relay if
   the cause is in how addresses are named or chosen. About a day; seconds a
   case. Needs user namespaces on the runners, not yet checked. Uses `ip` and
   `nft`, no library.
3. **Cuts and restarts in (1)**: links drop and heal, a box restarts from its
   file, followers reconnect. Promise: every follower has each change or a
   `gap`, and boxes hold the same records. Would catch echo storms and missed
   signals. Half a day; seconds. It should use `core/sim` for randomness and
   scripts once that is on main.
4. **Old beside new, in bytes**: frames and records as each release wrote
   them, kept as files and decoded by this tree, and ours by the released
   decoder. `network-mixed-feed` does one pair in VMs; this is every message
   in milliseconds. Small.
5. **The relay's stand-in held to the Worker**: one set of cases run against
   `worker.js` and against `workers/storage/local.mjs`, a socket closing
   mid-request among them. Small.
6. **Junk at the decoders** (`wire.rs`, `Rec`, DNS, packets), with proptest,
   which we have. Cheap; finds panics, none of which we have seen.
7. **Count a quiet fleet**: boxes and a follower left alone for a simulated
   day, frames counted, a budget on the number. After (3).

Not worth it: Jepsen or Maelstrom (nothing here claims consensus); Antithesis
or Shadow (cost, and (1) and (3) reach our code directly); a QUIC interop
runner (the QUIC is iroh's); a new Lean model of record carrying (the faults
were in the code, not the rule); a lint for wrappers that drop trait defaults
(`Gate` and `Carry` have one implementation each and no wrapper today).

Nothing to delete found. `converge.rs` overlaps some early-record cases in
`kept.rs`, which also assert bounds it does not, so they stay.

## 5. New libraries

None. (1) enables tokio's `test-util`, already in `Cargo.lock`.

## Known faults held by tests

Each is asserted to happen, so the test fails when it is fixed and then
becomes a promise. Both lose the record until the sender offers it again, as a
device does when it reconnects. Owner: whoever owns #454's holding.

- `known_fault_an_access_page_before_its_log_is_lost`: an organisation's
  access page that reaches a box before the log it names, from a device or a
  program, is not held, and no linked box has it either.
- `known_fault_an_invite_list_before_its_signers_chain_is_lost`: the list is
  refused as forged.
