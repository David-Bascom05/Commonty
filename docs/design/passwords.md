# Passwords

Status: designed 2026-12-20 from David's decisions of that day. The first
pull request builds steps 1 to 5 of the build plan on Linux: loopback
HTTPS (`core/loopback`, shared with Music), Bitwarden's formats, sign-in
with the PIN step, records and sync, live changes. David asked on
2026-12-20 for at most three pull requests: this one; sharing, passkeys,
Sends, emergency access and attachments; the Passwords screen and the
importers. The earlier explorations (Vaultwarden on a box, Vaultwarden on each
device) and the prior-art survey are kept under Background; where they
differ from the design, the design wins.

A password manager for members: logins, cards, notes, identities, passkeys
and one-time codes, filled in by the official Bitwarden apps in browsers and
on phones, browsed and shared in the Commonty app, kept in Commonty storage.

## Decided

By David, 2026-12-20:

- Our own Bitwarden-compatible server, not Vaultwarden. It runs inside the
  Commonty app on each of the member's devices, on loopback, reachable only
  by that device's own Bitwarden apps, through a per-device secret and a
  local HTTPS certificate set up once per device. No box ever runs password
  code; boxes only hold encrypted pieces.
- Members use the official Bitwarden browser extensions and apps for
  autofill, and our own Passwords screen in the Commonty app (Commonty's
  look) for browsing, editing, sharing and the generator.
- Storage: each item, folder and setting is an encrypted record in Commonty
  storage, with no database to sync. Commonty's sync carries them between
  devices; conflicts are kept, never lost, as storage already does.
- Unlock: no Bitwarden master password. Unlocking Commonty opens the vault,
  Bitwarden's Key Connector way, with our server as the key connector. On
  top, Passwords asks for the PIN again (biometrics where available) when
  first opened or filled, stays open for a time the member sets in
  Settings, and locks when Commonty locks. Recovery is Commonty's (another
  device or the recovery key).
- Members only; guests have no Passwords.
- Sharing: Commonty's own sharing decides who can view or edit (people, a
  family or an organisation), as for Files. Bitwarden's apps only see the
  result. Other people's keys come from Commonty's signed account history,
  never from a server.
- The first version has logins, cards, notes, identities, the generator,
  TOTP, folders, sync, passkeys, shared folders, attachments, Sends and
  emergency access. Attachments are ordinary Commonty storage files. Sends
  are Commonty sharing links. Emergency access waits by Commonty's signed
  time, as the recovery key's waits do.
- Import: browser CSV exports, Bitwarden and Vaultwarden JSON (the old
  Commonty system's Vaultwarden included), 1Password, LastPass, KeePass
  `.kdbx` (passkeys and attachments included) and other common formats.

By David, later on 2026-12-20, answering the open questions:

- Send stays on in the Bitwarden apps. Our server turns a Send made there
  into a real Commonty sharing link; the Passwords screen makes them too.
- "Stay open for" defaults to 1 hour, set in Settings.
- Emergency access shares are held by the boxes and the users Worker, both
  checking signed time.
- KeePass `.kdbx` import is in the first version, passkeys and attachments
  included, with the crypto crates already in the tree (argon2, aes,
  chacha20). A new library for parsing goes to David first.
- RustCrypto's `aes` and `cbc` are approved as direct dependencies.
- Website icons are fetched by the device straight from each site and
  cached there; never through Commonty, boxes or Bitwarden.

## How it fits together

```
 this device only
 +---------------------------------------------------------------+
 |  Bitwarden extension / desktop app / Android app              |
 |        |  https://127.0.0.1:<port>/<secret>/  (local CA)      |
 |        v                                                      |
 |  Commonty app                                                 |
 |    passwords server  --  Bitwarden API, key connector,        |
 |        |                 notifications hub, icons             |
 |    Passwords screen  --  same records, Commonty's look        |
 |        |                                                      |
 |    storage client    --  records sealed by Commonty keys      |
 +--------|------------------------------------------------------+
          | the app's own encrypted connections (transport.md)
          v
   boxes: sealed pieces, signed heads; users Worker: access records
```

- The server is part of the Commonty app (Rust, in its process), not a
  sidecar: it reads the same unlocked storage client the window uses, and
  it stops when the app quits. It is a new crate, `core/passwords` for the
  server, records and Bitwarden formats, with the platform pieces (Android
  service, key-store prompts) in `app/`. The loopback HTTPS itself (the
  device's authority and certificate, the trust stores, the walls: secret
  path, owner check, `Host`, `Origin`, the HTTP reader) is a neutral crate,
  `core/loopback`, which Music's OpenSubsonic server shares: one authority
  and one certificate per device, each service on its own port with its
  own secret (`loopback/certificate.json`, `loopback/service-<name>.json`
  in the app's data folder). Removing the last service takes the authority
  out of every store.
- Bitwarden's apps never talk to anything but this server. The server never
  talks to Bitwarden. The only outside fetches are website icons (Website
  icons).
- What is stored is Commonty's own record format, not Bitwarden's
  ciphertext. The Bitwarden encryption the apps expect is made on the
  device, by the server, with keys that never leave it (Keys and unlock).
  So storage, the Passwords screen and other devices never depend on
  Bitwarden's formats, and a Bitwarden change touches only the server.
- iPhones have no Commonty app (app.md), so no Passwords there for now.
- app.md says "There is no local web server". This is one, answering only
  this device's Bitwarden apps; app.md is changed to say so in the first
  milestone's pull request.

## Records written on another device

Every record read once stays on this device, sealed as the boxes hold it
(storage.md, Reading on the device), so Passwords opens with no box in
reach. A record whose newest version has not come yet does not keep the rest
shut:

- It is asked for as Passwords opens, for two seconds at most; what comes
  later goes into the open list by itself, and every sync asks again.
- Until then the list names it, by the name an earlier version here gives it
  or by the day it was written, and never shows it as deleted. One that was
  already in the open list stays there as it was; a change made to it lands
  beside the newer version, never over it.
- An import waits, as it could add twice what is not here. An export says
  what it does not hold.

## The in-app server

- Listens on `127.0.0.1` only (and `::1` where the system has it), on a
  port picked at setup and kept. One per person on the computer: each
  person's Commonty app runs its own on its own port.
- Every address is under the per-device secret:
  `https://127.0.0.1:<port>/<secret>/`, the secret 26 random base32
  characters (130 bits). Anything outside it gets a bare 404 after a
  constant-time compare, and an address that guesses wrong ten times in a
  minute is slowed. The member pastes the address once into each Bitwarden
  app; the Passwords screen shows it with a copy button.
- HTTPS with a certificate from a certificate authority made on the device
  (Local HTTPS, below).
- On Linux, Windows and macOS it also asks the system who owns the other
  end of each connection (Linux `/proc/net/tcp` and `tcp6`; Windows
  `GetExtendedTcpTable` and the process's user; macOS `proc_pidfdinfo`) and
  closes connections from another user. Android does not tell apps this;
  there the secret alone separates apps.
- It checks `Host` is its own address and port (no DNS rebinding), takes
  no cookies (Bitwarden apps send bearer tokens), and answers CORS only for
  extension and desktop-app origins (`chrome-extension://`,
  `moz-extension://`, `safari-web-extension://`, `file://`), as Vaultwarden
  does, never for a web page's.
- States, one per account on the device:

  ```
  locked      Commonty locked: every API call 401, the hub closed
  closed      Commonty unlocked, Passwords not opened since: 401, except
              the sign-in pages, which ask for the PIN step
  open(t)     PIN step done; open until t, or until Commonty locks
  ```

  Going from open to anything else ends every session (Keys and unlock).
- On Android it runs in the Commonty app's foreground service (a
  `specialUse` foreground service while Passwords has been set up; not
  `dataSync`, which Android 15 caps at six hours a day). If the app is not
  running, the Bitwarden app cannot sync or save; it still fills from its
  own copy until its own timer logs it out.

### Bitwarden API it implements

Only what the official extension, desktop app, Android app and command
line client call. Bitwarden's web vault is not served; its own pages
(organisations, emergency access, two-step login) are replaced by the
Passwords screen. The list is the contract the tests pin (Keeping up with
Bitwarden). Checked on 2026-12-20 against the pinned clients' source (cli,
browser and desktop 2026.11.2, the Android app and the Rust SDK they share);
the corrections it made to the first draft are marked "(checked)".

```
identity
  POST /identity/accounts/prelogin          KDF answer (no client calls it for SSO; kept)
  GET  /identity/sso/prevalidate            the Android app only: {"token"} it sends back (checked)
  GET  /identity/connect/authorize          the Android app only opens this; the same page as `/`
  POST /identity/connect/token              grant authorization_code (PKCE S256) and refresh_token;
                                            password and client_credentials grants refused
key connector
  GET  /key-connector/user-keys             the master key, to a token from an open session only
                                            (the key connector address is <base>/key-connector)
  POST /key-connector/user-keys             refused: keys are made by the server, never by a client
api
  GET  /api/config                          server version, feature flags, environment
  POST /api/organizations/domain/sso/verified  the Android app's identifier lookup (checked: no
                                            client calls .../sso/details)
  GET  /api/accounts/profile                usesKeyConnector, premium, organisations
  PUT  /api/accounts/profile                name only
  GET  /api/accounts/revision-date
  POST /api/accounts/request-otp            user verification without a master password: code shown
  POST /api/accounts/verify-otp             in the Commonty app after the PIN step
  POST /api/accounts/set-key-connector-key  refused (the account already has keys)
  POST /api/accounts/key-management/user-key-id   the SDK's backfill of the user key's id: taken,
                                            and told back in sync's userDecryption (found by the
                                            command line contract test)
  GET  /api/sync                            profile, folders, collections, policies, ciphers, domains
  GET|POST          /api/ciphers, /api/ciphers/create
  GET|PUT|DELETE    /api/ciphers/{id}
  PUT  /api/ciphers/{id}/delete, /restore, /partial, /share, /collections
  PUT  /api/ciphers/delete, /api/ciphers/restore, POST /api/ciphers/move    (bulk)
  POST /api/ciphers/import                  Bitwarden's own importers land here
  POST /api/ciphers/{id}/attachment/v2      then the upload to the address it returns
  GET|DELETE /api/ciphers/{id}/attachment/{attachmentId}
  GET|POST /api/folders, PUT|DELETE /api/folders/{id}
  GET|PUT  /api/settings/domains            equivalent domains
  GET  /api/devices/knowndevice
  PUT  /api/devices/identifier/{id}/token   push token: taken and dropped (no relay)
  GET  /api/auth-requests/pending           always empty (no login with a device) (checked)
  GET  /api/notifications                   always empty
  GET  /api/ciphers/{id}/details            what the hub's change messages make the apps fetch
  POST /events/collect                      taken and dropped
notifications
  GET  /notifications/hub?access_token=     WebSocket, SignalR, MessagePack; no negotiate: the
                                            clients connect with skipNegotiation (checked)
icons
  GET  /icons/{domain}/icon.png
pages (ours, static, served from the app)
  GET  /                                    the SSO hand-off for `{base}/#/sso` links: the
                                            extension, desktop app and command line open it
                                            under the server's address, which is their web
                                            vault address (checked)
  GET  /sso-connector.html                  where the browser extension reads the code: it
                                            posts {command: "authResult", code, state}
  POST /sso/ask, GET /sso/wait              the page's own: ask the Commonty app, wait for the
                                            PIN step, then the code and the state (with
                                            `_identifier=commonty`, which the command line reads)
```

- Not implemented: organisation administration, invites and confirms,
  groups, policies management, two-step login, emergency access,
  account deletion, key rotation, login with a device, the admin page.
  The apps hide most of these for a member who is a plain User of each
  organisation; the rest answer 404, which the apps show as an error.
- Profile: `premium` is true (Bitwarden's apps show TOTP codes and attachments
  only to premium accounts), `emailVerified`
  true, `usesKeyConnector` true, email `username@commonty.org`. A renamed
  account's email simply changes: with no master password, nothing is
  salted with it.
- Policies, sent in sync for the Passwords home organisation (below):
  maximum vault timeout set to the member's timer with the action Log out,
  and remove unlock with PIN.
- Revision dates: each record keeps Bitwarden's `revisionDate`; a `PUT`
  whose `lastKnownRevisionDate` is older is refused as Bitwarden's server
  refuses it, so two apps on one device cannot overwrite each other
  blindly. The account's revision date moves on every change, local or
  synced, so an app that missed a message syncs at its next check.
- `/api/config` reports a server version string chosen per release to
  match the features we implement; clients gate features on it.

### Records in storage

Personal passwords were first designed as a namespace of the member's own
access record (accounts.md: a personal account works like a one-person organisation),
service `passwords`, thing `vault`: `s/<member>/passwords/vault/`. Its keys
follow grants as any namespace's do, which today means the member's own
devices only.

Built so far (the first pull request): the records are files under
`.commonty/passwords/` in the member's own storage, sealed by its keys,
which are the member's devices' alone. They stay there: emergency access
hands over the key of a copy, never of the person's storage.

A shared folder is a thing of its own in the sharer's access record (a
person's or an organisation's), `s/<record>/passwords/<folder>/`, holding
the items in it.

```
passwords/vault/                     (and the same in each shared folder)
  items/<uuid>.json       one item: type, name, notes, favourite, folder id,
                          login (username, password, uris with match rules,
                          totp, passkeys), card, identity, secure note,
                          custom fields, password history, attachment list,
                          reprompt, created / revision / deleted dates
  folders/<uuid>.json     a personal folder (name); vault only
  settings.json           equivalent domains, generator defaults, timer
  sends/<uuid>.json       a Send: kind, name, options, link id (Sends)
  trash/<uuid>.json       entries first seen in Trash, and when
  emergency/<grant>.json  whom the member named (Emergency access)
  files/<item>/<att>      attachments, ordinary storage files
```

- Each record is a small storage file: sealed, signed by the writing device
  and packed into bundles by storage as any small file is. Nothing in it is
  Bitwarden ciphertext; the fields are the plain values, protected by
  storage's file keys.
- Ids are UUIDs made when the item is made, so every device and every
  Bitwarden app sees the same id for the same item.
- Bitwarden's trash is the `deletedDate` field; purging (or 30 days in the
  trash) deletes the file, and storage keeps its history under its retention
  as for any deleted file.
- The 30 days begin when a version that empties Trash first sees the entry
  there, or when it was moved there, whichever is later, so an update never
  deletes anything by itself. What is seen for the first time is noted with
  its `revisionDate` in `trash/<uuid>.json`, a new file each time, so two
  devices leave no conflict and all of them name the same day. Any change of
  the entry, by an older version too, starts its days again. An entry that has
  a conflict copy, and the copy itself, go only when a person deletes them.
  Older versions ignore these files.
- By itself nothing is noted and nothing goes unless the time is confirmed: the
  users service has just told it, and this device's clock says the same within
  the two minutes a box allows. Offline, or with a clock that is off, Trash
  waits for a later look. A note from before the entry was made, or from the
  future, counts for nothing and is made anew. A person's Delete forever asks
  for no time.
- Conflicts: two devices changing one record both keep their version, as
  storage keeps both versions of a file (storage.md, Devices; in a shared
  folder, the change that lost the head's compare-and-swap rebases and
  keeps both). The server shows the second version as its own item, named
  "<name> (conflict, <device>, <date>)", in the same folder, so autofill
  still offers both. The Passwords screen puts the two beside each other: a
  person chooses for each part that differs, passkeys and attachments of both
  stay unless unticked, and the one entry made of it takes the place of both
  in one step. Nothing is chosen for them and nothing is dropped: a password
  not chosen goes among the entry's older ones, and the whole version stays in
  storage's history (storage.md), as long as that keeps versions. "Earlier
  versions" on an entry lists the last 20 that can be read and puts parts of
  one back the same way.
- A form is saved on the version of the entry it was opened from, which the
  screen sends back with it; clocks are not asked. If a sync brought another
  version since, the save lands beside that one, never over it, and the two
  are shown to choose from.
- An entry whose folder was deleted meanwhile is in no folder: every save of
  it goes through, from the screen, a browser or a Bitwarden app.
- Unknown fields from a newer app version ride along untouched, so an older
  device does not strip them.
- The device keeps every Passwords record offline (as files it has used;
  Passwords asks storage to keep its namespaces whole on every device), so
  the server answers from the device, never waiting on a box. An index of
  the records is built in memory when Passwords opens and dropped when it
  closes.
- Kept on this device: what is used stays only within 32 MB shared with other
  apps' small files, and an attachment is fetched when it is opened. "All
  entries and their files" in Passwords' settings keeps all of it here, for
  good, and what comes later follows (storage.md, Kept on this device;
  `app/passwords/src/passwords_here.rs`). It does not open Passwords: what is on
  the disk is the sealed chunks the boxes hold.

  | Threat | Met by | Tested |
  | --- | --- | --- |
  | Kept entries read with the app locked | the keys go with the lock, as for every kept thing | `kept_passwords_have_their_files_with_no_box_and_off_lets_go` |
  | They stay after Passwords is turned off on the device | while it is off nothing of it is kept, and what was is let go of | the same |
  | The list of what is kept tells which entries there are | one line for all of it, "Passwords" | `only_all_of_it_is_kept` |
- Item writes are checked as every shared write is: a device takes a record
  only when its signer had Write there in the access record it holds
  (accounts.md, The access record). A record from a writer without Write is
  dropped and reported, never shown.

### Keys and unlock

Two layers, kept apart:

- Commonty's keys protect what is stored: storage's keys for the `vault`
  namespace and each shared folder's, opened when Commonty unlocks.
- A device's Bitwarden keys make what the Bitwarden apps on this device
  see. They are made by the server when Passwords is set up on the device,
  and never leave it:

  ```
  per account, per device (app data, sealed by the device key store)
    master key        32 B random     handed to the apps by the key connector
    user key          64 B random     sealed under the stretched master key ("Key" in the token answer)
    RSA-2048 pair     private key sealed under the user key
    org key           64 B random, one per Bitwarden organisation shown
    token key         signs access tokens (the apps read the claims, never check them)
  ```

  Every item the apps receive is encrypted on the fly under the user key
  or its organisation's key, in Bitwarden's formats (EncString type 2,
  AES-256-CBC with HMAC-SHA256; RSA-OAEP for organisation keys; item keys
  where the app uses them). What an app sends is decrypted with the same
  keys and stored as a plain record. Encrypted answers are cached per
  record revision while Passwords is open.

Signing in a Bitwarden app (once per app, and again after each log-out):

1. The member chooses "Log in with SSO" in the app (the identifier, where
   asked, is `commonty`; the Android app finds it by the verified-domain
   lookup).
2. The extension, desktop app and command line open `{base}/#/sso` with
   the app's client id, redirect address, state and PKCE challenge in the
   fragment; the Android app opens `/identity/connect/authorize` with the
   same in OAuth's names (checked: the desktop app goes through `#/sso`,
   only Android goes straight). The page asks the Commonty app; the
   Commonty app comes forward and shows "Bitwarden: the browser extension"
   and asks for the PIN (biometrics where the device has them). On Android
   this is a notification that opens the prompt.
3. With the PIN step done, the page redirects to the app's own redirect
   address with a one-use code, good for 60 seconds, bound to the PKCE
   challenge and the redirect address. Redirect addresses are checked
   against the forms the pinned clients use: `{base}/sso-connector.html`
   for the extension, `bitwarden://sso-callback` for the desktop app and
   Android, `http://localhost:8065` to `8070` for the desktop AppImage and
   the command line (checked).
4. The token answer carries the user key sealed under the stretched master
   key (`Key`), the private key both as `PrivateKey` and as `AccountKeys`
   (which the extension, desktop app and command line require), `Kdf` and
   `KdfIterations` (required although nothing is derived), and
   `UserDecryptionOptions` with `HasMasterPassword: false` and
   `KeyConnectorOption.KeyConnectorUrl` (checked). The access token is a
   JWT whose claims the apps read (`sub`, `exp`, `email`, `premium`,
   `amr: ["external"]`, and `client_id`, which the apps copy into each
   refresh). The app fetches the master key from `/key-connector/user-keys`
   (`{"key": base64 of 32 bytes}`) with its new token, opens the user key,
   and syncs. `profile.usesKeyConnector` true keeps the apps from offering
   to move to a key connector.

The PIN step:

- It is the key store's own check, fresh, not a dialog of ours: the device's
  Bitwarden keys are kept in the device's key store under the name
  `passwords-keys`, read with the PIN each time (a store whose key needs no
  PIN asks the system for the person first, as for revoking a device);
  so they open only with a new user verification
  (a TPM object with the PIN as its auth value, under the TPM's lockout, on
  Linux and Windows; Windows Hello where set up; Android keystore with
  user authentication required for every use, through BiometricPrompt with
  the device PIN allowed; on macOS, a file sealed with the PIN under
  Argon2id, as the Linux fallback does, since the Mac app has no Secure
  Enclave). With
  no PIN step, the server cannot make the token answer.
- Where the device's PIN is right and does not open them, and unfinished
  entries or passwords made lately are sealed with them, the card asks for the
  PIN before: with it the same keys are kept under the PIN of now, and nothing
  is lost. Or the person opens Passwords without them. Until one is chosen
  nothing opens and nothing goes; Cancel leaves it so. What nothing opens any
  more is said the same way before it goes, and a folder that cannot be read
  counts as one with something in it.
- Then, or where nothing is sealed with them, they are made anew and kept
  under the device's PIN, and the window says so: the entries are in the
  member's storage and need none of them, and the Bitwarden apps here sign in
  again. The key store is asked once for keys the PIN does not open
  (`one-pin`, devkey.rs), as it counts each time as a wrong
  PIN. While Passwords is open, the keys it is open with are kept again
  instead, and nothing is lost.
- The Passwords screen asks the same way when first opened: Commonty's own
  lock card (the person, a lock marked "Passwords", the device PIN, Unlock,
  Cancel) as a popup over the page, never a lock page of its own (David's
  design, 2026-12-20). A Bitwarden app's sign-in shows the same card, the
  app named beside the lock.
- Then Passwords stays open for the member's time (the Passwords screen's
  settings, "Stay open after unlock": 15 minutes, 1 hour, the default, 4
  hours, or until Commonty locks; from David's design), measured
  on the system's monotonic clock from the PIN step, not from last use.
  Commonty locking (closing, idle, the computer locking) ends it at once.
- When it ends, the server forgets the Bitwarden keys and the record index,
  revokes every access and refresh token, and sends `LogOut` on the hub to
  every connected app, which logs out and wipes its local copy. The next
  fill asks for SSO and the PIN again. A hub message reaches only apps
  connected then (checked: the extension drops its connection after five
  idle minutes and the desktop app after ten, and the command line has no
  hub), so what holds is the refusal: every API call answers 401 and every
  refresh `invalid_grant`, on which every client logs out at its next
  request. The apps' own vault timeout, which the policy sets to the
  member's time, counts from their last activity, not from the PIN step,
  so it is the second wall, not the first.
- Bitwarden's own unlock cannot get round it: the vault timeout policy
  makes the apps log out (not lock) after the member's time, and the PIN
  unlock policy removes Bitwarden's own PIN. Bitwarden's biometric unlock,
  if the member turns it on, works only inside an open window: the log-out
  at the end wipes it.
- Android's Bitwarden app gets no hub message (its push is Bitwarden's
  relay, which we do not use). It learns of the end at its next request
  (refused, so it logs out) or by its own timer, which the policy sets to
  the member's time. Until then it can still fill from its copy. This is
  the one place where Commonty locking does not reach at once.

Recovery: the device's Bitwarden keys are disposable. A device that lost
them (a new phone, a reinstall, a TPM cleared) makes new ones; its
Bitwarden apps sign in again and sync everything from the records. The
records are opened by Commonty's own recovery: another device, or the
recovery key (accounts.md, Losing things). There is nothing of Passwords'
own to recover.

### Sharing, organisations and other people's keys

Commonty decides; Bitwarden displays.

- Sharing a folder is a Commonty grant, made in the Passwords screen with
  the same dialog as Files: to people, a team, a family or an
  organisation, at Read (view) or Write (edit). Guests cannot be chosen.
  Sharing with someone new asks the PIN again (accounts.md, Signing in).
- As built (`app/passwords`, `folders.rs`): a folder is a shared space of the
  record's kind `kind-4`, made in an organisation or a family. In it `name` is
  the folder's name and `items/<id>.json` an entry. "New shared folder" is
  offered by itself where the users service, everybody's app and the boxes say
  they know the kind (accounts.md, The access record). What was last read is
  kept on the device sealed to its key, and goes with the grant or when
  Passwords is turned off. A folder or an entry that cannot be read just now
  stays as it was read last, and so do the folders of an organisation whose
  record does not read; only what is really gone goes.
- A change says which version it was made on (`revisionDate`, as with one's own
  entries). Where somebody else changed the entry since, theirs stays and this
  one goes beside it, named "(changed at the same time)"; into Trash, out of it
  and deleted for good are refused then, to be looked at again.
- An entry in a folder is written by other people's devices, so its shape is
  checked when it is read as when it is written (`sharing::check`). One that does
  not pass is left out alone, the folder says how many are, and a save never
  writes over it. An app names an entry by its id only: the member's own comes
  before a folder's, and an id in two folders is changed in neither.
- Deleted, an entry goes into the folder's Trash for everybody (its
  `deletedDate`, as in a Bitwarden app) and stays there until somebody who may
  change the folder brings it back or deletes it for good.
- Somebody taken off a folder may have kept what they saw: the screen lists those
  entries, to be changed where they are used. Moving an entry in names what goes
  along: password, one-time code, passkey, older passwords.
- Not yet: a team chosen in the screen, files attached to an entry in a folder,
  and a leaving member's own copies.
- The folder's items live in its namespace, whose keys go only to those
  the grant reaches, through MLS (accounts.md, Keys follow grants). That
  is where other people's keys come in, and only from their signed account
  chains, checked by every device as for Files; the Bitwarden layer never
  encrypts to another person at all.
- What the apps see, made on each device:

  ```
  Bitwarden organisation  one per Commonty account (a person or an
                          organisation) that shares passwords with the member,
                          named as that account; id derived from its record
    collection            one per shared folder the member reaches
      readOnly            true below Write
      hidePasswords       false
      manage              false
    member's type         User, always (managing is done in Commonty)
  Passwords home          one more organisation, the member's own, holding no
                          items: it carries the SSO and key connector settings
                          and the policies above
  ```

  The organisation keys are the device's own (Keys and unlock), sent to the
  apps sealed to the device's RSA key.
- Moving an item into a shared folder in a Bitwarden app (`/share`) or in
  the Passwords screen writes the record into the folder's namespace and
  deletes it from the vault, in that order. An app sends its own copy of the
  entry: one that has not seen the newest version is refused, and so is one
  that does not say which it saw and leaves out anything the entry has. An
  entry with attached files is not moved.
- Removing someone, or narrowing their grant below Read, moves the
  namespace to a new epoch they never get, at once; their devices drop the
  collection at the next sync. What they synced before, they keep. The
  Passwords screen lists the items they could see, for the owner to change.
- An organisation set to "A leaving member's things: Go with them" (a
  family, by default; accounts.md, Organisations): the items the leaver
  made in its folders are copied into their own vault by their device,
  which still holds the keys up to the leaving.
- Bitwarden's roles (Owner, Admin, Manager), groups and the organisation
  screens of the web vault are not used. Write, Manage and Owner mean what
  accounts.md says, checked at the storage edge and on every device.

### Emergency access

A person names someone (another member, the contact) who may see their
passwords after a wait of 1 to 90 days (7 unless changed), if the person does
not refuse in time. To view and copy, never to change. Designed 2026-12-29,
not built; it stays switched off until a second reader has read the design.

1. **In the copy**: a second, sealed copy of the person's own entries, without
   Trash, one-time codes included, as the accounts cannot be entered without
   them. Passkeys, attachments, older passwords and what lies in shared folders
   are not in it; the copy says where an entry has one. When a contact is named
   the page says: "Sites you only open with a passkey stay closed to them."
2. **Where it is**: in a space of its own beside the person's storage, with a
   key of its own that opens nothing else. Only the person's devices are in
   it. It exists only while somebody is named.
3. **Sealed to whom**: that key is split in two halves, for each contact anew:
   halves of two contacts do not fit each other. Both are sealed to the
   contact's emergency key. A device of the contact makes that when they
   accept; its secret half lies in the contact's own storage, so that their
   later devices have it, and the recovery key brings it back. The person's
   device seals only to a public half signed by a way in the contact's signed
   chain.
4. **Renewed**: when the contact removes a device they make a new one, and the
   person's devices seal both halves again as soon as one is on. The contact
   keeps the old one until both halves are sealed to the new one; only a device
   the contact has now is answered. A request that is running goes on, its wait
   counted from when it was made.
5. **Who holds back**: the users service has one half, each of the person's
   boxes the other. Each waits by itself, and either half alone is random
   bytes. If the person's boxes are switched off, nothing opens.
6. **By whose clock**: the service by its own; a box by signed time from the
   pinned operators (two fresh answers, the second's earliest past the first's
   latest by the whole wait). Never a device's. No answer: it waits on.
7. **What the person sees**: "Ana asked for your passwords. They open on 5
   January", on every device at once and at each unlock, and a mail to their
   outside address. The devices ask the service and the boxes, so that one
   alone cannot keep a request quiet. Naming a contact, shortening the wait and
   allowing a new request want the PIN, and every device is told of it.
8. **One press refuses**: "Refuse", without the PIN, on any device. It holds
   once the service has it, or every box: one box of several is not enough. The
   device goes on telling them until all know, and says until then who does not
   yet. The mail's link opens a page with a button, as "Is this you?" does
   (accounts.md), for mail scanners open links by themselves. The contact
   cannot ask again until the person allows it, so nobody is worn down.
9. **After the wait**: each holder gives its half to the contact's device that
   asks, a box the sealed copy too, and the person is told. A refusal after any
   half was given out makes a new key for the copy.
10. **After each change**: the device that saves an entry writes it into the
    copy in the same sync, after the entry itself: the copy never holds up a
    save, and what failed is written at the next. Once a week a device compares
    the whole.
11. **When it is old**: the copy bears the day it was last whole. The person's
    settings say so after a week; the contact reads "As of 3 December". An old
    one is still given out, never held back for its age.
12. **A contact removed before it opened** has nothing they can read: both
    halves are deleted and the copy gets a new key.
13. **Removed after it opened**: what they saw or kept stays theirs. Nothing
    newer opens, and the person gets the list of passwords to change.
14. **Who could hand it out early**: the users service (run by Commonty, on
    Cloudflare) and any one of the boxes. None can read anything, and none
    alone gives the contact anything. The service and a box together with the
    contact skip the wait, and the service and all boxes together can hide a
    request. Where the contact runs a box, as in a family, the service alone
    holds back: the app says so when they are named. Whoever takes over the
    contact's account can ask as they can; the wait and the refusal are what
    stands against that.
15. **Order**: the users service, then the boxes, then the app, which offers it
    only where both say that they know it. Tests: early; after a refusal that
    reached the service alone, all boxes, or one of two; halves of two contacts
    put together; a refusal between the two halves; a mail link opened without
    the button; by a removed device; with the operators apart; by one holder;
    by a new device of the contact; keys renewed while a request runs; after an
    entry was changed offline; a save while the copy cannot be written. The
    release rule as a Lean model too.

### Sends

A Send (a secret or a file shared by link with anyone) is a Commonty
sharing link, as Photos' "anyone with the link" links are (photos.md):

- Made in the Passwords screen or in a Bitwarden app's Send tab: text or a
  file, an expiry, an optional
  password, an optional number of opens. The content is sealed under a
  fresh key that rides only in the link's `#` part, which never reaches a
  server; the link opens on Commonty's public link page in any browser.
- The record in `sends/` keeps what the member needs to list, copy again or
  delete it. Deleting a Send, or its expiry passing, deletes the link's
  file on the boxes; a password wraps the key with Argon2id on the
  opener's side.
- The number of opens is counted by the box that serves it: a promise an
  honest box keeps, not a lock. Whoever opened it may have kept it.
- A Send made in a Bitwarden app (David, 2026-12-20: Send stays on there):
  the app encrypts it under a fresh Send key it puts in the link it shows.
  The server opens it with the device's keys, stores it as the Commonty
  link's file (sealed under that same Send key, so the app's own link
  opens it) and keeps the record in `sends/`. For the app's link to point
  at Commonty's public link page rather than `https://127.0.0.1`, the
  server names that page as the Send address the app builds links from;
  which field of the config or environment each pinned client reads for
  it is checked in step 14, and where a client cannot be pointed there,
  the Passwords screen shows the working link to copy. The
  `/api/sends` endpoints (list, make, the file upload, change, delete,
  remove password) are implemented for this.

### Passkeys

- The Bitwarden extension, desktop app (Windows 11's passkey manager) and
  Android app (Android's credential provider) make and use passkeys as they
  do with Bitwarden's server; they are a list on a login item
  (`fido2Credentials`). The server stores them as plain fields of the item
  record: credential id, relying party, user handle, name, key, counter,
  discoverable, dates.
- Signature counters: the record keeps the highest counter seen. A conflict
  keeps both item versions as for any item, and both passkeys still work.
- Commonty's own browser extension signs in with them (extension.md,
  Passkeys).
- The Passwords screen shows passkeys and deletes them; it does not use
  them itself. Moving passkeys in and out by the FIDO Credential Exchange
  format is later.

### Attachments

- A Bitwarden app encrypts an attachment before uploading it. The server
  decrypts it with the device's keys and saves the plain file as an
  ordinary storage file under `files/<item>/<attachment>` in the item's
  namespace, where storage seals, chunks and dedups it as any file. The
  record lists its id, name and size.
- The keys are derived, not fresh (found building it): an app announces an
  attachment (`attachment/v2`) with its name and key under the item's key,
  and the server must open them without having kept the item key it sent
  earlier. So an item's key is HKDF of the user key and the item's id, and an
  attachment's key HKDF of the user key, the item and the attachment; the
  same item always shows the same key, and nothing key-like is kept. An
  upload is opened with the key the app announced (once, within ten
  minutes, for that item only); a download is sealed under the derived key
  the item's list shows, at an address given out for it once for a minute.
- Files are fetched to a device when first opened (phones do not keep every
  attachment), the same as other storage files; the record lists the id,
  name and size under `commontyAttachments`, which an app cannot set.
- An attachment taken off, or its entry deleted for good, is gone for the
  person at once; its file goes later, as another device may have put the entry
  back or changed it meanwhile. It goes after a sync of this sitting that began
  when no version of the entry named it any more, in which every box answered
  and every other device's catalog was read, and if then no version of any
  entry names it, conflict copies and Trash included. An entry that cannot be
  read counts as naming it. Otherwise it stays until the next sync, and nobody
  is told. A device that was away the whole time and put the entry back without
  having told any box cannot be known of.
- Limit: 500 MB a file, Bitwarden's own. An app's upload and download are
  streamed, never held whole. The loopback server reads the head, admits it,
  and only for a signed-in sender's attachment upload keeps the body in a file
  of its own (private, in Passwords' folder, gone with the answer; the body is
  the app's ciphertext, and never the only copy of anything, as nothing is
  answered until the member's storage has the file). The sealed file's MAC is
  checked over all of it first, in constant time; then it is opened a piece at
  a time into the storage client (`put_reader`), the vault held only to ask
  and to list, never while the file is written. A download is sealed as it is
  sent: one pass for the MAC (which comes first in the binary form), a second
  for the bytes, each a piece of 4 MiB read from the storage with the storage
  free between pieces. A file this window holds whole (adds from the screen,
  exports, a file Send, an import) stays at 50 MB.

### Push and live changes

- Between devices: Commonty's change feed (feed.md). On a signal for the
  member's own space (and after every sync) the app reads the records
  again, updates the open index, moves the revision date, and tells the
  connected Bitwarden apps (`SyncVault`). A topic of Passwords' own comes
  with the `vault` namespace; until then the own space's signals carry it.
- To the Bitwarden apps on the device: the notifications hub, SignalR over
  WebSocket as Bitwarden's server speaks it (MessagePack, our own small
  encoder for the few messages): the JSON handshake
  `{"protocol":"messagepack","version":1}` answered `{}`, then
  `ReceiveMessage` invocations carrying `{Type, Payload, ContextId}`
  (types, checked: 0 SyncCipherUpdate, 1 SyncCipherCreate, 3
  SyncFolderDelete, 5 SyncVault, 7 SyncFolderCreate, 8 SyncFolderUpdate, 9
  SyncCipherDelete, 11 LogOut) and a ping every ten seconds. Browser
  extensions and desktop apps connected then show a change from another
  device within seconds.
- Phones: FCM wakes the Commonty app as for any space (feed.md, Away and
  push), which applies the records. The Bitwarden Android app sees them
  when it next syncs (opened, unlocked, pull to refresh); it cannot be
  pushed without Bitwarden's relay, which we do not use.

### Website icons

- The apps ask `/icons/<domain>/icon.png`. The server fetches the site's
  icon itself, over the device's own internet connection (never the
  Commonty transport, a box or Bitwarden's icon service): `https://<domain>/`
  for `<link rel="icon">`, then `/favicon.ico`.
- Only public addresses: a name that resolves to a private, loopback,
  link-local or Commonty network address is refused, before connecting and
  after every redirect (at most three). Answers over 100 KB, or not an
  image by their first bytes (PNG, ICO, JPEG, GIF, WebP), are refused;
  SVG is not served.
- The lookup is made by the app itself and every address it gives is
  checked; a name with even one private address among its answers is refused
  whole, and the connection goes to the addresses that passed (no second
  lookup, so no rebinding). No proxy, no cookies; redirects are followed by
  the server's own logic, each target checked as a name again. Only `https`
  on port 443.
- Cached in the app's data folder on this device for 30 days, never in
  storage. A failure is cached a day. Turning the setting off removes what
  was kept.
- Passwords' settings has "Website icons", on by default; off, the
  server answers 404 and fetches nothing.

### Import

Two ways in, both writing ordinary records:

- The Passwords screen's importer, our own parsers: Chrome, Edge, Brave and
  other Chromium CSV, Firefox CSV, Safari and Apple Passwords CSV, Google
  Password Manager CSV, Bitwarden and Vaultwarden JSON (plain, and
  password-protected exports, which we open with Bitwarden's own scheme),
  1Password `.1pux` and CSV, LastPass CSV, Dashlane CSV, Proton Pass JSON,
  KeePassXC CSV, KeePass `.kdbx` (KDBX 3.1 and 4: AES-KDF and Argon2d/id,
  AES-256 and ChaCha20, the inner stream, attachments, and passkeys in
  KeePassXC's `KPEX_PASSKEY_*` fields), generic CSV with column mapping.
  A `.1pux` item of a kind we have none for (a server, a passport, a licence)
  becomes a note with every field of it; its files, tags and older passwords
  come along, and what cannot is said in the preview.
  The `.kdbx` crypto uses the crates already in the tree (argon2, aes,
  chacha20, hmac, sha2, flate2); its XML is read with quick-xml (approved
  for Pages; no entity beyond the five built in is ever resolved, and a
  document type is refused). Salsa20 (KDBX 3.1's inner stream) and the zip
  reader are written here, over flate2, to add no library: the first is
  tested against ECRYPT's vector, the second refuses a zip whose entries are
  not the size it declares. Read against files KeePassXC 2.7.6 (KDBX 3.1) and
  pykeepass (KDBX 4, with passkeys, attachments and a recycle bin) wrote. The old Commonty system's
  Vaultwarden: export from any Bitwarden app there as JSON and import it
  here, organisations' items included, each going to a folder the member
  picks.
- An import is stored in one step and is in the list only then. One that could
  not be stored leaves nothing there, says so until it is run again, and the
  file that was read waits for that.
- Bitwarden's own importers, through `/api/ciphers/import`: the desktop app
  and extension parse dozens of formats themselves and send the result.
- Both show what will be added before writing it, skip exact duplicates of
  existing items, keep passkeys and TOTP seeds, and import attachments
  from Bitwarden's zip export. Limits: 50 MB a file, 100,000 items, zip
  entries checked against their declared sizes.

### The Passwords screen

An app in the Commonty app (app.md, Apps), with the same switcher of spaces:

- Browse: the vault and shared folders as folders, search, favourites,
  trash, conflicts at the top until resolved.
- Edit any item type, TOTP codes shown live, password history.
- Share a folder (the Files dialog), see who has it, stop sharing.
- Generator: passwords (length, sets, ambiguity), passphrases (the EFF long
  word list, shipped with the app), usernames; its defaults in
  `settings.json`.
- Sends: make, list, copy, delete.
- Emergency access: grants made, requests to refuse, vaults given to me.
- Import and export (Bitwarden JSON, plain or password-protected).
- Passwords' own settings page, opened from its screen (David, on 0.14:
  "passwords is not its own thing in settings"): stay-open time, website
  icons, the fingerprint, "Bitwarden apps" (the address to paste, whether the
  device's certificate is trusted by each browser and app found, and a button
  to trust it), import and export, Close now, and Turn off on this device.
  Settings has no Passwords tab; an old link to it opens this page.
- Passwords is on Home on every device from the start (Settings, Apps can
  hide it, as for any app). Opening it where it was never opened sets it up
  there, in the app: one short step, the device PIN as for any unlock, then
  the list. The `start` action turns it on only when the PIN passes, so a
  wrong PIN leaves it off and nothing running; until then no server runs and
  nothing is read. Turning it off on this device keeps the tile and the
  passwords; the next opening is a first one again. The confirm windows for
  a Bitwarden app's sign-in and code still appear wherever the person is.

### Weak and reused passwords

Worked out on the device each time the entries are read (`app/passwords`,
`checks.rs`): nobody is asked, nothing is kept, and the window is told which
entries, never a password. Weak: on the list of common passwords the app has,
or fewer than 10^8 guesses with the entry's name and user name known. Reused:
the same password on another login, shared folders included, Trash not. Such an
entry says so, with the names of the others that have the same one, and "Weak or
reused" lists them, in the sidebar only while there are any.

### Leaked passwords

Only where a person turns on "Look for leaked passwords" in Passwords' settings,
as it asks an outside service, haveibeenpwned.com (`core/passwords`, `leaks.rs`).
It is given the first five characters of a password's SHA-1 and answers with
every hash it knows that begins so, some hundreds; the device looks for its own
among them. Neither a password nor a whole hash leaves the device, nor a name, a
website or who asks beyond the address the question comes from. The answer is
padded, so that its length says nothing on the line. What was found is kept in
memory until Passwords closes. A lookup that fails says so: it is never taken
for a password that did not leak. The logins in folders that others share with
the person are looked up the same way.

### An unfinished entry

What is typed in the Passwords screen and not saved, a new entry or one being
changed, is kept for the person, so that a lock that comes by itself (time,
screen lock, sleep) does not take it. After the unlock the form opens again
where it was, marked "Not saved yet".

Mail's and Pages' drafts go through `saves` (layers.md): sealed to the
account's inbox key and sent to the account's storage. That does not fit
here: it opens with the account's unlock alone, without Passwords' PIN, and it
would reach the account's other devices and the boxes, with the password in
it. A draft here is sealed the way the entries are.

The screen sends the entry as it stands at most once a second while it is
typed (`draftKeep`, with the draft's name: the entry's id, in a shared folder the
folder's before it, for other people choose the ids there; or one of its own
for each new entry). The draft is sealed as a whole: its JSON (the entry as
typed, with its id, type, folder, dates and any field the code does not know,
the draft's name and its time) is one value encrypted under a key made for
drafts from the entries' own user key, padded to a multiple of 1 KiB, in a file
whose name is a keyed hash of the draft's name (never the entry's id), mode
0600, made whole on disk before it is put in place. On disk nothing shows but
that a draft exists and its size to the next KiB. Sealing needs the key, so it
happens on every change while Passwords is open, never at the lock. It is not
a record in the member's storage: it never syncs, and the Bitwarden apps and
`SyncVault` do not see it. Nothing readable is on disk, in a log or in the
page's storage (a test reads the app's whole folder and every file name for a
made-up entry, an unknown field included). A file cut short or left half
written is removed when read; one sealed under another key is left alone.

A draft is lost only by Save or Discard of that draft: a form drops only the
draft it wrote or opened, so a blank New item and Cancel leave an older draft
alone, and after Passwords closes by itself the form opens again by itself.

Turning Passwords off on this device saves every draft first, as if Save were
pressed on each. One that cannot be saved now (Passwords is closed, the entry was
changed on another device since, its folder is gone) keeps Passwords on: the
person is told how many would be lost, and only their own second answer loses
them.

It goes when the entry is saved, discarded or trashed, when Passwords has been
turned off on this device, when its key no longer opens it, and after thirty days. A
draft of an entry another device deleted is not lost: it comes back as a new
entry, and says so. One typed in a shared folder is kept with that folder's id
and goes on there; where the person may no longer write to it, it comes back as
an entry of their own, and says so. Nothing typed goes to a
log or an error text. A version without this ignores the folder.

### Copying

A password, code or other secret copied in the app, or from the browser
extension's popup, stays on the clipboard for 90 seconds and is then taken
away, if it is still the one put there; it goes when the app is closed too. A
user name or a link stays. What others copied is never read: the system says
whether the clipboard is still ours (`clipboard.rs`).

```
Linux, X11          by who owns the clipboard
GNOME on Wayland    the same, through its X11 side: by its own way GNOME keeps
                    a copy, and takes none from a window behind
KDE and others on   the same, while Commonty is in front; from the browser's
Wayland             popup it is not possible, and that is said
Windows, macOS      by the clipboard's count of changes; kept out of its
                    history, and on Windows off the person's other computers
Android             copied by the page, and not taken away
```

Tried on X11, and on GNOME 46 and KDE 5.27 under Wayland. A clipboard history that
ignores the mark password managers use may keep it.

### Passwords made

A password made by the generator and used in a form is kept for a while, for
the form may never be saved while the site has the password already. So is one
the browser extension made and filled (extension.md). The last
twenty, each for thirty days, newest first, are one value sealed under a
key made for them from the entries' own user key, padded to a multiple of
1 KiB, in one file of mode 0600 in this device's own data folder. It is not in
the member's storage: it never syncs and is in no backup, and no Bitwarden app
sees it. No log and no error text says one (a test reads the app's whole folder).

They are read only while Passwords is open, in the generator under "Made
before", each covered until Show; Clear takes them all away. They go too when
the device leaves the account, whoever says so first (the users service at an
unlock or later, the boxes at a sync), when it is set up again, and when
Passwords is turned off on it; never because nobody answered. The thirty days
go by a confirmed time, as those of Trash do, from the first one after it was
kept.

## Local HTTPS and the per-device secret

Bitwarden's apps refuse `http://` for a self-hosted server outside
development builds (the extension and desktop app check `https://` in
their server dialog; the Android app forbids cleartext). So the server
serves HTTPS, and the device has to trust its certificate.

Setup, once per device, from Passwords' settings ("Bitwarden apps", Set up):

1. The app makes a certificate authority on the device, name-constrained to
   the IP addresses `127.0.0.1` and `::1`, signs one certificate for those
   addresses with it (rcgen, already used), and erases the authority's
   private key. Nothing more can ever be signed by it.
2. The authority goes into the trust stores below, with the person's OK.
3. The app picks the port and the secret and shows the address to paste
   into each Bitwarden app.

- The certificate is good for 20 years: Apple and Chrome apply their
  398-day limit only to public roots, not to roots the user added. Its key
  stays in the app's data folder; if taken, it vouches only for
  `127.0.0.1`, on a device the thief is already on.
- Removing Passwords from a device removes the authority from every store
  it was put in.

What each system and app does with a root the user adds:

```
Windows
  where               CurrentUser\Root (one system prompt)
  Chrome, Edge        trust it (the platform's user roots count)
  Bitwarden desktop   trusts it (Electron, the same)
  Firefox             reads Windows roots (security.enterprise_roots.enabled,
                      on by default in current releases); else its own store
macOS
  where               login keychain, trust settings for the user (password prompt)
  Safari, Chrome,     trust it
  Edge, Bitwarden
  desktop
  Firefox             reads the keychain's roots as on Windows; else its own store
Linux
  where               NSS stores, written through NSS's own PKCS#11 module
                      (libsoftokn3, present wherever these browsers are), never
                      by editing the files ourselves:
                        ~/.pki/nssdb                       Chrome, Chromium, Edge,
                                                           Bitwarden desktop (.deb,
                                                           AppImage)
                        ~/snap/<app>/current/.pki/nssdb    Snap Chromium, Snap
                                                           Bitwarden desktop
                        ~/.var/app/<app>/.pki/nssdb        Flatpak apps
                        each Firefox profile's cert9.db    Firefox (Snap and
                                                           Flatpak homes too)
  the system bundle   not used (needs root, and Chrome and Firefox do not read it)
Android
  where               Settings, Security, Encryption and credentials, Install a
                      certificate, CA certificate. Apps cannot install a CA since
                      Android 11, so the Commonty app saves the file and opens
                      that screen with a short guide.
  Bitwarden app       trusts user CAs (its network security config has
                      <certificates src="user"/>)
  Chrome (SSO page)   trusts user CAs
Every system
  Bitwarden command   reads none of these: it is Node, with Node's own bundled
  line client         roots (checked in its source, 2026-12-20). It is pointed
                      at the authority with NODE_EXTRA_CA_CERTS, a file the
                      Passwords screen offers to save
```

- Each line is a contract test on real systems (GitHub's Windows, macOS
  and Linux runners; the Android emulator) before Passwords ships there.
  The Firefox defaults, the name constraints and the 20-year life are
  checked per system in steps 1 and 8; where one fails, the
  certificate is made to suit (a shorter life renewed by a new authority
  and one more trust step, or no constraints).
- Firefox on Linux, if a profile is locked (Firefox running), is not
  written: Passwords' settings (Bitwarden apps) shows "Firefox is open: close it, then
  trust again" for that profile, and its Trust button writes it once
  Firefox is closed.
- Built in step 1 (Linux): the authority (name-constrained to 127.0.0.1
  and ::1, and to DNS names under `invalid` only, since constraints bind
  each kind of name on its own), written through NSS's softoken
  (`libsoftokn3`, opened at run time) into `~/.pki/nssdb`, Snap and
  Flatpak homes and each Firefox profile, as a certificate and an NSS
  trust object (servers only, `C,,`). Tests: certutil reads it back, a
  headless Chrome trusts the server with the store and not without it.
- Fallback, for an app that will not trust a user root on some system
  (none known): a per-device name with a random label, `<label>.lo.commonty.org`,
  whose public DNS records answer `127.0.0.1` and `::1`, with a Let's
  Encrypt certificate the device gets by DNS-01 through the boxes Worker.
  Its cost: Cloudflare, holding the DNS, could point the name elsewhere and
  get a certificate for it, so the app could be sent to a server that is
  not this device. Used only on a system where the test shows it is needed,
  and listed in Threats.

## Keeping up with Bitwarden

Bitwarden's apps update from their stores monthly and we cannot hold them
back. Vaultwarden's history shows what breaks: new required fields, new
endpoints a new feature calls, a minimum server version.

- Pinned versions: `core/passwords/clients.toml` names the client versions
  the server is tested with and the hash of each download: the command
  line client (npm), the browser extension (Chrome and Firefox builds from
  Bitwarden's GitHub releases), the desktop app (Linux AppImage; Windows and
  macOS installers), the Android APK (GitHub releases).
- Contract tests, `tests/passwords/`, against the server built from the
  branch, with storage on the boxes in VMs the app tests already use:
  - Command line client: SSO login with the PIN step answered by the test,
    each item type made, changed, trashed, restored; folders; attachments;
    import; sync after a change from a second device.
  - Extension in Chromium and Firefox, driven by Playwright: login, autofill
    on a test page, saving a new login, passkey make and use on a test
    relying party, a change on the other device appearing by the hub,
    log-out when the window ends.
  - Desktop app, driven through Electron's test hooks: login, sync, log-out.
  - Android app on the emulator (the app tests' emulator job): CA install by
    the test, login through the Custom Tab, autofill into a test app,
    passkey through the credential provider.
  - Trust-store installs on Windows, macOS and Linux runners (the table
    above).
- Recorded traffic: each contract test also saves the requests the client
  made. A fast test replays them against the server on every pull request,
  so most breaks are caught without starting the clients.
- On every pull request that touches `core/passwords`: the replays and the
  command line client. On merge: the whole set at the pinned versions.
- Daily, scheduled: the same set against the newest release of each client.
  A failure opens an issue (or adds to the open one) naming the client,
  version, failing step and the requests that differ from the recording,
  and David gets GitHub's mail. The same job diffs Bitwarden's official
  server (`bitwarden/server`, its request and response models) between its
  newest tag and the last one looked at, and lists new fields and endpoints
  in the issue, so a change is seen before an app needs it.
- A green daily run against a new version moves the pin by a pull request
  of its own. A red one is fixed and shipped in an app release by the
  urgent path (os.md, Updates in waves) within days.
- Supported: client versions from the last six months. Older ones are told
  to update.

## Threats

Each with the test that holds it. Tests live in `core/passwords` (unit),
`tests/passwords/` (contract and end to end).

- A hostile box. It holds sealed pieces: it learns roughly how often and
  how much a member saves, can withhold new records, and cannot read,
  forge, roll back past what a device saw, or add a reader. Test:
  `hostile_box_records`: a box that alters, replays, withholds or drops
  Passwords records; devices refuse the altered and rolled back, report the
  withheld, and show nothing it made up.
- A lying users Worker or Cloudflare. It cannot sign an access change, so
  it cannot add someone to a shared folder; it can delay changes. Test:
  `forged_grant_refused`: a grant not signed by a device with Manage is
  ignored by every device and box.
- ETH Zurich's malicious-server attacks on Bitwarden (lowered key
  stretching, swapped keys, organisation takeover). The only server is on
  the device; no box or Worker supplies a key or a key-stretching setting.
  Test: `keys_never_from_storage`: the server's key material and KDF answers
  come only from the device's sealed key file; a storage record carrying
  key fields is refused.
- Another person on the same computer. Loopback only, the secret path,
  the other end's user checked. Test: `other_user_refused` (Linux, Windows,
  macOS runners): a client running as a second user, with and without the
  secret, is closed.
- A web page in a browser. No cookies, no CORS for web origins, `Host`
  checked, the secret unknown to the page. Test: `web_page_cannot_reach`:
  fetches with a foreign Origin, a rebound Host and guessed paths get
  nothing, and guessing is slowed.
- Someone at an unlocked computer. Passwords needs the PIN step and closes
  on its timer. Test: `window_ends`: when the time passes or Commonty locks,
  every token is refused, every hub client gets `LogOut`, and the extension
  and desktop app (contract tests) show no vault until SSO and the PIN step
  again.
- A Bitwarden app's own unlock skipping the PIN step. The vault timeout and
  PIN policies, and the log-out at the end. Test: `bitwarden_unlock_policies`
  (contract, each client): Bitwarden's PIN unlock is not offered, and the
  timeout action is Log out at the member's time.
- Android's Bitwarden app filling after Commonty locked. Until its next
  request or its own timer (the member's time). Test:
  `android_logs_out_by_timer` (emulator): it logs out at the member's time
  and at its first request after the lock.
- A stolen device, locked. The device's Bitwarden keys open only with the
  PIN step; the desktop and extension copies were wiped at the lock; the
  member revokes the device in Commonty and storage gives it nothing more.
  Test: `locked_device_has_no_keys`: with the app locked, the key file does
  not open and the server answers nothing but 401.
- Malware or a hostile extension running as the member. It can read the
  Bitwarden apps' tokens and copies while open and watch the screen; as
  for any password manager, accepted. Test: `window_ends` holds what it can
  take to an open window.
- A hostile Bitwarden app update. The apps come from Bitwarden's stores;
  a bad one would see what it fills, as with Bitwarden's own service.
  Accepted. Test: the daily run notices behaviour changes against the
  recording, not intent.
- A replayed or stolen SSO code. One use, 60 seconds, PKCE S256, exact
  redirect address. Test: `sso_code_rules`: reuse, a late code, a wrong
  verifier and a changed redirect are refused.
- An unexpected Bitwarden app signing in. Each sign-in shows the app's name
  and needs the PIN step; Passwords' settings lists signed-in apps with
  Sign out. Test: `new_client_needs_pin`.
- A member with Write changing shared items badly (a login's address,
  to send autofill elsewhere). As in Bitwarden; storage history keeps the
  old version and the Passwords screen restores it. Test:
  `shared_write_rules`: a write from an account without Write is dropped on
  every device; a write with Write is restorable.
- A removed member. New epoch at once; they keep what they synced; the
  owner gets the list to change. Test: `removed_member`: after removal their
  device reads nothing newer and the list names every item they could see.
- An emergency grantee hurrying the wait. Two holders, signed time, refusal
  from any of the member's devices. Test: `emergency_wait` (and a Lean
  model of the release rule in `proofs/model`): a share asked before the
  wait, after a refusal, or with Roughtime disagreeing is not released;
  one holder alone gives nothing readable.
- A Send link passed on. The key is only in the `#` part; expiry deletes it
  on the boxes. Test: `send_link`: no request carries the key; an expired
  Send is gone from every box; a password-protected one does not open
  without it.
- Website icons used to reach the local network or track. Only public
  addresses, size and type checks, cached on the device, and nothing
  through Commonty. Test: `icon_fetch_rules`: names resolving to private,
  loopback and link-local addresses, redirects to them, big and non-image
  answers are refused; no icon request goes through the transport.
- A hostile import file. Size and count limits, zip entries checked, our
  parsers fuzzed. Test: `import_fuzz` (cargo-fuzz targets per format, run
  in CI for a fixed time) and `import_limits`.
- Lost edits. Conflicts keep both. Test: `concurrent_edits`: the same item
  changed on two devices offline shows both versions on both, and on every
  Bitwarden app after sync.
- The device's certificate authority misused. Its key is erased at setup;
  the certificate is constrained to loopback. Test: `ca_key_erased`: after
  setup no private key of the authority is on disk, and the certificate is
  refused for any other name.
- The fallback name pointed elsewhere (only where the fallback is used).
  Test: the contract tests record which systems need it; none may use it
  unless listed in `clients.toml`, checked by `fallback_only_where_listed`.

## Build plan

Grouped into three pull requests (David, 2026-12-20): steps 1 to 5;
then 10 to 15; then 6, 7, 16 (the screen, the importers, the daily run).
Steps 8 and 9 (Windows, macOS, Android) follow their platform pieces.

1. Loopback HTTPS: the server skeleton in `core/passwords`, the device's
   authority and certificate, the secret path, the owner check, NSS trust
   install on Linux, Passwords' settings page; app.md's exception.
   Behind a setting off until Passwords is first opened on the device
   (`start`, the PIN step). The owner check is Linux's here; Windows' and macOS'
   come with step 8.
2. Bitwarden formats: EncString, key derivation, RSA-OAEP, attachment
   encryption, password-protected export, with test vectors taken from
   Bitwarden's SDK and clients. `aes` and `cbc` (approved) for AES-CBC.
3. Sign-in: SSO authorize with the PIN step, token, refresh, key connector,
   the home organisation, policies, the window and its end. The command
   line client contract test and the extension login test land here.
4. Records and sync: the `vault` namespace, item and folder records,
   `/api/sync`, ciphers and folders, trash, conflicts as items, revision
   dates. Logins, cards, notes, identities, TOTP.
5. Live changes: the hub, the `passwords` feed topic, two devices end to
   end.
6. The Passwords screen: browse, edit, generator, settings.
7. Import: our parsers (KeePass `.kdbx` included), `/api/ciphers/import`,
   fuzzing.
8. Windows and macOS: trust installs, owner checks, key-store PIN step,
   contract tests on their runners.
9. Android: the foreground service, the CA guide, the emulator contract
   test.
10. Website icons.
11. Attachments.
12. Passkeys, with extension and Android tests.
13. Shared folders: grants, organisations and collections, moving items,
    removal.
14. Sends: Commonty links, the public page's Send view, Sends made in
    the Bitwarden apps turned into Commonty links.
15. Emergency access: escrow shares, requests and refusals, signed-time
    release, the Lean model (`proofs/model/Passwords/Emergency.lean`).
16. The daily newest-client run, the server model diff and the issue. Built
    so far: `.github/workflows/passwords-clients.yml` runs the contract test
    against the newest released command line client each day and opens (or
    adds to) an issue when it fails. The model diff (the paths the newest
    clients call against the ones we answer) and the browser and Android
    clients' runs come with their driven tests.

## Built against what is not there yet

Sends, shared folders and emergency access are built against the interfaces
the project's other parts are held to, with tests standing in for them, so
that when those parts land only the app's side of each interface is left
(`Links`, `Shared`, `Emergency` in `core/passwords`; the app returns none of
them until then, and the screen and the apps say so rather than keep what
no one can open):

- `Links` (the public link page and the boxes serving it): publish a sealed
  file under a link id with an end and a most-opens, withdraw it, and give
  the address with the key after `#`.
- `Shared` (the `vault` namespace and grants, through MLS): the folders the
  member's grants reach, with their items; a write is checked by the storage
  edge and on every device again.
- `Emergency` (the boxes and the users Worker as holders, the copy's key, the
  contact's emergency key, the requests): the two holders keep the rules in
  `emergency.rs` (`MemoryHolder` is their reference form), which still seals
  to the contact's devices.

A mismatch found when each lands is fixed then.

## Open questions

None open: David answered the first five on 2026-12-20 (Decided). New
ones found while building go here.

## Background

Kept as written on 2026-12-20, before the decisions above. The
explorations' own open questions are answered by those decisions and are
not repeated.

### Exploration: Vaultwarden on a box

Checked 2026-12-20 against Vaultwarden's source on `main`, its wiki,
`.env.template`, release notes and advisories, Bitwarden's client source,
and the ETH Zurich study of Bitwarden under a malicious server (Scarlata,
Torrisi, Backendal, Paterson, "Zero Knowledge (About) Encryption", USENIX
Security 2026). Latest Vaultwarden release: 1.37.5 (2026-11-01). The old
system ran Vaultwarden 1.37.1 with SSO and its files in object storage,
reached only over the house network; nothing of it is carried over.

Each point says what works as it comes, what needs glue we write, and what
does not fit.

#### 1. Sign-in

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

#### 2. Accounts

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

#### 3. Storage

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

#### 4. Reaching it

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

#### 5. Failover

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

#### 6. Push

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

#### 7. Sharing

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

#### 8. Recovery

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

#### 9. Licence and updates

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

#### Writing our own server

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

### Vaultwarden on each device

David's idea (2026-12-20): run Vaultwarden on the member's own device,
beside the Commonty app, and keep its data in Commonty storage. No box runs
password code; boxes hold only storage's encrypted pieces. Explored the same
day against Vaultwarden's `main` (schema of 2026-12-08), the Bitwarden
browser, desktop and Android clients' source, and a release build of
Vaultwarden on the admin's laptop.

#### 1. Running it on the device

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

#### 2. The storage backend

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

#### 3. Several devices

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

#### 4. Sharing and emergency access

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

#### 5. The Bitwarden apps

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

#### 6. Keeping up with Vaultwarden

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

#### 7. Effort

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

#### Comparison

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

#### Threats for the embedded version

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

#### Recommendation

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

### Threats for Vaultwarden on a box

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

### Prior art

Surveyed 2026-12-20 from each project's releases, source and documentation,
published audits, and the ETH Zurich study (Scarlata, Torrisi, Backendal,
Paterson, USENIX Security 2026: Bitwarden, LastPass and Dashlane under a
malicious server; 1Password answered for its own design). Sources are
listed at the end.

The bar is Commonty's: boxes, Cloudflare and every server are untrusted;
devices are trusted. So for each: must its server, if it has one, be
trusted, and could Commonty storage carry its data instead?

#### Comparison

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

#### The serious candidates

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

#### Ranked recommendation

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

#### Sources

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

