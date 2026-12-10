# What is built and proven

The design is in [../design/os.md](../design/os.md).

## Proven on real hardware

One box, `home1` (an Acer laptop with a USB network adapter, SHA-1 boot
measurements only): installed from the installer, Secure Boot with its own keys,
enrolled with the live unlock service by signatures from the offline spare key,
and restarted unattended from both halves. It runs box OS release 0.12
(`v0.12`, 2026-12-07).

Passkeys, end to end on a real Android phone with app 0.6 (2026-12-07).

## Proven in virtual machines

With a software TPM, Secure Boot firmware and the unlock service's own code run
on an ordinary machine:

- Installing from an empty disk, and unlocking unattended after enrolment.
- Staying locked when marked stolen, somewhere new, or in another machine, and
  opening with the typed disk key.
- Refusing unsigned, older and altered releases.
- Rolling back after a failed check, with a switch and with a restart, and from
  releases that never finish booting or cannot unlock.
- A box on a TPM with only SHA-1 measurements.
- A release made by `commonty release`, as flat files holding only what no other
  cache has, taken by a box.
- One command from a booted installer to a box that has restarted by itself and
  is committed, finding the machine by its stick's ticket.
- Releases taken in waves through the alerts service's own code: the tenth
  waiting a day for the first wave, an offline and a not-yet-updated box
  holding nobody back, a box that fell back pausing everyone until resumed,
  urgent releases, and restarting once to prove a switched release boots
  (`rollout`).
- Mail for a unit that keeps restarting and for a box waiting at boot to
  unlock (`alerts`).
- A runaway service killed by systemd-oomd under real memory pressure while
  SSH and the core run on, restarted with backoff, left down and mailed after
  repeated kills, and tried again; the ZFS cache capped (`memory-vm`).
- A hung kernel restarted by the machine's watchdog, unlocking by itself and
  mailing that the watchdog restarted it (`watchdog-vm`); a release that hangs
  once switched to undone by the watchdog's restart (`releases-switch`).
- A box's storage killed again and again: left down, the files read from the
  other boxes, and back with every piece whole (`storage-boxes`).

## Deployed

The unlock service is live at `fleet.json`'s `unlockUrl`. It accepts orders signed
by either admin key and refuses others.

Deployed 2026-12-09 (from f1bfa8e, PR 92): the asset links Worker
(`commonty-assetlinks`) on `id.commonty.org/.well-known/assetlinks.json`, the
passkeys' new relying party (proxied AAAA 100:: made for it), and still on
commonty.org's path while keys made before the move sign in once.

Deployed 2026-12-07:

- From main at c619f8c (CI secrets and the OIDC issuer): the controller
  Worker again (`core/control/worker/deploy.sh`, every binding and secret
  kept), with the new secret `OIDC_KEY` (an RSA-2048 key, PKCS#8 DER in
  base64, kept on the admin laptop in `~/.config/commonty-os/keys/oidc-key`,
  mode 600) and the custom domain `oidc.commonty.org`: discovery at
  `/.well-known/openid-configuration`, keys at `/.well-known/jwks`, tokens
  at `/token` for grants begun at `/grants` (ci.md, Secrets). No member has
  redeemed a grant yet: nothing sends jobs with `id-token: write` until the
  dispatcher exists.

- From main at 308fc1cb (2026-12-10, Movies' family libraries): the users
  Worker takes the `open` change (a service added after a record was made,
  Movies, gets its key set). Every binding and secret kept. Box OS release
  0.31 from the same commit (signed with the spare key): boxes fold records
  that hold an `open`, and convert Movies under systemd with each
  conversion its own user id and no capability.
- From main at d08ea3ce (2026-12-10, Movies' TMDB token): the users Worker
  answers `POST /v1/tmdb` with the secret `TMDB_TOKEN` to a member's way
  (404 until the secret is set: `wrangler secret put TMDB_TOKEN --name
  commonty-users`). Every binding and secret kept.
- From main at f5a291c5 (2026-12-09, organisations hide apps in their space):
  the users Worker takes the `hide` change and keeps an organisation's
  hidden apps in its snapshots (none for a snapshot from before). Every
  binding and secret kept; the live wasm is the build's byte for byte.
- From main at 2193457 (ownership records, bans with a download window):
  the users Worker (signed ban table at `/v1/policies`, `issued` in the names
  table), the mail Worker (bans checked from that table, no live permission
  call) and the storage Worker (reads `/v1/policies`). Every binding and
  secret kept. The users Worker again from 2845d03, which keeps when it
  last published the names table (it had sent it on every wake).
- From main at b41d82b (one controller): the controller Worker,
  `commonty-controller` at https://controller.commonty.org, new. Durable Object
  `Controller` (migration v1), `DEPLOYMENT` naming the fleet (`usersOwner`),
  the controller key below at epoch 1, fleet.json's release and admin keys and
  no pinned boxes; the `USERS` service binding (one way); the cron every 5
  minutes. Its seed `CONTROLLER_SEED` is a Worker secret, kept on the admin
  laptop in `~/.config/commonty-os/keys/control-worker-seed` (mode 600):
  ```
  controller 8864742a8da5019f53c61a30573fb9c058a92247654b0a0d81ee9e06c69bb4e8
  ```
  Redeployed from main at abd2f03 (PR #14) and again at PR #15 (replies stand
  90 seconds), uploaded through the API with `keep_bindings` so the seed, the
  cron and the custom domains stay. `DEPLOYMENT` now also has `sites`
  (`git.commonty.org` to service 1, public Git) and two pins:
  ```
  home1  id 439303186 (0x1a2f3c12, its hostId)  key f209c1751e57d3c451286af649fe5b85ca69083aa43c5f33de37101fb382235a  origin https://git-home1.commonty.org
  home2  id 1263722995 (0x4b52e1f3)             key 5753221739a7f02281466ac69526209a8eff9c5fcf4c342558d5f462483cf15d  origin https://git-home2.commonty.org
  ```
  Each box sends the signed release it runs (`box-release`); no redeploy is
  needed for an OS release.
- git.commonty.org (2026-12-07): a custom domain of the controller Worker,
  which sends each request to a box it placed public Git on (probed ready at
  `/api/v1/health`). Its old CNAME to the shared git tunnel
  (`c5363b08-…`) is deleted; that tunnel itself is still in the account,
  unused, and `git-tunnel-token` left home1's secrets. Each box's own tunnel
  (`commonty-os-<box>`, `commonty tunnel add`) carries `git-<box>.commonty.org`
  to its port 7490 beside SSH; home2's tunnel, `ssh-home2.commonty.org` and
  its Access login were made the same day.
- The storage Worker's `BOXES` has home2's TPM key (patched through the API,
  every other binding kept), for home2 storing from release 0.14.
- Box OS releases 0.14 (`v0.14`, main at abd2f03), 0.15 (urgent, main at
  aac6a31: CI logs and artifacts) and 0.16 (urgent, main at the merge of
  PR #26: the report's "only box storing" from the storage Worker's signed
  list), each signed with the offline spare key. home1 and home2 run 0.16,
  both with the control agent on (key in `/data/control/box-key`, made on
  first start), both placed public Git (two instances, PR #25), both storing
  (the storage Worker lists both). 0.15 and 0.16 went out urgent because the
  ordered rollout waited on home1 for good while its report said ONE COPY
  ONLY (fixed in 0.16).
- The controller again at PR #17 (pair-lookup gives the admins' signed keys,
  admin-boxes too, box-status for owners). A deploy reaches the Durable
  Object reliably only after a second identical upload: deploy twice.
- Not deployed: app screens of PR #17 (Add a box by its code, In the fleet,
  Box records, Boxes in the fleet) wait for an app release, which needs the
  app update key.
- Box OS release 0.13 (`v0.13`, from main at 92c47dd), the newest in
  `os.json`, signed with the offline spare key: home1 runs it (updated over
  the house network with `commonty update`, kept, no failed units, its piece
  server connected to the storage Worker).
- App 0.7 (`app-v0.7`, 2026-12-07), named by `app.json`: Linux (AppImage,
  deb), Windows (exe, msi), both Macs (Apple silicon and Intel) and Android
  (APK). The 0.6 AppImage updated itself to it (checked headless: the file
  became 0.7's, which then found itself newest).
- Storage, users and alerts Workers redeployed with storage for every member
  and box discovery. Organisations and MLS are compiled out.

Deployed 2026-12-04 (from ed3f4ad):

- Alerts (`commonty-os-alerts`, `alertsUrl`): redeployed with `RELEASE_KEYS`
  (fleet.json `releaseKeys`), so a box's signed rollout question is answered.
  Every other binding kept as it was (`OWNERS` and the mail address unchanged).
  home1's reports are still taken.
- Users (`commonty-users`, https://users.commonty.org, Durable Object `Users`,
  migration v1). Redeployed 2026-12-04 (from 8b02deb) with the first-invite
  code and a fresh `FLEET_OWNER` (`openssl rand -hex 32`, the fleet's key,
  no one's account), which fleet.json names as `usersOwner`:
  ```
  FLEET_OWNER d668028df366c90ff726dd9aa206490f41c34a5554b2f2da8b0d5a2a5b950441
  ```
  Every other binding, both secrets and the Durable Object kept. The first
  invite was made the same day with the offline spare admin key (its code is
  with David); the log holds that one invite and no account. `NAMES_SEED` and `USERS_SEED` were made on
  the admin laptop and are kept in `~/.config/commonty-os/keys/users-worker-seeds`
  (mode 600). Their public halves, which become the mail Worker's
  `NAMES_KEY` and `USERS_KEY`:
  ```
  NAMES_KEY 4cbba08c382f8ba21e1abda660e0035635393c71c6db4b436e52d2252924de56
  USERS_KEY 9d94c8d79b7db8b9f223f3983dd860e1c62594fdb7034fdfdf903020128d5405
  ```
  Its `MAIL` service binding was added once the mail Worker was live (below).
- Mail (`commonty-mail-v2`, https://mail.commonty.org; [mail.md](mail.md),
  Deployed): Email Routing's catch-all sends to it, the users Worker reaches
  it as `MAIL`, fleet.json has `mailUrl` and `mailWorkerKey`. The old
  system's `commonty-mail` Worker and its KV namespace are deleted, with no
  forwarding kept. Waiting on David: the checks in mail.md's "Check at deploy".
- Storage (`commonty-os-storage`, https://storage.commonty.org, and its
  workers.dev address), deployed by `commonty storage deploy`. Its own key is
  fleet.json's `storageWorkerKey`, and its seed exists only on Cloudflare.
  Alerts go to the admin's alerts address, from `storage@commonty.org`.
  Redeployed 2026-12-04 (75fbbdc) once home1's facts had a storage section,
  which put the owner key in home1's secrets.
- home1 stores, ONE COPY ONLY (2026-12-04, release 0.5): its facts have
  `storage` (repair 5 MB/s), the piece store is `/data/storage` on the system
  pool (one 256 GB SSD, 189 GB free; the pool's 40 GB reserve keeps the system
  safe). It is the only box storing: nothing is redundant, and losing it or its
  disk loses every file. Its box report's `storage` check is never well while a
  box has no peers, so the alerts mail says so and repeats daily, and
  `commonty-storage-box status` lists it first among its alerts. 0.5 needs a
  restart (the initrd changed), so home1 boots it in its 03:00-05:00 window.
  No owner device exists yet, so no file has gone through it.
  A later `commonty storage deploy` sets `storageUrl` back to the workers.dev
  address: set it to the custom domain again afterwards.

## To prove before relying on it

- The rest of the above on real hardware, including typing a disk key at a real
  keyboard and screen.
- A real box with SHA-256 measurements.
- On real hardware: writing a stick with `commonty stick`, finding the machine,
  and the firmware starting the new disk with the stick left in.
- A box with mirrored or RAIDZ disks.
- ARM: a box only has to evaluate so far. Builds without an ARM builder are slow.
- Refusing an update for lack of room, the restart window on a running box, and
  the hardware watchdog.
- Signing with a key held in a laptop's TPM.
- Report storage and mail fit within Cloudflare's free limits.

## Storage (on home1 from release 0.5, one copy)

Design in [../design/storage.md](../design/storage.md). Off on every box until
turned on; on for home1 only (see Deployed).

Proved in Lean, with no gaps and only Lean's three standard axioms
(`proofs/model/README.md`, `proofs/code/README.md`):

- The design: all 12 properties of "What is proved", and every rule the proofs
  corrected: one piece per disk, a safety-first ratio below the target that
  never loses safety as disks are added, leased repair, re-checking before
  removal, the cleanup write barrier, spot checks that need the bytes, keys
  the recovery key always reaches, deletions that stay deleted; and that a
  revoked device opens no current file and never gets back onto a box by
  itself, and that owners sharing a box cannot touch each other's records.
- The code: every function of `core/storage/core` (Rust), translated by Aeneas and
  proved; re-translating the code on this branch gives the same Lean.
  `proofs/code/check.sh` rebuilds and audits it.

Tested (`nix build .#checks.x86_64-linux.storage` and `storage-boxes`):

- 95 Rust test groups across core, store and net: property tests, a crash at
  each of 90 write steps, seeded simulations of thousands of fleet steps, and a
  test reproducing every security and proof finding.
- Four boxes in two homes with ZFS and software TPMs: files at 2+1, a box lost
  and its pieces rebuilt once, its return, a lying box caught with nothing lost.
- The storage Worker's relay, leases and spot checks with node.

Speed, on this laptop (`core/storage/BENCHMARKS.md`): encrypting and splitting
1.2-1.4 GB/s, listing 10,000 files 0.7 ms, a movie's first bytes under 1 ms
from local boxes, house-network transfer 250 MB/s up and 680 MB/s down.

Not done:

- One real box (home1, one copy) and no owner device yet: no file has made a
  round trip on real hardware.
- The relay fits about 1 TB a day on the free plan: enough for normal repair,
  not for rebuilding a whole multi-terabyte box through it.
- One owner per box; sharing; what a friend's box gives against what it gets;
  moving data from the old system.

## Accounts (users Worker deployed, see Deployed)

Design in [../design/accounts.md](../design/accounts.md). Built: the pure rules
(`core/accounts/core`), the users Worker (`core/accounts/worker`, for
`users.commonty.org`), the client (`core/accounts/client`), `commonty account`,
and signing in in the app (branch signin); not deployed.

Proved in Lean, only Lean's three standard axioms (`proofs/model/README.md`,
Accounts; `proofs/code/README.md`):

- The design, items 1, 2, 3, 7 and 8 of "What is proved", against anyone
  sending, replaying and a Worker reordering or dropping anything but unable to
  sign for others' keys; plus the limits (6 names an account, 5 open invite
  requests a member).
- The code: every function of `core/accounts/core`, translated by Aeneas; the name
  check decides the model's name rule.

Tested (`nix build .#checks.x86_64-linux.accounts`): property tests of every
rule, and the Worker's logic with real Ed25519 signatures. The wasm Worker
builds (`nix build .#accounts-worker`) and runs on Cloudflare, with an empty log so far.
The first account comes from `commonty account first-invite` (no owner setup:
whoever joins first owns the fleet).

## Mail (deployed 2026-12-04)

Design in [../design/email.md](../design/email.md), deploying in [mail.md](mail.md).
Built: the mail Worker (receiving into a sealing hold, the directory and
aliases, fetching and acknowledging, mail between members, notices), the
Rust core and sealed format, the box's fetcher and its NixOS service. Not the
app's inbox (after sign-in).

Proved in Lean, standard axioms only: the three items of email.md's "What is
proved" in the model (`proofs/model/Mail`), and the directory's steps, the
hold's drop rule and the pieces' order and nonces on the Rust
(`proofs/code/mail-lean`).

Tested: `mail` (property tests, a 24 MB message, pieces moved, dropped, cut
or swapped, member mail and its signatures), `worker` (the Worker with a
24 MB stream, nothing plain stored, bounces, alias limits, signed fetch and
ack, ARC sender checks against forgeries, notices), `mail-config`, and
`mail-vm` (a message through the Worker under node, a box taking it, the
member opening it).

## Not built yet

- The graphical installer. The rest is listed in
  [../design/os.md](../design/os.md), Built and not yet.
- Git collaboration (issues, pull requests, branch protection), designed in
  [../design/git.md](../design/git.md), Collaboration; and CI/CD, designed
  in [../design/ci.md](../design/ci.md) (built so far: its "Built" list).
- Private CI on home1 and home2 waits for them to be claimed by their
  console codes (pinned boxes have no owner key). They run the CI module and
  build their runner images themselves (ci.md, Runner images).
- Joined boxes' own service origins: registration expects two labels under
  a box domain, which the free plan's certificate does not cover, and
  nothing makes their tunnels yet (internal/control-plane.md).
