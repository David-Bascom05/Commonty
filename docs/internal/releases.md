# Publishing releases

Releases are GitHub releases of `David-Bascom05/Commonty`:

- `v0.N`: an OS release. `release.json` and its signature, and what the boxes
  need that no public cache has.
- `app-v0.N`: an app release, and `app-v0.N.P` a patch of one. The installers,
  the updater's packages and `update.json`.
- `map`: never a release either. The fleet's public files (the map):
  `map.signed`, the records, the glyph pack (`commonty map`, below).
- `index`: one release that is never a release. It holds `os.json` and
  `app.json`, each with a `.sig`, naming the newest release of its kind.

Boxes read only `os.json`, the app only `app.json`. Neither reads "latest" or
GitHub's API, which allows 60 calls an hour for a whole house. Release files are
plain downloads.

## The release train

Since 2026-12-20 releases run by themselves on GitHub
(`.github/workflows/release.yml`; the design, its keys and its threats are in
[repository-ci.md](../design/repository-ci.md)): Workers after each commit's
checks pass, the box OS nightly, a nightly Linux AppImage for David's laptop.
Published app versions and the download page stay manual (App releases,
below). A dispatch of the workflow is a dry run, unless `urgent` is ticked: then the
Workers deploy for real, past a budget hold.

What David sets once, in the repository's settings (Environments → `release`,
deployment branches: `main` only), never an agent:

```
gh secret set CD_RELEASE_KEY --env release --repo David-Bascom05/Commonty < ~/.config/commonty-os/keys/cd-release
gh secret set CLOUDFLARE_WORKERS_TOKEN --env release --repo David-Bascom05/Commonty < <token file>
```

The Cloudflare token: a custom token with two permissions, Account →
Workers Scripts → Edit and Account → Account Analytics → Read, for the one
account, no other resources, an expiry a year out. Analytics is how the train
reads the day's free limits (`.github/release/budget.py`): no Worker is
deployed, and no box OS release goes out, while any limit is past half or on
pace to run out before midnight UTC; the alerts Worker holds rollouts back
for the rest of such a day (urgent releases aside).

Anyone who can burn the budget could hold releases for ever, security fixes
included, so a hold is never silent and never lasts: each one is said in an
open issue (`Release train: workers|os held by Cloudflare's budget`), which
mails the admins, and after two held UTC days in a row the train goes ahead
anyway and says so there (`.github/release/holds.py`). A day with room closes
the issue. To deploy the Workers now, past a hold, dispatch the release
workflow with `urgent` ticked (Actions → release → Run workflow; only people
who may write to the repository can). A box OS fix that cannot wait is
released from the laptop with the spare key (`commonty release --urgent`).

Before the first nightly release, boxes must trust the CD key: one release
signed with the spare key from a commit whose fleet.json names it
(`commonty release --key ~/.config/commonty-os/keys/spare`, below). Until
then the train fails the night's release and says so.

When something fails, GitHub mails the run's failure. Each release published
is mailed by the alerts Worker before any box's window (The owners are told,
below).

### Workers

`.github/release/workers.py deploy --rev <commit>` deploys every Worker of
`fleet/workers.json` whose code or declared settings changed, then checks all
of them; `verify` checks only, `deploy --dry-run` says what would change.
An older commit does not replace a newer one: the deploy fails and says which
one is live. To go back on purpose, give `--repo` a plain copy of the older
commit (`git archive`) and `--rev` its full id.
The token is `CLOUDFLARE_API_TOKEN` or `--token-file`. A Worker's first
deploy, and setting a secret, are by hand: its deploy script
(`workers/*/deploy.sh`, `core/*/worker/deploy.sh`, `commonty alerts|storage|unlock
deploy`) and `wrangler secret put`. Every update after that goes through
`workers.py`, which sends every binding the declaration has; a binding added
by hand at Cloudflare fails the next check until it is declared.

**The storage Worker has no way back past dated boxes lists.** Once it has
served a boxes list with its date and signature, every box that took one
takes no list without them (docs/design/transport.md). Put back a version from
before (0.46 is one), and 24 hours later no box accepts any other box: repair,
copies and the boxes' own sync stop, until a version that dates its list is
deployed again. `workers.py` and `commonty storage deploy` refuse such a
version and say so (`workers.py` judges a live Worker that does not answer by
the code it runs); `wrangler rollback` and Cloudflare's dashboard do not ask.
Fix forward. If it did happen, deploy the current version: boxes take its list
at their next read, within the hour, and nothing on them needs repair by hand.

**The alerts Worker goes live before the first box release whose boxes ask for
their turn to restart** (one box restarts at a time; docs/design/os.md, Updates
in waves). An older one does not know that question and answers by the
release's wave alone: several boxes can then restart at once, and a file with
pieces on them cannot be read meanwhile. Deploy it, let `workers.py verify`
pass, then release.

**The controller can go back**, to 0.46 or any version since: it writes its
state so that they open it (`control-way-back`). What an older one cannot
know: the homes are gone, so it takes all boxes for one home. What stands does
not move and no box gets two copies of one thing, but if a box is lost while
the older controller runs, the new copy can land in the same home as the
other. It says "reduced redundancy: every instance in one home" the whole
time. Go forward again as soon as it can be done. A state with a game server
does not open in 0.46.

**Every controller deploy ends with its pin**: `controller.url` in `flake.nix`,
and its entry in `flake.lock`, name the commit that is live now, in a pull
request of their own with `control-way-back` green, before anything else is
released. Until it is in main, that check proves the way back to the wrong
controller.

### The app on David's laptop

`app/nightly/setup.sh` installs `~/.local/bin/commonty-nightly` and the user
timer `commonty-nightly.timer` (06:30 New York). Each run takes the newest
`nightly-app-linux-x86_64` artifact of a scheduled run of the release
workflow, checks its SHA-256 and that its commit passed the gate, runs the
test account's check on it (`tests/test-account/live.sh check`,
[test-account.md](test-account.md)), and only if that passes: copies
`~/.local/share/org.commonty.app` to
`~/data/appdata-before-<date>`, puts the AppImage at
`~/Applications/Commonty.AppImage` (the one before as
`.bak`) and restarts the running app by its exact PID. A commit without the
check installs nothing. Logs in `~/data/release-train/`;
one desktop notification for an install or a failure. `commonty-nightly
--dry-run` stops before installing.

## GitHub is the gate

Nothing is signed for a commit GitHub has not passed. The rule is in
[repository-ci.md](../design/repository-ci.md), The gate: the newest complete
run of each of the six workflows at exactly that commit, on main, passed.

```
.github/release/gate.py start [--app]   start what main's head still needs
commonty checks <commit>                ask whether a commit passed
```

`commonty release`, `commonty approve`, `app/sign-update.sh` and
`app/android/sign-release.sh` ask by themselves before they sign. They use
`GH_TOKEN`, else `gh auth token`, and send it only to api.github.com.
`COMMONTY_GITHUB_API` (the VM tests' stand-in) may only name
`http://127.0.0.1:<port>`, and no token is read for it.

`commonty approve` signs only when two builders' manifests name the same
commit, agree on every closure, and that commit is the one the gate passed.
Only `commonty release` takes one builder's word, because it builds every
closure itself from the commit it just checked. Agents may release with the
spare key (`--key` the spare's file); the gate is the same for them.

## OS releases

`commonty release --key <key>` builds every box, has the admin sign
`release.json`, uploads `v0.N`, and then signs and uploads `os.json`:

```
{ "kind": "os", "counter": N, "tag": "v0.N",
  "base": "https://github.com/David-Bascom05/Commonty/releases/download/v0.N" }
```

`release.json` carries `order`, the release's first wave: every box it builds,
by name. They take it at once; the other boxes the alerts Worker knows follow
in waves a day apart (docs/design/os.md, Updates in waves). `commonty release
--urgent` signs one with `"urgent": true`, which every box takes at once.
Agents from before the order ignore both.

The upload keeps under GitHub's secondary rate limit: three files at a time,
a second apart, and on a 403 or 429 for a rate limit every upload waits as
long as `Retry-After` or `x-ratelimit-reset` says (a minute, doubling, if
neither). `v0.N` stays a draft until every file is there with the right size
and digest; then it is published as latest, and only then is `os.json`
replaced. If it still fails, run the same command again: the counter is the
same while `os.json` is, so it finds the draft and uploads only what is
missing. It uses `GH_TOKEN`, else `gh auth token`.

`os.json` is signed with the same release key under its own SSH namespace,
`commonty-release-index`, so a release's signature is never an index's and the
other way round. It goes up only after the release is whole.

`os.signed` is the same index and its signature in one file: the bytes of
`os.json`, then the signature's armour. Boxes read it first. Replacing a
file in place lets GitHub's cache serve the new `os.json` beside the old
`os.json.sig` for a short while, and a box that asked then was refused with
"not signed by a release key" (0.35 and 0.37). One file cannot be split.
`os.json` and `os.json.sig` are still published for agents from before the
envelope, and read when a source has no envelope. An agent whose check of a
signature fails asks again after 15 s, 45 s and 2 minutes before giving up
until its next run.

A box checks `os.json` against fleet.json's `releaseKeys`. It rebuilds the tag
and the address from the counter and the source and takes nothing else from
the file. It refuses an index older than the release it keeps. Then it reads
`release.json` from that address, which must carry the same counter. The
source's address among `releaseCaches` stands for that release's files. During
a trial, "a release can still be fetched" means that release's own
`release.json`, never the index.

**Every box release ends with its pin**, once the boxes have it:
`python3 .github/release/released.py`, in a pull request of its own. It moves the
release that the tests of mixed releases and of going back run beside main's code
(`released` in `flake.nix`, its lock, and its storage programs).

### In two steps, with build provenance

`commonty release --key <key> --yes --no-upload --out <dir>` builds and signs
and stops; `commonty release --key <key> --upload-from <dir>` publishes what
is there, checked again. The train attests `<dir>/release.json` between the
two and puts the bundle beside it as `release.json.sigstore.json`. A release
signed with a key in fleet.json's `releaseProvenance.keys` is published only
with a bundle that holds for its commit, as boxes check it
(`core/cli/src/shared/provenance.rs`): built by `release.yml` on main for a
schedule, in the `release` environment, at the commit `release.json` names.
Boxes take releases signed with any other release key without one.

### The release log

Every publish appends the release to `releases.log` in the `index` release,
before the index moves: one line per release (its counter, the SHA-256 of
its `release.json`, its commit), signed with the publishing key under the
namespace `commonty-release-log`, naming the line before it by its SHA-256.
With `releaseLog` in fleet.json, a box takes only a release the log has, and
only a log that extends the one it saw last (`/var/lib/commonty/update/
release-log-head.json`). A publish that failed after the log moved is run
again with `--upload-from`: the log keeps its line, the rest goes up.

### The owners are told

After the index moves, the publisher sends the signed release to the alerts
Worker (`POST <alertsUrl>/v1/release`), which mails the owners once for each
release: its number, commit, key, and boxes. A release signed with CI's key
goes with the release train's GitHub OIDC token (the publisher asks for it
when it runs in the train; anywhere else it cannot announce one). The Worker
keeps each announced release's SHA-256 and tells boxes to start only those
bytes; boxes wait when they are not told to start. If the mail step failed,
download the release's `release.json`, `release.json.sig` (and
`release.json.sigstore.json`) into a folder and publish it again with
`--upload-from`: nothing already up is changed. CI's release has to be
announced from a run of the train.

## The map

`commonty map --key <admin key>` with each release, from the checkout. It
builds `map-glyphs` and the storage command, then `commonty-storage public
release` reads Protomaps' newest build straight from Protomaps (about 140 GB,
nothing kept; an hour or more), checks its size and BLAKE3 against Protomaps'
build list and its PMTiles header, and signs its record; packs the glyphs and
signs theirs; and signs `map.signed`, the index. The files go into the `map`
release, the index last. A planet published under 28 days ago is kept
(`--every`), as is anything whose bytes and boxes did not change, so most runs
sign nothing new and read nothing from Protomaps. `--build YYYYMMDD` takes a
given build; `--no-upload` stops once the files are made.

The boxes read `map.signed` every six hours and fetch what is new
(docs/design/storage.md, Public fleet files: Delivery); there is nothing to
release to them for a new map, only for a change to how they fetch it.

## Updating a box now

A box restarts for a release only in its window (3 to 5 in the morning where it
is). To have one take the newest release now:

```
commonty update <box> -i <admin key>                  # through its tunnel
commonty update <box> -i <admin key> --address <ip>   # at home
```

It logs in as the admin, held to `fleet/boxes/<box>.hostkey` (required with
`--address`), starts `commonty-update-now` on the box and prints its progress:
downloading, switched, restarting, then back up on release N, or rolled back.
It waits for the box through its restarts (`--wait`, 45 minutes). It exits
non-zero if the release was rolled back, failed, or waits for its wave or a
paused rollout, which it does not skip: release a fix that cannot wait
with `--urgent`. A box on a release from before the command says so and keeps
updating in its window.

Before it starts, it reads the index itself, as a box does, and names the
newest signed release for the box (`--expect 0.N` names it instead). A box that
ends on an older one is asked again after 20 and 60 seconds: right after a
release, GitHub can still hand out the index from before it. Still behind, it
exits non-zero, naming both releases. Index reads, the box's and this one, ask
past caches: an address of their own (`?fresh=`) and `Cache-Control: no-cache`.

## Explicit rollback and a paused rollout

The first implementation uses the existing fleet release keys. It does **not**
yet delegate release authority to every Commonty account admin. The signed
account-admin authority bridge, app controls and joined boxes remain work
listed in [the design](../design/os.md#implementation-and-checks). A Worker reply
never authorizes unsigned software.

All servers, including admin-owned boxes, are untrusted. Release and admin keys
belong on client devices; box ownership does not confer signing authority.
The checks below describe the normal agent's behavior. A hostile host can ignore
an update, reset its local state or sign a false health report with its own box
key. These reports establish origin and detect observed failures; they do not
prove truthful execution. Participation revocation and fencing must be enforced
outside those hosts at the partially trusted Cloudflare boundary. This slice
does not implement that external enforcement or remotely verifiable erasure.
Its counters prevent replay below an authorization the agent has already seen;
they do not prove that a source has disclosed an unseen newer authorization or
admin revocation. Global freshness remains part of the account-admin authority
bridge, not a guarantee of this release-key CLI.

To prepare a rollback from a directory holding an earlier `release.json` and
`release.json.sig`:

```
commonty rollback --target <signed-release-directory> --key <release-key> \
  --compatible --out <output-directory> --no-upload
```

The command verifies the published current release and the target, and requires
the target's original Nix closures in the local store. It verifies their hashes;
it does not rebuild older source. The signed target must declare updater
security-state protocol 2, read from its original closure. Missing or unknown
protocols are refused by both the publisher and agent. This excludes agents
that predate persistent authorization, withdrawals and rollback trust checks.
The signed descriptor also binds the exact release-signers configuration in the
original image. Publisher and agent refuse a rollback that changes this trust;
restoring old software must not restore a revoked signing key. A compatible
forward release is required when those configurations differ. Every currently released box must have a target.
Without `--no-upload`, it uses the same publication path as `commonty release`.

`--compatible` is an operator assertion, not an automatic migration check. Before
using it, verify that the target can read current persistent formats, unlock the
disks. The updater protocol check is enforced separately and cannot be bypassed
with this flag. Persistent service-format compatibility metadata and a retained
updater independent of the rolled-back image are not implemented yet.

The rollback is a **new** signed release number selecting the target's exact
systems, with `rollback: {withdrawn: N, target: M}` and `urgent: true` (`M < N <
new counter`). The agent persists the highest applicable authorization and the
withdrawal before installation. A failed download or boot cannot make an older
authorization current again. Retries of the newest incomplete authorization
remain possible under the existing boot-failure limits. The agent starts the
rollback without the nightly window or rollout delay, and boots the selected
system immediately when its software changes. It does not restore user data.
An offline box follows the newest signed authorization when it returns.
Each box retains the rollback intent and reports pending, on-trial, kept, failed
or superseded outcomes. Those transitions are emailed to configured admins,
retrying after mail failure; `commonty alerts status --key <admin-key>` shows the
last reported outcome for each box and separately marks silence.

A release regression pauses the entire rollout durably, including its first
box, and emails every configured admin recipient. A mail outage does not clear
the pause. Healthy boxes keep their software. Healing alone does not resume it:

```
commonty alerts resume-rollout --counter <N> --key <admin-key>
```

This action uses the existing alerts-admin signing keys, requires a fresh order,
and rejects replay. Resume acknowledges only the observed failure sequence of
each enrolled device identity. Replacing a key or forgetting and re-adding a box
creates a fresh identity, even with the same name and key; a durable Fleet epoch
is consumed before cross-object changes so interrupted list publication cannot
reuse it. Box identity publication follows cleanup, so retries of an interrupted
reset cannot inherit the old active failure. Legacy scalar acknowledgements acknowledge nothing after migration.
A later failure or new enrollment pauses again and sends a fresh alert. Retry
deduplication binds to the release, box, identity and incident, and records only
successful delivery: a box sends its failure again with each report until
the pause is mailed. Silence is never a failure and never pauses a rollout;
pauses recorded only for silence before 2026-12-08 are dropped. The retained
alert ledger is bounded; mail delivery is not atomic with its recording, so
crash recovery can repeat an alert. Publishing a new signed release supersedes
the old pause.
Releases go out in waves (the release's first wave, a tenth of the others,
everyone), each a day after the one before and once nine in ten of its
reachable boxes on the release have been healthy on it for a day; offline and
not-yet-updated boxes are not weighed. Health must be fresh and
continuously observed since the reported boot ID; legacy reports without a boot
ID cannot establish that observation period. Storage failures count, while a
capacity warning alone does not. Pre-existing faults block health but are not
attributed to a new release without evidence of regression.

## App releases

The app's update key is a minisign key (Tauri's), kept offline. It is not the
SSH release key. It was made on the admin's laptop (2026-12-03) and is kept
with the release spare, in `~/.config/commonty-os/keys/app-update`; its public
half is in `app/tauri/tauri.conf.json`, `plugins.updater.pubkey`.

A release is `0.N`, a patch of it `0.N.P`: 0.15, then 0.15.1. Everywhere below
`0.N` stands for either. A release has one spelling: `0.15` in tags, `app.json`
and the APK's name, never `0.15.0`. Cargo, Tauri, the other files' names and the
signatures have the whole number: `0.15.0` and `0.15.1`.

An app up to 0.14 does not read an `app.json` that names a patch. So:

- The index names a whole release, 0.15, before it names any patch.
- An app that was not opened while the index named 0.15 finds no update as long
  as it names a patch of it. The next whole release reaches it. Leave 0.15 in the
  index until the apps in use are on it.

1. Set the version, `0.N.0` or a patch's `0.N.P`, in `app/tauri/Cargo.toml` and
   `app/tauri/tauri.conf.json`, and merge it with the last change: it changes
   `Cargo.lock`, which every app test reads.
2. On that commit of main: `.github/release/gate.py start --app`. It asks what
   can be asked before anything long starts, then starts the tests that have
   not passed on these inputs and, beside them, the packages of all four
   systems (`package.yml`, one run a system). A job GitHub gave no machine is
   asked for again by itself. Each package run leaves the artifact
   `app-<platform>`: the installers and updater packages, each with the
   commands Developer settings puts on PATH. Linux's holds only our AppImage,
   `.deb` and `.rpm`, tried on a clean Ubuntu (`linux-clean`).
3. Once `commonty checks <commit>` passes, offline, sign each updater package,
   and from 0.13 the two Mac disk images (`.dmg`) too:

   ```
   app/sign-update.sh 0.N <commit> <platform> <file in the artifact>
   ```

   It signs only GitHub's own package: `commonty checks <commit>` must pass,
   the commit's app must be version `0.N.0` or the patch's `0.N.P`, `package.yml`'s newest run for
   that platform on main at that commit must have succeeded, and the artifact
   must match the SHA-256 digest GitHub recorded at upload. It takes the one
   file named out of it and signs that. The trusted comment names the file,
   the version, which the app requires (`requireSignedVersion`), and the
   commit. Tauri's key file is a minisign secret key in base64.

   The tag `app-v0.N` starts nothing: it is made with the release (step 4), at
   that commit.

   The APK is not built by GitHub, so
   `app/android/sign-release.sh 0.N <commit>` builds it itself with Nix from
   exactly that commit (`git+file://<checkout>?rev=<commit>#android-apk`),
   after the same `commonty checks`, then signs it twice, offline: with the
   APK key, which Android holds every update to (an APK signed with another
   key does not install over the app), then with the update key. Two builds
   of the same commit differ only in the Rust library's two isolation
   identifiers, which Tauri's code generation draws at random in every build
   (61 bytes), so the APK is not compared with another build. It
   prints the APK's entry for `update.json`. It then does the same for
   `#android-tv-apk`, the app for a TV whose Android is 32-bit
   (`commonty-0.N-tv32.apk`): GitHub builds that one from main once a day
   (`android-tv.yml`) and for no change, and signs none. The APK key is
   `~/.config/commonty-os/keys/apk-release.pk8` (RSA 4096, made on the
   admin's laptop 2026-12-05 for the new system; the old system's key is
   not used), its certificate beside it and in
   `app/android/release.x509.pem`, SHA-256
   `DB:83:0B:89:1A:94:2C:C2:21:92:46:B7:B4:58:B6:C3:ED:DD:39:6C:11:05:85:26:51:C3:08:FD:4A:02:78:93`.
   Losing it means every phone installs the app again by hand: keep it
   with the update key's spare. commonty.org's
   `/.well-known/assetlinks.json` names this key for passkeys
   (`workers/assetlinks`, deployed with its `deploy.sh` and the workers
   token); a new key goes there too.

4. Write `update.json` with the version, and each platform's package address
   and `.sig` contents; Android's are `android-aarch64`, the signed
   `commonty-0.N.apk`, and `android-armv7`, the signed
   `commonty-0.N-tv32.apk`. Make `app-v0.N` with all of it as a DRAFT, never as
   latest: `gh release create app-v0.N --target <commit> --draft --latest=false ...`. It is
   published at step 6, once `SHA256SUMS` is on it too: a published release
   can never be added to (Immutable releases, below).
5. Write `app.json` and sign it the same way (any trusted comment):

   ```
   { "kind": "app", "version": "0.N", "tag": "app-v0.N",
     "base": "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.N" }
   ```

   Upload it, the file first and its signature second:
   `gh release upload index app.json --clobber`, then the same for
   `app.json.sig`.
6. Sign the release's `SHA256SUMS` offline with the same key:
   `app/sign-sums.sh <folder of the files> 0.N <update.key>` writes it for
   every file commonty.org offers (installers, packages, the Mac disk
   images, the APK) and `SHA256SUMS.sig` with `file:SHA256SUMS
   version:0.N.0` (a patch's `0.N.P`) in the trusted comment; upload both to the `app-v0.N`
   draft, check its files, then publish it:
   `gh release edit app-v0.N --draft=false --latest=false`. It
   signs nothing blind: every file, the disk images included, must carry
   its own signature from step 3 that verifies with the update key for its
   own name and version, and it shows the files, sizes and hashes and
   signs only on "y".
   From 0.13 (`SUMS_SINCE` in `workers/site/release.mjs`) the site's deploy
   refuses a release without it, or with a file it does not name. Releases
   before had none: for them the site checks each file's own updater
   signature, and offers a Mac the signed `.app.tar.gz` instead of the disk
   image, which nothing signed.
7. Deploy commonty.org (`workers/site/deploy.sh <account id> <zone id>
   <workers token file>`): the download page is built from the release
   `app.json` names, checked as the app checks it, at deploy time.

The app accepts `app.json` only if it names exactly that tag and address for a
version newer than its own. It builds `update.json`'s address itself.
On Android it takes the APK only from that release's own files, checks the
update key's signature for exactly that version itself (Tauri's updater
does not run there), and hands it to the system's installer, which asks the
person to confirm and refuses an APK signed with another APK key or older
than what is installed.

## The move away from "latest"

Boxes on an agent from before the index read
`releases/latest/download` from the fleet.json they were built with. A release
with the new agent reaches them that way and brings the new fleet.json with it.
Until every such box has kept such a release:

- every OS release is marked latest (`commonty release` does this);
- app releases and the `index` release never are.

The new agent also falls back to `latest/download` when it cannot download
`os.json`. Once every box has kept a release with the index, remove that fallback
(`release::latest` in `core/cli/src/shared/release.rs`, its use in `locate`, and in
`previous` in `core/cli/src/releases/publish.rs`). After that, OS releases no longer
need to be marked latest.

## Immutable releases

The repository has GitHub's immutable releases on (2026-12-21): once a
release is published its files can never be changed, removed or added to.
So every release is made whole as a draft and published last: the OS
release train's `v0.N` stays a draft until every file is there and checked
(`core/cli/src/releases/github.rs`, which refuses to touch a published
release whose files differ), and an app release is published only after
its `SHA256SUMS` (App releases, steps 4 and 6). Assets of published
releases cannot be swapped later, which the download page relies on.

The rolling releases, `index` and `map`, are changed in place with each
release. They were published before immutability was turned on, so they
stay mutable. Never delete or remake them: a new one would be immutable,
and the publisher refuses an immutable one before uploading anything. If one
is lost, immutable releases have to be turned off while it is made again.
