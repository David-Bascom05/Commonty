// What a day of Commonty costs on Cloudflare's free plan
// (docs/internal/cloudflare-budget.md). The JavaScript Workers' costs are
// measured by running their own code (alerts, mail, storage) for a day or an
// operation, metered as Cloudflare bills; the Rust Workers' (users,
// controller), the boxes' and the app's rates are read from the constants in
// their source, so a change there changes the budget. `node budget.mjs`
// prints the per-source table and the scaling table.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
// the repository's root: beside workers/ here, or as the check lays it out
const root = process.env.REPO ?? join(here, '..', '..');
const source = (path) => readFileSync(join(root, path), 'utf8');
// a number from a line of source: `pattern` with one capture
function constant(path, pattern, what) {
  const m = source(path).match(pattern);
  if (!m) throw new Error(`${what}: not found in ${path} (${pattern}); the budget reads it from there`);
  return Number(m[1]);
}
const minutes = (s) => Number(s.replace('min', '')) * 60;

export const DAY = 86400;

// The Workers Free plan's daily limits (developers.cloudflare.com, read
// 2026-12-09). Incoming WebSocket messages count as Durable Object requests
// at 20 to 1; outgoing messages and protocol pings are free; an alarm is a
// request and setAlarm a row written; requests through a service binding
// are counted as Worker requests here (the analytics count them).
export const FREE = {
  workerRequests: 100_000,
  objectRequests: 100_000,
  objectDuration: 13_000,
  rowsRead: 5_000_000,
  rowsWritten: 100_000,
  kvReads: 100_000,
  kvWrites: 1_000,
};
// the target: every limit with twice the room the day needs (David, 2026-12-09)
export const HEADROOM = 2;
// GB-s an object request is active for: 12-08 measured 342 GB-s over 84,700
// requests on the hibernating objects (0.004); rounded up
export const GBS_PER_REQUEST = 0.005;

// How a day is used, per member and per box (the 100-member scenario's
// assumptions; docs/internal/cloudflare-budget.md says why)
export const USE = {
  devicesPerMember: 2,
  // hours a device's app is unlocked a day
  appHours: 4,
  // mail a member receives a day, and sends to members
  mailIn: 20,
  // hours a box serves storage requests a day (backup, sync, repair)
  boxBusyHours: 12,
  // git operations through git.<domain> a member a day, HTTP requests each
  gitOps: 10,
  gitRequests: 3,
  // public CI jobs a member a day, controller calls each
  ciJobs: 1,
  ciCalls: 12,
  // of them, the calls that change the job's state (submit, start, commit,
  // its box's report, approve); the rest only read
  ciChanges: 5,
  // public site visits a day, all members' sites together, per member
  siteVisitsPerMember: 50,
  // times a day a member looks at the status page
  statusViews: 5,
  // the share of members with a computer or a game server of their own
  haveThings: 0.25,
  // share of unlocked device time spent away from the boxes' network, and
  // relay frames a device sync costs there
  away: 0.25,
  relayFramesPerSync: 4,
  // boxes in a rollout, one day in seven; minutes it waits
  rolloutMinutes: 60,
  // the live change feed (docs/design/feed.md): share of unlocked device
  // time no box is reachable (fallback socket, the clock's sync); wakes a
  // member's phone gets a day while away (a wake a mail, the rest
  // coalesced: one a device in WAKE_EVERY); push handles a phone asks for
  // a day (a new FCM token, about weekly)
  noBox: 0.05,
  feedWakes: 25,
  pushHandles: 1 / 7,
};

// ---- rates from the source

export function rates() {
  return {
    // controller: its alarm, the box agent's ticks (each a report on the
    // socket and a job-take over HTTP), the owner refresh
    // the alarm a request arms (arm_in), what a busy controller runs at
    controllerAlarm: constant('core/control/worker/src/glue.rs', /async fn arm\(&self\) -> Result<\(\)> \{\s*self\.arm_in\((\d+)\)/, 'the controller alarm'),
    agentTick: constant('core/control/agent/src/v2runtime.rs', /const REPORT_SECONDS: u64 = (\d+);/, 'the agent read timeout'),
    ownerRefresh: constant('core/control/agent/src/v2runtime.rs', /owner_checked\.saturating_add\((\d+)\)/, 'the owner refresh'),
    // the private networks: each box asks the controller for its things'
    // placements (twice a day, a hint aside); a member's device reads the
    // guests ledger every six hours (a step's new ledger reaches the boxes
    // at once over the feed)
    netAsk: constant('core/control/worker/src/network.rs', /pub const ASK_EVERY: u64 = (\d+) \* 3600;/, 'the network placements ask') * 3600,
    guestsRead: constant('core/accounts/worker/src/guestbook.rs', /pub const READ_EVERY: u64 = (\d+);/, 'the guests ledger read'),
    // the box reads the users log at most this often
    usersLog: constant('core/storage/net/src/removed.rs', /pub const LOG_EVERY: u64 = (\d+);/, 'the users log floor'),
    usersKept: constant('core/accounts/worker/src/answers.rs', /pub const FRESH_SECS: u64 = (\d+);/, 'the users Worker\'s kept answers'),
    directoryRepublish: constant('core/accounts/worker/src/mailside.rs', /pub const REPUBLISH_SECS: u64 = (\d+);/, 'the names table republish'),
    unlockCheckin: minutes(source('os/base/disks/unlock/default.nix').match(/OnUnitActiveSec = "(\d+min)";/)?.[1] ?? '0min'),
    reportTick: minutes(source('os/base/alerts/default.nix').match(/OnUnitActiveSec = "(\d+min)";/)?.[1] ?? '0min'),
    heartbeat: constant('os/base/alerts/default.nix', /commonty-report-tick = unit (\d+);/, 'the report heartbeat'),
    mailEvery: constant('os/services/mail/default.nix', /every = lib\.mkOption \{\s*type = [^;]+;\s*default = (\d+);/, 'the mail box fallback round'),
    appOnline: constant('app/device/src/online.rs', /const EVERY: u64 = (\d+) \* 60;/, 'the app\'s online check') * 60,
    appSync: constant('app/core/src/sync.rs', /pub const SYNC_EVERY: u64 = (\d+);/, 'the app sync'),
    appScan: Math.max(
      constant('app/core/src/sync.rs', /pub const SYNC_EVERY: u64 = (\d+);/, 'the app sync'),
      constant('app/device/src/control.rs', /const SCAN_EVERY: u64 = (\d+) \* 60;/, 'the CI scan') * 60,
    ),
    // following a box, the clock's sync (and the CI scan with it) is hourly
    appScanFollowing: Math.max(
      constant('app/core/src/sync.rs', /pub const SAFETY_EVERY: u64 = (\d+);/, 'the feed\'s safety sync'),
      constant('app/device/src/control.rs', /const SCAN_EVERY: u64 = (\d+) \* 60;/, 'the CI scan') * 60,
    ),
    wakeEvery: constant('workers/storage/worker.js', /^export const WAKE_EVERY = (\d+);/m, 'the feed\'s wake floor'),
    appLearn: constant('app/device/src/net.rs', /const LEARN_EVERY: Duration = Duration::from_secs\((\d+) \* 60\);/, 'the app\'s fleet boxes list') * 60,
    storagePolicy: constant('workers/storage/worker.js', /^const POLICY_EVERY = (\d+);/m, 'the storage policy read'),
    storageRoots: constant('workers/storage/worker.js', /^const ROOTS_EVERY = (\d+);/m, 'the storage roots read'),
    // SQLite rows the controller writes per operation, measured on its
    // engine and storage by tests/scheduling.rs (controller_rows_written_a_day)
    rowsAlarm: constant('core/control/worker/src/cost.rs', /pub const ROWS_PER_ALARM: u64 = (\d+);/, 'the controller\'s rows an alarm'),
    rowsReport: constant('core/control/worker/src/cost.rs', /pub const ROWS_PER_REPORT: u64 = (\d+);/, 'the controller\'s rows a report'),
    rowsClient: constant('core/control/worker/src/cost.rs', /pub const ROWS_PER_CLIENT: u64 = (\d+);/, 'the controller\'s rows a client request'),
    rowsRenewal: constant('core/control/worker/src/cost.rs', /pub const ROWS_PER_RENEWAL: u64 = (\d+);/, 'the controller\'s rows a names log renewal'),
    rowsClose: constant('core/control/worker/src/cost.rs', /pub const ROWS_PER_CLOSE: u64 = (\d+);/, 'the controller\'s rows a socket closing'),
    rowsNet: constant('core/control/worker/src/cost.rs', /pub const ROWS_PER_NET_ASK: u64 = (\d+);/, 'the controller\'s rows a network placements ask'),
    rowsJob: constant('core/control/worker/src/cost.rs', /pub const ROWS_PER_JOB_CALL: u64 = (\d+);/, 'the controller\'s rows a CI job call'),
    accountsWindow: constant('core/control/worker/src/glue.rs', /const ACCOUNTS_RENEW: u64 = (\d+) \* 60;/, 'the names log renewal') * 60,
    // the alerts Worker's usage checks a day (its cron, fleet/workers.json)
    usageChecks: usageChecks(),
    // the status page's collector (its cron, deploy.sh) and the outside
    // check's (status.yml), in seconds
    statusTick: 60 * constant('workers/status/deploy.sh', /\[\{"cron":"\*\/(\d+) \* \* \* \*"\}\]/, 'the status collector\'s cron'),
    statusLook: constant('app/tauri/src/service_status.rs', /pub const EVERY: u64 = (\d+) \* 60;/, 'the app\'s status look') * 60,
    statusProbe: 60 * constant('.github/workflows/status.yml', /cron: "\d+-59\/(\d+) \* \* \* \*"/, 'the outside check\'s schedule'),
  };
}

// the alerts Worker's cron as fleet/workers.json declares it: checks a day
function usageChecks() {
  const crons = JSON.parse(source('fleet/workers.json')).workers.alerts.crons;
  if (crons?.length !== 1) throw new Error('the alerts Worker: one cron expected in fleet/workers.json');
  const [minute, hour] = crons[0].split(' ');
  if (hour !== '*') throw new Error(`the alerts cron: every hour expected, not ${crons[0]}`);
  return 24 * minute.split(',').length;
}

// ---- the relay's hard caps (docs/internal/cloudflare-budget.md, Per path
// caps), read from the code that enforces them: what a box and a device
// hold themselves to (core/storage/net/src/relay_budget.rs), what the
// storage Worker holds each box's mailbox and each sender to, and the share
// of the day's requests past which the fleet goes quiet (alerts worker.js)
function rustCaps(name) {
  const m = source('core/storage/net/src/relay_budget.rs').match(new RegExp(`pub const ${name}: Caps = Caps \\{ minute: (\\d+), day: (\\d+) \\};`));
  if (!m) throw new Error(`relay_budget.rs: ${name} not found; the budget reads it from there`);
  return { minute: Number(m[1]), day: Number(m[2]) };
}
function workerCaps(name) {
  const m = source('workers/storage/worker.js').match(new RegExp(`^export const ${name} = \\{ minute: (\\d+), day: (\\d+) \\};`, 'm'));
  if (!m) throw new Error(`storage worker.js: ${name} not found; the budget reads it from there`);
  return { minute: Number(m[1]), day: Number(m[2]) };
}
export function relayCaps() {
  return {
    box: rustCaps('BOX'),
    device: rustCaps('DEVICE'),
    quiet: rustCaps('QUIET'),
    mailbox: workerCaps('RELAY_BOX'),
    mailboxQuiet: workerCaps('RELAY_QUIET_BOX'),
    from: workerCaps('RELAY_FROM'),
    fromQuiet: workerCaps('RELAY_QUIET_FROM'),
    quietAt: constant('workers/alerts/worker.js', /^export const USAGE_QUIET = ([\d.]+);/m, 'the fleet\'s quiet share'),
  };
}

// The worst day the relay can cost with every node of a fleet on a bad
// release (2026-12-20: one box's empty reach book, 144,295 object requests
// in an hour): every box and every device sending all it may, its day's cap
// and then the quiet caps' urgent frames. Worker requests are each node's
// own cap (a frame refused in the Worker is still a request); object
// requests are held besides by each box's mailbox.
export function relayWorstDay(m, b, c = relayCaps(), use = USE) {
  const devices = m * use.devicesPerMember;
  const nodes = b + devices;
  const workers = b * c.box.day + devices * c.device.day + nodes * c.quiet.day;
  const objects = Math.min(workers, b * (c.mailbox.day + c.mailboxQuiet.day));
  return { workers, objects };
}

// ---- the sources: what each costs a day for `m` members and `b` boxes,
// given `unit` (the measured per-operation costs, measure.mjs) and `r`
// (rates). Each: workers, objects (requests), reads, writes, kvReads, kvWrites.

// one round of the status page's asking (docs/design/uptime.md): six sources
// over service bindings; behind them eight object requests, each check a row
// written and removed; the status object its four rows read and two written
export const STATUS_ROUND = { objects: 8, reads: 12, writes: 12 };
// an outside check: eight public answers, which ask no object (beat.js,
// answerStatus), and the status page's own and its report, which do
export const PROBE_RUN = { publicAsks: 8, ownAsks: 2, rows: 6 };

const zero = { workers: 0, objects: 0, reads: 0, writes: 0, kvReads: 0, kvWrites: 0 };
const times = (c, n) => Object.fromEntries(Object.entries({ ...zero, ...c }).map(([k, v]) => [k, v * n]));

export function sources(m, b, unit, r, use = USE) {
  const devices = m * use.devicesPerMember;
  const appSeconds = devices * use.appHours * 3600;
  const busy = b * use.boxBusyHours * 3600;
  const list = [
    // the boxes
    ['alerts: box reports (on change, heartbeat)', `${r.heartbeat} s`, times(unit.alertsBoxDay, b)],
    ['alerts: rollout questions and views', `${use.rolloutMinutes} min a week`, times(unit.rolloutMinute, use.rolloutMinutes / 7 * b)],
    ['alerts: usage check (the brake and quiet mode)', `${DAY / r.usageChecks} s`, { ...zero, workers: r.usageChecks, kvReads: 2 * r.usageChecks }],
    ['unlock: box check-in (KV: stolen, home, share)', `${r.unlockCheckin} s`, { ...zero, workers: b * DAY / r.unlockCheckin, kvReads: 3 * b * DAY / r.unlockCheckin, kvWrites: b }],
    ['users: names log read by busy boxes', `${r.usersLog} s`, { ...zero, workers: busy / r.usersLog, objects: Math.min(busy / r.usersLog, 2 * DAY / r.usersKept) }],
    ['storage: roots and ban tables read by the fleet object', `${r.storageRoots} s / ${r.storagePolicy} s`,
      { ...zero, workers: (use.boxBusyHours * 3600) * (1 / r.storageRoots + 1 / r.storagePolicy), objects: 2 * DAY / r.usersKept }],
    ['mail: hold watch and fallback rounds, per member', `${r.mailEvery} s`, times(unit.mailIdleDay(r.mailEvery), m)],
    ['mail: messages in, woken and fetched', `${use.mailIn} a member`, times(unit.mailMessage, m * use.mailIn)],
    ['mail: names table republished', `${r.directoryRepublish} s`, { ...zero, workers: DAY / r.directoryRepublish, objects: 2 * DAY / r.directoryRepublish, writes: 2 * DAY / r.directoryRepublish }],
    // the controller, at the rates in its source today (its alarm also reads
    // the names log through the users Worker, kept answers)
    // rows written: each operation's measured rows (cost.rs), a setAlarm one
    // more where the operation arms the alarm; the state is read from the
    // object's memory, SQLite only after a restart
    ['controller: alarm', `${r.controllerAlarm} s`, { ...zero, objects: DAY / r.controllerAlarm, workers: DAY / r.controllerAlarm, writes: (r.rowsAlarm + 1) * DAY / r.controllerAlarm, reads: (b + 30) * 24 }],
    ['controller: box socket reports', `${r.agentTick} s`, { ...zero, objects: b * DAY / r.agentTick / 20, writes: r.rowsReport * b * DAY / r.agentTick }],
    ['controller: names log window renewed', `${r.accountsWindow} s`, { ...zero, writes: r.rowsRenewal * DAY / r.accountsWindow }],
    ['controller: box reconnects', '1 h', { ...zero, workers: b * 24, objects: b * 24, writes: (r.rowsReport + r.rowsClose + 1) * b * 24 }],
    ['controller: box job-take', `${r.agentTick} s`, { ...zero, workers: b * DAY / r.agentTick, objects: b * DAY / r.agentTick, reads: b * (b + 30) * DAY / r.agentTick, writes: (r.rowsClient + 1) * b * DAY / r.agentTick / 2 }],
    // a challenge and the ask, signed afresh: nothing written (cost.rs)
    ['controller: box network placements', `${r.netAsk} s`, { ...zero, workers: 2 * b * DAY / r.netAsk, objects: 2 * b * DAY / r.netAsk, writes: r.rowsNet * b * DAY / r.netAsk }],
    ['users: guests ledger read by members\' devices', `${r.guestsRead} s`, { ...zero, workers: m * DAY / r.guestsRead, objects: m * DAY / r.guestsRead }],
    ['controller: box owner refresh', `${r.ownerRefresh} s`, { ...zero, workers: b * DAY / r.ownerRefresh, objects: b * DAY / r.ownerRefresh, writes: (r.rowsClient + 1) * b * DAY / r.ownerRefresh / 2 }],
    // the members
    ['app: online check (users, storage, mail)', `${r.appOnline} s`, { ...zero, workers: 3 * appSeconds / r.appOnline }],
    // the CI sender reads pull requests and asks the controller only with a
    // sync (control.rs ci_tick's scan), and otherwise only while jobs wait
    ['app: CI scan with a sync (controller, names log)', `${r.appScanFollowing} s, ${r.appScan} s with no box`, (() => {
      const n = 2 * appSeconds * ((1 - use.noBox) / r.appScanFollowing + use.noBox / r.appScan);
      return { ...zero, workers: n, objects: n };
    })()],
    // the live change feed: per change, nothing while boxes are reachable
    // (signals go box to device and box to box). A phone away is woken
    // through the storage Worker (FCM, no object); a computer with no box
    // its sealed signal on its fallback socket (one object request each)
    ['feed: wakes for devices away', `${use.feedWakes} a member, one a device in ${r.wakeEvery} s`,
      { ...zero, workers: m * Math.min(use.feedWakes, DAY / r.wakeEvery), objects: m * use.feedWakes * use.noBox }],
    ['feed: push handles (a new FCM token)', `${Math.round(1 / use.pushHandles)} days a phone`, { ...zero, workers: m * use.pushHandles }],
    // each its challenge and the connect (two Worker requests), an object
    // request and the one row a connect writes; hibernating between signals
    ['feed: fallback sockets, no box reachable', `${use.noBox * 100}% of app time, hourly`,
      { ...zero, workers: 2 * devices * use.appHours * use.noBox, objects: devices * use.appHours * use.noBox, writes: devices * use.appHours * use.noBox }],
    ['app: the fleet\'s boxes, from the storage Worker', `${r.appLearn} s`, { ...zero, workers: appSeconds / r.appLearn, objects: appSeconds / r.appLearn }],
    ['app: relay, away from the boxes', `${use.away * 100}% of app time`, times(unit.relayFrame, use.away * appSeconds / r.appSync * use.relayFramesPerSync)],
    ['git: pushes and fetches through git.<domain>', `${use.gitOps} a member`, { ...zero, workers: m * use.gitOps * use.gitRequests }],
    ['CI: public jobs', `${use.ciJobs} a member`, { ...zero, workers: m * use.ciJobs * use.ciCalls, objects: m * use.ciJobs * use.ciCalls, writes: m * use.ciJobs * (use.ciChanges * r.rowsJob + use.ciCalls + 4) }],
    ['status: the collector asks every service', `${r.statusTick} s`, (() => {
      const n = DAY / r.statusTick;
      // the cron is a request; what it asks over service bindings is not one
      // (developers.cloudflare.com/workers/platform/pricing, Service bindings)
      return { ...zero, workers: n, objects: n * (1 + STATUS_ROUND.objects), reads: n * STATUS_ROUND.reads, writes: n * STATUS_ROUND.writes };
    })()],
    ['status: the outside check', `${r.statusProbe} s`, (() => {
      const n = DAY / r.statusProbe;
      return { ...zero, workers: n * (PROBE_RUN.publicAsks + PROBE_RUN.ownAsks), objects: n * PROBE_RUN.ownAsks, reads: n * PROBE_RUN.rows, writes: n * PROBE_RUN.rows };
    })()],
    // the answer is kept a minute, so the object is asked once a minute at most
    ['status: the page and the app read it', `${use.statusViews} a member`, { ...zero, workers: m * use.statusViews, objects: Math.min(m * use.statusViews, DAY / 60) }],
    // for the alerts, while unlocked; a member with a computer or a game
    // server asks the controller for them too
    ['status: the app looks for alerts', `${r.statusLook} s`, (() => {
      const n = appSeconds / r.statusLook;
      return { ...zero, workers: n * (1 + 2 * use.haveThings), objects: n / 10 + n * 2 * use.haveThings };
    })()],
    ['sites: public visits (routes kept a minute)', `${use.siteVisitsPerMember} a member`, { ...zero, workers: m * use.siteVisitsPerMember, objects: Math.min(m * use.siteVisitsPerMember, 2 * 1440) }],
  ];
  return list.map(([name, every, c]) => ({ name, every, ...zero, ...c }));
}

// Every source that reaches a Durable Object, with what holds it to its
// count (docs/internal/cloudflare-budget.md, Per path caps). A new path that
// asks an object fails the budget test until it is named here, with its cap
// and the test that holds it.
export const CAPS = {
  'alerts: box reports (on change, heartbeat)': 'the report timer (os/base/alerts), one a box a heartbeat; a box past it is refused by its Box object; alerts worker.test',
  'alerts: rollout questions and views': 'a rollout question every 5 minutes a box, only while a rollout waits; alerts worker.test',
  'users: names log read by busy boxes': 'the box reads at most every LOG_EVERY (removed.rs); the users Worker answers from its isolate for FRESH_SECS (answers.rs); budget test',
  'storage: roots and ban tables read by the fleet object': 'read again at most every ROOTS_EVERY and POLICY_EVERY per isolate (storage worker.js); budget test',
  'mail: hold watch and fallback rounds, per member': 'the box mail fallback round (os/services/mail every); mail worker.test',
  'mail: messages in, woken and fetched': 'one object request per message step; mail worker.test',
  'mail: names table republished': 'every REPUBLISH_SECS (mailside.rs); budget test',
  'controller: alarm': 'arm_in on work only, else 5 minutes (glue.rs); slow mode past the brake; control tests/scheduling.rs',
  'controller: box socket reports': 'REPORT_SECONDS (v2runtime.rs), 480 s in slow mode; scheduling.rs',
  'controller: box reconnects': 'socket backoff in the agent; scheduling.rs',
  'controller: box job-take': 'REPORT_SECONDS, only on a hint in slow mode; scheduling.rs',
  'controller: box network placements': 'ASK_EVERY (network.rs); budget test',
  "users: guests ledger read by members' devices": 'READ_EVERY (guestbook.rs); budget test',
  'controller: box owner refresh': 'owner_checked (v2runtime.rs); budget test',
  'app: CI scan with a sync (controller, names log)': 'only with a sync (sync.rs SYNC_EVERY, SAFETY_EVERY; QUIET_EVERY while quiet); app sync tests',
  'feed: wakes for devices away': 'WAKE_EVERY a device, BOX_WAKES a box an hour (storage worker.js); storage worker.test',
  'feed: fallback sockets, no box reachable': 'a challenge a connect, the socket hibernating; storage worker.test',
  "app: the fleet's boxes, from the storage Worker": 'LEARN_EVERY (net.rs); budget test',
  'app: relay, away from the boxes': 'the relay budget: a device DEVICE, a box BOX (relay_budget.rs), each box mailbox RELAY_BOX, each sender RELAY_FROM, urgent only at the quiet caps past 60%; relay_budget.rs tests, storage worker.test, net.rs mixed-version rollout, budget test',
  'CI: public jobs': 'the calls of a job, each a client request; control tests',
  'status: the collector asks every service': 'its cron (deploy.sh), one round a tick; each service keeps its answer a minute; status worker.test',
  'status: the outside check': 'its schedule (status.yml); one report a place a run, older ones refused; status worker.test',
  'status: the page and the app read it': 'status.json kept a minute per isolate (KEPT, beat.js); status worker.test',
  'status: the app looks for alerts': 'service_status.rs EVERY, while unlocked; the controller only for someone with things; budget test',
  'sites: public visits (routes kept a minute)': 'routes kept a minute per isolate: at most 2 a minute; budget test',
};

// Sources whose fix is someone else's work under way (docs/internal/
// cloudflare-budget.md, What is still over): each with the budget it must
// meet. The test holds the rest to the headroom at once, and these at their
// targets; when one is fixed, it comes off this list and its source rates
// count as they are.
export const PENDING = {
  'controller: alarm': (m, b, r) => ({ ...zero, objects: 288, workers: 288, writes: 288 * (r.rowsAlarm + 1), reads: 24 * (b + 30) }),
  'controller: box job-take': (m, b, r) => ({ ...zero, workers: b * 48, objects: b * 48, reads: b * 48 * (b + 30), writes: b * 48 * (r.rowsClient + 1) }),
  'app: relay, away from the boxes': (m) => ({ ...zero, workers: 20 * m, objects: 21 * m }),
};
let ratesRead;
export const withTargets = (list, m, b, r = (ratesRead ??= rates())) => list.map((s) => (PENDING[s.name] ? { ...s, ...PENDING[s.name](m, b, r), target: true } : s));

export function totals(list) {
  const t = { ...zero };
  for (const s of list) for (const k of Object.keys(zero)) t[k] += s[k];
  return {
    workerRequests: t.workers,
    objectRequests: t.objects,
    objectDuration: t.objects * GBS_PER_REQUEST,
    rowsRead: t.reads,
    rowsWritten: t.writes,
    kvReads: t.kvReads,
    kvWrites: t.kvWrites,
  };
}

// each limit's share of the free plan
export const shares = (t) => Object.fromEntries(Object.entries(FREE).map(([k, l]) => [k, t[k] / l]));

// the scale a limit is crossed at: members, boxes growing with them
export function firstLimit(unit, r, boxesFor, f = (l) => l) {
  for (let m = 1; m <= 5000; m += 1) {
    const s = shares(totals(f(sources(m, boxesFor(m), unit, r), m, boxesFor(m))));
    const over = Object.entries(s).find(([, v]) => v >= 1);
    if (over) return { members: m, boxes: boxesFor(m), limit: over[0] };
  }
  return null;
}

export const boxesFor = (m) => Math.max(3, Math.round(m * 0.4));
