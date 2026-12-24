# The app's way back

Status: designed, not built. It changes what people see, so it waits for David.

A box goes back by itself from a release that fails ([os.md](os.md), Bad
releases). The app has no way back: a version that does not start stays until a
newer one is installed by hand. This is the desktop app's way back. Android has
none: the system refuses an older package, and removing the app erases its
data, so its fix is a newer release.

## What "started" means

The window has drawn its first screen and the Rust side has answered it: the
sign-in or unlock screen counts, as a person may not unlock for days. A later
failure to open the account's data at unlock also counts against a version that
has not yet unlocked once.

A start the person ends (quit, shutdown) before that is not a failure: the
count is taken back on a clean exit. Only a start that ends by crashing,
hanging until killed, or losing power is counted. Three such starts in a row and
the version is bad.

## What is kept

In the app's data folder, `update/state.json`:

- `installed`: the version the updater put in, not yet started;
- `starts`: its starts that never got as far as "started";
- `previous`: the version before, and where its package is;
- `bad`: versions gone back from, which the updater does not install again.

Before the updater installs, it keeps the package it is running: the AppImage
or the `.app` bundle copied, on Windows the setup program it was installed
from (downloaded and checked for the running version if it is not there). Only
one is kept. It is dropped once the new version has started and unlocked.

## Going back

First thing at start, before the window, the data folder or the account are
touched: if this is `installed` and `starts` is already two, check the kept
package's signature with the update key built in (the check an update gets),
put it back, add this version to `bad`, start it and end. A package that does
not check is not run, and the app carries on as it is.

The person is told once, after the old version has started: "Version 0.N did
not start, so 0.M is back."

| System | Put back by | Kept, about |
|---|---|---|
| Linux AppImage | renaming the kept file over the new one | 180 MB |
| macOS | swapping the two bundles, whole | 25 MB |
| Windows | running the kept setup program (its window shows) | 20 MB |
| Linux deb, rpm | asking the person: it takes their password | 30 MB |

## Data

Going back is safe only if the old version reads what the new one wrote before
it failed. So every release must keep that, as boxes do: a test opens, with the
last release, the data folders the new one wrote (the check that new versions
open old folders, run the other way round). A release that cannot keep it says
so in its release notes and is marked in the signed list, and the app keeps no
way back from it.

## What it does not catch

A version that dies before its own code runs (a missing library, a bundle the
system will not open) counts nothing. Catching it needs a small starter beside
the app which updates never replace: one more program on each system to sign
and to get right. Not proposed for the first version.

## Tests

- The count and the choice as a pure function beside `update::decide`
  (`app/core`): every order of start, crash, quit and unlock.
- The updater with a made-up app folder: keeps before installing, puts back,
  refuses a kept package that does not check, never installs a bad version.
- The data folders test run backwards.
- By hand on each system before the release that has it: a version built to
  crash at start, installed by the updater.

## Order

1. The data test run backwards: useful now, whatever is decided.
2. The count and state, then AppImage.
3. macOS and Windows.
4. deb and rpm, which only ask.
