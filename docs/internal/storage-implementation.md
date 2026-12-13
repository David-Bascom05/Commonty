# Storage implementation and validation status

**Release blocked by the [hardware/resource audit](storage-hardware-audit.md).**
Earlier safety/proof/VM tests passed their scenarios, but did not cover the
resource and physical-reclamation defects found in the audit. Known blockers
are recorded in the requirement catalogue; it no longer passes release readiness.

The implementation follows [storage requirements](../design/storage.md) and
[repository CI](../design/repository-ci.md). This document separates implemented
mechanisms from validation evidence; a passing model or unit test does not certify
the operating-system boundary. The executable requirement inventory is
[requirements.json](../../.github/storage/requirements.json).

## Mechanisms

| Requirement | Implementation |
| --- | --- |
| Lose any one home | Owner-pinned physical homes; signed durable receipts bind exact encoded groups, catalogs and keys; admission verifies reconstructability after removing each home. Region diversity is preferred. |
| Bootstrap, then never downgrade | New accounts may operate with persistent best-effort status. Client and authority latches preserve established protection. Imported accounts without a trustworthy policy witness fail closed. Unsafe new writes remain pending. |
| Retain deleted and replaced versions | Immutable signed recovery catalogs reference existing encoded payloads; the authority captures versions before publication, and pin ledgers prevent deletion while any retained commitment needs them. |
| Ninety days without override | Durable retirement journals, post-commit challenges, independently signed time bounds, and pure elapsed-time/reclamation predicates. No owner, pressure or local-clock bypass exists. |
| Ordinary writer isolation | Separate retention UID and Unix RPC for storage, mail and Git. Registered store roots are inaccessible to those ordinary service UIDs. |
| Independent filesystem protection | Root-owned ZFS snapshots and holds; replacement requires exact content coverage or completed per-version retirement evidence. Snapshot age cannot authorize removal. The root custodian snapshots and verifies exact dependencies before signing a receipt; its independent inventory also gates protection upgrades. |
| Capacity | Atomic namespace grants and reserve admission exist. **Audit HW-03 found that expired canonical payloads remain allocated and lose user attribution; HW-04/05 found snapshot/accounting amplification.** Logical deletion does not promise immediate free space. |
| Emergency recovery | Read-only ciphertext inspection and credential-authorized plaintext reconstruction from surviving store copies, without account or coordination services. |
| Ongoing verification | Daily ciphertext checks and weekly generated home-loss reconstruction and rotating real-file plaintext samples. Empty/failed samples do not record success; overdue status persists. |
| Mail handoff | Boxes cannot release queued mail merely because two boxes acknowledged it. The unlocked device commits the complete personal recovery state before acknowledging queue handoff. Pending raw mail remains explicitly pending. |
| Shared data | Anonymous namespace recovery uses independent authorization, exact placement certificates, previous-reader continuity for key rotation, and personally archived MLS keys. Final admission requires the same home-loss and retention conditions. |
| CI and release | Extracted-core proofs, required-check inventory, sandboxed dependency closure, signed evidence, sticky failure history, exact artifact producer/consumer binding, and independent signing/install gates. |

## Validation evidence

Completed validation includes:

- Actual storage/mail extraction, Lean proofs and fresh-kernel theorem replay;
  the source correspondence guard and theorem axiom audit pass.
- Personal recovery (13 checks), shared integration (30 checks, plus final
  sequencing regressions), offline embedded-history recovery, and device/key
  migration. Interrupted upgrades, hidden inventories and failed revalidation
  cannot produce a protected acknowledgement.
- Storage crash injection, seeded fleet simulation, bounded-memory repair,
  lifecycle/time evidence, network integration (40 checks), root custodian
  (8 checks), and retained capture/verified corruption repair (14 checks).
- Real ZFS VMs covering permissions, root-owned receipt keys, synchronous held
  snapshots, retained accounting, reservation exhaustion, restart and migration.
- Updater VM coverage of valid releases, missing/forged/wrong-artifact evidence,
  rollout and rollback; app/CLI gate tests, the mail end-to-end test and
  shared Git recovery after the repository founder leaves. The final app
  source also passes compilation with the completed storage changes.
- Actual isolated Nix validation, signed producer failure/interruption history,
  dependency-based proof reuse, artifact binding, specification/oracle pinning,
  required-test observation and the catalogue validator. The catalogue was
  complete before the hardware audit; its newly recorded blockers now
  correctly prevent readiness.

These are implementation and validation results, not a production release
certificate. No production rollout, release signing, trust-key provisioning or
platform-specific app authorization has been performed. Production validation
must run against the exact final artifact under its installed trust policy.

Runtime checks execute because their clocks, randomness and VM behavior are not
all represented as fixed inputs. Only checks with enforced complete dependency
closures and authenticated equivalence evidence are reused; currently this
covers the restricted extraction and proof checks. An unchanged runtime binary
alone does not authorize skipping its validation.

## Explicit assumptions and deferred work

- Physical home labels are trusted owner enrollment facts, not server claims.
  The guarantee assumes at most one home lost before repair; it is not protection
  against simultaneous destruction of all homes or the owner's sole credentials.
- Signed time assumes independent pinned operators, at most the configured number
  of dishonest operators, authentic error bounds from an honest operator, and
  secure signatures/randomness. Unavailable evidence holds data and consumes space.
- Operating-system isolation assumes the trusted kernel, root custodian and its
  persistent state. An ordinary storage release cannot become that authority.
  Independent snapshots must cover acknowledged data before durable admission;
  periodic snapshots alone do not establish this property.
- Fleet-public reference files such as the planet map remain outside account
  recovery: the existing Public fleet files specification explicitly prohibits
  member-authored data in that namespace. User files, including shared user
  content and Git repositories, are within the recovery requirements.
- Exact cross-user attribution of shared content and the contribution-to-entitlement
  allocation policy remain deferred by the design. Local physical reservations
  cannot overpromise capacity under that deferral.
- Release trust pins require explicit provisioning. Empty policy blocks updates.
  Test authority keys are fixtures only. Changing established release or time
  trust needs a separately validated non-shortening migration.
- Platform-specific enforcement and performance must be validated for the actual
  supported deployment. A Linux VM result does not establish Windows/macOS
  filesystem isolation or throughput on large existing stores.

For a network-connected device, pin each box's actual home using owner-controlled
facts before requesting protection. Boxes in the same physical home must use the
same home label; region labels express a placement preference.

```sh
commonty-storage --dir /path/to/device protect-home BOX REGION HOME
commonty-storage --dir /path/to/device protect
```

One-home operation remains best effort. `protect` cannot turn insufficient
independent capacity into a guarantee, and cannot weaken an established policy.

Raw inspection remains available for diagnostics:

```sh
commonty-storage retained /path/to/box-store list
commonty-storage retained /path/to/box-store export <storage-name> <digest> /outside/source/blob
```

These inspection commands export encrypted blobs. The `accounts` package also
provides the independent plaintext recovery command:

```sh
commonty-recover --recovery-file /secure/recovery-key \
  --disk /mnt/surviving-store-one --disk /mnt/surviving-store-two \
  --out /restore/new-directory
```

Use `--recovery-file -` to read credentials from standard input. The command
restores personal versions and shared content using the recovered MLS key
archives. It follows original signed catalogs embedded inside successor
commitments, even when the successor's own catalog omits those versions.
The destination must be new and outside all source stores. Neither inspection
nor plaintext recovery opens the surviving sources for mutation.
