// The alerts service (docs/design/os.md, Alerts). Each box reports every few
// minutes, signed with its TPM key, as a list of named checks. An email goes out
// when a check starts failing, when it passes again, when a box falls silent or
// comes back, and once a week to say how things are. It runs outside the house.
//
// Storage: one object per box (its key and owner, when it last reported, what is
// wrong), and one for the fleet (the admin's signed list).
//
// Bindings: BOX, FLEET (Durable Objects), MAIL (send_email), ADMIN_KEYS, FROM,
// OWNERS (JSON: owner to address). SILENCE and WEEK, in seconds, for tests.
import { signedByAdmin, signedByBox } from '../unlock/worker.js';

const PURPOSE = 'commonty-alerts';
const SKEW = 600;
const SILENCE = 15 * 60;
const WEEK = 7 * 24 * 60 * 60;
const RETRY = 60;
const NAME = /^[a-z][a-z0-9-]{0,31}$/;
const MOST_CHECKS = 32;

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

function checksOf(report) {
  const list = JSON.parse(report);
  if (!Array.isArray(list) || list.length > MOST_CHECKS) throw new Error('not a report');
  return list.map(({ name, ok, detail }) => {
    if (typeof name !== 'string' || !NAME.test(name) || typeof ok !== 'boolean') throw new Error('not a check');
    return { name, ok, detail: plain(detail ?? '') };
  });
}

export class Box {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    const body = await request.json();
    if (path === '/report') return this.report(body);
    if (path === '/expect') return this.expect(body);
    if (path === '/forget') {
      await this.storage.deleteAlarm();
      await this.storage.deleteAll();
      return text(200);
    }
    return text(200, JSON.stringify(await this.status()));
  }

  // the admin's list names this box: from now its silence is noticed
  async expect({ name, key, owner }) {
    const box = await this.storage.get('box');
    await this.storage.put('box', { name, key, owner });
    if (box?.key !== key) {
      // a new key is a new box: nothing known of the old one holds
      await this.storage.delete('open');
      await this.storage.put('seen', { at: 0, when: now(), silent: false });
      await this.watch(now());
    }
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
    try {
      checks = checksOf(report);
    } catch {
      return text(400, 'not a report');
    }

    const open = (await this.storage.get('open')) ?? {};
    const broke = checks.filter((c) => !c.ok && !Object.hasOwn(open, c.name));
    const mended = checks.filter((c) => c.ok && Object.hasOwn(open, c.name));
    let silent = seen.silent;
    if (broke.length || mended.length || silent) {
      const lines = [
        ...(silent ? [`${box.name} is reporting again.`] : []),
        ...broke.map((c) => `wrong: ${c.name}: ${c.detail}`),
        ...mended.map((c) => `well again: ${c.name}`),
      ];
      const subject = broke.length ? `${box.name} needs a look` : `${box.name} is well again`;
      try {
        await send(this.env, box.owner, subject, lines);
        // only what was said is remembered: what was not is said next time
        for (const c of broke) open[c.name] = c.detail;
        for (const c of mended) delete open[c.name];
        if (broke.length || mended.length) await this.storage.put('open', open);
        silent = false;
      } catch (error) {
        console.error(`not mailed: ${error.message}`);
      }
    }
    await this.storage.put('seen', { at, when: now(), silent });
    await this.watch(now());
    return text(200);
  }

  async alarm() {
    const box = await this.storage.get('box');
    const seen = await this.storage.get('seen');
    if (!box || seen.silent) return;
    const limit = seconds(this.env.SILENCE, SILENCE);
    if (now() - seen.when < limit) {
      await this.watch(seen.when);
      return;
    }
    try {
      await send(this.env, box.owner, `${box.name} is silent`, [
        `${box.name} has not reported for ${Math.round((now() - seen.when) / 60)} minutes.`,
        'It may be off, cut off, or waiting to be allowed to unlock.',
      ]);
      await this.storage.put('seen', { ...seen, silent: true });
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
      open: (await this.storage.get('open')) ?? {},
    };
  }
}

export class Fleet {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    const body = await request.json();
    if (path === '/boxes') return this.boxes(body);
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
    for (const name of Object.keys(old?.boxes ?? {})) {
      if (!Object.hasOwn(boxes, name)) await tell(this.env.BOX, name, '/forget');
    }
    for (const [name, b] of Object.entries(boxes)) await tell(this.env.BOX, name, '/expect', { name, ...b });
    await this.storage.put('list', { at, boxes });
    if ((await this.storage.getAlarm()) === null) await this.next(seconds(this.env.WEEK, WEEK));
    return text(200, `${Object.keys(boxes).length} boxes`);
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
      await send(this.env, owner, wrong.length ? `weekly: ${wrong.length} to look at` : 'weekly: all is well', lines);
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
    if (order.action !== 'weekly') return text(400, 'no such action');
    await this.weekly();
    return text(200);
  }
}

export default {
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
