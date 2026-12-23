# Testing the app's own core

`app/core`, `app/device`, `app/tauri`'s shell, `app/isolation`, `app/agent`,
`app/web`'s kit and `app.js`. Written 2026-12-23.

The three biggest holes:

1. No test ran the real commands behind the window. The walk answers from a
   made-up account (`walk.rs`), so what a locked app answers was checked
   nowhere. Built first (the door test); it found four commands wrong.
2. The app is never started on Windows, the Macs or Android by any check.
   `--smoke` says it is for every system; only Linux runs it. Android is
   linted, and its emulator walk (`android-vm`) runs in no workflow.
3. Nothing feeds the edges random input or random order: the agent's socket,
   and lock against unlock. Both have Lean models or unit tests of chosen
   cases, not of the Rust under arbitrary ones.

## 1. Promises

Data, access and keys first.

| # | The app never ... | Written in |
|---|---|---|
| 1 | answers anything private, or acts for the account, while locked | accounts.md, Signing in; agent.md, Must hold |
| 2 | runs code or loads pages not its own; the window talks only to the app and the boxes' relay | app.md, Must hold |
| 3 | lets the window call anything but the 31 commands of `core::commands::COMMANDS` | app.md, Must hold |
| 4 | stays unlocked after it closes, the computer or phone locks, or 30 minutes idle (a phone off screen: 30 minutes at most) | accounts.md; app.md |
| 5 | lets a program in a terminal reach an account action, or anything while locked | agent.md, Must hold |
| 6 | loses a save made while locked | app/NOTES.md, Saving while locked |
| 7 | takes a service's silence as an answer (an account it knew stays known) | `4a67abf`; app.md |
| 8 | leaves a service of the app unheard when the device does something (unlock, lock, boxes) | `device/src/hooks.rs` |
| 9 | is slow to start: **no number is written anywhere** | nowhere |

## 2. Today

| # | Tested by | Not tested |
|---|---|---|
| 1 | device's lock tests (`e2e_close`, pending-lock tests); **door test (new)** | before this: the command layer (`commands.rs`), where the four faults were |
| 2 | `core::audit` (15 tests), `smoke::tests::the_configuration_and_pages_built_in_pass_the_audit`, `--frame-test`, `--smoke` | a page trying to break out, beyond mail's frame |
| 3 | `the_window_is_granted_exactly_the_commands_app_core_names`, `the_frame_allows_every_command_and_no_other`; **door test** | arguments: that what a page sends is what a command takes (the door test covers names and shapes of its rows, not the pages' own values) |
| 4 | `core::lock` tests, `contract.rs` | the wiring: `lib.rs`'s window events and Android's once-a-second loop have no test; `oslock.rs` has one |
| 5 | Lean `Agent/Edge.lean`, `Authorization.lean`; `app/agent` tests; `--agent-test` | the Rust against bytes nobody chose |
| 6 | device's `e2e` tests | a crash between taking an item and removing it (NOTES says it saves twice) |
| 7 | `e2e_unlock.rs` | every other service that can be silent |
| 8 | `services_are_called_once_each_in_the_order_registered` | that each of the trait's 10 calls has a sender and reaches every service; all 10 default to nothing |
| 9 | walk's paint limits; `--smoke`'s 60 s | start-up itself |

The walk (`walk.rs`, 2,400 lines and a file a service; 25 to 40 minutes) is
the only test of the screens. It is a test of the page against a second
implementation of the app. Where the two differ, it passes and the app fails.

### This week's and earlier faults

| Fault | Which test should have caught it, and why it did not |
|---|---|
| A locked app answered `network`, `games`, `guests` and opened file dialogs (found by the door test) | none existed; the walk never runs `commands.rs` |
| `guests` not among the commands Tauri allows (`754e413`) | the walk answers itself; a contract test came after |
| Games' command missing from the isolation frame | only the walk saw it; a unit test holds it now |
| `main` did not build for Android (`ad18da5`); dead code there (`5201287`) | CI built only three crates for Android; it builds the app now |
| An unanswered unlock emptied the account: Mail, Photos, Settings' tabs gone (`4a67abf`) | unlock tests had a users service that always answered |
| A trait's default answers dropped 18 calls (storage) | the same shape is `hooks::Service` here: promise 8 |
| Walk limits failing on the runner, not the app (`55ee6c9`, `1175bfa`, `d2104c6`, `4cfbb12`) | wall-clock limits; counts and CPU time replaced some |
| The walk failed 12 of 14 failed pull request runs, 2026-12-18 to 20 (ci.md) | |

## 3. Prior art

- Tauri has a mock runtime that calls commands with no webview
  ([docs](https://docs.rs/tauri/latest/tauri/test/index.html), marked
  unstable). Our commands name the real runtime (`AppHandle`), in four
  crates, so it cannot run them without changing all of them.
- Tauri itself tests permissions by example and by snapshot
  ([authority.rs](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/src/ipc/authority.rs),
  [tests/acl](https://github.com/tauri-apps/tauri/tree/dev/crates/tests/acl)).
  Its worst bug here: any iframe could call commands, isolation pattern or
  not ([CVE-2024-35222](https://github.com/tauri-apps/tauri/security/advisories/GHSA-57fm-592m-34r7)).
- Electron tests its bridge with the sandbox on and off, for prototype
  pollution and leaks across reloads
  ([spec](https://github.com/electron/electron/blob/main/spec/api-context-bridge.spec.ts)).
- OpenSSH fuzzes its real agent's message handler with keys loaded and state
  reset each input
  ([harness](https://github.com/openssh/openssh-portable/blob/master/regress/misc/fuzz-harness/agent_fuzz_helper.c)).
  Qualys' own fuzzer of its library loading turned one agent bug into six
  further routes ([CVE-2023-38408](https://www.qualys.com/2023/07/19/cve-2023-38408/rce-openssh-forwarded-ssh-agent.txt)).
- VS Code fails the build on layering breaks
  ([checker](https://github.com/microsoft/vscode/blob/main/build/checker/layersChecker.ts)),
  fails tests that leave things undisposed, and requires smoke tests to wait
  on conditions, never time
  ([rules](https://github.com/microsoft/vscode/blob/main/test/smoke/README.md)).
  Start-up is measured apart, on dedicated old machines
  ([wiki](https://github.com/microsoft/vscode/wiki/%5BDEV%5D-Perf-Tools-for-VS-Code-Development)).
- Signal Desktop runs the real app against a mock server in 8 shards with a
  15-minute limit
  ([CI](https://github.com/signalapp/Signal-Desktop/blob/main/.github/workflows/ci.yml)).
- Android asks for mostly small tests, end to end only after merge
  ([strategy](https://developer.android.com/training/testing/fundamentals/strategies)),
  and start-up measured on real phones
  ([Macrobenchmark](https://developer.android.com/topic/performance/benchmarking/macrobenchmark-overview)).
- Fuchsia takes a flaky test out of the commit queue first, then fixes it
  ([policy](https://fuchsia.googlesource.com/fuchsia/+/HEAD/docs/development/testing/test_flake_policy.md)).
  Our rule (never remove a test) is stricter; keep ours.
- Lock screens: random-input fuzzing found one bypass in 18 days on two
  phones ([paper](https://koreascience.or.kr/article/JAKO202425043220826.page)).
  Nothing found on model checking or Jepsen for an app's lock.
- Nothing public on how 1Password or Obsidian test their shells beyond
  outside audits.

## 4. What to build

Ranked by faults caught for the work and the seconds.

| Rank | What | Catches | Cost; runs | State |
|---|---|---|---|---|
| 1 | **Door test**: every call, locked, real everything | promise 1 and 3; this week's `754e413`; the four found | done; 10 s, before the walk | built |
| 2 | **Services hear everything**: each `hooks::Service` call has a sender, a fan-out and reaches a recording service; each crate that implements it is registered | promise 8; the dropped-calls shape | an hour; under 1 s | next |
| 3 | **Agent socket under random bytes and requests**, seeded, on the real server with a counting backend: no crash, nothing run unasked or while locked | promise 5 | half a day; seconds | next |
| 4 | **Lock against unlock in every order**, seeded: a lock always wins, idle and clock rules hold | promise 4 | an hour; under 1 s | next |
| 5 | **`--smoke` on Windows and the Macs** in `platforms` | an app that starts nowhere but Linux; files left out of a package | an hour, needs a queue run to prove; a minute a system | David or the coordinator |
| 6 | **The page's own logic under node**: move `settle`, `settingsWrite`/`readStatus` and the changed-screen rules out of the DOM code and test them as functions | the settings and status races the walk finds in minutes | a day; under 1 s; no library | later |
| 7 | **A start-up number**: count work before first paint (files read, commands called), not milliseconds | promise 9 | half a day, after David gives the number | question |
| 8 | **Commands generic over the runtime**, so they run on Tauri's mock runtime in `cargo test` on every system, without a display | the door test on Windows and Mac | two days across four crates | later, when those crates are quiet |

What should leave the walk, as these land: nothing is deleted yet. The walk's
lock, unlock and Developer-settings refusals are covered by the door and agent
tests once rank 3 is in; its `netSlow` steps and layout checks have no other
home and stay. The walk gets shorter mostly through rank 6.

Not worth it: screenshot comparison (three window engines, every change a new
picture, no fault this week was one of looks); WebDriver end to end (slower
than the walk, not on Mac); TLA+ for the lock (the Lean models and rank 4
cover it); fuzzing the typed commands with random JSON (serde refuses it, the
door test holds the lock).

Mutation testing would tell whether these tests fail when the code is wrong.
By hand it did here (see the door test below). As a tool it is section 5.

## 5. New libraries

None needed for ranks 1 to 7. For David, later: `cargo-mutants` (MIT, a build
tool run on demand, not linked into anything), because writing our own is a
project of its own.

## The door test

`commonty-app --door-test` (`app/tauri/src/doortest.rs`), under Xvfb: the
real page, isolation frame, permissions, commands and device, on an account
made for the run with one marked file and no network. 585 calls, before any
unlock of the page and again after a lock. A locked app must refuse each with
`locked`, never carry the mark, and answer each. What may answer, and what
may refuse for another reason, is listed in the file with why. Unit tests
hold the list complete: every command, every typed action, every action a
page names.

Shown to fail (2026-12-23): with the lock checks it added taken out of
`commands.rs`, `network`, `games` and mail's Attach fail; with `754e413`'s
missing permission put back, every `guests` call fails.

What it cannot see: a command whose real answer needs data the run does not
make (a box, a game server, a second member), and `admin` and admin box
actions, which ask the public users service before they reach the lock.

## Left for their owners

- `app/games` keeps the server list in memory past a lock: it has no `forget`
  in `hooks::Service`. The window is now refused; the memory stays.

## Open questions

- Should a locked window change this device's settings and apps? It can
  (`set_setting`, `apps` `set` and `order`); the pages only do so unlocked.
