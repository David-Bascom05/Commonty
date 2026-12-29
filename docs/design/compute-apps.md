# One-click apps on a computer

A computer's page has **Apps** (2026-12-29): programs installed with one click,
opened with one, updated and backed up without being asked. All of the table
are built. For computers of today, over their owner's own login, as the desktop is ([compute.md](compute.md)): no box release.

## The nine

| App | For | Licence | Images | Download |
|---|---|---|---|---|
| PostgreSQL 18 | database | PostgreSQL | postgres | 169 MB |
| MariaDB LTS | database | GPL-2.0 | mariadb | 106 MB |
| Valkey 9 | cache, queues | BSD-3-Clause | valkey | 47 MB |
| Node-RED | automations | Apache-2.0 | node-red | 239 MB |
| WordPress | a website | GPL-2.0-or-later | wordpress, mariadb | 388 MB |
| Uptime Kuma | tells when a site is down | MIT | uptime-kuma | 619 MB |
| Paperless-ngx | scanned papers, searchable | GPL-3.0 | paperless-ngx, valkey | 1011 MB |
| Actual Budget | a household's money | MIT | actual | 122 MB |
| FreshRSS | news feeds | AGPL-3.0 | freshrss | 88 MB |

Chosen for: a free licence, the project's own image for both processors, one
page or one port, and nothing Commonty does itself (so no Nextcloud, Immich,
Jellyfin, Gitea or Vaultwarden). Left out for their licence: n8n, Open WebUI.
Left out as untested: JupyterLab, whose current images are on quay.io alone.
The app ships none of them, only their names, addresses and hashes: the
computer fetches each from its maker, unchanged.

## How one is installed

- With **Podman**, as the owner and not as root, from the computer's own
  packages. Each app is a unit of the owner's systemd (Quadlet), so it starts
  with the computer and its log is in the journal.
- A **recipe** is one entry of a file in this repository: the images by
  SHA-256, the port, the folders it keeps, the memory it needs, how to tell
  that it is up, and which first password it wants (`app/computers/src/apps.json`).
  It holds no script for the computer: the one program that installs reads
  them all (`apps.sh`), and `apps.rs` holds each to the form before it is used.
- A recipe may give a settings file its data starts with. It is written once,
  only where the app runs as the owner's own user, and is the owner's from
  then on: an update never writes over it.
- An app of two programs, as Paperless-ngx with its Valkey, shares one network
  of its own: the second is reached at `127.0.0.1` from the first, and by
  nothing else on the computer.
- They are installed one after the other, by a unit of the owner's that goes on
  when the app is closed. A slow computer is waited for; an app that ends
  again and again is not, and its own last words are shown.
- Images come from the registry with the fewest limits that has the same
  hash (GitHub's for six of them): Docker Hub counts 100 downloads in 6 hours
  for an address, which every computer of a box shares.
- Data is in `/home`, in `apps/<name>`: in the daily backup, and kept by
  Reset. The images are on the system's disk, in a store beside whatever the
  owner does with Podman (`rootless_storage_path`: without root Podman passes
  over `graphroot`, and the images would be in `/home` and in every backup); after a Reset the app fetches them again at its next
  daily look.
- It listens at `127.0.0.1` alone. **Open** is the present Open website or
  program; making one public is Sites' part, not this one's.
- Too little memory or disk is said before anything is fetched, in numbers.

## No accounts of ours

Nothing signs in to Commonty, to a registry or to the app's maker. Where an
app has a first page that makes its owner, that page opens. Where it wants a
password before it starts (the databases, WordPress's own database, Node-RED),
the computer makes one, keeps it there readable by its owner alone and never
on a command line, and the page has **Copy password**. The makers see a download from the box's address.
What an app sends its maker by itself (a look for updates, usage counts) is
switched off by the recipe where the app allows it, and named where not.

**Node-RED** has no login unless it is given one, and whoever reaches its
editor runs programs as its user: any website open in the owner's browser
could try the forwarded address. So its settings file, from the recipe, lets
in `admin` with the password the computer made and nobody else. The file reads
the password from the container's environment and holds none itself.

## What they send by themselves

Uptime Kuma asks its maker for the newest version, and WordPress asks
wordpress.org and updates itself; neither can be told not to before it
starts. Both have a switch in their own settings.

## How it is kept up to date

1. A weekly job (`.github/workflows/apps-newer.yml`, `apps_newer.py`) asks
   Docker Hub for each image's hash. Its run's summary has the newer ones of
   the same series, as the change to `apps.json`, and is red while something
   is behind or could not be asked for. It changes nothing itself: whoever
   takes them in tries them with the data of the version before; a release of
   the app carries them.
2. The owner's app sees at its daily look that a computer has an older hash.
   It stops that app, copies its folder, starts the new image, and waits until
   it is up. If it is not, the copy and the old image are put back, and the
   page says so. The copy goes once the new one is up. A version that did not
   start is not tried again by itself; a later one is.
3. A new major version of a database is never taken by itself: its files do
   not carry over. It is to be offered, with a dump and a load (not built).
4. **Remove** stops it and asks whether its data goes too.

## Its data is never the only one there is

A version that starts may change the data for good. So before any version
starts on data that was there (an update, an install after a Reset, an install
over data a removal kept) a whole copy of it is made, and one rule holds:
**while `~/apps/.<app>.before` stands, the data is not settled.**

- The copy gets that name only once it is whole and on the disk, together with
  the units and numbers of what ran before (`before` in the app's folder of
  `~/.config/commonty-apps`). It loses it in one step, when the new version is
  up: from then on the data is the new version's.
- Whatever is done to an app begins with putting such a copy back. That can be
  cut off and done again: the copy keeps its name until it is the data.
- While it stands nothing but the job may start the app, not even the computer
  coming on (`ExecCondition` in its unit). Otherwise somebody could work for a
  day in data that is then replaced. The app is off for so long; the next look,
  or **Start**, brings the version before back.
- What is replaced is moved aside first and deleted last.
- The data keeps the version it is of, also after a removal. An older version,
  or one of another series, is refused on it, in a plain sentence.
- With no room for a copy nothing is begun, and the page says how much it
  takes. Only the very version that wrote the data goes on without one.
- A first start that had to begin twice is begun anew on empty folders: a
  database cut off while it makes its files runs after that, and lets nobody in.

`apps_tests.rs` runs the script against a pretend Podman and systemd, and kills
the job or cuts the power at every one of its steps, before it and half way
through it.

Podman's own updates (`AutoUpdate=registry`) are not used: whoever holds a
maker's registry account could then run a program on every computer the same
night. The price is honest: a fix comes with our next release, not the hour it
is out, and a computer whose owner's app stays closed is not updated.

## Built in this order

1. The recipes, the installer and Valkey, on Ubuntu, Debian and Fedora; then
   the other eight.
2. Updates with the way back and the weekly job (built).
3. NixOS, once it is shown that Podman runs there without the owner's
   configuration being changed. Until then the page says it is not there yet.

Tests: each recipe installed on a real guest of each system, opened, written
to, updated, broken on purpose and put back, restored from a backup, removed;
no port open beyond the computer; two apps side by side; no room.

## Decided (2026-12-29)

- Podman from the system's packages (4.9 on Ubuntu 24.04, 5.4 on Debian 13),
  rather than Docker, whose service is root's.
- The hashes are in the app's release. A signed file read daily is the way out
  if fixes come too late.
