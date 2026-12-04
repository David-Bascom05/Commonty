# Publishing releases

Releases are GitHub releases of `David-Bascom05/Commonty`:

- `v0.N`: an OS release. `release.json` and its signature, and what the boxes
  need that no public cache has.
- `app-v0.N`: an app release. The installers, the updater's packages and
  `update.json`.
- `index`: one release that is never a release. It holds `os.json` and
  `app.json`, each with a `.sig`, naming the newest release of its kind.

Boxes read only `os.json`, the app only `app.json`. Neither reads "latest" or
GitHub's API, which allows 60 calls an hour for a whole house. Release files are
plain downloads.

## OS releases

`commonty release --key <key>` builds every box, has the admin sign
`release.json`, uploads `v0.N`, and then signs and uploads `os.json`:

```
{ "kind": "os", "counter": N, "tag": "v0.N",
  "base": "https://github.com/David-Bascom05/Commonty/releases/download/v0.N" }
```

`release.json` carries `order`, the boxes least important first (each box's
`importance` in `fleet/boxes/<name>.json`, 0 if unset, then the name), which boxes
follow through the alerts Worker (docs/design/os.md, Update order and
reboots). `commonty release --urgent` signs one with `"urgent": true`, which
every box takes at once. Agents from before the order ignore both.

`os.json` is signed with the same release key under its own SSH namespace,
`commonty-release-index`, so a release's signature is never an index's and the
other way round. It goes up only after the release is whole.

A box checks `os.json` against fleet.json's `releaseKeys`. It rebuilds the tag
and the address from the counter and the source and takes nothing else from
the file. It refuses an index older than the release it keeps. Then it reads
`release.json` from that address, which must carry the same counter. The
source's address among `releaseCaches` stands for that release's files. During
a trial, "a release can still be fetched" means that release's own
`release.json`, never the index.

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
non-zero if the release was rolled back, failed, or waits for the boxes before
this one in the order, which it does not skip: release a fix that cannot wait
with `--urgent`. A box on a release from before the command says so and keeps
updating in its window.

## App releases

The app's update key is a minisign key (Tauri's), kept offline. It is not the
SSH release key. It was made on the admin's laptop (2026-12-03) and is kept
with the release spare, in `~/.config/commonty-os/keys/app-update`; its public
half is in `app/tauri/tauri.conf.json`, `plugins.updater.pubkey`.

1. Set the version, `0.N.0`, in `app/tauri/Cargo.toml` and
   `app/tauri/tauri.conf.json`.
2. Build the installers and updater packages (CI).
3. Offline, sign each updater package so that its trusted comment names the
   version: the app refuses a package whose signature does not
   (`requireSignedVersion`). Tauri's key file is a minisign secret key in
   base64:

   ```
   base64 -d update.key > update.minisign
   minisign -S -s update.minisign -m <package> \
     -t "timestamp:$(date +%s)	file:<package>	version:0.N.0"
   base64 -w0 <package>.minisig > <package>.sig
   ```

4. Write `update.json` with the version, and each platform's package address
   and `.sig` contents. Publish `app-v0.N` with all of it, never as latest:
   `gh release create app-v0.N --latest=false ...`.
5. Write `app.json` and sign it the same way (any trusted comment):

   ```
   { "kind": "app", "version": "0.N", "tag": "app-v0.N",
     "base": "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.N" }
   ```

   Upload it, the file first and its signature second:
   `gh release upload index app.json --clobber`, then the same for
   `app.json.sig`.

The app accepts `app.json` only if it names exactly that tag and address for a
version newer than its own. It builds `update.json`'s address itself.

## The move away from "latest"

Boxes on an agent from before the index (home1 today) read
`releases/latest/download` from the fleet.json they were built with. A release
with the new agent reaches them that way and brings the new fleet.json with it.
Until home1 has kept such a release:

- every OS release is marked latest (`commonty release` does this);
- app releases and the `index` release never are.

The new agent also falls back to `latest/download` when it cannot download
`os.json`. Once home1 has kept a release with the index, remove that fallback
(`release::latest` in `core/cli/src/shared/release.rs`, its use in `locate`, and in
`previous` in `core/cli/src/releases/publish.rs`). After that, OS releases no longer
need to be marked latest.
