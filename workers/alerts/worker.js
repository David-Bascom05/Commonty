// The alerts service (docs/design/os.md, Alerts). Each box reports every few
// minutes, signed with its TPM key, as a list of named checks. An email goes out
// when a check starts failing, once a day while it stays so, when it passes
// again, when a box falls silent or comes back, and once a week to say how
// things are. It runs outside the house.
//
// It also says when a box may start a release (Update order and reboots): once
// every box before it in the release's order has been healthy on that release
// for a while, or was already silent when the rollout began. A box that went
// silent during it, or rolled it back, stops it, and that is mailed. The box
// asks with its TPM key, carrying the release as the admin signed it: the
// release's counter and order come from that signature, never from the box.
//
// Storage: one object per box (its key and owner, when it last reported, what is
// wrong, which release it keeps), and one for the fleet (the admin's signed
// list, when each release's rollout began).
//
// Bindings: BOX, FLEET (Durable Objects), MAIL (send_email), ADMIN_KEYS,
// RELEASE_KEYS (what releases are signed with; ADMIN_KEYS if unset), FROM,
// OWNERS (JSON: owner to address). SILENCE, WEEK, REMIND and SETTLE, in seconds,
// for tests.
import { signedByAdmin, signedByBox } from '../unlock/worker.js';

const PURPOSE = 'commonty-alerts';
const SKEW = 600;
// a box says how it is when that changes, and at least every ten minutes
// (os/base/alerts, HEARTBEAT): a box down this long is mailed
const SILENCE = 20 * 60;
const WEEK = 7 * 24 * 60 * 60;
const RETRY = 60;
// a problem that stays open is said again this often
const REMIND = 24 * 60 * 60;
// how long a box must have been healthy on a release before the next one starts
const SETTLE = 30 * 60;
// how long the fleet keeps a box's rollout view (Fleet.viewOf)
const VIEW_KEPT = 60;
const NAME = /^[a-z][a-z0-9-]{0,31}$/;
const MOST_CHECKS = 32;
const MOST_BEFORE = 64;
// a release, as `ssh-keygen -Y sign` signed it (core/cli/src/shared/release.rs)
const RELEASE_PURPOSE = 'commonty-release';
// start times kept: older releases' are dropped, never the newest's
const KEEP_ROLLOUTS = 16;
// Capacity warnings are not release failures. Storage regressions do count.
const NOT_HEALTH = new Set(['space-80']);

// What is mailed (David, 2026-12-09): only real problems, once each and once
// when mended; routine events (an update, a restart that comes back well, a
// passing blip) go only to the history the app shows. Each kind is mailed or
// kept for the app as the admins choose (Fleet, alert-prefs); these are the
// defaults.
export const KINDS = ['down', 'update', 'storage', 'budget', 'reboot-loop', 'service', 'update-done', 'weekly', 'security'];
export const EMAIL_BY_DEFAULT = new Set(['down', 'update', 'storage', 'budget']);
// a check must stay wrong this long before it is said: an update's restarts
// and a reboot's first minutes pass by unsaid
const GRACE = 8 * 60;
// more unplanned restarts than this in an hour is a reboot loop
const LOOP = 3;
const HISTORY = 64;
export function kindOf(check) {
  if (['disks', 'storage', 'space-90'].includes(check)) return 'storage';
  if (check === 'update') return 'update';
  return 'service';
}
// the deployment's own defaults (ALERT_PREFS, JSON), under the admins' choice
const prefsOf = (env, stored) => {
  let base = {};
  try {
    base = JSON.parse(env.ALERT_PREFS ?? '{}');
  } catch { /* none */ }
  return { ...base, ...(stored ?? {}) };
};
export const mailed = (prefs, kind) => (prefs?.[kind] ?? (EMAIL_BY_DEFAULT.has(kind) ? 'email' : 'app')) === 'email';
async function remember(storage, kind, text) {
  const history = (await storage.get('history')) ?? [];
  history.push({ at: now(), kind, text });
  await storage.put('history', history.slice(-HISTORY));
}
// an open check as kept before 2026-12-09 was its detail alone, and mailed
const openOf = (v) => (typeof v === 'string' ? { detail: v, since: 0, said: 'email' } : { ...v });

const encoder = new TextEncoder();
const now = () => Math.floor(Date.now() / 1000);
const text = (status, body = '') => new Response(body, { status });
const fresh = (at) => Number.isInteger(at) && Math.abs(now() - at) <= SKEW;
const seconds = (value, otherwise) => Number(value ?? otherwise);

// a box's own words go into an email: plain characters, and not many
const plain = (words) => String(words).replace(/[^\x20-\x7e]/g, ' ').slice(0, 200);

async function send(env, owner, subject, lines) {
  const to = JSON.parse(env.OWNERS)[owner];
  if (!to) throw new Error(`no address for owner ${owner}`);
  await env.MAIL.send({ from: env.FROM, to, subject: `Commonty: ${subject}`, text: `${lines.join('\n')}\n` });
}

const object = (space, name) => space.get(space.idFromName(name));
async function tell(space, name, path, body) {
  return object(space, name).fetch(`https://object${path}`, { method: 'POST', body: JSON.stringify(body ?? {}) });
}

const counter = (n) => n === null || n === undefined || (Number.isSafeInteger(n) && n >= 0);
// Resume acknowledges specific failure events, not a wall-clock second. A
// recurrence in the same second must still stop the rollout. Old timestamp
// acknowledgements migrate conservatively by acknowledging nothing.
const identityOf = (box) => box?.identity ?? `legacy:${box?.key ?? ''}`;
const identifiedFailure = (failure, box) => failure == null ? null
  : { ...failure, identity: failure.identity ?? identityOf(box) };
const failureIncident = (failure) => JSON.stringify(failure.kind === 'silence'
  ? ['silence', failure.identity, failure.since] : ['failure', failure.identity, failure.sequence ?? 0]);
const silenceIncident = (view) => JSON.stringify(['silence', view.identity, view.when]);
const acknowledged = (resumed, release, box, failure) => {
  const ack = resumed[release]?.[box];
  return typeof ack?.identity === 'string' && ack.identity === failure?.identity
    && Number.isSafeInteger(ack.sequence) && ack.sequence >= 0 ? ack.sequence : -1;
};

// The checks, and the release the box keeps: a check named "release", always
// well, so a service from before it takes it as one more check
function checksOf(report) {
  const list = JSON.parse(report);
  if (!Array.isArray(list) || list.length > MOST_CHECKS) throw new Error('not a report');
  let release = null;
  const checks = [];
  for (const { name, ok, detail, kept, trial, booted, failed, bootId, authorized, rollback } of list) {
    if (typeof name !== 'string' || !NAME.test(name) || typeof ok !== 'boolean') throw new Error('not a check');
    if (name === 'release') {
      if (![kept, trial, failed].every(counter) || typeof booted !== 'boolean') throw new Error('not a release');
      if (bootId !== undefined && (typeof bootId !== 'string' || !/^[a-f0-9-]{36}$/.test(bootId))) throw new Error('not a boot identifier');
      if (!counter(authorized)) throw new Error('not an authorization');
      if (rollback != null && (![rollback.counter, rollback.target, rollback.withdrawn].every((n) => Number.isSafeInteger(n) && n >= 0) ||
          !(rollback.target < rollback.withdrawn && rollback.withdrawn < rollback.counter))) throw new Error('not a rollback');
      release = { kept: kept ?? null, trial: trial ?? null, booted, failed: failed ?? null, bootId: bootId ?? null,
        authorized: authorized ?? null, rollback: rollback ?? null };
    } else {
      checks.push({ name, ok, detail: plain(detail ?? '') });
    }
  }
  return { checks, release };
}

export class Box {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
    this.pending = Promise.resolve();
  }

  serial(operation) {
    const run = this.pending.then(operation);
    this.pending = run.catch(() => {});
    return run;
  }

  async complete(result) {
    for (const [path, body] of result?.notifications ?? []) await tell(this.env.FLEET, 'fleet', path, body);
    if (result?.later) return result.later();
    return result?.response ?? result;
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    // Read-only views never wait on a report notifying Fleet. Mutations are
    // serialized, and cross-object calls happen afterwards to avoid cycles
    // with a fleet list update waiting for /expect or /forget.
    if (path === '/rollout') return text(200, JSON.stringify(await this.view()));
    if (!['/report', '/expect', '/question', '/forget'].includes(path)) return text(200, JSON.stringify(await this.status()));
    return this.complete(await this.serial(() => this.handle(request, path)));
  }

  async handle(request, path) {
    const body = await request.json();
    if (path === '/report') return this.report(body);
    if (path === '/expect') return this.expect(body);
    if (path === '/question') return this.question(body);
    if (path === '/forget') {
      await this.storage.deleteAlarm();
      await this.storage.deleteAll();
      return text(200);
    }
    return text(200, JSON.stringify(await this.status()));
  }

  // the admin's list names this box: from now its silence is noticed
  async expect({ name, key, owner, epoch }) {
    if (!Number.isSafeInteger(epoch) || epoch < 1) return text(400, 'no enrollment epoch');
    const box = await this.storage.get('box');
    const identity = box?.key === key ? identityOf(box) : `enrollment:${epoch}:${name}:${key}`;
    if (box?.key !== key) {
      // a new key is a new box: nothing known of the old one holds
      for (const part of ['open', 'reminded', 'release', 'healthy', 'baseline', 'failure', 'failure-sequence', 'active-failure']) await this.storage.delete(part);
      await this.storage.put('seen', { at: 0, when: now(), silent: false });
      await this.watch(now());
    }
    // Publish identity only after its state is reset. If cleanup fails, retry
    // still sees the old key and repeats cleanup; it cannot retain an old
    // active-failure signature under an already published new identity.
    await this.storage.put('box', { name, key, owner, identity });
    return text(200);
  }

  async watch(from) {
    await this.storage.setAlarm((from + seconds(this.env.SILENCE, SILENCE)) * 1000);
  }

  async report({ at, sig, report }) {
    const box = await this.storage.get('box');
    if (!box || typeof report !== 'string') return text(403, 'not a box I know');
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(report)));
    const hex = [...digest].map((b) => b.toString(16).padStart(2, '0')).join('');
    const message = `commonty report v1\0${box.name}\0${at}\0${hex}`;
    if (!(await signedByBox(box.key, message, sig))) return text(403, 'not signed by that box');
    const seen = await this.storage.get('seen');
    if (!fresh(at) || at <= seen.at) return text(403, 'stale');
    let checks;
    let release;
    try {
      ({ checks, release } = checksOf(report));
    } catch {
      return text(400, 'not a report');
    }

    const stored = (await this.storage.get('open')) ?? {};
    const open = Object.fromEntries(Object.entries(stored).map(([k, v]) => [k, openOf(v)]));
    const before = { ...open };
    const t = now();
    const grace = seconds(this.env.GRACE, GRACE);
    for (const c of checks.filter((c) => !c.ok && !Object.hasOwn(open, c.name))) {
      open[c.name] = { detail: c.detail, since: t, said: null };
      await remember(this.storage, kindOf(c.name), `${box.name}: wrong: ${c.name}: ${c.detail}`);
    }
    // wrong long enough to say, and not said yet
    const due = checks.filter((c) => !c.ok && open[c.name].said === null && t - open[c.name].since >= grace);
    const mended = checks.filter((c) => c.ok && Object.hasOwn(open, c.name));
    for (const c of mended) await remember(this.storage, kindOf(c.name), `${box.name}: well again: ${c.name}`);
    const loop = await this.loop(checks, release, box);
    let silent = seen.silent;
    if (silent) await remember(this.storage, 'down', `${box.name} is reporting again`);
    const reminded = (await this.storage.get('reminded')) ?? 0;
    const emailedOpen = Object.entries(open).filter(([name, o]) => o.said === 'email' && !mended.some((c) => c.name === name));
    const remind = !due.length && !mended.length && emailedOpen.length > 0 &&
      t - reminded >= seconds(this.env.REMIND, REMIND);
    const prefs = due.length || mended.length || silent || remind || loop ? await this.prefs() : {};
    const sayDue = due.filter((c) => mailed(prefs, kindOf(c.name)));
    // mended is mailed only where wrong was
    const sayMended = mended.filter((c) => open[c.name].said === 'email');
    const sayBack = silent === true || silent === 'email';
    const sayLoop = loop && mailed(prefs, 'reboot-loop');
    let said = true;
    if (sayDue.length || sayMended.length || sayBack || remind || sayLoop) {
      const still = emailedOpen.map(([name, o]) => `still wrong: ${name}: ${o.detail}`);
      const lines = [
        ...(sayBack ? [`${box.name} is reporting again.`] : []),
        ...(sayLoop ? [loop] : []),
        ...sayDue.map((c) => `wrong: ${c.name}: ${c.detail}`),
        ...sayMended.map((c) => `well again: ${c.name}`),
        ...(remind || sayDue.length ? still : []),
      ];
      const subject = sayDue.length || remind || sayLoop ? `${box.name} needs a look` : `${box.name} is well again`;
      try {
        await send(this.env, box.owner, remind ? `${subject} (still)` : subject, lines);
        if (sayDue.length || sayMended.length || remind || sayLoop) await this.storage.put('reminded', t);
      } catch (error) {
        said = false;
        console.error(`not mailed: ${error.message}`);
      }
    }
    // only what was said is remembered as said: what was not is said next time
    for (const c of due) {
      if (!mailed(prefs, kindOf(c.name))) open[c.name].said = 'app';
      else if (said) open[c.name].said = 'email';
    }
    for (const c of mended) if (said || open[c.name].said !== 'email') delete open[c.name];
    if (said) silent = false;
    if (JSON.stringify(open) !== JSON.stringify(stored)) await this.storage.put('open', open);
    const notifications = release ? await this.kept(release, checks, open, before, seen) : [];
    await this.storage.put('seen', { at, when: now(), silent });
    // the alarm stands from before (it looks at `seen` when it rings and
    // sets itself again from there); a new one only when there is none, or
    // the one set was the silent box's daily reminder
    if (seen.silent || (await this.storage.getAlarm()) === null) await this.watch(now());
    return { response: text(200), notifications };
  }

  // Which release the box keeps, and since when it has been healthy on it:
  // nothing on trial, what it keeps booted, and nothing wrong that counts
  async kept(release, checks, open, before, seen) {
    const notifications = [];
    const previous = await this.storage.get('release');
    // only what changed is written (docs/internal/cloudflare-budget.md)
    if (JSON.stringify(previous) !== JSON.stringify(release)) await this.storage.put('release', release);
    const wrong = [...new Set([...checks.filter((c) => !c.ok).map((c) => c.name), ...Object.keys(open)])]
      .filter((name) => !NOT_HEALTH.has(name));
    const healthy = release.kept !== null && release.trial === null && release.booted && release.bootId !== null && wrong.length === 0;
    const was = await this.storage.get('healthy');
    if (!healthy) await this.storage.delete('healthy');
    else if (was?.counter !== release.kept || was?.bootId !== release.bootId || now() - (seen?.when ?? 0) >= seconds(this.env.SILENCE, SILENCE)) {
      await this.storage.put('healthy', { counter: release.kept, bootId: release.bootId, since: now() });
    }
    // A baseline distinguishes pre-existing storage trouble from something
    // newly broken by this release. Missing baseline evidence never proves
    // health; it simply cannot attribute an existing failure to a release.
    const candidate = release.trial ?? release.kept;
    let baseline = await this.storage.get('baseline');
    if (candidate !== null && baseline?.counter !== candidate) {
      baseline = { counter: candidate, wrong: previous ? Object.keys(before) : wrong };
      await this.storage.put('baseline', baseline);
    }
    const regressions = wrong.filter((name) => !baseline?.wrong.includes(name));
    let failure = null;
    if (release.failed !== null && (release.kept ?? -1) < release.failed) {
      failure = { counter: release.failed, why: 'rolled it back' };
    } else if (release.trial === null && release.booted && regressions.length) {
      failure = { counter: release.kept, why: `has new failing checks: ${regressions.sort().join(', ')}` };
    }
    const active = JSON.stringify(failure);
    const wasActive = await this.storage.get('active-failure');
    if (failure && active !== wasActive) {
      await this.recordFailure(failure);
    }
    if (active !== wasActive) await this.storage.put('active-failure', active);
    const recorded = identifiedFailure(await this.storage.get('failure'), await this.storage.get('box'));
    if (recorded) {
      const box = await this.storage.get('box');
      notifications.push(['/observed', { box: box.name, failure: recorded }]);
    }
    if (release.rollback) {
      const box = await this.storage.get('box');
      const { counter, target, withdrawn } = release.rollback;
      const outcome = release.authorized > counter ? 'superseded'
        : release.failed === counter ? 'failed'
          : release.trial === counter ? 'on trial'
            : release.kept === counter && release.booted ? 'kept' : 'pending';
      notifications.push(['/outcome', { box: box.name, counter, target, withdrawn, outcome }]);
    }
    return notifications;
  }

  async recordFailure(failure) {
    const sequence = ((await this.storage.get('failure-sequence')) ?? 0) + 1;
    await this.storage.put('failure-sequence', sequence);
    const recorded = { ...failure, at: now(), sequence, identity: identityOf(await this.storage.get('box')) };
    await this.storage.put('failure', recorded);
    return recorded;
  }

  // May this box start a release? Asked as a report is: signed with its TPM
  // key, fresh, and each question newer than the last. The release comes as the
  // admin signed it, and only what it says is used
  async question({ at, sig, question }) {
    const box = await this.storage.get('box');
    if (!box || typeof question !== 'string') return text(403, 'not a box I know');
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(question)));
    const hex = [...digest].map((b) => b.toString(16).padStart(2, '0')).join('');
    if (!(await signedByBox(box.key, `commonty rollout v1\0${box.name}\0${at}\0${hex}`, sig))) {
      return text(403, 'not signed by that box');
    }
    if (!fresh(at) || at <= ((await this.storage.get('asked')) ?? 0)) return text(403, 'stale');
    let release;
    try {
      const { release: words, releaseSig } = JSON.parse(question);
      const keys = this.env.RELEASE_KEYS ?? this.env.ADMIN_KEYS ?? '';
      if (typeof words !== 'string' || !(await signedByAdmin(keys, words, String(releaseSig), RELEASE_PURPOSE))) {
        return text(403, 'not a signed release');
      }
      release = JSON.parse(words);
    } catch {
      return text(400, 'not a question about a rollout');
    }
    const order = Array.isArray(release.order) ? release.order : [];
    const place = order.indexOf(box.name);
    if (!Number.isSafeInteger(release.counter) || release.counter < 0 || place < 0) {
      return text(400, 'that release does not order this box');
    }
    await this.storage.put('asked', at);
    const before = release.urgent ? [] : order.slice(0, place);
    return { later: () => tell(this.env.FLEET, 'fleet', '/rollout', { box: box.name, counter: release.counter, before }) };
  }

  // what the rollout needs to know of this box
  async view() {
    const box = await this.storage.get('box');
    const seen = await this.storage.get('seen');
    return {
      known: Boolean(box),
      identity: identityOf(box),
      when: seen?.when ?? 0,
      release: (await this.storage.get('release')) ?? null,
      healthy: (await this.storage.get('healthy')) ?? null,
      failure: identifiedFailure(await this.storage.get('failure'), box),
    };
  }

  async alarm() {
    return this.complete(await this.serial(() => this.handleAlarm()));
  }

  async handleAlarm() {
    const notifications = [];
    const box = await this.storage.get('box');
    const seen = await this.storage.get('seen');
    if (!box) return;
    const limit = seconds(this.env.SILENCE, SILENCE);
    const remind = seconds(this.env.REMIND, REMIND);
    if (!seen.silent && now() - seen.when < limit) {
      await this.watch(seen.when);
      return;
    }
    const release = await this.storage.get('release');
    const candidate = release?.trial ?? release?.kept;
    if (candidate !== undefined && candidate !== null) {
      let failure = await this.storage.get('failure');
      if (!seen.silent || failure?.counter !== candidate) {
        failure = await this.recordFailure({ counter: candidate, why: 'went silent during the rollout', kind: 'silence', since: seen.when });
      }
      notifications.push(['/observed', { box: box.name, failure: identifiedFailure(failure, box) }]);
    }
    if (seen.silent && now() - seen.reminded < remind) {
      await this.storage.setAlarm((seen.reminded + remind) * 1000);
      return { notifications };
    }
    const hours = Math.round((now() - seen.when) / 3600);
    if (!seen.silent) await remember(this.storage, 'down', `${box.name} has not reported for ${Math.round((now() - seen.when) / 60)} minutes`);
    try {
      const email = mailed(await this.prefs(), 'down');
      if (email) {
        await send(this.env, box.owner, `${box.name} is silent${seen.silent ? ' (still)' : ''}`, [
          seen.silent
            ? `${box.name} has not reported for ${hours} hours.`
            : `${box.name} has not reported for ${Math.round((now() - seen.when) / 60)} minutes.`,
          'It may be off or cut off. A box waiting at boot to unlock says so, when it can.',
        ]);
      }
      await this.storage.put('seen', { ...seen, silent: email ? 'email' : 'app', reminded: now() });
      await this.storage.setAlarm((now() + remind) * 1000);
    } catch (error) {
      console.error(`not mailed: ${error.message}`);
      await this.storage.setAlarm((now() + RETRY) * 1000);
    }
    return { notifications };
  }

  async status() {
    const box = await this.storage.get('box');
    const seen = await this.storage.get('seen');
    return {
      box: box?.name,
      lastReport: seen?.at || null,
      silent: Boolean(seen?.silent),
      open: Object.fromEntries(Object.entries((await this.storage.get('open')) ?? {}).map(([k, v]) => [k, openOf(v).detail])),
      release: (await this.storage.get('release')) ?? null,
      history: (await this.storage.get('history')) ?? [],
    };
  }

  // the admins' choice of what is mailed, from the fleet's object (asked
  // only when there is something to say)
  async prefs() {
    try {
      return prefsOf(this.env, await (await tell(this.env.FLEET, 'fleet', '/prefs')).json());
    } catch {
      return prefsOf(this.env, {});
    }
  }

  // More than LOOP restarts that did not shut down cleanly in an hour, said
  // once an hour: the line to say, or null
  async loop(checks, release, box) {
    const restart = checks.find((c) => c.name === 'restart');
    if (!restart || restart.ok || !release?.bootId) return null;
    const t = now();
    const kept = ((await this.storage.get('unplanned')) ?? []).filter((r) => t - r.at < 3600);
    if (kept.some((r) => r.bootId === release.bootId)) return null;
    kept.push({ bootId: release.bootId, at: t });
    await this.storage.put('unplanned', kept);
    if (kept.length <= LOOP) return null;
    const said = (await this.storage.get('looped')) ?? 0;
    if (t - said < 3600) return null;
    await this.storage.put('looped', t);
    const line = `${box.name} is in a reboot loop: ${kept.length} restarts without shutting down in the last hour`;
    await remember(this.storage, 'reboot-loop', line);
    return line;
  }
}

export class Fleet {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
    this.pending = Promise.resolve();
  }

  // Network calls to boxes/mail yield to other requests. Keep each fleet
  // transition whole so a concurrent resume cannot overwrite a new pause.
  fetch(request) {
    // read alone, outside the queue: a box asks it while the fleet may be
    // waiting on that box
    if (new URL(request.url).pathname === '/prefs') return this.storage.get('prefs').then((p) => text(200, JSON.stringify(p ?? {})));
    const run = this.pending.then(() => this.handle(request));
    this.pending = run.catch(() => {});
    return run;
  }

  async handle(request) {
    const path = new URL(request.url).pathname;
    const body = await request.json();
    if (path === '/boxes') return this.boxes(body);
    if (path === '/rollout') return this.rollout(body);
    if (path === '/usage') return this.usage(body);
    if (path === '/observed') return this.observed(body);
    if (path === '/outcome') return this.outcome(body);
    return this.admin(body);
  }

  async signed({ message, signature }) {
    if (typeof message !== 'string' || !(await signedByAdmin(this.env.ADMIN_KEYS ?? '', message, String(signature), PURPOSE))) {
      return [null, text(403, 'not signed by an admin key')];
    }
    const parsed = JSON.parse(message);
    if (!fresh(parsed.at)) return [null, text(403, 'stale: check the clock, and sign again')];
    return [parsed, null];
  }

  // the whole list of boxes, each with its key and who owns it
  async boxes(body) {
    const [list, refused] = await this.signed(body);
    if (refused) return refused;
    const { at, boxes } = list;
    const owners = JSON.parse(this.env.OWNERS);
    const good = boxes && typeof boxes === 'object' && Object.entries(boxes).every(
      ([name, b]) => NAME.test(name) && typeof b?.key === 'string' && Object.hasOwn(owners, b.owner),
    );
    if (!good) return text(400, 'not a list of boxes, each with a key and a known owner');
    const old = await this.storage.get('list');
    if (old && at <= old.at) return text(409, 'the list kept is as new or newer');
    // Consume identity context durably before any Box reset. A crash after
    // /expect or /forget but before list publication cannot reuse the epoch.
    const epoch = ((await this.storage.get('enrollment-epoch')) ?? 0) + 1;
    if (!Number.isSafeInteger(epoch)) return text(409, 'enrollment epoch exhausted');
    await this.storage.put('enrollment-epoch', epoch);
    for (const name of Object.keys(old?.boxes ?? {})) {
      if (!Object.hasOwn(boxes, name)) await tell(this.env.BOX, name, '/forget');
    }
    for (const [name, b] of Object.entries(boxes)) await tell(this.env.BOX, name, '/expect', { ...b, name, epoch });
    await this.storage.put('list', { at, boxes });
    if ((await this.storage.getAlarm()) === null) await this.next(seconds(this.env.WEEK, WEEK));
    return text(200, `${Object.keys(boxes).length} boxes`);
  }

  // May `box` start release `counter` now? `before` is what the signed release
  // puts ahead of it. Asked without a signature: the answer says only which
  // boxes are ready, by name, and a box only ever holds itself back by it
  async rollout({ box, counter, before }) {
    const list = await this.storage.get('list');
    const good = Number.isSafeInteger(counter) && counter >= 0 && Array.isArray(before) &&
      before.length <= MOST_BEFORE && before.every((n) => typeof n === 'string' && NAME.test(n));
    if (!good) return text(400, 'not a question about a rollout');
    if (!list || !Object.hasOwn(list.boxes, box)) return text(403, 'not a box I know');
    // only ever a release the admin signed (Box.question): the newest such
    // rollout is never dropped, only ones older than the last few
    const rollouts = (await this.storage.get('rollouts')) ?? {};
    if (!Object.hasOwn(rollouts, counter)) {
      rollouts[counter] = now();
      const newest = Math.max(...Object.keys(rollouts).map(Number));
      for (const old of Object.keys(rollouts).map(Number)) {
        if (old <= newest - KEEP_ROLLOUTS) delete rollouts[old];
      }
      await this.storage.put('rollouts', rollouts);
      for (const key of ['paused', 'resumed']) {
        const records = (await this.storage.get(key)) ?? {};
        for (const old of Object.keys(records)) {
          if (!Object.hasOwn(rollouts, old)) delete records[old];
        }
        await this.storage.put(key, records);
      }
    }
    if (!Object.hasOwn(rollouts, counter)) return text(409, 'that release is long superseded');
    const began = rollouts[counter];
    const silence = seconds(this.env.SILENCE, SILENCE);
    const settle = seconds(this.env.SETTLE, SETTLE);
    const waiting = [];
    const skipped = [];
    const stopped = [];
    const resumed = (await this.storage.get('resumed')) ?? {};
    const view = (name) => this.viewOf(name);
    // The whole fleet, not just the prefix before this requester. A failure
    // on a later box must also stop the first box and other hardware groups.
    for (const name of Object.keys(list.boxes)) {
      const v = await view(name);
      if (v.failure?.counter === counter && (v.failure.sequence ?? 0) > acknowledged(resumed, counter, name, v.failure)) {
        stopped.push([name, v.failure.why, failureIncident(v.failure)]);
      } else if ((v.release?.trial === counter || v.release?.kept === counter) && now() - v.when >= silence) {
        stopped.push([name, 'went silent during the rollout', silenceIncident(v)]);
      }
    }
    for (const name of before) {
      if (!Object.hasOwn(list.boxes, name)) {
        skipped.push(`${name} (not watched)`);
        continue;
      }
      const v = await view(name);
      const on = v.healthy && v.release?.booted && v.release.trial === null &&
        v.healthy.counter === v.release.kept && v.healthy.bootId === v.release.bootId &&
        v.healthy.counter >= counter;
      if (on && now() - v.when < silence && now() - v.healthy.since >= settle) continue;
      if (now() - v.when >= silence) {
        // offline before it began, and it never said it started: skipped.
        // One that started, or went silent since, may be stuck in it:
        // everything after it waits
        const started = Math.max(v.release?.trial ?? -1, v.release?.kept ?? -1) >= counter;
        if (!started && v.when + silence <= began) skipped.push(name);
        else stopped.push([name, 'went silent during the rollout', silenceIncident(v)]);
      } else if (v.failure?.counter === counter && (v.failure.sequence ?? 0) > acknowledged(resumed, counter, name, v.failure)) {
        if (!stopped.some(([n]) => n === name)) stopped.push([name, v.failure.why, failureIncident(v.failure)]);
      } else {
        waiting.push(on ? `${name} to stay healthy a while` : name);
      }
    }
    await this.pause(counter, stopped);
    const paused = (await this.storage.get('paused'))?.[counter];
    if (paused) return text(200, JSON.stringify({ go: false, why: paused.why }));
    const go = !waiting.length;
    const why = go
      ? (skipped.length ? `skipped, offline before it began: ${skipped.join(', ')}` : '')
      : [...stopped.map(([n, w]) => `stopped at ${n}: it ${w}`), ...waiting.map((w) => `waiting for ${w}`)].join('; ');
    return text(200, JSON.stringify({ go, why }));
  }

  // A box's rollout view, kept VIEW_KEPT seconds: every box asking while a
  // rollout waits would otherwise read every box's object each time, the
  // fleet squared (docs/internal/cloudflare-budget.md). A failure a box
  // reports still pauses the rollout at once (observed).
  async viewOf(name) {
    this.views ??= new Map();
    const kept = this.views.get(name);
    const keep = seconds(this.env.VIEW_KEPT, VIEW_KEPT);
    if (kept && now() - kept.at < keep) return kept.v;
    const v = await (await tell(this.env.BOX, name, '/rollout')).json();
    this.views.set(name, { at: now(), v });
    return v;
  }

  // something to tell the owners: kept for the app, and mailed if its kind is
  async notify(kind, subject, lines) {
    await remember(this.storage, kind, `${subject}: ${lines[0] ?? ''}`);
    if (!mailed(prefsOf(this.env, await this.storage.get('prefs')), kind)) return;
    for (const owner of Object.keys(JSON.parse(this.env.OWNERS))) await send(this.env, owner, subject, lines);
  }

  // past half of a free limit: said once a day for each, to every owner
  async usage({ date, over, totals }) {
    const told = (await this.storage.get('usage-told')) ?? { date: '', limits: [] };
    const already = told.date === date ? told.limits : [];
    const fresh = over.filter(([k]) => Object.hasOwn(FREE, k) && !already.includes(k));
    if (!fresh.length) return text(200);
    const lines = [
      `Cloudflare's free plan, ${date} (UTC) so far:`,
      ...over.map(([k, share]) => `${LIMIT_NAMES[k] ?? k}: ${Math.round(totals[k])} of ${FREE[k]} (${Math.round(share * 100)}%)`),
      'At 100% that part of Commonty stops until midnight UTC. What costs what: docs/internal/cloudflare-budget.md.',
    ];
    await this.notify('budget', `Cloudflare usage past half: ${fresh.map(([k]) => LIMIT_NAMES[k] ?? k).join(', ')}`, lines);
    await this.storage.put('usage-told', { date, limits: [...already, ...fresh.map(([k]) => k)] });
    return text(200);
  }

  async observed({ box, failure }) {
    const list = await this.storage.get('list');
    const rollouts = (await this.storage.get('rollouts')) ?? {};
    const resumed = (await this.storage.get('resumed')) ?? {};
    if (list?.boxes?.[box] && Object.hasOwn(rollouts, failure.counter) && (failure.sequence ?? 0) > acknowledged(resumed, failure.counter, box, failure)) {
      await this.pause(failure.counter, [[box, failure.why, failureIncident(failure)]]);
    }
    return text(200);
  }

  async outcome({ box, counter, target, withdrawn, outcome }) {
    const list = await this.storage.get('list');
    if (!list?.boxes?.[box]) return text(403);
    const told = (await this.storage.get('outcomes')) ?? [];
    const key = `${counter}:${box}:${outcome}`;
    if (!told.includes(key)) {
      try {
        await this.notify(outcome === 'failed' ? 'update' : 'update-done', `${box}: rollback 0.${counter} ${outcome}`, [
          `${box}: rollback order 0.${counter} restoring software from 0.${target}, withdrawing 0.${withdrawn}: ${outcome}.`,
          'User data is not restored. Other boxes may have different outcomes; check fleet status.',
        ]);
        told.push(key);
        await this.storage.put('outcomes', told.slice(-128));
      } catch (error) {
        console.error(`not mailed: ${error.message}`);
      }
    }
    return text(200);
  }

  async pause(counter, stopped) {
    if (!stopped.length) return;
    const paused = (await this.storage.get('paused')) ?? {};
    if (!Object.hasOwn(paused, counter)) {
      paused[counter] = { at: now(), why: stopped.map(([name, why]) => `stopped at ${name}: it ${why}; entire rollout paused`).join('; ') };
      await this.storage.put('paused', paused);
    }
    // Persist the stop before sending email. A mail outage cannot authorize
    // more boxes, and the next report/question retries the notification.
    await this.stopped(counter, stopped);
  }

  // Each failure event is mailed once after success. A new sequence or
  // enrollment is a new incident; retries of the same event stay deduplicated.
  async stopped(counter, stopped) {
    if (!stopped.length) return;
    const told = (await this.storage.get('stopped')) ?? [];
    for (const [name, why, incident] of stopped) {
      const key = JSON.stringify([counter, name, incident]);
      if (told.includes(key)) continue;
      try {
        await this.notify('update', `the rollout of 0.${counter} stopped at ${name}`, [
          `${name} ${why}: the entire rollout is paused.`,
          'Healthy updated boxes stay on this release. An admin must explicitly resume or publish a signed rollback.',
        ]);
        told.push(key);
      } catch (error) {
        console.error(`not mailed: ${error.message}`);
      }
    }
    await this.storage.put('stopped', told.slice(-64));
  }

  async statuses() {
    const list = await this.storage.get('list');
    const out = [];
    for (const name of Object.keys(list?.boxes ?? {}).sort()) {
      const status = await (await tell(this.env.BOX, name, '/status')).json();
      out.push({ ...status, owner: list.boxes[name].owner });
    }
    return out;
  }

  async weekly() {
    const all = await this.statuses();
    for (const owner of new Set(all.map((s) => s.owner))) {
      const theirs = all.filter((s) => s.owner === owner);
      const wrong = theirs.filter((s) => s.silent || Object.keys(s.open).length || !s.lastReport);
      const lines = theirs.map((s) => {
        if (s.silent) return `${s.box}: silent`;
        if (!s.lastReport) return `${s.box}: has never reported`;
        const open = Object.entries(s.open).map(([name, detail]) => `${name}: ${detail}`);
        return `${s.box}: ${open.length ? open.join('; ') : 'well'}`;
      });
      // all well is said nowhere; what is wrong goes to the app, or mail if chosen
      if (!wrong.length) continue;
      await remember(this.storage, 'weekly', `weekly: ${wrong.length} to look at`);
      if (mailed(prefsOf(this.env, await this.storage.get('prefs')), 'weekly')) await send(this.env, owner, `weekly: ${wrong.length} to look at`, lines);
    }
  }

  async next(after) {
    await this.storage.setAlarm((now() + after) * 1000);
  }

  async alarm() {
    try {
      await this.weekly();
      await this.next(seconds(this.env.WEEK, WEEK));
    } catch (error) {
      console.error(`not mailed: ${error.message}`);
      await this.next(RETRY * 60);
    }
  }

  async admin(body) {
    const [order, refused] = await this.signed(body);
    if (refused) return refused;
    // a recorded order is never carried out twice, nor an older one
    if (order.at <= ((await this.storage.get('order')) ?? 0)) return text(409, 'that order was already carried out');
    await this.storage.put('order', order.at);
    if (order.action === 'status') return text(200, JSON.stringify(await this.statuses()));
    if (order.action === 'history') {
      return text(200, JSON.stringify({ prefs: (await this.storage.get('prefs')) ?? {}, history: (await this.storage.get('history')) ?? [] }));
    }
    if (order.action === 'alert-prefs') {
      const prefs = order.prefs;
      if (typeof prefs !== 'object' || prefs === null || Array.isArray(prefs)
        || !Object.entries(prefs).every(([k, v]) => KINDS.includes(k) && ['email', 'app'].includes(v))) {
        return text(400, `prefs: each of ${KINDS.join(', ')} as "email" or "app"`);
      }
      await this.storage.put('prefs', prefs);
      return text(200, JSON.stringify(prefs));
    }
    if (order.action === 'resume-rollout') {
      if (!Number.isSafeInteger(order.counter) || order.counter < 0) return text(400, 'not a release counter');
      const paused = (await this.storage.get('paused')) ?? {};
      if (!Object.hasOwn(paused, order.counter)) return text(409, 'that rollout is not paused');
      const resumed = (await this.storage.get('resumed')) ?? {};
      const list = await this.storage.get('list');
      resumed[order.counter] = {};
      for (const name of Object.keys(list?.boxes ?? {})) {
        const v = await (await tell(this.env.BOX, name, '/rollout')).json();
        if (v.failure?.counter === order.counter) resumed[order.counter][name] = { identity: v.failure.identity, sequence: v.failure.sequence ?? 0 };
      }
      await this.storage.put('resumed', resumed);
      delete paused[order.counter];
      await this.storage.put('paused', paused);
      return text(200, 'rollout resumed');
    }
    if (order.action !== 'weekly') return text(400, 'no such action');
    await this.weekly();
    return text(200);
  }
}

// ---- Cloudflare usage (docs/internal/cloudflare-budget.md)
//
// Every hour (a cron trigger) the account's usage so far today is read from
// Cloudflare's GraphQL analytics with USAGE_TOKEN (Account Analytics: Read
// only) for ACCOUNT_ID, and the owners are mailed once a day for each free
// limit past half. Without the token, nothing is asked.

// the Workers Free plan's daily limits (developers.cloudflare.com, 2026-12)
export const FREE = {
  workerRequests: 100_000,
  objectRequests: 100_000,
  objectDuration: 13_000,
  rowsRead: 5_000_000,
  rowsWritten: 100_000,
  kvReads: 100_000,
  kvWrites: 1_000,
};
export const USAGE_WARN = 0.5;
const LIMIT_NAMES = {
  workerRequests: 'Worker requests',
  objectRequests: 'Durable Object requests (incoming WebSocket messages count 1 in 20)',
  objectDuration: 'Durable Object duration, GB-s',
  rowsRead: 'SQLite rows read',
  rowsWritten: 'SQLite rows written',
  kvReads: 'KV reads',
  kvWrites: 'KV writes, deletes and lists',
};

export const usageQuery = (account, date) => `{ viewer { accounts(filter: {accountTag: "${account}"}) {
  w: workersInvocationsAdaptive(limit: 1000, filter: {date: "${date}"}) { sum { requests } }
  o: durableObjectsInvocationsAdaptiveGroups(limit: 1000, filter: {date: "${date}"}) { sum { requests } }
  p: durableObjectsPeriodicGroups(limit: 1000, filter: {date: "${date}"}) { sum { duration rowsRead rowsWritten inboundWebsocketMsgCount } }
  k: kvOperationsAdaptiveGroups(limit: 1000, filter: {date: "${date}"}) { dimensions { actionType } sum { requests } }
} } }`;

// GraphQL's answer as the day's totals, in FREE's terms
export function usageTotals(data) {
  const a = data?.viewer?.accounts?.[0];
  if (!a) throw new Error('no usage for that account');
  const add = (rows, f) => (rows ?? []).reduce((n, r) => n + (Number(f(r)) || 0), 0);
  return {
    workerRequests: add(a.w, (r) => r.sum.requests),
    objectRequests: add(a.o, (r) => r.sum.requests) + add(a.p, (r) => r.sum.inboundWebsocketMsgCount) / 20,
    objectDuration: add(a.p, (r) => r.sum.duration),
    rowsRead: add(a.p, (r) => r.sum.rowsRead),
    rowsWritten: add(a.p, (r) => r.sum.rowsWritten),
    kvReads: add((a.k ?? []).filter((r) => r.dimensions.actionType === 'read'), (r) => r.sum.requests),
    kvWrites: add((a.k ?? []).filter((r) => r.dimensions.actionType !== 'read'), (r) => r.sum.requests),
  };
}

// the limits past USAGE_WARN, each with its share
export function overHalf(totals) {
  return Object.entries(FREE)
    .map(([k, limit]) => [k, (totals[k] ?? 0) / limit])
    .filter(([, share]) => share >= USAGE_WARN);
}

export async function checkUsage(env, at = new Date()) {
  if (!env.USAGE_TOKEN || !env.ACCOUNT_ID) return [];
  const date = at.toISOString().slice(0, 10);
  const answer = await fetch('https://api.cloudflare.com/client/v4/graphql', {
    method: 'POST',
    headers: { authorization: `Bearer ${env.USAGE_TOKEN}`, 'content-type': 'application/json' },
    body: JSON.stringify({ query: usageQuery(env.ACCOUNT_ID, date) }),
  });
  const body = await answer.json();
  if (!answer.ok || body.errors?.length) throw new Error(`usage not read: ${answer.status} ${JSON.stringify(body.errors ?? '').slice(0, 200)}`);
  const totals = usageTotals(body.data);
  const over = overHalf(totals);
  if (over.length) await tell(env.FLEET, 'fleet', '/usage', { date, over, totals });
  return over;
}

export default {
  async scheduled(_event, env, ctx) {
    ctx.waitUntil(checkUsage(env).catch((e) => console.error(e.message)));
  },

  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    if (request.method !== 'POST') return text(404, 'not here');
    if (Number(request.headers.get('content-length') ?? 0) > 65536) return text(413, 'too long');
    let body;
    try {
      body = await request.json();
    } catch {
      return text(400, 'not json');
    }
    try {
      if (path === '/api/boxes') return await tell(env.FLEET, 'fleet', '/boxes', body);
      if (path === '/api/admin') return await tell(env.FLEET, 'fleet', '/admin', body);
      if (path === '/api/rollout' && typeof body.box === 'string' && NAME.test(body.box)) {
        return await tell(env.BOX, body.box, '/question', body);
      }
      if (path === '/api/report' && typeof body.box === 'string' && NAME.test(body.box)) {
        return await tell(env.BOX, body.box, '/report', body);
      }
    } catch (error) {
      console.error(error.stack ?? String(error));
      return text(500, 'failed');
    }
    return text(404, 'not here');
  },
};
