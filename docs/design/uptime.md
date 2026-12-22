# Uptime

David, 2026-12-22: "We need uptime tracking", as a web page that also has good
UI in the app; "The boxes are internal metrics. Users will be more interested
in service." Status checks sign in to nothing. Services say their own state and
issues; the page is built from that, and outside checks confirm it.

| Page | Who | Shows | From |
|---|---|---|---|
| status.commonty.org | anyone | Commonty and each app, 90 days, past incidents | the status Worker |
| the app, Status, in the menu under the person's picture | members | the same, and **Your things** | the status Worker; the member's own lists |
| the app, Settings, Admin | admins | each box, what is wrong, its history | the alerts Worker, from the reports boxes already send |

A clickable mockup with made-up data, drawn by the pages' own code:
[`uptime/mockup.html`](uptime/mockup.html). From the repository root,
`python3 -m http.server`, then open
<http://localhost:8000/docs/design/uptime/mockup.html>.

## One row for what is shared

David, 2026-12-22. An app people open has its own row, from the day it ships:
Files, Photos, Movies, Mail, Git, Computers and games. Everything they share is
a part of the one row **Commonty**, listed first: sign-in, the app network, the
website with downloads and updates, notifications, and the status page's own
collector. Which a service is, is its `group`, set once in `core/status`.

Each part keeps its own type, state, errors and history. The row is as bad as
its worst part and says which in plain words ("Signing in is failing"), and an
incident names the part. Its time counts a moment once however many parts were
in trouble. A shared part's trouble shows on an app's row only if that app's
own state says so; nothing is copied across. Admins see each part on its own.
The collector being down is Commonty down; the other rows are hatched.

## The type

Defined once, in `core/status` (Rust). The Rust services use it, and
`workers/status/types.js`, which the Workers and the pages use, is generated
from it (a test holds the committed file to it).

- **Service**: `sign-in`, `files`, `photos`, `movies`, `mail`, `git`,
  `network`, `computers`, `website`, `notifications`, `status` (the status
  page itself).
- **State**: `Working`, `Slow`, `Down`. There is no "no data".
- **Operations**: an enum per service (Files: upload, download).
- **Errors**: an enum per service. Each error is given, in one place, its state,
  the operations it affects, and so the words members read. Every service also
  has `failing`, `some-failing` and `slow` of an operation (from the requests it
  is serving) and `unknown`.
- **Beat**: the service, the errors it has now each with since when, the time,
  and a sequence number that only rises.

A beat carries **no state**: the state is computed from its errors, so nothing
can say it works while carrying an error that means it does not. No strings, no
free text, nothing about a box, a person or a file. A value no enum names, an
extra field or another service's beat is refused, and a refused beat is no
beat. An error met with no kind for it goes out as `unknown`: the service shows
slow, and the admins are told so a kind gets added. Adding a service without
saying its operations, errors and who broadcasts it does not build, or fails a
test.

The words are made from the types at the page: "Uploads are failing", "Sending
mail is slow", "Not answering".

## How a service judges itself

It takes the worse of two:

- **Its own check**, of its real path, with data that belongs to nobody. A
  running process is not enough. A failing check is run once more at once, and
  said only if it fails again.
- **The requests it is really serving**, signed-in ones included: of each
  operation, how many failed or were slow in the last 5 minutes. From 20
  requests of one: a tenth failing is `some-failing`, half is `failing`, a
  quarter slow is `slow`. Fewer say nothing, and its own check stands.

The counts are plain numbers in memory. Never who, which file, or from where.
Only the resulting state is ever written. A right refusal (a wrong PIN, no
permission, over quota) is not a failure. The counts are not published: they
would show how much a service is used.

| Service | Said by | Its own check |
|---|---|---|
| Sign-in | users Worker | writes, reads back and removes a check row; signs and verifies with its own key |
| Mail | mail Worker | accepts a check item into a queue of nobody's, reads it back, removes it |
| Files, Photos | storage Worker, and the boxes | the Worker writes, reads and removes a check row; each box writes, reads and removes a check piece |
| Movies | the boxes | as Files, on a box that keeps films |
| Git | controller | its state loads; an instance is ready to serve the public Git site; pushes and fetches there are counted |
| App network | storage Worker (wake and relay), and the boxes | as above; boxes reach each other |
| Computers and games | controller, and the boxes | controller state loads; a box whose compute service is running |
| Notifications | storage Worker (wake and push) | as the network's: its objects keep what they are given |
| Website and downloads | site Worker | its page is served and the release index is read and checked |
| Status page | the status Worker | it took its own last beat on time |

## Silence is downtime

The status Worker takes every service's beat every **5 minutes** over a service
binding, where nobody else can answer. That asking is the steady beat: a service
needs no key and no way to write the page. Boxes speak as they already do, in
their signed reports.

A service whose last good beat is older than the 5 minutes and **90 seconds**
of grace is **down**, and the time counts as downtime from that last good beat.
Nothing is waited for to confirm it, and nothing overrules it. A replayed or
older beat (a sequence not past the last) is not a beat.

Where a service has more than one broadcaster (Files: the storage Worker and the
boxes), silence of either is silence.

An outside check (`.github/workflows/status.yml`, and `probe.mjs` anywhere with
Node) fetches what anyone can: the website, the release index, each public
answer. It can only **add** trouble the service does not see (3 failures in a
row make it slow). Its results are signed with its own key (`PROBES`).

## When the collector itself is down

If the status Worker's own last tick was too long ago, it could not have heard
anyone. That stretch is **downtime of the status page**, a part of Commonty. For
every app's row the stretch is **not heard**: hatched in its bar, left out
of its percentage on both sides, and never counted as working. Their clocks for
silence start again when the collector does. While the public answer itself is
stale, the page says "Not heard since" for each, never "Working".

Days before a service was first listened for are blank.

## Services that run on boxes

In the report it already sends, a storing box adds what its own server found:
its state for members' files, and which other boxes it reached, over the path a
member's device uses, up to where a login would be needed. No second path.

The alerts Worker judges the service as a whole and answers only that. A box is:

- **good**: says it works, and no box disputes it, or more reached it than not;
- **disputed**: says it works, one box could not reach it;
- **bad**: says it does not work, is silent, or two or more boxes could not
  reach it and they outnumber those that did.

The service is working while more boxes that serve it are good than say they
fail; slow (`boxes-disputed`) when as many fail as are good, or only disputed
ones are left; and down (`too-few-boxes`) when none is good or disputed. What a
box serves is its own word, so one lying box can neither turn the page red (its
word against another is only a dispute) nor keep it green (it cannot outweigh
as many that fail). A box counts as silent after 20 minutes, the alerts
Worker's own limit: a box service therefore goes down later than the others.

## False alarms and flapping

A false "down" costs trust in the page; a late one costs minutes. The service
holds back a blip itself: 20 requests before requests say anything, a failed check run twice over in a row before its own check does. What it then says is taken at once.
Trouble again within **30 minutes** of an incident's end reopens that incident.
Silence is not softened: one missed beat past the grace counts.

## Honest numbers

On the page: "Share of the time we listened that it worked. Planned work counts
too." Slow counts as working. Planned work is not taken out. Time the status
page was not listening, and days before a service existed, are left out.

## Storage

One Durable Object. Per service three totals a day (working, slow, down, in
seconds) for 90 days, the last 100 incidents, and the last 200 errors with
their times (for admins). No samples, no counts.

## Who can write

- **State**: the services over service bindings, and signed outside checks,
  which can only lower a state. A member's device, a box's key alone and an
  unsigned request cannot.
- **Admin's notice**: a signed order (the SSH admin keys, namespace
  `commonty-status`): words on an incident, a notice of planned work, or an
  incident opened and later closed by hand. A notice can lower a state while
  open, never raise it.
- **The admins table**: signed by the users Worker with the time, given only
  over a service binding, kept a minute.
- **Box health and errors**: read by an admin's device. It signs, with its
  device key, the service it asks (`alerts` or `status`), the fleet
  (`usersOwner`), the time and a nonce. Each service checks that against the
  admins table the users Worker signs, and takes it once: an ask made for one
  service or fleet is no ask of another, whoever received it first.

## What this cannot see

A fault in the app on the member's own device, where files are decrypted: the
services see healthy requests. No usage data or error reports come from
members' apps (no analytics, ever). For those an admin opens an incident by
hand.

## What members and admins see

Members see the state and the operations affected, in plain words. The typed
errors are not in the public answer. Admins see them: each error with its
history, and which boxes report it.

## Never boxes

The public answer is built field by field from the service, state and operation
tags, day totals, incident times and admins' words. No box name,
count, owner, place or address, no version, error text or request count. Words
holding an address are refused. A test walks every public response.

## Load

The page is static files. `status.json` and each service's beat are kept for
60 seconds. A service gives its beat only over a service binding; asked from
the internet it says only that it answers, and reads nothing. The status
Worker's day is in the [budget](../internal/cloudflare-budget.md).

## When Cloudflare is down

The page goes with it. The GitHub workflow publishes a **plain copy** to GitHub
Pages from its own checks, saying when the main page cannot be reached. The app
keeps the last answer and shows its age.

David switches on (nothing runs before):

1. `node workers/status/probe.mjs --new-key <file>`; the public half goes in
   `PROBES` under `github` (`PROBES_FILE` for the deploy).
2. Repository secret `STATUS_PROBE_KEY` (that file), variable `STATUS_URL`
   (`https://status.commonty.org`).
3. Pages: source "GitHub Actions"; variable `STATUS_PAGES=true`.
4. Deploy `workers/status/deploy.sh`, and add the domain.

GitHub runs schedules late at busy times and stops them after 60 days without
repository activity. A check hosted anywhere else would be a new service: not
added without David's word.

## In the app

Status is not an app (David, 2026-12-22): no tile on Home. It is an entry in
the menu under the person's picture, above Settings, and opens inside the app.
While any row is down the picture carries a small dot. A banner shows only on a
screen whose own row is down or slow (Files, Photos, Movies, Mail, Git, and
Computers or Games); Home shows none. An answer older than two hours marks
nothing. The admins' box health is under Settings, Admin.

When the page has no fresh answer it says which of these it is, and writes the
reason to the app's log: not fetched yet, no connection, an answer refused (not
one the page reads, or a bad HTTP status), an answer too old (over two hours),
or a fault in the page. A command the app has not answered in 15 seconds is a
fault too. The app's walk opens Status on the real command
(`walk::real`), so a command the window cannot call fails it. The public answer is not signed: it is taken for what
TLS to `status.commonty.org` gives.

## Your things

The member's computers and game servers, from the lists the app already reads
(sites join when the app has them). Alerts, each can be turned off on this device:

| Kind | When |
|---|---|
| Services | a service stops working, and when it is back |
| Computers | one of yours stops by itself or fails |
| Game servers | the same |

Said in the app; as a system notification on Linux (the desktop's notification
service). Windows and Mac system notifications need
`tauri-plugin-notification`, a new library: not added without David's word.
The app asks only while unlocked: the page when it is opened, and hourly for
the alerts. It asks the controller then only for someone who has a computer.

## Threats

| Threat | Held by | Test |
|---|---|---|
| A member or box marks a service up or down | states come over bindings; outside checks signed, lower only | forged report refused |
| A lying or broken box | the good, disputed, bad rule | one liar |
| A captured outside report is replayed, or its clock is wrong | newer than the last, within 10 minutes; time counted from receipt | replay, skew |
| Silence reads as health | down after 6½ minutes (boxes: 20), dated from the last good beat | stopped beat |
| A stranger's junk or refused requests move a state | malformed is a 400; refusals are not counted | junk, a flood of refusals |
| A removed admin's table is served again | it carries when it was signed; over 5 minutes old is refused | an old table |
| The internet reads which part is failing, or the admins | beats and the admins table over bindings only | the public question |
| A service says it works while broken | no state in a beat; errors decide it | type |
| A new service ships without broadcasting | exhaustive matches and a list test | the services list |
| The collector's own outage reads as working | not heard, never counted | collector down |
| A blip raises an alarm | 20 requests, a check run twice, 30-minute reopening | false alarm, flapping |
| The public answer leaks a box or usage | fields built from fixed names; no counts | walk of every response |
| Someone reads box health | admin device signature naming the service and fleet, fresh, its nonce unused | refused for others, another service or fleet, and a second copy |
| A flood of asks loads a service | answers kept 60 s | cached |
| Cloudflare lies on the page | it can only mislead about service state | accepted |
