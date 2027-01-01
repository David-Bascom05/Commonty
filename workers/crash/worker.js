// The crash reports service (docs/design/app.md, Crash reports). The app
// sends a report only when the person turned crash reports on and said Send
// (or Always send): no account, key or device name comes with it.
//
// It never reads, keeps or logs where a report came from: no connection
// header (CF-Connecting-IP, X-Forwarded-For, X-Real-IP), no request.cf, no
// console line, and the deploy turns the Worker's Cloudflare logs off. Only
// the body is read, checked to the shape the app writes (app/core/src/crash.rs
// `check`), and kept with the day it came. The same report the same day is
// counted, not kept twice. Every report is deleted before it is 90 days old,
// and at most MOST_A_DAY are taken a day.
//
// Only admins read them: a message signed with one of the fleet's admin SSH
// keys (`commonty crash list`), as the alerts service's orders are.
//
// Bindings: REPORTS (Durable Object), ADMIN_KEYS (SSH public keys, one a
// line). Storage, in the one object: r:<day>:<sha-256 of the report> ->
// { report, count }, and n:<day> -> how many were taken that day.
import { signedByAdmin } from '../unlock/worker.js';

const PURPOSE = 'commonty-crash';
const SKEW = 600;
const DAY = 24 * 60 * 60 * 1000;
// a report's day and the 88 after it: gone at the first midnight after, so
// none is kept 90 days
export const KEEP_DAYS = 89;
export const MOST_A_DAY = 1000;
// the most one list answers with, read a page at a time: the object never
// holds every report at once, however many are kept
export const MOST_LISTED = 2000;
const PAGE = 256;
export const MOST_BYTES = 16 * 1024;
const MOST_MESSAGE = 500;
const MOST_FRAMES = 64;
const PLATFORMS = ['linux', 'windows', 'macos', 'android', 'ios'];
const ARCHES = ['x86_64', 'aarch64', 'x86', 'arm'];
const KINDS = ['panic', 'crash', 'java'];
const FIELDS = ['v', 'app', 'commit', 'platform', 'arch', 'os', 'kind', 'message', 'at', 'frames'];

const text = (status, body = '') => new Response(body, { status });
const day = (ms) => new Date(ms).toISOString().slice(0, 10);
const daysBefore = (ms, n) => day(ms - n * DAY);

// what a scrubbed message can hold: never a path, an address or a link
const messageOk = (m) => !/[/\\@"]/.test(m) && !m.includes('://') && !/[\u0000-\u001f\u007f-\u009f]/.test(m);
const frameOk = (f) => /^\+0x[0-9a-f]{1,12}$/.test(f) || /^org\.commonty\.[A-Za-z0-9_$.<>]{1,187}:[0-9]{1,6}$/.test(f);
const osOk = (o) => /^[A-Za-z0-9 ._()+-]{1,80}$/.test(o) && o === o.trim() && !o.includes('  ');

// The report the app writes, and nothing else (crash.rs `check`)
export function check(r) {
  if (!r || typeof r !== 'object' || Array.isArray(r)) return false;
  const keys = Object.keys(r);
  if (keys.length !== FIELDS.length || !FIELDS.every((f) => keys.includes(f))) return false;
  const str = (v) => typeof v === 'string';
  if (r.v !== 1) return false;
  if (!str(r.app) || !/^[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}$/.test(r.app)) return false;
  if (!str(r.commit) || !/^([0-9a-f]{7,40}|unknown)$/.test(r.commit)) return false;
  if (!PLATFORMS.includes(r.platform) || !ARCHES.includes(r.arch) || !KINDS.includes(r.kind)) return false;
  if (!str(r.os) || !osOk(r.os)) return false;
  if (!str(r.message) || [...r.message].length > MOST_MESSAGE || !messageOk(r.message)) return false;
  if (!str(r.at)) return false;
  if (r.at !== '') {
    const m = /^([A-Za-z0-9_.+-][A-Za-z0-9_./+-]{0,199}):[0-9]{1,6}(:[0-9]{1,6})?$/.exec(r.at);
    if (!m || m[1].split('/').some((p) => p === '' || p === '..')) return false;
  }
  if (!Array.isArray(r.frames) || r.frames.length > MOST_FRAMES || !r.frames.every((f) => str(f) && frameOk(f))) return false;
  return true;
}

async function sha256(s) {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(s)));
  return [...d].map((b) => b.toString(16).padStart(2, '0')).join('');
}

// The body, at most MOST_BYTES, whatever the request says its length is
async function body(request) {
  if (!request.body) return '';
  const reader = request.body.getReader();
  const parts = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > MOST_BYTES) {
      await reader.cancel();
      return null;
    }
    parts.push(value);
  }
  const all = new Uint8Array(size);
  let at = 0;
  for (const p of parts) {
    all.set(p, at);
    at += p.length;
  }
  return new TextDecoder('utf-8', { fatal: true }).decode(all);
}

export class Reports {
  constructor(state, env) {
    this.storage = state.storage;
    this.env = env;
  }

  async fetch(request) {
    const url = new URL(request.url);
    const order = await request.json();
    if (url.pathname === '/take') return this.take(order);
    if (url.pathname === '/list') return Response.json(await this.list(order));
    return text(404);
  }

  async take({ report }) {
    const now = Date.now();
    const today = day(now);
    const taken = (await this.storage.get(`n:${today}`)) ?? 0;
    if (taken >= MOST_A_DAY) return text(429, 'enough reports today');
    const canonical = JSON.stringify(Object.fromEntries(FIELDS.map((f) => [f, report[f]])));
    const key = `r:${today}:${await sha256(canonical)}`;
    const kept = await this.storage.get(key);
    await this.storage.put({ [`n:${today}`]: taken + 1, [key]: { report: canonical, count: (kept?.count ?? 0) + 1 } });
    await this.soon(now);
    return text(200, 'ok');
  }

  // oldest day first; one day's alone when `day` is given
  async list({ day: only } = {}) {
    await this.purge(Date.now());
    const out = [];
    const prefix = only ? `r:${only}:` : 'r:';
    let after;
    while (out.length < MOST_LISTED) {
      const page = await this.storage.list({ prefix, limit: PAGE, ...(after ? { startAfter: after } : {}) });
      for (const [key, value] of page) {
        if (out.length >= MOST_LISTED) break;
        out.push({ day: key.slice(2, 12), count: value.count, report: JSON.parse(value.report) });
        after = key;
      }
      if (page.size < PAGE) break;
    }
    return out;
  }

  // every day just after midnight (UTC): what reached KEEP_DAYS goes
  async soon(now) {
    if ((await this.storage.getAlarm()) === null) {
      await this.storage.setAlarm(Math.floor(now / DAY) * DAY + DAY + 30 * 1000);
    }
  }

  async purge(now) {
    const oldest = daysBefore(now, KEEP_DAYS - 1);
    let gone = 0;
    // the keys are by day: only those before the oldest kept are read, a page at a time
    for (const kind of ['r:', 'n:']) {
      for (;;) {
        const keys = [...(await this.storage.list({ prefix: kind, end: `${kind}${oldest}`, limit: 128 })).keys()];
        if (!keys.length) break;
        await this.storage.delete(keys);
        gone += keys.length;
      }
    }
    return gone;
  }

  async alarm() {
    const now = Date.now();
    await this.purge(now);
    if ((await this.storage.list({ limit: 1 })).size > 0) {
      await this.storage.setAlarm(Math.floor(now / DAY) * DAY + DAY + 30 * 1000);
    }
  }
}

const object = (env) => env.REPORTS.get(env.REPORTS.idFromName('reports'));

async function report(request, env) {
  const raw = await body(request).catch(() => null);
  if (raw === null) return text(413, 'too big, or not text');
  let r;
  try {
    r = JSON.parse(raw);
  } catch {
    return text(400, 'not a report');
  }
  if (!check(r)) return text(400, 'not a report');
  return object(env).fetch('https://reports/take', { method: 'POST', body: JSON.stringify({ report: r }) });
}

async function admin(request, env) {
  const raw = await body(request).catch(() => null);
  let order;
  try {
    order = JSON.parse(raw ?? '');
  } catch {
    return text(400, 'not an order');
  }
  const { message, signature } = order ?? {};
  if (typeof message !== 'string' || !(await signedByAdmin(env.ADMIN_KEYS ?? '', message, String(signature), PURPOSE))) {
    return text(403, 'not signed by an admin key');
  }
  let said;
  try {
    said = JSON.parse(message);
  } catch {
    return text(400, 'not an order');
  }
  const at = said?.at;
  if (!Number.isInteger(at) || Math.abs(Date.now() / 1000 - at) > SKEW) return text(403, 'stale: check the clock, and sign again');
  if (said.action !== 'list') return text(400, 'no such action');
  if (said.day !== undefined && !(typeof said.day === 'string' && /^[0-9]{4}-[0-9]{2}-[0-9]{2}$/.test(said.day))) return text(400, 'not a day');
  return object(env).fetch('https://reports/list', { method: 'POST', body: JSON.stringify(said.day ? { day: said.day } : {}) });
}

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    if (request.method !== 'POST') return text(405);
    if (pathname === '/report') return report(request, env);
    if (pathname === '/api/admin') return admin(request, env);
    return text(404);
  },
};
