// Mail to people outside, against a relay of ours: an SMTP server in memory
// that says what each check asks it to.
import assert from 'node:assert/strict';
import { createHash, createPrivateKey, createPublicKey, sign } from 'node:crypto';
import test from 'node:test';
import { local } from './local.mjs';
import worker, { CONTEXT, NAMES_CONTEXT, hex } from './worker.js';
import { ALL, EACH, UNSURE, addressOk, dotted, filled, order } from './outside.js';

let clock = Date.parse('2026-12-04T12:00:00Z');
Date.now = () => clock;
const later = (s) => { clock += s * 1000; };
const now = () => Math.floor(clock / 1000);
const DAY = 86400;
const utf8 = new TextEncoder();
const seed = (n) => n.toString(16).padStart(2, '0').repeat(32);
const key = (n) => {
  const priv = createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seed(n), 'hex')]), format: 'der', type: 'pkcs8' });
  return { pub: hex(createPublicKey(priv).export({ format: 'der', type: 'spki' }).subarray(-32)), sign: (b) => hex(sign(null, Buffer.from(b), priv)) };
};
const names = key(1), ann = key(4), bob = key(7);
const ANN = seed(0xa1), BOB = seed(0xb1), HOOK = 'h'.repeat(64);

// the relay: `r.says(line)` may answer a line in its own way; null cuts the line
function relay() {
  const r = { got: [], open: 0, says: () => undefined, before: async () => {} };
  r.connect = (to, how) => {
    r.open += 1;
    r.to = to;
    r.how = how;
    let out, had = '', data = null, mail = null;
    const readable = new ReadableStream({ start(c) { out = c; } });
    const put = (s) => { if (s === null) { try { out.close(); } catch { /* closed */ } } else out.enqueue(utf8.encode(`${s}\r\n`)); };
    put('220 stand-in');
    const line = async (l) => {
      if (data !== null) {
        if (l !== '.') { data += `${l.startsWith('.') ? l.slice(1) : l}\r\n`; return; }
        const whole = { ...mail, data };
        data = null;
        const own = r.says('.', whole);
        if (own === undefined || own === null || own.startsWith('2')) r.got.push(whole);
        await r.before(whole);
        put(own === undefined ? `250 OK id=1abcde-${String(r.got.length).padStart(6, '0')}-XX` : own);
        return;
      }
      const own = r.says(l);
      if (own !== undefined) { put(own); return; }
      if (l.startsWith('EHLO')) put('250-stand-in\r\n250 AUTH PLAIN');
      else if (l.startsWith('AUTH PLAIN ')) { r.login = atob(l.slice(11)); put('235 ok'); }
      else if (l.startsWith('MAIL FROM:')) { mail = { from: l.slice(11, -1), to: [] }; put('250 ok'); }
      else if (l.startsWith('RCPT TO:')) { mail.to.push(l.slice(9, -1)); put('250 ok'); }
      else if (l === 'DATA') { data = ''; put('354 go on'); }
      else if (l === 'QUIT') put(null);
      else put('500 what?');
    };
    const writable = new WritableStream({
      async write(b) {
        had += Buffer.from(b).toString('latin1');
        for (let at; (at = had.indexOf('\r\n')) >= 0;) { const l = had.slice(0, at); had = had.slice(at + 2); await line(l); }
      },
    });
    return { readable, writable, close: async () => {} };
  };
  return r;
}

async function publish(env, seq) {
  const t = JSON.stringify({ seq, issued: now(), accounts: [[ANN, 'ann', ann], [BOB, 'bob', bob]].map(([account, n, d]) => ({ account, names: [n], devices: [d.pub], mail: { gen: 0, key: seed(0x33) } })) });
  const published = await worker.fetch(new Request('https://mail/directory/publish', { method: 'POST', body: JSON.stringify({ table: t, sig: names.sign(utf8.encode(NAMES_CONTEXT + t)) }) }), env);
  assert.equal(published.status, 200, await published.text());
}

async function service(more = {}) {
  const r = relay();
  const { env } = local({
    DOMAIN: 'commonty.org', NAMES_KEY: names.pub, USERS_KEY: seed(9), WORKER_SEED: seed(3), WORKER_KEY: key(3).pub,
    OUTSIDE_LOGIN: 'user:pass:word', OUTSIDE_HOOK: HOOK, OUTSIDE_HOST: 'relay.invalid:465', OUTSIDE_CONNECT: r.connect, ...more,
  });
  await publish(env, 1);
  return { env, r };
}

let count = 0;
const signed = (who, fields) => {
  const message = JSON.stringify({ at: now(), nonce: String(count += 1), ...fields });
  return { key: who.pub, message, sig: who.sign(utf8.encode(CONTEXT + message)) };
};
const answer = async (r) => [r.status, (r.headers.get('content-type') ?? '').includes('json') ? await r.json() : await r.text()];
const mailOf = (from, mid, body = 'Hello\r\n', more = '') => utf8.encode(`From: Ann <${from}>\r\nTo: dan@example.net\r\nDate: Fri, 04 Dec 2026 12:00:00 +0000\r\nMessage-ID: <${mid}>\r\nSubject: Hi\r\n${more}\r\n${body}`);
const newId = () => (count += 1).toString(16).padStart(32, '0');
async function send(env, { who = ann, account = ANN, from = 'ann@commonty.org', to = ['dan@example.net'], id = newId(), mid = `${id}@commonty.org`, bytes = mailOf(from, mid), ...more } = {}) {
  const fields = { op: 'outside-send', account, id, mid, from, to, sha256: createHash('sha256').update(bytes).digest('hex'), ...more };
  const r = await worker.fetch(new Request('https://mail/mail/outside-send', { method: 'POST', body: bytes, headers: { 'content-length': String(bytes.length), 'x-commonty-signed': JSON.stringify(signed(who, fields)) } }), env);
  return [...await answer(r), id, mid];
}
const ask = async (env, op, more = {}, who = ann, account = ANN) => answer(await worker.fetch(new Request(`https://mail/mail/${op}`, { method: 'POST', body: JSON.stringify(signed(who, { op, account, ...more })) }), env));
const object = (env) => env.OUTSIDE.get('outside');
const ring = (env) => object(env).ring();
const tell = async (env, body, hook = HOOK) => answer(await worker.fetch(new Request('https://mail/outside/events', { method: 'POST', headers: { authorization: `Bearer ${hook}` }, body: JSON.stringify(body) }), env));
const one = async (env, id) => (await ask(env, 'outside-state'))[1].mails.find((m) => m.id === id);

test('a mail goes to the relay as it was written, and only its outside addresses are given', async () => {
  const { env, r } = await service();
  const mid = 'x1@commonty.org';
  const bytes = mailOf('ann@commonty.org', mid, '.a line with a dot\r\n..two\r\nend');
  const [status, , id] = await send(env, { mid, bytes, to: ['dan@example.net', 'eve@example.org'] });
  assert.equal(status, 200);
  // nothing readable is kept while it waits
  const kept = Buffer.concat([...object(env).kept.values()].map((v) => (v instanceof Uint8Array ? Buffer.from(v) : Buffer.from(JSON.stringify(v))))).toString('latin1');
  for (const w of ['a line with', 'dan@', 'example', 'Subject']) assert.ok(!kept.includes(w), w);
  await ring(env);
  assert.deepEqual(r.how, { secureTransport: 'on', allowHalfOpen: false });
  assert.deepEqual(r.to, { hostname: 'relay.invalid', port: 465 });
  assert.equal(r.login, '\0user\0pass:word');
  assert.equal(r.got.length, 1);
  assert.deepEqual([r.got[0].from, r.got[0].to], ['ann@commonty.org', ['dan@example.net', 'eve@example.org']]);
  assert.equal(r.got[0].data, `${new TextDecoder().decode(bytes)}\r\n`);
  assert.deepEqual((await one(env, id)).to, [{ s: 'sent', why: null }, { s: 'sent', why: null }]);
  assert.ok(![...object(env).kept.keys()].some((k) => k.startsWith('b:')), 'the words are gone once it went');
  // handed over again, its answer lost: not sent again
  assert.equal((await send(env, { id, mid, bytes, to: ['dan@example.net', 'eve@example.org'] }))[0], 200);
  await ring(env);
  assert.equal(r.got.length, 1);
});

test('who may send, from what, to whom', async () => {
  const { env, r } = await service();
  const refused = async (what, status, why) => { const [s, b] = await send(env, what); assert.deepEqual([s, String(b).includes(why)], [status, true], `${JSON.stringify(what).slice(0, 80)}: ${s} ${b}`); };
  await refused({ who: bob }, 403, 'key');
  await refused({ from: 'bob@commonty.org' }, 403, 'not an address of yours');
  await refused({ from: 'ann@example.net' }, 403, 'not an address of yours');
  await refused({ to: [] }, 400, 'addresses');
  await refused({ to: ['a', 'b', 'c', 'd', 'e', 'f'].map((x) => `${x}@example.net`) }, 400, 'addresses');
  await refused({ to: ['bob@commonty.org'] }, 400, 'member');
  await refused({ to: ['dan@example.net', 'DAN@example.net'] }, 400, 'address');
  await refused({ to: ['dan@example.net>\r\nRCPT TO:<x@example.net'] }, 400, 'address');
  await refused({ mid: 'x@example.net' }, 400, 'mid');
  await refused({ sha256: seed(1) }, 400, 'not the bytes');
  const mid = 'b@commonty.org';
  for (const [bytes, why] of [
    [mailOf('bob@commonty.org', mid), 'another From'], [mailOf('ann@commonty.org', 'c@commonty.org'), 'another Message-ID'],
    [mailOf('ann@commonty.org', mid, 'x\r\n', 'Bcc: eve@example.org\r\n'), 'bcc'], [mailOf('ann@commonty.org', mid, 'x\r\n', 'Sender: eve@example.org\r\n'), 'sender'],
    [mailOf('ann@commonty.org', mid, 'a\n.\nMAIL FROM:<x>\n'), 'plain lines'], [mailOf('ann@commonty.org', mid, 'caf\u00e9\r\n'), 'plain lines'],
  ]) await refused({ mid, bytes }, 400, why);
  await ring(env);
  assert.equal(r.open, 0);
  for (const a of ['a@b', '@example.net', '.a@example.net', 'a..b@example.net', 'a b@example.net', 'a@exa_mple.net', 'a@example.net.', 7]) assert.ok(!addressOk(a), String(a));
  assert.ok(addressOk('o.b+tag@mail.example.co.uk'));
  // off without the relay's login: said, and nothing kept
  const off = await service({ OUTSIDE_LOGIN: undefined });
  assert.equal((await send(off.env))[0], 501);
  assert.equal((await ask(off.env, 'outside-state'))[1].on, false);
});

test('any 31 days take at most 1,000 and a day at most 100, however the month is counted', () => {
  let share = null;
  const days = [];
  for (let d = 0; d < 200; d += 1) {
    days.push(0);
    if (d < 40) continue; // saved up as far as it goes
    for (let h = 0; h < 24; h += 1) {
      const at = d * DAY + h * 3600;
      let left = filled(ALL, share, at);
      while (left >= 1) { left -= 1; days[d] += 1; }
      share = { at, left };
    }
  }
  assert.ok(Math.max(...days) <= 100);
  for (let i = 0; i + 31 <= days.length; i += 1) assert.ok(days.slice(i, i + 31).reduce((a, b) => a + b) <= 1000);
  assert.equal(filled(EACH, { at: 0, left: 0 }, DAY), 10);
});

test('whoever had least goes first, and each is told when', () => {
  const at = 100 * DAY;
  const m = (id, account, n = 1, ago = 0) => ({ id, account, at: at - ago, who: Array(n).fill({}) });
  const members = new Map([['a', { share: { at, left: 2 } }], ['b', { share: null }]]);
  const all = { at, left: 3 };
  const plan = order([m('a1', 'a', 1, 50), m('a2', 'a', 1, 40), m('a3', 'a', 1, 30), m('b1', 'b', 1, 10)], all, members, at);
  assert.deepEqual(plan.map((x) => x.id), ['b1', 'a1', 'a2', 'a3']);
  assert.deepEqual(plan.slice(0, 3).map((x) => x.when), [at, at, at]);
  // the fourth has no room, of its own or of all: 1 of 10 a day
  assert.equal(plan[3].when, at + DAY / 10);
});

test('what finds no room waits, says when, and goes by itself', async () => {
  const { env, r } = await service();
  const ids = [];
  for (let i = 0; i < 12; i += 1) { later(1); ids.push((await send(env))[2]); }
  await ring(env);
  assert.equal(r.got.length, 10);
  const waits = await one(env, ids[11]);
  assert.equal(waits.state, 'waiting');
  assert.ok(waits.when > now() && waits.when < now() + DAY);
  // another member's goes at once meanwhile
  assert.equal((await send(env, { who: bob, account: BOB, from: 'bob@commonty.org' }))[0], 200);
  await ring(env);
  assert.equal(r.got.length, 11);
  clock = waits.when * 1000;
  await ring(env);
  assert.equal(r.got.length, 13);
  assert.equal((await one(env, ids[11])).state, 'sent');
});

test('taken back while it waits, it never goes', async () => {
  const { env, r } = await service();
  const [, , id] = await send(env);
  assert.deepEqual((await ask(env, 'outside-drop', { id }, bob, BOB))[1], { dropped: false });
  assert.deepEqual((await ask(env, 'outside-drop', { id }))[1], { dropped: true });
  await ring(env);
  assert.equal(r.open, 0);
  assert.deepEqual([...object(env).kept.keys()].filter((k) => /^[qbi]:/.test(k)), []);
  // one that went is only forgotten
  const [, , went] = await send(env);
  await ring(env);
  assert.deepEqual((await ask(env, 'outside-drop', { id: went }))[1], { dropped: false });
});

test('a relay that is away or refuses for now: later; for good: said at the address', async () => {
  const { env, r } = await service();
  const [, , id] = await send(env, { to: ['dan@example.net', 'eve@example.org'] });
  for (const cut of ['EHLO', 'AUTH', 'MAIL', 'DATA']) {
    r.says = (l) => (l.startsWith(cut) ? null : undefined);
    await ring(env);
    assert.equal((await one(env, id)).state, 'waiting', cut);
    later(3601);
  }
  // our own login refused is not the mail's fault
  r.says = (l) => (l.startsWith('AUTH') ? '535 no' : undefined);
  await ring(env);
  assert.equal((await one(env, id)).state, 'waiting');
  later(3601);
  // one of two refused for now: neither goes, or the other would have it twice
  r.says = (l) => (l.includes('eve@') ? '451 later' : undefined);
  await ring(env);
  assert.deepEqual([r.got.length, (await one(env, id)).state], [0, 'waiting']);
  later(3601);
  r.says = (l) => (l.includes('eve@') ? '550 no such person' : undefined);
  await ring(env);
  assert.deepEqual((await one(env, id)).to, [{ s: 'sent', why: null }, { s: 'refused', why: '550 no such person' }]);
  assert.deepEqual(r.got.map((g) => g.to), [['dan@example.net']]);
  // the whole message refused
  await publish(env, 2);
  r.says = (l) => (l === '.' ? '554 not this' : undefined);
  const [, , bad] = await send(env);
  await ring(env);
  assert.deepEqual([(await one(env, bad)).state, (await one(env, bad)).to[0]], ['failed', { s: 'refused', why: '554 not this' }]);
});

test('an answer that is lost: the report decides, and with none it goes again under the same name', async () => {
  const { env, r } = await service();
  r.says = (l) => (l === '.' ? null : undefined);
  const [, , heard, mid] = await send(env);
  const [, , never] = await send(env);
  await ring(env);
  assert.equal(r.got.length, 2);
  assert.equal((await one(env, heard)).state, 'unsure');
  assert.equal((await ask(env, 'outside-drop', { id: heard }))[0], 409);
  assert.deepEqual(await tell(env, { event: 'processed', 'message-id': `<${mid}>`, rcpt: 'dan@example.net' }), [200, { known: true }]);
  assert.equal((await one(env, heard)).state, 'sent');
  r.says = () => undefined;
  later(UNSURE - 5);
  await ring(env);
  assert.equal(r.got.length, 2);
  later(10);
  await ring(env);
  assert.equal(r.got.length, 3);
  assert.ok(r.got[2].data.includes(`Message-ID: <${never}@commonty.org>`));
  assert.equal((await one(env, never)).state, 'sent');
});

test('the object ends between the last byte and the answer: not sent a second time', async () => {
  const { env, r } = await service();
  const [, , id, mid] = await send(env);
  // the answer does not come while the object lives
  let end;
  r.says = (l) => (l === '.' ? null : undefined);
  r.before = () => new Promise((go) => { end = go; });
  const old = ring(env);
  while (!r.got.length) await new Promise((go) => { setImmediate(go); });
  object(env).restart();
  r.before = async () => {};
  assert.equal((await one(env, id)).state, 'unsure');
  await ring(env);
  assert.equal(r.got.length, 1);
  await tell(env, { event: 'delivered', 'message-id': mid, rcpt: 'dan@example.net' });
  later(UNSURE + 5);
  await ring(env);
  assert.equal(r.got.length, 1);
  assert.equal((await one(env, id)).to[0].s, 'delivered');
  end();
  await old;
});

test('reports: only the relay gives them; bounces are shown and stop a member', async () => {
  const { env, r } = await service();
  const [, , id, mid] = await send(env, { to: ['dan@example.net', 'eve@example.org'] });
  await ring(env);
  const bounce = { event: 'bounce', bounce: 'hard', 'message-id': mid, rcpt: 'Dan@example.net', context: '550 no such user' };
  assert.equal((await tell(env, bounce, 'wrong'))[0], 403);
  assert.equal((await tell(env, bounce, ''))[0], 403);
  assert.deepEqual(await tell(env, { ...bounce, 'message-id': 'other@commonty.org' }), [200, { known: false }]);
  assert.deepEqual(await tell(env, { ...bounce, rcpt: 'nobody@example.net' }), [200, { known: true }]);
  await tell(env, bounce);
  // told twice, and a late word that it was delivered: once, and it stays bounced
  await tell(env, bounce);
  await tell(env, { ...bounce, event: 'delivered' });
  // by the relay's own name for the mail
  await tell(env, { event: 'delivered', email_id: '1abcde-000001-XX', rcpt: 'eve@example.org' });
  assert.deepEqual((await one(env, id)).to, [{ s: 'bounced', why: '550 no such user' }, { s: 'delivered', why: null }]);
  assert.equal((await ask(env, 'outside-state'))[1].stopped, null);
  for (let i = 0; i < 2; i += 1) {
    const [, , , next] = await send(env);
    await ring(env);
    await tell(env, { ...bounce, 'message-id': next });
  }
  assert.equal((await ask(env, 'outside-state'))[1].stopped, 'bounces');
  const [status, why] = await send(env);
  assert.deepEqual([status, why], [403, 'Stopped']);
  // the others go on; a complaint stops at once, and what waited stays
  const [, , , his] = await send(env, { who: bob, account: BOB, from: 'bob@commonty.org' });
  await ring(env);
  const [, , held] = await send(env, { who: bob, account: BOB, from: 'bob@commonty.org' });
  await tell(env, { event: 'spam', 'message-id': his, rcpt: 'dan@example.net' });
  const n = r.got.length;
  await ring(env);
  assert.equal(r.got.length, n);
  const his2 = (await ask(env, 'outside-state', {}, bob, BOB))[1];
  assert.deepEqual([his2.stopped, his2.mails.find((m) => m.id === held).when], ['reported', null]);
  // an account that is gone takes its queue along
  await object(env).fetch('https://mail/internal/purge', { method: 'POST', headers: { 'x-account': JSON.stringify({ id: BOB }) } });
  assert.equal((await ask(env, 'outside-state', {}, bob, BOB))[1].mails.length, 0);
});

test('dots, and a message that ends without a line end', () => {
  const [b, end] = dotted(utf8.encode('.\r\nx.\r\n.y'));
  assert.equal(new TextDecoder().decode(b) + new TextDecoder().decode(end), '..\r\nx.\r\n..y\r\n.\r\n');
});
