// status.commonty.org (docs/design/uptime.md). Every 5 minutes it takes each
// service's beat over its service binding (nobody else can answer there),
// keeps what each stretch of time counted as, and answers the public
// `/status.json`. The page itself is static files. It reads nothing of who asks.
//
// Bindings: STATUS (Durable Object), USERS, MAIL_SERVICE, STORAGE, ALERTS,
// CONTROLLER, SITE (service bindings), ASSETS, MAIL (send_email, optional),
// FROM, TO, ADMIN_KEYS, PROBES (JSON: place to Ed25519 public key, raw
// base64), USERS_KEY (the users Worker's names key).
import { signedByAdmin } from '../unlock/worker.js';
import { KEPT } from './beat.js';
import { empty, outside, outsideChecks, partViews, publicView, SOURCES, tick, words } from './core.js';
import { adminDevice } from './admin.js';
import { ORDER, SERVICES } from './types.js';

export const PURPOSE = 'commonty-status';
const SKEW = 600;
const encoder = new TextEncoder();
const now = () => Math.floor(Date.now() / 1000);
const text = (status, body = '') => new Response(body, { status });
const json = (body, headers = {}) => new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json', ...headers } });
const fresh = (at) => Number.isInteger(at) && Math.abs(now() - at) <= SKEW;

// where each source publishes, over its binding
export const ASK = {
  users: ['USERS', 'https://users/v1/status'],
  mail: ['MAIL_SERVICE', 'https://mail/status'],
  storage: ['STORAGE', 'https://storage/status'],
  boxes: ['ALERTS', 'https://alerts/status'],
  controller: ['CONTROLLER', 'https://controller/v2/status'],
  site: ['SITE', 'https://site/status'],
};

// each source asked once, again once if it did not answer; one that does not
// is silent, which counts against its services
export async function ask(env) {
  const one = async ([source, [binding, url]]) => {
    for (let i = 0; i < 2; i += 1) {
      try {
        const answer = await env[binding].fetch(new Request(url, { signal: AbortSignal.timeout(8000) }));
        if (answer.status === 200) return [source, await answer.json()];
      } catch { /* silent */ }
    }
    return null;
  };
  return Object.fromEntries((await Promise.all(Object.entries(ASK).map(one))).filter(Boolean));
}

const unbase64 = (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));

async function signedByProbe(key, message, signature) {
  try {
    const k = await crypto.subtle.importKey('raw', unbase64(key), 'Ed25519', false, ['verify']);
    return await crypto.subtle.verify('Ed25519', k, unbase64(signature), encoder.encode(message));
  } catch {
    return false;
  }
}

export class Status {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
    this.pending = Promise.resolve();
    this.view = null;
  }

  serial(operation) {
    const run = this.pending.then(operation);
    this.pending = run.catch(() => {});
    return run;
  }

  async load() {
    const [state, incidents, errors, notices] = await Promise.all(['state', 'incidents', 'errors', 'notices'].map((k) => this.storage.get(k)));
    return { state: state ?? empty(), incidents: incidents ?? [], errors: errors ?? [], notices: notices ?? [] };
  }

  // written only where something changed
  async save(before, after) {
    this.view = null;
    for (const key of ['state', 'incidents', 'errors', 'notices']) {
      if (before[key] !== JSON.stringify(after[key])) await this.storage.put(key, after[key]);
    }
  }

  async change(operation) {
    return this.serial(async () => {
      const kept = await this.load();
      const before = Object.fromEntries(Object.entries(kept).map(([k, v]) => [k, JSON.stringify(v)]));
      const result = await operation(kept);
      await this.save(before, kept);
      return result;
    });
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/status.json') return json(await this.public(), { 'cache-control': `public, max-age=${KEPT}` });
    if (path === '/tick') return this.tick();
    const body = await request.json();
    if (path === '/api/check') return this.check(body);
    if (path === '/api/words') return this.words(body);
    if (path === '/api/errors') return this.errors(body);
    return text(404, 'not here');
  }

  async public() {
    if (!this.view || now() - this.view.at >= KEPT) {
      const kept = await this.load();
      this.view = publicView(kept.state, kept, now());
    }
    return this.view;
  }

  async tick() {
    const answers = await ask(this.env);
    const unknown = await this.change((kept) => tick(kept.state, answers, kept, now())
      .filter((e) => e.error.kind === 'unknown'));
    await this.raise(unknown);
    return text(200);
  }

  // an error no service has a kind for: the admins are told, once a day each
  async raise(rows) {
    if (!rows.length || !this.env.MAIL) return;
    const day = Math.floor(now() / 86400);
    const told = (await this.storage.get('told')) ?? {};
    for (const { service, source } of rows) {
      const key = `${service}|${source}`;
      if (told[key] === day) continue;
      try {
        await this.env.MAIL.send({
          from: this.env.FROM,
          to: this.env.TO,
          subject: `Commonty: ${SERVICES[service].name} met an error with no kind`,
          text: `${source} broadcast an unknown error for ${service}. Give it a kind in core/status.\n`,
        });
        told[key] = day;
      } catch (error) {
        console.error(`not mailed: ${error.message}`);
      }
    }
    await this.storage.put('told', told);
  }

  // an outside check's report, signed with its place's key
  async check({ probe, at, report, sig }) {
    let keys = {};
    try {
      keys = JSON.parse(this.env.PROBES ?? '{}');
    } catch { /* none */ }
    if (typeof probe !== 'string' || !Object.hasOwn(keys, probe) || typeof report !== 'string') return text(403, 'not a place I know');
    if (!(await signedByProbe(keys[probe], `commonty status check v1\0${probe}\0${at}\0${report}`, sig))) return text(403, 'not signed by that place');
    let list;
    try {
      list = outsideChecks(JSON.parse(report));
    } catch {
      list = null;
    }
    if (!list) return text(400, 'not a report');
    return this.change(async (kept) => {
      const last = (await this.storage.get(`at:${probe}`)) ?? 0;
      if (!fresh(at) || at <= last) return text(403, 'stale');
      await this.storage.put(`at:${probe}`, at);
      outside(kept.state, probe, list, now());
      return text(200);
    });
  }

  // an admin's signed order: words on an incident, a notice of planned work,
  // or an incident opened or closed by hand. Nothing here raises a state
  async words({ message, signature }) {
    if (typeof message !== 'string' || !(await signedByAdmin(this.env.ADMIN_KEYS ?? '', message, String(signature), PURPOSE))) {
      return text(403, 'not signed by an admin key');
    }
    const order = JSON.parse(message);
    if (!fresh(order.at)) return text(403, 'stale: check the clock, and sign again');
    return this.change(async (kept) => {
      if (order.at <= ((await this.storage.get('ordered')) ?? 0)) return text(403, 'an order as new or newer was taken');
      const said = words(order.words ?? '');
      if (said === null) return text(400, 'words: at most 400, and no address');
      const { action } = order;
      if (action === 'words' || action === 'close') {
        const incident = kept.incidents.find((i) => i.id === order.id);
        if (!incident || (action === 'close' && !incident.manual)) return text(404, 'no such incident');
        if (action === 'close') incident.end ??= now();
        if (said) incident.words = said;
      } else if (action === 'open') {
        const { service, state, affected } = order;
        const ops = SERVICES[service]?.ops;
        if (!ops || !['slow', 'down'].includes(state) || !Array.isArray(affected) || !affected.length ||
            !affected.every((op) => Object.hasOwn(ops, op))) return text(400, 'a service, slow or down, and its operations');
        const id = kept.incidents.reduce((n, i) => Math.max(n, i.id), 0) + 1;
        kept.incidents.push({ id, service, state, affected, start: now(), end: null, words: said, manual: true });
      } else if (action === 'planned') {
        const { from, to } = order;
        if (!Number.isInteger(from) || !Number.isInteger(to) || to <= from || !said) return text(400, 'from, to and words');
        kept.notices = [...kept.notices.filter((n) => n.to > now()), { from, to, words: said }].slice(-10);
      } else {
        return text(400, 'not an order');
      }
      await this.storage.put('ordered', order.at);
      return text(200);
    });
  }

  // for an admin's device: each error with its times
  async errors(body) {
    if (!(await adminDevice(this.env, this.storage, 'status', body))) return text(403, 'not an admin\'s device');
    const kept = await this.load();
    return json({ errors: kept.errors, parts: partViews(kept.state, kept, now()), at: now() });
  }
}

const stub = (env) => env.STATUS.get(env.STATUS.idFromName('status'));
// the public answer as this instance last had it
let kept = null;

export default {
  async scheduled(_event, env, ctx) {
    ctx.waitUntil(stub(env).fetch('https://status/tick', { method: 'POST' }));
  },

  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    if (request.method === 'GET' && path === '/status.json') {
      if (!kept || now() - kept.at >= KEPT) {
        const answer = await stub(env).fetch('https://status/status.json');
        kept = { at: now(), body: await answer.text() };
      }
      // anyone may read it, the plain copy and the app among them
      return new Response(kept.body, {
        headers: { 'content-type': 'application/json', 'cache-control': `public, max-age=${KEPT}`, 'access-control-allow-origin': '*' },
      });
    }
    if (request.method === 'POST' && ['/api/check', '/api/words', '/api/errors'].includes(path)) {
      if (Number(request.headers.get('content-length') ?? 0) > 16384) return text(413, 'too long');
      const body = await request.text();
      try {
        JSON.parse(body);
      } catch {
        return text(400, 'not json');
      }
      return stub(env).fetch(`https://status${path}`, { method: 'POST', body });
    }
    return env.ASSETS ? env.ASSETS.fetch(request) : text(404, 'not here');
  },
};

// for tests: the public answer kept above, dropped
export const forget = () => { kept = null; };
export { ORDER, SOURCES };
