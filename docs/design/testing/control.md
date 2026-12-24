# Testing control, computers and CI runners

Covers `core/control`, `core/compute`, `core/ci` and `workers/budget`.

**Three biggest holes**

1. No test runs the controller, a box's agent and its service together with
   lost answers, restarts and replays. An order can be told done when it was
   not, and nothing notices.
2. A stop for a box away for more than a day was dropped, and the box started
   the computer again when it came back. No test held "a stop is not
   forgotten". Fixed here.
3. No test loads new saved state with old code, and only single fields are
   checked the other way. The saved state refuses unknown fields, so rolling
   the controller Worker back can leave it unable to read its own records.

**Built first:** simulators of the real controller, agent and box service on
`core/sim` (`core/control/sim`). The first, computers' orders, found five
faults and hole 2. The second, CI jobs, found that a box taken out panicked
the controller when it told its last stop. All are fixed in this change.

## 1. Promises

Wrong access first, then work done twice or lost.

| # | Promise | Written in |
|---|---------|------------|
| 1 | No private repository, secret, log, artifact or cache reaches a machine its owner does not control. | ci.md, Required proofs |
| 2 | One person's job or computer never reaches another's data, the box's services or the home network. | ci.md, Isolation; compute.md |
| 3 | A box takes an order only from the pinned controller, for itself, past the last sequence: never twice. | compute.md |
| 4 | A job's token opens only its own job, and nothing after it ends. A fork's pull request gets no secret. | ci.md |
| 5 | One event accepts at most one verified result. An old attempt cannot commit. An attempt whose effect is unknown is not run again. | control-plane-protocol.md |
| 6 | The controller never shows a computer stopped while its box runs it, or done when it was not, without saying something failed. | compute.md |
| 7 | A box is suspect after 300 s without a report and lost after 360 s. Reports are every 120 s. | control-plane-protocol.md |
| 8 | An order that starts or makes something waits 86,400 s for its box. One that stops, deletes, purges or restores waits for good. | compute.md |
| 9 | 100 members and 40 boxes use at most half of every free Cloudflare limit. | workers/budget |
| 10 | Never two running copies of a computer, never a start after a stop, and the only copy of a disk is never cleared. | compute.md, One copy |

## 2. Today

| Promise | What tests it | What nothing tests |
|---------|---------------|--------------------|
| 1, 4 | `ci/executor/tests` (`an_engine_plan_runs_only_the_assigned_job...`, `delivery_and_chunks_are_bound_to_the_assigned_subject...`, `event_text_holding_an_expression...`), ci-lean proofs, `private-ci-vm`, `public-ci-vm` | hostile bytes from a guest beyond the listed shapes |
| 2 | `a_disk_is_used_only_as_qcow2...`, `what_reaches_qemu_is_checked...`, `a_hosted_vm_reaches_only_public_addresses...`, `compute-egress`, `compute-boot` ("the computer's user can plant nothing root opens") | the guest agent, QMP and 9p/virtio surfaces under random input |
| 3 | `an_order_is_taken_only_from_the_pinned_controller...`, `compute-boot` ("each once"); now `orders.rs` | the service's socket loop in `main.rs` (the simulator copies it) |
| 5 | `attempts.rs` (`process_loss_never_reexecutes...`), `scheduling.rs` (`stale`, `lost_attempt`, `unknown_effect`), Lean `stale_cannot_commit`; now `jobs.rs` | the real CI executor in that simulation |
| 6 | box and controller tests, each alone; now `orders.rs` | game servers' orders |
| 7 | `scheduling.rs` lifecycle tests with chosen times | late or reordered reports at random |
| 8 | `games.rs` (revocation), `compute.rs` (`only_orders_that_take_nothing_away_run_out`), `orders.rs` with boxes away for days | |
| 9 | `budget.test.mjs` | the figures are estimates, not measured from the code |
| 10 | `orders.rs` (lost answers, reboots, boxes away for days), compute box `contract.rs` | a clock that jumps on the box alone; a move to another box, which is not built |

Faults found before, and why no test caught them:

| Fault | Should have been | Why it was not |
|-------|------------------|----------------|
| Probes awaited between reading and saving state lost a box's report and reused a reply number (fixed 2026-12-09) | a test that interleaves requests | the glue is wasm only; no test runs it |
| A box away kept the alarm at 30 s and used up the day's quota (2026-12-09) | a week of a fleet with one box gone, counting alarms | tests call one step and check state, not cost over time |
| After a controller restart the other boxes looked lost, and every deploy moved git | restart in a simulation | no test restarted the controller with boxes connected |
| Plans refused as changed pins after a release (2026-12-08) | old box against new controller | no mixed-version test |
| App admin orders stood 60 s where the limit was 30 and all were refused | a contract test between app and controller | each side had its own constant |
| A computer left stopped after one restore try (2026-12-13) | restart with the network late | the test started things in the right order |

New, found by the simulator. All five passed the existing tests:

| Fault | Seed |
|-------|------|
| A stop arriving while the box still starts the computer was refused "busy", then judged done: it kept running, shown stopped | 18 |
| "stop" judged done while the box still wanted the computer running | 18 |
| "restore" judged done after a failed delete | 57 |
| A successful start ignored when a rebuild or resize was queued behind it: running, shown stopped | 386 |
| A later rebuild or resize erased a failed start, stop or delete's message | 335 |

In all five, an answer that never came, or a later one, was read as a fact
about an earlier order: one of this week's causes.

The second simulator's fault: a box taken out (removed, banned or retired)
reports its last stop; the controller drops the box's record and then reads it
again, and panics (`engine.rs`, `report`). Every later report does the same,
so the stop is never recorded. It needs a release on record, which every
deployment has and the test that covered departing boxes
(`departed_box_gets_stops...`) did not. Held now by
`a_departed_boxs_stop_acknowledgement_is_taken`.

Making a stop wait for good brought three more, found by the simulator once
its boxes could be away for days: an earlier order's late success cleared
what a later one's running out had said; a start that ran out after its
create said nothing; and an order the service had taken, offered again after
it expired, was answered "expired", which reads as never done.

## 3. How others test this

- **AWS** writes TLA+ models of protocols before changing them and found
  replication and recovery bugs that review missed
  ([paper](https://6826.csail.mit.edu/2019/papers/formal-methods-amazon.pdf)).
  S3's ShardStore checks the real code against a small model with property
  tests and stopped 16 issues
  ([paper](https://jamesbornholt.com/papers/shardstore-sosp21.pdf)).
- **FoundationDB** runs the real code in a seeded simulator with faults
  ([paper](https://www.foundationdb.org/files/fdb-paper.pdf)). `core/sim`
  follows this.
- **Kubernetes controllers**: injecting restarts and stale reads found 46
  bugs in 10 controllers
  ([Sieve](https://www.usenix.org/conference/osdi22/presentation/sun));
  driving them through random desired states found 56 in 11
  ([Acto](https://cs.cornell.edu/~legunsen/pubs/GuETAlActoSOSP23.pdf)).
- **Nomad** tests its scheduler with a harness that feeds it state and checks
  the plan it makes
  ([testing.go](https://raw.githubusercontent.com/hashicorp/nomad/main/scheduler/tests/testing.go)),
  and documents what happens to a client that
  [disconnects](https://developer.hashicorp.com/nomad/docs/job-specification/disconnect).
- **Fly.io** had duplicate machine IDs
  ([postmortem](https://fly.io/infra-log/duplicate-machine-ids/)). I found no
  published description of their orchestrator's tests.
- **Temporal** replays recorded histories against new code to catch version
  breaks ([testing](https://docs.temporal.io/develop/go/best-practices/testing-suite),
  [versioning](https://docs.temporal.io/develop/go/workflows/versioning)).
- **GitHub's runners** have taken a second job when told to take one
  ([#510](https://github.com/actions/runner/issues/510)) and two have taken
  one job ([#3010](https://github.com/actions/runner/issues/3010)).
- **Firecracker** tests its jailer from outside
  ([test_jail.py](https://raw.githubusercontent.com/firecracker-microvm/firecracker/main/tests/integration_tests/security/test_jail.py))
  and proves its rate limiter with Kani, which found 5 bugs and a guest
  crash ([post](https://model-checking.github.io/kani-verifier-blog/2023/08/31/using-kani-to-validate-security-boundaries-in-aws-firecracker.html)).
- **Device fuzzing** of QEMU found 61 bugs
  ([Morphuzz](https://www.usenix.org/system/files/sec22-bulekov.pdf)). That is
  QEMU's code, not ours.
- **Leases and fencing**: a lease alone is not enough when clocks or pauses
  are bad; the receiver must refuse old holders
  ([Gray and Cheriton](https://pages.cs.wisc.edu/~remzi/Classes/739/Fall2015/Papers/leases89.pdf),
  [Kleppmann](https://martin.kleppmann.com/2016/02/08/how-to-do-distributed-locking.html),
  [Jepsen on etcd locks](https://jepsen.io/analyses/etcd-3.4.3)).

## 4. What to build, best first

| # | What | Would have caught | Cost | Runs |
|---|------|-------------------|------|------|
| 1 | Simulator of computers' orders (**built**) | the first five, hole 2 | done | queue, under 2 s; more seeds on demand (`SIM_RUNS`) |
| 2 | Simulator of scheduler, agent v2 and a fake runner (**built**): no attempt started twice, an accepted result stays, capacity held, everything ends and the alarm rests once faults stop | the panic above | done | queue, about 10 s |
| 3 | Saved state and messages from the last release, kept as files: new code must read old, and old must read new or the change says so (**the computers' and the box's state from v0.46 are in**; refresh them at each release, and add the engine's state and messages) | hole 3, changed pins | the rest: 3 h | queue, under 1 s |
| 4 | Alarm and row counts from the simulator over a week of fleet time, held to budget figures | the 30 s alarm | half a day after 2 | queue |
| 5 | Property tests (proptest, already used) on the parsers of what boxes and guests send | crashes, over-long input | half a day | queue |
| 6 | Mutation testing of `order.rs`, `scheduler.rs`, `compute.rs` | tests that pass with the code wrong | tool needed, see 5 | on demand |
| 7 | Move logic out of `glue.rs` so it runs natively | the lost report | 1 day | queue |

Not worth it now: fuzzing QEMU's devices (not our code, and QEMU is fuzzed
upstream); a TLA+ model of the order protocol (the simulator runs the real
code; write one before a protocol change); more VM tests for logic that the
simulator reaches in milliseconds.

Delete nothing yet. The single-step controller tests overlap the simulator,
but they name their case and the rule is never to weaken a test.

## 5. New libraries

None needed for 1 to 5 and 7. For 6, `cargo-mutants` (MIT, a developer tool
not linked into anything) would be David's decision; writing our own is not
worth it.
