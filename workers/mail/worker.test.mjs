import assert from 'node:assert/strict';
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { createHash } from 'node:crypto';
import {
  RelaxedBody, Sha256, amsInput, arcSealInput, arcSets, bodyStart, dnsKey, fromOf, headerFields, parseHead, readResults, resinfos, senderChecks,
} from './arc.js';
import { local } from './local.mjs';
import worker, {
  CONTEXT, encodeHead, MOST, MOST_FROM_ONE, MOST_LISTED, MOST_SEALED_HEAD, NAMES_CONTEXT, readAtMost, PIECE, StreamSealer, checkNames, decodeSealed, deliver, encodeSealed, hex, holdSigned, join, kind,
  makeAlias, mayDrop, nonce, openSealed, switchAlias, unhex, smallOrder, verify, canonical,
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
const table = (seq, accounts) => JSON.stringify({ seq, issued: now(), accounts });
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
  assert.equal(mayDrop(2, 2, false), false);
  assert.equal(mayDrop(1, 1, false), false);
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
  // an account with no mail key yet takes nothing for now; a removed one, no device left, for good
  await publish(env, table(2, [account(ANN, ['ann'], [annPhone], null), account(BOB, ['bob'], [], null)]));
  await assert.rejects(bounced('ann@commonty.org'), /no mail key yet/);
  assert.equal(await bounced('bob@commonty.org'), 'No such address here');
  await publish(env, ANN_AND_BOB(3));
  assert.equal(await bounced('ann@commonty.org'), null);
});

test('while the names table is old mail is to come again later, and only what stays true bounces', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  await call(env, annPhone, 'alias-make', { account: ANN, name: 'shop.off' });
  await call(env, annPhone, 'alias-switch', { account: ANN, name: 'shop.off', on: false });
  await call(env, annPhone, 'alias-make', { account: ANN, name: 'shop.on' });
  const sent = async (to) => {
    const m = incoming(`${to}@commonty.org`, bytes(10));
    try {
      await worker.email(m, env);
    } catch (e) {
      assert.equal(m.rejected, null);
      return e.message;
    }
    return m.rejected;
  };
  later(900);
  assert.equal(await sent('ann'), null);
  later(1);
  const old = 'the names table is old';
  // a name may be newer than the table
  assert.deepEqual([await sent('ann'), await sent('shop.on'), await sent('carol')], [old, old, old]);
  assert.deepEqual([await sent('shop.off'), await sent('shop.none')], ['No such address here', 'No such address here']);
  // a ban it states is one, however old
  assert.equal((await publish(env, withPolicy(2, { state: 'export', deadline: now() + 300 })))[0], 200);
  later(901);
  assert.match(await sent('ann'), /not accepting/);
  assert.equal(await sent('bob'), old);
  assert.equal((await publish(env, ANN_AND_BOB(3)))[0], 200);
  assert.deepEqual([await sent('ann'), await sent('carol')], [null, 'No such address here']);
});

test('a guest\'s name takes no mail, sends none and runs no hold', async () => {
  const { env } = service();
  const SAM = seed(0xc1);
  const samPhone = key(seed(9));
  // a table that lists a guest's devices and key is read as the guest's: none
  const t = table(1, [
    account(ANN, ['ann'], [annPhone], { gen: 2, key: annMail.public }),
    account(BOB, ['bob'], [bobPhone], { gen: 0, key: bobMail.public }),
    { ...account(SAM, ['sam', 'sam-old'], [samPhone], { gen: 0, key: bobMail.public }), guest: true },
  ]);
  assert.equal((await publish(env, t))[0], 200);
  const bounced = async (to) => {
    const m = incoming(to, bytes(10));
    await worker.email(m, env);
    return m.rejected;
  };
  // mail from outside to a guest bounces, by its name or an old one
  assert.equal(await bounced('sam@commonty.org'), 'No such address here');
  assert.equal(await bounced('sam-old@commonty.org'), 'No such address here');
  assert.equal(await bounced('ann@commonty.org'), null);
  // a member's lookup finds no address for a guest
  assert.deepEqual((await call(env, bobPhone, 'lookup', { address: 'sam' })), [200, null]);
  // the guest's device looks nothing up, makes no alias, reads no hold
  assert.equal((await call(env, samPhone, 'lookup', { address: 'ann' }))[0], 403);
  assert.equal((await call(env, samPhone, 'alias-make', { account: SAM, name: 'shop.sam1' }))[0], 403);
  assert.equal((await call(env, samPhone, 'list', { account: SAM }))[0], 404);
  // and delivers nothing to a member
  const message = JSON.stringify({ op: 'deliver', at: now(), nonce: 'g1', to: 'ann', sha256: '00'.repeat(32) });
  const signed = JSON.stringify({ key: samPhone.pub, message, sig: hex(samPhone.sign(encoder.encode(CONTEXT + message))) });
  const sent = await worker.fetch(new Request('https://mail/mail/deliver', {
    method: 'POST', body: new Uint8Array(4), headers: { 'x-commonty-signed': signed, 'content-length': '4' },
  }), env);
  assert.equal(sent.status, 403);
  // a member delivering to a guest finds no such address
  const toSam = JSON.stringify({ op: 'deliver', at: now(), nonce: 'g2', to: 'sam', sha256: '00'.repeat(32) });
  const fromBob = JSON.stringify({ key: bobPhone.pub, message: toSam, sig: hex(bobPhone.sign(encoder.encode(CONTEXT + toSam))) });
  const tried = await worker.fetch(new Request('https://mail/mail/deliver', {
    method: 'POST', body: new Uint8Array(4), headers: { 'x-commonty-signed': fromBob, 'content-length': '4' },
  }), env);
  assert.equal(tried.status, 404);
  // a guest's name keeps its place: a later table cannot hand it to anyone else
  const moved = table(2, [
    account(ANN, ['ann', 'sam'], [annPhone], { gen: 2, key: annMail.public }),
    account(BOB, ['bob'], [bobPhone], { gen: 0, key: bobMail.public }),
  ]);
  assert.deepEqual(await publish(env, moved), [422, 'NameMoved']);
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

test('box acknowledgements preserve the incoming queue until device storage handoff', async () => {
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
  assert.deepEqual((await call(env, annBox2, 'ack', { account: ANN, id: m.id }))[1], { dropped: false, acks: 2 });
  assert.equal((await call(env, annPhone, 'list', { account: ANN }))[1].length, 1);
  assert.deepEqual((await call(env, annPhone, 'ack', { account: ANN, id: m.id }))[1], { dropped: true });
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
    // the users Worker signs the table again every few minutes
    await publish(env, ANN_AND_BOB(day + 1));
    for (let i = 0; i < 10; i += 1) assert.equal((await make(annPhone, `d${day}.${i}`))[0], 200);
  }
  later(24 * 60 * 60);
  await publish(env, ANN_AND_BOB(11));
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
  assert.deepEqual(await notice(env, users, 'newsletter', { email }), [400, 'only invites, new devices, address changes, removals, recovery key replacements and closed accounts are sent']);
  assert.equal((await notice(env, users, 'device', { email: 'not an address', username: 'ann', device: 'x', when: 1 }))[0], 400);
  assert.equal(sent.length, 3);
  // a device asked to replace the recovery key: when it takes over, and how to stop it
  assert.equal((await notice(env, users, 'root-ask', { email, username: 'ann', when: now() }))[0], 400);
  assert.equal((await notice(env, users, 'root-ask', { email, username: 'ann', when: now(), until: now() + 604800 }))[0], 200);
  assert.equal(sent[3].subject, 'Is this you?');
  assert.match(sent[3].text, /asked to replace its recovery key/);
  assert.match(sent[3].text, /call it off before then/);
  sent.pop();
  assert.equal(sent[2].subject, 'Is this you?');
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

test('"Is this you?": a removal asked, with a link that only holds it', async () => {
  const { env, sent } = service();
  const addresses = [{ email: 'ann@example.org', verified: '2026-12-04T12:01:00Z' }];
  cloudflare(addresses);
  const email = 'ann@example.org';
  const ask = { email, username: 'ann', way: 'device', asker: 'device', when: now(), until: now() + 86400, hold: 'AbC_-9' };
  assert.equal((await notice(env, users, 'removal', ask))[0], 200);
  assert.equal(sent[0].subject, 'Is this you?');
  assert.match(sent[0].text, /A device signed in to your account asked to remove a device from the account ann/);
  assert.match(sent[0].text, /put it on hold: https:\/\/users\.commonty\.org\/v1\/is-this-you\?t=AbC_-9/);
  assert.match(sent[0].html, /href="https:\/\/users\.commonty\.org\/v1\/is-this-you\?t=AbC_-9"[^>]*>No, it wasn&#39;t me</);
  // the recovery key's ask: no link
  assert.equal((await notice(env, users, 'removal', { ...ask, asker: 'recovery key', hold: null }))[0], 200);
  assert.ok(!sent[1].text.includes('is-this-you') && !sent[1].html.includes('is-this-you'));
  // only a token, never a link of the asker's choosing
  for (const hold of ['https://evil.example/x', 'a b', 'x'.repeat(401), 7]) {
    assert.equal((await notice(env, users, 'removal', { ...ask, hold }))[0], 400);
  }
  assert.equal((await notice(env, users, 'removal', { ...ask, asker: 'admin' }))[0], 400);
  assert.equal((await notice(env, users, 'removal', { ...ask, way: 'x' }))[0], 400);
  assert.equal((await notice(env, stranger, 'removal', ask))[0], 403);
  assert.equal(sent.length, 2);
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

// ---- wakes: "you have mail", and nothing else

import { WAKE, checkSubscription, encrypt, hostRefused, privateAddress, unb64url, vapid } from './push.js';
import { WAKE_EVERY, WAKE_FAILURES } from './worker.js';
const PUSHING = { PUSH_HOSTS: 'up.push.test' };

// a phone's push keys, and how it opens what is pushed to it (RFC 8291)
async function pushDevice(endpoint) {
  const pair = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']);
  const pub = new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey));
  const auth = crypto.getRandomValues(new Uint8Array(16));
  const b64 = (b) => Buffer.from(b).toString('base64url');
  const sub = { endpoint, p256dh: b64(pub), auth: b64(auth) };
  const open = async (body) => {
    const salt = body.subarray(0, 16);
    const idlen = body[20];
    const asPublic = body.subarray(21, 21 + idlen);
    const as = await crypto.subtle.importKey('raw', asPublic, { name: 'ECDH', namedCurve: 'P-256' }, false, []);
    const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: 'ECDH', public: as }, pair.privateKey, 256));
    const h = async (s, ikm, info, n) => new Uint8Array(await crypto.subtle.deriveBits(
      { name: 'HKDF', hash: 'SHA-256', salt: s, info }, await crypto.subtle.importKey('raw', ikm, 'HKDF', false, ['deriveBits']), n * 8));
    const ikm = await h(auth, shared, join(encoder.encode('WebPush: info\0'), pub, asPublic), 32);
    const cek = await h(salt, ikm, encoder.encode('Content-Encoding: aes128gcm\0'), 16);
    const iv = await h(salt, ikm, encoder.encode('Content-Encoding: nonce\0'), 12);
    const k = await crypto.subtle.importKey('raw', cek, 'AES-GCM', false, ['decrypt']);
    const plain = new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-GCM', iv }, k, body.subarray(21 + idlen)));
    assert.equal(plain[plain.length - 1], 2, 'the last record');
    return plain.subarray(0, plain.length - 1);
  };
  return { sub, open };
}

// what the push services were sent; `status` answers each
function fakePush(status = () => 201, ip = '203.0.113.9') {
  const sent = [];
  globalThis.fetch = async (url, init = {}) => {
    const u = new URL(String(url));
    if (u.hostname === 'cloudflare-dns.com') {
      const type = u.searchParams.get('type');
      return new Response(JSON.stringify({ Status: 0, Answer: type === 'A' ? [{ type: 1, data: ip }] : [] }));
    }
    if (u.hostname.endsWith('push.test')) {
      sent.push({ url: u.href, headers: init.headers, body: new Uint8Array(init.body) });
      return new Response(null, { status: status(u.href) });
    }
    // DNS for the sender checks: not answered, so they stay unverified
    return new Response('{}', { status: 500 });
  };
  return sent;
}

test('a device leaves its push address signed; only the account\'s own devices may', async () => {
  const { env } = service(PUSHING);
  await publish(env, ANN_AND_BOB());
  const phone = await pushDevice('https://up.push.test/u/abc');
  assert.equal((await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub }))[0], 200);
  assert.deepEqual(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`), phone.sub);
  // a box the member named fetches mail but leaves no push address; strangers nothing
  await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox.pub] });
  assert.equal((await call(env, annBox, 'push', { account: ANN, subscription: phone.sub }))[0], 403);
  assert.equal((await call(env, bobPhone, 'push', { account: ANN, subscription: phone.sub }))[0], 403);
  assert.equal((await call(env, stranger, 'push', { account: ANN, subscription: phone.sub }))[0], 403);
  // not https, odd keys
  for (const bad of [
    { ...phone.sub, endpoint: 'http://up.push.test/u/abc' },
    { ...phone.sub, endpoint: 'https://user:pw@up.push.test/u' },
    { ...phone.sub, endpoint: `https://up.push.test/${'a'.repeat(1000)}` },
    { ...phone.sub, p256dh: phone.sub.auth },
    { ...phone.sub, auth: phone.sub.p256dh },
    { ...phone.sub, auth: 'not base64!' },
  ]) {
    assert.equal((await call(env, annPhone, 'push', { account: ANN, subscription: bad }))[0], 400, JSON.stringify(bad));
    assert.throws(() => checkSubscription(bad));
  }
  // and taken back
  assert.equal((await call(env, annPhone, 'push', { account: ANN, subscription: null }))[0], 200);
  assert.equal(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`), undefined);
});

test('a subject cut in the middle of a character stays one the app can read', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  const m = incoming('ann@commonty.org', encoder.encode(`From: a@b.cc\r\nSubject: ${'x'.repeat(997)}\u{1F600}yy\r\n\r\nhi`));
  await worker.email(m, env);
  const [, [{ id }]] = await call(env, annPhone, 'list', { account: ANN });
  const o = await messageOf(env, ANN, id);
  const { subject } = JSON.parse(asText((await openSealed(annMail.secret, encodeSealed(o.head, o.pieces))).json));
  assert.equal(subject, `${'x'.repeat(997)}\uFFFD`);
});

test('a list holds the oldest messages, and a box comes to the newer ones while no device takes any', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  await call(env, annPhone, 'fetchers', { account: ANN, boxes: [{ key: annBox.pub, at: now(), removed: false }] });
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  const store = env.HOLD.get(ANN);
  const [first] = [...store.kept.entries()].filter(([k]) => k.startsWith('m:')).map(([, m]) => m);
  store.kept.delete(`m:${first.id}`);
  // ids in no order of time, sizes and generations as long as they get
  const id = (n) => hex(createHash('sha256').update(String(n)).digest()).slice(0, 32);
  const all = MOST_LISTED * 2 + 10;
  for (let n = 0; n < all; n += 1) store.kept.set(`m:${id(n)}`, { ...first, id: id(n), at: first.at + n, gen: Number.MAX_SAFE_INTEGER, size: MOST, from: 'member', acks: [] });
  const ask = async (who) => (await call(env, who, 'list', { account: ANN }))[1];
  const ids = (from, to) => Array.from({ length: to - from }, (_, i) => id(from + i));
  let listed = await ask(annBox);
  assert.deepEqual(listed.map((m) => m.id), ids(0, MOST_LISTED));
  assert.ok(JSON.stringify(listed).length < 1024 * 1024, 'what a box takes of a list');
  // the box keeps them and says so; nobody opens the app
  const keep = (l) => l.forEach((m) => store.kept.get(`m:${m.id}`).acks.push(annBox.pub));
  assert.equal((await call(env, annBox, 'ack', { account: ANN, id: listed[0].id }))[0], 200);
  keep(listed.slice(1));
  listed = await ask(annBox);
  assert.deepEqual(listed.map((m) => m.id), ids(MOST_LISTED, 2 * MOST_LISTED));
  keep(listed);
  // the last ten, then what it has already, the oldest first
  assert.deepEqual((await ask(annBox)).map((m) => m.id), [...ids(all - 10, all), ...ids(0, MOST_LISTED - 10)]);
  // one who has said nothing still gets the oldest
  assert.deepEqual((await ask(annPhone)).map((m) => m.id), ids(0, MOST_LISTED));
});

// a member's app may send any bytes, sealed or only in that form
const sealedOf = (summary, pieces) => encodeSealed(encodeHead({
  id: crypto.getRandomValues(new Uint8Array(16)), gen: 2, enc: new Uint8Array(32), summary: new Uint8Array(summary),
}), pieces.map((n) => new Uint8Array(n)));
async function delivered(env, who, sealed) {
  const digest = hex(new Uint8Array(await crypto.subtle.digest('SHA-256', sealed)));
  const message = JSON.stringify({ op: 'deliver', at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(8))), to: 'ann', sha256: digest });
  const signed = JSON.stringify({ key: who.pub, message, sig: hex(who.sign(encoder.encode(CONTEXT + message))) });
  return (await worker.fetch(new Request('https://mail/mail/deliver', { method: 'POST', body: sealed, headers: { 'x-commonty-signed': signed, 'content-length': String(sealed.length) } }), env)).status;
}

// the same table as core/mail/box/tests/round.rs; CI puts the file beside this one
const limits = JSON.parse(readFileSync(['./limits.json', '../../core/mail/box/tests/limits.json']
  .map((p) => new URL(p, import.meta.url)).find(existsSync)));
test('what no box takes is not let in, and all that a box takes is', async () => {
  for (const { what, summary, pieces, taken } of limits) {
    const { env } = service();
    await publish(env, ANN_AND_BOB());
    const status = await delivered(env, bobPhone, sealedOf(summary, pieces.flatMap(([n, size]) => Array(n).fill(size))));
    assert.equal(status === 200, taken, `${what}: ${status}`);
    assert.equal((await call(env, annPhone, 'list', { account: ANN }))[1].length, Number(taken), what);
    if (!taken) assert.deepEqual([...env.HOLD.get(ANN).kept.keys()].filter((k) => /^[hmp]:|^from:/.test(k)), [], what);
  }
});

test('messages a box refuses each time hide none that it would take', async () => {
  for (const pieces of [26, 0]) {
    const { env } = service();
    await publish(env, ANN_AND_BOB());
    const store = env.HOLD.get(ANN);
    // let in before there was a check: older than the good one, and as many again after it
    const bad = (n, at) => {
      const id = hex(createHash('sha256').update(`bad ${n}`).digest()).slice(0, 32);
      store.kept.set(`m:${id}`, { id, gen: 2, size: MOST, pieces, at, complete: true, acks: [], took: false, from: 'member' });
    };
    await call(env, annPhone, 'fetchers', { account: ANN, boxes: [{ key: annBox.pub, at: now(), removed: false }] });
    for (let n = 0; n < 6000; n += 1) bad(n, now());
    later(1);
    await worker.email(incoming('ann@commonty.org', bytes(10)), env);
    later(1);
    let rounds = 0;
    for (let got = false; !got; rounds += 1) {
      assert.ok(rounds < 3, 'the good one never came');
      for (let n = 0; n < 1000; n += 1) bad(6000 + rounds * 1000 + n, now());
      const [, listed] = await call(env, annBox, 'list', { account: ANN });
      assert.equal(listed.length, MOST_LISTED);
      const good = listed.find((m) => m.from === 'outside');
      if (good) got = (await call(env, annBox, 'ack', { account: ANN, id: good.id }))[0] === 200;
    }
    assert.equal(rounds, pieces ? 2 : 1);
    assert.equal([...store.kept.keys()].filter((k) => k.startsWith('m:')).length, 6001 + rounds * 1000, 'nothing is deleted for it');
  }
});

test('one member has so many messages waiting here and no more, until a device takes some', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  for (let n = 0; n < MOST_FROM_ONE; n += 1) {
    later(1);
    assert.equal(await delivered(env, bobPhone, sealedOf(0, [16])), 200);
    if (n % 200 === 0) await publish(env, ANN_AND_BOB(2 + n));
  }
  assert.equal(await delivered(env, bobPhone, sealedOf(0, [16])), 429);
  // another's still come, from inside and from outside
  assert.equal(await delivered(env, annPhone, sealedOf(0, [16])), 200);
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  const [, listed] = await call(env, annPhone, 'list', { account: ANN });
  assert.equal(listed.length, MOST_FROM_ONE + 2);
  assert.deepEqual((await call(env, annPhone, 'ack', { account: ANN, id: listed[0].id }))[1], { dropped: true });
  assert.deepEqual([await delivered(env, bobPhone, sealedOf(0, [16])), await delivered(env, bobPhone, sealedOf(0, [16]))], [200, 429]);
  // all taken: nothing is left of the count
  for (const m of (await call(env, annPhone, 'list', { account: ANN }))[1]) {
    later(1);
    if (now() % 500 === 0) await publish(env, ANN_AND_BOB(now()));
    await call(env, annPhone, 'ack', { account: ANN, id: m.id });
  }
  assert.deepEqual([...env.HOLD.get(ANN).kept.keys()].filter((k) => /^[hmp]:|^from:/.test(k)), []);
});

test('no message is kept whose head a box or a device would not take', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  // a member's: up to the limit, not a byte over it
  const deliverOf = async (summary) => {
    const s = await StreamSealer.start({ recipient: unhex(annMail.public), gen: 2, summary: new Uint8Array(summary) });
    const sealed = encodeSealed(s.head, [await s.finish()]);
    const digest = hex(new Uint8Array(await crypto.subtle.digest('SHA-256', sealed)));
    const message = JSON.stringify({ op: 'deliver', at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(8))), to: 'ann', sha256: digest });
    const signed = JSON.stringify({ key: bobPhone.pub, message, sig: hex(bobPhone.sign(encoder.encode(CONTEXT + message))) });
    const answer = await worker.fetch(new Request('https://mail/mail/deliver', { method: 'POST', body: sealed, headers: { 'x-commonty-signed': signed, 'content-length': String(sealed.length) } }), env);
    return [s.head.length, answer.status];
  };
  const [small] = await deliverOf(0);
  assert.deepEqual(await deliverOf(MOST_SEALED_HEAD - small), [MOST_SEALED_HEAD, 200]);
  assert.deepEqual(await deliverOf(MOST_SEALED_HEAD - small + 1), [MOST_SEALED_HEAD + 1, 413]);
  assert.equal((await call(env, annPhone, 'list', { account: ANN }))[1].length, 2);
  // from outside: a sender address of any length, and every field at its worst
  const control = '\u0001'.repeat(5000);
  for (const head of [`From: a@${'b.'.repeat(30_000)}cc\r\nSubject: x\r\n\r\n`, `From: "${control}" <${control}@b.cc>\r\nSubject: ${control}\r\nDate: ${control}\r\n\r\n`]) {
    const before = new Set((await call(env, annPhone, 'list', { account: ANN }))[1].map((m) => m.id));
    const m = incoming('ann@commonty.org', encoder.encode(`${head}hi`), { from: `${'c'.repeat(5000)}@b.cc` });
    await worker.email(m, env);
    assert.equal(m.rejected, null);
    const { id } = (await call(env, annPhone, 'list', { account: ANN }))[1].find((x) => !before.has(x.id));
    const o = await messageOf(env, ANN, id);
    assert.ok(o.head.length <= MOST_SEALED_HEAD, `${o.head.length}`);
    const said = JSON.parse(asText((await openSealed(annMail.secret, encodeSealed(o.head, o.pieces))).json));
    assert.equal(said.from_address, '');
  }
});

test('mail arriving wakes the member\'s devices with the same few bytes, whatever the mail', async () => {
  const vapidKey = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);
  const jwk = await crypto.subtle.exportKey('jwk', vapidKey.privateKey);
  const { env } = service({ ...PUSHING, PUSH_VAPID: JSON.stringify(jwk), PUSH_SUBJECT: 'https://commonty.org' });
  await publish(env, ANN_AND_BOB());
  const phone = await pushDevice('https://up.push.test/u/ann-phone');
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  const sent = fakePush();
  await worker.email(incoming('ann@commonty.org', encoder.encode('From: a@shop.example\r\nSubject: Your order\r\n\r\nsecret body\r\n')), env);
  later(WAKE_EVERY);
  await worker.email(incoming('ann@commonty.org', bytes(PIECE + 5)), env);
  // mail for bob wakes no one of ann's
  await worker.email(incoming('bob@commonty.org', bytes(10)), env);
  assert.equal(sent.length, 2);
  for (const s of sent) {
    assert.equal(s.url, phone.sub.endpoint);
    assert.equal(s.headers['content-encoding'], 'aes128gcm');
    assert.equal(s.headers.urgency, 'high');
    // the same plaintext for every message: no sender, subject or size
    assert.deepEqual(await phone.open(s.body), WAKE);
    assert.ok(!contains(s.body, 'Your order') && !contains(s.body, 'shop'));
    // signed for that push service with the service's VAPID key
    const [, t, k] = s.headers.authorization.match(/^vapid t=([^,]+), k=(.+)$/);
    const [head, claims, sig] = t.split('.');
    assert.equal(JSON.parse(Buffer.from(claims, 'base64url')).aud, 'https://up.push.test');
    const pub = await crypto.subtle.importKey('raw', unb64url(k), { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']);
    assert.ok(await crypto.subtle.verify({ name: 'ECDSA', hash: 'SHA-256' }, pub, unb64url(sig), encoder.encode(`${head}.${claims}`)));
  }
  // two wakes differ as bytes (a fresh key and salt each), so neither shows it is the same
  assert.notDeepEqual(sent[0].body, sent[1].body);
});

// A phone that left its notify key with its push address (docs/design/
// feed.md, Notify-only key): mail from outside wakes it with who it is from
// and its subject, sealed to that key inside the push message; a member's
// sealed mail, which the service cannot read, says "mail" alone; a phone
// without a notify key gets the same few bytes as always
// A phone that left its notify key with its push address (docs/design/
// feed.md, Notify-only key): mail from outside whose sender checks passed
// wakes it with the checked From address and the subject, sealed to that key
// inside the push message; mail whose checks did not pass says "mail" alone,
// whatever name it claims; a phone without a notify key gets the same few
// bytes as always
test('a phone with a notify key is told the checked sender and the subject, sealed to that key', async () => {
  const { createECDH, createDecipheriv, hkdfSync } = await import('node:crypto');
  const { env } = service(PUSHING);
  await publish(env, ANN_AND_BOB());
  const phone = await pushDevice('https://up.push.test/u/ann-notify');
  const notify = createECDH('prime256v1');
  notify.generateKeys();
  const nkey = notify.getPublicKey('hex');
  assert.equal((await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub, notify: 'ab'.repeat(65) }))[0], 400);
  assert.equal((await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub, notify: `04${'00'.repeat(63)}07` }))[0], 400, 'off the curve');
  assert.equal((await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub, notify: nkey }))[0], 200);
  const open = (b) => {
    const eph = b.subarray(0, 65);
    const key = Buffer.from(hkdfSync('sha256', notify.computeSecret(eph), Buffer.concat([eph, Buffer.from(nkey, 'hex')]), 'commonty notify v1 mail', 32));
    const d = createDecipheriv('aes-256-gcm', key, Buffer.alloc(12));
    d.setAAD(Buffer.from('mail'));
    d.setAuthTag(b.subarray(b.length - 16));
    return JSON.parse(Buffer.concat([d.update(b.subarray(65, b.length - 16)), d.final()]).toString());
  };
  const PASSED = 'mx.cloudflare.net; dkim=pass header.d=example.net header.s=s1; dmarc=pass header.from=example.net; spf=pass smtp.mailfrom=shop@example.net';
  const sent = fakePush();
  // the sender checks look up Cloudflare's sealing key; the push service as before
  const pushFetch = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    const u = new URL(String(url));
    if (u.hostname === 'cloudflare-dns.com' && u.searchParams.get('type') === 'TXT') {
      return new Response(JSON.stringify({ Status: 0, AD: true, Answer: [{ type: 16, data: `"v=DKIM1; h=sha256; k=rsa; p=${SPKI.slice(0, 200)}" "${SPKI.slice(200)}"` }] }));
    }
    return pushFetch(url, init);
  };
  const raw = sealArc('From: Shop <shop@example.net>\r\nSubject: Your order\r\nDate: Thu, 03 Dec 2026 10:00:00 +0000\r\n\r\n', 'secret body\r\n', PASSED);
  await worker.email(incoming('ann@commonty.org', raw), env);
  assert.equal(sent.length, 1);
  const plain = await phone.open(sent[0].body);
  assert.deepEqual(plain.subarray(0, WAKE.length), WAKE, 'old apps still say New mail');
  const note = open(Buffer.from(plain.subarray(WAKE.length)));
  assert.equal(note.service, 'mail');
  assert.equal(note.who, 'shop@example.net', 'the address the checks passed for, not a name');
  assert.equal(note.text, 'Your order');
  assert.match(note.id, /^[0-9a-f]{32}$/, 'the message, for the notice to archive it');
  assert.equal(note.reply, false, 'no mail to people outside: nothing to answer with');
  assert.ok(!contains(plain, 'secret body') && !contains(plain, 'Your order'), 'nothing readable without the notify key');
  // a claimed name the checks did not pass: "mail" alone
  later(WAKE_EVERY);
  await worker.email(incoming('ann@commonty.org', encoder.encode('From: Your Bank <b@bank.example>\r\nSubject: Urgent\r\n\r\nx\r\n'), { from: 'b@bank.example' }), env);
  assert.deepEqual(await phone.open(sent[1].body), WAKE);
  // the address left again without a notify key: the few bytes alone
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  later(WAKE_EVERY);
  await worker.email(incoming('ann@commonty.org', raw), env);
  assert.deepEqual(await phone.open(sent[2].body), WAKE);
});

test('a revoked device, or one whose address is gone, is not woken again', async () => {
  const { env } = service(PUSHING);
  await publish(env, ANN_AND_BOB());
  const phone = await pushDevice('https://up.push.test/u/gone');
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  // the push service says the address is gone: forgotten
  let sent = fakePush(() => 410);
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  assert.equal(sent.length, 1);
  assert.equal(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`), undefined);
  // registered again, then the phone revoked: the names table no longer lists it
  later(WAKE_EVERY);
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  await publish(env, table(2, [account(ANN, ['ann'], [annBox], { gen: 2, key: annMail.public }), account(BOB, ['bob'], [bobPhone], { gen: 0, key: bobMail.public })]));
  sent = fakePush();
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  assert.equal(sent.length, 0);
  assert.equal(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`), undefined);
  // a push service that is down does not keep the mail out
  await publish(env, table(3, [account(ANN, ['ann'], [annPhone], { gen: 2, key: annMail.public }), account(BOB, ['bob'], [bobPhone], { gen: 0, key: bobMail.public })]));
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  later(WAKE_EVERY);
  const before = (await call(env, annPhone, 'list', { account: ANN }))[1].length;
  globalThis.fetch = async () => {
    throw new Error('down');
  };
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  globalThis.fetch = async () => new Response('{}', { status: 500 });
  assert.equal((await call(env, annPhone, 'list', { account: ANN }))[1].length, before + 1);
  assert.equal(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`).failed, 1, 'kept for the next message');
});

test('one record, as RFC 8291 lays it out', async () => {
  const phone = await pushDevice('https://up.push.test/x');
  const body = await encrypt(WAKE, phone.sub);
  assert.equal(new DataView(body.buffer, body.byteOffset).getUint32(16), 4096);
  assert.equal(body[20], 65);
  assert.deepEqual(await phone.open(body), WAKE);
  assert.ok(body.length < 4096);
  assert.match(await vapid('https://a.push.test/x', await crypto.subtle.exportKey('jwk', (await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign'])).privateKey), 'https://commonty.org'), /^vapid t=[\w-]+\.[\w-]+\.[\w-]+, k=[\w-]{87}$/);
});

test('the Worker wakes only listed push services, never an address, ourselves or a private network', async () => {
  const { env } = service(PUSHING);
  await publish(env, ANN_AND_BOB());
  const phone = await pushDevice('https://up.push.test/u/a');
  for (const endpoint of [
    'https://127.0.0.1/u', 'https://[::1]/u', 'https://10.0.0.5/u', 'https://localhost/u', 'https://x.localhost/u', 'https://intranet/u',
    'https://mail.commonty.org/u', 'https://commonty.org/u', 'https://up.push.test:8443/u', 'https://elsewhere.example/u', 'https://up.push.test.evil.example/u',
  ]) {
    assert.equal((await call(env, annPhone, 'push', { account: ANN, subscription: { ...phone.sub, endpoint } }))[0], 400, endpoint);
  }
  assert.equal(checkSubscription(phone.sub, PUSHING).endpoint, 'https://up.push.test/u/a');
  // by default: FCM and ntfy's server
  assert.ok(checkSubscription({ ...phone.sub, endpoint: 'https://fcm.googleapis.com/fcm/send/x' }, {}));
  assert.ok(checkSubscription({ ...phone.sub, endpoint: 'https://ntfy.sh/upX' }, {}));
  assert.throws(() => checkSubscription(phone.sub, {}));
  for (const h of ['1.2.3.4', 'localhost', 'a.commonty.org', 'single']) assert.ok(hostRefused(h), h);
  for (const ip of ['10.1.2.3', '127.0.0.1', '172.20.0.1', '192.168.1.20', '169.254.1.1', '100.64.0.1', '::1', 'fd00::1', 'fe80::1', '::ffff:10.0.0.1']) {
    assert.ok(privateAddress(ip), ip);
  }
  for (const ip of ['203.0.113.9', '142.250.80.10', '2a00:1450::1']) assert.ok(!privateAddress(ip), ip);
  // a listed name that resolves to a private address is not sent to, and counts as failing
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  const sent = fakePush(() => 201, '192.168.1.20');
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  assert.equal(sent.length, 0);
  assert.equal(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`).failed, 1);
});

test('at most one wake a minute per device, and one failing again and again is forgotten', async () => {
  const { env } = service(PUSHING);
  await publish(env, ANN_AND_BOB());
  const phone = await pushDevice('https://up.push.test/u/b');
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  let sent = fakePush();
  for (let i = 0; i < 5; i += 1) await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  assert.equal(sent.length, 1, 'five messages in a minute: one wake');
  later(WAKE_EVERY);
  await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  assert.equal(sent.length, 2);
  // the push service failing every time
  sent = fakePush(() => 500);
  for (let i = 0; i < WAKE_FAILURES; i += 1) {
    later(WAKE_EVERY);
    assert.ok(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`), `still kept after ${i}`);
    await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  }
  assert.equal(sent.length, WAKE_FAILURES);
  assert.equal(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`), undefined);
  // a success in between starts the count again
  await call(env, annPhone, 'push', { account: ANN, subscription: phone.sub });
  sent = fakePush((u) => (sent.length % 2 ? 500 : 201));
  for (let i = 0; i < WAKE_FAILURES * 2; i += 1) {
    later(WAKE_EVERY);
    // or the names table grows old and no mail comes in
    await publish(env, ANN_AND_BOB(2 + i));
    await worker.email(incoming('ann@commonty.org', bytes(10)), env);
  }
  assert.ok(env.HOLD.get(ANN).kept.get(`push:${annPhone.pub}`));
});

// a small-order key never signs (it verifies forged signatures under a plain check)
test('a small-order key signs nothing', () => {
  const identity = new Uint8Array(32); identity[0] = 1;
  assert.equal(smallOrder(identity), true);
  const p = new Uint8Array(32).fill(0xff); p[0] = 0xec; p[31] = 0xff;
  assert.equal(smallOrder(p), true, 'the top bit is ignored');
  assert.equal(smallOrder(new Uint8Array(32).fill(7)), false);
});

// a small-order R, signed with a real key (storage/store/src/keys.rs,
// a_small_order_r_signs_nothing): WebCrypto takes it, this Worker does not
test('a small-order R signs nothing', async () => {
  assert.equal(await verify(unhex('5205d287edc0e48a18528cc1cf2bde5a8aea3917244188c0fa8f0368826ff5bf'), unhex('636f6d6d6f6e747920736d616c6c2d6f726465722052'), unhex('01000000000000000000000000000000000000000000000000000000000000000ed2c78d8e94fa0e28ce94f0947dea57b643fe8b5f998abc6a9e9bb4fb282a0b')), false);
});

// y at or above 2^255 - 19 is a second encoding of a point: refused
test('only canonical points sign', () => {
  const p = new Uint8Array(32).fill(0xff); p[0] = 0xed; p[31] = 0x7f;
  assert.equal(canonical(p), false);
  const below = Uint8Array.from(p); below[0] = 0xec;
  assert.equal(canonical(below), true);
  const high = Uint8Array.from(p); high[0] = 0xee;
  assert.equal(canonical(high), false);
  assert.equal(canonical(new Uint8Array(32)), true);
});

// a ban as the users Worker signs it into the names table
const withPolicy = (seq, policy, purged = []) => {
  const t = JSON.parse(ANN_AND_BOB(seq));
  t.accounts[0].policy = policy;
  t.purged = purged;
  return JSON.stringify(t);
};

test('a ban in the signed names table stops new mail and keeps reading until the deadline', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  const message = incoming('ann@commonty.org', encoder.encode('From: a@example.org\r\n\r\nretained'));
  await worker.email(message, env);
  assert.equal(message.rejected, null);
  const [, items] = await call(env, annPhone, 'list', { account: ANN });
  assert.equal(items.length, 1);
  assert.equal((await publish(env, withPolicy(2, { state: 'export', deadline: now() + 300 })))[0], 200);
  assert.equal((await call(env, annPhone, 'get', { account: ANN, id: items[0].id, part: -1 }))[0], 200);
  assert.equal((await call(env, annPhone, 'aliases', { account: ANN }))[0], 200);
  assert.equal((await call(env, annPhone, 'ack', { account: ANN, id: items[0].id }))[0], 403);
  assert.equal((await call(env, annPhone, 'alias-make', { account: ANN, name: 'new.address' }))[0], 403);
  const inbound = incoming('ann@commonty.org', encoder.encode('new upload'));
  await worker.email(inbound, env);
  assert.match(inbound.rejected, /not accepting/);
  // a banned member sends nothing
  const signedText = JSON.stringify({ op: 'deliver', at: now(), nonce: 'a', to: 'bob', sha256: '00'.repeat(32) });
  const signed = JSON.stringify({ key: annPhone.pub, message: signedText, sig: hex(annPhone.sign(encoder.encode(CONTEXT + signedText))) });
  const send = await worker.fetch(new Request('https://mail/mail/deliver', {
    method: 'POST', headers: { 'x-commonty-signed': signed, 'content-length': '1' }, body: 'x',
  }), env);
  assert.equal(send.status, 403);
  // nobody else's mail reaches a banned member either
  const lookup = await call(env, bobPhone, 'lookup', { address: 'ann' });
  assert.deepEqual(lookup, [200, null]);
  // past the deadline, reading stops too; nothing is deleted for it
  later(300);
  assert.equal((await call(env, annPhone, 'list', { account: ANN }))[0], 403);
  assert.equal(env.HOLD.get(ANN).kept.has(`h:${items[0].id}`), true, 'a deadline is not a purge');
  // an admin's extension, in a later table, opens reading again
  assert.equal((await publish(env, withPolicy(3, { state: 'export', deadline: now() + 300 })))[0], 200);
  assert.equal((await call(env, annPhone, 'list', { account: ANN }))[0], 200);
});

test('a purge in the signed names table drops the hold, and it stays dropped', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  await worker.email(incoming('ann@commonty.org', encoder.encode('From: a@example.org\r\n\r\nretained')), env);
  const store = env.HOLD.get(ANN);
  assert([...store.kept.keys()].some((k) => k.startsWith('h:')));
  assert.equal((await publish(env, withPolicy(2, { state: 'purged' }, [ANN])))[0], 200);
  const directory = env.DIRECTORY.get('directory');
  assert(directory.kept.has(`purge:${ANN}`));
  await directory.ring();
  assert(!directory.kept.has(`purge:${ANN}`));
  assert.deepEqual([...store.kept.keys()], ['terminal-purge']);
  store.restart();
  const answer = await store.fetch(new Request('https://mail/internal/receive', { method: 'POST', body: 'stale stream' }));
  assert.equal(answer.status, 403, 'terminal state survives eviction');
});

test('terminal purge prevents an admitted inbound stream from resurrecting mail', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  let release;
  const waiting = new Promise((resolve) => { release = resolve; });
  let part = 0;
  const message = incoming('ann@commonty.org', new Uint8Array(3 * PIECE));
  message.raw = new ReadableStream({
    async pull(c) {
      part += 1;
      if (part > 2) await waiting;
      if (part <= 3) c.enqueue(new Uint8Array(PIECE));
      else c.close();
    },
  });
  const completion = worker.email(message, env);
  const rejected = assert.rejects(completion, /purged/);
  const store = env.HOLD.get(ANN);
  for (let tries = 0; ![...store.kept.keys()].some((k) => k.startsWith('p:')); tries += 1) {
    assert(tries < 1000, 'stream did not persist its first sealed piece');
    await new Promise((resolve) => setTimeout(resolve, 1));
  }
  await store.fetch(new Request('https://mail/internal/policy', { method: 'POST', headers: { 'x-account': JSON.stringify({ id: ANN }) } }));
  release();
  await rejected;
  assert.deepEqual([...store.kept.keys()], ['terminal-purge']);
});

test('a table older than its limit allows reading only, until a fresh one comes', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  await worker.email(incoming('ann@commonty.org', encoder.encode('From: a@example.org\r\n\r\nkept')), env);
  const [, items] = await call(env, annPhone, 'list', { account: ANN });
  later(901);
  assert.equal((await call(env, annPhone, 'list', { account: ANN }))[0], 200, 'reading goes on');
  assert.equal((await call(env, annPhone, 'ack', { account: ANN, id: items[0].id }))[0], 403);
  assert.equal((await call(env, annPhone, 'alias-make', { account: ANN, name: 'stale.address' }))[0], 403);
  const inbound = incoming('ann@commonty.org', encoder.encode('new'));
  await assert.rejects(worker.email(inbound, env), /table is old/);
  assert.equal(inbound.rejected, null);
  assert.equal((await publish(env, ANN_AND_BOB(2)))[0], 200);
  assert.equal((await call(env, annPhone, 'ack', { account: ANN, id: items[0].id }))[0], 200);
});

test('a device removed mid-session is refused as soon as the next table lands', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  assert.equal((await call(env, annPhone, 'list', { account: ANN }))[0], 200);
  // the users Worker publishes the moment a way is removed
  assert.equal((await publish(env, table(2, [
    account(ANN, ['ann'], [], { gen: 2, key: annMail.public }),
    account(BOB, ['bob'], [bobPhone], { gen: 0, key: bobMail.public }),
  ])))[0], 200);
  assert.equal((await call(env, annPhone, 'alias-make', { account: ANN, name: 'gone.device' }))[0], 403);
  assert.equal((await call(env, annPhone, 'aliases', { account: ANN }))[0], 403);
});

test('a table without its issue time allows reading only', async () => {
  const { env } = service();
  const t = JSON.parse(ANN_AND_BOB());
  // stored before tables carried issue times: as if left over from then
  await publish(env, ANN_AND_BOB());
  const directory = env.DIRECTORY.get('directory');
  delete directory.kept.get('table').issued;
  assert.equal((await call(env, annPhone, 'aliases', { account: ANN }))[0], 200);
  assert.equal((await call(env, annPhone, 'alias-make', { account: ANN, name: 'no.issued' }))[0], 403);
  const inbound = incoming('ann@commonty.org', encoder.encode('x'));
  await assert.rejects(worker.email(inbound, env), /table is old/);
  assert.equal(inbound.rejected, null);
  assert.ok(t.issued);
});

// ---- the budget (docs/internal/cloudflare-budget.md)

// what the runtime gives an accepted socket, enough to see what is sent
class FakeSocket {
  constructor() { this.sent = []; }
  send(m) { this.sent.push(m); }
  close() {}
}
async function watch(env, who, acct = ANN, { upgrade = true } = {}) {
  globalThis.WebSocketPair = function WebSocketPair() { this[0] = new FakeSocket(); this[1] = new FakeSocket(); };
  const OriginalResponse = globalThis.Response;
  const message = JSON.stringify({ op: 'watch', account: acct, at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(16))) });
  const signed = JSON.stringify({ key: who.pub, message, sig: hex(who.sign(encoder.encode(CONTEXT + message))) });
  const headers = { 'x-commonty-signed': signed, ...(upgrade ? { upgrade: 'websocket' } : {}) };
  // a 101 with a socket is the runtime's; node's Response takes neither
  globalThis.Response = class extends OriginalResponse {
    constructor(body, init = {}) {
      super(body, init.status === 101 ? { status: 200 } : init);
      if (init.status === 101) { this.upgraded = true; this.socket = init.webSocket; }
    }
  };
  try {
    const answer = await worker.fetch(new Request('https://mail/mail/watch', { headers }), env);
    return answer;
  } finally {
    globalThis.Response = OriginalResponse;
  }
}

test('a box watching its member\'s hold is told of new mail at once, and only a named fetcher may watch', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  assert.equal((await watch(env, annBox)).status, 403, 'not a fetcher yet');
  assert.equal((await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox.pub] }))[0], 200);
  assert.equal((await watch(env, annBox, ANN, { upgrade: false })).status, 426);
  assert.equal((await watch(env, stranger)).status, 403);
  assert.equal((await watch(env, annBox, BOB)).status, 403, 'another account\'s hold');
  const answer = await watch(env, annBox);
  assert.ok(answer.upgraded);
  const hold = env.HOLD.get(ANN);
  assert.equal(hold.sockets.length, 1);
  // a reconnect replaces the box's socket, never adds one
  assert.ok((await watch(env, annBox)).upgraded);
  assert.equal(hold.sockets.length, 1);
  const socket = hold.sockets[0].ws;
  await worker.email(incoming('ann@commonty.org', bytes(100)), env);
  assert.deepEqual(socket.sent, ['mail']);
  // bob's mail wakes no one watching ann's
  await worker.email(incoming('bob@commonty.org', bytes(100)), env);
  assert.deepEqual(socket.sent, ['mail']);
});

test('a hold request asks the directory once a window, not once a request', async () => {
  const { env } = service({ ACCOUNT_KEPT: '30' });
  await publish(env, ANN_AND_BOB());
  const dir = env.DIRECTORY.get('directory');
  const asked = [];
  const fetch = dir.fetch.bind(dir);
  dir.fetch = (url, init) => { if (String(url instanceof Request ? url.url : url).includes('/internal/account')) asked.push(url); return fetch(url, init); };
  assert.equal((await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox.pub] }))[0], 200);
  for (let i = 0; i < 10; i += 1) assert.equal((await call(env, annBox, 'list', { account: ANN }))[0], 200);
  assert.equal(asked.length, 1);
});

test('a fetcher no longer named, a purged account, or a socket a day old gets no wake', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  assert.equal((await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox.pub, annBox2.pub] }))[0], 200);
  assert.ok((await watch(env, annBox)).upgraded);
  assert.ok((await watch(env, annBox2)).upgraded);
  const hold = env.HOLD.get(ANN);
  const [one, two] = hold.sockets.map((x) => x.ws);
  // the member names only the second box now: the first's socket closes
  assert.equal((await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox2.pub] }))[0], 200);
  assert.ok(one.closed);
  await worker.email(incoming('ann@commonty.org', bytes(100)), env);
  assert.deepEqual(one.sent, []);
  assert.deepEqual(two.sent, ['mail']);
  // a day on, the socket is closed instead of woken: its box signs again
  later(24 * 60 * 60 + 1);
  await publish(env, ANN_AND_BOB(2));
  await worker.email(incoming('ann@commonty.org', bytes(100)), env);
  assert.deepEqual(two.sent, ['mail']);
  assert.ok(two.closed);
  // purged: every socket goes
  assert.ok((await watch(env, annBox2)).upgraded);
  const three = hold.sockets[0].ws;
  await hold.fetch('https://mail/internal/policy', { method: 'POST', headers: { 'x-account': JSON.stringify({ id: ANN }) } });
  assert.ok(three.closed);
});

test('a closed account: told when and until; erased: one last notice, then the address is forgotten', async () => {
  const { env, sent } = service();
  const addresses = [{ id: 'abc123', email: 'gone@example.org', verified: '2026-12-04T12:01:00Z' }];
  const calls = cloudflare(addresses);
  const email = 'gone@example.org';
  assert.equal((await notice(env, users, 'account-closed', { email, username: 'ann', when: now() }))[0], 400);
  assert.equal((await notice(env, stranger, 'account-closed', { email, username: 'ann', when: now(), until: now() + 7776000 }))[0], 403);
  assert.equal((await notice(env, users, 'account-closed', { email, username: 'ann', when: now(), until: now() + 7776000 }))[0], 200);
  assert.equal(sent[0].subject, 'Your Commonty account was closed');
  assert.match(sent[0].text, /you can still restore it or download everything in it/);
  assert.match(sent[0].text, /username stays reserved/);
  assert.equal((await notice(env, users, 'account-closing', { email, username: 'ann' }))[0], 400);
  assert.equal((await notice(env, users, 'account-closing', { email, username: 'ann', until: now() + 604800 }))[0], 200);
  assert.equal(sent.at(-1).subject, 'Your Commonty account will be erased in a week');
  assert.equal((await notice(env, users, 'account-erased', { email, username: 'ann' }))[0], 400);
  // another account still uses the address: kept at Cloudflare
  assert.equal((await notice(env, users, 'account-erased', { email, username: 'ann', forget: false }))[0], 200);
  assert.ok(!calls.some(([, method]) => method === 'DELETE'));
  assert.equal((await notice(env, users, 'account-erased', { email, username: 'ann', forget: true }))[0], 200);
  assert.equal(sent.at(-1).subject, 'Your Commonty account was erased');
  assert.deepEqual(calls.filter(([, method]) => method === 'DELETE').map(([url]) => url), ['https://cf.invalid/accounts/acct/email/routing/addresses/abc123']);
});

const fetchers = async (env, boxes) => (await call(env, annPhone, 'fetchers', { account: ANN, boxes }))[1];
const live = (box, at = 1) => ({ key: box.pub, at, removed: false });
const removed = (box, at) => ({ key: box.pub, at, removed: true });

test('two devices with different views of the boxes come to one list, and a removed box never comes back from a stale one', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  // set by hand before: the first list a device sends does not cut it off
  assert.equal((await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox.pub] }))[0], 200);
  assert.deepEqual((await fetchers(env, [live(annBox2)])).fetchers, [annBox.pub, annBox2.pub]);
  assert.deepEqual((await fetchers(env, [live(annBox2), removed(annBox, 5)])).fetchers, [annBox2.pub]);
  // the other device has not heard of the removal
  assert.deepEqual((await fetchers(env, [live(annBox), live(annBox2)])).fetchers, [annBox2.pub]);
  assert.equal((await call(env, annBox, 'list', { account: ANN }))[0], 403);
  // nor does a list by hand bring it back
  await call(env, annPhone, 'fetchers', { account: ANN, keys: [annBox.pub, annBox2.pub] });
  assert.equal((await call(env, annBox, 'list', { account: ANN }))[0], 403);
  // added again, later: named again
  assert.deepEqual((await fetchers(env, [live(annBox, 9)])).fetchers, [annBox2.pub, annBox.pub]);
  // reading changes nothing
  assert.deepEqual((await fetchers(env, [])).fetchers, [annBox2.pub, annBox.pub]);
});

test('a removal closes the box\'s socket at once, and past sixteen boxes the named ones stay', async () => {
  const { env } = service();
  await publish(env, ANN_AND_BOB());
  await fetchers(env, [live(annBox)]);
  assert.ok((await watch(env, annBox)).upgraded);
  const [socket] = env.HOLD.get(ANN).sockets.map((x) => x.ws);
  await fetchers(env, [removed(annBox, 2)]);
  assert.ok(socket.closed);
  await fetchers(env, [live(annBox2)]);
  const many = Array.from({ length: 20 }, (_, i) => ({ key: (i + 1).toString(16).padStart(64, '0'), at: 1, removed: false }));
  const answer = await fetchers(env, many);
  assert.equal(answer.fetchers.length, 16);
  assert.equal(answer.left, 5);
  assert.equal(answer.fetchers[0], annBox2.pub);
  assert.equal((await call(env, annPhone, 'fetchers', { account: ANN, boxes: [{ key: 'x', at: 1, removed: false }] }))[0], 400);
});

test('a recovery contact: named, asking and open are each told, by the users service alone', async () => {
  const { env, sent } = service();
  cloudflare([{ id: 'abc123', email: 'ann@example.org', verified: '2026-12-04T12:01:00Z' }]);
  const email = 'ann@example.org';
  const until = now() + 2592000;
  assert.equal((await notice(env, users, 'contact-named', { email, username: 'ann' }))[0], 400);
  assert.equal((await notice(env, users, 'contact-named', { email, username: 'ann', contact: '', until }))[0], 200);
  assert.equal(sent.at(-1).subject, 'You chose a recovery contact');
  assert.equal((await notice(env, stranger, 'contact-asked', { email, username: 'ann', contact: 'bob', until }))[0], 403);
  assert.equal((await notice(env, users, 'contact-asked', { email, username: 'ann', until }))[0], 400);
  assert.equal((await notice(env, users, 'contact-asked', { email, username: 'ann', contact: 'bob\nx', until }))[0], 400);
  assert.equal((await notice(env, users, 'contact-asked', { email, username: 'ann', contact: 'bob', until }))[0], 200);
  assert.equal(sent.at(-1).subject, 'bob asks to see your things');
  assert.match(sent.at(-1).text, /unless you say no/);
  assert.equal((await notice(env, users, 'contact-open', { email, username: 'ann', contact: '', until }))[0], 200);
  assert.equal(sent.at(-1).subject, 'Your recovery contact can see your things');
});
