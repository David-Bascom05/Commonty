# Control-plane completion acceptance ledger

This ledger tracks the complete December 6 specification while implementation is
in progress. It does not turn missing runtime paths into optional follow-ups.
The earlier public Git slice remains documented separately until replacement
paths and their verification are complete. No deployment is implied.

| Acceptance obligation | Runtime owner/path | Evidence required before completion |
| --- | --- | --- |
| Repository-only signed contracts, schema/features, dependency DAG, release withdrawal/paused rollouts | control contracts/admission + existing release verifier | forged/unknown/cyclic/withdrawn contract refusal; compatible mixed releases |
| Automatic per-box/replicated/singleton/job placement, two-home preference, degraded one-box operation, stable assignments | control scheduler | deterministic integrated placement and home-loss recovery |
| Demand scaling, five-minute downscale, no routine CI interruption | scheduler + trusted route metrics | sustained normal load, missing demand adapter, emergency-only interruption traces |
| CPU/memory/scratch/headroom and atomic named device/entitlement/credential reservations | core resources + scheduler | capacity/contention/retry/crash tests and extracted conservation proofs |
| Private CI only on the owner's own boxes (owner-signed permit, sent straight from the app); public CI per-account minutes; no plaintext owner directory/secrets | CI executor start permits + control quota | owner permit bound to box/epoch/number, controller permit public-only, sending from the app not built yet |
| Signed bounded messages, session challenge, exact replay, scoped inspection and per-box rate limits | control Worker/session adapter | adversarial ingress, restart/replay and reconnect-storm tests |
| Transactional normalized state/outbox, alarms/watchdog, migration and authenticated epoch recovery | control durable adapter | crash injection, repeated alarms, stale backup/fence refusal, source-current proofs |
| Local supervision and actual installed storage/Git/mail/CI adapters | agent + OS integration; CI executor root | real multi-box VM, not a fixture-only executor |
| Ready-only routes, failed endpoint bypass, safe request retries, per-box tunnels, Cloudflare-only management credentials | route/recipient adapter + service readiness | actual HTTP fallback, malicious readiness, partial response, credential scope tests |
| Individual loss/departure/revocation fallback with retained uncertain resources and incident grace | scheduler + fleet authority | asymmetric partitions, departure with no ACK, return after replacement |
| Controller outage preserves authorized service/computation/progress, fresh effects wait | agent + CI executor + receivers | long-running outage/reconnect and unknown-outcome holds |
| Destination-enforced scoped authenticated fence/idempotency, at-most-one accepted verified result | receiver/commit adapter + CI verifier | stale/forged/duplicate attempts and crash after commit-before-reply |
| Storage keep/repair rules and mail hold durable receipts unchanged | existing service APIs + control adapters | no plan-authorized deletion, actual durable mail ACK integration |
| Emergency pressure reason/lost-progress records, admission estimate correction, repeated-interruption alert | agent resources + scheduler + alerts | underestimation/emergency scenarios without normal-load preemption |
| Hosting budget, bounded history/overload, hibernation and quota-exhaustion outage behavior | Worker/session/quotas | documented measured budget and stress tests; no unlimited free-tier claim |
| Formal authority/resource/generation/fencing/result/outage/recovery/progress invariants | Control model + actual extracted core | regenerated exact source, all audits standard axioms only, runtime-to-theorem traceability |

Interface ownership: controller owns logical workload/attempt/assignment IDs,
reservations, result acceptance and recipient authorization; CI owns execution,
workflow interpretation, sandboxing, encrypted artifacts and durable local
progress; the control Worker's registry owns joining by code, sealed ownership records
and box lifecycle; admins and bans are read from the public names log. Shared types live in
`core/control/worker/src/protocol.rs`. CI's repository-defined service ID is 4.
