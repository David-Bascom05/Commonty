# Testing accounts and keys

Covers `core/accounts`, `app/authn`, `app/keystore`, the sign-in parts of
`app/device`, `workers/unlock` and the users Worker. The two disasters are
wrong access and locked-out people.

The holes and section 2 are as found on 2026-12-23; section 4 says what has
been built since.

Three biggest holes:

1. Few tests check the promises across many steps. Most walk one path their
   author thought of.
2. The device (what a person runs) is tested on few paths while the users
   service is away, late or failing.
3. The proofs cover `core/accounts/core` only. The users Worker, the client,
   key sets and the key stores have none.

Built first: the world test (section 4, item 1).

## 1. Promises

Data loss, wrong access and lost keys first. "accounts.md" is
docs/design/accounts.md.

| # | Promise | Written in |
|---|---|---|
| P1 | A live account's recovery key always lets its owner back in. | accounts.md, Losing things |
| P2 | A removed device or a replaced recovery key never works again. | accounts.md, Signing in |
| P3 | A removed member is refused everywhere; boxes and storage serve members only; guests get no storage. | accounts.md; storage.md, Removing a member; games.md, Guests |
| P4 | A device removed by one person, or asked against, cannot widen access while the removal waits 7 days. | accounts.md, Who may do what |
| P5 | No server (users Worker, boxes, Cloudflare) can forge, reorder or cut back the log without devices refusing it. A device decides on a log at most 1 day old. | accounts.md, Names (copies) |
| P6 | A removed device never shows Home once the users service says so. | app.md; app/device `unlock_now` |
| P7 | A service that does not answer changes nothing: nothing disappears, nothing is removed. | app.md, How it works |
| P8 | Password guesses: 5, then locked 1 hour, doubling to 1 week. PIN guesses are limited by the key store. | accounts.md, Signing in |
| P9 | A closed account can be restored for 90 days; then it is erased. | accounts.md, Closing an account |
| P10 | A name hold lasts 30 minutes; a join request 15 minutes; both are used once. | accounts.md, Names |
| P11 | An organisation never loses its last owner; with no active owner for 365 days it passes on. | core/accounts/NOTES.md, Succession |
| P12 | Limited keys for programs allow only what they were given. | limited-keys.md |

## 2. Today

The rules are well tested one step at a time. What is thin is the joints.

| Promise | What tests it | To add |
|---|---|---|
| P1, P2 | core `tests/signin.rs` (`a_revoke_always_succeeds`, `keys_speak_for_one_account_and_removed_ones_never`); `e2e_recovery.rs`; Lean | Over the Worker, restarted, across many accounts |
| P3 | worker `tests/service.rs` (`a_removed_member_signs_nothing...`, `the_removed_table...`, `the_roots_table...`); keys `tests/keys.rs`; storage net tests | Every table after every kind of sign-up |
| P4 | core `signin.rs` (`the_permission_table`, removal waits); service.rs hold tests; Lean | The app's own path |
| P5 | client `tests/users_log.rs` (shorter log, fork, restart) | A Worker and boxes serving different copies, as one sequence |
| P6, P7 | `e2e.rs`, `e2e_unlock.rs` | Other reads running beside an unlock; a failing service during each step |
| P8 | service.rs `passwords_go_through_opaque...`; worker `contract.rs`; core `no_guess_while_locked` | Across a Worker restart; the key stores' PIN limits |
| P9 | service.rs close tests; `e2e_close.rs` | |
| P10 | core `signin.rs` hold tests; `the_mailbox_is_write_once_and_forgets` | |
| P11 | core `org.rs`, `access.rs` | Succession through the Worker and the app |
| P12 | `core/accounts/limited/tests` | Not looked at |

Run by nothing or only in part: `commonty-android-walk`
(tests/default.nix) is in no workflow I found; `tests/test-account/live.sh`
is only shellchecked; `glue.rs` (the Durable Object itself) is only compiled;
`app/keystore/android.rs` and `app/authn` `android.rs`, `windows.rs` have no
tests; the TPM and keyring tests skip silently outside `test-session.sh`.

Proofs (proofs/code, extracted from the real Rust): names, the log's rules,
sign-in rules, holds, guesses, organisations, usage, content keys' epochs,
part of access. Model only, so nothing ties them to the code: policy and
admission (bans), key sets, guests, key wrapping, visibility. None: the users
Worker, the client, `keys`, `app/*`, `workers/unlock`.
`proofs/code/check-source.py` compares file hashes, so it shows the Lean is
not older than the source, not that it was regenerated rightly.

What a test here has to do, so that it does not step around the thing tested:

- read what the Worker serves after every kind of step, not only its answer;
- run the Worker as Cloudflare runs it: started from storage at any time;
- unlock and act with the users service away, late and failing, not only up;
- let the app's own background work run, rather than calling sync by hand or
  handing the app an account;
- assert what an ended account or device leaves behind;
- build every target and package that ships.

## 3. Prior art

- Tailscale tailnet lock: a text language that draws forked chains, scenario
  tests that sync diverged nodes, fuzzed decoders
  ([tka](https://github.com/tailscale/tailscale/tree/main/tka)). Their
  published fault of this kind was in the integration (nodes with no state
  directory skipped checks, TS-2025-008,
  [bulletins](https://tailscale.com/security-bulletins)), not the chain.
- Keybase: a corpus of deliberately broken chains every client must refuse
  ([vectors](https://github.com/keybase/keybase-test-vectors)). The
  [NCC audit](https://keybase.io/docs-assets/blog/NCC_Group_Keybase_KB2018_Public_Report_2019-02-27_v1.3.pdf)
  still found server influence over which links a client skipped.
- AWS Cedar: a Lean model with proofs, plus differential random testing of the
  Rust against it. Proofs found 4 bugs, testing 21
  ([paper](https://arxiv.org/html/2407.01688v1)). The testing is what tied
  model to code.
- S3 ShardStore: small reference models, property tests with crashes; found 16
  issues; one miss because a test cache was so large the miss path never ran
  ([paper](https://jamesbornholt.com/papers/shardstore-sosp21.pdf)). Hence
  the world test fails if a kind of step is never accepted.
- Matrix: [complement-crypto](https://github.com/matrix-org/complement-crypto)
  drives real clients against real servers with network faults and kills.
  The [Megolm attacks](https://nebuchadnezzar-megolm.github.io/) were protocol
  faults (unauthenticated membership) that functional tests passed over.
- Signal: ProVerif, Tamarin, libFuzzer and cross-version tests in
  [libsignal](https://github.com/signalapp/libsignal). Models paid off for new
  cryptographic protocols.
- MLS: [shared test vectors and an interop runner](https://github.com/mlswg/mls-implementations);
  [TreeSync](https://www.usenix.net/system/files/usenixsecurity23-wallez.pdf)
  found faults by proof and by interop.
- WebAuthn: CTAP's `hmac-secret` gives a different secret with and without
  user verification
  ([CTAP 2.1](https://fidoalliance.org/specs/fido-v2.1-ps-20210615/fido-client-to-authenticator-protocol-v2.1-ps-errata-20220621.html)),
  so enrolling and unlocking must ask the same way, and only real keys show
  what platforms do.

## 4. What to build

Ranked by faults caught per hour of work and per second of test time.

Built: items 1, 2 and 4. In part: item 3 (organisations, the join mailbox and
recovery are in the world test; adding a device by box is covered only by
`e2e_adding`), item 5 (kept logs are replayed with today's rules, not today's
log with the last release's), item 6 (`decoders.rs`, `server_bytes.rs`; the
unlock Worker has none) and item 7 (key sets are checked only as the world
test sees them). Not built: item 8.

| # | What | Catches | Cost | Runs |
|---|---|---|---|---|
| 1 | **World test** (built: `core/accounts/client/tests/world.rs`): seeded random sequences over the Worker's logic, cold starts and lost answers, the app's client; promises P1 to P4 checked after each step | Tables naming the wrong accounts; lost writes; a removal with no effect | built | every queue run, ~20 s; more on demand |
| 2 | **Device under a failing service**: the real `Device` with the service away, late, cut off or answering 5xx, and other reads racing; P6, P7 | Races between an unlock and other reads; answers read wrongly when the service fails | 1-2 days | every queue run, < 30 s |
| 3 | World test grows: add-device by mailbox and by box, passwords and their lock across restarts, email holds, organisations and succession, key sets | P8, P10, P11 joints | 1 day each | with 1 |
| 4 | A lying Worker in the world: forks, cuts back, reorders, withholds, while boxes serve copies | P5 | 1 day | with 1 |
| 5 | Old logs and old clients: keep a log written by each release and replay it with today's rules; replay today's with the last release's | Mixed versions; a rule change that orphans accounts (P1) | 1 day | every queue run, seconds |
| 6 | Random bytes into every decoder (records, mailbox, join codes) with proptest: refused, never a panic | Crashes from a hostile server | half a day | every queue run, seconds |
| 7 | Property tests of policy, admission and key sets against their Lean models' statements | Bans and key epochs drifting from the model | 2 days | every queue run |
| 8 | Real security keys and passkeys, by hand, per release: a short list (UV on and off, USB, phone) | Platform PRF differences | an hour a release | by hand |

On demand, not in the queue: mutation testing. Faults planted by hand in the
rules and the Worker check that the world test fails when the code is wrong.

Not worth it now: Tamarin or ProVerif (OPAQUE and MLS are libraries; our own
protocol is a signed log the Lean proofs already reason about); TLA+ (the
Worker takes one request at a time); a browser's virtual authenticator (no
passkey step runs in a web page); proving the Worker's glue.

To delete: nothing. The suite is fast (runtime is seconds; compiling is the
cost), and none of it is wholly covered by the world test.

The world test's limit: it mirrors `glue.rs`'s loading by hand, so a fault in
the glue itself is not seen.

## 5. New libraries

None needed for items 1 to 7. Mutation testing was run with cargo-mutants as
a tool, outside the repository. For David, if wanted later:

| Library | Licence | Crate size | Why not our own |
|---|---|---|---|
| cargo-mutants (a tool, not linked) | MIT | 245 kB | Rewriting Rust source to plant faults is a project in itself |
| libfuzzer-sys with cargo-fuzz | MIT or Apache-2.0, and NCSA | 130 kB + 43 kB | Coverage guidance; only worth it if item 6 proves too shallow |
