import assert from 'node:assert/strict';
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { createHash } from 'node:crypto';
import {
  RelaxedBody, Sha256, amsInput, arcSealInput, arcSets, bodyStart, dnsKey, fromOf, headerFields, parseHead, readResults, resinfos, senderChecks,
} from './arc.js';
import { local } from './local.mjs';
import worker, {
  CONTEXT, MOST, NAMES_CONTEXT, readAtMost, PIECE, StreamSealer, checkNames, decodeSealed, deliver, encodeSealed, hex, holdSigned, join, kind,
  makeAlias, mayDrop, nonce, openSealed, switchAlias, unhex, smallOrder,
} from './worker.js';

// what the Rust side made (cargo run -p commonty-mail --example fixture)
const fixture = JSON.parse(readFileSync(new URL('./fixture.json', import.meta.url)));

let clock = Date.parse('2026-12-04T12:00:00Z');
Date.now = () => clock;
const later = (s) => {
  clock += s * 1000;
};
const now = () => Math.floor(clock / 1000);
const encoder = new TextEncoder();
const decoder = new TextDecoder();

function key(seedHex) {
  const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seedHex, 'hex')]);
  const priv = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
  const pub = createPublicKey(priv).export({ format: 'der', type: 'spki' }).subarray(-32);
  return { seed: seedHex, pub: hex(pub), sign: (bytes) => new Uint8Array(sign(null, Buffer.from(bytes), priv)) };
}
const seed = (n) => n.toString(16).padStart(2, '0').repeat(32);
const names = key(seed(1));
const users = key(seed(2));
const holdKey = key(seed(3));
const annPhone = key(seed(4));
const annBox = key(seed(5));
const annBox2 = key(seed(6));
const bobPhone = key(seed(7));
const stranger = key(seed(8));
const ANN = seed(0xa1);
const BOB = seed(0xb1);

// a mail key pair: the 32-byte X25519 secret, and its public half
async function mailKey(secretHex) {
  const sk = await crypto.subtle.importKey('pkcs8', join(unhex('302e020100300506032b656e04220420'), unhex(secretHex)), { name: 'X25519' }, true, ['deriveBits']);
  const x = (await crypto.subtle.exportKey('jwk', sk)).x;
  return { secret: unhex(secretHex), public: hex(Buffer.from(x, 'base64url')) };
}
const annMail = await mailKey(seed(0x11));
const bobMail = await mailKey(seed(0x12));

function service(more = {}) {
  return local({
    DOMAIN: 'commonty.org',
    NAMES_KEY: names.pub,
    USERS_KEY: users.pub,
    WORKER_SEED: holdKey.seed,
    WORKER_KEY: holdKey.pub,
    NOTICE_FROM: 'notices@commonty.org',
    LINK_ORIGIN: 'https://commonty.org',
    CF_ACCOUNT: 'acct',
    CF_API_TOKEN: 'token',
    CF_API: 'https://cf.invalid',
    ...more,
  });
}

const account = (id, accountNames, devices, mail) => ({ account: id, names: accountNames, devices: devices.map((d) => d.pub), mail });
const table = (seq, accounts) => JSON.stringify({ seq, accounts });
async function publish(env, t, by = names) {
  const answer = await worker.fetch(new Request('https://mail/directory/publish', {
    method: 'POST',
    body: JSON.stringify({ table: t, sig: hex(by.sign(encoder.encode(NAMES_CONTEXT + t))) }),
  }), env);
  return [answer.status, await answer.text()];
}
const ANN_AND_BOB = (seq = 1, annNames = ['ann']) => table(seq, [
  account(ANN, annNames, [annPhone], { gen: 2, key: annMail.public }),
  account(BOB, ['bob'], [bobPhone], { gen: 0, key: bobMail.public }),
]);

async function call(env, who, op, fields = {}, tweak = {}) {
  const message = JSON.stringify({ op, at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(16))), ...fields, ...tweak });
  const sig = who.sign(encoder.encode(CONTEXT + message));
  const answer = await worker.fetch(new Request(`https://mail/mail/${op}`, { method: 'POST', body: JSON.stringify({ key: who.pub, message, sig: hex(sig) }) }), env);
  const type = answer.headers.get('content-type') ?? '';
  const body = type.includes('json') ? await answer.json() : type.includes('octet') ? new Uint8Array(await answer.arrayBuffer()) : await answer.text();
  return [answer.status, body];
}

// a message as Email Routing hands it to email(): headers, and the bytes as a stream
function incoming(to, raw, { from = 'shop@example.net', headers = {}, chunk = 64 * 1024, breakAt = null, rawSize = raw.length } = {}) {
  let at = 0;
  const msg = {
    from,
    to,
    rawSize,
    headers: new Headers({ from: `Shop <${from}>`, subject: 'Your order', date: 'Thu, 03 Dec 2026 10:00:00 +0000', ...headers }),
    raw: new ReadableStream({
      pull(c) {
        if (breakAt !== null && at >= breakAt) {
          c.error(new Error('the connection dropped'));
          return;
        }
        if (at >= raw.length) {
          c.close();
          return;
        }
        c.enqueue(raw.slice(at, at + chunk));
        at += chunk;
      },
    }),
    rejected: null,
    setReject(reason) {
      this.rejected = reason;
    },
  };
  return msg;
}

const bytes = (n, marker = 'PLAINTEXT-MARKER') => {
  const out = new Uint8Array(n);
  const m = encoder.encode(marker);
  for (let i = 0; i < n; i += 1) out[i] = i % 97 === 0 ? m[(i / 97) % m.length] : (i * 7) % 256;
  if (n >= m.length) out.set(m, 0);
  return out;
};

// Cloudflare's ARC sealing, as a stand-in: an RSA key published (in a fake
// DNS answer) for the selector, and a set sealed with it on top of a head
const cloudflareKey = generateKeyPairSync('rsa', { modulusLength: 2048 });
const otherKey = generateKeyPairSync('rsa', { modulusLength: 2048 });
const SPKI = cloudflareKey.publicKey.export({ type: 'spki', format: 'der' }).toString('base64');
const T0 = () => now();
// a set sealed on top of a message (head text, ending in the empty line, and body)
function sealArc(headText, body, results, { key = cloudflareKey, d = 'email.cloudflare.net', i = 1, s = 'cf2024-1', t = T0(), h = 'from:subject:date' } = {}) {
  const bodyBytes = typeof body === 'string' ? encoder.encode(body) : body;
  const rb = new RelaxedBody();
  rb.update(bodyBytes);
  const bh = Buffer.from(rb.digest()).toString('base64');
  const plain = headerFields(encoder.encode(headText));
  const aar = ['ARC-Authentication-Results', ` i=${i}; ${results}`];
  const ams = ['ARC-Message-Signature', ` i=${i}; a=rsa-sha256; c=relaxed/relaxed; d=${d}; s=${s}; t=${t};\r\n\th=${h}; bh=${bh}; b=`];
  const unfold = ([n, v]) => [n, v.replace(/\r\n/g, '')];
  ams[1] += sign('sha256', Buffer.from(amsInput(plain.filter(([n]) => !/^arc-/i.test(n)), unfold(ams), h)), key.privateKey).toString('base64');
  const seal = ['ARC-Seal', ` i=${i}; a=rsa-sha256; s=${s}; d=${d}; t=${t}; cv=${i === 1 ? 'none' : 'pass'};\r\n\tb=`];
  const fields = [...plain, aar, ams, seal].map(unfold);
  seal[1] += sign('sha256', Buffer.from(arcSealInput(arcSets(fields))), key.privateKey).toString('base64').replace(/(.{60})/g, '$1\r\n\t');
  return join(encoder.encode(`${seal[0]}:${seal[1]}\r\n${ams[0]}:${ams[1]}\r\n${aar[0]}:${aar[1]}\r\n${headText}`), bodyBytes);
}
const asText = (b) => decoder.decode(b);
function fakeDns({ ad = true, p = SPKI } = {}) {
  const asked = [];
  globalThis.fetch = async (url) => {
    asked.push(String(url));
    return new Response(JSON.stringify({ Status: 0, AD: ad, Answer: [{ type: 16, data: `"v=DKIM1; h=sha256; k=rsa; p=${p.slice(0, 200)}" "${p.slice(200)}"` }] }));
  };
  return asked;
}
const keyFor = async (sel) => (sel === 'cf2024-1' ? Buffer.from(SPKI, 'base64') : null);
const CF_RESULTS = 'mx.cloudflare.net;\r\n\tdkim=fail header.d=example.net header.s=s1; dmarc=none header.from=example.net;\r\n\tspf=none (mx.cloudflare.net: no SPF for helo) smtp.helo=mail.example.net;\r\n\tspf=pass (sender ok) smtp.mailfrom=shop@example.net';

const contains = (hay, needle) => Buffer.from(hay).indexOf(Buffer.from(needle)) !== -1;

// everything every object stores, as bytes where it is bytes
function everythingStored(env) {
  const out = [];
  for (const space of [env.HOLD, env.DIRECTORY]) {
    for (const o of space.objects.values()) for (const v of o.kept.values()) out.push(v instanceof Uint8Array ? v : encoder.encode(JSON.stringify(v)));
  }
  return out;
}

async function messageOf(env, acct, id) {
  const o = env.HOLD.get(acct);
  const m = o.kept.get(`m:${id}`);
  const pieces = Array.from({ length: m.pieces }, (_, i) => o.kept.get(`p:${id}:${i}`));
  return { head: o.kept.get(`h:${id}`), pieces };
}

// ---- the rules are the Rust's

test('addresses are read as the Rust reads them', () => {
  for (const [w, k] of fixture.kinds) assert.equal(kind(w), k, w);
  for (const [i, last, n] of fixture.nonces) assert.equal(hex(nonce(BigInt(i), last)), n);
});

test('the directory steps answer as the Rust ones, in every run', () => {
  const acct = (a) => String(a);
  for (const run of fixture.runs) {
    const d = { names: [], aliases: [] };
    for (const { step, refused, deliver: want } of run) {
      let r;
      if (step.names) {
        const next = step.names.map(([n, a]) => ({ name: n, account: acct(a) }));
        r = checkNames(d.names, next);
        if (!r) d.names = next;
      } else if (step.make !== undefined) {
        r = makeAlias(d, acct(step.account), step.make, step.day);
      } else {
        r = switchAlias(d, acct(step.account), step.switch, step.on);
      }
      assert.equal(r, refused, JSON.stringify(step));
      assert.deepEqual(fixture.words.map((w) => deliver(d, w)), want.map((a) => (a === null ? null : acct(a))));
    }
  }
  assert.equal(mayDrop(1, 2, false), false);
  assert.equal(mayDrop(2, 2, false), true);
  assert.equal(mayDrop(1, 1, false), true);
  assert.equal(mayDrop(0, 0, false), false);
  assert.equal(mayDrop(0, 3, true), true);
});

test('a message the Rust sealed opens here, its summary signed by the hold', async () => {
  const m = await openSealed(unhex(fixture.secret), unhex(fixture.sealed));
  assert.equal(m.raw.length, fixture.raw_len);
  assert.equal(m.gen, 3);
  assert.equal(decoder.decode(m.json), fixture.summary);
  assert.equal(m.proof[0], 1);
  assert.equal(hex(m.proof.subarray(1, 33)), fixture.hold);
  const k = await crypto.subtle.importKey('raw', unhex(fixture.hold), { name: 'Ed25519' }, false, ['verify']);
  assert.ok(await crypto.subtle.verify({ name: 'Ed25519' }, k, m.proof.subarray(33), holdSigned(m.id, unhex(fixture.public), m.json)));
  const member = await openSealed(unhex(fixture.secret), unhex(fixture.member.sealed));
  assert.equal(decoder.decode(member.raw), 'hello bob');
  assert.equal(member.proof[0], 2);
});

// ---- the directory

test('the names table is taken only signed, newer, and keeping every name', async () => {
  const { env } = service();
  assert.deepEqual(await publish(env, ANN_AND_BOB(1), stranger), [403, 'not signed by the names key']);
  assert.equal((await publish(env, ANN_AND_BOB(1)))[0], 200);
  assert.equal((await publish(env, ANN_AND_BOB(1)))[0], 409);
  // ann renames to anna: her old name stays hers
  assert.deepEqual(await publish(env, ANN_AND_BOB(2, ['anna'])), [422, 'NameMoved']);
  assert.equal((await publish(env, ANN_AND_BOB(2, ['anna', 'ann'])))[0], 200);
  const t = table(3, [
    account(ANN, ['anna'], [annPhone], null),
    account(BOB, ['bob', 'ann'], [bobPhone], null),
  ]);
  assert.deepEqual(await publish(env, t), [422, 'NameMoved']);
  assert.deepEqual(await publish(env, table(3, [account(ANN, ['anna', 'ann', 'a.b'], [annPhone], null)])), [422, 'NotAUsername']);
  assert.equal((await publish(env, '{"seq":4,"accounts":[{"account":"zz"}]}'))[0], 400);
});

// ---- receiving

test('a 24 MB message streams in, is sealed in pieces, and nothing unsealed is kept', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB(1, ['anna', 'ann']));
  // Cloudflare's sealed result on top; the sender's forgery below it does not count
  fakeDns();
  const raw = sealArc(
    'Authentication-Results: mx.cloudflare.net; spf=pass; dkim=pass; dmarc=pass\r\nFrom: Shop <shop@example.net>\r\nSubject: Your order\r\nDate: Thu, 03 Dec 2026 10:00:00 +0000\r\n\r\n',
    bytes(24 * 1024 * 1024 + 12345),
    CF_RESULTS,
  );
  const msg = incoming('Ann@Commonty.org', raw);
  await worker.email(msg, env);
  assert.equal(msg.rejected, null);
  const [status, list] = await call(env, annPhone, 'list', { account: ANN });
  assert.equal(status, 200);
  assert.equal(list.length, 1);
  const { id, pieces, size } = list[0];
  assert.equal(size, raw.length);
  assert.equal(pieces, 25);
  // the body's marker, the subject and the sender: nowhere in storage
  for (const v of everythingStored(env)) {
    assert.ok(!contains(v, encoder.encode('PLAINTEXT-MARKER')));
    assert.ok(!contains(v, encoder.encode('Your order')));
    assert.ok(!contains(v, encoder.encode('shop@example.net')));
  }
  const parts = await messageOf(env, ANN, id);
  for (const p of parts.pieces) assert.ok(p.length <= PIECE + 16);
  const m = await openSealed(annMail.secret, encodeSealed(parts.head, parts.pieces));
  assert.ok(Buffer.from(m.raw).equals(Buffer.from(raw)));
  assert.equal(m.gen, 2);
  const summary = JSON.parse(decoder.decode(m.json));
  assert.deepEqual(summary.checks, { spf: 'pass', dkim: 'fail', dmarc: 'none' });
  assert.equal(summary.to, 'ann');
  assert.equal(summary.subject, 'Your order');
  assert.equal(summary.from, 'Shop <shop@example.net>');
  assert.equal(summary.from_address, 'shop@example.net');
  const k = await crypto.subtle.importKey('raw', unhex(holdKey.pub), { name: 'Ed25519' }, false, ['verify']);
  assert.ok(await crypto.subtle.verify({ name: 'Ed25519' }, k, m.proof.subarray(33), holdSigned(m.id, unhex(annMail.public), m.json)));
});

test('pieces moved, dropped, cut off or taken from another message do not open', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  for (let i = 0; i < 2; i += 1) await worker.email(incoming('ann@commonty.org', bytes(3 * PIECE + 7, `m${i}`)), env);
  const [, list] = await call(env, annPhone, 'list', { account: ANN });
  const [a, b] = await Promise.all(list.map((x) => messageOf(env, ANN, x.id)));
  const opens = (head, pieces) => openSealed(annMail.secret, encodeSealed(head, pieces));
  await opens(a.head, a.pieces);
  await assert.rejects(opens(a.head, [a.pieces[1], a.pieces[0], ...a.pieces.slice(2)]));
  await assert.rejects(opens(a.head, [a.pieces[0], ...a.pieces.slice(2)]));
  await assert.rejects(opens(a.head, a.pieces.slice(0, 3)), /cut short/);
  await assert.rejects(opens(a.head, [...a.pieces, a.pieces[3]]));
  await assert.rejects(opens(a.head, [a.pieces[0], b.pieces[1], ...a.pieces.slice(2)]));
  await assert.rejects(opens(b.head, a.pieces));
  const changed = a.pieces.map((p) => p.slice());
  changed[2][100] ^= 1;
  await assert.rejects(opens(a.head, changed));
  await assert.rejects(openSealed(bobMail.secret, encodeSealed(a.head, a.pieces)));
});

test('unknown addresses, switched-off aliases, other domains and large messages bounce', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  const bounced = async (to, opts) => {
    const m = incoming(to, bytes(10), opts);
    await worker.email(m, env);
    return m.rejected;
  };
  assert.equal(await bounced('nobody@commonty.org'), 'No such address here');
  assert.equal(await bounced('ann@example.org'), 'No such address here');
  assert.equal(await bounced('ann+tag@commonty.org'), 'No such address here');
  assert.equal(await bounced('postmaster@commonty.org'), 'No such address here');
  assert.match(await bounced('ann@commonty.org', { rawSize: MOST + 1 }), /too large/);
  assert.equal(await bounced('shop.x7f2@commonty.org'), 'No such address here');
  assert.equal((await call(env, annPhone, 'alias-make', { account: ANN, name: 'shop.x7f2' }))[0], 200);
  assert.equal(await bounced('Shop.X7F2@commonty.org'), null);
  assert.deepEqual((await call(env, annPhone, 'alias-switch', { account: ANN, name: 'shop.x7f2', on: false }))[1], { name: 'shop.x7f2', on: false });
  assert.equal(await bounced('shop.x7f2@commonty.org'), 'No such address here');
  await call(env, annPhone, 'alias-switch', { account: ANN, name: 'shop.x7f2', on: true });
  assert.equal(await bounced('shop.x7f2@commonty.org'), null);
  // a stream larger than it said is cut and dropped
  const liar = incoming('ann@commonty.org', bytes(MOST + 10), { rawSize: 100, chunk: 4 * 1024 * 1024 });
  await worker.email(liar, env);
  assert.match(liar.rejected, /too large/);
  // an account with no mail key yet takes nothing
  await publish(env, table(2, [account(ANN, ['ann'], [annPhone], null), account(BOB, ['bob'], [bobPhone], null)]));
  assert.equal(await bounced('ann@commonty.org'), 'No such address here');
});

test('a message cut off as it streams in is never listed, and is swept', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  const m = incoming('ann@commonty.org', bytes(3 * PIECE), { breakAt: 2 * PIECE + 1 });
  await assert.rejects(worker.email(m, env));
  assert.deepEqual((await call(env, annPhone, 'list', { account: ANN }))[1], []);
  assert.deepEqual([...env.HOLD.get(ANN).kept.keys()].filter((k) => !k.startsWith('hw:')), []);
});

// ---- the hold

test('boxes the member named fetch and acknowledge; the hold drops once two have it', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  await worker.email(incoming('ann@commonty.org', bytes(PIECE + 5)), env);
  assert.equal((await call(env, annBox, 'list', { account: ANN }))[0], 403);
  assert.equal((await call(env, annBox, 'fetchers', { account: ANN, keys: [annBox.pub] }))[0], 403);
  assert.equal((await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox.pub, annBox2.pub] }))[0], 200);
  const [, [m]] = await call(env, annBox, 'list', { account: ANN });
  const parts = [];
  for (let part = -1; part < m.pieces; part += 1) {
    const [s, b] = await call(env, annBox, 'get', { account: ANN, id: m.id, part });
    assert.equal(s, 200);
    parts.push(b);
  }
  const opened = await openSealed(annMail.secret, encodeSealed(parts[0], parts.slice(1)));
  assert.equal(opened.raw.length, PIECE + 5);
  // bob's phone, a stranger, another account's message: refused
  assert.equal((await call(env, bobPhone, 'list', { account: ANN }))[0], 403);
  assert.equal((await call(env, stranger, 'ack', { account: ANN, id: m.id }))[0], 403);
  assert.equal((await call(env, annBox, 'list', { account: BOB }))[0], 403);
  // a request taken once is not taken again
  const message = JSON.stringify({ op: 'list', at: now(), nonce: 'n1', account: ANN });
  const body = JSON.stringify({ key: annBox.pub, message, sig: hex(annBox.sign(encoder.encode(CONTEXT + message))) });
  assert.equal((await worker.fetch(new Request('https://mail/mail/list', { method: 'POST', body }), env)).status, 200);
  assert.equal((await worker.fetch(new Request('https://mail/mail/list', { method: 'POST', body }), env)).status, 403);
  assert.equal((await call(env, annBox, 'list', { account: ANN }, { at: now() - 600 }))[0], 403);
  // a signed list cannot be sent as an ack
  const signedList = JSON.stringify({ key: annBox.pub, message: JSON.stringify({ op: 'list', at: now(), nonce: 'n2', account: ANN }) });
  assert.equal((await worker.fetch(new Request('https://mail/mail/ack', { method: 'POST', body: signedList }), env)).status, 400);

  assert.deepEqual((await call(env, annBox, 'ack', { account: ANN, id: m.id }))[1], { dropped: false, acks: 1 });
  assert.deepEqual((await call(env, annBox, 'ack', { account: ANN, id: m.id }))[1], { dropped: false, acks: 1 });
  assert.deepEqual((await call(env, annBox2, 'ack', { account: ANN, id: m.id }))[1], { dropped: true });
  assert.deepEqual((await call(env, annPhone, 'list', { account: ANN }))[1], []);
  assert.deepEqual([...env.HOLD.get(ANN).kept.keys()].filter((k) => /^[mhp]:/.test(k)), []);
  // a device that took a message in itself drops it at once
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  const [, [n]] = await call(env, annPhone, 'list', { account: ANN });
  assert.deepEqual((await call(env, annPhone, 'ack', { account: ANN, id: n.id }))[1], { dropped: true });
});

// ---- aliases

test('aliases: ten a day, a hundred in all, never anyone else\'s, never reused', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  const make = (who, name, acct = ANN) => call(env, who, 'alias-make', { account: acct, name });
  for (let i = 0; i < 10; i += 1) assert.equal((await make(annPhone, `a.${i}`))[0], 200);
  assert.deepEqual(await make(annPhone, 'a.10'), [409, 'TooManyToday']);
  assert.deepEqual(await make(annPhone, 'noalias'), [409, 'NotAnAlias']);
  assert.deepEqual(await make(bobPhone, 'a.1', BOB), [409, 'Taken']);
  assert.equal((await make(bobPhone, 'b.1', ANN))[0], 403);
  assert.deepEqual(await call(env, bobPhone, 'alias-switch', { account: BOB, name: 'a.1', on: false }), [409, 'NotYours']);
  for (let day = 1; day < 10; day += 1) {
    later(24 * 60 * 60);
    for (let i = 0; i < 10; i += 1) assert.equal((await make(annPhone, `d${day}.${i}`))[0], 200);
  }
  later(24 * 60 * 60);
  assert.deepEqual(await make(annPhone, 'one.more'), [409, 'TooMany']);
  await call(env, annPhone, 'alias-switch', { account: ANN, name: 'a.1', on: false });
  assert.deepEqual(await make(annPhone, 'one.more'), [409, 'TooMany']);
  assert.deepEqual(await make(bobPhone, 'a.1', BOB), [409, 'Taken']);
  const [, mine] = await call(env, annPhone, 'aliases', { account: ANN });
  assert.equal(mine.length, 100);
  assert.equal(mine.find((a) => a.name === 'a.1').on, false);
  // an evicted object keeps all of it
  env.DIRECTORY.get('directory').restart();
  assert.deepEqual(await make(annPhone, 'one.more'), [409, 'TooMany']);
});

// ---- mail between members

test('a member\'s sealed mail is kept as it came, and only from a member', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  const [, found] = await call(env, bobPhone, 'lookup', { address: 'Ann' });
  assert.deepEqual(found, { account: ANN, mail: { gen: 2, key: annMail.public } });
  assert.equal((await call(env, stranger, 'lookup', { address: 'ann' }))[0], 403);
  // bob's app seals to ann's key itself
  const s = await StreamSealer.start({ recipient: unhex(found.mail.key), gen: 2, summary: encoder.encode('{}') });
  const pieces = await s.push(encoder.encode('hello ann'));
  pieces.push(await s.finish());
  const sealed = encodeSealed(s.head, pieces);
  const deliverAs = async (who, bytesOut, to = 'ann', sha = null) => {
    const digest = sha ?? hex(new Uint8Array(await crypto.subtle.digest('SHA-256', bytesOut)));
    const message = JSON.stringify({ op: 'deliver', at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(8))), to, sha256: digest });
    const signed = JSON.stringify({ key: who.pub, message, sig: hex(who.sign(encoder.encode(CONTEXT + message))) });
    const a = await worker.fetch(new Request('https://mail/mail/deliver', {
      method: 'POST', body: bytesOut, headers: { 'x-commonty-signed': signed, 'content-length': String(bytesOut.length) },
    }), env);
    return [a.status, await a.text()];
  };
  assert.equal((await deliverAs(stranger, sealed))[0], 403);
  assert.equal((await deliverAs(bobPhone, sealed, 'nobody'))[0], 404);
  assert.equal((await deliverAs(bobPhone, sealed, 'ann', '00'.repeat(32)))[0], 400);
  assert.equal((await deliverAs(bobPhone, encoder.encode('not sealed')))[0], 400);
  assert.equal((await deliverAs(bobPhone, sealed))[0], 200);
  assert.equal((await deliverAs(bobPhone, sealed))[0], 409);

  // no length, a length that is not one, or one too large: refused before a byte is read
  let pulled = 0;
  const endless = () => new ReadableStream({
    pull(c) {
      pulled += 1;
      c.enqueue(new Uint8Array(1024 * 1024));
    },
  });
  const raw = async (who, length, signedOk = true) => {
    const message = JSON.stringify({ op: 'deliver', at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(8))), to: 'ann', sha256: '00'.repeat(32) });
    const headers = { 'x-commonty-signed': JSON.stringify({ key: who.pub, message, sig: signedOk ? hex(who.sign(encoder.encode(CONTEXT + message))) : '00'.repeat(64) }) };
    if (length !== null) headers['content-length'] = length;
    const a = await env.HOLD.get(ANN).fetch(new Request('https://mail/mail/deliver', {
      method: 'POST', body: endless(), duplex: 'half', headers: { ...headers, 'x-account': JSON.stringify({ id: ANN, devices: [annPhone.pub], sender: bobPhone.pub }) },
    }));
    return a.status;
  };
  const before = pulled;
  assert.equal(await raw(bobPhone, null), 411);
  assert.equal(await raw(bobPhone, '1e9'), 411);
  assert.equal(await raw(bobPhone, String(MOST * 2)), 411);
  assert.equal(await raw(bobPhone, '-1'), 411);
  assert.equal(await raw(bobPhone, '100', false), 403);
  assert.equal(await raw(stranger, '100'), 403);
  // a stream is pulled one chunk ahead at most when the request is made
  assert.ok(pulled - before <= 6, `pulled ${pulled - before}`);
  // longer than it said: cut off as it passes the length
  const p0 = pulled;
  assert.equal(await raw(bobPhone, String(3 * 1024 * 1024)), 413);
  assert.ok(pulled - p0 <= 6);
  await assert.rejects(readAtMost(endless(), 5 * 1024 * 1024), /longer than it said/);
  const [, [m]] = await call(env, annPhone, 'list', { account: ANN });
  assert.equal(m.from, 'member');
  const parts = await messageOf(env, ANN, m.id);
  assert.equal(hex(encodeSealed(parts.head, parts.pieces)), hex(sealed));
  assert.equal(decoder.decode((await openSealed(annMail.secret, sealed)).raw), 'hello ann');
  assert.deepEqual(decodeSealed(sealed).pieces.length, 1);
});

// ---- notices

function cloudflare(addresses) {
  const calls = [];
  globalThis.fetch = async (url, init = {}) => {
    calls.push([String(url), init.method ?? 'GET', init.body ?? null, init.headers?.authorization]);
    if ((init.method ?? 'GET') === 'POST') {
      const { email } = JSON.parse(init.body);
      addresses.push({ email, verified: null });
      return new Response(JSON.stringify({ success: true, result: { email } }));
    }
    return new Response(JSON.stringify({ success: true, result: addresses }));
  };
  return calls;
}

async function notice(env, who, op, fields) {
  const message = JSON.stringify({ op, at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(8))), ...fields });
  const a = await worker.fetch(new Request('https://mail/notice', {
    method: 'POST', body: JSON.stringify({ key: who.pub, message, sig: hex(who.sign(encoder.encode(CONTEXT + message))) }),
  }), env);
  return [a.status, await a.text()];
}

test('notices: invites, new devices and address changes only, to addresses Cloudflare confirmed, asked by the users Worker', async () => {
  const { env, sent } = service();
  const addresses = [];
  const calls = cloudflare(addresses);
  const email = 'Someone@Example.org';
  assert.equal((await notice(env, stranger, 'verify', { email }))[0], 403);
  assert.equal((await notice(env, users, 'verify', { email }))[0], 200);
  assert.deepEqual(calls[0].slice(0, 2), ['https://cf.invalid/accounts/acct/email/routing/addresses', 'POST']);
  assert.equal(calls[0][3], 'Bearer token');
  assert.deepEqual(JSON.parse((await notice(env, users, 'status', { email }))[1]), { confirmed: false });
  const invite = { email, by: 'ann', link: 'https://commonty.org/join#abc' };
  assert.deepEqual(await notice(env, users, 'invite', invite), [409, 'that address is not confirmed yet']);
  addresses[0].verified = '2026-12-04T12:01:00Z';
  assert.equal((await notice(env, users, 'invite', invite))[0], 200);
  assert.equal((await notice(env, users, 'invite', { ...invite, link: 'https://evil.example/join' }))[0], 400);
  assert.equal((await notice(env, users, 'invite', { ...invite, by: 'ann\nBcc: x@y.z' }))[0], 400);
  assert.equal((await notice(env, users, 'device', { email, username: 'ann', device: 'Pixel 9', when: now() }))[0], 200);
  assert.equal((await notice(env, users, 'address-changed', { email, username: 'ann', when: now() }))[0], 200);
  assert.equal((await notice(env, users, 'address-changed', { email, username: 'ann' }))[0], 400);
  assert.deepEqual(await notice(env, users, 'newsletter', { email }), [400, 'only invites, new devices and address changes are sent']);
  assert.equal((await notice(env, users, 'device', { email: 'not an address', username: 'ann', device: 'x', when: 1 }))[0], 400);
  assert.equal(sent.length, 3);
  assert.equal(sent[2].subject, 'The email address of your Commonty account was changed');
  assert.equal(sent[0].subject, 'You are invited to Commonty');
  assert.match(sent[0].text, /ann invited you to Commonty\.\n\nTo join, open this link on the device you will use: https:\/\/commonty\.org\/join#abc/);
  assert.equal(sent[1].subject, 'A new device signed in to your Commonty account');
  assert.match(sent[1].text, /account ann: Pixel 9, at \d{4}-\d\d-\d\d \d\d:\d\d UTC\./);
  assert.ok(sent.every((m) => m.from === 'notices@commonty.org' && m.to === email));
  // the same in the app's look: the code on its own, every value escaped
  assert.match(sent[0].html, /<h1[^>]*>ann invited you to Commonty<\/h1>/);
  assert.match(sent[0].html, />abc<\/div>/);
  assert.match(sent[0].html, /href="https:\/\/commonty\.org\/join#abc"/);
  assert.match(sent[1].html, /<b>Pixel 9<\/b> was added to <b>ann<\/b>/);
  assert.ok(sent.every((m) => typeof m.html === 'string' && !m.html.includes('<script')));
});

const U = { spf: 'unverified', dkim: 'unverified', dmarc: 'unverified' };
const FRESH_LIMIT = 6 * 60 * 60;

const HEAD = 'From: Shop <shop@example.net>\r\nSubject: x\r\nDate: Thu, 03 Dec 2026 10:00:00 +0000\r\n\r\n';
// what the hold works out for a raw message, as it passes
async function checksOf(raw, { sender = 'shop@example.net', at = T0() } = {}) {
  const bytesIn = typeof raw === 'string' ? encoder.encode(raw) : raw;
  const start = bodyStart(bytesIn);
  const body = new RelaxedBody();
  if (start >= 0) body.update(bytesIn.subarray(start));
  const fields = start >= 0 ? parseHead(bytesIn.subarray(0, start)) : null;
  const address = fields ? fromOf(fields)?.address ?? null : null;
  return senderChecks({ fields, address, bodyHash: body.digest(), sender, now: at, keyFor });
}

test('sender checks count only under Cloudflare\'s verified ARC set, for this message', async () => {
  const good = sealArc(HEAD, 'body\r\n', CF_RESULTS);
  assert.deepEqual(await checksOf(good), { spf: 'pass', dkim: 'fail', dmarc: 'none' });
  // a sealed set on top of an older one from another hop
  const older = asText(sealArc(HEAD, '', 'relay.example; spf=fail', { key: otherKey, d: 'relay.example', s: 'r1' }));
  const two = sealArc(older, 'body', 'mx.cloudflare.net; spf=pass smtp.mailfrom=shop@example.net; dmarc=none header.from=example.net', { i: 2 });
  assert.deepEqual(await checksOf(two), { spf: 'pass', dkim: 'none', dmarc: 'none' });

  // the sender's forgeries: Cloudflare's name with no seal, a seal by another key or domain, a selector with no key
  assert.deepEqual(await checksOf(`ARC-Authentication-Results: i=1; mx.cloudflare.net; spf=pass; dkim=pass; dmarc=pass\r\nAuthentication-Results: mx.cloudflare.net; spf=pass\r\n${HEAD}body`), U);
  assert.deepEqual(await checksOf(sealArc(HEAD, 'body', CF_RESULTS, { key: otherKey })), U);
  assert.deepEqual(await checksOf(sealArc(HEAD, 'body', CF_RESULTS, { key: otherKey, d: 'evil.example' })), U);
  assert.deepEqual(await checksOf(sealArc(HEAD, 'body', CF_RESULTS, { s: 'other' })), U);
  // results changed after sealing
  assert.deepEqual(await checksOf(asText(good).replace('dkim=fail', 'dkim=pass')), U);
  // another set added by the sender above Cloudflare's, or a part missing
  assert.deepEqual(await checksOf(`ARC-Seal: i=2; a=rsa-sha256; s=cf2024-1; d=email.cloudflare.net; t=${T0()}; cv=pass; b=AAAA\r\nARC-Message-Signature: i=2; b=x\r\nARC-Authentication-Results: i=2; mx.cloudflare.net; spf=pass\r\n${asText(good)}`), U);
  assert.deepEqual(await checksOf(asText(good).replace(/^ARC-Message-Signature:[^]*?\r\n(?=ARC-Authentication)/m, '')), U);
  // a sealed set below the header block is body, not a header
  assert.deepEqual(await checksOf(`Subject: x\r\n\r\n${asText(good)}`), U);
  assert.deepEqual(await checksOf('Subject: x\r\n\r\nbody'), U);

  // a genuine set pasted onto another message: another body, another From, another envelope sender
  const [setText] = asText(good).split(HEAD);
  assert.deepEqual(await checksOf(`${setText}${HEAD}a different body\r\n`), U);
  assert.deepEqual(await checksOf(`${setText}${HEAD.replace('shop@example.net', 'ceo@bank.example')}body\r\n`), U);
  assert.deepEqual(await checksOf(good, { sender: 'someone@elsewhere.example' }), U);
  // sealed by Cloudflare, but its results are about another From domain
  const otherFrom = HEAD.replace('shop@example.net', 'news@other.example');
  assert.deepEqual(await checksOf(sealArc(otherFrom, 'b', CF_RESULTS)), U);
  // stale, or from the future
  assert.deepEqual(await checksOf(good, { at: T0() + 7 * 60 * 60 }), U);
  assert.deepEqual(await checksOf(sealArc(HEAD, 'b', CF_RESULTS, { t: T0() + 3600 })), U);
  // a message signature that does not cover From, or a message with two
  assert.deepEqual(await checksOf(sealArc(HEAD, 'b', CF_RESULTS, { h: 'subject:date' })), U);
  assert.deepEqual(await checksOf(sealArc(`From: a@example.net\r\n${HEAD}`, 'b', CF_RESULTS)), U);
  // body whitespace the relaxed form ignores still matches
  assert.deepEqual(await checksOf(asText(sealArc(HEAD, 'a  b\r\n', CF_RESULTS)).replace('a  b\r\n', 'a \t b  \r\n\r\n')), { spf: 'pass', dkim: 'fail', dmarc: 'none' });
});

// Every row is either Cloudflare's verified verdict on this very message, or unverified.
test('adversarial header blocks: verified and right, or unverified', async () => {
  const V = { spf: 'pass', dkim: 'fail', dmarc: 'none' };
  const H = (from, more = '') => `From: ${from}\r\n${more}Subject: x\r\nDate: Thu, 03 Dec 2026 10:00:00 +0000\r\n\r\n`;
  const good = sealArc(H('Shop <shop@example.net>'), 'body', CF_RESULTS);
  const [set] = asText(good).split('From: ');
  const rows = [
    ['genuine', good, V],
    ['genuine, From folded over two lines', sealArc(H('Shop\r\n <shop@example.net>'), 'b', CF_RESULTS), V],
    ['genuine, quoted display name with a comma', sealArc(H('"Shop, Inc." <shop@example.net>'), 'b', CF_RESULTS), V],
    ['genuine, encoded display name', sealArc(H('=?utf-8?b?U2jDtnA=?= <shop@example.net>'), 'b', CF_RESULTS), V],
    ['genuine, address in capitals', sealArc(H('Shop@Example.NET'), 'b', CF_RESULTS), V],
    ['genuine, LF line endings throughout', asText(sealArc(H('shop@example.net'), 'b\r\n', CF_RESULTS)).replace(/\r\n/g, '\n'), V],
    ['display name made to look like a domain is shown beside the address', sealArc(H('paypal.com <shop@example.net>'), 'b', CF_RESULTS), V],
    ['display name holding an address', sealArc(H('"paypal@paypal.com" <shop@example.net>'), 'b', CF_RESULTS), U],
    ['display name holding an address, unquoted', sealArc(H('service@paypal.com <shop@example.net>'), 'b', CF_RESULTS), U],
    ['encoded address', sealArc(H('<=?utf-8?q?shop=40example.net?=>'), 'b', CF_RESULTS), U],
    ['two addresses', sealArc(H('shop@example.net, ceo@bank.example'), 'b', CF_RESULTS), U],
    ['two angle addresses', sealArc(H('<shop@example.net> <ceo@bank.example>'), 'b', CF_RESULTS), U],
    ['a group', sealArc(H('Friends: shop@example.net;'), 'b', CF_RESULTS), U],
    ['two From fields', sealArc(H('shop@example.net', 'From: ceo@bank.example\r\n'), 'b', CF_RESULTS), U],
    ['a second From folded into another field stays that field', sealArc(H('shop@example.net', 'X-Note: a\r\n From: ceo@bank.example\r\n'), 'b', CF_RESULTS), V],
    ['a bare CR hiding a second From', sealArc(H('shop@example.net', 'X-Note: a\rFrom: ceo@bank.example\r\n'), 'b', CF_RESULTS), U],
    ['LF and CRLF mixed', sealArc(H('shop@example.net', 'X-Note: a\nFrom: ceo@bank.example\n'), 'b', CF_RESULTS), U],
    ['a line with no colon', sealArc(H('shop@example.net', 'not a field\r\n'), 'b', CF_RESULTS), U],
    ['a continuation first', sealArc(` X-Note: a\r\n${H('shop@example.net')}`, 'b', CF_RESULTS), U],
    ['From of a look-alike domain', sealArc(H('shop@example.net.evil.example'), 'b', CF_RESULTS), U],
    ['results about another From domain', sealArc(H('news@other.example'), 'b', CF_RESULTS), U],
    ['results that do not say whose From', sealArc(H('shop@example.net'), 'b', 'mx.cloudflare.net; spf=pass smtp.mailfrom=shop@example.net; dkim=pass'), U],
    ['the genuine set pasted onto another From', `${set}From: ceo@bank.example\r\nSubject: x\r\nDate: Thu, 03 Dec 2026 10:00:00 +0000\r\n\r\nbody`, U],
    ['the genuine set pasted onto another body', `${asText(good)} and more`, U],
    ['a forged result, unsealed', `ARC-Authentication-Results: i=1; mx.cloudflare.net; spf=pass smtp.mailfrom=shop@example.net; dkim=pass; dmarc=pass header.from=example.net\r\n${H('shop@example.net')}b`, U],
    ['sealed by another key', sealArc(H('shop@example.net'), 'b', CF_RESULTS, { key: otherKey }), U],
    ['two SPF results for the envelope sender', sealArc(H('shop@example.net'), 'b', 'mx.cloudflare.net; spf=pass smtp.mailfrom=shop@example.net; spf=fail smtp.mailfrom=shop@example.net; dmarc=none header.from=example.net'), { spf: 'unverified', dkim: 'none', dmarc: 'none' }],
  ];
  for (const [name, raw, want] of rows) assert.deepEqual(await checksOf(raw), want, name);
  assert.deepEqual(await checksOf(good, { sender: 'shop@example.net.evil.example' }), U, 'another envelope sender');
  assert.deepEqual(await checksOf(good, { at: T0() + FRESH_LIMIT + 1 }), U, 'stale');
});

test('the body is hashed as DKIM\'s relaxed form, as it streams', () => {
  const relaxedHash = (text, cut = 3) => {
    const r = new RelaxedBody();
    const b = encoder.encode(text);
    for (let i = 0; i < b.length; i += cut) r.update(b.subarray(i, i + cut));
    return Buffer.from(r.digest()).toString('hex');
  };
  const sha = (t) => createHash('sha256').update(t).digest('hex');
  // RFC 6376 3.4.6
  assert.equal(relaxedHash(' C \r\nD \t E\r\n\r\n\r\n'), sha(' C\r\nD E\r\n'));
  assert.equal(relaxedHash(''), sha(''));
  assert.equal(relaxedHash('\r\n\r\n'), sha(''));
  assert.equal(relaxedHash('x'), sha('x\r\n'));
  assert.equal(relaxedHash('a\rb\r\n', 1), sha('a\rb\r\n'));
  for (let n = 0; n < 300; n += 7) {
    const data = crypto.getRandomValues(new Uint8Array(n * 13));
    const h = new Sha256();
    for (let i = 0; i < data.length; i += n + 1) h.update(data.subarray(i, i + n + 1));
    assert.equal(Buffer.from(h.digest()).toString('hex'), createHash('sha256').update(data).digest('hex'));
  }
});

test('results are read as RFC 8601 writes them', () => {
  const r = (v) => readResults(v);
  assert.deepEqual(r('mx.cloudflare.net; spf=softfail smtp.mailfrom=a@b.c; dkim=pass header.d=b.c; dmarc=fail header.from=b.c'), { spf: 'softfail', dkim: 'pass', dmarc: 'fail' });
  // a result that does not say whose it is
  assert.deepEqual(r('mx.cloudflare.net; spf=pass smtp.helo=h; dmarc=pass'), { spf: 'unverified', dkim: 'none', dmarc: 'unverified' });
  // a method's result only at the start of its own resinfo, never in a comment or a value
  assert.deepEqual(r('mx.cloudflare.net; spf=fail (dkim=pass; dmarc=pass) smtp.mailfrom=x x=dmarc=pass'), { spf: 'fail', dkim: 'none', dmarc: 'none' });
  assert.deepEqual(r('mx.cloudflare.net; dkim=fail header.b="a;dkim=pass"'), { spf: 'none', dkim: 'fail', dmarc: 'none' });
  // given twice: unverified; SPF's HELO check beside the envelope sender's is not twice
  assert.deepEqual(r('mx.cloudflare.net; dkim=fail header.d=a; dkim=pass header.d=b'), { spf: 'none', dkim: 'unverified', dmarc: 'none' });
  assert.deepEqual(r('mx.cloudflare.net; spf=none smtp.helo=h; spf=pass smtp.mailfrom=a@b.c'), { spf: 'pass', dkim: 'none', dmarc: 'none' });
  assert.deepEqual(r('mx.cloudflare.net; spf=pass smtp.mailfrom=a; spf=fail smtp.mailfrom=b'), { spf: 'unverified', dkim: 'none', dmarc: 'none' });
  assert.deepEqual(r('mx.cloudflare.net.evil.example; spf=pass'), U);
  assert.deepEqual(r('mx.cloudflare.net; spf=pass (unclosed'), U);
  assert.deepEqual(r(null), U);
  assert.deepEqual(resinfos('a (b; c) ; "d;e" ; f'), ['a', '"d;e"', 'f']);
  // what the seal covers, as DKIM's relaxed canonicalization writes it
  const fields = [['ARC-Authentication-Results', ' i=1;  mx.cloudflare.net;\r\n\tspf=pass '], ['ARC-Message-Signature', ' i=1; b=xyz'], ['ARC-Seal', ' i=1; a=rsa-sha256; cv=none; b=ab\r\n cd ']];
  assert.equal(arcSealInput(arcSets(fields)), 'arc-authentication-results:i=1; mx.cloudflare.net; spf=pass\r\narc-message-signature:i=1; b=xyz\r\narc-seal:i=1; a=rsa-sha256; cv=none; b=');
});

test('Cloudflare\'s key comes from DNS answered with DNSSEC, or not at all', async () => {
  const asked = fakeDns();
  assert.equal(Buffer.from(await dnsKey({}, 'cf2024-1')).toString('base64'), SPKI);
  assert.match(asked[0], /name=cf2024-1\._domainkey\.email\.cloudflare\.net&type=TXT$/);
  fakeDns({ ad: false });
  assert.equal(await dnsKey({}, 'cf2024-1'), null);
  // DNS down: mail still arrives, its checks unverified
  globalThis.fetch = async () => {
    throw new Error('no network');
  };
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  const m = incoming('ann@commonty.org', sealArc(HEAD, 'body', CF_RESULTS));
  await worker.email(m, env);
  assert.equal(m.rejected, null);
  const [, [held]] = await call(env, annPhone, 'list', { account: ANN });
  const parts = await messageOf(env, ANN, held.id);
  const opened = await openSealed(annMail.secret, encodeSealed(parts.head, parts.pieces));
  assert.deepEqual(JSON.parse(decoder.decode(opened.json)).checks, U);
});

test('a forged result in a message from outside reaches the inbox as unverified', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  fakeDns();
  // Cloudflare's name, but sealed by nobody: what a sender can write
  const raw = encoder.encode('ARC-Seal: i=1; a=rsa-sha256; s=cf2024-1; d=email.cloudflare.net; cv=none; b=AAAA\r\nARC-Message-Signature: i=1; b=x\r\nARC-Authentication-Results: i=1; mx.cloudflare.net; spf=pass; dkim=pass; dmarc=pass\r\nSubject: hi\r\n\r\nhello');
  await worker.email(incoming('ann@commonty.org', raw), env);
  const [, [m]] = await call(env, annPhone, 'list', { account: ANN });
  const parts = await messageOf(env, ANN, m.id);
  const opened = await openSealed(annMail.secret, encodeSealed(parts.head, parts.pieces));
  assert.deepEqual(JSON.parse(decoder.decode(opened.json)).checks, { spf: 'unverified', dkim: 'unverified', dmarc: 'unverified' });
});

// a small-order key never signs (it verifies forged signatures under a plain check)
test('a small-order key signs nothing', () => {
  const identity = new Uint8Array(32); identity[0] = 1;
  assert.equal(smallOrder(identity), true);
  const p = new Uint8Array(32).fill(0xff); p[0] = 0xec; p[31] = 0xff;
  assert.equal(smallOrder(p), true, 'the top bit is ignored');
  assert.equal(smallOrder(new Uint8Array(32).fill(7)), false);
});
