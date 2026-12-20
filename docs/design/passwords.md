# Passwords

Status: design started 2026-12-20 (David, in conversation); exploration of
Vaultwarden done the same day (below). Nothing built.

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
  own device would leave boxes out, and Bitwarden on iPhone and Android
  cannot reach one.

Recommendation: Vaultwarden, unmodified, run as above. The glue is the
gate, the provisioner, the fenced stream, the service address and
certificates, and the web vault in the app: about 6,000 lines of Rust, less
than a fifth of a server of our own, with none of the monthly chase.

## Threats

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

## Open questions

For David, one at a time, most important first:

1. Way in: the private network only (B: Cloudflare sees nothing; needs the
   Commonty app's network on the device, so no iPhones, and Windows and
   macOS need a system interface first), or Cloudflare's tunnels (A: every
   device; Cloudflare can guess master passwords and act as the server)?
2. Which boxes may run it: TPM-attested boxes only (admin boxes until boxes
   attest), or any box?
3. Sign-in: Bitwarden email and master password with the Commonty app's
   door at registration, or SSO with the Commonty app as the provider?
4. Should the Commonty app carry Bitwarden's web vault for making
   organisations, collections and two-step login?
5. Recovery: master password only with emergency access, or the Commonty
   app keeping the master password in the member's space?
6. Phone push through Bitwarden's relay, or none?
7. Collection access: kept from Commonty grants, or set in Bitwarden by the
   organisation's admins?
8. A closed or banned member's vault: read-only for the period, or turned
   off?
9. Mail from Vaultwarden (new-device notices, invites) into members'
   Commonty inboxes, or none?
10. Website icons: leave them on (the running box sees which sites members
    have logins for), or ask members to turn them off?
11. Sends (sharing a secret by link): off, or public through Cloudflare
    for the link page only?
