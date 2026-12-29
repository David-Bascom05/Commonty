# Mail: deploying, and the interfaces

The design is [../design/email.md](../design/email.md). Deployed 2026-12-04:
see Deployed below.

## The pieces

- `workers/mail/worker.js` (with `arc.js`, `push.js` and `outside.js`): the mail Worker. `email()` takes
  Email Routing's messages; `fetch()` serves the hold, the directory and
  notices. Two Durable Object classes: `Directory` (one object, `directory`)
  and `Hold` (one object per account, named by its account key).
- `core/mail/core`: the rules, proved (`proofs/model/Mail`,
  `proofs/code/mail-lean`). `core/mail/seal` (`commonty-mail`): the sealed
  format, opening, member-to-member mail, the inbox index. `core/mail/box`
  (`commonty-mail-box`): the box's fetcher.
- `os/services/mail`: the fetcher on a box, as the storage server's user.

## Cloudflare

Worker `commonty-mail-v2` (the old system's `commonty-mail` was deleted; the
name stays), main `workers/mail/worker.js` (it imports `arc.js` and
`push.js`). `workers/mail/deploy.sh` uploads the three as they are in the
repository and keeps every binding and secret the Worker has. Its
settings, as a `wrangler.toml`:

```toml
name = "commonty-mail-v2"
main = "worker.js"
compatibility_date = "2026-12-01"
routes = [{ pattern = "mail.commonty.org", custom_domain = true }]

[[durable_objects.bindings]]
name = "HOLD"
class_name = "Hold"

[[durable_objects.bindings]]
name = "DIRECTORY"
class_name = "Directory"

[[migrations]]
tag = "v1"
new_sqlite_classes = ["Hold", "Directory"]

# notices: no destination_address, so any verified address
[[send_email]]
name = "NOTICE"

[vars]
DOMAIN = "commonty.org"
NOTICE_FROM = "notices@commonty.org"
LINK_ORIGIN = "https://commonty.org"
WORKER_KEY = "3f1e72e89724880c453fffb21573d2e15538e2a14d0bef5bf5c40b5bd7b9c90d"
# the users Worker's NAMES_SEED and USERS_SEED, public halves
NAMES_KEY = "4cbba08c382f8ba21e1abda660e0035635393c71c6db4b436e52d2252924de56"
USERS_KEY = "9d94c8d79b7db8b9f223f3983dd860e1c62594fdb7034fdfdf903020128d5405"
CF_ACCOUNT = "dc8a3af40ebd4827dc8f7f77afe1d23e"
```

Secrets (`wrangler secret put`): `WORKER_SEED` (32 random bytes, hex: the
hold signs summaries with it), `CF_API_TOKEN` (Email Routing Addresses: Read
and Edit, this account only), `PUSH_VAPID` (the VAPID key phones' wakes are
signed with: a P-256 private key as a JWK, made on the admin laptop
2026-12-05 and kept in `~/.config/commonty-os/keys/mail-push-vapid.jwk`;
its public half is fleet.json `mailPushVapid`, which the app gives its
push distributor). Optional vars: `PUSH_SUBJECT` (the VAPID contact,
default https://commonty.org), `PUSH_HOSTS` (the push services wakes may
go to, comma separated; default `fcm.googleapis.com,ntfy.sh`).

Email Routing on `commonty.org`: enable it, then one catch-all rule, action
"Send to a Worker", `commonty-mail-v2`. No per-address rules: the Worker decides
and bounces (`setReject`) what nobody holds. An error it throws is a temporary
refusal: the sender's server tries again. Email sending for notices: the
`send_email` binding, from `NOTICE_FROM` on the same domain.

Free plan: Durable Objects must be SQLite-backed (the migration above). A
stored piece is 1 MiB + 16 bytes, under SQLite-backed storage's 2 MB value
limit. Measured 2026-12-03: a Durable Object sealed 24 MB in 8 of 8 runs.

## Switching on mail to people outside

Built and tested against a stand-in, not deployed. `outside.js` gives such mail
to a relay by SMTP; the relay is SMTP2GO's free plan (why, and what it means:
the design, Sending to outside addresses). Until `OUTSIDE_LOGIN` is set the
Worker refuses it.

1. The release train deploys the Worker with the `Outside` object (migration
   `v2`) and `OUTSIDE_HOST`, both in `fleet/workers.json`. Not by `deploy.sh`,
   which adds no object.
2. David, at SMTP2GO: an account on the free plan. Ask support first whether
   mail that members of a home server write to people they know, one at a time,
   is fine: the terms allow recipients one has a personal relationship with, the
   FAQ speaks of opt-in only.
3. Sending, Verified Senders, Sender domains: add `commonty.org`. It shows three
   CNAME records. In Cloudflare's DNS add each as shown, proxy off ("DNS only").
   Change no other record: not MX, not the TXT record with `v=spf1`. If a name
   it shows is there already, stop. Back at SMTP2GO: Verify.
4. Sending, SMTP Users: one user, `commonty-mail`, its password made by them.
   Open tracking, click tracking and the unsubscribe footer stay off.
5. The login, typed at the prompt as `name:password`; it is not shown again:

   ```sh
   npx wrangler secret put OUTSIDE_LOGIN --name commonty-mail-v2
   ```
6. The word the reports carry: make one with `openssl rand -hex 32`, and give it
   to `npx wrangler secret put OUTSIDE_HOOK --name commonty-mail-v2`. At SMTP2GO,
   Settings, Webhooks (the free plan has one): URL
   `https://mail.commonty.org/outside/events`, output JSON, authorization header
   of type bearer with that word, events processed, delivered, bounce, spam,
   reject.

To switch it off: `npx wrangler secret delete OUTSIDE_LOGIN --name commonty-mail-v2`.
What waits stays, and goes when there is a login again.

Three bounces for good in 30 days, or one complaint, stop a member's mail to
people outside. No admin can lift that in the app; David does, by the member's
name (several with a space between):

```sh
echo "$(date -u +%FT%TZ) ann" | npx wrangler secret put OUTSIDE_ALLOW --name commonty-mail-v2
```

It counts once, from the next request to the Worker on: a later stop holds until
the command is given again. What waited then goes.

## The fleet and boxes

- `fleet/fleet.json`: `mailUrl` (the Worker's URL) and `mailWorkerKey`
  (`WORKER_KEY`): devices believe sender checks only under that key.
- A box that stores takes mail once the fleet has `mailUrl`: for the members
  of the users log whose space it holds. A `mail-accounts` secret is only
  needed for mail budgets (or a fleet with no users service): one line per
  member, `<account hex> <storage space hex> [mail budget in bytes]`. The
  `mail-config` check covers the wiring.
- The box's fetching key is its storage key (`commonty-mail-box key` prints
  it); a member's device names it in their hold's fetchers.

## Deployed

2026-12-04, from the API (no wrangler):

- `commonty-mail-v2` at https://mail.commonty.org (custom domain), Durable
  Objects `Hold` and `Directory` (SQLite, migration v1), `send_email` `NOTICE`.
  `WORKER_SEED` was made on the admin laptop and is kept in
  `~/.config/commonty-os/keys/mail-worker-seed` (mode 600) with its `WORKER_KEY`.
  `CF_API_TOKEN` is the token in `~/.config/commonty-os/keys/cf-mail-token`
  (Account Email Routing Addresses: Edit, and Zone commonty.org Email Routing
  Rules: Edit).
- `fleet/fleet.json` has `mailUrl` and `mailWorkerKey`.
- 2026-12-05: phones' wakes (`push.js`) deployed with `workers/mail/deploy.sh`,
  `PUSH_VAPID` set from `~/.config/commonty-os/keys/mail-push-vapid.jwk`;
  every other binding kept.
- The users Worker `commonty-users` has its `MAIL` service binding to
  `commonty-mail-v2`; nothing else about it changed.
- Email Routing on commonty.org: the catch-all ("Commonty mail") sends to
  `commonty-mail-v2`. The rules for david@ and security@ forward to the
  admin's Gmail, as before.
- The old system's Worker `commonty-mail` (with its `Hold` objects; its
  `mail.commonty.org` moved to the new one) and its KV namespace
  `commonty-mail-pinned` are deleted.
  Nothing of the old system is kept or forwarded: mail to alerts@ or any
  other address nobody holds bounces.

Checked: `worker.test.mjs`, `mail` and `mail-vm`; the Worker refuses unsigned
requests on each path; a `status` notice signed by `USERS_KEY` came back
`{"confirmed": true}` for a confirmed address (so `USERS_KEY` and the token
work).

## Check at deploy

David's to do, from outside accounts:

- Send a message from an outside account with DKIM and DMARC: its summary
  should carry real checks. If it shows `unverified`, Email Routing did not
  hand the Worker an ARC set sealed by `email.cloudflare.net` (selector in
  DNS, e.g. `cf2024-1._domainkey.email.cloudflare.net`, answered with DNSSEC):
  mail still arrives, the labels stay unverified. Never pass.
- A 24 MB message arrives and lists with 25 pieces.
- An unknown address and a switched-off alias bounce.

## Interfaces

All signed requests are `POST`, JSON `{key, message, sig}`: `message` is a
JSON string with `op`, `at` (seconds, within 2 minutes) and a `nonce`; `sig`
is Ed25519 over `"commonty mail worker v1\n" + message`. Each key's requests
only move forward in time (replays refused).

The users Worker (`core/accounts/worker`, `mailside.rs`) reaches the mail
Worker through its `MAIL` service binding. It keeps what is to be asked in
its outbox and asks after each request and at its alarm: the table again
whenever a name, a way in or a mail key changed; `verify` for every new
outside address (an invite's, a new account's, a changed one); an invite once
its address is confirmed (409 until then: asked again every 10 minutes, given
up after 14 days); `device` for each new way in, to the address on file
before it; `address-changed` to the old address. Accounts publish their mail
key to the users Worker (`POST /v1/mail-key`, signed by one of their devices
or the root, its sequence one up, its generation the same or the next; the
app does it at unlock; a key goes when the device that published it is
removed); the table carries it. Invite codes are checked to be the code of
the invite they come with before they go into a link. The seeds of NAMES_KEY and
USERS_KEY are the users Worker's secrets NAMES_SEED and USERS_SEED.
`core/accounts/client/tests/mail.rs` runs both Workers under their local
harnesses (`serve.mjs` with `FAKE_CF=1`, Cloudflare's address list in memory).

- `POST /directory/publish` `{table, sig}`: the names table, `sig` by
  `NAMES_KEY` over `"commonty mail names v1\n" + table`, where `table` is
  `{"seq": n, "accounts": [{"account": hex, "names": [current, old...],
  "devices": [hex Ed25519], "mail": {"gen": n, "key": hex X25519} | null}]}`.
  Not newer than the table held: 409 (the users Worker publishes again with a
  later `seq`). A name refused or moved: 422, which the users Worker never
  skips (it asks again after a minute, then after longer, to every 5 minutes). Taken only when `seq` grows and every name held before is still held by the
  same account. `mail.key` is `commonty_mail::keys::mail_public` of the
  account's current generation; an account without one receives nothing yet.
  Publish again whenever a device is added or removed, or the generation moves.
- `POST /notice`, signed by `USERS_KEY`:
  - `{op: "verify", email}`: adds the outside address to Cloudflare; Cloudflare
    mails its confirmation.
  - `{op: "status", email}` → `{confirmed}`.
  - `{op: "invite", email, by, link}`: `by` the inviter's username, `link`
    under `LINK_ORIGIN`. Sent only to a confirmed address.
  - `{op: "device", email, username, device, when}`: a new device was added.
  - `{op: "address-changed", email, username, when}`: to the address the
    account's was changed from.
  - Anything else is refused.

A member's devices (any device the table lists for `account`):

- `aliases`, `alias-make {name}`, `alias-switch {name, on}`, each with
  `account`. Refusals answer 409 with the rule's name (`TooManyToday`,
  `TooMany`, `Taken`, `NotAnAlias`, `NotYours`, `NoSuchAlias`).
- `fetchers {account, boxes}`: `boxes` entries `{key, at, removed}`, the
  newest `at` per key kept; answers `{fetchers, left}`, the keys allowed to
  fetch and acknowledge (at most 16). `boxes: []` reads. `{account, keys}`
  replaces the list by hand, less removed keys.
  Order of release: the mail Worker first, then boxes and apps; 0.46 boxes and
  apps work beside either.
- `lookup {address}` (any member's device): `{account, mail}` to seal to.
- `deliver`: mail to a member, sealed by the sender's app
  (`commonty_mail::member::seal_for_member`). Body: the sealed bytes
  (`Sealed::encode`), with `content-length`; the signed request in the
  `x-commonty-signed` header, `message` holding `to` (the address) and
  `sha256` (hex of the body).

A member's devices, for mail to people outside (each with `account`):

- `outside-send`: body the whole message (plain lines, at most 20 MB, with
  `content-length`), the signed request in `x-commonty-signed`: `{id, mid, from,
  to, sha256}`, `id` 32 hex digits, `mid` the Message-ID without its brackets,
  `from` an address of the member's, `to` 1 to 5 addresses outside. The same
  `id` again is the same mail. Refused: 403 `Stopped`, 409 `TooManyWaiting`, 501
  not switched on.
- `outside-state` answers `{on, stopped, most, mails: [{id, at, state, when,
  to: [{s, why}]}]}`: `state` is `waiting`, `unsure`, `sent` or `failed`; `when`
  (seconds) is when a waiting one is expected to go; `s` is `waiting`, `sent`,
  `delivered`, `refused`, `bounced` or `reported`, in the order of `to`. Kept 30
  days.
- `outside-drop {id}` takes back one that waits: `{dropped}`.

A member's devices and the boxes it named:

- `list {account}` → `[{id, gen, size, pieces, at, from}]`, 5,000 at most: the
  oldest first, those the asking box has acknowledged after all others. With
  more left than that, the next answer goes on where this one ended.
- `get {account, id, part}`: `-1` the head, `0..` the pieces, as bytes.
- `ack {account, id}`: a box has it (dropped once two have, one if only one is
  named), or a device took it in (dropped at once).

The app (after sign-in): boxes keep each message as `o/<space>/mail/<id>.<length>`
(`Sealed::encode`). Unlocked, the app lists them with its storage requests,
opens each with `commonty_mail::open::open_mail` (the secret from
`keys::secret_for(ring, head.gen)`, its own mail key and addresses, the
`mailWorkerKey`, and the table's devices for member mail), keeps the message as
a file of its own, adds `index::Entry::new` to its `Index`, and deletes the
box copy. `Opened::can_reply` is false for mail from outside: Reply greys out
with `summary::NO_REPLY`.
