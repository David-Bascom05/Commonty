# The test account

An account of the fleet's own that agents check every app build with, end to
end against the real boxes, before the build reaches David. It is
`test-account`, a declared account of the `test` kind
([accounts](../design/accounts.md#declared-accounts)): it joined without an
invite, every device and the admin page show it as Test, it never invites,
becomes an admin or owns a box, keeps at most its declared allowance (10 GB
of files), and sees nothing of anyone else's but what is shared with it.

## Where things are

- The declaration: `fleet/accounts.json` and its signature
  `fleet/accounts.json.sig` (a release key's), in this repository.
- The secrets, on the admin's laptop only, in
  `~/.config/commonty-os/test-account/` (the folder mode 700, each file
  600): `pin` (the device PIN, six digits), `invite-code` (the code
  `declare` made; spent at sign-up), `recovery-key` and `password` (written
  by sign-up). They are never printed, logged or committed. The recovery key
  is also a GitHub secret, for the [scheduled restore
  test](restore-test.md): the account must never hold anything real.
- The account's app folders: `~/data/test-account-home`
  (`home/`, `data/org.commonty.app/`, `cache/`, `config/`, `state/`,
  `run/`; reports in `reports/`). The app is pointed there by
  `COMMONTY_LIVE_HOME`; it refuses a folder that holds or is the person's
  home or app data, so a run never touches David's
  `~/.local/share/org.commonty.app`.
- The library: `tests/fixtures/test-library/recipe.json` says what it holds,
  `make.sh` builds it in `~/data/test-account-library`
  (nothing large is committed).

## The library

- Movies: Sintel (Blender Foundation, CC BY 3.0), the 1080p Matroska,
  taken from `~/data/movies-test/` when its digest matches,
  else from Blender's download.
- Photos: 312 pictures over six dates from 2019 to 2026, 124 of them placed
  in six cities: 270 JPEGs and 30 HEIC files drawn by ffmpeg, and 12 raw
  files, three dated and placed copies each of two Nikon NEFs and two Canon
  CR3s from raw.pixls.us (CC0). No one's own photos.
- Git: `test-library`, three commits by a made-up author.
- Computers: none kept. Each check makes `test-box` (1 core, 2 GB, 16 GB),
  uses it and deletes and purges it, so nothing runs between checks.

## Running it

`tests/test-account/live.sh <mode> <app>` runs a build of the app (an
AppImage, or `commonty-app` built from a checkout) with `--live-check=<mode>`
under `xvfb-run` and `lapcap`: a hidden display, X11 only, no session bus
(no keyring), no sound (`PULSE_SERVER` nowhere, ALSA's null device, the
player muted), the keys in a file store sealed with the PIN. The app does
the driving itself (`app/tauri/src/livecheck.rs`), clicking and typing in
its own window as a person would, and prints one line per check:

```
live-check: PASS movies play: first picture 1412 ms after Play, 1920x818
live-check: FAIL photos scroll: 240 frames, gaps p50 16.7 p95 41.2 max 210.4 ms, 3 over 50 ms
live-check: 11 of 12 checks passed
```

It exits 0 only when every check passed. The modes:

- `check`: what a build is checked with.
  - Movies: Sintel's Play to its first picture (under 5 s, through a box),
    a seek to 70% that lands on or just before its target with the film's
    own picture there (at least 30 dB against ffmpeg's decode of the
    recipe's file), then ten seconds played with no wait and under 5% of
    frames dropped.
  - Photos: first paint and the count against the recipe, a wheel-paced
    scroll and a fling (frame gaps p95 at most 34 ms, at most two over
    50 ms), every tile of the library drawn (raw and HEIC included), and
    the map with the placed photos on it.
  - Settings opens; Developer settings turned on with the PIN puts the
    `commonty` command on PATH.
  - Computers: `test-box` made and running, `commonty computer ssh` runs a
    command in it, Open terminal reaches it (through the run's stand-in
    terminal, `$TERMINAL`), Restart shows Restarting… with the buttons
    waiting and comes back Running; then it is deleted and purged.
  - The boxes' logs: with `TEST_ACCOUNT_CLI` set to the admin's `commonty`
    (built from `core/cli`), each box's `commonty-movies` and
    `commonty-storage` timing lines since the run began.
- `reset`: the account back to the recipe. What the recipe holds and the
  account lacks is added (the film by Movies' own drop, the photos, the
  repository pushed with stock git through Developer settings); every other
  title, photo and repository, and every computer, is taken away.
- `seed`: the adding half of `reset` alone.
- `signup`: once, after the declaration is published: the app's own
  sign-up with `invite-code`, the username, the recovery key shown (kept as
  `recovery-key`) and two groups typed back, the PIN; then a password as a
  second way in (kept as `password`).

A program the run starts (git, `commonty`, the stand-in terminal) asks the
app as any program does; the run answers Allow in the window. Reports stay
in `reports/` beside the folders, the app's own output in
`reports/<mode>-stderr.log`.

## Declaring, ending and removing it

```
commonty account declare --key <release key> --name test-account \
  --storage 10000000000 --code-file ~/.config/commonty-os/test-account/invite-code
# commit fleet/accounts.json and its .sig, then, only as below:
commonty account publish-declared
```

`commonty account undeclare --name test-account --key <release key>`, then
`publish-declared`, ends it: the account is removed as an admin removes
one, and its name stays held. An admin can remove it at any time from the
app (Settings, Admin: Remove on its row). A declared key or name never
comes back, so a new test account takes a new name.

The order things go out in: the users Worker, then every device of every
member and every box, then `publish-declared`, then `live.sh signup`, then
`live.sh reset`. Before `publish-declared`, check that **every device of
every member and all boxes** run a release that reads `declare` (app 0.14
and box OS 0.47, or newer). One built before it refuses a users log holding
one: sign-ins, mail and shared saves stop on it until it is updated. The
record cannot be taken out of the log again, so a device that is off or
away counts too.
