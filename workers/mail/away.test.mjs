// The holiday notice (away.js) over the whole service: who is answered, how
// often, and that no mail is held up by it.
import assert from 'node:assert/strict';
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto';
import test from 'node:test';
import { amsInput, arcSealInput, arcSets, headerFields, RelaxedBody } from './arc.js';
import { AGAIN, answerMail, fromAPerson, MOST_ANSWERED, onceEach, readNotice, skipped } from './away.js';
import { local } from './local.mjs';
import worker, { CONTEXT, encodeSealed, hex, join, NAMES_CONTEXT, StreamSealer, unhex } from './worker.js';

let clock = Date.parse('2026-12-29T12:00:00Z');
Date.now = () => clock;
const now = () => Math.floor(clock / 1000);
const encoder = new TextEncoder();
const seed = (n) => n.toString(16).padStart(2, '0').repeat(32);
function key(n) {
  const priv = createPrivateKey({ key: Buffer.from(`302e020100300506032b657004220420${seed(n)}`, 'hex'), format: 'der', type: 'pkcs8' });
  const pub = hex(createPublicKey(priv).export({ format: 'der', type: 'spki' }).subarray(-32));
  return { seed: seed(n), pub, sign: (b) => hex(new Uint8Array(sign(null, Buffer.from(b), priv))) };
}
const [names, holdKey, annPhone, annBox, bobPhone, annDesk] = [1, 3, 4, 5, 7, 8].map(key);
const [ANN, BOB] = [seed(0xa1), seed(0xb1)];
const mailKey = async (n) => {
  const sk = await crypto.subtle.importKey('pkcs8', unhex(`302e020100300506032b656e04220420${seed(n)}`), { name: 'X25519' }, true, ['deriveBits']);
  return hex(Buffer.from((await crypto.subtle.exportKey('jwk', sk)).x, 'base64url'));
};
const mailKeys = [await mailKey(0x11), await mailKey(0x12)];

class Mail {
  constructor(from, to, raw) { Object.assign(this, { from, to, raw }); }
}
// the names table with ann's devices as they are now
async function publish(env, seq, annDevices) {
  const accounts = [[ANN, 'ann', annDevices, 0], [BOB, 'bob', [bobPhone], 1]].map(([account, name, ds, i]) => ({ account, names: [name], devices: ds.map((d) => d.pub), mail: { gen: 1, key: mailKeys[i] } }));
  const table = JSON.stringify({ seq, issued: now(), accounts });
  const a = await worker.fetch(new Request('https://mail/directory/publish', { method: 'POST', body: JSON.stringify({ table, sig: names.sign(encoder.encode(NAMES_CONTEXT + table)) }) }), env);
  assert.equal(a.status, 200);
}
async function service(more = {}) {
  const { env } = local({ DOMAIN: 'commonty.org', NAMES_KEY: names.pub, WORKER_SEED: holdKey.seed, WORKER_KEY: holdKey.pub, OUTSIDE_LOGIN: 'user:word', EMAIL_MESSAGE: Mail, ...more });
  await publish(env, 1, [annPhone]);
  return env;
}
const signed = (who, fields) => {
  const message = JSON.stringify({ at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(16))), ...fields });
  return JSON.stringify({ key: who.pub, message, sig: who.sign(encoder.encode(CONTEXT + message)) });
};
async function away(env, fields = {}, who = annPhone) {
  const a = await worker.fetch(new Request('https://mail/mail/away', { method: 'POST', body: signed(who, { op: 'away', account: ANN, ...fields }) }), env);
  return [a.status, a.status === 200 ? await a.json() : await a.text()];
}
const NOTICE = (more = {}) => JSON.stringify({ text: 'Back on Monday.\nGrüße, Ann', from: now() - 10, until: now() + 30 * 86400, outside: true, ...more });
const leave = (env, more, made = now()) => away(env, { notice: NOTICE(more), sig: 'ab'.repeat(64), made });

async function deliver(env, to = 'ann', n = 0) {
  const s = await StreamSealer.start({ recipient: unhex(mailKeys[0]), gen: 1, summary: encoder.encode('{}') });
  const pieces = await s.push(encoder.encode(`hello ${n}`));
  pieces.push(await s.finish());
  const bytes = encodeSealed(s.head, pieces);
  const headers = { 'x-commonty-signed': signed(bobPhone, { op: 'deliver', to, sha256: createHash('sha256').update(bytes).digest('hex') }), 'content-length': String(bytes.length) };
  const a = await worker.fetch(new Request('https://mail/mail/deliver', { method: 'POST', body: bytes, headers }), env);
  assert.equal(a.status, 200);
  return a.json();
}

// a mail from outside as Cloudflare hands it on, sealed by its ARC set
const arc = generateKeyPairSync('rsa', { modulusLength: 2048 });
const dns = arc.publicKey.export({ type: 'spki', format: 'der' }).toString('base64');
globalThis.fetch = async () => new Response(JSON.stringify({ Status: 0, AD: true, Answer: [{ type: 16, data: `"v=DKIM1; k=rsa; p=${dns.slice(0, 200)}" "${dns.slice(200)}"` }] }));
function sealed(head, body, results) {
  const rb = new RelaxedBody();
  rb.update(encoder.encode(body));
  const plain = headerFields(encoder.encode(head));
  const by = (bytes) => sign('sha256', Buffer.from(bytes), arc.privateKey).toString('base64');
  const aar = ['ARC-Authentication-Results', ` i=1; ${results}`];
  const ams = ['ARC-Message-Signature', ` i=1; a=rsa-sha256; c=relaxed/relaxed; d=email.cloudflare.net; s=cf2024-1; t=${now()}; h=from:subject:date; bh=${Buffer.from(rb.digest()).toString('base64')}; b=`];
  ams[1] += by(amsInput(plain, ams, 'from:subject:date'));
  const seal = ['ARC-Seal', ` i=1; a=rsa-sha256; s=cf2024-1; d=email.cloudflare.net; t=${now()}; cv=none; b=`];
  seal[1] += by(arcSealInput(arcSets([...plain, aar, ams, seal])));
  return join(encoder.encode([seal, ams, aar].map((f) => `${f.join(':')}\r\n`).join('') + head + body));
}
async function arrives(env, { from = 'dan@post.example', to = 'ann@commonty.org', named = to, sender = from, more = '', dmarc = 'pass', fails = false, subject = 'Dinner?' } = {}) {
  const domain = from.split('@')[1];
  const head = `From: Dan <${from}>\r\nTo: ${named}\r\nSubject: ${subject}\r\nDate: Tue, 29 Dec 2026 10:00:00 +0000\r\nMessage-ID: <m1@post.example>\r\n${more}\r\n`;
  const raw = sealed(head, 'hello\r\n', `mx.cloudflare.net; spf=pass smtp.mailfrom=${sender}; dmarc=${dmarc} header.from=${domain}`);
  const replies = [];
  const message = {
    from: sender, to, rawSize: raw.length, headers: new Headers({ from, subject }), rejected: null,
    raw: new Response(raw).body,
    setReject(why) { this.rejected = why; },
    async reply(m) { replies.push(m); if (fails) throw new Error('no'); },
  };
  await worker.email(message, env);
  assert.equal(message.rejected, null);
  return replies;
}
const waiting = (env) => [...env.HOLD.get(ANN).kept.keys()].filter((k) => k.startsWith('m:')).length;

test('a notice is left, read and taken away by the account\'s devices alone, the newest standing', async () => {
  const env = await service();
  assert.deepEqual(await away(env), [200, { outside: true, made: null, notice: null, key: null }]);
  assert.equal((await away(env, {}, bobPhone))[0], 403);
  // a box of theirs collects mail, and says nothing for them
  const boxes = [{ key: annBox.pub, at: now(), removed: false }];
  assert.equal((await worker.fetch(new Request('https://mail/mail/fetchers', { method: 'POST', body: signed(annPhone, { op: 'fetchers', account: ANN, boxes }) }), env)).status, 200);
  clock += 1000;
  assert.equal((await away(env, {}, annBox))[0], 403);
  const made = now();
  assert.equal((await leave(env, {}, made))[1].notice, NOTICE());
  // one written before it, heard of later, and one from the future
  assert.equal((await away(env, { notice: null, made: made - 1 }))[1].made, made);
  assert.equal((await leave(env, {}, now() + 1000))[0], 400);
  for (const wrong of [{ text: ' ' }, { text: 'x'.repeat(2001) }, { text: 'a\u0007' }, { until: 1 }, { until: now() + 800 * 86400 }, { outside: 'yes' }]) assert.equal((await leave(env, wrong, made + 1))[0], 400);
  assert.deepEqual((await away(env, { notice: null, made: made + 1 }))[1], { outside: true, made: made + 1, notice: null, key: null });
  assert.equal((await deliver(env)).away, undefined);
});

test('a member is answered once in four days, with what the device signed, and never at an alias', async () => {
  const env = await service();
  await leave(env);
  assert.deepEqual((await deliver(env)).away, { notice: NOTICE(), sig: 'ab'.repeat(64), key: annPhone.pub });
  clock += 5000;
  assert.equal((await deliver(env)).away, undefined);
  clock += AGAIN * 1000;
  // (the names table is fresh for a while only)
  const later = await service();
  assert.equal((await deliver(later)).away, undefined, 'one with no notice says nothing');
  await leave(later, { from: now() + 100 });
  assert.equal((await deliver(later)).away, undefined, 'not yet away');
  await leave(later, { outside: false }, now() + 1);
  assert.ok((await deliver(later)).away);
  await leave(later, { text: 'Another' }, now() + 2);
  assert.ok((await deliver(later)).away, 'a new notice is said once more');
  const call = await worker.fetch(new Request('https://mail/mail/alias-make', { method: 'POST', body: signed(annPhone, { op: 'alias-make', account: ANN, name: 'shop.x1y2' }) }), later);
  const alias = await call.json();
  await leave(later, { text: 'A third' }, now() + 3);
  assert.equal((await deliver(later, alias.name ?? alias.alias ?? 'shop.x1y2')).away, undefined, 'an alias tells whose it is');
  // no address of whoever wrote is kept with it
  const had = JSON.stringify(later.HOLD.get(ANN).kept.get('away-had') ?? {});
  assert.ok(!had.includes(BOB) && !had.includes('bob'));
});

test('once more after the four days, and only so many senders are kept', async () => {
  let had = await onceEach(holdKey.seed, null, 'dan@post.example', 1000);
  assert.equal(await onceEach(holdKey.seed, had, 'dan@post.example', 1000 + AGAIN - 1), null);
  assert.ok(await onceEach(holdKey.seed, had, 'eve@post.example', 1000));
  assert.equal(Object.keys(await onceEach(holdKey.seed, had, 'dan@post.example', 1000 + AGAIN)).length, 1);
  had = Object.fromEntries(Array.from({ length: MOST_ANSWERED }, (_, i) => [String(i), 1000]));
  assert.equal(await onceEach(holdKey.seed, had, 'dan@post.example', 1001), null);
});

test('somebody outside is answered once, and the answer says it is automatic', async () => {
  const env = await service();
  await leave(env);
  const [a, ...more] = await arrives(env, { subject: 'Lunch' });
  assert.equal(more.length, 0);
  assert.deepEqual([a.from, a.to], ['ann@commonty.org', 'dan@post.example']);
  const [head, body] = a.raw.split('\r\n\r\n');
  for (const line of ['From: <ann@commonty.org>', 'To: <dan@post.example>', 'Subject: Away: Lunch', 'In-Reply-To: <m1@post.example>', 'Auto-Submitted: auto-replied']) assert.ok(head.split('\r\n').includes(line), line);
  assert.equal(Buffer.from(body, 'base64').toString(), 'Back on Monday.\r\nGrüße, Ann');
  assert.equal((await arrives(env)).length, 0);
  assert.equal(waiting(env), 2);
});

test('lists, machines and forged or hidden addresses are not answered, and no mail is lost by it', async () => {
  const env = await service();
  await leave(env);
  const none = {
    'an automatic answer': { more: 'Auto-Submitted: auto-replied\r\n' },
    'a list': { more: 'List-Id: <garden.post.example>\r\n' },
    'a mailing': { more: 'List-Unsubscribe: <https://post.example/u>\r\n' },
    'bulk': { more: 'Precedence: bulk\r\n' },
    'one that wants none': { more: 'X-Auto-Response-Suppress: OOF\r\n' },
    'a machine': { from: 'no-reply@post.example' },
    'a bounce': { sender: '' },
    'another envelope': { sender: 'bounce-77@lists.example' },
    'one not vouched for': { dmarc: 'fail' },
    'a hidden copy': { named: 'eve@post.example' },
  };
  let n = 0;
  for (const [what, mail] of Object.entries(none)) {
    assert.equal((await arrives(env, mail)).length, 0, what);
    assert.equal(waiting(env), (n += 1), what);
  }
  // an answer that does not go is not tried again, and the mail is here once
  assert.equal((await arrives(env, { fails: true })).length, 1);
  assert.equal((await arrives(env)).length, 0);
  assert.equal(waiting(env), n + 2);
  await leave(env, { outside: false }, now() + 1);
  assert.equal((await arrives(env, { from: 'eve@post.example' })).length, 0, 'members only');
  const off = await service({ OUTSIDE_LOGIN: undefined });
  await leave(off);
  assert.equal((await arrives(off)).length, 0, 'before mail to people outside is on');
});

test('a device since removed answers nobody, and one there now takes its place', async () => {
  for (const words of [NOTICE(), NOTICE({ text: 'Older words' })]) {
    const env = await service();
    await publish(env, 2, [annPhone, annDesk]);
    const made = now();
    await leave(env, {}, made);
    // while both are there, only something newer stands
    assert.equal((await away(env, { notice: words, sig: 'cd'.repeat(64), made }, annDesk))[1].key, annPhone.pub);
    await publish(env, 3, [annDesk]);
    clock += 31_000; // an account's devices are kept so long (ACCOUNT_KEPT)
    assert.equal((await deliver(env)).away, undefined);
    assert.deepEqual(await arrives(env), []);
    assert.equal((await leave(env, {}, now()))[0], 403);
    // the same notice, or an older one, from a device that is there
    assert.equal((await away(env, { notice: words, sig: 'cd'.repeat(64), made: made - (words === NOTICE() ? 0 : 5) }, annDesk))[1].key, annDesk.pub);
    assert.deepEqual((await deliver(env)).away, { notice: words, sig: 'cd'.repeat(64), key: annDesk.pub });
    assert.equal((await arrives(env)).length, 1);
  }
  // the same notice taken over is no new one: nobody hears it twice
  const env = await service();
  await publish(env, 2, [annPhone, annDesk]);
  const [made, words] = [now(), NOTICE()];
  await away(env, { notice: words, sig: 'ab'.repeat(64), made });
  assert.ok((await deliver(env)).away);
  await publish(env, 3, [annDesk]);
  clock += 31_000;
  await away(env, { notice: words, sig: 'cd'.repeat(64), made }, annDesk);
  assert.equal((await deliver(env)).away, undefined);
  // what a removed device ended stays ended for one that has not heard
  const ended = await service();
  await publish(ended, 2, [annPhone, annDesk]);
  await away(ended, { notice: null, made: now() });
  await publish(ended, 3, [annDesk]);
  clock += 31_000;
  assert.equal((await away(ended, { notice: words, sig: 'cd'.repeat(64), made: now() - 60 }, annDesk))[1].notice, null);
});

test('whose mail is in Spam or blocked is not answered', async () => {
  assert.equal(await skipped(ANN, 'dan@post.example'), '3053cda261534f052bbf891431697526'); // as the app makes it (holiday.rs)
  const env = await service();
  const [made, words] = [now(), NOTICE()];
  const with_ = async (...whom) => (await away(env, { notice: words, sig: 'ab'.repeat(64), made, skip: await Promise.all(whom.map((w) => skipped(ANN, w))) }))[0];
  assert.equal(await with_('dan@post.example'), 200);
  assert.deepEqual(await arrives(env), []);
  assert.equal(await with_('@post.example'), 200);
  assert.deepEqual(await arrives(env), []);
  assert.equal(await with_('someone@post.example'), 200);
  assert.equal((await arrives(env)).length, 1);
  for (const skip of ['x', [1], ['dan@post.example'], Array(1001).fill('ab'.repeat(16))]) assert.equal((await away(env, { notice: words, sig: 'ab'.repeat(64), made, skip }))[0], 400);
});

test('the rules alone', () => {
  const to = [['To', ' Ann <Ann@Commonty.org>, eve@post.example']];
  assert.ok(fromAPerson(to, 'dan@post.example', ['ann@commonty.org']));
  assert.ok(fromAPerson([...to, ['Auto-Submitted', ' no']], 'dan@post.example', ['ann@commonty.org']));
  for (const s of ['owner-x@a.b', 'x-request@a.b', 'MAILER-DAEMON@a.b', 'donotreply@a.b', 'bounces+1@a.b', '']) assert.ok(!fromAPerson(to, s, ['ann@commonty.org']), s);
  assert.throws(() => readNotice({ notice: '{', sig: 'ab'.repeat(64) }));
  // a subject cannot add a line, and one in other letters is cut between them
  const raw = answerMail({ from: 'ann@commonty.org', to: 'd@a.b', subject: 'x\r\nBcc: e@a.b', inReplyTo: '<1@a.b>', text: 'a', id: '1', at: 0 });
  assert.ok(!/^Bcc/m.test(raw));
  const long = answerMail({ from: 'ann@commonty.org', to: 'd@a.b', subject: 'ж🙂'.repeat(100), inReplyTo: '<1@a.b>', text: 'a', id: '1', at: 0 });
  const words = [...long.matchAll(/=\?utf-8\?B\?([^?]*)\?=/g)].map((m) => Buffer.from(m[1], 'base64').toString());
  assert.equal(words.join(''), `Away: ${'ж🙂'.repeat(100)}`);
  assert.ok(long.split('\r\n').every((l) => l.length <= 78));
});
