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
| 4 | A signed record is not lost for coming before what it counts on, within an hour | #454, #520 |
| 5 | No node can be made to use more than its share: 1,024 frames queued a connection, 10 follows a minute, 64 spaces each | feed.md; `hub.rs` |
| 6 | A change shows on another device in under 1 s on one network, under 2 s across homes | feed.md, What it must show |
| 7 | No Cloudflare traffic per message while a direct path or a box relay works | transport.md, What it must show |
| 8 | The relay stays in its caps: 200 frames a box a day, 100 a device; 1,000 a box's mailbox | cloudflare-budget.md, Per path caps |
| 9 | A follower whose box is gone moves on: 1 s, doubling to 30 s | feed.md, Following |
| 10 | A read that has other boxes to ask waits about 1 s for a box that vanished | storage.md, Reading on the device |
| 11 | A box that is off is asked through the relay about 7 times an hour by each app or box that lasts | cloudflare-budget.md; backoff.rs |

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
| 4 | `kept.rs` early-record tests (#454); `converge.rs`, cuts and restarts included | more than two boxes |
| 5 | `feed.rs` flood test, `hub.rs` hold and ask-again tests | |
| 6 | `feed.rs` (in memory, 200 ms), `transport-nat` (2 s, through a relay) | loss, delay, a slow box |
| 7 | `transport-nat` (frames counted), `workers/budget` | one house |
| 8 | `relay_budget.rs`, `worker.test.mjs`, `budget.test.mjs` | |
| 9 | `feed.rs` moves to the next box; `a_worker_that_keeps_refusing_is_asked_less_and_less` | the box backoff; a half-dead connection; what a follower missed after a cut |
| 10 | `a_read_does_not_wait_for_a_box_that_vanished`, `a_sync_and_an_upload_do_not_wait_long_for_a_box_that_vanished`, `a_silent_box_is_reached_through_the_relay_without_waiting_again` (real transport) | the plain network route |
| 11 | `an_hour_with_a_box_off` (on demand, 1 h): app 7, two boxes 12 | the change feed, the book asks, `/storage/where` |

Until `paths.rs`, nothing checked **which path** two nodes on one network
take: `transport-nat` is two homes behind two NATs, `transport.rs` loopback.

The VM tests (`transport-nat`, `network-vm`, `network-mixed-feed`) run the
real programs but not the whole space of orders and timings.

### Faults, and the test that should have caught each

| Fault | Should have caught it | Why it did not |
|---|---|---|
| Early records dropped (#454) | `kept.rs` | records were always handed over in a good order, and by one caller |
| Boxes of one house used the relay (cause below) | `storage-mixed-direct` (not on main) | until it, no test put two boxes on one network and looked at the path |
| Boxes echoed records until oomd killed the piece server (fdee94c8) | `feed.rs` | no test had two linked boxes with a real keeper and ran them to rest |
| A closed box socket left relay callers waiting a minute (730e6a00) | `worker.test.mjs` | no test closed a socket with a request waiting |
| No home relay for 20 s (c377e99a) | `transport.rs` | the order is inside iroh; still no test, only a smoke test |
| Found now: a new device list after a replaced recovery key was taken for forged | `kept.rs` | no test replaced a recovery key |
| Found now: an invite list sent before its placement | `kept.rs` | a small fleet fits one frame, where the keeper sorts |

The one-house relay fault has since been found (the coordinator, 2026-12-23;
not checked here): an address receivers refuse (`2001:db8::`) dropped a box's
whole address list, and boxes asked for each other's addresses only once an
hour. The fix comes from the storage session. It sits above the transport, so
`paths.rs` could not see it: its test wants one bad address beside good ones,
with the good ones still used.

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
   to either box. Caught: #454, the replaced key, the send order, and an
   access page or invite list lost for coming early (all fixed). 2 s every run; on demand
   `NETSIM_CASES=100000`. Small.
2. **Which path, on one network and across NATs** (built:
   `core/transport/tests/paths.rs`), with real iroh and a real relay in
   network namespaces. One house is direct in 3 to 26 ms, two NATs punch in
   under 30 ms (no real distance between them), UDP dropped goes to the relay.
   Limits held: 10 s in a house, 30 s across homes. About 4 s. So the
   transport itself does not send one house through the relay when both boxes
   say their house address or none; the open fault is above it, or in a
   network these cases do not have. Also direct: a house whose machines have
   a VPN holding the default route (one that carries nothing), or a second
   interface with the same address on both. A punched path keeps carrying
   bytes after the relay is gone.
3. **Cuts and restarts in (1)** (built: `converge.rs`). The one link between
   two boxes drops and heals, and a box restarts from its file, anywhere in
   any order of records. Promise: both boxes end with the same records, and a
   restart loses nothing it had kept that still stands. What a box held early
   is in memory, so sources say it again after a restart, as devices do when
   they reconnect. The in-process transport now ends a connection's streams
   when it closes, as QUIC does (`transport/tests/contract.rs`). About 8 s
   every run. A follower, across cuts of its link and restarts of its box,
   hears of every change stored there or gets a `gap`, and with no restart
   every change once (`feed/tests/cuts.rs`, 1 s). Not promised: a signal
   from another box made while the two cannot reach each other. The hourly
   resync finds it (feed.md, Following). A `gap` when a box link comes back
   would close that, at one sync a follower for each relink.
4. **Old beside new, in bytes** (built: `feed/tests/releases.rs`,
   `network/tests/releases.rs`): frames and records as v0.46 wrote them, kept
   in `releases/`, read by this tree and written back byte for byte, and the
   records taken by a keeper. `network-mixed-feed` does one pair in VMs; this
   is every message kind in milliseconds. Add a file at each release. Not yet:
   the other direction for kinds newer than the release.
5. **The relay's stand-in held to the Worker**: dropped. `local.mjs` runs
   `worker.js` itself and fakes only the platform, and `socket.test.mjs`
   already closes a box's socket under it. Checking the fake platform against
   Cloudflare's needs `workerd`.
6. **Junk at the decoders** (built: `network/tests/junk.rs`): feed frames,
   records and a keeper given them, DNS questions, packets, written addresses;
   2,000 cases each, random and near-valid bytes, 0.1 s. No panic found.
7. **A quiet fleet** (built: `converge.rs`, `a_quiet_fleet_sends_nothing`):
   two boxes that hold the same records send each other 0 bytes in a
   simulated day. Not counted: QUIC's own keepalives, followers, what goes to
   Cloudflare.

Not worth it: Jepsen or Maelstrom (nothing here claims consensus); Antithesis
or Shadow (cost, and (1) and (3) reach our code directly); a QUIC interop
runner (the QUIC is iroh's); a new Lean model of record carrying (the faults
were in the code, not the rule); a lint for wrappers that drop trait defaults
(`Gate` and `Carry` have one implementation each and no wrapper today).

Nothing to delete found. `converge.rs` overlaps some early-record cases in
`kept.rs`, which also assert bounds it does not, so they stay.

## 5. New libraries

None. (1) enables tokio's `test-util`, already in `Cargo.lock`.
