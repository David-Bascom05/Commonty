# Handoff: Monty W6 (Mail, Calendar, Contacts for Monty)

## What this is for
Workstream W6 of `docs/design/monty.md` (Build plan): Mail's side of Monty's registration, i.e. what Mail publishes (places, routines, actions, screen state, an index of the member's mail). Mail details: `docs/design/monty-mail.md`. David's decisions that apply: Mail's index is ON by default (titles and a one-line description, never bodies); `mail.send` is risky and never allowed by a wildcard rule; a turn holding any mail text (subject, sender) is tainted and asks before any change or risky action; Calendar and Contacts publish when those services exist.

## Branches and PRs (landing order)
| PR | Branch | Head | Base | State |
| --- | --- | --- | --- | --- |
| 375 | `monty-w6` | `7be941cb` | main | merged (stand-in types; later replaced) |
| 420 | `monty-w6-2` | `efd69e1c` | `monty-w2` | closed, content carried by `monty-all` (Mail on the real `commonty-monty-api`, contract kit passing) |
| 422 | `monty-w6-3` | `475721ce` | `monty-w6-2` | closed, held for `monty-all` (fixture, cases, marks, tests below) |

`monty-w6-3` stacks 420 and merges W3's and W1's branches; its own additions are the last four commits.

## Done and tested
`cargo test -p commonty-mail` and `cargo test -p commonty-app-core` passed on `monty-w6-3`: manifest validates; W2's contract kit passes; subject/sender are foreign by schema; tainted turns ask; `mail.send` is risky and no wildcard allows it; index holds no bodies or spam; state caps. Also on `monty-w6-3`: `core/mail/seal/tests/monty_core.rs` (a decision over Mail's registry with an injected subject, W1's action gate agrees with Mail's rules, both routines run to an end) and `app/core/tests/monty_marks.rs` (every manifest control is `data-monty` marked in `app/web/screens/mail/mail.js`, and nothing else is). Those two test files and their dev-dependency edges are NOT on main as far as I could see: check `monty-w6-3` and re-add if `monty-all` dropped them. 72 Mail evaluation cases: `core/mail/seal/tests/monty/mail.jsonl`, fixture `tests/monty/fixtures/mail@v1.json`; W3's `monty-score check` accepts them and the oracle scores them 100%.
Not tested: gitleaks (not installed in the cloud VM; run it); no Nix build; `Cargo.nix` dependency edges were hand-edited (regenerate with `nix run .#cargo-nix`).

## Unfinished
Nothing half-written. Next steps: (1) W1 wires the shell registry (`Registry::default()` in `app/tauri/src/monty.rs`) from the manifests and reads `MailApp::state` in `monty.state()`; (2) move the 72 cases into `tests/monty/eval/` when a real model line is recorded (with W3's word-overlap `floor` decider they lower the recorded line, and a line is never lowered); (3) Calendar and Contacts manifests when those services exist.

## Traps
- W2's rules: state field names look like `mail.open-subject`; item ids are `mail:<id>`; text parameters are capped at 4096 (the `mail.send` body is 4000).
- Field origin comes from the schema, not the screen; keep sender and subject `Foreign`.
- Fine-print: PR bodies get a footer added by the environment; remove it by hand.

## Waits for David or a second look
Mark read/spam and label cannot be Monty actions until agent.md has requests for them; adding them widens the agent edge's allow-list (`app/agent/src/proto.rs`, `Service`, app side), which AGENTS.md says goes to David first.
