// The alerts service (docs/design/os.md, Alerts). Each box reports every few
// minutes, signed with its TPM key, as a list of named checks. An email goes out
// when a check starts failing, once a day while it stays so, when it passes
// again, when a box falls silent or comes back, and once a week to say how
// things are. It runs outside the house.
//
// It also says when a box may start a release (Updates in waves): the release's
// first wave (the boxes it orders) at once, then a tenth of the other boxes,
// then everyone, each wave once enough of the reachable boxes of the one before
// have been healthy on it for a day. Boxes within a wave never wait for each
// other, and a box that is offline or has not taken the release never holds
// anyone back. Only an observed failure (a box that fell back, or came back
// with something newly wrong) pauses the whole rollout, and that is mailed.
// The box asks with its TPM key, carrying the release as the admin signed it:
// the release's counter and first wave come from that signature, never from
// the box. Nothing polls: what a box says arrives with its reports and
// questions, and an answer says when asking again could change it.
//
// Storage: one object per box (its key and owner, when it last reported, what is
// wrong, which release it keeps), and one for the fleet (the admin's signed
// list, each release's rollout: when it began, its waves and when each began).
//
// Bindings: BOX, FLEET (Durable Objects), MAIL (send_email), ADMIN_KEYS,
// RELEASE_KEYS (what releases are signed with; ADMIN_KEYS if unset), FROM,
// OWNERS (JSON: owner to address). SILENCE, WEEK, REMIND, SETTLE, POWER_GRACE, WAVE and ASK,
// in seconds, for tests.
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
// how long a wave runs, and its boxes must have been healthy on the release,
// before the next wave starts: a day covers the nightly window
const WAVE = 24 * 60 * 60;
// a box told to wait asks again no sooner than this, unless the answer can
// only change later (the wave's day is not over)
const ASK = 60 * 60;
// a box told that another is restarting asks again this soon
const TURN_ASK = 5 * 60;
// a box let go that still answers from the boot before after this long did
// not restart: the next one goes
const TURN = 20 * 60;
// a restart only to prove that the box boots what it runs
const PROOF = 'proof';
// the share of a wave's reachable boxes on the release that must be healthy
// on it, as a fraction: nine in ten
const ENOUGH = [9, 10];
// the waves after the first: a tenth of the other boxes (at least one), then
// everyone
const TRIAL = 10;
// how long the fleet keeps a box's rollout view (Fleet.viewOf)
const VIEW_KEPT = 60;
const NAME = /^[a-z][a-z0-9-]{0,31}$/;
const MOST_CHECKS = 32;
const MOST_FIRST = 256;
// a release, as `ssh-keygen -Y sign` signed it (core/cli/src/shared/release.rs)
const RELEASE_PURPOSE = 'commonty-release';
// start times kept: older releases' are dropped, never the newest's
const KEEP_ROLLOUTS = 16;
// how far past the last release announced a new one may be (releases count up by one)
const AHEAD = 16;
const KEEP_ANNOUNCED = 64;
// the audience the release train asks GitHub's token for (commonty release)
const OIDC_AUDIENCE = 'commonty-alerts';
// Capacity warnings are not release failures. Storage regressions do count.
// Nor is a box that could not fetch the list of boxes: that says nothing of its
// release
// nor one on battery
const NOT_HEALTH = new Set(['space-80', 'boxes-list', 'power']);

// What is mailed (David, 2026-12-09): only real problems, once each and once
// when mended; routine events (an update, a restart that comes back well, a
// passing blip) go only to the history the app shows. Each kind is mailed or
// kept for the app as the admins choose (Fleet, alert-prefs); these are the
// defaults.
export const KINDS = ['down', 'update', 'storage', 'budget', 'reboot-loop', 'service', 'update-done', 'weekly', 'security', 'power'];
export const EMAIL_BY_DEFAULT = new Set(['down', 'update', 'storage', 'budget', 'power']);
// a check must stay wrong this long before it is said: an update's restarts
// and a reboot's first minutes pass by unsaid
const GRACE = 8 * 60;
// more unplanned restarts than this in an hour is a reboot loop
const LOOP = 3;
const HISTORY = 64;
// a check that was mailed as wrong is mailed as well again only once it has
// stayed well this long: one that comes and goes is one problem
const SETTLE = 60 * 60;
// power is said after this long on battery, and the mains after this long back:
// a cord bumped for a moment says nothing
const POWER_GRACE = 2 * 60;
export function kindOf(check) {
  if (['disks', 'storage', 'boxes-list', 'space-90'].includes(check)) return 'storage';
  if (check === 'update' || check === 'power') return check;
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
const onBattery = (o) => (o && openOf(o).well === undefined ? openOf(o).since : null);
const utc = (at) => `${new Date(at * 1000).toISOString().slice(0, 16).replace('T', ' ')} UTC`;
const openOf = (v) => (typeof v === 'string' ? { detail: v, since: 0, said: 'email' } : { ...v });

const encoder = new TextEncoder();
const now = () => Math.floor(Date.now() / 1000);
const text = (status, body = '') => new Response(body, { status });
const fresh = (at) => Number.isInteger(at) && Math.abs(now() - at) <= SKEW;
const seconds = (value, otherwise) => Number(value ?? otherwise);

// a box's own words go into an email: plain characters, and not many
const plain = (words) => String(words).replace(/[^\x20-\x7e]/g, ' ').slice(0, 200);

// which release key made a signature, by the comment fleet.json gives it
function signerOf(env, armored) {
  try {
    const body = /-----BEGIN SSH SIGNATURE-----\n([\s\S]*?)\n-----END SSH SIGNATURE-----/.exec(armored)[1].replace(/\n/g, '');
    const raw = Uint8Array.from(atob(body), (c) => c.charCodeAt(0));
    const len = (at) => (raw[at] << 24 | raw[at + 1] << 16 | raw[at + 2] << 8 | raw[at + 3]) >>> 0;
    const key = btoa(String.fromCharCode(...raw.slice(14, 14 + len(10))));
    const lines = [peopleKeys(env), ciRule(env)?.keys?.join('\n') ?? ''].join('\n');
    const line = lines.split('\n').map((l) => l.trim().split(/\s+/)).find((l) => l[1] === key);
    return plain(line ? line.slice(2).join(' ') || line[0] : 'an unknown key');
  } catch {
    return 'an unknown key';
  }
}

const peopleKeys = (env) => env.RELEASE_KEYS ?? env.ADMIN_KEYS ?? '';
// fleet.json's releaseProvenance: CI's keys and the workflow that may use them
function ciRule(env) {
  try {
    return env.CI_RELEASE_RULE ? JSON.parse(env.CI_RELEASE_RULE) : null;
  } catch {
    return null;
  }
}

// 'person' or 'ci' for a release signed with one of those keys, else null
async function releaseSigner(env, words, armored) {
  if (await signedByAdmin(peopleKeys(env), words, armored, RELEASE_PURPOSE)) return 'person';
  const rule = ciRule(env);
  if (rule?.keys?.length && await signedByAdmin(rule.keys.join('\n'), words, armored, RELEASE_PURPOSE)) return 'ci';
  return null;
}

async function sha256(words) {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(words)));
  return [...d].map((b) => b.toString(16).padStart(2, '0')).join('');
}

const b64url = (s) => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/').padEnd(Math.ceil(s.length / 4) * 4, '=')), (c) => c.charCodeAt(0));
const GITHUB_ISSUER = 'https://token.actions.githubusercontent.com';

// Why `token` is not the release train's GitHub token for commit `rev`, or
// null when it is: signed by GitHub (RS256, its published keys), for this
// service, live, from the workflow and ref and trigger and environment the
// rule names, on a GitHub-hosted runner, at exactly that commit
async function trainToken(env, token, rev) {
  const rule = ciRule(env);
  if (!rule) return 'no rule for CI releases';
  if (typeof token !== 'string' || token.length > 16384) return 'no token';
  const [h, p, s] = token.split('.');
  let header;
  let claims;
  try {
    header = JSON.parse(new TextDecoder().decode(b64url(h)));
    claims = JSON.parse(new TextDecoder().decode(b64url(p)));
  } catch {
    return 'not a token';
  }
  if (header.alg !== 'RS256' || typeof header.kid !== 'string') return 'not an RS256 token';
  let jwks;
  try {
    jwks = env.OIDC_JWKS ? JSON.parse(env.OIDC_JWKS) : await (await fetch(`${GITHUB_ISSUER}/.well-known/jwks`)).json();
  } catch {
    return "GitHub's keys could not be read";
  }
  const jwk = (jwks.keys ?? []).find((k) => k.kid === header.kid && k.kty === 'RSA');
  if (!jwk) return 'signed by a key GitHub does not publish';
  const key = await crypto.subtle.importKey('jwk', { kty: 'RSA', n: jwk.n, e: jwk.e }, { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' }, false, ['verify']);
  if (!(await crypto.subtle.verify('RSASSA-PKCS1-v1_5', key, b64url(s), encoder.encode(`${h}.${p}`)))) return 'not signed by GitHub';
  const at = now();
  const repo = String(rule.repository ?? '').replace(/^https:\/\/github\.com\//, '');
  const workflow = String(rule.workflow ?? '').replace(/^https:\/\/github\.com\//, '');
  const aud = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
  const wrong = [
    claims.iss !== GITHUB_ISSUER && 'issuer',
    !aud.includes(OIDC_AUDIENCE) && 'audience',
    !(Number.isInteger(claims.exp) && claims.exp > at - SKEW) && 'expired',
    !(Number.isInteger(claims.iat) && claims.iat < at + SKEW) && 'issued later',
    claims.repository !== repo && 'repository',
    claims.ref !== rule.ref && 'ref',
    claims.workflow_ref !== `${workflow}@${rule.ref}` && 'workflow',
    !(rule.triggers ?? []).includes(claims.event_name) && 'trigger',
    rule.environment && claims.environment !== rule.environment && 'environment',
    claims.runner_environment !== 'github-hosted' && 'runner',
    (typeof rev !== 'string' || claims.sha !== rev) && 'commit',
  ].filter(Boolean);
  return wrong.length ? `wrong ${wrong.join(', ')}` : null;
}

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
const acknowledged = (resumed, release, box, failure) => {
  const ack = resumed[release]?.[box];
  return typeof ack?.identity === 'string' && ack.identity === failure?.identity
    && Number.isSafeInteger(ack.sequence) && ack.sequence >= 0 ? ack.sequence : -1;
};

// Only what a box was seen doing pauses a rollout: it fell back from the
// release, or came back on it with something newly wrong. Silence never does
// (proofs/model/Fleet/Waves.lean, `pauses_only_on_failure`); older versions
// recorded it as a failure, and those records are ignored.
const observedFailure = (failure) => failure != null && failure.kind !== 'silence';

// May the wave after this one start? Each box of the wave: reachable (it
// reported within SILENCE), took (it is on the release, or trying it, or a
// newer one) and settled (healthy on it, observed throughout, for a WAVE).
// Only reachable boxes that took the release are weighed, so one that is
// offline or not yet updated never holds the wave back; nine in ten of those
// weighed must be settled. Elapsed time is not evidence: some box must have
// been settled, in this wave or one before (`proven`), so a wave all offline
// holds back the next only when no wave before it proved the release
// (proofs/model/Fleet/Waves.lean, `advances`).
export function waveAdvances(boxes, proven = false) {
  const weighed = boxes.filter((b) => b.reachable && b.took);
  const settled = weighed.filter((b) => b.settled).length;
  return (proven || settled >= 1) && settled * ENOUGH[1] >= ENOUGH[0] * weighed.length;
}

// Each box's wave in a release's rollout, fixed when it begins: 0 for the
// boxes the signed release orders, 1 for a tenth of the others (at least one)
// picked from each box's key and the release's counter, so each release picks
// others and nobody chooses them, and 2 for the rest. A box enrolled later is
// in none: it takes the release when it comes.
export async function wavesOf(boxes, first, counter) {
  const cohort = {};
  const rest = [];
  for (const [name, { key }] of Object.entries(boxes)) {
    if (first.includes(name)) {
      cohort[name] = 0;
      continue;
    }
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(`commonty wave\0${key}\0${counter}`)));
    rest.push([[...digest].map((b) => b.toString(16).padStart(2, '0')).join(''), name]);
  }
  rest.sort(([a, x], [b, y]) => (a === b ? (x < y ? -1 : 1) : a < b ? -1 : 1));
  const trial = Math.ceil(rest.length / TRIAL);
  rest.forEach(([, name], i) => {
    cohort[name] = i < trial ? 1 : 2;
  });
  return cohort;
}

const WAVE_NAMES = ['the first wave', 'the tenth', 'everyone'];

// A pause recorded before only observed failures paused (a box gone silent
// stopped it then) is not one now
const SILENT_STOP = /^stopped at [a-z][a-z0-9-]*: it went silent during the rollout$/;
const silenceOnly = (pause) => !Array.isArray(pause.stops) &&
  String(pause.why).split('; ').every((part) => part === 'entire rollout paused' || SILENT_STOP.test(part));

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
    for (const [path, body] of result?.notifications ?? []) {
      const answer = await tell(this.env.FLEET, 'fleet', path, body);
      // A failure is told until the fleet has paused for it and mailed it:
      // retried with the next report, never by a poll
      if (path === '/observed' && answer.ok && JSON.parse(await answer.text()).settled) {
        await this.storage.put('failure-told', failureIncident(body.failure));
      }
    }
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
      for (const part of ['open', 'reminded', 'release', 'healthy', 'up', 'baseline', 'failure', 'failure-sequence', 'active-failure', 'failure-told', 'episode']) await this.storage.delete(part);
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
    // what is wrong: not what is well and only waiting to be said so
    const before = Object.fromEntries(Object.entries(open).filter(([, o]) => o.well === undefined));
    const t = now();
    const settle = seconds(this.env.SETTLE, SETTLE);
    const grace = seconds(this.env.GRACE, GRACE);
    for (const c of checks.filter((c) => !c.ok && !Object.hasOwn(open, c.name))) {
      open[c.name] = { detail: c.detail, since: t, said: null };
      await remember(this.storage, kindOf(c.name), `${box.name}: wrong: ${c.name}: ${c.detail}`);
    }
    // wrong again before it was said to be well: the same problem as before
    for (const c of checks.filter((c) => !c.ok && open[c.name].well !== undefined)) {
      delete open[c.name].well;
      open[c.name].detail = c.detail;
      await remember(this.storage, kindOf(c.name), `${box.name}: wrong again: ${c.name}: ${c.detail}`);
    }
    // wrong long enough to say, and not said yet
    // what the battery has left, as last said
    for (const c of checks.filter((c) => c.name === 'power' && !c.ok)) open.power.detail = c.detail;
    const power = seconds(this.env.POWER_GRACE, POWER_GRACE);
    const due = checks.filter((c) => !c.ok && open[c.name].said === null &&
      t - open[c.name].since >= (c.name === 'power' ? power : grace));
    const well = checks.filter((c) => c.ok && Object.hasOwn(open, c.name));
    for (const c of well.filter((c) => open[c.name].well === undefined)) {
      open[c.name].well = t;
      await remember(this.storage, kindOf(c.name), `${box.name}: well again: ${c.name}`);
    }
    // over: at once, unless it was mailed, which waits for it to stay well
    const mended = well.filter((c) => open[c.name].said !== 'email' ||
      t - open[c.name].well >= (c.name === 'power' ? power : settle));
    const loop = await this.loop(checks, release, box);
    let silent = seen.silent;
    if (silent) await remember(this.storage, 'down', `${box.name} is reporting again`);
    const reminded = (await this.storage.get('reminded')) ?? 0;
    const emailedOpen = Object.entries(open).filter(([, o]) => o.said === 'email' && o.well === undefined);
    // on battery is said once: no daily reminder of its own
    const remind = !due.length && !mended.length && emailedOpen.some(([name]) => name !== 'power') &&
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
        ...(sayBack ? [`${box.name} is reporting again, after nothing since ${utc(seen.when)}.`] : []),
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
    await this.wake(open);
    return { response: text(200), notifications };
  }

  // Which release the box keeps, and since when it has been healthy on it:
  // nothing on trial, what it keeps booted, and nothing wrong that counts
  async kept(release, checks, open, before, seen) {
    const notifications = [];
    const previous = await this.storage.get('release');
    // only what changed is written (docs/internal/cloudflare-budget.md)
    if (JSON.stringify(previous) !== JSON.stringify(release)) await this.storage.put('release', release);
    const wrong = [...new Set([...checks.filter((c) => !c.ok).map((c) => c.name), ...Object.keys(open).filter((name) => open[name].well === undefined)])]
      .filter((name) => !NOT_HEALTH.has(name));
    const healthy = release.kept !== null && release.trial === null && release.booted && release.bootId !== null && wrong.length === 0;
    const was = await this.storage.get('healthy');
    if (!healthy) await this.storage.delete('healthy');
    else if (was?.counter !== release.kept || was?.bootId !== release.bootId || now() - (seen?.when ?? 0) >= seconds(this.env.SILENCE, SILENCE)) {
      await this.storage.put('healthy', { counter: release.kept, bootId: release.bootId, since: now() });
      // a later fault does not undo that this boot came up (Fleet.turn)
      if (was?.bootId !== release.bootId || was.counter !== release.kept) await this.storage.put('up', { counter: release.kept, bootId: release.bootId, at: now() });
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
    // a failure that goes and comes back within SETTLE is one episode, which
    // is mailed once; each return still stops the rollout
    const settle = seconds(this.env.SETTLE, SETTLE);
    const last = await this.storage.get('episode');
    let episode = last && { ...last };
    if (failure) {
      const same = last && last.counter === failure.counter && last.why === failure.why &&
        (last.well === undefined || now() - last.well < settle);
      episode = same ? { counter: last.counter, why: last.why, since: last.since }
        : { counter: failure.counter, why: failure.why, since: now() };
    } else if (episode && episode.well === undefined) episode.well = now();
    if (JSON.stringify(episode) !== JSON.stringify(last)) await this.storage.put('episode', episode);
    if (failure && active !== wasActive) {
      await this.recordFailure({ ...failure, episode: episode.since });
    }
    if (active !== wasActive) await this.storage.put('active-failure', active);
    const recorded = identifiedFailure(await this.storage.get('failure'), await this.storage.get('box'));
    if (observedFailure(recorded) && failureIncident(recorded) !== await this.storage.get('failure-told')) {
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
  // admin signed it, and only what it says is used: its counter, whether it is
  // urgent, and the boxes it orders, which are its first wave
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
    let signer;
    let releaseDigest;
    let boot;
    let onlyTurn;
    try {
      const { release: words, releaseSig, bootId, turn } = JSON.parse(question);
      boot = typeof bootId === 'string' && /^[a-f0-9-]{36}$/.test(bootId) ? bootId : undefined;
      onlyTurn = turn === true;
      signer = typeof words === 'string' ? await releaseSigner(this.env, words, String(releaseSig)) : null;
      if (!signer) return text(403, 'not a signed release');
      release = JSON.parse(words);
      releaseDigest = await sha256(words);
    } catch {
      return text(400, 'not a question about a rollout');
    }
    const first = Array.isArray(release.order) ? release.order : [];
    if (!Number.isSafeInteger(release.counter) || release.counter < 0 || first.length > MOST_FIRST ||
        !first.every((n) => typeof n === 'string' && NAME.test(n))) {
      return text(400, 'not a release this service can roll out');
    }
    await this.storage.put('asked', at);
    const asked = { box: box.name, counter: release.counter, urgent: release.urgent === true, first, digest: releaseDigest, ci: signer === 'ci', bootId: boot, turn: onlyTurn };
    return { later: () => tell(this.env.FLEET, 'fleet', '/rollout', asked) };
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
      up: (await this.storage.get('up')) ?? null,
      // since when it has run on its battery, if it last said it does
      battery: onBattery((await this.storage.get('open'))?.power),
      failure: identifiedFailure(await this.storage.get('failure'), box),
    };
  }

  // the alarm, brought forward to when power is due to be said: no report may
  // come then, and the box may be off by it
  async wake(open) {
    const o = open.power;
    const since = o && (o.well ?? (o.said === null ? o.since : undefined));
    if (since === undefined || (o.well !== undefined && o.said !== 'email')) return;
    const at = (since + seconds(this.env.POWER_GRACE, POWER_GRACE)) * 1000;
    const set = await this.storage.getAlarm();
    if (set === null || at < set) await this.storage.setAlarm(at);
  }

  // power that is due: on battery, or back on the mains
  async sayPower(box) {
    const open = (await this.storage.get('open')) ?? {};
    const o = open.power && openOf(open.power);
    const back = o?.well !== undefined;
    if (!o || (back ? o.said !== 'email' : o.said !== null)) return;
    if (now() - (back ? o.well : o.since) < seconds(this.env.POWER_GRACE, POWER_GRACE)) return;
    const email = mailed(await this.prefs(), 'power');
    if (email) {
      await send(this.env, box.owner, `${box.name} ${back ? 'is well again' : 'needs a look'}`,
        [back ? 'well again: power' : `wrong: power: ${o.detail}`]);
    }
    if (back) delete open.power;
    else open.power = { ...o, said: email ? 'email' : 'app' };
    await this.storage.put('open', open);
  }

  async alarm() {
    return this.complete(await this.serial(() => this.handleAlarm()));
  }

  async handleAlarm() {
    const box = await this.storage.get('box');
    const seen = await this.storage.get('seen');
    if (!box) return;
    try {
      await this.sayPower(box);
    } catch (error) {
      console.error(`not mailed: ${error.message}`);
    }
    const limit = seconds(this.env.SILENCE, SILENCE);
    const remind = seconds(this.env.REMIND, REMIND);
    if (!seen.silent && now() - seen.when < limit) {
      await this.watch(seen.when);
      await this.wake((await this.storage.get('open')) ?? {});
      return;
    }
    // Silence is not a failure of a release: a rollout waits on the box
    // only as long as it is weighed, which a silent box is not
    if (seen.silent && now() - seen.reminded < remind) {
      await this.storage.setAlarm((seen.reminded + remind) * 1000);
      return;
    }
    const hours = Math.round((now() - seen.when) / 3600);
    if (!seen.silent) await remember(this.storage, 'down', `${box.name} has not reported for ${Math.round((now() - seen.when) / 60)} minutes`);
    try {
      const email = mailed(await this.prefs(), 'down');
      const power = ((await this.storage.get('open')) ?? {}).power;
      if (email) {
        await send(this.env, box.owner, `${box.name} is silent${seen.silent ? ' (still)' : ''}`, [
          seen.silent
            ? `${box.name} has not reported for ${hours} hours, since ${utc(seen.when)}.`
            : `${box.name} has not reported for ${Math.round((now() - seen.when) / 60)} minutes, since ${utc(seen.when)}.`,
          ...(power && power.well === undefined ? [`It was last ${power.detail.replace('running ', '')}.`] : []),
          'It may be off or cut off. A box waiting at boot to unlock says so, when it can.',
        ]);
      }
      await this.storage.put('seen', { ...seen, silent: email ? 'email' : 'app', reminded: now() });
      await this.storage.setAlarm((now() + remind) * 1000);
    } catch (error) {
      console.error(`not mailed: ${error.message}`);
      await this.storage.setAlarm((now() + RETRY) * 1000);
    }
  }

  async status() {
    const box = await this.storage.get('box');
    const seen = await this.storage.get('seen');
    return {
      box: box?.name,
      lastReport: seen?.at || null,
      silent: Boolean(seen?.silent),
      open: Object.fromEntries(Object.entries((await this.storage.get('open')) ?? {}).map(([k, v]) => [k, openOf(v)])
        .filter(([, o]) => o.well === undefined).map(([k, o]) => [k, o.detail])),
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
    if (path === '/release') return this.released(body);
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

  // May `box` start release `counter` now? `first` is the signed release's
  // first wave. Asked without a signature: the answer says only whether this
  // box may start, and why not, and a box only ever holds itself back by it.
  // It reads no other box unless a wave is due to end, and then only the
  // boxes of that wave, at most once an ASK
  async rollout({ box, counter, urgent, first, digest, ci, bootId, turn }) {
    const list = await this.storage.get('list');
    const good = Number.isSafeInteger(counter) && counter >= 0 && Array.isArray(first) &&
      first.length <= MOST_FIRST && first.every((n) => typeof n === 'string' && NAME.test(n));
    if (!good) return text(400, 'not a question about a rollout');
    if (!list || !Object.hasOwn(list.boxes, box)) return text(403, 'not a box I know');
    // a restart into a release the box runs already: no wave holds it, a
    // pause of that release does. The box runs on as it is meanwhile, and a
    // release that is stopped is not one to find out about by booting it
    if (turn) {
      const into = (await (await tell(this.env.BOX, box, '/rollout')).json()).release?.kept ?? counter;
      if ((await this.pausedNow())[into]) {
        return text(200, JSON.stringify({ go: false, why: `release 0.${into} is paused: no restart to prove it`, after: now() + seconds(this.env.ASK, ASK) }));
      }
      return this.turn(list, box, counter, bootId, PROOF, into);
    }
    const ask = seconds(this.env.ASK, ASK);
    const wave = seconds(this.env.WAVE, WAVE);
    // no box starts a release its owners were not told of, these very bytes
    // (Fleet.released): one published behind the publisher's back waits, and
    // they can stop it. CI's releases always need it; people's once
    // announcing began
    const announced = (await this.storage.get('announced')) ?? {};
    if ((ci || Object.keys(announced).length > 0) && announced[counter] !== digest) {
      return text(200, JSON.stringify({ go: false, why: `release 0.${counter} was not announced to the owners`, after: now() + ask }));
    }
    // only ever a release the admin signed (Box.question): the newest such
    // rollout is never dropped, only ones older than the last few
    const rollouts = (await this.storage.get('rollouts')) ?? {};
    const waves = (await this.storage.get('waves')) ?? {};
    if (!Object.hasOwn(rollouts, counter)) {
      rollouts[counter] = now();
      const newest = Math.max(...Object.keys(rollouts).map(Number));
      for (const old of Object.keys(rollouts).map(Number)) {
        if (old <= newest - KEEP_ROLLOUTS) delete rollouts[old];
      }
      await this.storage.put('rollouts', rollouts);
      for (const key of ['paused', 'resumed', 'waves']) {
        const records = key === 'waves' ? waves : (await this.storage.get(key)) ?? {};
        for (const old of Object.keys(records)) {
          if (!Object.hasOwn(rollouts, old)) delete records[old];
        }
        await this.storage.put(key, records);
      }
      if (Object.hasOwn(rollouts, counter)) {
        // a failure a box saw before anyone asked about this release: once
        // a release, the only time every box is read
        const resumed = (await this.storage.get('resumed')) ?? {};
        const stopped = [];
        for (const name of Object.keys(list.boxes)) {
          const v = await this.viewOf(name);
          if (v.failure?.counter === counter && observedFailure(v.failure) &&
              (v.failure.sequence ?? 0) > acknowledged(resumed, counter, name, v.failure)) {
            stopped.push([name, v.failure.why, failureIncident(v.failure), v.failure.episode]);
          }
        }
        await this.pause(counter, stopped);
      }
    }
    if (!Object.hasOwn(rollouts, counter)) return text(409, 'that release is long superseded');
    const wait = (why, after) => text(200, JSON.stringify({ go: false, why, after }));
    const go = (why = '') => text(200, JSON.stringify({ go: true, why }));

    const paused = (await this.pausedNow())[counter];
    if (paused) {
      // what could not be mailed is tried again
      await this.stopped(counter, paused.stops ?? []);
      return wait(paused.why, now() + ask);
    }
    if (urgent) return go();
    // past half of a free daily limit, or on pace to run out (checkUsage): a
    // box goes only where what is left of the day has room for it (roomToday)
    const today = new Date(now() * 1000).toISOString().slice(0, 10);
    if ((await this.storage.get('usage-burning')) === today) {
      const last = await this.storage.get('turn');
      const held = roomToday(await this.storage.get('usage-day'), last && last.box !== box ? last.at : 0, now());
      if (held) return wait(held.why, held.after);
    }
    // a rollout that began before waves has its waves from now
    if (!Object.hasOwn(waves, counter)) {
      waves[counter] = { cohort: await wavesOf(list.boxes, first, counter), started: [rollouts[counter]], checked: {} };
      await this.storage.put('waves', waves);
    }
    const rollout = waves[counter];
    const mine = rollout.cohort[box];
    if (mine === undefined) return this.turn(list, box, counter, bootId, 'new since the rollout began: it takes the release now');
    for (let k = 1; k <= mine; k += 1) {
      if (rollout.started[k] !== undefined) continue;
      // each wave after this one takes another day at least
      const more = (mine - k) * wave;
      const before = Object.keys(rollout.cohort).filter((name) => rollout.cohort[name] === k - 1);
      const due = rollout.started[k - 1] + wave;
      if (before.length && now() < due) {
        return wait(`${WAVE_NAMES[k]} starts once ${WAVE_NAMES[k - 1]} has had a day on it`, due + more);
      }
      const checked = rollout.checked?.[k];
      if (checked && now() - checked.at < ask) return wait(checked.why, checked.at + ask + more);
      const seen = [];
      // on battery a day, a box installs nothing: the wave goes on without it
      const unplugged = [];
      for (const name of before) {
        const v = Object.hasOwn(list.boxes, name) ? await this.viewOf(name) : null;
        const reachable = Boolean(v?.known) && now() - v.when < seconds(this.env.SILENCE, SILENCE);
        const took = Math.max(v?.release?.trial ?? -1, v?.release?.kept ?? -1) >= counter;
        const on = Boolean(v?.healthy) && v.release?.booted && v.release.trial === null &&
          v.healthy.counter === v.release.kept && v.healthy.bootId === v.release.bootId && v.healthy.counter >= counter;
        const battery = v?.battery ?? null;
        if (!took && battery !== null && now() - battery >= wave) {
          unplugged.push(name);
          continue;
        }
        seen.push({ name, reachable, took, battery: battery !== null, settled: reachable && took && on && now() - v.healthy.since >= wave });
      }
      // an empty wave holds nobody back
      if (!seen.length || waveAdvances(seen, Boolean(rollout.proven))) {
        rollout.proven = Boolean(rollout.proven) || seen.some((b) => b.settled);
        rollout.started[k] = now();
        delete rollout.checked?.[k];
        await this.storage.put('waves', waves);
        if (unplugged.length) {
          try {
            await this.notify('update', `0.${counter}: ${WAVE_NAMES[k]} goes on without ${unplugged.join(', ')}`, [
              `${unplugged.join(', ')}: on battery for a day, so not on release 0.${counter}; it takes it once the mains is back.`,
              ...(rollout.proven ? [] : [`No box has yet been healthy on 0.${counter} for a day.`]),
            ]);
          } catch (error) {
            console.error(`not mailed: ${error.message}`);
          }
        }
        continue;
      }
      const weighed = seen.filter((b) => b.reachable && b.took);
      const waiting = seen.filter((b) => !b.settled).map((b) => `${b.name} (${
        b.battery && !b.took ? 'on battery' : !b.reachable ? 'silent' : !b.took ? 'not on it yet' : 'on it, not a day healthy yet'})`);
      const why = `${WAVE_NAMES[k]} waits for ${WAVE_NAMES[k - 1]}: ${weighed.filter((b) => b.settled).length} of ` +
        `${weighed.length} reachable boxes on the release healthy a day (needs 9 in 10, and one proven); waiting: ` +
        `${waiting.slice(0, 8).join(', ')}${waiting.length > 8 ? ` and ${waiting.length - 8} more` : ''}`;
      rollout.checked = { ...rollout.checked, [k]: { at: now(), why } };
      await this.storage.put('waves', waves);
      return wait(why, now() + ask + more);
    }
    return this.turn(list, box, counter, bootId);
  }

  // One box restarts at a time: a file's pieces lie on several, and two away
  // at once can leave it unreadable. The one let go has the turn until it is
  // up on the release and healthy, or has gone back. One that has not
  // restarted by TURN has lost its turn, and asks again an hour later. No box
  // holds up the others for more than a day a release, all its silences
  // together: then it is passed over and the owners are told. Its first turn
  // has a day of its own, so what it held up before does not let another go
  // while it restarts; one passed over after that restarts beside the others,
  // or it could hold them up for ever by asking again.
  // Fleet.fetch takes one question at a time, so two never go on one answer
  async turn(list, box, counter, bootId, why = '', into = counter) {
    const day = seconds(this.env.WAVE, WAVE);
    const view = async (name) => (await tell(this.env.BOX, name, '/rollout')).json();
    const wait = (reason, after = now() + TURN_ASK) => text(200, JSON.stringify({ go: false, why: `${reason}: one box restarts at a time`, after }));
    const kept = await this.storage.get('delays');
    const delays = kept && kept.counter >= counter ? kept : { counter, held: {}, turns: [], told: [] };
    const say = async (what, name, line) => {
      if (delays.told.includes(`${what} ${name}`)) return;
      try {
        await this.notify('update', `${name} ${what}`, [line]);
        delays.told.push(`${what} ${name}`);
      } catch (error) {
        console.error(`not mailed: ${error.message}`);
      }
    };
    // only what changed is written
    let written = JSON.stringify(kept);
    const save = async () => {
      if (JSON.stringify(delays) === written) return;
      written = JSON.stringify(delays);
      await this.storage.put('delays', delays);
    };
    // whether `name`, away since `from`, holds the others up still. What it
    // held them up is added up, `upto` when it was last counted: the time it
    // was back in between is not
    const holds = async (name, from) => {
      const before = delays.held[name] ?? { total: 0, upto: 0 };
      const total = before.total + now() - Math.max(from, before.upto);
      // no write for every question
      if (before.upto <= from || now() - before.upto >= TURN_ASK) delays.held[name] = { total, upto: now() };
      const over = total >= day;
      if (over) await say('is passed over', name, `${name} held up the restarts of the other boxes for a day: they go on without it.`);
      await save();
      return !over;
    };
    const boot = async () => bootId ?? (await view(box)).release?.bootId;
    const held = await this.storage.get('turn');
    let at = now();
    if (held && Object.hasOwn(list.boxes, held.box)) {
      const mine = held.box === box;
      const v = await view(held.box);
      const same = mine ? held.boot === await boot() : v.release?.bootId === held.boot;
      const lost = same && (mine ? now() : v.when) - held.at >= TURN;
      // of a turn long over, neither says anything of the box today
      const recent = now() - held.at < day;
      if (lost && recent) {
        await say('did not restart in its turn', held.box, `${held.box} was let go for its restart into 0.${held.counter} and did not restart. The other boxes go first.`);
        await save();
      }
      if (mine && same) {
        if (now() - held.at < TURN / 2) at = held.at;
        else if (now() - held.at < TURN + ASK) return wait('it did not restart in its turn', held.at + TURN + ASK);
      } else if (!mine && !lost) {
        // once up, its turn is over for good, whatever fails on it later
        const up = (v.up?.bootId !== held.boot && v.up?.at > held.at && v.up.counter >= held.counter) ||
          (!same && v.when > held.at && v.release?.trial === null && v.release.booted && v.release.failed >= held.counter);
        const counted = (delays.held[held.box]?.upto ?? 0) > held.at;
        if (!up && (recent || counted) && await holds(held.box, held.at)) return wait(`${held.box} is restarting`);
      }
    }
    for (const name of Object.keys(list.boxes)) {
      if (name === box) continue;
      const v = await this.viewOf(name);
      const quiet = now() - v.when;
      if (v.known && v.release && quiet >= seconds(this.env.SILENCE, SILENCE) && quiet < day && await holds(name, v.when)) return wait(`${name} does not answer`);
    }
    if (!delays.turns.includes(box)) {
      delays.turns.push(box);
      delete delays.held[box];
      delays.told = delays.told.filter((t) => t !== `is passed over ${box}`);
    }
    await save();
    await this.storage.put('turn', { box, at, boot: await boot(), counter: into });
    return text(200, JSON.stringify({ go: true, why: why === PROOF ? '' : why }));
  }

  // Pauses still in force: one recorded only for silence, before silence
  // stopped counting, is dropped
  async pausedNow() {
    const paused = (await this.storage.get('paused')) ?? {};
    const old = Object.keys(paused).filter((counter) => silenceOnly(paused[counter]));
    for (const counter of old) delete paused[counter];
    if (old.length) await this.storage.put('paused', paused);
    return paused;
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
    // mailed before it is kept: an account out of rows written (2026-12-09)
    // must still be told
    if (mailed(prefsOf(this.env, await this.storage.get('prefs')), kind)) {
      for (const owner of Object.keys(JSON.parse(this.env.OWNERS))) await send(this.env, owner, subject, lines);
    }
    await remember(this.storage, kind, `${subject}: ${lines[0] ?? ''}`);
  }

  // a release just published (commonty release, the release train): the
  // owners are told once for each, before any box's window, and boxes start
  // only releases announced here, these very bytes (Fleet.rollout). One signed
  // by a person's release key is announced on its signature; one signed by
  // CI's key only with the release train's own GitHub token
  // (docs/design/repository-ci.md)
  async released({ release, signature, oidc }) {
    if (typeof release !== 'string' || release.length > 1_000_000) return text(400, 'not a release');
    const signer = await releaseSigner(this.env, release, String(signature));
    if (!signer) return text(403, 'not a signed release');
    let r;
    try {
      r = JSON.parse(release);
    } catch {
      return text(400, 'not a release');
    }
    if (!Number.isSafeInteger(r.counter) || r.counter < 0) return text(400, 'not a release');
    if (signer === 'ci') {
      const why = await trainToken(this.env, oidc, r.rev);
      if (why) return text(403, `CI's release needs the release train's token: ${why}`);
    }
    const digest = await sha256(release);
    const announced = (await this.storage.get('announced')) ?? {};
    if (announced[r.counter] === digest) return text(200, 'already told');
    if (announced[r.counter] !== undefined) return text(409, `another release 0.${r.counter} was announced`);
    const last = await this.lastAnnounced(announced);
    if (last === null && signer === 'ci') return text(409, 'the first release announced is a person\'s: nothing to count CI\'s from');
    if (last !== null && r.counter <= last) return text(409, 'older than the last release announced');
    if (last !== null && r.counter > last + AHEAD) return text(409, 'too far past the last release announced');
    const boxes = Object.keys(r.boxes ?? {}).filter((n) => NAME.test(n));
    const lines = [
      `Release 0.${r.counter} is published, built from ${plain(r.rev).slice(0, 40)}.`,
      `Signed with: ${signerOf(this.env, String(signature))}.`,
      `Boxes: ${boxes.join(', ') || 'none'}${r.urgent === true ? ', every one at once (urgent)' : ', in waves, each in its 3-5 am window'}.`,
      r.rollback ? `It rolls back to 0.${Number(r.rollback.target)}.` : 'Not meant? Publish a newer release with the spare key before the window.',
    ];
    await this.notify('update', `release 0.${r.counter} goes out tonight`, lines);
    announced[r.counter] = digest;
    for (const old of Object.keys(announced).map(Number)) {
      if (old <= r.counter - KEEP_ANNOUNCED) delete announced[old];
    }
    await this.storage.put('announced', announced);
    return text(200, 'told');
  }

  // The newest release counted from: the newest announced; before any, the
  // counter kept before announcements were kept by digest ('released'), else
  // the newest release a box asked about. An empty map never takes any number
  async lastAnnounced(announced) {
    const counters = Object.keys(announced).map(Number);
    if (counters.length) return Math.max(...counters);
    const legacy = await this.storage.get('released');
    const asked = Object.keys((await this.storage.get('rollouts')) ?? {}).map(Number);
    const known = [...(Number.isSafeInteger(legacy) ? [legacy] : []), ...asked];
    return known.length ? Math.max(...known) : null;
  }

  // past half of a free limit: said once a day for each, to every owner
  async usage({ date, over, totals }) {
    // a day being burned holds back the rollouts it has no room for (rollout),
    // by the newest reading, until it is over
    const burning = (await this.storage.get('usage-burning')) === date;
    if (!over.length && !burning) return text(200);
    if (!burning) await this.storage.put('usage-burning', date);
    await this.storage.put('usage-day', { date, at: now(), totals });
    const told = (await this.storage.get('usage-told')) ?? { date: '', limits: [] };
    const already = told.date === date ? told.limits : [];
    const limit = (k) => k.replace(/:pace$/, '');
    const fresh = over.filter(([k]) => (Object.hasOwn(FREE, limit(k)) || k === 'quiet') && !already.includes(k));
    if (!fresh.length) return text(200);
    const quiet = over.find(([k]) => k === 'quiet');
    const lines = [
      `Cloudflare's free plan, ${date} (UTC) so far:`,
      ...over.filter(([k]) => k !== 'quiet').map(([k, share, pace]) => `${LIMIT_NAMES[limit(k)] ?? k}: ${Math.round(totals[limit(k)])} of ${FREE[limit(k)]} (${Math.round(share * 100)}%)${pace ? `, on pace for ${Math.round(pace * 100)}% by midnight` : ''}`),
      ...(quiet ? [`Quiet mode until ${new Date(quiet[2] * 1000).toISOString().slice(0, 16).replace('T', ' ')} UTC: boxes and apps use the Cloudflare relay for urgent traffic only and stretch their rounds; the controller is slow. Unlock keeps the rest of the day.`] : []),
      'At 100% that part of Commonty stops until midnight UTC. What costs what: docs/internal/cloudflare-budget.md.',
    ];
    const half = fresh.filter(([k]) => k !== 'quiet' && !k.endsWith(':pace')).map(([k]) => LIMIT_NAMES[k] ?? k);
    const pace = fresh.filter(([k]) => k.endsWith(':pace')).map(([k]) => LIMIT_NAMES[limit(k)] ?? k);
    const subject = [fresh.some(([k]) => k === 'quiet') ? 'quiet mode on' : '', half.length ? `past half: ${half.join(', ')}` : '', pace.length ? `on pace to run out today: ${pace.join(', ')}` : ''].filter(Boolean).join('; ');
    await this.notify('budget', `Cloudflare usage ${subject}`, lines);
    await this.storage.put('usage-told', { date, limits: [...already, ...fresh.map(([k]) => k)] });
    return text(200);
  }

  async observed({ box, failure }) {
    const list = await this.storage.get('list');
    const rollouts = (await this.storage.get('rollouts')) ?? {};
    const resumed = (await this.storage.get('resumed')) ?? {};
    let settled = true;
    if (list?.boxes?.[box] && observedFailure(failure) && Object.hasOwn(rollouts, failure.counter) &&
        (failure.sequence ?? 0) > acknowledged(resumed, failure.counter, box, failure)) {
      settled = await this.pause(failure.counter, [[box, failure.why, failureIncident(failure), failure.episode]]);
    }
    return text(200, JSON.stringify({ settled }));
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

  // Whether every stop has been mailed
  async pause(counter, stopped) {
    if (!stopped.length) return true;
    const paused = await this.pausedNow();
    const record = paused[counter] ?? { at: now(), why: '', stops: [] };
    const stops = record.stops ?? [];
    for (const stop of stopped) {
      if (!stops.some(([name, , incident]) => name === stop[0] && incident === stop[2])) stops.push(stop);
    }
    paused[counter] = {
      ...record, stops: stops.slice(-16),
      why: record.why || stopped.map(([name, why]) => `stopped at ${name}: it ${why}; entire rollout paused`).join('; '),
    };
    await this.storage.put('paused', paused);
    // Persist the stop before sending email. A mail outage cannot authorize
    // more boxes, and the next report/question retries the notification.
    return this.stopped(counter, stopped);
  }

  // Each failure event is mailed once after success. A new sequence or
  // enrollment is a new incident; retries of the same event stay deduplicated.
  async stopped(counter, stopped) {
    if (!stopped.length) return true;
    const told = (await this.storage.get('stopped')) ?? [];
    let all = true;
    for (const [name, why, incident, episode] of stopped) {
      // one mail an episode: a box's check that comes and goes is one
      const key = JSON.stringify(episode === undefined ? [counter, name, incident]
        : [counter, name, JSON.parse(incident)[1], why, episode]);
      if (told.includes(key)) continue;
      try {
        await this.notify('update', `the rollout of 0.${counter} stopped at ${name}`, [
          `${name} ${why}: the entire rollout is paused.`,
          'Healthy updated boxes stay on this release. An admin must explicitly resume or publish a signed rollback.',
        ]);
        told.push(key);
      } catch (error) {
        all = false;
        console.error(`not mailed: ${error.message}`);
      }
    }
    await this.storage.put('stopped', told.slice(-64));
    return all;
  }

  async statuses() {
    const list = await this.storage.get('list');
    // the newest rollout: which wave each box is in, and whether it started
    const waves = (await this.storage.get('waves')) ?? {};
    const newest = Math.max(-1, ...Object.keys(waves).map(Number));
    const rollout = waves[newest];
    const paused = Boolean((await this.pausedNow())[newest]);
    const out = [];
    for (const name of Object.keys(list?.boxes ?? {}).sort()) {
      const status = await (await tell(this.env.BOX, name, '/status')).json();
      const wave = rollout?.cohort[name] ?? null;
      const started = wave !== null && rollout.started[wave] !== undefined;
      out.push({ ...status, owner: list.boxes[name].owner, ...(rollout ? { rollout: { counter: newest, wave, started, paused } } : {}) });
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
      const paused = await this.pausedNow();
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
      // a stop after an admin resumed is told again, whatever came before
      const told = (await this.storage.get('stopped')) ?? [];
      await this.storage.put('stopped', told.filter((key) => JSON.parse(key)[0] !== order.counter));
      return text(200, 'rollout resumed');
    }
    if (order.action !== 'weekly') return text(400, 'no such action');
    await this.weekly();
    return text(200);
  }
}

// ---- Cloudflare usage (docs/internal/cloudflare-budget.md)
//
// Every 15 minutes (a cron trigger; hourly until 2026-12-20, when an hour
// was all a flood needed) the account's usage so far today is read from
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
// The brake (David, 2026-12-10): past this share of any daily limit the
// controller goes slow until midnight UTC (core/control/worker glue.rs):
// one KV key in its routes namespace (binding CONTROL), which its five-minute
// watchdog reads; the value is when slow mode ends, UTC seconds
export const USAGE_BRAKE = 0.7;
export const SLOW_KEY = 'slow';
// The fleet's quiet mode (2026-12-20: the relay alone ran the day's Durable
// Object requests out in an hour): past this share of the day's Worker or
// Durable Object requests, the requests every Worker shares, the brake goes
// on sooner, and the same KV namespace says `quiet` until midnight UTC. The
// storage Worker reads it (bound as CONTROL too) and says it on its answers;
// boxes and apps then send the relay urgent frames only, at the quiet caps,
// and stretch their rounds (core/storage/net/src/relay_budget.rs). What is
// left of the day, 40%, is the unlock Worker's reserve, which nothing else
// may spend: boxes rebooting must always reach it
// (docs/internal/cloudflare-budget.md, The fleet's guard).
export const USAGE_QUIET = 0.6;
export const QUIET_KEY = 'quiet';
export const QUIET_LIMITS = ['workerRequests', 'objectRequests'];
const brakeAt = (k) => (QUIET_LIMITS.includes(k) ? USAGE_QUIET : USAGE_BRAKE);
// the limits past the brake
export const overBrake = (totals) => Object.entries(FREE).filter(([k, limit]) => (totals[k] ?? 0) / limit >= brakeAt(k)).map(([k]) => k);
// sets the brake and quiet mode until the next midnight UTC, once: a KV
// write each a day at most
export async function brake(env, totals, at = new Date()) {
  const over = overBrake(totals);
  if (!over.length || !env.CONTROL) return null;
  const until = String(Math.floor(at.getTime() / 86_400_000 + 1) * 86_400);
  let fresh = false;
  for (const key of [SLOW_KEY, QUIET_KEY]) {
    if ((await env.CONTROL.get(key)) !== until) {
      await env.CONTROL.put(key, until, { expirationTtl: 2 * 86_400 });
      fresh = true;
    }
  }
  if (fresh) console.log(`brake: slow and quiet until ${until} (${over.join(', ')} past ${over.map((k) => brakeAt(k) * 100).join('/')}%)`);
  return { until: Number(until), over };
}
// One box's update, three times what one took of each limit on 2026-12-25
// (its download, restart, reports and the other boxes' checks of it)
export const UPDATE_COST = {
  workerRequests: 1_000,
  objectRequests: 1_000,
  objectDuration: 10,
  rowsRead: 5_000,
  rowsWritten: 300,
  kvReads: 100,
  kvWrites: 10,
};
// a reading older than this says nothing of the day: two were missed
const USAGE_FRESH = 40 * 60;
// a box's own use shows in a reading this long after it was let go
const USAGE_SHOWS = 15 * 60;
// Why no box may start a release now on a day being burned, or null. What
// the day would take by midnight UTC at its pace so far, with one more
// update, stays under quiet mode and the brake for every limit; and each box
// waits for a reading that shows what the one before it (let go at `last`)
// took, so a release that burns the day stops at its first box. Without a
// fresh reading the rollout waits for tomorrow
export function roomToday(day, last, at) {
  const midnight = Math.floor(at / 86_400 + 1) * 86_400;
  const tomorrow = (why) => ({ why: `Cloudflare's free day is being burned${why}: the rollout waits for tomorrow`, after: midnight });
  if (!day || day.date !== new Date(at * 1000).toISOString().slice(0, 10) || at - day.at > USAGE_FRESH || day.at > at ||
      !Object.keys(FREE).every((k) => Number.isFinite(day.totals?.[k]))) return tomorrow(' and its use cannot be read');
  const gone = (day.at % 86_400) / 86_400;
  const full = Object.entries(FREE).filter(([k, limit]) => !(day.totals[k] / gone + UPDATE_COST[k] < brakeAt(k) * limit));
  if (full.length) return tomorrow(` (${full.map(([k]) => LIMIT_NAMES[k]).join(', ')})`);
  if (day.at < last + USAGE_SHOWS) {
    return { why: "Cloudflare's free day is past half: the next box waits for what the last one's update took of it", after: Math.max(last + USAGE_SHOWS, at) + USAGE_SHOWS };
  }
  return null;
}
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

// the limits past USAGE_WARN, each with its share; and with the time of day
// `at`, those on pace to run out before midnight UTC though not yet past
// half (from two hours in), keyed "<limit>:pace". On 2026-12-09 rows written
// were on pace for 150% by 03:00 and out at 13:00: half alone said it at
// 07:00, six hours before.
export const PACE_FROM = 2 / 24;
export function overHalf(totals, at) {
  const day = at ? (at.getTime() % 86_400_000) / 86_400_000 : 0;
  const out = [];
  for (const [k, limit] of Object.entries(FREE)) {
    const share = (totals[k] ?? 0) / limit;
    if (share >= USAGE_WARN) out.push([k, share]);
    else if (day >= PACE_FROM && share / day >= 1) out.push([`${k}:pace`, share, share / day]);
  }
  return out;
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
  // the brake first: it must not wait on the Fleet object, which may be out
  // of rows written itself
  const braked = await brake(env, totals, at);
  const over = overHalf(totals, at);
  // quiet mode is told to the owners once a day, with the limits past it
  if (braked) over.push(['quiet', Math.max(...braked.over.map((k) => totals[k] / FREE[k])), braked.until, braked.over]);
  // every reading: one with nothing past its limit tells a rollout held
  // earlier in the day that there is room again
  const told = await tell(env.FLEET, 'fleet', '/usage', { date, over, totals });
  if (!told.ok) throw new Error(`usage warning not sent: ${told.status} ${(await told.text()).slice(0, 200)}`);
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
      if (path === '/v1/release') return await tell(env.FLEET, 'fleet', '/release', body);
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
