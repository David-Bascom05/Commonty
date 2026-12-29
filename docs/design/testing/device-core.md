# Testing the app's own core

`app/core`, `app/device`, `app/tauri`'s shell, `app/isolation`, `app/agent`,
`app/web`'s kit and `app.js`. Written 2026-12-23.

The three biggest holes:

1. No test ran the real commands behind the window: the walk answers from
   a made-up account (`walk.rs`). Built first: the door test, which runs
   them on a locked app.
2. The app is started on Android by no check of a change. Android is
   linted, its emulator walk (`android-vm`) runs only when started by hand
   (`vm.yml`), and a new phone after every device is lost is tried once a day
   (`android-lost.yml`).
3. Little feeds the edges random input or order. Built: the agent's socket,
   and the text others wrote that the page draws (`kit/markdown.js`).

## 1. Promises

Data, access and keys first.

| # | The app never ... | Written in |
|---|---|---|
| 1 | answers anything private, or acts for the account, while locked | accounts.md, Signing in; agent.md, Must hold |
| 2 | runs code or loads pages not its own; the window talks only to the app and the boxes' relay | app.md, Must hold |
| 3 | lets the window call anything but the commands of `core::commands::COMMANDS` | app.md, Must hold |
| 4 | stays unlocked after it closes, the computer or phone locks, or 30 minutes idle (a phone off screen: 30 minutes at most) | accounts.md; app.md |
| 5 | lets a program in a terminal reach an account action, or anything while locked | agent.md, Must hold |
| 6 | loses a save made while locked | app/NOTES.md, Saving while locked |
| 7 | takes a service's silence as an answer (an account it knew stays known) | `4a67abf`; app.md |
| 8 | leaves a service of the app unheard when the device does something (unlock, lock, boxes) | `device/src/hooks.rs` |
| 9 | is slow to start: **no number is written anywhere** | nowhere |

## 2. Today

| # | Tested by | Not tested |
|---|---|---|
| 1 | device's lock tests (`e2e_close`, pending-lock tests); **door test** (the command layer, `commands.rs`) | |
| 2 | `core::audit` (15 tests), `smoke::tests::the_configuration_and_pages_built_in_pass_the_audit`, `--frame-test`, `--smoke` | a page trying to break out, beyond mail's frame |
| 3 | `the_window_is_granted_exactly_the_commands_app_core_names`, `the_frame_allows_every_command_and_no_other`; **door test** | arguments: that what a page sends is what a command takes (the door test covers names and shapes of its rows, not the pages' own values) |
| 4 | `core::lock` tests, `contract.rs` | the wiring: `lib.rs`'s window events and Android's once-a-second loop have no test; `oslock.rs` has one |
| 5 | Lean `Agent/Edge.lean`, `Authorization.lean`; `app/agent` tests, `fuzz.rs` among them; `--agent-test` | |
| 6 | device's `e2e` tests | a crash between taking an item and removing it (NOTES says it saves twice) |
| 7 | `e2e_unlock.rs` | every other service that can be silent |
| 8 | `services_are_called_once_each_in_the_order_registered`, `tests/hooks.rs` | |
| 9 | walk's paint limits; `--smoke`'s 60 s, which also says the time to the page's first call | a number to hold it to |

The walk (`walk.rs`, 2,400 lines and a file a service; 25 to 40 minutes) is
the only test of the screens. It is a test of the page against a second
implementation of the app. Where the two differ, it passes and the app fails.

### This week's and earlier faults

| Fault | Which test should have caught it, and why it did not |
|---|---|
| `guests` not among the commands Tauri allows (`754e413`) | the walk answers itself; a contract test came after |
| Games' command missing from the isolation frame | only the walk saw it; a unit test holds it now |
| Tauri's fetch of a large answer (8 KB, Android) missing there | only the phone's walk sees it; a unit test holds the name now |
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
| 1 | **Door test**: every call, locked, real everything | promise 1 and 3; this week's `754e413` | done; 10 s, before the walk | built |
| 2 | **Services hear everything**: each `hooks::Service` call has a sender, a fan-out and reaches a recording service; each crate that implements it is registered | promise 8; the dropped-calls shape | an hour; under 1 s | built |
| 3 | **Agent socket under random bytes and requests**, seeded, on the real server with a counting backend: no crash, nothing run unasked or while locked | promise 5 | half a day; seconds | built |
| 4 | **Lock against what is under way**: a lock wins over an unlock, no service keeps anything after it, no command answers during or across it | promise 4 | under 1 s | built |
| 5 | **`--smoke` on Windows and the Macs** in `platforms` | an app that starts nowhere but Linux | a minute a system | built, not yet run there |
| 6 | **The page's own logic under node**: `settle`, `settingsWrite`/`readStatus` and the markdown drawing, on stand-ins (`tests/web`) | the settings and status races the walk finds in minutes; content left up on a lock | under 2 s; no library | built, the changed-screen rule too |
| 7 | **A start-up number**: `--smoke` says the milliseconds from the start to the page's first call; to hold it to a number, count work (files read, commands called), not time | promise 9 | said now; the limit after David gives the number | question |
| 8 | **The door test on Windows and the Macs** in `platforms`: the real app in a hosted runner's desktop, its data in a temporary folder | a gate that differs by system | a minute a system | built, not yet run there |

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
made for the run with one marked file and no network. Every call, before any
unlock of the page and again after a lock. A locked app must refuse with
`locked` every command not in `WHILE_LOCKED` (`app/core`), never carry the
mark, and answer each. The app checks that list once, in front of all
commands (`gated`, `lib.rs`), so a new command is refused while locked until
it is added: unlock, sign in or recover, and what the lock screen shows.
Unit tests hold the test's table complete: every command, every typed
action, every action a page names.

Shown to fail: with the check in `gated` taken out it names the calls that
answer, and with `754e413`'s missing permission put back, every `guests` call.

What it cannot see: a command of `WHILE_LOCKED` that answers more with data
the run does not make.

A lock while a call runs: every other command answers through
`Device::in_one_sitting`, which says `locked` if the sitting it was asked in
is over (tested in `sitting.rs`), and a test holds every command to it.
The door test also holds a lock under way (a service of its own that does
not finish forgetting) and makes one call of each command in it: each is
refused, and none waits for the lock.
