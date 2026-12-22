# Uptime

David, 2026-12-22: "We need uptime tracking", as a web page that also has good
UI in the app; "The boxes are internal metrics. Users will be more interested
in service." Status checks sign in to nothing. Services say their own state and
issues; the page is built from that, and outside checks confirm it.

| Page | Who | Shows | From |
|---|---|---|---|
| status.commonty.org | anyone | each service, 90 days, past incidents | the status Worker |
| the app, Settings, Status | members | the same, and **Your things** | the status Worker; the member's own lists |
| the app, Settings, Admin | admins | each box, what is wrong, its history | the alerts Worker, from the reports boxes already send |

## What a service says

For each service it serves: **working**, **slow** or **not working**; what is
affected, as one word from a fixed list (`uploads`, `downloads`, `sending`,
`receiving`, `sign-in`, `fetching`, `pushing`, `connecting`, `starting`,
`playing`); and since when. Never free text: the page's words are its own.

It judges itself two ways and says the worse:

- **Its own check**, of its real path, with data that belongs to nobody. A
  running process is not enough.
- **The requests it is really serving**, signed-in ones included: of each kind,
  how many failed or were slow in the last 5 minutes. From 20 requests of a
  kind: a tenth failing is slow, half failing is not working, a quarter slow is
  slow. Fewer than 20 say nothing, and its own check stands.

The counts are plain numbers in memory, per kind of operation. Never who, which
file, or from where. Only the resulting state is ever written. A right refusal
(a wrong PIN, no permission, over quota, any 4xx) is not a failure. The counts
are not published: they would show how much a service is used.

| Service | Said by | Its own check |
|---|---|---|
| Sign-in | users Worker | writes, reads back and removes a check row; signs and verifies with its own key |
| Mail | mail Worker | accepts a check item into a queue of nobody's, reads it back, removes it |
| Files, Photos | storage Worker, and the boxes | the Worker writes, reads and removes a check row; each box writes, reads and removes a check piece |
| Movies | the boxes | as Files, on a box whose film service has not failed |
| Git | controller | serves its state; outside, a small public repository is listed |
| App network | storage Worker (wake and relay), and the boxes | as above; boxes reach each other |
| Computers and games | controller, and the boxes | controller state loads; a box whose compute service has not failed |
| Website and downloads | outside checks only | the site's page and the release index are fetched |

## Beat, silence and confirming

The status Worker takes every service's state every 2 minutes over a service
binding (nobody else can answer there). That is the beat: a service needs no
key and no way to write the page. Boxes speak as they already do, in their
signed reports (on change, and at least every ten minutes).

Silence is not health. A service that has spoken and then gives no answer for
**10 minutes** is not working; where an outside check of it still passes, the
two disagree and it shows no data. One that has never spoken shows no data.

An outside check (`.github/workflows/status.yml`, and `probe.mjs` anywhere
with Node) fetches what anyone can: the website, the release index, each public
status answer. Failing 3 times in a row while the service says it works, it
makes the service slow ("some people may not reach it"). Its results are signed
with its own key; the keys are the deployment's `PROBES` setting.

## Services that run on boxes

In the report it already sends, a storing box adds what its own server found:
its state for members' files, and which other boxes it reached, over the path a
member's device uses, up to where a login would be needed. No second path.

The alerts Worker judges the service as a whole and answers only that. A box is:

- **good**: says it works, and no box disputes it, or more reached it than not;
- **disputed**: says it works, one box could not reach it;
- **bad**: says it does not work, is silent, or two or more boxes could not
  reach it and they outnumber those that did.

The service is working while any box that should serve it is good, slow while
only disputed ones are left, and not working when all are bad. So one lying box
can neither turn the page red (its word against another is only a dispute) nor
keep it green (two that cannot reach it outweigh it).

## False alarms and flapping

A false "not working" costs trust in the page; a late one costs minutes. A
service's state is taken over once it has been said **2 takes in a row**
(4 minutes), both into trouble and out of it. Trouble again within **30
minutes** of an incident's end reopens that incident.

## Honest numbers

On the page: "Share of the time we could check that it worked. Planned work
counts too." Slow counts as working. Planned work is not taken out. Time with no
data is left out of both sides; a day with none is grey.

## Storage

One Durable Object. Per service three totals a day (working, slow, not
working, in seconds) for 90 days, and the last 100 incidents. No samples, no
counts.

## Who can write

- **State**: the services over service bindings, and signed outside checks,
  which can only lower a state. A member's device, a box's key alone and an
  unsigned request cannot.
- **Admin's notice**: a signed order (the SSH admin keys, namespace
  `commonty-status`): words on an incident, a notice of planned work, or an
  incident opened and later closed by hand. A notice can lower a state while
  open, never raise it.
- **Box health**: read by an admin's device; it signs the ask, and the alerts
  Worker checks it against the admins table the users Worker signs.

## What this cannot see

A fault in the app on the member's own device, where files are decrypted: the
services see healthy requests. No usage data or error reports come from
members' apps (no analytics, ever). For those an admin opens an incident by
hand.

## Never boxes

The public answer is built field by field from fixed service names, states,
affected words, day totals, incident times and admins' words. No box name,
count, owner, place or address, no version, error text or request count. Words
holding an address are refused. A test walks every public response.

## Load

The page is static files. `status.json` and every service's status answer are
kept for 60 seconds, so asking often costs the service nothing. The status
Worker's day is in the [budget](../internal/cloudflare-budget.md).

## When Cloudflare is down

The page goes with it. The GitHub workflow publishes a **plain copy** to GitHub
Pages from its own checks, saying when the main page cannot be reached. The app
keeps the last answer and shows its age.

David switches on (nothing runs before):

1. `node workers/status/probe.mjs --new-key <file>`; the public half goes in
   `PROBES`.
2. Repository secret `STATUS_PROBE_KEY` (that file), variable `STATUS_URL`
   (`https://status.commonty.org`).
3. Pages: source "GitHub Actions"; variable `STATUS_PAGES=true`.
4. Deploy `workers/status/deploy.sh`, and add the domain.

GitHub runs schedules late at busy times and stops them after 60 days without
repository activity. A check hosted anywhere else would be a new service: not
added without David's word.

## Your things

The member's computers, game servers and (when sites exist) sites, from the
lists the app already reads. Alerts, each can be turned off on this device:

| Kind | When |
|---|---|
| Services | a service stops working, and when it is back |
| Computers | one of yours stops by itself or fails |
| Game servers | the same |
| Sites | the same |

Said in the app; as a system notification on Linux (the desktop's notification
service). Windows and Mac system notifications need
`tauri-plugin-notification`, a new library: not added without David's word.
The app asks only while unlocked, at most every 30 minutes.

## Threats

| Threat | Held by | Test |
|---|---|---|
| A member or box marks a service up or down | states come over bindings; outside checks signed, lower only | forged report refused |
| A lying or broken box | the good, disputed, bad rule | one liar |
| A captured outside report is replayed, or its clock is wrong | newer than the last, within 10 minutes; time counted from receipt | replay, skew |
| Silence reads as health | 10 minutes without an answer | silence |
| A blip raises an alarm | 20 requests, 2 takes, 30-minute reopening | false alarm, flapping |
| The public answer leaks a box or usage | fields built from fixed names; no counts | walk of every response |
| Someone reads box health | admin device signature, fresh, newer than the last | refused for others |
| A flood of asks loads a service | answers kept 60 s | cached |
| Cloudflare lies on the page | it can only mislead about service state | accepted |
