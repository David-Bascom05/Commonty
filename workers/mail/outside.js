// Mail to people outside Commonty (docs/design/email.md, Sending to outside
// addresses). One object, `outside`, keeps what waits, sealed, and gives it to
// a relay by SMTP as fast as the relay's free plan allows; the relay's reports
// come back here. Nothing of it runs without the secret OUTSIDE_LOGIN.
//
// Bindings: OUTSIDE (this Durable Object), OUTSIDE_LOGIN (secret, "name:password"
// of an SMTP user who can only send), OUTSIDE_HOST ("mail.smtp2go.com:465", TLS
// from the first byte), OUTSIDE_HOOK (secret: what the relay's reports carry),
// OUTSIDE_ALLOW (secret: whose stop is lifted, `allow` below), OUTSIDE_CONNECT (tests: opens the connection in place of cloudflare:sockets).

import { bodyStart, fromOf, parseHead } from './arc.js';
import { checkSigned, hex, join, json, readAtMost, text, unhex } from './worker.js';

export const MOST_TO = 5;
export const MOST_OUTSIDE = 20 * 1024 * 1024;
export const MOST_WAITING = 20;
const PIECE = 1024 * 1024;
const DAY = 24 * 60 * 60;
// kept this long after it went, for the relay's reports
const KEPT = 30 * DAY;
// a relay that does not answer is asked again for this long
const TRIES_FOR = 5 * DAY;
// with no word of a mail whose answer was lost, it goes again
export const UNSURE = 60 * 60;
// this many bounces for good in 30 days stop a member
export const BOUNCES = 3;
const REPLY = 60 * 1000;

const now = () => Math.floor(Date.now() / 1000);
const encoder = new TextEncoder();
const decoder = new TextDecoder();
const short = (s, most = 300) => String(s ?? '').replace(/[\x00-\x1f\x7f]+/g, ' ').trim().slice(0, most);

// ---- the shares of the relay's plan

// A share fills by the day and holds no more than `most`. All: 30 a day and at
// most 70 at once, so any 31 days have at most 1,000, whatever day the relay
// counts its month from, and a day at most 100 of its 200. A member: 10 a day.
export const ALL = { day: 30, most: 70 };
export const EACH = { day: 10, most: 10 };
export const filled = (share, had, at) => Math.min(share.most, had ? had.left + (Math.max(0, at - had.at) * share.day) / DAY : share.most);

// What goes in which order: whoever had least in the last day first, then the
// one that waited longest. The first that all have no room for holds the rest,
// so that a mail to several is not passed for ever by mails to one.
export function order(waiting, all, members, at) {
  const left = new Map([...members].map(([a, m]) => [a, filled(EACH, m.share, at)]));
  const had = (a) => left.get(a) ?? EACH.most;
  const rest = [...waiting].sort((a, b) => a.at - b.at || (a.id < b.id ? -1 : 1));
  let room = filled(ALL, all, at);
  let time = at;
  const out = [];
  // each step takes the member with most left; one with too little waits for it
  while (rest.length) {
    const best = rest.reduce((x, y) => (had(y.account) > had(x.account) ? y : x));
    rest.splice(rest.indexOf(best), 1);
    const n = best.who.length;
    const mine = had(best.account);
    const forMe = Math.max(0, ((n - mine) * DAY) / EACH.day);
    const forAll = Math.max(0, ((n - room) * DAY) / ALL.day);
    const when = Math.max(at + forMe, time + forAll, best.next ?? 0);
    room = Math.min(ALL.most, room + ((when - time) * ALL.day) / DAY) - n;
    time = when;
    left.set(best.account, mine - n);
    out.push({ id: best.id, when: Math.ceil(when) });
  }
  return out;
}

// ---- addresses and the message

export function addressOk(a) {
  if (typeof a !== 'string' || a.length > 254) return false;
  const m = /^([A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]{1,64})@((?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z][a-z0-9-]*[a-z0-9])$/.exec(a);
  return Boolean(m) && !m[1].startsWith('.') && !m[1].endsWith('.') && !m[1].includes('..');
}
export const midOk = (m, domain) => typeof m === 'string' && m.length <= 200 && /^[A-Za-z0-9._-]+@[a-z0-9.-]+$/.test(m) && m.endsWith(`@${domain}`);

// why a message is not one to send, or null
export function wrong(bytes, { from, mid }) {
  if (bytes.some((b, i) => b > 127 || b === 0 || (b === 10 && bytes[i - 1] !== 13) || (b === 13 && bytes[i + 1] !== 10))) return 'plain lines only';
  const at = bodyStart(bytes);
  const head = at > 0 && at <= 64 * 1024 ? parseHead(bytes.subarray(0, at)) : null;
  if (!head) return 'no head';
  const all = (n) => head.filter(([k]) => k.toLowerCase() === n).map(([, v]) => v.trim());
  if (fromOf(head)?.address !== from) return 'another From';
  if (all('message-id').join() !== `<${mid}>`) return 'another Message-ID';
  // a hidden receiver's name stands in no copy; nothing sends for somebody else
  for (const n of ['bcc', 'sender', 'return-path']) if (all(n).length) return `a ${n} line`;
  if (all('date').length !== 1) return 'no date';
  return null;
}

// ---- SMTP

// a reply that says no; `code` 0: the line was cut
class Refused extends Error {
  constructor(code, why) {
    super(short(why) || 'the relay does not answer');
    this.code = code;
  }
}
const late = (promise, ms) => {
  let timer;
  return Promise.race([promise, new Promise((_, no) => { timer = setTimeout(() => no(new Refused(0, 'the relay does not answer')), ms); })]).finally(() => clearTimeout(timer));
};

// dots at the start of a line doubled, and the line that ends it (RFC 5321 4.5.2)
export function dotted(bytes) {
  let more = 0;
  const starts = (i) => bytes[i] === 46 && (i === 0 || bytes[i - 1] === 10);
  for (let i = 0; i < bytes.length; i += 1) if (starts(i)) more += 1;
  const out = new Uint8Array(bytes.length + more);
  for (let i = 0, o = 0; i < bytes.length; i += 1) {
    if (starts(i)) out[o++] = 46;
    out[o++] = bytes[i];
  }
  const ends = bytes.length >= 2 && bytes[bytes.length - 1] === 10;
  return [out, encoder.encode(ends ? '.\r\n' : '\r\n.\r\n')];
}

// One message to the relay. `last` runs before the bytes that make it sent.
// Answers which addresses it refused and what it calls the message; throws a
// Refused, with `sent` when nobody knows whether it went.
export async function smtp({ connect, host, login, helo }, { from, to, bytes }, last) {
  const [hostname, port] = host.split(':');
  const socket = await connect({ hostname, port: Number(port ?? 465) }, { secureTransport: 'on', allowHalfOpen: false });
  const reader = socket.readable.getReader();
  const writer = socket.writable.getWriter();
  let had = '';
  const reply = async (ms = REPLY) => {
    const lines = [];
    for (;;) {
      const at = had.indexOf('\n');
      if (at < 0) {
        if (had.length > 8192) throw new Refused(0, 'an endless line');
        const { value, done } = await late(reader.read(), ms);
        if (done) throw new Refused(0, 'the relay hung up');
        had += decoder.decode(value);
        continue;
      }
      const line = had.slice(0, at).replace(/\r$/, '');
      had = had.slice(at + 1);
      const m = /^(\d{3})([ -]?)(.*)$/.exec(line);
      if (!m || lines.length > 100) throw new Refused(0, 'not SMTP');
      lines.push(m[3]);
      if (m[2] !== '-') return { code: Number(m[1]), said: `${m[1]} ${lines.join(' ')}` };
    }
  };
  const say = async (line, wanted) => {
    await late(writer.write(encoder.encode(`${line}\r\n`)), REPLY);
    const r = await reply();
    if (Math.floor(r.code / 100) !== wanted) throw new Refused(r.code, r.said);
    return r;
  };
  let sent = false;
  try {
    const hello = await reply();
    if (hello.code !== 220) throw new Refused(hello.code, hello.said);
    await say(`EHLO ${helo}`, 2);
    try {
      await say(`AUTH PLAIN ${btoa(`\0${login.slice(0, login.indexOf(':'))}\0${login.slice(login.indexOf(':') + 1)}`)}`, 2);
    } catch (e) {
      // our own login is no fault of the mail: it waits
      throw new Refused(0, `login: ${e.message}`);
    }
    await say(`MAIL FROM:<${from}>`, 2);
    const refused = new Map();
    let tomorrow = null;
    for (const a of to) {
      try {
        await say(`RCPT TO:<${a}>`, 2);
      } catch (e) {
        if (e.code < 400) throw e;
        if (e.code < 500) tomorrow = e;
        refused.set(a, e.message);
      }
    }
    // one that is only refused for now: all of it later, so nobody has it twice
    if (tomorrow) throw tomorrow;
    if (refused.size === to.length) return { refused, rid: null };
    await say('DATA', 3);
    const [body, end] = dotted(bytes);
    for (let i = 0; i < body.length; i += 64 * 1024) await late(writer.write(body.subarray(i, i + 64 * 1024)), REPLY);
    await last();
    sent = true;
    await late(writer.write(end), REPLY);
    const r = await reply(2 * REPLY);
    sent = r.code === 250;
    if (!sent) throw new Refused(r.code, r.said);
    return { refused, rid: /\bid=([A-Za-z0-9-]{6,60})/.exec(r.said)?.[1] ?? null };
  } catch (e) {
    const known = e instanceof Refused ? e : new Refused(0, e?.message);
    known.sent = sent && known.code === 0;
    throw known;
  } finally {
    late(writer.write(encoder.encode('QUIT\r\n')), 1000).catch(() => {}).finally(() => Promise.resolve(socket.close?.()).catch(() => {}));
  }
}

// ---- the relay's reports: SMTP2GO's webhook, the one thing that is its own

export function report(b) {
  const what = { processed: 'taken', delivered: 'delivered', bounce: 'bounced', spam: 'reported', reject: 'refused' }[b?.event];
  const mid = String(b?.['message-id'] ?? b?.message_id ?? '').replace(/^<|>$/g, '');
  const rcpt = String(b?.rcpt ?? '').trim().toLowerCase();
  if (!what) return null;
  return { what, mid, rid: String(b.email_id ?? ''), rcpt, hard: what === 'bounced' && b.bounce !== 'soft', why: short(b.context || b.message) };
}

// ---- the object

const SAID = ['waiting', 'sent', 'delivered', 'refused', 'bounced', 'reported'];

export class Outside {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    await this.allow();
    if (path === '/outside/events') return this.events(request);
    const account = JSON.parse(request.headers.get('x-account') ?? 'null');
    if (!account) return text(404, 'no such account');
    if (path === '/internal/purge') {
      for (const m of await this.mails()) if (m.account === account.id) await this.forget(m);
      await this.storage.delete(`a:${account.id}`);
      return json({ purged: true });
    }
    const send = path === '/mail/outside-send';
    let signed;
    try {
      signed = send ? JSON.parse(request.headers.get('x-commonty-signed') ?? '') : await request.json();
    } catch {
      return text(400, 'not a signed message');
    }
    const [msg, refused] = await checkSigned(this.storage, signed, async (key, m) => m.account === account.id && account.devices.includes(key));
    if (refused) return refused;
    if (`/mail/${msg.op}` !== path) return text(400, 'signed for another action');
    if (send) return this.take(msg, request, account);
    if (msg.op === 'outside-state') return json(await this.state(account.id));
    if (msg.op === 'outside-drop') return this.dropOne(msg, account.id);
    return text(404, 'no such action');
  }

  // Members who may send again, OUTSIDE_ALLOW: "<any word new each time> <name>
  // <name>...". Only who holds the Cloudflare account can set it: no request
  // lifts a stop. Each value counts once, so a later stop holds
  async allow() {
    const said = String(this.env.OUTSIDE_ALLOW ?? '').trim();
    if (!said || (await this.storage.get('allowed')) === said) return;
    const found = [];
    for (const name of said.split(/\s+/).slice(1)) {
      const d = this.env.DIRECTORY.get(this.env.DIRECTORY.idFromName('directory'));
      const r = await d.fetch(`https://mail/internal/deliver?address=${encodeURIComponent(name.toLowerCase())}`).catch(() => null);
      if (!r?.ok) return; // the next request tries again
      const who = await r.json();
      if (who) found.push(who.account);
    }
    if ((await this.storage.get('allowed')) === said) return; // another request did it meanwhile
    await this.storage.put('allowed', said);
    for (const id of found) await this.storage.put(`a:${id}`, { ...(await this.member(id)), bad: [], stopped: null });
    await this.soon();
  }

  async mails() {
    return [...(await this.storage.list({ prefix: 'q:' })).values()];
  }

  async member(account) {
    return (await this.storage.get(`a:${account}`)) ?? { bad: [], stopped: null, share: null };
  }

  // the key what waits is sealed with, and the one addresses are known by
  async keys() {
    if (this.known) return this.known;
    const base = await crypto.subtle.importKey('raw', unhex(this.env.WORKER_SEED), 'HKDF', false, ['deriveKey']);
    const from = (info) => ({ name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(32), info: encoder.encode(info) });
    this.known = {
      seal: await crypto.subtle.deriveKey(from('commonty mail outside: waiting'), base, { name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']),
      name: await crypto.subtle.deriveKey(from('commonty mail outside: addresses'), base, { name: 'HMAC', hash: 'SHA-256', length: 256 }, false, ['sign']),
    };
    return this.known;
  }

  async known8(address) {
    return hex(new Uint8Array(await crypto.subtle.sign('HMAC', (await this.keys()).name, encoder.encode(address.toLowerCase())))).slice(0, 32);
  }

  async seal(name, bytes) {
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const sealed = await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: encoder.encode(name) }, (await this.keys()).seal, bytes);
    await this.storage.put(name, join(iv, new Uint8Array(sealed)));
  }

  async open(name) {
    const b = new Uint8Array(await this.storage.get(name));
    return new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: b.subarray(0, 12), additionalData: encoder.encode(name) }, (await this.keys()).seal, b.subarray(12)));
  }

  async take(msg, request, account) {
    if (!this.env.OUTSIDE_LOGIN) return text(501, 'not switched on');
    if (!/^[0-9a-f]{32}$/.test(msg.id ?? '')) return text(400, 'id: hex');
    if (!Array.isArray(msg.to) || !msg.to.length || msg.to.length > MOST_TO) return text(400, `1 to ${MOST_TO} addresses`);
    if (!msg.to.every(addressOk) || new Set(msg.to.map((a) => a.toLowerCase())).size !== msg.to.length) return text(400, 'an address');
    const domain = String(this.env.DOMAIN).toLowerCase();
    if (msg.to.some((a) => a.toLowerCase().endsWith(`@${domain}`))) return text(400, 'a member: sealed mail only');
    if (!midOk(msg.mid, domain)) return text(400, 'mid');
    // handed over a second time, its answer lost: it is here, or it went
    const had = await this.storage.get(`q:${msg.id}`);
    if (had) return had.account === account.id && had.sha256 === msg.sha256 ? json({ id: msg.id }) : text(409, 'another mail has that id');
    if (await this.storage.get(`i:${msg.mid}`)) return text(409, 'another mail has that Message-ID');
    if ((await this.member(account.id)).stopped) return text(403, 'Stopped');
    if ((await this.mails()).filter((m) => m.account === account.id && m.state === 'waiting').length >= MOST_WAITING) return text(409, 'TooManyWaiting');
    const length = request.headers.get('content-length');
    if (!/^[1-9]\d{0,8}$/.test(length ?? '') || Number(length) > MOST_OUTSIDE) return text(413, 'a length of at most 20 MB');
    let bytes;
    try {
      bytes = await readAtMost(request.body, Number(length));
    } catch (e) {
      return text(413, e.message);
    }
    if (hex(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))) !== msg.sha256) return text(400, 'not the bytes signed for');
    const bad = wrong(bytes, msg);
    if (bad) return text(400, bad);
    const pieces = Math.ceil(bytes.length / PIECE);
    for (let i = 0; i < pieces; i += 1) await this.seal(`b:${msg.id}:${i}`, bytes.subarray(i * PIECE, (i + 1) * PIECE));
    await this.seal(`b:${msg.id}:to`, encoder.encode(JSON.stringify({ from: msg.from, to: msg.to })));
    const who = [];
    for (const a of msg.to) who.push({ k: await this.known8(a), s: 'waiting' });
    await this.storage.put(`i:${msg.mid}`, msg.id);
    await this.storage.put(`q:${msg.id}`, { id: msg.id, account: account.id, mid: msg.mid, sha256: msg.sha256, pieces, at: now(), state: 'waiting', who });
    await this.soon();
    return json({ id: msg.id });
  }

  // the account's mails: how each address stands, in the order it was given
  async state(account) {
    const all = await this.mails();
    const when = new Map((await this.plan(all)).map((x) => [x.id, x.when]));
    const member = await this.member(account);
    return {
      on: Boolean(this.env.OUTSIDE_LOGIN), stopped: member.stopped, most: MOST_TO,
      mails: all.filter((m) => m.account === account).map((m) => ({
        id: m.id, at: m.at, state: m.state, when: when.get(m.id) ?? null, to: m.who.map(({ s, why }) => ({ s, why: why ?? null })),
      })),
    };
  }

  // taken back while it waits; one that went is only forgotten here
  async dropOne(msg, account) {
    const m = await this.storage.get(`q:${msg.id}`);
    if (!m || m.account !== account) return json({ dropped: false });
    if (m.state === 'unsure' || this.now === m.id) return text(409, 'being sent');
    await this.forget(m);
    return json({ dropped: m.state === 'waiting' });
  }

  async dropBytes(m) {
    for (let i = 0; i < m.pieces; i += 1) await this.storage.delete(`b:${m.id}:${i}`);
    await this.storage.delete(`b:${m.id}:to`);
  }

  async forget(m) {
    await this.storage.delete(`q:${m.id}`);
    await this.dropBytes(m);
    await this.storage.delete(`i:${m.mid}`);
    if (m.rid) await this.storage.delete(`r:${m.rid}`);
  }

  async plan(all) {
    const waiting = all.filter((m) => m.state === 'waiting');
    const members = new Map();
    for (const { account } of waiting) if (!members.has(account)) members.set(account, await this.member(account));
    return order(waiting.filter((m) => !members.get(m.account).stopped), await this.storage.get('all'), members, now());
  }

  async soon(at = Date.now()) {
    const set = await this.storage.getAlarm();
    if (set === null || set > at) await this.storage.setAlarm(at);
  }

  async alarm() {
    await this.allow();
    const at = now();
    for (const m of await this.mails()) {
      if (m.state === 'unsure' && at - m.tried >= UNSURE) await this.storage.put(`q:${m.id}`, { ...m, state: 'waiting', next: at });
      if (['sent', 'failed'].includes(m.state) && at - (m.tried ?? m.at) >= KEPT) await this.forget(m);
    }
    // one after the other, planned anew after each: some may be new or taken back
    for (let i = 0; i < 100 && this.env.OUTSIDE_LOGIN; i += 1) {
      const first = (await this.plan(await this.mails())).sort((a, b) => a.when - b.when)[0];
      if (!first || first.when > now()) break;
      await this.send(await this.storage.get(`q:${first.id}`));
    }
    const all = await this.mails();
    const next = [
      ...(this.env.OUTSIDE_LOGIN ? await this.plan(all) : []).map((x) => x.when),
      ...all.filter((m) => m.state === 'unsure').map((m) => m.tried + UNSURE),
      ...all.filter((m) => ['sent', 'failed'].includes(m.state)).map((m) => (m.tried ?? m.at) + KEPT),
    ];
    if (next.length) await this.soon(Math.max(Math.min(...next) * 1000, Date.now() + 1000));
  }

  async send(m) {
    this.now = m.id;
    try {
      const { from, to } = JSON.parse(decoder.decode(await this.open(`b:${m.id}:to`)));
      const parts = [];
      for (let i = 0; i < m.pieces; i += 1) parts.push(await this.open(`b:${m.id}:${i}`));
      const connect = this.env.OUTSIDE_CONNECT ?? (await import('cloudflare:sockets')).connect;
      const relay = { connect, host: String(this.env.OUTSIDE_HOST ?? 'mail.smtp2go.com:465'), login: this.env.OUTSIDE_LOGIN, helo: String(this.env.DOMAIN) };
      try {
        const { refused, rid } = await smtp(relay, { from, to, bytes: join(...parts) }, async () => {
          // counted and marked before it can have gone: a crash from here on
          // is a mail nobody knows about, not one that goes twice
          await this.spend(m);
          await this.storage.put(`q:${m.id}`, { ...m, state: 'unsure', tried: now() });
        });
        const who = m.who.map((w, i) => (refused.has(to[i]) ? { ...w, s: 'refused', why: refused.get(to[i]) } : { ...w, s: 'sent' }));
        await this.done(m, { state: refused.size === to.length ? 'failed' : 'sent', who, rid, tried: now() });
      } catch (e) {
        if (!(e instanceof Refused)) throw e;
        if (e.sent) return;
        if (e.code >= 500) { await this.done(m, { state: 'failed', who: m.who.map((w) => ({ ...w, s: 'refused', why: e.message })), tried: now() }); return; }
        const tries = (m.tries ?? 0) + 1;
        if (now() - m.at > TRIES_FOR && tries > 5) { await this.done(m, { state: 'failed', who: m.who.map((w) => ({ ...w, s: 'refused', why: e.message })), tried: now() }); return; }
        await this.storage.put(`q:${m.id}`, { ...m, state: 'waiting', tries, next: now() + Math.min(3600, 60 * 2 ** tries) });
      }
    } finally {
      this.now = null;
    }
  }

  // a report that came while the relay's answer was awaited stands
  async done(m, more) {
    const had = await this.storage.get(`q:${m.id}`);
    const who = more.who.map((w, i) => (SAID.indexOf(had?.who[i].s) > SAID.indexOf(w.s) ? had.who[i] : w));
    await this.storage.put(`q:${m.id}`, { ...m, ...more, who });
    if (more.rid) await this.storage.put(`r:${more.rid}`, m.id);
    await this.dropBytes(m);
  }

  async spend(m) {
    const at = now();
    const n = m.who.length;
    await this.storage.put('all', { at, left: filled(ALL, await this.storage.get('all'), at) - n });
    const member = await this.member(m.account);
    await this.storage.put(`a:${m.account}`, { ...member, share: { at, left: filled(EACH, member.share, at) - n } });
  }

  async events(request) {
    const want = String(this.env.OUTSIDE_HOOK ?? '');
    const given = (request.headers.get('authorization') ?? '').replace(/^Bearer /, '');
    const digest = async (s) => new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(s)));
    const [a, b] = [await digest(want), await digest(given)];
    if (want.length < 32 || a.reduce((d, x, i) => d | (x ^ b[i]), 0) !== 0) return text(403, 'not the relay');
    let r;
    try {
      r = report(JSON.parse(decoder.decode(await readAtMost(request.body, 64 * 1024))));
    } catch {
      return text(400, 'not a report');
    }
    // of a mail not known here (any more): heard, or the relay asks for ever
    const id = r && ((await this.storage.get(`i:${r.mid}`)) ?? (await this.storage.get(`r:${r.rid}`)));
    const m = id && (await this.storage.get(`q:${id}`));
    if (!m) return json({ known: false });
    const k = await this.known8(r.rcpt);
    const s = r.what === 'taken' ? 'sent' : r.what;
    let news = false;
    const who = m.who.map((w) => {
      if (w.k !== k || SAID.indexOf(s) <= SAID.indexOf(w.s)) return w;
      news = true;
      return { k, s, ...(['refused', 'bounced'].includes(s) ? { why: r.why } : {}) };
    });
    const went = m.state === 'unsure';
    if (news || went) await this.storage.put(`q:${m.id}`, { ...m, who: went ? who.map((w) => (w.s === 'waiting' ? { ...w, s: 'sent' } : w)) : who, state: went ? 'sent' : m.state });
    if (went && this.now !== m.id) await this.dropBytes(m);
    if (news && (r.hard || s === 'reported')) {
      const member = await this.member(m.account);
      const bad = [...member.bad.filter((t) => now() - t < 30 * DAY), ...(r.hard ? [now()] : [])];
      const stopped = member.stopped ?? (s === 'reported' ? 'reported' : bad.length >= BOUNCES ? 'bounces' : null);
      await this.storage.put(`a:${m.account}`, { ...member, bad, stopped });
    }
    return json({ known: true });
  }
}
