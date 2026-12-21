# Cloudflare budget

Commonty must serve at least 100 members on Cloudflare's free plan with twice
the room it needs under every limit (David, 2026-12-09). This page is what
each part costs a day, measured and modelled, and what keeps it there. The
`worker` check runs `workers/budget/budget.test.mjs`, which fails when a
synthetic day of 100 members and 40 boxes needs more than half of any limit.
`node workers/budget/table.mjs` prints the tables below from the code.

## The free plan's limits

Per day, reset at 00:00 UTC (developers.cloudflare.com, read 2026-12-09):

```
Worker requests           100,000   all Workers of the account together; a
                                    service binding call counted here too
Durable Object requests   100,000   an alarm is one; an incoming WebSocket
                                    message is 1/20; outgoing messages and
                                    protocol pings are free
Durable Object duration    13,000 GB-s   an idle hibernating socket costs none
SQLite rows read        5,000,000
SQLite rows written       100,000   setAlarm() is one
KV reads                  100,000
KV writes                   1,000   deletes and lists 1,000 each besides
```

Past a limit, that kind of operation fails until midnight UTC.

## What happened on 2026-12-08

With one member and three boxes:

```
Worker requests      118,913   controller 95,883 (git.<domain> FetchTask from a
                               stale forgejo-runner, ~1 a second), users 9,063,
                               mail 6,390, storage 3,543, dns cron 1,505
DO requests           85,959   controller 70,608, users 7,954, storage 2,707,
                               alerts 1,850, old control Relay 1,202, mail 210
  + WebSocket msgs   322,325   old control Relay (/20 = 16,116)
DO duration         9,803 GB-s old control Relay 9,457 (a socket that never
                               hibernated: active 24 h a day, 11,000 GB-s on
                               12-06 and 12-07)
rows read          4,203,074   controller 4,132,796 (each load reads every row)
rows written          73,164   controller 46,222
```

The Durable Object request limit tripped first, at about 16:35 UTC:
85,569 requests plus 266,313 incoming WebSocket messages / 20 = 98,900 by
16:59. Users, storage, alerts and mail objects failed from then; the
controller's Worker kept routing from what it had kept. The Worker request
limit was crossed at 20:00 (99,994 by 19:59). Duration stood at 75% and rows
read at 84%: either would have been next.

What was found calling, by live tails on 12-09 00:37-00:53 (per day):

```
controller /v2/client from boxes      52,000   the agent's job-take every 30 s and
                                               on every alarm wake
git.<domain> FetchTask                43,600   stale forgejo-runner on node1: stopped 00:47
users /v1/log from boxes              73,000   the storage box read the log for
                                               every storage request
storage /relay/send                   34,000   each 2 object requests (ban table, mailbox)
mail GET /api/hold/list                5,700   old system (node1 dd-mail-hold-sign@): stopped 00:58
releases/*.json, control/release       3,000   old dd tooling: stopped 00:58
controller /v2/connect                 8,000   socket reconnects
commonty-dns cron, every minute        1,500   old DNS converger: cron removed 01:00
```

## What happened on 2026-12-09

The account ran out of SQLite rows written at about 13:00 UTC: 100,787 by
then, the controller 96,000 of them (about 10,000 an hour from 03:00, with
three boxes). From then the controller's object and every object's writes
failed (the alerts Worker answered 500) until midnight. Measured by hour
(GraphQL durableObjectsPeriodicGroups and durableObjectsInvocationsAdaptive-
Groups, controller only, 12:00 for example):

```
alarms            108   every 33 s: the alarm stayed busy
socket messages   341   each alarm asked every box to report ("report-v2")
HTTP requests      74   client requests, each a challenge and the request
rows written    3,340   (10,000 an hour 04:00-09:00, with CI jobs)
rows read     105,000   every request loaded the whole state from SQLite
```

Every report was durable: two boxes repeated a stop the controller had
already taken (a kept storage assignment, never dropped from their plan), so
none was a heartbeat. A durable save wrote the box's record, its replay
entry, the metadata (the reply counter) and the manifest; each record was
two rows (the `objects` table's TEXT key on a rowid table kept an index
besides), and the hourly collection deleted each replaced one again, two
more: about 13 rows a report. The budget counted the controller at two rows
an alarm and none a report. The boxes' iroh addresses (#153, #154) never
reach the controller: they were not a cause.

Fixed the same day (docs/internal/control-plane.md, Budget): state read from
memory, only changed records written and replaced ones deleted at once,
`records` WITHOUT ROWID, the replay journal, challenges, reply and report
counters and live boxes' seen/sequence kept in memory, a repeated stop a
heartbeat, only boxes with work asked to report. Each operation's rows are
measured (`controller_rows_written_a_day`, at 40 boxes: the old code ~65,000
rows an hour, now ~100) against `core/control/worker/src/cost.rs`, which
this budget reads.

The usage alert did not warn: see The alert below.

## Per source

Each source, what calls it and how often, at 1 member with 3 boxes and at
100 members with 40 boxes, as the code is after the fixes of 2026-12-09.
The Workers' own costs are measured by running their code a day
(`workers/budget/measure.mjs`); the rest are rates read from the source.

```
source                                     every              1 member, 3 boxes         100 members, 40 boxes
                                                              Worker / DO / rows wr.    Worker / DO / rows read / rows wr.
alerts: box reports (on change, heartbeat) 540 s              480 / 720 / 720           6,400 / 9,600 / 70,400 / 9,600
alerts: rollout questions and views        60 min a week      5 / 36 / 5                69 / 480 / 2,057 / 69
alerts: hourly usage check                 1 h                24 / 0 / 0                24 / 0 / 0 / 0
unlock: box check-in (KV 3 reads)          1 h                72 / 0 / 0                960 / 0 / 0 / 0
users: names log read by busy boxes        300 s              432 / 432 / 0             5,760 / 2,880 / 0 / 0
storage: roots and ban tables              60 s / 120 s       1,080 / 2,880 / 0         1,080 / 2,880 / 0 / 0
mail: hold watch and fallback rounds       7,200 s a member   16 / 16 / 16              1,600 / 1,600 / 6,400 / 1,600
mail: messages in, woken and fetched       20 a member        100 / 120 / 180           10,000 / 12,000 / 38,000 / 18,000
mail: names table republished              300 s              288 / 576 / 576           288 / 576 / 0 / 576
controller: alarm                          30 s               2,880 / 2,880 / 5,760     2,880 / 2,880 / 1,680 / 5,760
controller: box socket reports             120 s              0 / 108 / 0               0 / 1,440 / 0 / 0
controller: names log window renewed       600 s              0 / 0 / 432               0 / 0 / 0 / 432
controller: box reconnects                 1 h                72 / 72 / 360             960 / 960 / 0 / 4,800
controller: box job-take                   120 s              2,160 / 2,160 / 1,080     28,800 / 28,800 / 2,016,000 / 14,400
controller: box owner refresh              3,600 s            72 / 72 / 36              960 / 960 / 0 / 480
app: online check (users, storage, mail)   1 h                24 / 0 / 0                2,400 / 0 / 0 / 0
app: CI scan with a sync (controller, log) 1 h (30 min, no box) 17 / 17 / 0             1,680 / 1,680 / 0 / 0
feed: wakes for devices away               25 a member        25 / 1 / 0                2,500 / 125 / 0 / 0
feed: push handles (a new FCM token)       7 days a phone     0 / 0 / 0                 14 / 0 / 0 / 0
feed: fallback sockets, no box reachable   5% of app time     0 / 0 / 0                 80 / 40 / 0 / 40
app: the fleet's boxes (storage Worker)    1 h                8 / 8 / 0                 800 / 800 / 0 / 0
app: relay, away from the boxes            25% of app time    48 / 50 / 0               4,800 / 5,040 / 0 / 0
git: through git.<domain>                  10 ops a member    30 / 0 / 0                3,000 / 0 / 0 / 0
CI: public jobs                            1 a member         12 / 12 / 66              1,200 / 1,200 / 0 / 6,600
sites: public visits                       50 a member        50 / 50 / 0               5,000 / 2,880 / 0 / 0
```

The assumptions for 100 members (`USE` in budget.mjs): 2 devices each, the
app unlocked 4 hours a day, 20 messages in a day, each box busy 12 hours,
10 git operations and one public CI job a member, 50 site visits a member,
a quarter of app time away from home, a rollout one day a week, five of a
CI job's twelve controller calls changing it, each box reconnecting hourly;
for the live change feed (docs/design/feed.md), 5% of app time with no box
reachable, 25 wakes a member's phone a day while away, a new FCM token a
week. A change costs Cloudflare nothing while a box is reachable.
The controller's rows are each operation's measured cost (cost.rs) at these
rates, a setAlarm one more where the operation arms the alarm.

## Scaling

As the code is (the controller and relay as they are today):

```
members  boxes   Worker req  DO req   duration  rows read  rows written  KV reads  KV writes
1        3       7.9%        10.2%    0.4%      1.6%       9.2%          0.2%      0.3%
10       6       14.2%       16.3%    0.6%      3.4%       13.8%         0.4%      0.6%
100      40      81.3%       76.8%    3.0%      42.7%      62.4%         2.9%      4.0%
250      100     196.6%      173.9%   6.7%      193.1%     145.7%        7.2%      10.0%
```

Worker requests hit first, at about 124 members and 50 boxes: the
controller's alarm (every 30 s while busy) and the box job-take at the rate
the budget reads for it are most of it, and most of the rows written.

With the controller and relay at the targets below:

```
members  boxes   Worker req  DO req   duration  rows read  rows written  KV reads  KV writes
1        3       3.3%        5.6%     0.2%      0.2%       3.1%          0.2%      0.3%
10       6       7.3%        9.4%     0.4%      0.5%       6.7%          0.4%      0.6%
100      40      49.0%       44.4%    1.7%      5.1%       44.7%         2.9%      4.0%
250      100     119.8%      96.8%    3.7%      18.4%      109.4%        7.2%      10.0%
```

Worker requests hit first, at about 209 members and 84 boxes; the largest
parts then are mail (one request per hold operation), the boxes' alerts and
the relay.

## What is still over

These are the test's `PENDING` list, each held to its target until fixed;
the test fails once one meets its target and is still listed, so the list
only shrinks.

```
controller: alarm             every 30 s, always    target 288 a day: armed only when reconcile has
                                                    work, else 5 min with jitter; load once an alarm
controller: box job-take      every 30 s over HTTP  target 48 a box a day: on a socket hint that a
                                                    job is queued, else every 30 min
app: relay, away from home    a request per frame   target 2,000 a day at 100 members: devices
                                                    reach boxes directly (tunnel, IPv6, a
                                                    punched path); the relay only as the fallback
```

The relay is a design question for David: every storage request a device
makes away from home is a Worker request and a Durable Object request. A
Photos library browsed from a phone on mobile data is thousands a day.

## The rules

- No timers where an event will do. A box learns of mail on a hibernating
  socket (`Hold.watch`); a fallback round every two hours.
- Long intervals, with jitter, only while there is work: the app's CI
  sender asks the controller every 30 minutes when nothing is queued.
- Hibernating WebSockets only (`acceptWebSocket`); keepalives are protocol
  pings, which are not billed and do not wake the object.
- Read-mostly answers are kept in the Worker, per isolate, not asked of an
  object per request: the users Worker's log, roots and ban tables (60 s,
  `answers.rs`; a device that must read its own writes asks `fresh=1`), the
  storage relay's ban decisions (120 s), the mail directory's word on an
  account (30 s). Each is signed or checked by its reader: a kept one can
  be late, never wrong.
- No Durable Object request per page view: public sites route from what the
  Worker kept for a minute.
- Only changed rows are written: an alerts report rewrites `seen` alone; a
  controller save writes the records its stored manifest does not name and
  nothing when nothing changed. What changes on every request (replay
  entries, challenges, counters, last-seen times) stays in memory.
- Sign-in attempts are counted in the users object's memory, per account
  name and per source (`limits.rs`): a refused try writes nothing and costs
  one object request; only a try let through spends a guess, one row.
- No index that doubles a write: a table keyed by text is WITHOUT ROWID.
- An object reads its state from memory, and after a wake from hibernation
  (it is evicted between events) from one snapshot row, not every record:
  the controller read ~14,000 rows an hour with three boxes until
  2026-12-10, ~300 since. A box's unchanged heartbeat is answered from
  its socket and the state's digest, two rows.
- KV for what changes rarely and is read a lot, never for what changes per
  request: 1,000 writes a day is the whole account's.
- A box polls a Worker at most every few minutes and only while it has
  work; anything faster goes on the controller's socket.

Freshness that these cost, each within what was already allowed: a ban or a
new root reaches a box within 5 minutes (it may upload on a log read in the
last 5 minutes when the users Worker is away); the storage Worker's relay
within 2 minutes; a box down is mailed after 20 minutes.

## The alert

The alerts Worker reads the day's usage from the GraphQL Analytics API every
hour (`checkUsage`, a cron trigger at :07) and mails the owners once a day for
each limit past 50%, and, from 02:00 UTC, once for each limit on pace to run
out before midnight (its share over the share of the day gone).

On 2026-12-09 it counted rows written (its query and totals were right; the
same query read 100,787 that evening) but said nothing in time: half was
crossed only at about 06:00, seven hours before the limit, and its mail, if
sent, went to the alerts address, not to anyone watching; from 13:00 the
Fleet object could no longer write, and it wrote the alert's history before
mailing, so nothing more could go out. Now: on pace is said from two hours
in (that day: 03:07, 139%), the mail goes before anything is written, and a
warning the Fleet object refuses fails the check in the Worker's log. It needs two secrets on `commonty-os-alerts`:
`USAGE_TOKEN`, an API token with Account Analytics: Read and nothing else,
and `ACCOUNT_ID`.

## The brake

"We need to not let that happen" (David, 2026-12-10). The same hourly check
puts the brake on when any counter (Worker or object requests, GB-s, rows
read or written, KV reads or writes) passes 70% of its daily limit: it
writes `slow` (when slow mode ends, the next 00:00 UTC) into the controller's
routes KV namespace (the alerts Worker's `CONTROL` binding, which `commonty
alerts deploy` binds to the namespace titled `commonty-controller-routes`),
once a day. The
controller's five-minute watchdog reads it (288 KV reads a day) and hands it
to the object on its internal path; the object keeps it in memory and one
row. Until midnight:

- plans carry `slow_until`: a box reports every 480 s instead of 120 s and
  takes jobs only on the controller's hint or while some run (an agent from
  before ignores it; boxes take it with their next OS release);
- each box not yet told gets a plan on its next report, not a heartbeat;
- the routes snapshot is written only when trust is taken away;
- nothing optional is written: no hourly clock or demand windows, no
  collection, and a busy alarm comes back in 120 s, not 30 s.
