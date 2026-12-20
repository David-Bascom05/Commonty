# Passwords

Status: design started 2026-12-20 (David, in conversation); exploration of
Vaultwarden on a box, and of Vaultwarden on each member's device, done the
same day (below), and a survey of prior art (Prior art). Nothing built.

A password manager for members: logins, cards, notes and passkeys, filled in
automatically in browsers and on phones, shared within a family or an
organisation.

## Decided

- Use the official Bitwarden apps and browser extensions (David, 2026-12-20).
  They are mature, audited and free, and give autofill on every platform. We
  build no password manager, extension or phone autofill of our own.
- Point them at a Bitwarden-compatible server run by Commonty, not
  bitwarden.com. Default: Vaultwarden. Before committing to it, explore how
  well it integrates with Commonty (David, 2026-12-20): see Exploration.
- Members only (David, 2026-12-20): every member gets a vault; guests do
  not.
- Sharing is by shared folders (David, 2026-12-20): a member shares chosen
  items or folders with their family or organisation, as Bitwarden
  organisations and collections. Each personal vault stays private: nobody
  else, an organisation's owners included, sees it.

## Why it fits

- Bitwarden is end-to-end encrypted: a vault is locked on the member's devices
  with keys from their master password. The server holds only ciphertext, so a
  box running it cannot read anyone's passwords. That matches "no box is
  trusted", with the limits in Threats.
- The official apps load no code from the server. Bitwarden's web vault does,
  so it is not served from boxes (a hostile box could serve a fake one).

## Exploration

Checked 2026-12-20 against Vaultwarden's source on `main`, its wiki,
`.env.template`, release notes and advisories, Bitwarden's client source,
and the ETH Zurich study of Bitwarden under a malicious server (Scarlata,
Torrisi, Backendal, Paterson, "Zero Knowledge (About) Encryption", USENIX
Security 2026). Latest Vaultwarden release: 1.37.5 (2026-11-01). The old
system ran Vaultwarden 1.37.1 with SSO and its files in object storage,
reached only over the house network; nothing of it is carried over.

Each point says what works as it comes, what needs glue we write, and what
does not fit.

### 1. Sign-in

What Vaultwarden has:

- SSO over OpenID Connect is in mainline since 1.35.0 (2025-12-27):
  `SSO_ENABLED`, `SSO_ONLY`, `SSO_SIGNUPS_ALLOWED`, `SSO_SIGNUPS_MATCH_EMAIL`,
  `SSO_AUTHORITY`, `SSO_CLIENT_ID`/`SECRET`, `SSO_PKCE` (on by default). It
  keeps `{iss}/{sub}` per user and links a first SSO login to an invited
  account by verified email.
- The master password stays. SSO only replaces the server's check of who
  you are; the vault key still comes from the master password. Key
  Connector is not supported; trusted-device encryption was merged on
  `main` on 2026-12-09, is unreleased, and still needs a master password.
- What it needs of the provider: a discovery document whose issuer equals
  `SSO_AUTHORITY`, a client secret, S256 PKCE, the email in the ID token or
  userinfo, and userinfo whose `sub` matches.

Where it does not fit:

- Commonty has no OIDC provider and no sign-in in web pages (app.md;
  accounts.md, Signing in). One would be new: an authorize page that hands
  off to the Commonty app, which signs with the device key, and a token
  endpoint. No Worker may issue those tokens (it could sign in as anyone);
  it would run on the box running Vaultwarden, which can already do
  anything to its own sign-in, checking the device against the users log
  the box keeps.
- The browser extension and desktop app sign in with SSO through the web
  vault: they open `{server}/#/sso` and come back through
  `{server}/sso-connector.html`, which Vaultwarden hard-codes to its own
  address. So SSO on a computer needs a page served by the box, which is
  the fake web vault risk (Threats). Phones go straight to
  `/identity/connect/authorize` and would work without it (read from the
  client code, not run).
- SSO adds nothing to the vault's safety: the master password protects the
  vault either way.

Recommended: no SSO at first. A member signs in to Bitwarden with
`username@commonty.org` and their master password, with Bitwarden's own
two-step login (an authenticator app or a security key) as an option. The
tie to the Commonty account is made at registration instead (2. Accounts).
SSO can come later, for phones first, if new-device sign-in should need a
Commonty device.

### 2. Accounts

What works as it comes:

- `SIGNUPS_ALLOWED=false`: nobody registers without an invitation.
- The admin endpoints (`src/api/admin.rs`, behind the `ADMIN_TOKEN`
  cookie): invite, list, disable, enable, deauthorise (end every session),
  delete, change a member's role in an organisation, list and delete
  organisations. They are the admin page's own calls, not a documented or
  versioned API, so the glue is tested against each release.
- An invited email registers from any Bitwarden app without mail being set
  up. The server never sets a master password; the member does.

Glue (the provisioner, about 800 lines of Rust, on the box running it):

- It reads the users log the box already keeps. Members get a vault; guests
  never do; a removed or expired account's Vaultwarden user is deleted, its
  attachments with it.
- Registration needs a door. With no mail, an invitation is claimed by
  whoever registers that email first: someone who knows
  `alice@commonty.org` could register before Alice, and be let into her
  organisations. So the member opens Passwords in the Commonty app, which
  sends a request signed by the device; the box checks the device against
  the users log, invites that address and lets one registration for it
  through for ten minutes. Everything else at the register endpoints is
  refused.
- Closing (accounts.md, Closing an account): for the 90 days the vault is
  read-only, so the member can still open, export and copy it; restore
  makes it writable again; `expire-account` deletes the user. Vaultwarden
  has no read-only user, so the gate in front of it (3. Storage) refuses
  writes from a closed account. A ban does the same for its download
  period.
- The login email stays the address it registered with: Bitwarden salts the
  key with it, and a renamed account's old address still reaches it.
- Organisations cannot be made by the server: an organisation's key is
  made in a member's app (7. Sharing).

### 3. Storage

What Vaultwarden keeps:

- A database: SQLite, MySQL or Postgres. Users, items, folders,
  organisations, devices.
- Files under `DATA_FOLDER`: `rsa_key` (it signs session tokens),
  `attachments/`, `sends/`, `icon_cache/`, `config.json`. Object storage
  (S3) is experimental and only in builds with the `s3` feature.
- One process at a time: notifications, rate limits and caches are in
  memory, so two copies against one database are not safe.

What the box sees in the clear, by Bitwarden's design (ETH Zurich BW04;
Vaultwarden's schema):

- Each member's email, name, key-stretching settings, password hint (turned
  off), the server's hash of their login hash, their encrypted keys and
  public key.
- Two-step login secrets (authenticator seeds), so two-step login does not
  stand against the box.
- Devices: names, types, push tokens, last seen.
- Organisation names, who is in which, roles, policies, collection ids and
  who reaches them (collection names are encrypted).
- Per item: its type, folder, favourite and re-prompt flags, dates,
  attachment sizes; how many items each member has.
- Event logs and addresses, if kept (turned off: `ORG_EVENTS_ENABLED=false`;
  the gate removes client addresses).
- Which sites members have logins for, when their apps ask for icons
  (`/icons/<domain>/icon.png`, on by default in the apps).

The encrypted user key and the login hash let anyone holding the database
guess master passwords offline, at the cost of the member's key stretching
(the server's own 600,000 rounds do not help: the encrypted key checks a
guess without them).

Recommended: SQLite on the running box's disk, with every change kept in
Commonty storage before the member hears it was saved.

- A small gate, the only thing that talks to Vaultwarden (about 1,500
  lines): it holds each answer to a write until the database's log frames
  up to that point, and any attachment written, are stored on the boxes
  (Failover); refuses writes from closed or banned accounts; opens the
  registration door; strips client addresses; keeps `/admin` local; serves
  no web vault.
- The frames go to storage as encrypted chunks under a passwords service
  key, in a space of the fleet's, sealed to each box allowed to run it (as
  compute's per-computer save keys are scoped). A base copy is taken daily
  and older frames dropped, so an expired account's data leaves the history
  under storage's retention.
- Attachments and file Sends are stored the same way. The JWT key is kept
  with the database; icons are not kept.
- Each vault stored directly in its member's own space, as storage does
  for everything else, would need a server of our own (Writing our own
  server, below).

### 4. Reaching it

The apps need one HTTPS address. Two ways:

A. Through Cloudflare: `passwords.commonty.org` on every box's tunnel,
   forwarded over the transport to the box running it (addresses.md, Front
   doors). Cloudflare never learns which box runs it, and it works on every
   phone, iPhones included. But Cloudflare ends TLS on tunnels, so it sees
   what the server sees: every login hash and the encrypted keys (offline
   guessing), session tokens, and it can answer as the server (Threats).
   Hiding TLS from Cloudflare would need Spectrum (paid) or cloudflared on
   each client.

B. Over the private network, end to end: `passwords.commonty.org` names a
   fixed address in a fleet ULA, not any box's. The member's device carries
   it over the transport to the box running it, where TLS ends with a real
   certificate. Cloudflare holds only that DNS record. Every box allowed
   to run it keeps its own Let's Encrypt certificate for the name (DNS-01
   through the boxes Worker), so asking for one does not say which box
   runs it. Glue: a fleet service address that every member's network
   reaches, routed to whichever box holds the epoch (`commonty-network`,
   about 500 lines), and the certificates (NixOS's ACME client with a hook
   to the boxes Worker, about 300 lines).

   B needs the Commonty app's network on the device: built through the
   system on Linux and Android (one VpnService, so not beside another VPN
   on Android). Windows and macOS join only inside the app today, so their
   Bitwarden apps need a system interface there first. iPhones have no
   Commonty app, so no way in. Away from it, the apps still fill from
   their offline copy; they cannot sync or save.

Recommended: B. A would give Cloudflare what no box outside the placement
rules may have.

### 5. Failover

Vaultwarden takes one writer. The glue (about 2,500 lines, the fencing
modelled in Lean like storage's rules):

- One box runs it; the next box the placement function names keeps a warm
  copy by reading the frames as they land.
- The frames are fenced: each carries the runner's epoch, and the boxes
  holding them take frames only from the current epoch. A box takes over
  by moving the epoch at a majority of them, then replays what it lacks
  and starts Vaultwarden (about a second).
- No lost writes: the gate answers only after a majority stored the frames,
  so a write the member was told is saved survives any one box dying.
  A write in flight when the box died gets an error and the app tries
  again.
- No two writers: a box that lost the epoch, even one still running behind
  a broken link, has its frames refused, so it never answers a write as
  saved.
- Takeover within seconds: the boxes watch each other over the transport;
  the controller's minutes-long detection (control-plane-protocol.md) is
  not used. Nothing here tells the controller or Cloudflare where it runs
  (addresses.md, Copies across homes).
- Needs from storage: a fenced append (a write refused unless its epoch is
  the newest the holder saw). Storage has no such write today.

### 6. Push

- Phones get live changes only through Bitwarden's push relay. Vaultwarden
  registers with an installation id and key from bitwarden.com/host (free,
  with an email). The relay gets each phone's push token, the member's
  and device's ids, and on every change its kind, the item's id and time.
  It sees the address of the box that sends, so Bitwarden would learn
  which box runs it.
- Our feed cannot wake the Bitwarden app: its push tokens belong to
  Bitwarden's Firebase project.
- Without it, phones sync when opened or unlocked, on pull-to-refresh and
  with Sync now; autofill uses the copy on the phone. Browser extensions
  and the desktop app keep a live WebSocket to the server itself
  (`/notifications/hub`), which works over either way in.

Recommended: no relay (`PUSH_ENABLED=false`).

### 7. Sharing

What works as it comes: organisations, collections, the roles Owner,
Admin, Manager and User, per-collection access (view, view without
passwords, edit, manage), and policies (two-step login required, master
password strength, single organisation). Groups are beta
(`ORG_GROUPS_ENABLED`); custom roles are only on `main`. The Directory
Connector's import (`POST /api/public/organization/import`, with the
organisation's API key) is implemented: it adds, revokes and groups members
by an external id.

The mapping:

- A Commonty organisation, family or work, is one Bitwarden organisation;
  a member's personal vault is theirs alone in both.
- Roles: Owner to Owner, Admin to Admin, Member to User, Guest (the
  organisation's read-only role) to User with view-only collections. A
  person with grants only gets the collections granted.
- Teams to groups, once groups are out of beta.
- A collection is a Passwords thing for grants (accounts.md, Access):
  Read and Comment to view, Write to edit, Manage to manage.

What needs glue (the provisioner again): membership and roles follow the
organisation's access record, by the import endpoint and the admin role
change, with the Commonty account as external id. Removal revokes at once.

What does not fit:

- An organisation's key is made in a member's Bitwarden app, and so are
  collections, whose names it encrypts. The server cannot make either.
- A new member joins only once an owner or admin's app confirms them,
  encrypting the organisation key to their public key, which the server
  supplies. Confirming stays a click for an owner or admin.
- Making an organisation, collections, confirming people, setting up
  two-step login, emergency access and key-stretching settings are in the
  web vault only, not the extension or phone apps. Since boxes serve no
  web vault, the Commonty app would carry one: the Bitwarden web vault
  build (GPL-3.0) as app pages in its own window, pointed at the server
  (about 300 lines and a pinned build; Open questions).
- A family's "a leaving member's things go with them" cannot be done by
  the server: organisation items are under the organisation's key. The
  leaver's app can copy them to their own vault before leaving; the
  Commonty app can offer it.
- A removed member had the organisation key; Bitwarden does not change
  it. What they saw, they keep (Threats).

### 8. Recovery

- The vault is the master password's alone: Commonty's recovery key cannot
  open it, and losing the master password loses the vault.
- Emergency access works (`EMERGENCY_ACCESS_ALLOWED`): a member names
  someone who can ask for their vault and gets it after a wait the member
  chose, unless the member refuses in time.
- Bitwarden's account recovery (an organisation's admins reset a member's
  master password) needs mail in Vaultwarden, and it is the key escrow the
  ETH Zurich attacks BW01 and BW02 went through. It would let an
  organisation's admins open a personal vault, which the sharing decision
  rules out. Off (no ResetPassword policy).
- One option is glue: the Commonty app keeps the master password, or an
  encrypted export, in the member's own space, which the recovery key
  reaches. That ties the vault to the Commonty account: whoever unlocks a
  member's Commonty app could open it too.

Recommended: master password only, emergency access offered, no account
recovery.

### 9. Licence and updates

- Vaultwarden is AGPL-3.0, as Commonty is; the web vault build is GPL-3.0,
  which the AGPL may be combined with. Run unmodified, Vaultwarden needs
  only its source linked.
- Releases: about monthly, minor ones 2.5 to 5 months apart (1.35.0
  2025-12-27, 1.36.0 2026-05-03, 1.37.0 2026-07-24, 1.37.5 2026-11-01).
- New Bitwarden apps often need a newer server: 1.37.0 for apps 2026.7.0
  and later, 1.37.2 for 2026.8.0. The apps update themselves from the
  stores and we cannot hold them back, so a release must follow within
  days, by the urgent path (os.md, Updates in waves).
- Advisories are frequent, mostly in organisation and collection access:
  1.37.4 (October 2026) fixed revoked or unconfirmed members keeping access
  to organisation items (high). Staying current matters.
- We build it from its tagged source with Nix and pin it; it is a service,
  not a library in our code.

### Writing our own server

A Bitwarden-compatible server that stores each vault in its member's own
space:

- Gains: each vault under its member's keys, quota, closing and repair
  without a copy of its own; no SQLite stream or fencing; metadata kept as
  storage keeps it.
- Costs: Bitwarden's whole API (sign-in, devices, sync, items, folders,
  organisations, collections, invites, confirms, policies, Sends,
  attachments, emergency access, notifications, login with a device), tens
  of thousands of lines, and following the apps' changes every month, which
  a team already does for Vaultwarden and still lags.
- It does not fix what the ETH Zurich attacks use: they are in the apps.
  Whatever answers the API can still do them. Only a server on the member's
  own device leaves boxes out (Vaultwarden on each device, below); iPhones
  cannot reach one.

Recommendation: Vaultwarden, unmodified, run as above. The glue is the
gate, the provisioner, the fenced stream, the service address and
certificates, and the web vault in the app: about 6,000 lines of Rust, less
than a fifth of a server of our own, with none of the monthly chase.

## Vaultwarden on each device

David's idea (2026-12-20): run Vaultwarden on the member's own device,
beside the Commonty app, and keep its data in Commonty storage. No box runs
password code; boxes hold only storage's encrypted pieces. Explored the same
day against Vaultwarden's `main` (schema of 2026-12-08), the Bitwarden
browser, desktop and Android clients' source, and a release build of
Vaultwarden on the admin's laptop.

### 1. Running it on the device

What Vaultwarden is:

- One Rust binary, about 44,000 lines, on Rocket 0.5, Diesel 2.4 and
  aws-lc-rs. No OpenSSL. It is not a library: there is no `lib` target, its
  settings are one global read from the environment at first use, and its
  WebSocket hub, rate limits and caches are process-wide statics.
- Measured on the admin's laptop (x86_64 Linux, `--release --features
  sqlite`, SQLite linked in): 39 MB stripped, 15 MB compressed; first start
  with an empty database (migrations, its JWT key made) to answering
  `/alive` in 110 ms, later starts 34 ms; 28 MB resident when idle. With
  `DOMAIN` set to a path, everything outside it answers 404.
- Platforms: upstream builds and tests Linux only (Docker images for x86_64
  and ARM). macOS is Unix and its code paths are the same. Windows has
  `cfg(not(unix))` paths for signals and logging but no upstream build, and
  aws-lc-rs needs a C toolchain and CMake there. Android (aarch64, bionic) is
  untested upstream. All three are to be proved on GitHub's runners and the
  Android emulator test before anything else is built.

How the app runs it (recommended: a separate process everywhere, not linked
in, so a crash or leak in it never takes the app down and its globals stay
out of the app):

- Linux, Windows, macOS: a Tauri sidecar binary, started by the app when it
  starts (it already runs in the tray) and stopped when it quits; the app
  restarts it if it dies, and waits on `/alive` before saying Passwords is
  ready. Settings come as environment variables: `DATA_FOLDER` in the app's
  own data folder, `DATABASE_URL` a SQLite file there, `SIGNUPS_ALLOWED`,
  `PUSH_ENABLED`, `SENDS_ALLOWED`, `EMERGENCY_ACCESS_ALLOWED`,
  `ORG_EVENTS_ENABLED`, `SMTP_*` all off, `ADMIN_TOKEN` unset (no admin
  page), icons fetched by the device itself (`ICON_SERVICE=internal`) or
  not at all (`DISABLE_ICON_DOWNLOAD`).
- Android: Android runs no binaries from an app's data folder, only from its
  native library folder, so it ships as `libvaultwarden.so` and is started
  from there (Syncthing's Android app does the same). It lives in the
  Commonty app's foreground service: the network's VpnService when the
  network is on, otherwise a `specialUse` foreground service (not
  `dataSync`, which Android 15 caps at six hours a day). Without the
  Commonty app running, the Bitwarden app cannot sync or save; it still
  fills from its own copy.
- One per person on the computer: each person's Commonty app runs its own,
  on its own port.

Reaching it only from this device's own apps:

- It listens on `127.0.0.1` only, on a port picked once at setup and kept.
- The Bitwarden apps refuse `http://` for a self-hosted server: the
  browser extension, desktop app and web vault check `https://` in their
  server dialog outside development builds
  (`self-hosted-env-config-dialog.component.ts`, `onlyHttpsValidator`), and
  the Android app forbids cleartext except to a few certificate-revocation
  hosts (`network_security_config.xml`). So it serves HTTPS itself (Rocket's
  `tls` feature is built in: `ROCKET_TLS`).
- The certificate: the app makes a certificate authority of its own on the
  device, name-constrained to the addresses `127.0.0.1` and `::1`, signs one
  certificate for `127.0.0.1` with it, and throws the authority's private key
  away. The authority goes into the device's trust store once, with the
  person's OK: the user store on Windows (one system prompt), the login
  keychain on macOS (a password prompt), on Linux `~/.pki/nssdb` for Chrome
  and Electron and each Firefox profile (and the Snap or Flatpak homes of the
  Bitwarden desktop app), on Android a user certificate installed from
  Settings, which the Bitwarden app trusts (`certificates src="user"`). Nobody
  outside the device takes part: no public name, no Let's Encrypt, no DNS.
  With its key gone nothing more can be signed, and even the certificate's own
  key, if taken, vouches only for 127.0.0.1. The certificate's lifetime with a
  user-added root (Apple and Chrome exempt those from the 398-day limit) is to
  be checked on each system.
- The per-device secret is in the path: `DOMAIN` is
  `https://127.0.0.1:<port>/<32 random characters>`, and Vaultwarden
  serves nothing outside that path. The Bitwarden apps accept a server
  address with a path. Another person on the computer, or a web page,
  cannot guess it. The person pastes the address once into each Bitwarden
  app; the Passwords screen in the Commonty app shows it with a copy button.
- Web pages: Vaultwarden sends CORS headers only for its own origin and the
  Bitwarden apps' (`util.rs`), so a page cannot read its answers, and a page
  that rebinds a name to 127.0.0.1 still lacks the path. Chrome's local
  network permission prompt adds a third wall; whether the extension is
  exempt from it is to be tested.
- Programs of the same person: they can read the Bitwarden apps' own files
  and watch the keyboard, so no secret helps; this is the same as for any
  password manager.

This breaks a rule of app.md: "There is no local web server: nothing for a
website, a browser extension or another user to reach." Here a browser
extension must reach one. It is a separate program from the app, holds no
Commonty key, and answers only on loopback under the secret path; app.md
would say so if David takes this way.

### 2. The storage backend

What has to be kept: Vaultwarden's database (31 tables; 71 migrations, five
of them in the last six weeks) and its attachment files. Three ways:

a. One SQLite file per member, synced whole through storage, one device at
   a time holding a write lease. Rejected: a phone and a laptop in use
   together fight over the lease, and the one without it cannot save; a
   device offline cannot save; and an organisation's items, written by
   several members, cannot live in one member's file. Shipping the file's
   changes safely is the fenced stream of the box option again, on devices
   that come and go.

b. A storage layer of our own inside Vaultwarden, at the data-model level:
   each item, folder and collection an encrypted record in storage, merged
   by revision. The right shape, but the database code is about 12,700
   lines (`src/db`) used throughout the API, so it is a large fork kept in
   step with every release, in the files upstream changes most. Rejected for
   that.

c. Row replication beside Vaultwarden, unchanged but for one small patch
   (recommended). Each
   device's Vaultwarden keeps its own SQLite file as it does now. The
   Commonty app copies rows in and out of it:
   - Triggers on the synced tables (after insert, update and delete) write
     each change's table, key and kind into a `commonty_changes` table
     inside Vaultwarden's own transaction, so nothing is missed and no
     Vaultwarden code changes. Migrations that rebuild a table drop its
     triggers, so the app puts them back after every start.
   - The app reads those changes and appends them, as whole rows (every
     column, so new columns ride along), to this device's own change log in
     storage: one log per device per space, written only by that device, so
     storage never sees two writers on one file (as each device's catalog is
     its own in app.md). Each entry is signed by the device key like every
     manifest entry, and carries a hybrid clock stamp and the stamp of the
     version it replaced.
   - Incoming entries from the member's other devices, and from other
     members in shared spaces, are checked (below) and written into the
     local SQLite in one transaction, with a marker the triggers see so they
     are not sent back. Vaultwarden never turns on SQLite's foreign key
     checks (off by default; it only turns them off again around
     migrations), so order within a batch does not matter.
   - Which tables: items (`ciphers`, `attachments`, `folders`,
     `folders_ciphers`, `favorites`, `archives`, `ciphers_collections`), the
     member (`users`, `user_signature_key_pairs`), organisations
     (`organizations`, `users_organizations`, `collections`,
     `users_collections`, `groups`, `groups_users`, `collections_groups`,
     `org_policies`). Device-local, never synced: `devices`, `twofactor*`,
     `sso_*`, `invitations`, `event`, `sends*`, `auth_requests`,
     `organization_api_key`, `webauthn_credentials`, `emergency_access`
     (4.), and the JWT key `rsa_key.pem`. A table the app does not know
     stops syncing for that release, with an alert, until it is classified.
   - The app refuses to run against a schema newer than the one it was
     built for (Diesel's `__diesel_schema_migrations`), so a Vaultwarden
     update and the app's table list ship together.
   - Attachments are already encrypted by the Bitwarden app; each is stored
     as a storage file in the same space as its item, and fetched to every
     device that has the item (phones too, for now; a limit per device
     later).
   - Vaultwarden's WebSocket hub is in its memory, so after applying
     incoming rows nothing tells the open Bitwarden apps. One patch, about
     50 lines: a loopback-only route under the secret path, called by the
     app with a token it made at start, that sends `SyncVault` to the
     member's apps (`send_user_update`, as imports do). The member's
     revision date (`users.updated_at`) is moved forward with the rows, so
     an app that missed the message syncs at its next check.

Why (c): Vaultwarden stays as released apart from one small patch, so its
team keeps chasing the Bitwarden apps' API for us; the sync is ours, small
and testable on its own; every device can save offline; and organisations
work, because rows go to whichever space they belong in. The cost is
following Vaultwarden's schema each release, which is additive in practice
and caught by the schema check and the tests.

Where rows go:

- The member's own rows (their `users` row, personal items and folders,
  their folder and favourite marks on organisation items) go in their
  personal space. This is new safety: the login hash, the encrypted keys,
  key-stretching settings and the item metadata of 3. Storage are no longer
  seen by any box.
- An organisation's rows go in its Passwords namespace
  (shared-content.md), and a collection with narrower access than its
  organisation in a namespace of its own (accounts.md, Keys follow grants).
  So boxes never give an organisation item's ciphertext to someone without
  Read on it. In Bitwarden the server alone decides that.
- Other members of an organisation appear in each device's database as
  stub `users` rows made from their account (id, name,
  `username@commonty.org` and public key from their signed record, a random
  login hash nobody can log in with), since Vaultwarden joins on them.
- Registering: on the member's first device, once a fresh read of their
  space shows no `users` row, the app lets one registration for their own
  address through (an `invitations` row) and the member creates their
  Bitwarden account from a Bitwarden app, choosing the master password
  there. Later devices get the row by sync, and the member signs in.

### 3. Several devices

- Each device's Vaultwarden accepts saves at once against its own copy;
  Bitwarden's own check (`lastKnownRevisionDate`, "The client copy of this
  cipher is out of date") still guards apps on the same device.
- Telling other devices: the app follows its personal space and each
  organisation's Passwords namespace on the live change feed (feed.md) with
  a new topic, `passwords`. A signal makes it read the new entries of the
  other devices' logs, apply them, and wake the local Bitwarden apps. With
  browsers and desktop apps on WebSocket, a change on one computer shows on
  another within a few seconds. A phone gets the feed's wake-up and applies
  the rows, but the Bitwarden Android app (no push without Bitwarden's
  relay) sees them only when it next syncs: when opened, unlocked, or on
  pull-to-refresh.
- Merging, one row at a time, since the app cannot decrypt the fields to
  merge them:
  - An entry whose replaced-version stamp is the row's current version
    simply wins.
  - Two concurrent changes to a row (each replaced the same version):
    the later hybrid stamp wins, ties broken by device key. A stamp is held
    to at most five minutes past the reading device's clock, as the Apps
    setting does (app.md), so a fast clock cannot pin a row.
  - For an item, the losing version is not dropped: it is kept as a second
    item with a new id and the same encrypted fields, in the same folder,
    which works because Bitwarden does not bind an item's fields to its id.
    The member sees two entries and deletes one. Losing a password changed
    on one phone to an edit of the notes on another would be worse than a
    duplicate.
  - Deletes are kept as tombstones in the logs, so a device that was away
    does not bring an item back; Bitwarden's trash (`deleted_at`) is just a
    field.
- A master password change on one device changes the `users` row
  (`password_hash`, `akey`, `security_stamp`); when it lands, the member's
  Bitwarden apps on the other devices are signed out and sign in with the
  new one, as with Bitwarden's own server.
- While the Commonty app is locked, a device keeps its new rows and sends
  them at the next unlock; it applies incoming ones only unlocked, since
  reading the spaces needs the keys.

### 4. Sharing and emergency access

Public keys from the signed account history:

- When a member registers, the app publishes their Bitwarden public key
  (and signature key, as newer Bitwarden accounts have one) as a record
  signed by one of their devices in the users log beside their account
  chain. Every device serves other members' keys
  (`/api/users/<id>/public-key`, the organisation member lists) only from
  those records, never from a box. So a box cannot hand over a key of its
  own when an organisation key or an emergency key is encrypted to someone:
  the ETH Zurich attacks BW08 and BW09, and the same swap against emergency
  access, have nothing to work with.

Organisations, mapped from Commonty's without the web vault:

- A Commonty organisation (family or work) is one Bitwarden organisation,
  its id derived from the Commonty organisation's.
- The organisation's key is made by the Commonty app of whoever turns
  Passwords on for the organisation (owner or admin): a random organisation
  key and RSA key pair, the private key sealed under the organisation key,
  the organisation key encrypted to each member's published Bitwarden public
  key, collection names encrypted under it. These are Bitwarden's own
  formats (AES-256-CBC with HMAC-SHA256, RSA-OAEP), about 400 lines of our
  own on RustCrypto's primitives. The organisation key is also kept in the
  organisation's Passwords namespace, sealed by storage like any file, so
  every member's device can read it.
- Membership follows the access record (accounts.md): when someone joins, a
  device of an owner or admin encrypts the organisation key to the
  newcomer's published key and writes their `users_organizations` row,
  confirmed. No invite, no mail, no confirm click. Leaving or removal
  deletes the row and moves the namespace to a new epoch: they keep what
  they synced and the old organisation key (Bitwarden never changes it),
  but storage gives them nothing newer.
- Roles as in the first exploration (7. Sharing): Owner, Admin, Member to User
  with edit, Guest to User with view only; collections are Passwords things
  for grants. Only Commonty grants count (Open question 8 is answered by this
  way): every device checks each incoming row against the newest access record
  it holds (a row from a device whose account lacks Write on that collection
  is dropped and reported), because a member could change their own
  Vaultwarden to write anything. Bitwarden's "hide passwords" stays what it is
  in Bitwarden, a promise the apps keep, not a lock.
- Collections are made and renamed in the Commonty app's Organisations
  screens, which hold the organisation key; Bitwarden's apps then show them.

Emergency access does not fit one's own server: in Bitwarden, the server
holds the grantor's encrypted key and enforces the waiting time, and here the
grantee's own server would be the one to wait. The wait could become a
storage rule (boxes let the grantee read the grantor's Passwords items, and
the key record, only after a request has stood unrefused for the chosen
days), but a box colluding with the grantee breaks it, the residual risk
storage already accepts for removed members. Left out of the first version.

### 5. The Bitwarden apps

- Browser extensions (Chrome, Firefox, Edge, Safari on Mac) and the desktop
  app: server address `https://127.0.0.1:<port>/<secret>`, once per app,
  after the device's authority is trusted. The extension has host
  permissions for every address (`host_permissions: ["https://*/*",
  "http://*/*"]`), so loopback is allowed; Firefox on Linux needs the
  authority in its own store.
- Android: the same address in the Bitwarden app, the server in the
  Commonty app (1.).
- iPhone: no Commonty app, so no server; no Passwords on iPhone, as with
  the private network way in.
- What goes or changes:
  - Push to phones: none (no relay; nothing to register from a device).
  - Web vault: not needed for sharing (4.). Kept for what only it does
    (key-stretching settings, account deletion): a pinned build shipped in
    the Commonty app, served by the device's own Vaultwarden
    (`WEB_VAULT_FOLDER`) under the secret path. Served by the device, not
    a box, it is not the fake web vault risk.
  - SSO: not needed: the member signs in to their own device's server with
    their master password.
  - Two-step login: dropped; it would guard a server on the same device.
  - Sends: dropped; a link needs a public address. A Send page through a
    box or Worker holding only ciphertext could come later.
  - Admin page: off. The app works on the database directly.
  - Login with a device (approving a new Bitwarden app from another):
    dropped for now; its requests are per device.
  - Icons: off, or fetched by the device itself; no box sees which sites.
  - Mail: none.

### 6. Keeping up with Vaultwarden

- What we carry: the 50-line notify patch, the trigger list and table
  classes, the schema check. Upstream would likely not take the patch (it
  serves only this use); it touches no file upstream changes often.
- Each Vaultwarden release: rebuild with the patch, run the replication
  tests (below), compare the migrations since the last release and classify
  new tables and columns. Usually hours; a release with a new table, a day.
  The urgency stays (9. Licence and updates): new Bitwarden apps need a new
  Vaultwarden within days, and here it ships in an app release, not a box
  update.
- Tests: two devices' Vaultwardens and storage in one test, driven by the
  official Bitwarden command line client (`bw`, GPL-3.0) as the member:
  saves on both, concurrent edits, deletes, a master password change, an
  organisation member joining and leaving.
- AGPL: shipping Vaultwarden inside the app is distribution. The app's
  release must offer its exact source: the Vaultwarden tag, our patch and the
  build, all in the public Commonty repository and named in the app's
  About page and the release notes. The web vault build is GPL-3.0, the
  same. "Bitwarden" is Bitwarden's trademark: the feature is Passwords,
  "works with the Bitwarden apps", and the web vault is the rebranded build
  Vaultwarden already uses.

### 7. Effort

First version (logins, cards, notes, TOTP codes, attachments, sync across a
member's devices, shared organisation collections):

| Part | Lines | Weeks |
| --- | --- | --- |
| Proving the builds and the apps on each system (spike) | 300 | 2 |
| Running it: sidecar, Android service, settings, health | 1,200 | 2 |
| The device's authority and trust-store install, four systems | 900 | 1.5 |
| Row replication: triggers, logs, apply, merge, tombstones, schema check | 3,000 | 3.5 |
| Organisations: keys, public-key records, membership from the access record, checks | 1,800 | 2.5 |
| The Passwords screen and first registration | 800 | 1 |
| Feed topic, notify patch | 250 | 0.5 |
| Tests with `bw` | 800 | 1 |
| Total | about 9,000 | about 14 |

The full set adds emergency access as a storage rule, Sends through a
public page, login with a device, the web vault in the app, attachment
limits per device, and a Lean model of the merge and the row checks: about
4,000 lines and 6 to 8 weeks more.

Vaultwarden on a box (Exploration, above) was about 6,000 lines of glue, about
10 weeks by the same measure, plus a fenced append that storage does not have
and a trusted box to run it.

### Comparison

| | On a box | On each device |
| --- | --- | --- |
| Runs password code | one box, chosen by placement | each member's own devices |
| Who must be trusted | the running box | nobody outside the device |
| Box sees | emails, login hashes (offline guessing), keys, item metadata, sites | storage pieces only |
| ETH Zurich attacks (KDF lowering, key swaps, org takeover) | open to the running box | nothing outside can mount them |
| Stale vault | a hostile runner can serve one | storage's anti-rollback |
| Way in | private network (no iPhone; Windows and macOS need a system interface) or Cloudflare | loopback, works on Linux, Windows, macOS, Android; no iPhone |
| Saving offline | no | yes |
| Failover | fenced stream, takeover in seconds | none needed |
| Setup per device | server address | trusting the device's authority, then the address |
| Phone | Bitwarden app syncs when the network is up | needs the Commonty app running |
| Conflicts | none (one server) | possible; the loser kept as a duplicate item |
| Sharing setup | web vault and confirm clicks | automatic from Commonty organisations |
| Emergency access | works | later, as a storage rule |
| Sends | possible through Cloudflare | later |
| Upkeep per release | rebuild and redeploy | rebuild, schema check, app release |
| Rules broken | "no box is trusted" (placement must trust it) | app.md's "no local web server" |
| Size | about 6,000 lines, 10 weeks, plus fenced append | about 9,000 lines, 14 weeks |

### Threats for the embedded version

- A hostile box. It holds the logs' pieces: it learns, from sizes and
  timing, roughly how often a member saves and how much. It can withhold
  new entries (a device stays stale until another box answers) and cannot
  roll back a space past what a device has seen (storage.md, Anti-rollback),
  forge an entry (signed by device keys), change key stretching, swap a
  public key or add a member to an organisation (the users log and access
  record, checked on every device).
- Another person on the same computer, or a web page. Loopback only, the
  secret path, HTTPS with an authority that vouches only for 127.0.0.1, and
  no CORS for other origins.
- Malware running as the member. It can read the Bitwarden apps' tokens and
  the path, and watch the master password being typed; as for any password
  manager, accepted.
- A lost or stolen device. Vaultwarden's database (the login hash and
  encrypted key) and the Bitwarden apps' own copies allow guessing the
  master password offline, as Bitwarden's own copy on the device already
  does. The member revokes the device in Commonty, so storage gives it
  nothing more, and changes the master password.
- A member writing what they should not, through a changed Vaultwarden or
  a changed app. Rows from a device whose account lacks the rung are
  dropped by every device and by the storage gate for the namespace. A
  member with Write can still change shared items (a login's address, to
  send autofill elsewhere), as in Bitwarden.
- A removed member. They keep what they synced and the organisation key;
  storage's new epoch keeps newer items from them; the Commonty app lists
  the shared passwords they could see, to change.
- A device with a wrong clock. Its stamps are held to five minutes ahead,
  and a concurrent edit it would win keeps the other version as a
  duplicate.
- A faulty or hostile update of Vaultwarden or the app. They ship inside
  the signed app release, built from source with Nix; the same as the rest
  of the app.
- The device's authority. Its key is discarded once the certificate is
  signed; the certificate's key, if taken from the device, works only for
  127.0.0.1 on that device, where the thief already is.

### Recommendation

Vaultwarden on each device, with row replication (2c), over Vaultwarden on
a box. It is the only way where no box runs password code or sees the
login hashes, it meets "no node is trusted" without a placement exception,
it closes the attacks the first exploration left open (key swaps,
organisation takeover, key-stretching lowering, stale vaults), and it saves
offline. The costs: about 3,000 more lines, one trust-store step per device,
phones that need the Commonty app running, duplicates after concurrent
edits, no emergency access or Sends at first, and an exception to app.md's
"no local web server".

Before committing: the two-week spike in 7. (Vaultwarden built and started
on Windows, macOS and Android; each Bitwarden app syncing with
`https://127.0.0.1:<port>/<secret>` against the device's authority; one
replicated save between two devices). If a Bitwarden app cannot be made to
trust the device's authority on some system, that system falls back to a
public name pointing at 127.0.0.1 with a Let's Encrypt certificate, which
gives Cloudflare, holding the DNS, a way to obtain a certificate for it.

## Threats

These are for Vaultwarden on a box; the embedded version's are above.

- A hostile box running the server. It reads the metadata in 3. Storage,
  and can guess master passwords offline. Against the apps (ETH Zurich,
  2026): it can lower key stretching at the next login (BW07; Bitwarden now
  keeps at least 5,000 PBKDF2 rounds, against 600,000 by default), swap
  fields of items made before July 2024 (BW05, BW06), slip a member into an
  organisation of its own (BW08) and take over an organisation's key as it
  is made (BW09), which reads its shared items. BW01, BW03, BW11 and BW12
  are fixed in the apps; Bitwarden plans signed organisation membership for
  BW08 and BW09. It cannot read a personal vault without the master
  password. What meets it: only boxes the placement rules allow run it
  (Open questions); Argon2id and a strong master password, enforced for
  organisation members by policy; and nothing outside the boxes allowed
  to run it learns which one does.
- Cloudflare watching. With way B it sees one DNS record and a
  certificate request, never the traffic: the transport is end to end, and
  relays are boxes. With way A it would see what the server sees, the
  login hashes included.
- A stolen device. The apps keep the vault encrypted and lock with the
  master password, a PIN or biometrics. An unlocked one is the vault. The
  member ends its sessions (Bitwarden's deauthorise, or the provisioner
  when a Commonty device is revoked) and changes the master password, since
  the thief can guess at the copy on the device.
- A removed member keeping access. The provisioner deletes or revokes them
  as soon as the box holds the log record, and their sessions end. What
  their devices synced stays readable to them, and the organisation key
  does not change, so shared passwords they could see are changed; the
  Commonty app lists them for the organisation's admins.
- A box serving a stale vault. The apps accept an older vault (no rollback
  check was found in them, not audited): a changed password comes back, a
  removed member's access returns. A box that lost the epoch cannot save
  writes, and the service address follows the epoch; a hostile runner can
  still serve an old copy, which only placement meets.
- A fake web vault. Boxes serve none (`WEB_VAULT_ENABLED=false`), and with
  no SSO no flow sends a member to a page on a box. The one web vault is in
  the Commonty app. A look-alike site can still ask for a master password;
  members never type it into a web page.
- The admin page. `/admin` answers only on the box itself, to the
  provisioner, its token made on the box and kept in its secrets.

## Prior art

Surveyed 2026-12-20 from each project's releases, source and documentation,
published audits, and the ETH Zurich study (Scarlata, Torrisi, Backendal,
Paterson, USENIX Security 2026: Bitwarden, LastPass and Dashlane under a
malicious server; 1Password answered for its own design). Sources are
listed at the end.

The bar is Commonty's: boxes, Cloudflare and every server are untrusted;
devices are trusted. So for each: must its server, if it has one, be
trusted, and could Commonty storage carry its data instead?

### Comparison

| | Trust model | Fits untrusted storage | Autofill | Passkeys | Sharing | Licence | Effort for us |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Bitwarden apps, Vaultwarden on a box | server holds ciphertext but is trusted for keys, key stretching and membership (ETH: 12 attacks) | no: the running box is trusted | browsers on Windows, macOS, Linux; desktop app; Android autofill and credential provider; iOS | yes, incl. Android, iOS, Windows 11 system provider | organisations, collections, per-collection rights | GPL-3.0 apps, AGPL-3.0 server | about 6,000 lines plus a fenced append (Exploration) |
| Bitwarden apps, Vaultwarden on each device | the server is on the trusted device | yes, by row replication | as above, no iPhone | as above | as above, keys from signed records | as above | about 9,000 lines (Vaultwarden on each device) |
| KeePassXC with KeePassXC-Browser | a file, no server | yes: the file is the unit | Chrome, Firefox, Edge, Brave, Vivaldi on Windows, macOS, Linux; no Safari; no Flatpak or Snap browsers but Ubuntu's Firefox | yes, through the browser extension only | KeeShare (KeePassXC only) or a shared file | GPL-3.0 | about 4,000 lines for the family (below) |
| KeePassDX (Android) | a file, no server | yes, through Android's document picker | autofill service and credential provider | yes (4.2, 2025) | a second open file | GPL-3.0 | in the row above |
| Keepass2Android (Android) | a file; built-in WebDAV, SFTP and cloud sync with merge | yes | autofill service, its own keyboard | yes (1.16, 2026) | several open files | GPL-3.0 | in the row above |
| KeePassium, Strongbox (iOS, macOS) | a file, through the iOS Files provider | yes, once a Commonty iPhone app has a File Provider | iOS AutoFill | yes | a second open file | GPL-3.0, AGPL-3.0; both freemium | iPhone later |
| Proton Pass | Proton's server only | no: no self-hosting | browsers; Windows, macOS, Linux apps; Android; iOS | yes | shared vaults and items | GPL-3.0 clients, closed server | not possible |
| 1Password | 1Password's server only; SRP and a Secret Key | no | every platform | yes, incl. Windows 11 provider | vaults | proprietary, paid | not possible |
| LastPass, Dashlane | the vendor's server only (ETH: 7 and 6 attacks) | no | every platform | yes | yes | proprietary | not possible |
| Passbolt | server; OpenPGP per user; server hands out public keys | no | browsers, Android, iOS; desktop app Windows only | as a second factor (5.17); as items "upcoming" | folders, groups, per-item rights | AGPL-3.0 (CE) | its own server on a box: the same trust problem |
| Psono | server; NaCl client-side | no | browsers, Android, iOS | as a second factor | shares, groups | Apache-2.0 CE (per third parties) | as Passbolt |
| Padloc | server; SRP, AES-GCM | no | browsers; Tauri desktop and phone apps (4.4.0, December 2026) | not listed | organisations, groups, vaults | AGPL-3.0 | as Passbolt |
| AliasVault | server; Argon2id, AES-GCM | no | browsers, Android, iOS | yes (0.24) | basic | AGPL-3.0 | as Passbolt; young (0.32) |
| pass, gopass | files (gpg or age) in git | yes: git over untrusted remotes | browserpass, gopassbridge; Android Password Store archived 2024; Pass for iOS | no | recipients per folder | GPL-2.0, MIT | small, but no phone autofill |
| Enpass | a file, bring-your-own sync (WebDAV, folders, Wi-Fi) | yes for sync; sharing goes through Enpass Hub | every platform | yes | through Enpass's servers or shared drives | proprietary | not open source |
| Buttercup | a file | yes | browsers, phones | no | no | GPL-3.0 | archived (2025) |
| PearPass | peer to peer (Holepunch) | its own transport, not storage | desktop, browsers, Android, iOS | not yet (reviewers) | basic | open source (Apache-2.0 per one listing) | new; a second runtime |
| Keyguard | client for Bitwarden servers and KDBX files | as KeePass | Android, Windows, macOS, Linux; extension through the desktop app | yes, CXP on Android | Bitwarden's | source-available, All Rights Reserved; premium features | not open source |
| Apple Passwords, Google Password Manager | the vendor's cloud, end-to-end encrypted (iCloud Keychain; Google's PIN) | no | their own platforms; iCloud Passwords on Windows; Chrome everywhere, Linux included | yes | family groups | proprietary | not possible |

### The serious candidates

**Bitwarden apps with Vaultwarden.** The widest autofill and passkey
coverage of anything open source: extensions in every desktop browser,
Android autofill and credential provider, Windows 11's passkey manager API
(November 2025, Bitwarden and 1Password first), and the FIDO Credential
Exchange Protocol for moving passkeys in and out on Android and iOS. The
richest sharing. The server is the weak point: ETH Zurich showed twelve
attacks by a malicious server (key swaps, lowered key stretching,
organisation takeover). Bitwarden says all are addressed: seven fixed or in
remediation, three accepted as design. Its V2 encryption, with signing keys,
is the first step to signed organisation membership. Vaultwarden 1.38.0
(2026-12-20) brings V2 encryption, passkey login with PRF unlock and
experimental custom roles, and is needed by clients 2026.12.0 and later:
the monthly chase of Exploration, 9. Run on each device, the server is no
longer anyone else's, which is why this doc recommends that way.

**The KeePass family.** The only mature ecosystem built around a file on
untrusted sync, with independent implementations of one open format
(KDBX 4): KeePassXC on Windows, macOS and Linux with its browser extension,
KeePassDX and Keepass2Android on Android, KeePassium and Strongbox on iOS.
They store passkeys the same way: the `KPEX_PASSKEY_*` entry fields
KeePassXC defined are in the source of KeePassDX, Keepass2Android,
KeePassium and Keyguard, so a passkey made in one fills from the others.
Merging is built in (by entry id, last-modified time, history and a list of
deleted entries): KeePassXC offers to merge when the file changes under
unsaved edits, Keepass2Android offers merge or overwrite, KeePassDX merges
on reload. Audits: KeePassXC 2.7.4 (Molotnikov, 2023), ANSSI's CSPN
certification of 2.7.9 on Windows (2025), EU-FOSSA on KeePass 1.x (2016).
KeePassXC 2.8.0 (2026-10-21) fixed five vulnerabilities, two in browser
integration.

What it lacks:

- Sharing is per file. A family or organisation gets a file of its own;
  whoever has its key reads and writes all of it. View-only or narrower
  access means another file. KeeShare (a group exported, imported or
  synchronised through a separate file) is KeePassXC only, and its guide
  says it cannot tell when a valid signer's older copy is put back.
- KDBX authenticates with an HMAC under the file's key: it stops storage
  forging or changing a file, not a key holder, and nothing in it stops a
  rollback. Storage's device signatures, access record and anti-rollback
  would supply both.
- Passkeys on computers only through KeePassXC-Browser: no system passkey
  provider on Windows 11 or macOS. No Safari; Flatpak and Snap browsers on
  Linux are not supported (Ubuntu's Firefox Snap excepted).
- A different app on each platform, each with its own look; the iOS apps
  are freemium.

Fit: the vault is a file, which storage already keeps encrypted, versioned,
per space, with anti-rollback. No server runs anywhere and app.md's rules
stand. Glue, rough and not measured: the Commonty app keeps the Passwords
space as a local folder on computers for KeePassXC (about 800 lines) and a
DocumentsProvider on Android for KeePassDX and Keepass2Android (about
1,000); saves from two devices at once merged by `keepassxc-cli merge` on
computers and by the apps on phones (keepass-rs, MIT, has merge only as an
unstable feature); keys of family and organisation files kept in their
namespaces, and a file re-keyed when someone leaves (about 1,200); tests
(about 1,000). About 4,000 lines and 7 weeks. iPhone later, through a File
Provider in a Commonty iPhone app, which KeePassium and Strongbox read; a
server on an iPhone is not possible.

**Proton Pass, 1Password.** Polished and audited (Proton Pass: Cure53 2024,
Recurity Labs 2026; 1Password publishes its design white paper), but the
vendor's server is the only one. 1Password's answer to ETH Zurich admits
its server could hand out dishonest public keys and plans structural work.
Members may keep using them; Commonty cannot build on them.

**Passbolt, Psono, Padloc, AliasVault.** Open source, self-hostable, end to
end encrypted, and each with a server that hands out other users' public
keys and decides membership: the trust the ETH Zurich attacks use. Passbolt
v5 encrypts names and URLs but keeps users, groups and permissions in the
clear; passkeys as items are not out. Padloc revived in December 2026
(Tauri 2 apps). AliasVault is young but already a passkey provider. On a
box, each has Vaultwarden-on-a-box's problem with weaker autofill and fewer
users.

**pass and gopass.** The purest fit for untrusted storage (a file per
secret encrypted to its recipients, git as transport), but no passkeys,
file names show the sites, and Android autofill went with Android Password
Store's archiving in 2024. Not for families.

**New and different.** PearPass (Tether's Holepunch team, 2025) syncs peer
to peer with no server and had a Secfault audit, but brings its own network
runtime instead of storage, and lacks passkeys and TOTP per reviewers.
Nothing CRDT-based is mature: secsync is a library for relaying end to end
encrypted CRDTs, not a password manager. Keyguard is a good Android and
desktop client for Bitwarden and KDBX but All Rights Reserved. Apple's and
Google's managers are end to end encrypted and free but tie members to one
vendor's cloud; Credential Exchange lets members bring passkeys from them.

### Ranked recommendation

1. Bitwarden apps with Vaultwarden on each device (as recommended above).
   The best autofill and passkeys on every platform Commonty targets,
   Windows 11's system passkey provider included; sharing that maps onto
   Commonty organisations collection by collection; no box trusted. Costs:
   about 9,000 lines, a loopback HTTPS server (an exception to app.md), a
   trust-store step per device, the monthly Vaultwarden chase, no iPhone.
2. The KeePass family over Commonty storage. The closest fit to the trust
   model as it comes: no server anywhere, storage carries a file it already
   protects, an open format with several implementations and one passkey
   format, and a way onto iPhones. About half the glue and no exception to
   app.md. It loses on sharing (per file, no view-only inside one), on
   passkeys on computers (browser extension only), and on one look across
   platforms. Worth trying in the same spike as 1, and the fallback if a
   Bitwarden app cannot trust the device's authority.
3. Bitwarden apps with Vaultwarden on a box. The same apps and less setup
   per device, but the running box is trusted with login hashes and placed
   to mount the ETH Zurich attacks, and it needs a fenced append storage
   lacks.

Not recommended: Proton Pass, 1Password, LastPass, Dashlane, Apple, Google
(the vendor's server only); Passbolt, Psono, Padloc, AliasVault (a server to
trust, weaker autofill); pass and gopass (no phone autofill, no passkeys);
Enpass and Keyguard (not open source); Buttercup (archived); PearPass (too
new, its own transport).

### Sources

- ETH Zurich study:
  https://www.usenix.org/conference/usenixsecurity26/presentation/scarlata,
  https://eprint.iacr.org/2026/058
- Bitwarden's answer:
  https://bitwarden.com/blog/security-through-transparency-eth-zurich-audits-bitwarden-cryptography/
- 1Password's answer:
  https://1password.com/blog/eth-zurich-zero-knowledge-malicious-server-review
- Vaultwarden 1.38.0:
  https://github.com/dani-garcia/vaultwarden/releases/tag/1.38.0
- Windows 11 passkey managers:
  https://techcommunity.microsoft.com/blog/windows-itpro-blog/windows-11-expands-passkey-manager-support/4467572
- Credential Exchange:
  https://bitwarden.com/blog/security-vendors-join-forces-to-make-passkeys-more-portable-for-everyone/,
  https://fidoalliance.org/specs/cx/cxf-v1.0-ps-errata-20260309.pdf
- KeePassXC 2.8.0: https://github.com/keepassxreboot/keepassxc/releases/tag/2.8.0;
  user guide (KeeShare limits, remote sync, passkeys, browsers):
  https://keepassxc.org/docs/KeePassXC_UserGuide; merging on external
  change: https://github.com/keepassxreboot/keepassxc/pull/10612; audits:
  https://keepassxc.org/assets/pdf/KeePassXC-Review-V1-Molotnikov.pdf,
  https://www.privacyguides.org/news/2025/11/25/keepassxc-awarded-anssi-security-visa/
- KeePass merge rules: https://keepass.info/help/v2/sync.html
- KeePassDX: https://github.com/Kunzisoft/KeePassDX/releases,
  https://discuss.privacyguides.net/t/keepassdx-on-android-now-supports-passkeys/32198
- Keepass2Android: https://github.com/PhilippC/keepass2android/releases,
  https://github.com/PhilippC/keepass2android/blob/master/docs/Documentation.md
- The shared passkey fields, in source: KeePassDX
  `database/src/main/java/com/kunzisoft/keepass/model/PasskeyEntryFields.kt`,
  Keepass2Android `src/Kp2aPasskey.Core/PasskeyStorage.cs`, KeePassium
  `KeePassiumLib/KeePassiumLib/db/passkey/EntryField+passkey.swift`,
  Keyguard `KeePassPasskeyCodec.kt`
- KeePassium: https://github.com/keepassium/KeePassium; Strongbox:
  https://github.com/strongbox-password-safe/Strongbox
- keepass-rs: https://github.com/sseemayer/keepass-rs
- Proton Pass audits: https://proton.me/blog/proton-pass-audit-2026,
  https://proton.me/blog/pass-open-source-security-audit
- Passbolt: https://alternativeto.net/news/2026/10/passbolt-5-17-brings-passkeys-for-mfa-autofill-enhancements-and-pin-codes-in-quickaccess/,
  https://www.passbolt.com/docs/admin/metadata-encryption/encrypted-metadata
- Psono: https://psono.com/security,
  https://doc.psono.com/admin/asvs/v07-cryptography.html
- Padloc: https://github.com/padloc/padloc/releases/tag/v4.4.0,
  https://padloc.app/assets/audit_reports/NCC_Group_OpenTechnologyFund_PadlocCryptoReview_Report_2019-08-23_v1.1.pdf,
  https://public.opentech.fund/documents/report_padloc-2022.pdf
- AliasVault: https://github.com/aliasvault/aliasvault,
  https://aliasvault.net/blog/aliasvault-turns-two
- gopass: https://github.com/gopasspw/gopass; Android Password Store
  (archived): https://github.com/android-password-store/Android-Password-Store
- Enpass: https://dl.enpass.io/docs/whitepaper/enpass-security-whitepaper.pdf
- Buttercup (archived): https://github.com/buttercup/buttercup-desktop
- PearPass: https://pass.pears.com/,
  https://davescomputertips.com/pearpass-password-manager-introductory-review/
- secsync: https://github.com/nikgraf/secsync
- Keyguard: https://github.com/AChep/keyguard-app
- Google Password Manager passkeys:
  https://developer.chrome.com/blog/passkeys-gpm-desktop,
  https://developers.google.com/identity/passkeys/supported-environments
- iCloud Passwords on Windows:
  https://support.apple.com/guide/icloud-windows/icw76039ec0f

## Open questions

For David, one at a time, most important first:

1. Where it runs: on each member's device, with row replication through
   storage (recommended: no box runs password code; needs an exception to
   app.md's "no local web server" and a trust-store step per device), or
   on a box? On each device, questions 2 to 5, 7, 8, 10 and 12 fall away
   or are answered by that design; 6, 9 and 11 remain.
2. Way in: the private network only (B: Cloudflare sees nothing; needs the
   Commonty app's network on the device, so no iPhones, and Windows and
   macOS need a system interface first), or Cloudflare's tunnels (A: every
   device; Cloudflare can guess master passwords and act as the server)?
3. Which boxes may run it: TPM-attested boxes only (admin boxes until boxes
   attest), or any box?
4. Sign-in: Bitwarden email and master password with the Commonty app's
   door at registration, or SSO with the Commonty app as the provider?
5. Should the Commonty app carry Bitwarden's web vault for making
   organisations, collections and two-step login?
6. Recovery: master password only with emergency access, or the Commonty
   app keeping the master password in the member's space?
7. Phone push through Bitwarden's relay, or none?
8. Collection access: kept from Commonty grants, or set in Bitwarden by the
   organisation's admins?
9. A closed or banned member's vault: read-only for the period, or turned
   off?
10. Mail from Vaultwarden (new-device notices, invites) into members'
    Commonty inboxes, or none?
11. Website icons: leave them on (the running box sees which sites members
    have logins for), or ask members to turn them off?
12. Sends (sharing a secret by link): off, or public through Cloudflare
    for the link page only?
