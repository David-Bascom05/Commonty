import assert from 'node:assert/strict';
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign, sign as sign_, verify as edVerify } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { local } from './local.mjs';
import { feedChallenge, feedConnecting, feedSocketMessage } from './worker.js';
import worker, {
  Storage,
  accountDevices, addressTag, houseOf, UNKNOWN_HOME, decodeAccount, bindingMessage, boxMessage, locate, regionOf, whereMessage, blake3, checkSpot, placeId, decodeKeep, decodeStripe, hex, keepValid, join, openAnswer, OP, parseLease, peekRequest, sealRequest, stripeValid, unhex, REMOVED_CONTEXT, ROOTS_CONTEXT, POLICY_CONTEXT, policyAllows, usersPolicy, accountCheck, pinnedOf, replacesAccount, smallOrder, verify, canonical,
  diskPlace, diskPlaces, MAX_DISKS,
} from './worker.js';

// bytes the Rust side made (storage/net/examples/fixture.rs)
const fixture = JSON.parse(readFileSync(new URL('./fixture.json', import.meta.url)));
// account chains and verdicts made by the Rust side from fixed seeds
// (storage/store/tests/chains.rs), which checks them too; CI puts the file
// beside this one
const chains = JSON.parse(readFileSync([ './chains.json', '../../core/storage/store/tests/chains.json' ]
  .map((p) => new URL(p, import.meta.url)).find(existsSync)));

let clock = Date.now();
Date.now = () => clock;
const later = (s) => {
  clock += s * 1000;
};
const now = () => Math.floor(clock / 1000);

function key(seedHex) {
  const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seedHex, 'hex')]);
  const priv = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
  const pub = createPublicKey(priv).export({ format: 'der', type: 'spki' }).subarray(-32);
  return {
    seed: seedHex,
    pub: hex(pub),
    sign: async (bytes) => new Uint8Array(sign(null, Buffer.from(bytes), priv)),
  };
}
const seed = (n) => n.toString(16).padStart(2, '0').repeat(32);
const owner = key(fixture.owner_seed);
const workerKey = key(fixture.receipt.seed);
const boxA = key(seed(3));
const boxB = key(seed(4));
const stranger = key(seed(5));
assert.equal(boxA.pub, fixture.request.box);
assert.equal(owner.pub, fixture.owner);
assert.equal(workerKey.pub, fixture.receipt.key);

// what the boxes' TPMs would be: P-256 keys, signing r||s as tpm2_sign -f plain
function tpmKey() {
  const pair = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  return {
    spki: pair.publicKey.export({ type: 'spki', format: 'der' }).toString('base64'),
    sign: (text) => sign('sha256', Buffer.from(text), { key: pair.privateKey, dsaEncoding: 'ieee-p1363' }).toString('base64url'),
  };
}
const tpmA = tpmKey();
const tpmB = tpmKey();
const placeA = placeId(boxA.pub);
const placeB = placeId(boxB.pub);

// the service with boxes a and b named by the admin, each having bound its
// network key with its TPM key (`only` names fewer)
// The users Worker's roots table, signed with a names key, naming for each
// owner what `roots` holds when asked: the anchor every account put meets
async function anchored(env, roots) {
  const names = key(seed(0x51));
  env.NAMES_KEY = names.pub;
  env.USERS = {
    fetch: async (req) => {
      if (new URL(req.url).pathname === '/v1/policies') {
        const table = JSON.stringify({ policies: Object.fromEntries(Object.keys(roots).map((key) => [key, { state: 'active', revision: 0, since: 0, deadline: 0 }])), count: 3, issued: now() });
        return new Response(JSON.stringify({ table, signature: hex(await names.sign(new TextEncoder().encode(POLICY_CONTEXT + table))) }));
      }
      const text = JSON.stringify({ roots: { ...roots }, count: 3 });
      const signature = hex(await names.sign(new TextEncoder().encode(ROOTS_CONTEXT + text)));
      return new Response(JSON.stringify({ table: text, signature }));
    },
  };
}

async function service({ only = ['a', 'b'], ...more } = {}) {
  const tpms = { a: tpmA, b: tpmB };
  const { env, mail } = local(
    {
      OWNER: owner.pub,
      // the timings these tests were written to (the service reads less often)
      ROOTS_EVERY: "10",
      POLICY_EVERY: "30",
      BOXES: JSON.stringify(Object.fromEntries(only.map((n) => [n, { tpm: tpms[n].spki }]))),
      WORKER_SEED: workerKey.seed,
      WORKER_KEY: workerKey.pub,
      FROM: 'storage@example.org',
      TO: 'me@example.org',
      ...more,
    },
    { timers: false },
  );
  const call = async (who, op, fields = {}, tweak = {}, ip = null) => {
    const message = JSON.stringify({ op, at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(16))), ...fields, ...tweak });
    const sig = await who.sign(new TextEncoder().encode(`commonty storage worker v1\n${message}`));
    const headers = ip ? { 'cf-connecting-ip': ip } : {};
    const answer = await worker.fetch(
      new Request(`https://storage/storage/${op}`, { method: 'POST', headers, body: JSON.stringify({ key: who.pub, message, sig: hex(sig) }) }),
      env,
    );
    const text = await answer.text();
    return [answer.status, answer.status === 200 ? JSON.parse(text) : text];
  };
  const net = { a: boxA, b: boxB };
  for (const n of only) {
    const [status] = await call(net[n], 'bind', { name: n, tpm_at: now(), tpm_sig: tpms[n].sign(bindingMessage(n, net[n].pub, now())) });
    assert.equal(status, 200);
  }
  return { env, mail, call };
}

// both boxes connected and answering as honest boxes do
function serving(env) {
  fakeBox(env, boxA, honest);
  fakeBox(env, boxB, honest);
}

// a lease names a piece's id alone (repair::piece_id): never the stripe
const LEASE = fixture.receipt.lease;
const PLACE = fixture.receipt.place;
const leaseN = (n) => n.toString(16).padStart(64, '0');
// the piece the fixture's box (a) holds, as a commit onto a names it
const SPOT = { lease: fixture.stripe.id, root: fixture.stripe.root, piece_len: fixture.stripe.piece_len };

test('BLAKE3 hashes as the boxes do', () => {
  for (const { len, hash } of fixture.blake3) {
    const input = Uint8Array.from({ length: len }, (_, i) => i % 251);
    assert.equal(hex(blake3(input)), hash, `length ${len}`);
  }
});

test('a stripe record is read, and only the owner signed it', async () => {
  const bytes = unhex(fixture.stripe.record);
  const st = decodeStripe(bytes);
  assert.equal(await stripeValid(st, new Set([fixture.owner])), true);
  assert.equal(await stripeValid(st, new Set([boxB.pub])), false);
  const bad = bytes.slice();
  bad[40] ^= 1;
  assert.equal(await stripeValid(decodeStripe(bad), new Set([fixture.owner])), false);
  assert.throws(() => decodeStripe(bytes.subarray(0, 100)));
});

test('a spot check passes with the block, and with nothing else', () => {
  const st = decodeStripe(unhex(fixture.stripe.record));
  const piece = fixture.stripe.piece;
  fixture.stripe.spots.forEach((body, leaf) => {
    assert.equal(checkSpot(st, piece, leaf, unhex(body)), true, `leaf ${leaf}`);
    assert.equal(checkSpot(st, piece, (leaf + 1) % fixture.stripe.blocks, unhex(body)), false);
    assert.equal(checkSpot(st, piece + 1, leaf, unhex(body)), false);
    const changed = unhex(body);
    changed[20] ^= 1;
    assert.equal(checkSpot(st, piece, leaf, changed), false);
    assert.equal(checkSpot(st, piece, leaf, unhex(body).subarray(0, 30)), false);
  });
});

test('requests and answers are read as the Rust side wrote them', async () => {
  const { to, from, time } = await peekRequest(unhex(fixture.request.frame));
  assert.deepEqual([to, from, time], [fixture.request.box, fixture.request.caller, 1_800_000_000]);
  const a = await openAnswer(unhex(fixture.request.answer), unhex(fixture.request.box), unhex(fixture.request.id));
  assert.equal(a.status, 0);
  assert.equal(hex(a.body), fixture.stripe.spot);
  await assert.rejects(openAnswer(unhex(fixture.request.answer), unhex(boxB.pub), unhex(fixture.request.id)));
  await assert.rejects(openAnswer(unhex(fixture.request.answer), unhex(fixture.request.box), new Uint8Array(32)));
  const frame = unhex(fixture.request.frame);
  frame[30] ^= 1;
  await assert.rejects(peekRequest(frame));
});

test('one lease per piece, a receipt only for the holder, signed as the Rust arbiter signs', async () => {
  const { call, env } = await service();
  serving(env);
  // two boxes ask at once: exactly one is granted
  const asks = await Promise.all([boxA, boxB].map((b) => call(b, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 })));
  const granted = asks.filter(([, v]) => v.granted);
  assert.equal(granted.length, 1, JSON.stringify(asks));
  const [holder, other] = asks[0][1].granted ? [boxA, boxB] : [boxB, boxA];
  assert.deepEqual(await call(other, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }), [200, { granted: false }]);
  assert.deepEqual(await call(other, 'commit', { lease: LEASE }), [200, { committed: false }]);
  const [, done] = await call(holder, 'commit', { lease: LEASE });
  assert.equal(done.committed, true);
  // the same bytes the Rust LocalArbiter signs with the same key, target and generation
  assert.equal(done.receipt, fixture.receipt.bytes);
  // committed once: a second commit, and a claim that has not seen it, are refused
  assert.deepEqual(await call(holder, 'commit', { lease: LEASE }), [200, { committed: false }]);
  assert.deepEqual(await call(other, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }), [200, { granted: false }]);
  const [, again] = await call(other, 'claim', { lease: LEASE, target: PLACE, seen_gen: 1 });
  assert.equal(again.granted, true);
  const [, second] = await call(other, 'commit', { lease: LEASE });
  // the generation is the Worker's: one more than the last
  const bytes = unhex(second.receipt);
  const gen = new DataView(bytes.buffer, bytes.byteOffset + 28 + 32 + 32 + 8, 8).getBigUint64(0, true);
  assert.equal(gen, 2n);
  const status = await call(owner, 'status');
  assert.equal(status[1].leases[LEASE].grants.length, 2);
  assert.equal([...env.STORAGE.get('fleet').kept.keys()].filter((k) => !k.startsWith('hw:') && !k.startsWith('bind:')).length, 1, 'one lease kept, nothing else written');
});

test('a holder gives its claim back, and no one else does', async () => {
  const { call, env } = await service();
  serving(env);
  const lease = leaseN(3);
  assert.deepEqual(await call(boxA, 'claim', { lease, target: placeB, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.deepEqual(await call(boxB, 'release', { lease }), [200, { released: false }]);
  assert.deepEqual(await call(boxB, 'claim', { lease, target: placeA, seen_gen: 0 }), [200, { granted: false }]);
  assert.deepEqual(await call(boxA, 'release', { lease }), [200, { released: true }]);
  assert.deepEqual(await call(boxA, 'commit', { lease }), [200, { committed: false }]);
  assert.deepEqual(await call(boxB, 'claim', { lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'release', { lease: 'nope' }))[0], 400);
});

test('a lease never names the claimant itself, and runs out', async () => {
  const { call, env } = await service();
  serving(env);
  const lease = leaseN(2);
  assert.deepEqual(await call(boxA, 'claim', { lease, target: placeA, seen_gen: 0 }), [200, { granted: false }]);
  assert.deepEqual(await call(boxA, 'claim', { lease, target: diskPlace(placeA, 3), seen_gen: 0 }), [200, { granted: false }], 'nor another disk of it');
  assert.deepEqual(await call(boxA, 'claim', { lease, target: placeB, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.deepEqual(await call(boxB, 'claim', { lease, target: placeA, seen_gen: 0 }), [200, { granted: false }]);
  later(601);
  assert.deepEqual(await call(boxA, 'commit', { lease }), [200, { committed: false }]);
  assert.deepEqual(await call(boxB, 'claim', { lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'claim', { lease: 'nope', target: '1', seen_gen: 0 }))[0], 400);
  assert.equal((await call(boxB, 'claim', { lease: LEASE.slice(1), target: '1', seen_gen: 0 }))[0], 400);
  // an id is no stripe: a piece outside the stripe's shape is no lease
  assert.equal((await call(boxB, 'claim', { lease: `${LEASE}.2-1.3`, target: '1', seen_gen: 0 }))[0], 400);
});

test('only known keys, freshly signed, once; status for the owner alone', async () => {
  const { call, env } = await service();
  serving(env);
  assert.equal((await call(stranger, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }))[0], 403);
  assert.equal((await call(boxA, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }, { at: now() - 600 }))[0], 403);
  assert.equal((await call(boxA, 'status'))[0], 403);
  assert.equal((await call(owner, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }))[0], 403);
  const fixed = { nonce: 'aa'.repeat(16) };
  assert.equal((await call(owner, 'status', {}, fixed))[0], 200);
  assert.equal((await call(owner, 'status', {}, fixed))[0], 403);
});

// a box at the end of the relay, answering from the fixture or lying
let connects = 1;
// every name the fake boxes were asked for
const asked = [];

function fakeBox(env, b, answer) {
  const socket = {
    sent: 0,
    async send(bytes) {
      socket.sent += 1;
      const id = bytes.slice(0, 4);
      const frame = bytes.slice(4);
      const r = new DataView(frame.buffer, frame.byteOffset);
      const headLen = Number(r.getBigUint64(0, true));
      const head = frame.subarray(8, 8 + headLen);
      const op = head[4];
      // another disk than the first: its number after the op (CSQ2)
      const withDisk = new TextDecoder().decode(head.subarray(0, 4)) === 'CSQ2';
      const at = withDisk ? 13 : 5;
      const disk = withDisk ? Number(new DataView(head.buffer, head.byteOffset + 5).getBigUint64(0, true)) : 0;
      const nameLen = Number(new DataView(head.buffer, head.byteOffset + at).getBigUint64(0, true));
      const name = new TextDecoder().decode(head.subarray(at + 8, at + 8 + nameLen));
      const ab = new DataView(head.buffer, head.byteOffset + at + 8 + nameLen);
      const [a, bb] = [Number(ab.getBigUint64(0, true)), Number(ab.getBigUint64(8, true))];
      // the box serves the owner's space: names arrive under its prefix
      // and the box holds nothing outside an owner's space
      // (the owner's, or the second owner's, whose names honest knows too)
      const space = [`o/${owner.pub}/`, `o/${fixture.account.other_owner}/`].find((p) => name.startsWith(p));
      asked.push(name);
      const outside = [OP.get, OP.list, OP.spot].includes(op) && !space;
      const [status, body] = outside ? [1, new Uint8Array(0)] : answer(op, name.slice(space?.length ?? 0), a, bb, disk);
      const headA = join(new TextEncoder().encode('CSA1'), Uint8Array.of(status), blake3(head), blake3(body), unhex(b.pub));
      const sig = await b.sign(join(new TextEncoder().encode('commonty storage answer v1\0'), headA));
      socket.onmessage(join(id, headA, sig, body).buffer);
    },
    close() {
      socket.onclose?.(1000);
    },
  };
  connects += 1;
  env.MAILBOX.get(b.pub).accept(socket, now() + connects);
  return socket;
}

function honest(op, name, a, leaf) {
  if (op === OP.spot && name === `ids/${fixture.stripe.id}`) return [0, unhex(fixture.stripe.spots[leaf])];
  if (op === OP.list) return [0, new TextEncoder().encode(`o/${owner.pub}/${fixture.stripe.name}`)];
  if (op === OP.get && name === fixture.stripe.name) return [0, unhex(fixture.stripe.record)];
  if (op === OP.get && name === fixture.account.other_stripe.name) return [0, unhex(fixture.account.other_stripe.record)];
  if (op === OP.spot && name === fixture.stripe.name && a === fixture.stripe.piece) return [0, unhex(fixture.stripe.spots[leaf])];
  return [1, new Uint8Array(0)];
}

test('the relay carries signed requests to a connected box and its answers back', async () => {
  const { env } = await service();
  const send = async (box, frame) => worker.fetch(new Request(`https://storage/relay/send/${box}`, { method: 'POST', body: frame }), env);
  const { frame, id } = await sealRequest({ op: OP.list, name: `o/${owner.pub}/stripes/`, to: unhex(boxA.pub) }, owner.sign, unhex(owner.pub));
  assert.equal((await send(boxA.pub, frame)).status, 502, 'not connected yet');
  fakeBox(env, boxA, honest);
  const answer = await send(boxA.pub, frame);
  assert.equal(answer.status, 200);
  const a = await openAnswer(new Uint8Array(await answer.arrayBuffer()), unhex(boxA.pub), id);
  assert.equal(new TextDecoder().decode(a.body), `o/${owner.pub}/${fixture.stripe.name}`);
  // for another box, from a stranger, or a box this service does not know
  assert.equal((await send(boxB.pub, frame)).status, 403);
  const strange = await sealRequest({ op: OP.list, name: 'stripes/', to: unhex(boxA.pub) }, stranger.sign, unhex(stranger.pub));
  assert.equal((await send(boxA.pub, strange.frame)).status, 403);
  assert.equal((await send(stranger.pub, frame)).status, 403);
  const bad = frame.slice();
  bad[20] ^= 1;
  assert.equal((await send(boxA.pub, bad)).status, 403);
  // a box opens its end only with its own key
  const { connecting } = await import('./worker.js');
  const url = (b, signer, at = now()) => signer.sign(new TextEncoder().encode(`commonty relay connect v1\n${b.pub}\n${at}`))
    .then((sig) => new URL(`https://storage/relay/connect?box=${b.pub}&at=${at}&sig=${hex(sig)}`));
  assert.equal(await connecting(await url(boxA, boxA), env), boxA.pub);
  assert.equal(await connecting(await url(boxA, boxB), env), null);
  assert.equal(await connecting(await url(boxA, boxA, now() - 600), env), null);
  assert.equal(await connecting(await url(stranger, stranger), env), null);
});

// a computer whose clock is wrong is refused, and told so: the app shows it
test('the relay says in words that a frame was signed at another time', async () => {
  const { env } = await service();
  fakeBox(env, boxA, honest);
  // signed, then an hour passes here (the sender's clock is behind), and back
  for (const later_ of [3600, -3600]) {
    const { frame } = await sealRequest({ op: OP.list, name: `o/${owner.pub}/stripes/`, to: unhex(boxA.pub) }, owner.sign, unhex(owner.pub));
    const signed = now();
    later(later_);
    const answer = await worker.fetch(new Request(`https://storage/relay/send/${boxA.pub}`, { method: 'POST', body: frame }), env);
    assert.equal(answer.status, 403);
    assert.equal(await answer.text(), `stale request: signed ${signed}, the relay's clock ${now()}`);
  }
});

// 2026-12-20: one box's repair went through the relay at 40 frames a second
// (docs/internal/cloudflare-budget.md, Per path caps). Every sender and
// every box is held to its caps; a refused frame asks no object, and a
// refusal says when to come back
test('the relay holds every sender and every box to its budget, refusing before any object', async () => {
  const { RELAY_BOX, RELAY_FROM, RELAY_SHARE, budgetRefusal, relayCount, relayHold, relayHeld, relayCountsFor } = await import('./worker.js');
  const { env } = await service();
  fakeBox(env, boxA, honest);
  const mailbox = env.MAILBOX.get(boxA.pub);
  let asked = 0;
  const fetch = mailbox.fetch;
  mailbox.fetch = (url, init) => {
    asked += 1;
    return fetch(url, init);
  };
  const send = async (who) => {
    const { frame } = await sealRequest({ op: OP.list, name: `o/${owner.pub}/stripes/`, to: unhex(boxA.pub) }, who.sign, unhex(who.pub));
    return worker.fetch(new Request(`https://storage/relay/send/${boxA.pub}`, { method: 'POST', body: frame }), env);
  };
  // start of a minute, so the minute's window is the whole of it
  later(60 - (now() % 60));
  // one sender's share of this box's minute: then its mailbox refuses it,
  // and only it: another sender still reaches the box
  const minuteShare = Math.ceil(RELAY_BOX.minute * RELAY_SHARE);
  for (let i = 0; i < minuteShare; i += 1) assert.equal((await send(owner)).status, 200);
  const over = await send(owner);
  assert.equal(over.status, 429);
  assert.ok(Number(over.headers.get('retry-after')) >= 1 && Number(over.headers.get('retry-after')) <= 60);
  assert.equal((await send(boxB)).status, 200, 'one sender\'s share spent holds no one else back');
  // a sender's own caps, across every box, kept in the Worker: no object
  const t = now();
  for (let i = 0; i < RELAY_FROM.minute; i += 1) assert.equal(relayCount(env, 'someone', null, t), null);
  assert.equal(relayCount(env, 'someone', null, t).status, 429);
  // the whole box spent: its refusal is kept for members' devices, which
  // then ask no object; the fleet's boxes and the owner's devices still go
  // to the mailbox, which counts their reserve itself
  relayHold(relayCountsFor(env).holds, boxA.pub, t + 30, t);
  const held = relayHeld(env, boxA.pub, false, null, t);
  assert.equal(held.status, 429);
  assert.equal(held.headers.get('x-commonty-spent'), 'box');
  assert.equal(relayHeld(env, boxA.pub, true, null, t), null);
  const before = asked;
  assert.equal((await send(boxB)).status, 200, 'a box of the fleet is never held by others\' traffic');
  assert.equal(asked, before + 1);
  // a new minute: both may send again
  later(60);
  assert.equal((await send(owner)).status, 200);
  assert.equal(budgetRefusal(0.2, 'x').headers.get('retry-after'), '1');
});

// Spraying made-up sender keys (each signs its own frame) resets nobody's
// count: a stranger is refused before it is counted, and a full map of
// senders lets the one heard from longest ago go, never all of them
// "My servers" (games.md): a guest's device no box knows yet
test('the relay passes a guest\'s one ask by their chain, and nothing else of theirs', async () => {
  const { RELAY_GUEST, RELAY_GUESTS_BOX, RELAY_SAVE_EVERY } = await import('./worker.js');
  const guest = fixture.account.other_owner;
  const device = key(fixture.account.other_seed);
  const names = key(seed(0x31));
  const chain = Buffer.from(fixture.account.other, 'hex').toString('base64');
  const { env } = await service({ NAMES_KEY: names.pub });
  let guests = { [guest]: guest };
  let reads = 0;
  env.USERS = {
    fetch: async (req) => {
      const path = new URL(req.url).pathname;
      if (path !== '/v1/roots') {
        const table = JSON.stringify(path === '/v1/policies'
          ? { policies: { [owner.pub]: { state: 'active', revision: 0, since: 0, deadline: 0 } }, count: 9, issued: now() } : { removed: [], count: 9 });
        const context = path === '/v1/policies' ? POLICY_CONTEXT : REMOVED_CONTEXT;
        return new Response(JSON.stringify({ table, signature: hex(await names.sign(new TextEncoder().encode(context + table))) }));
      }
      reads += 1;
      const table = JSON.stringify({ roots: { [owner.pub]: owner.pub }, ...(guests ? { guests } : {}), count: 9 });
      return new Response(JSON.stringify({ table, signature: hex(await names.sign(new TextEncoder().encode(ROOTS_CONTEXT + table))) }));
    },
  };
  const got = [];
  fakeBox(env, boxA, (op) => {
    got.push(op);
    return [0, new Uint8Array([7])];
  });
  const bytes = (v) => new TextEncoder().encode(JSON.stringify(v));
  const post = (frame, box = boxA, headers = {}) => worker.fetch(new Request(`https://storage/relay/send/${box.pub}`, { method: 'POST', headers, body: frame }), env);
  const ask = async (who, body, more = {}) => (await sealRequest({ op: OP.servers, name: '', to: unhex(boxA.pub), body, ...more }, who.sign, unhex(who.pub))).frame;
  const good = bytes({ chain, records: [], key: '00'.repeat(32) });
  later(86400 - (now() % 86400));
  assert.equal((await post(await ask(device, good))).status, 200);
  assert.deepEqual(got, [OP.servers]);

  const refused = async (frame, box) => assert.equal((await post(frame, box)).status, 403);
  // someone else showing it, a member's device without it, a chain changed,
  // cut or missing, another box, a body put under another's signature
  await refused(await ask(stranger, good));
  await refused(await ask(owner, good));
  const bad = Buffer.from(fixture.account.other, 'hex');
  bad[bad.length - 5] ^= 1;
  await refused(await ask(device, bytes({ chain: bad.toString('base64') })));
  await refused(await ask(device, bytes({ chain: chain.slice(0, 200) })));
  await refused(await ask(device, bytes({})));
  await refused(await ask(device, good), boxB);
  const swapped = await ask(device, good);
  swapped[swapped.length - 3] ^= 1;
  await refused(swapped);
  await refused(await ask(device, good, { name: 'x' }));
  // any other operation of theirs
  for (const op of [OP.list, OP.get, OP.put, OP.disks, 11, 28, 29]) await refused(await ask(device, good, { op }));
  assert.equal(got.length, 1, 'none of it reached the box');

  // a device's own count, however often it asks
  let status = 200;
  let n = 1;
  while (status === 200) {
    status = (await post(await ask(device, good))).status;
    n += 1;
  }
  assert.deepEqual([status, n], [429, RELAY_GUEST.minute + 1]);
  // members are counted elsewhere: the owner still gets through
  const member = await sealRequest({ op: OP.list, name: `o/${owner.pub}/stripes/`, to: unhex(boxA.pub) }, owner.sign, unhex(owner.pub));
  assert.equal((await post(member.frame)).status, 200);
  // none while the fleet is quiet, urgent or not
  later(60);
  const kv = env.CONTROL;
  env.CONTROL = { get: async () => String(now() + 600) };
  later(301);
  assert.equal((await post(await ask(device, good), boxA, { 'x-commonty-urgent': '1' })).status, 429);
  env.CONTROL = kv ?? { get: async () => null };
  later(700);

  // removed, or a users Worker of before: refused once the table is read
  // again; the table is read for guests' asks alone and not for each
  assert.equal((await post(await ask(device, good))).status, 200);
  const before = reads;
  for (let i = 0; i < 20; i += 1) await refused(await ask(stranger, good));
  assert.equal(reads, before);
  for (const gone of [{}, null, { [guest]: '00'.repeat(32) }]) {
    guests = gone;
    later(61);
    await refused(await ask(device, good));
  }

  // the box's own count for all guests, kept over an eviction
  const mailbox = env.MAILBOX.get(boxB.pub);
  later(86400 - (now() % 86400));
  let k = 0;
  const send = (cls) => mailbox.fetch('https://mailbox/send', {
    method: 'POST', body: new Uint8Array(8), headers: { 'x-commonty-relayed': '1', 'x-commonty-relay-from': `d${(k += 1) % 30}`, 'x-commonty-relay-class': cls },
  });
  let through = 0;
  for (let minute = 0; minute < 40; minute += 1) {
    for (let i = 0; i < RELAY_GUESTS_BOX.minute + 2; i += 1) if ((await send('guest')).status === 502) through += 1;
    if (through === 60) mailbox.restart();
    later(60);
  }
  assert.equal(through, RELAY_GUESTS_BOX.day);
  assert.equal(RELAY_GUESTS_BOX.day % RELAY_SAVE_EVERY, 0);
  assert.equal((await send('reserved')).status, 502, 'members and boxes have their whole budget');
});

test('made-up senders can neither reset a real sender\'s count nor be counted', async () => {
  const { RELAY_BOX, RELAY_SHARE, relayTake, relayCountsFor } = await import('./worker.js');
  const { env } = await service();
  fakeBox(env, boxA, honest);
  const send = async (who) => {
    const { frame } = await sealRequest({ op: OP.list, name: `o/${owner.pub}/stripes/`, to: unhex(boxA.pub) }, who.sign, unhex(who.pub));
    return worker.fetch(new Request(`https://storage/relay/send/${boxA.pub}`, { method: 'POST', body: frame }), env);
  };
  later(60 - (now() % 60));
  for (let i = 0; i < Math.ceil(RELAY_BOX.minute * RELAY_SHARE); i += 1) assert.equal((await send(owner)).status, 200);
  assert.equal((await send(owner)).status, 429);
  for (let i = 0; i < 50; i += 1) assert.equal((await send(key(seed(0x80 + i)))).status, 403);
  assert.equal(relayCountsFor(env).senders.size, 1, 'strangers are never counted');
  assert.equal((await send(owner)).status, 429, 'the owner is still over its minute');
  // a full map: the oldest goes, the one still sending stays
  const counts = new Map();
  const caps = { minute: 1, day: 10 };
  const t = now();
  assert.equal(relayTake(counts, 'real', caps, t), 0);
  assert.ok(relayTake(counts, 'real', caps, t) > 0);
  for (let i = 0; i < 20_000; i += 1) {
    relayTake(counts, `fake${i}`, caps, t);
    if (i % 1000 === 0) assert.ok(relayTake(counts, 'real', caps, t) > 0, 'reset by the spray');
  }
  assert.ok(counts.size <= 10_000);
  assert.ok(relayTake(counts, 'real', caps, t) > 0);
});

test('a box\'s mailbox counts a day of frames, kept across an eviction with a row per ten', async () => {
  const { RELAY_BOX, RELAY_SAVE_EVERY } = await import('./worker.js');
  const { env } = await service();
  const mailbox = env.MAILBOX.get(boxA.pub);
  later(86400 - (now() % 86400));
  // from many boxes of the fleet, so no one sender's share is reached
  let k = 0;
  const send = () => mailbox.fetch('https://mailbox/send', {
    method: 'POST', body: new Uint8Array(8),
    headers: { 'x-commonty-relayed': '1', 'x-commonty-relay-from': `box${(k += 1) % 8}`, 'x-commonty-relay-class': 'reserved' },
  });
  let sent = 0;
  let rows = 0;
  const put = mailbox.kept.set.bind(mailbox.kept);
  mailbox.kept.set = (k, v) => {
    rows += 1;
    return put(k, v);
  };
  // not connected: each counts all the same (502), as a frame a box never answers would
  for (let minute = 0; sent < RELAY_BOX.day; minute += 1) {
    for (let i = 0; i < RELAY_BOX.minute && sent < RELAY_BOX.day; i += 1) {
      assert.equal((await send()).status, 502);
      sent += 1;
    }
    // evicted now and then: the count comes back from the row
    if (minute === 7) mailbox.restart();
    later(60);
  }
  const done = await send();
  assert.equal(done.status, 429);
  const wait = Number(done.headers.get('retry-after'));
  assert.equal(now() + wait, (Math.floor(now() / 86400) + 1) * 86400, 'until midnight UTC');
  assert.ok(rows <= RELAY_BOX.day / RELAY_SAVE_EVERY, `${rows} rows written`);
  assert.deepEqual([...mailbox.kept.keys()].filter((k) => k !== 'connected'), ['relay']);
  later(wait);
  assert.equal((await send()).status, 502, 'a new day');
});

// One noisy sender cannot starve a box: no sender gets more than its share
// of the box's day or minute, and other members' devices cannot spend the
// part kept for the fleet's boxes and the owner's devices
test('one noisy sender cannot spend a box\'s mailbox budget for everyone', async () => {
  const { RELAY_BOX, RELAY_SHARE, RELAY_RESERVED } = await import('./worker.js');
  const { env } = await service();
  const mailbox = env.MAILBOX.get(boxA.pub);
  later(86400 - (now() % 86400));
  const send = (from, cls) => mailbox.fetch('https://mailbox/send', {
    method: 'POST', body: new Uint8Array(8),
    headers: { 'x-commonty-relayed': '1', 'x-commonty-relay-from': from, 'x-commonty-relay-class': cls },
  });
  const share = Math.floor(RELAY_BOX.day * RELAY_SHARE);
  const minuteShare = Math.ceil(RELAY_BOX.minute * RELAY_SHARE);
  // a noisy device: its minute's share, then its day's share, then nothing
  let sent = 0;
  for (let minute = 0; sent < share; minute += 1) {
    for (let i = 0; i < minuteShare && sent < share; i += 1) {
      assert.equal((await send('noisy', 'member')).status, 502);
      sent += 1;
    }
    assert.equal((await send('noisy', 'member')).status, 429, 'past its minute share');
    // another sender in the same minute is not shut out by it
    assert.equal((await send(`quiet${minute}`, 'member')).status, 502);
    later(60);
  }
  assert.equal((await send('noisy', 'member')).status, 429, 'past its day share');
  // many members' devices together stop short of the reserve
  const open = RELAY_BOX.day - Math.floor(RELAY_BOX.day * RELAY_RESERVED);
  let used = sent + Math.ceil(share / minuteShare);
  for (let i = 0; used < open; i += 1) {
    const r = await send(`member${i % 3}`, 'member');
    if (r.status === 429) {
      later(60);
      continue;
    }
    used += 1;
  }
  assert.equal((await send('member-new', 'member')).status, 429, 'members never spend the reserve');
  // a box of the fleet, or the owner's device, still gets through
  assert.equal((await send('boxB', 'reserved')).status, 502);
  assert.equal((await send('owner-phone', 'reserved')).status, 502);
});

// The reserve holds within each minute too: members' devices fill at most
// what is not kept, refused for themselves ('sender'); 'box', which the
// Worker holds for every member's device, only once reserved senders used
// the rest
test('members\' devices cannot fill a box\'s minute and lock out its reserve', async () => {
  const { RELAY_BOX, RELAY_SHARE, RELAY_RESERVED } = await import('./worker.js');
  const { env } = await service();
  const mailbox = env.MAILBOX.get(boxA.pub);
  later(60 - (now() % 60));
  const send = (from, cls) => mailbox.fetch('https://mailbox/send', {
    method: 'POST', body: new Uint8Array(8),
    headers: { 'x-commonty-relayed': '1', 'x-commonty-relay-from': from, 'x-commonty-relay-class': cls },
  });
  const open = RELAY_BOX.minute - Math.floor(RELAY_BOX.minute * RELAY_RESERVED);
  const share = Math.ceil(RELAY_BOX.minute * RELAY_SHARE);
  let n = 0;
  for (let i = 0; n < open; i += 1) if ((await send(`member${Math.floor(i / share)}`, 'member')).status === 502) n += 1;
  const r = await send('member-late', 'member');
  assert.equal(r.status, 429);
  assert.equal(r.headers.get('x-commonty-spent'), 'sender', 'members past their part are refused alone');
  for (let i = open; i < RELAY_BOX.minute; i += 1) assert.equal((await send(`box${i}`, 'reserved')).status, 502, 'the reserve is there');
  const full = await send('box-last', 'reserved');
  assert.equal(full.status, 429);
  assert.equal(full.headers.get('x-commonty-spent'), 'box', 'the whole box, only now');
});

test('while the fleet is quiet only urgent frames go, at the quiet caps, and every answer says so', async () => {
  const { RELAY_QUIET_FROM, BUDGET_HEADER, QUIET_KEY, QUIET_KEPT, fleetQuiet } = await import('./worker.js');
  const { env, call } = await service();
  fakeBox(env, boxA, honest);
  const until = (Math.floor(now() / 86400) + 1) * 86400;
  let reads = 0;
  let quiet = null;
  env.CONTROL = { get: async (k) => (reads += 1, k === QUIET_KEY ? quiet : null) };
  assert.equal(await fleetQuiet(env), null);
  quiet = String(until);
  later(QUIET_KEPT);
  assert.deepEqual(await fleetQuiet(env), { until });
  assert.deepEqual(await fleetQuiet(env), { until });
  assert.equal(reads, 2, 'one KV read an isolate every QUIET_KEPT seconds');
  const mailbox = env.MAILBOX.get(boxA.pub);
  let asked = 0;
  const fetch = mailbox.fetch;
  mailbox.fetch = (url, init) => {
    asked += 1;
    return fetch(url, init);
  };
  const send = async (urgent) => {
    const { frame } = await sealRequest({ op: OP.list, name: `o/${owner.pub}/stripes/`, to: unhex(boxA.pub) }, owner.sign, unhex(owner.pub));
    const headers = urgent ? { 'x-commonty-urgent': '1' } : {};
    return worker.fetch(new Request(`https://storage/relay/send/${boxA.pub}`, { method: 'POST', headers, body: frame }), env);
  };
  later(60 - (now() % 60));
  const background = await send(false);
  assert.equal(background.status, 429);
  assert.equal(background.headers.get(BUDGET_HEADER), `quiet ${until}`);
  assert.equal(Number(background.headers.get('retry-after')), until - now());
  assert.equal(asked, 0, 'background frames ask no object while quiet');
  for (let i = 0; i < RELAY_QUIET_FROM.minute; i += 1) {
    const a = await send(true);
    assert.equal(a.status, 200);
    assert.equal(a.headers.get(BUDGET_HEADER), `quiet ${until}`);
  }
  assert.equal((await send(true)).status, 429, 'the quiet minute');
  // the storage paths say it too, so boxes hear it on their hourly list
  const boxes = await worker.fetch(new Request('https://storage/storage/boxes', { method: 'POST', body: '{}' }), env);
  assert.equal(boxes.headers.get(BUDGET_HEADER), `quiet ${until}`);
  const [status] = await call(boxA, 'report', { report: { stripes: 0 } });
  assert.ok(status === 200 || status === 400);
  // quiet ends at its time
  later(until - now() + QUIET_KEPT);
  assert.equal(await fleetQuiet(env), null);
});

test('spot checks: a box that holds its piece passes, one that does not fails and is mailed once', async () => {
  // b rebuilt the fixture's piece onto a, and said its root at the commit
  const { env, mail, call } = await service();
  serving(env);
  assert.deepEqual(await call(boxB, 'claim', { lease: SPOT.lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', SPOT))[1].committed, true);
  const a = fakeBox(env, boxA, honest);
  const [, results] = await call(owner, 'check', { count: 6 });
  assert.equal(results.length, 6);
  assert.ok(results.every((r) => r.box === boxA.pub && r.ok), JSON.stringify(results));
  assert.equal(mail.length, 0);
  // the check named the piece by its id alone: no stripe, no record
  const asked = [];
  fakeBox(env, boxA, (op, name, piece, leaf) => {
    asked.push(name);
    return honest(op, name, piece, leaf);
  });
  await call(owner, 'check', { count: 2 });
  assert.deepEqual([...new Set(asked)], [`ids/${fixture.stripe.id}`]);
  // now it keeps the record but not the bytes
  a.close();
  fakeBox(env, boxA, (op, name, piece, leaf) => {
    if (op !== OP.spot) return honest(op, name, piece, leaf);
    const body = unhex(fixture.stripe.spots[leaf]);
    body[12] ^= 0xff;
    return [0, body];
  });
  const writes = [];
  const store = env.STORAGE.get('fleet');
  const put = store.kept.set.bind(store.kept);
  store.kept.set = (k, v) => {
    if (!k.startsWith('hw:')) writes.push(k);
    return put(k, v);
  };
  const [, bad] = await call(owner, 'check', { count: 4 });
  assert.ok(bad.every((r) => !r.ok));
  assert.equal(writes.length, 1, 'one write for the box, not one per check');
  await call(owner, 'check', { count: 2 });
  assert.equal(mail.filter((m) => m.subject.includes('a failed a storage check')).length, 1);
  const [, status] = await call(owner, 'status');
  assert.equal(status.boxes[boxA.pub].fail, 6);
  assert.equal(status.boxes[boxA.pub].pass, 8);
  // it gets its bytes back
  fakeBox(env, boxA, honest);
  await call(owner, 'check', { count: 1 });
  assert.equal(mail.filter((m) => m.subject.includes('passes its storage checks again')).length, 1);
});

test('repair falling behind, stuck or out of room is mailed once; quiet reports are not written', async () => {
  const { env, mail, call } = await service({ BEHIND: '3600' });
  const quiet = { stripes: 10, rebuilt: 0, removed: 0, bad_pieces: 0, waiting: 0, stuck: 0, no_room: 0, lease_refused: 0 };
  const store = env.STORAGE.get('fleet');
  let writes = 0;
  const put = store.kept.set.bind(store.kept);
  store.kept.set = (k, v) => {
    if (!k.startsWith('hw:')) writes += 1;
    return put(k, v);
  };
  await call(boxA, 'report', { report: quiet });
  const first = writes;
  for (let i = 0; i < 20; i += 1) {
    later(300);
    await call(boxA, 'report', { report: quiet });
  }
  assert.equal(writes, first, 'a box reporting the same is not written again the same day');
  await call(boxA, 'report', { report: { ...quiet, waiting: 3 } });
  later(1800);
  await call(boxA, 'report', { report: { ...quiet, waiting: 3 } });
  assert.equal(mail.length, 0);
  later(1900);
  await call(boxA, 'report', { report: { ...quiet, waiting: 3 } });
  await call(boxA, 'report', { report: { ...quiet, waiting: 3, stuck: 1 } });
  await call(boxA, 'report', { report: { ...quiet, waiting: 3, stuck: 1 } });
  assert.equal(mail.filter((m) => m.text.includes('waiting for repair')).length, 1);
  assert.equal(mail.filter((m) => m.text.includes('too few pieces')).length, 1);
  await call(boxA, 'report', { report: quiet });
  assert.equal(mail.filter((m) => m.text.includes('well again: stuck')).length, 1);
  assert.equal(mail.filter((m) => m.text.includes('well again: behind')).length, 1);
  assert.equal((await call(boxA, 'report', { report: { ...quiet, waiting: -1 } }))[0], 400);
  // behind because only the relay is left: it says which box, and no other text
  await call(boxA, 'report', { report: { ...quiet, waiting: 7, relay_only: ['b2', '<b>x</b>'] } });
  later(3700);
  await call(boxA, 'report', { report: { ...quiet, waiting: 7, relay_only: ['b2', '<b>x</b>'] } });
  assert.match(mail.at(-1).text, /7 piece\(s\) waiting for repair since \S+: only the relay reaches b2, a few pieces a day/);
});

test('numbers are written one way: a lease or a place cannot be named twice', async () => {
  const { call, env } = await service();
  serving(env);
  // no other spelling of a's place is a target for a
  for (const target of [`0${placeA}`, `${placeA} `, ` ${placeA}`, `+${placeA}`, '1e2', '100.0', '-0', '18446744073709551616', '']) {
    assert.equal((await call(boxA, 'claim', { lease: LEASE, target, seen_gen: 0 }))[0], 400, JSON.stringify(target));
  }
  assert.deepEqual(await call(boxA, 'claim', { lease: LEASE, target: placeA, seen_gen: 0 }), [200, { granted: false }]);
  assert.deepEqual(await call(boxA, 'claim', { lease: LEASE, target: '18446744073709551615', seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  // one piece, one lease: another spelling of its id is refused, not a second key
  for (const padded of [LEASE.toUpperCase(), `0${LEASE}`, ` ${LEASE}`, `${LEASE}\n`]) {
    assert.equal((await call(boxB, 'claim', { lease: padded, target: '102', seen_gen: 0 }))[0], 400, padded);
  }
  assert.deepEqual(await call(boxB, 'claim', { lease: LEASE, target: '102', seen_gen: 0 }), [200, { granted: false }]);
  assert.equal((await call(owner, 'check', { count: '3' }))[0], 400);
  assert.equal((await call(owner, 'check', { count: 1e6 }))[0], 400);
});

test('a signed connect opens the relay once', async () => {
  const { env } = await service();
  const mailbox = env.MAILBOX.get(boxA.pub);
  const sock = () => ({ closed: false, send() {}, close() { this.closed = true; } });
  const at = now();
  const first = sock();
  assert.equal(await mailbox.accept(first, at), true);
  const copy = sock();
  assert.equal(await mailbox.accept(copy, at), false, 'the same signed connect again');
  assert.equal(copy.closed, true);
  assert.equal(await mailbox.accept(sock(), at - 5), false, 'an older one');
  assert.equal(await mailbox.accept(sock(), at + 1), true);
  assert.equal(first.closed, true, 'replaced');
});

test('a box is charged only for pieces it claimed itself or that were committed to it', async () => {
  // box a serves the record, but the holders it names are b's (place 101),
  // never rebuilt there: b is not asked and not charged
  const { env, call } = await service();
  let askedB = 0;
  fakeBox(env, boxA, (op, name, piece, leaf) => {
    if (op === OP.get && name === fixture.stripe.name) {
      const st = unhex(fixture.stripe.record);
      // the holder list is not signed: name b (101) for every piece
      const r = decodeStripe(st);
      const tail = st.length - r.holders.length * 24;
      const out = st.slice();
      for (let i = 0; i < r.holders.length; i += 1) {
        new DataView(out.buffer, tail + i * 24 + 8, 8).setBigUint64(0, BigInt(placeB), true);
      }
      return [0, out];
    }
    return honest(op, name, piece, leaf);
  });
  fakeBox(env, boxB, (op) => {
    if (op === OP.spot) askedB += 1;
    return [1, new Uint8Array(0)];
  });
  const [, results] = await call(owner, 'check', { count: 5 });
  assert.equal(askedB, 0, JSON.stringify(results));
  const [, status] = await call(owner, 'status');
  assert.equal(status.boxes[boxB.pub].fail, 0);
});

test('a signed message is taken once, even after the object restarts', async () => {
  const { env, call } = await service();
  const fixed = { nonce: 'bb'.repeat(16), at: now() };
  assert.equal((await call(owner, 'status', {}, fixed))[0], 200);
  env.STORAGE.get('fleet').restart();
  assert.equal((await call(owner, 'status', {}, fixed))[0], 403, 'the same message after a restart');
  assert.equal((await call(owner, 'status', {}, { at: now() - 5 }))[0], 403, 'an older one');
  assert.equal((await call(owner, 'status', {}, { at: now() }))[0], 200, 'a new one in the same second');
  later(1);
  assert.equal((await call(owner, 'status'))[0], 200);
});

test('a box is checked on rebuilds committed to it, whatever records it serves', async () => {
  const { env, mail, call } = await service();
  serving(env);
  // b rebuilt the fixture's piece onto a (place 100)
  assert.deepEqual(await call(boxB, 'claim', { lease: SPOT.lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', SPOT))[1].committed, true);
  // a lists no records at all, and its block for piece 0 is wrong
  fakeBox(env, boxA, (op, name, piece, leaf) => {
    if (op === OP.list) return [0, new Uint8Array(0)];
    if (op === OP.spot) {
      const body = unhex(fixture.stripe.spots[leaf]);
      body[12] ^= 0xff;
      return [0, body];
    }
    return honest(op, name, piece, leaf);
  });
  fakeBox(env, boxB, () => [0, new Uint8Array(0)]);
  // half the checks look at committed rebuilds: ask until one has
  let onA = [];
  let results = [];
  for (let i = 0; i < 50 && !onA.length; i += 1) {
    later(1);
    [, results] = await call(owner, 'check', { count: 4 });
    onA = results.filter((r) => r.box === boxA.pub);
  }
  assert.ok(onA.length > 0 && onA.every((r) => !r.ok), JSON.stringify(results));
  assert.ok(onA[0].why.includes('rebuilt onto it'));
  assert.equal(mail.filter((m) => m.subject.includes('a failed a storage check')).length, 1);
});

test('the audit picks the disk, and a disk known to hold data that is down fails', async () => {
  const { env, call } = await service();
  serving(env);
  // b rebuilt the fixture's piece onto a's disk 2
  assert.deepEqual(await call(boxB, 'claim', { lease: SPOT.lease, target: diskPlace(placeA, 2), seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', SPOT))[1].committed, true);
  // a says that disk is down; everything else of it is whole
  const asked = new Set();
  fakeBox(env, boxA, (op, name, piece, leaf, disk) => {
    asked.add(disk);
    return disk === 2 ? [4, new Uint8Array(0)] : honest(op, name, piece, leaf);
  });
  let why = [];
  for (let i = 0; i < 80 && !why.some((w) => w.includes('disk 2')); i += 1) {
    later(1);
    const [, results] = await call(owner, 'check', { count: 4 });
    why = why.concat(results.filter((r) => r.box === boxA.pub && !r.ok).map((r) => r.why));
  }
  // the Worker asked disk 2 by itself, and its silence failed the check
  assert.ok(asked.has(2) && why.some((w) => w.includes('disk 2')), JSON.stringify(why));
  // no disk the Worker never recorded is asked
  assert.ok([...asked].every((d) => d === 0 || d === 2), JSON.stringify([...asked]));
});

test('a box that no longer keeps a rebuilt piece is not counted either way', async () => {
  const { env, call } = await service();
  serving(env);
  assert.deepEqual(await call(boxB, 'claim', { lease: SPOT.lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', SPOT))[1].committed, true);
  // the owner moved it: only the boxes can tell, by the keep record
  fakeBox(env, boxA, (op) => (op === OP.spot ? [1, new Uint8Array(0)] : [0, new Uint8Array(0)]));
  const [, results] = await call(owner, 'check', { count: 3 });
  assert.deepEqual(results, []);
  // a commit with no root, or a bad one, is no commit
  assert.equal((await call(boxB, 'commit', { lease: SPOT.lease, root: 'zz' }))[0], 400);
  assert.equal((await call(boxB, 'commit', { lease: SPOT.lease, piece_len: '01' }))[0], 400);
});

test('a stranger\'s signed messages write nothing, and old rows go', async () => {
  const { env, call } = await service();
  serving(env);
  const store = env.STORAGE.get('fleet');
  const before = [...store.kept.keys()].sort().join(' ');
  for (let i = 0; i < 5; i += 1) {
    assert.equal((await call(key(seed(100 + i)), 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }))[0], 403);
    assert.equal((await call(key(seed(110 + i)), 'status'))[0], 403);
    assert.equal((await call(key(seed(120 + i)), 'bind', { name: 'a', tpm_at: now(), tpm_sig: 'AAAA' }))[0], 403);
  }
  assert.equal([...store.kept.keys()].sort().join(' '), before);
  assert.equal((await call(owner, 'status'))[0], 200);
  assert.equal(store.kept.has(`hw:${owner.pub}`), true);
  later(200);
  await store.ring();
  assert.equal([...store.kept.keys()].filter((k) => k.startsWith('hw:')).length, 0);
});

test('a box counts only with its network key signed by its TPM key', async () => {
  const { env, call } = await service({ only: [], BOXES: JSON.stringify({ a: { tpm: tpmA.spki }, b: { tpm: tpmB.spki } }) });
  const store = env.STORAGE.get('fleet');
  // not yet bound: a cannot claim, connect, or be sent to
  assert.equal((await call(boxA, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }))[0], 403);
  // signed by the wrong TPM, for the wrong name, for another key, by a stranger
  const bind = (who, name, tpm, keyHex = who.pub, at = now()) => call(who, 'bind', { name, tpm_at: at, tpm_sig: tpm.sign(bindingMessage(name, keyHex, at)) });
  assert.equal((await bind(boxA, 'a', tpmB))[0], 403);
  assert.equal((await bind(boxA, 'b', tpmA))[0], 403);
  assert.equal((await bind(boxA, 'a', tpmA, boxB.pub))[0], 403);
  assert.equal((await bind(stranger, 'c', tpmA))[0], 403);
  assert.equal(store.kept.size, 0, 'nothing written for a refused binding');
  const [status, bound] = await bind(boxA, 'a', tpmA);
  assert.equal(status, 200);
  assert.equal(bound.place, placeA);
  // the same binding again writes nothing new
  const rows = store.kept.size;
  await bind(boxA, 'a', tpmA);
  assert.equal(store.kept.size, rows);
  fakeBox(env, boxA, honest);
  assert.deepEqual(await call(boxA, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  // a new key for a, bound later by the same TPM, replaces the old one
  const oldBinding = { name: 'a', tpm_at: now(), tpm_sig: tpmA.sign(bindingMessage('a', boxA.pub, now())) };
  later(10);
  assert.equal((await bind(boxB, 'a', tpmA))[0], 200);
  assert.equal((await call(boxA, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }))[0], 403);
  // the old binding, replayed (freshly wrapped by the old key): refused
  later(1);
  assert.equal((await call(boxA, 'bind', oldBinding))[0], 403);
  // even newly signed by the TPM, a replaced key is not taken back
  later(1);
  assert.equal((await bind(boxA, 'a', tpmA))[0], 403);
  // and an older binding of the current key is refused too
  assert.equal((await bind(boxB, 'a', tpmA, boxB.pub, now() - 100))[0], 403);
  assert.equal((await call(boxB, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }))[0], 200);
});

test('places are counted as the boxes count them', () => {
  // storage/net/src/config.rs, places_are_what_the_worker_computes
  assert.equal(placeId('d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737'), '9275540960465460904');
});

test('each disk of a box is a place of its own, disk 0 the box\'s', async () => {
  // storage/core/src/disks.rs, disk_place
  const base = placeId('d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737');
  assert.equal(diskPlace(base, 0), base);
  assert.equal(diskPlace(base, 3), '6584197271015953127');
  const all = diskPlaces({ k: { place: base } });
  assert.equal(all.size, MAX_DISKS);
  assert.deepEqual(all.get('6584197271015953127'), { key: 'k', disk: 3 });
  // a request for another disk goes as the newer kind, and the relay reads it
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const pub = new Uint8Array(publicKey.export({ format: 'der', type: 'spki' }).subarray(12));
  const sign = async (m) => new Uint8Array(sign_(null, m, privateKey));
  for (const disk of [0, 2]) {
    const { frame } = await sealRequest({ op: OP.get, disk, name: 'x', to: new Uint8Array(32) }, sign, pub);
    assert.equal(new TextDecoder().decode(frame.subarray(8, 12)), disk ? 'CSQ2' : 'CSQ1');
    assert.equal((await peekRequest(frame)).name, 'x');
  }
});

// the owner's keep record, as storage/store/src/stripe.rs writes it
test('a keep record is the owner\'s, and a changed byte is not', async () => {
  const u32 = (v) => { const b = Buffer.alloc(4); b.writeUInt32LE(v); return b; };
  const u64 = (v) => { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(v)); return b; };
  const signed = Buffer.concat([
    Buffer.from('commonty keep v2'), Buffer.alloc(32, 7), u32(2), u32(1), u64(5), u64(3), u64(1), u64(0), u64(4), u64(2),
    u64(0), u64(placeA), u64(1), u64(placeB),
  ]);
  const bytes = new Uint8Array(Buffer.concat([signed, unhex(owner.pub), await owner.sign(signed)]));
  const kp = decodeKeep(bytes);
  assert.equal(kp.rev, 5n);
  assert.deepEqual(kp.seen, [1, 0, 4]);
  assert.deepEqual(kp.kept, [{ piece: 0, place: String(placeA) }, { piece: 1, place: String(placeB) }]);
  assert.equal(await keepValid(kp, new Set([owner.pub])), true);
  assert.equal(await keepValid(kp, new Set([boxB.pub])), false);
  const bad = bytes.slice();
  bad[60] ^= 1;
  assert.equal(await keepValid(decodeKeep(bad), new Set([owner.pub])), false);
  assert.throws(() => decodeKeep(bytes.subarray(0, 110)));
});

// A piece rebuilt a second time: while the second claim is open, its new
// target holds nothing yet, and only the committed rebuild is checked
test('a piece claimed again is checked where its last rebuild was committed, not where the claim points', async () => {
  const { lease } = SPOT;
  const { env, mail, call } = await service();
  serving(env);
  assert.deepEqual(await call(boxB, 'claim', { lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', SPOT))[1].committed, true);
  // a rebuilds the piece again, onto b, and has not committed
  assert.deepEqual(await call(boxA, 'claim', { lease, target: placeB, seen_gen: 1 }), [200, { granted: true, gen: 1 }]);
  // b does not hold it yet: what it answers proves nothing
  const nothing = (op) => [0, op === OP.spot ? new Uint8Array(64) : new Uint8Array(0)];
  fakeBox(env, boxB, nothing);
  // the only rebuild committed is the one onto a, so every check asks a
  const check = async () => {
    const [status, results] = await call(owner, 'check', { count: 4 });
    assert.equal(status, 200, JSON.stringify(results));
    assert.equal(results.length, 4);
    return results;
  };
  assert.ok((await check()).every((r) => r.box === boxA.pub && r.ok));
  assert.equal(mail.filter((m) => m.subject.includes('b failed a storage check')).length, 0);
  // once it commits, b holds the rebuild, and is checked for it
  assert.equal((await call(boxA, 'commit', SPOT))[1].committed, true);
  fakeBox(env, boxB, nothing);
  assert.ok((await check()).every((r) => r.box === boxB.pub && !r.ok && r.why.includes('rebuilt onto it')));
  assert.equal(mail.filter((m) => m.subject.includes('b failed a storage check')).length, 1);
});

// The owner's devices sign its requests while its account lists them; a
// device revoked is refused once this service takes the link, and an older
// account cannot be put back.
test('devices count while the account lists them', async () => {
  const { env, call } = await service();
  const laptop = key(fixture.account.laptop_seed);
  const phone = key(fixture.account.phone_seed);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  const two = decodeAccount(unhex(fixture.account.two));
  assert.deepEqual(new Set(await accountDevices(two, owner.pub)), new Set([laptop.pub, phone.pub]));
  assert.equal(await accountDevices(two, boxB.pub), null, 'another owner\'s');
  const forged = unhex(fixture.account.two);
  forged[forged.length - 1] ^= 1;
  assert.equal(await take(hex(forged)), 403);
  assert.equal((await call(phone, 'status'))[0], 403, 'before the account');
  assert.equal(await take(fixture.account.two), 200);
  assert.equal((await call(phone, 'status'))[0], 200);
  assert.equal((await call(laptop, 'status'))[0], 200);
  assert.equal(await take(fixture.account.revoked), 200);
  assert.equal((await call(phone, 'status'))[0], 403, 'revoked');
  assert.equal((await call(laptop, 'status'))[0], 200);
  assert.equal(await take(fixture.account.two), 409, 'the account before the revoke');
  assert.equal((await call(phone, 'status'))[0], 403);
});

// The recovery key replaced (docs/design/storage.md, Replacing the recovery
// key): once this service takes the hand-over, the old root is refused, for
// requests and chains, and a second hand-over by the old root never replaces
// the first; before it, the old root's own hand-over would have been taken.
test('the old root is refused once the hand-over is taken', async () => {
  const { env, call } = await service();
  const roots = {};
  await anchored(env, roots);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  const oldRoot = key(fixture.owner_seed);
  const newRoot = key(fixture.account.handed_root_seed);
  const laptop = key(fixture.account.laptop_seed);
  const handed = decodeAccount(unhex(fixture.account.handed));
  const race = decodeAccount(unhex(fixture.account.race));
  const revoked = decodeAccount(unhex(fixture.account.revoked));
  const checked = await accountCheck(handed, owner.pub);
  assert.equal(checked.root, newRoot.pub);
  assert.equal((await accountCheck(race, owner.pub)).root === newRoot.pub, false);
  assert.equal(pinnedOf(handed), handed.links.length);
  // either replaces the chain before both; the owner's, witnessed by a
  // device of the last shared link, replaces the thief's and never the reverse
  assert.equal(replacesAccount(handed, revoked) && replacesAccount(race, revoked), true);
  assert.equal(replacesAccount(race, handed), false);
  assert.equal(replacesAccount(handed, race), true);
  // a hand-over its new root, or its witness, did not sign is not the owner's
  for (const back of [64 + 64 + 1, 64 + 1]) {
    const forged = unhex(fixture.account.handed);
    forged[forged.length - back] ^= 1;
    assert.equal(await accountCheck(decodeAccount(forged), owner.pub), null);
  }
  roots[owner.pub] = oldRoot.pub;
  assert.equal(await take(fixture.account.revoked), 200);
  assert.equal((await call(oldRoot, 'status'))[0], 200, 'the root before the hand-over');
  // the users log took the new root first: the old root signs nothing here
  // even before the hand-over reaches this service
  roots[owner.pub] = newRoot.pub;
  later(11);
  assert.equal((await call(oldRoot, 'status'))[0], 403, 'the old root once the users log moved');
  // and while the users log cannot be read, it stays refused
  const reachable = env.USERS;
  env.USERS = { fetch: async () => { throw new Error('down'); } };
  later(11);
  assert.equal((await call(oldRoot, 'status'))[0], 403, 'the old root with the users log down');
  env.USERS = reachable;
  later(11);
  assert.equal((await call(laptop, 'status'))[0], 200);
  assert.equal(await take(fixture.account.handed), 200);
  assert.equal((await call(oldRoot, 'status'))[0], 403, 'the old root after it');
  assert.equal((await call(newRoot, 'status'))[0], 200);
  assert.equal((await call(laptop, 'status'))[0], 200);
  assert.equal(await take(fixture.account.race), 409, 'the old root\'s second hand-over');
  assert.equal(await take(fixture.account.revoked), 409);
  assert.equal((await call(oldRoot, 'status'))[0], 403);
  // a service that took the thief's rival first (only possible where the
  // anchor held the thief's root): the owner's replaces it by the race
  const { env: env2 } = await service();
  const roots2 = {};
  await anchored(env2, roots2);
  const take2 = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env2)).status;
  roots2[owner.pub] = oldRoot.pub;
  assert.equal(await take2(fixture.account.revoked), 200);
  roots2[owner.pub] = (await accountCheck(race, owner.pub)).root;
  later(11);
  assert.equal(await take2(fixture.account.race), 200);
  roots2[owner.pub] = newRoot.pub;
  later(11);
  assert.equal(await take2(fixture.account.handed), 200, 'the owner wins');
  assert.equal(await take2(fixture.account.race), 409);
});

test('every chain is judged as the Rust side judges it', async () => {
  const accounts = [];
  for (const [i, { chain, checked }] of chains.chains.entries()) {
    accounts.push(decodeAccount(unhex(chain)));
    const got = await accountCheck(accounts[i], chains.owner);
    assert.deepEqual(got && { root: got.root, devices: got.devices }, checked, `chain ${i}`);
  }
  for (const [offered, held, taken] of chains.replaces) {
    const got = chains.chains[offered].checked !== null && replacesAccount(accounts[offered], accounts[held]);
    assert.equal(got, taken, `chain ${offered} over ${held}`);
  }
});

// a lost recovery key replaced from a device: taken at the root the users log
// holds and no sooner, over the chain kept from before
test('a device\'s hand-over is taken once the users log holds its root', async () => {
  const named = (n) => chains.chains[chains.named[n]];
  const { env } = await service({ OWNER: chains.owner });
  const roots = {};
  await anchored(env, roots);
  const take = async (n) => (await worker.fetch(new Request('https://storage/storage/account',
    { method: 'POST', body: JSON.stringify({ account: named(n).chain }) }), env)).status;
  roots[chains.owner] = chains.owner;
  assert.equal(await take('before'), 200);
  assert.equal(await take('device-hand-over'), 409, 'the users log still holds the old root');
  const reachable = env.USERS;
  env.USERS = { fetch: async () => { throw new Error('down'); } };
  later(11);
  assert.equal(await take('device-hand-over'), 503, 'the users log unreadable');
  env.USERS = reachable;
  roots[chains.owner] = named('device-hand-over').checked.root;
  later(11);
  assert.equal(await take('unvouched-hand-over'), 403);
  assert.equal(await take('device-hand-over'), 200);
  assert.equal(await take('after-device-hand-over'), 200, 'a device added since');
  assert.equal(await take('before'), 409);
});

// Another owner the boxes serve uses the relay with its own account; an
// owner it does not serve is refused, and each account is kept apart.
test('the relay takes the devices of every owner it serves', async () => {
  const otherDevice = key(fixture.account.other_seed);
  const take = async (env, h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  const signers = async (env) => new Set(await (await env.STORAGE.get(env.STORAGE.idFromName('fleet'))
    .fetch('https://storage/internal/signers', { method: 'POST' })).json());
  const { env: only } = await service();
  assert.equal(await take(only, fixture.account.other), 403);
  assert.equal((await signers(only)).has(otherDevice.pub), false);
  const { env, call } = await service({ OWNERS: fixture.account.other_owner });
  serving(env);
  assert.equal(await take(env, fixture.account.other), 200);
  assert.equal(await take(env, fixture.account.two), 200);
  const all = await signers(env);
  assert.equal(all.has(otherDevice.pub) && all.has(fixture.account.other_owner), true);
  // each owner's leases are its own: one lease name, two owners, two leases
  const other = fixture.account.other_owner;
  assert.deepEqual(await call(boxA, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  // the same id in the other owner's space is another lease
  assert.deepEqual(await call(boxB, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0, owner: other }), [200, { granted: true, gen: 0 }]);
  const OTHER_LEASE = fixture.account.other_stripe.lease;
  assert.deepEqual(await call(boxB, 'claim', { lease: OTHER_LEASE, target: PLACE, seen_gen: 0, owner: other }), [200, { granted: true, gen: 0 }]);
  // its receipt names its owner: it cannot stand for the first owner's piece
  const [, rc] = await call(boxB, 'commit', { lease: OTHER_LEASE, owner: other });
  assert.equal(rc.committed, true);
  assert.equal(rc.receipt.slice(56, 56 + 64), other);
  assert.equal((await call(boxB, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0, owner: seed(9) }))[0], 400, 'an owner not served');
  // its devices see their own owner's leases and account, not the fleet's
  const [st, status] = await call(otherDevice, 'status');
  assert.equal(st, 200);
  assert.deepEqual(Object.keys(status.owners), [other]);
  assert.deepEqual(Object.keys(status.boxes), []);
  assert.deepEqual(Object.values(status.leases).map((e) => e.holder), [boxB.pub, boxB.pub]);
  // the fleet's owner sees every owner and the boxes, and only its own leases
  const [, mine] = await call(owner, 'status');
  assert.deepEqual(Object.keys(mine.owners).sort(), [owner.pub, other].sort());
  assert.equal(Object.keys(mine.boxes).length, 2);
  assert.deepEqual(Object.values(mine.leases).map((e) => e.holder), [boxA.pub]);
  assert.equal((await call(stranger, 'status'))[0], 403);
  // and the checks look at rebuilds in every owner's space
  fakeBox(env, boxA, honest);
  fakeBox(env, boxB, honest);
  const theirs = leaseN(77);
  const root = { root: fixture.stripe.root, piece_len: fixture.stripe.piece_len };
  assert.deepEqual(await call(boxB, 'claim', { lease: theirs, target: placeA, seen_gen: 0, owner: other }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', { lease: theirs, owner: other, ...root }))[1].committed, true);
  assert.deepEqual(await call(boxB, 'claim', { lease: SPOT.lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', SPOT))[1].committed, true);
  asked.length = 0;
  assert.equal((await call(otherDevice, 'check', { count: 30 }))[0], 403, 'the fleet\'s owner alone starts checks');
  await call(owner, 'check', { count: 30 });
  assert.ok(asked.some((n) => n === `o/${other}/ids/${theirs}`), 'the other owner is checked');
  assert.ok(asked.some((n) => n === `o/${owner.pub}/ids/${SPOT.lease}`), 'and the first');
  assert.ok(!asked.some((n) => n.includes('/stripes/')), 'never a stripe');
});

// Every current member of the users Worker's signed roots table is served,
// on no list (docs/design/storage.md, Placement): a member who just signed up
// is taken within ROOTS_RETRY, a removed one (its root all zeros) is refused,
// and a table not signed with the names key adds no one.
test('the relay serves every member the roots table holds', async () => {
  const other = fixture.account.other_owner;
  const otherDevice = key(fixture.account.other_seed);
  const take = async (env, h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  const signers = async (env) => new Set(await (await env.STORAGE.get(env.STORAGE.idFromName('fleet'))
    .fetch('https://storage/internal/signers', { method: 'POST' })).json());
  const { env, call } = await service();
  const roots = { [owner.pub]: owner.pub };
  await anchored(env, roots);
  assert.equal(await take(env, fixture.account.other), 403, 'not yet a member');
  // signed up: the next read takes them, within ROOTS_RETRY of the last
  roots[other] = other;
  assert.equal(await take(env, fixture.account.other), 503, 'the table just read stands: not yet, ask again');
  later(3);
  assert.equal(await take(env, fixture.account.other), 200);
  assert.equal((await signers(env)).has(otherDevice.pub), true);
  const [st, status] = await call(otherDevice, 'status');
  assert.equal(st, 200);
  assert.deepEqual(Object.keys(status.owners), [other]);
  assert.deepEqual(Object.keys(status.boxes), [], 'a member sees no box\'s health');
  // its own storage only: the fleet's owner's actions stay the owner's
  assert.equal((await call(otherDevice, 'check', { count: 1 }))[0], 403);
  assert.equal((await call(otherDevice, 'mine-clear', { since: 0 }))[0], 403);
  assert.equal((await call(otherDevice, 'home', { box: boxA.pub, home: 'x', label_at: 1, sig: '00'.repeat(64) }))[0], 410);
  const [, seen] = await call(otherDevice, 'where');
  assert.deepEqual(seen.named, [], 'nor the owner\'s names for homes');
  // removed: no key at all in the table, refused once it is read again
  roots[other] = '0'.repeat(64);
  later(11);
  assert.equal((await signers(env)).has(otherDevice.pub), false);
  assert.equal((await call(otherDevice, 'status'))[0], 403);
  // a table signed by another key adds no one
  const { env: forged } = await service();
  const liar = key(seed(0x52));
  forged.NAMES_KEY = key(seed(0x51)).pub;
  forged.USERS = {
    fetch: async () => {
      const text = JSON.stringify({ roots: { [other]: other }, count: 3 });
      const signature = hex(await liar.sign(new TextEncoder().encode(ROOTS_CONTEXT + text)));
      return new Response(JSON.stringify({ table: text, signature }));
    },
  };
  assert.equal(await take(forged, fixture.account.other), 403);
});

// The fleet's boxes, for a device that knows none: each bound box with its
// name, network key and TPM binding, signed with the service's key; anyone
// may ask, and a box the admin does not name is not listed.
test('the fleet\'s boxes are listed, each signed with the service\'s key', async () => {
  const { env } = await service();
  const list = async () => (await worker.fetch(new Request('https://storage/storage/boxes', { method: 'POST', body: '{}' }), env)).json();
  const { boxes } = await list();
  assert.deepEqual(boxes.map((b) => [b.name, b.key]).sort(), [['a', boxA.pub], ['b', boxB.pub]]);
  for (const b of boxes) {
    assert.equal(await verify(unhex(workerKey.pub), new TextEncoder().encode(boxMessage(b.name, b.key, b.at)), unhex(b.sig)), true);
    assert.equal(typeof b.tpm_sig, 'string');
  }
  // the service's word on a box: no other name or key under that signature
  const a = boxes.find((b) => b.name === 'a');
  assert.equal(await verify(unhex(workerKey.pub), new TextEncoder().encode(boxMessage('a', boxB.pub, a.at)), unhex(a.sig)), false);
  const { env: fewer } = await service({ only: ['a'] });
  const { boxes: one } = await (await worker.fetch(new Request('https://storage/storage/boxes', { method: 'POST', body: '{}' }), fewer)).json();
  assert.deepEqual(one.map((b) => b.name), ['a']);
});

// A claim names a piece's id alone: the Worker asks the claiming box
// nothing, reads no stripe record, and an id it never heard of is granted
// like any other (which stripe it is of is the boxes' to check)
test('a lease is granted by its id alone, with nothing asked of a box', async () => {
  const { env, call } = await service();
  const asked = [];
  fakeBox(env, boxA, (op, name) => {
    asked.push(name);
    return [1, new Uint8Array(0)];
  });
  assert.deepEqual(await call(boxA, 'claim', { lease: leaseN(5), target: PLACE, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxA, 'commit', { lease: leaseN(5) }))[1].committed, true);
  assert.deepEqual(asked, []);
  // the generation is the Worker's, whatever a claimant says it has seen
  assert.deepEqual(await call(boxA, 'claim', { lease: leaseN(6), target: PLACE, seen_gen: 4 }), [200, { granted: true, gen: 0 }]);
  const [, c] = await call(boxA, 'commit', { lease: leaseN(6) });
  const bytes = unhex(c.receipt);
  assert.equal(new DataView(bytes.buffer, bytes.byteOffset + 28 + 32 + 32 + 8, 8).getBigUint64(0, true), 1n);
});

// Mixed releases: a box of 0.46 names a piece by its stripe, commits without
// its root, and reads a v2 receipt; one of this release names the id. Each is
// served as it asks, for as long as any box of the old kind is about
test('a box of 0.46 claims and commits by the stripe\'s name, beside one that names the id', async () => {
  const { env, mail, call } = await service();
  const old = `${'ab'.repeat(32)}.2-1.1`;
  assert.deepEqual(await call(boxB, 'claim', { lease: old, target: placeA, seen_gen: 0, owner: owner.pub, by: placeB }), [200, { granted: true, gen: 0 }]);
  // held as any lease is, and never onto the claimant itself
  assert.deepEqual(await call(boxA, 'claim', { lease: old, target: placeB, seen_gen: 0 }), [200, { granted: false }]);
  const [, c] = await call(boxB, 'commit', { lease: old, owner: owner.pub });
  const r = Buffer.from(unhex(c.receipt));
  // "commonty storage receipt v2\0", owner, bundle, k, m, piece, place, generation, key, signature
  assert.equal(r.length, 28 + 32 + 32 + 4 + 4 + 8 + 8 + 8 + 32 + 64);
  assert.equal(r.subarray(0, 28).toString(), 'commonty storage receipt v2\0');
  assert.equal(r.subarray(28, 60).toString('hex'), owner.pub);
  assert.equal(r.subarray(60, 92).toString('hex'), 'ab'.repeat(32));
  assert.deepEqual([r.readUInt32LE(92), r.readUInt32LE(96), r.readBigUInt64LE(100), r.readBigUInt64LE(108), r.readBigUInt64LE(116)], [2, 1, 1n, BigInt(placeA), 1n]);
  assert.ok(edVerify(null, r.subarray(0, 124), createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), r.subarray(124, 156)]), format: 'der', type: 'spki' }), r.subarray(156)));
  // one piece has one spelling
  for (const bad of [`${'ab'.repeat(32)}.02-1.1`, `${'ab'.repeat(32)}.2-1.3`, `${'ab'.repeat(32)}.0-1.0`]) {
    assert.equal((await call(boxB, 'claim', { lease: bad, target: placeA, seen_gen: 0 }))[0], 400, bad);
  }
  // the id beside it, as ever; only that rebuild is checked by the Worker
  assert.deepEqual(await call(boxB, 'claim', { lease: SPOT.lease, target: placeA, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(boxB, 'commit', SPOT))[1].committed, true);
  // onto a box of 0.46, which answers "bad" for a piece named by its id: no
  // failure is counted and nobody is mailed
  fakeBox(env, boxA, () => [3, new Uint8Array(0)]);
  assert.deepEqual((await call(owner, 'check', { count: 3 }))[1], []);
  assert.equal(mail.length, 0);
});

// The two kinds count generations apart, so a list a box of 0.46 wrote may
// name less than an id's count: refused while its view may be behind, never
// for good, or the piece would not be rebuilt again
test('a claim that has not seen the last rebuild waits an hour, not for ever', async () => {
  for (const lease of [leaseN(5), `${'ab'.repeat(32)}.2-1.0`]) {
    const { call } = await service();
    for (const seen of [0, 1]) {
      assert.deepEqual(await call(boxA, 'claim', { lease, target: PLACE, seen_gen: seen }), [200, { granted: true, gen: seen }]);
      assert.equal((await call(boxA, 'commit', { lease }))[1].committed, true);
    }
    assert.deepEqual(await call(boxB, 'claim', { lease, target: PLACE, seen_gen: 1 }), [200, { granted: false }]);
    later(3590);
    assert.deepEqual(await call(boxB, 'claim', { lease, target: PLACE, seen_gen: 1 }), [200, { granted: false }]);
    later(20);
    assert.deepEqual(await call(boxB, 'claim', { lease, target: PLACE, seen_gen: 1 }), [200, { granted: true, gen: 2 }]);
  }
});

// Where boxes are: the region Cloudflare sees, homes by address, both signed
// by the service; a box says neither

const signedBy = (pubHex, text, sigHex) => edVerify(
  null,
  Buffer.from(text),
  createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), Buffer.from(pubHex, 'hex')]), format: 'der', type: 'spki' }),
  Buffer.from(sigHex, 'hex'),
);
const US = (regionCode) => ({ continent: 'NA', country: 'US', regionCode, city: 'Somewhere' });

test('a region is coarse: a US Census region, or the country; never a city', () => {
  assert.equal(regionOf(US('NY')), 'NA-US-northeast');
  assert.equal(regionOf(US('TX')), 'NA-US-south');
  assert.equal(regionOf(US('IL')), 'NA-US-midwest');
  assert.equal(regionOf(US('CA')), 'NA-US-west');
  assert.equal(regionOf(US('PR')), 'NA-US-other');
  assert.equal(regionOf({ continent: 'EU', country: 'DE', regionCode: 'BE', city: 'Berlin' }), 'EU-DE');
  assert.equal(regionOf(undefined), 'unknown');
  assert.equal(regionOf({ continent: 'EU' }), 'unknown');
  assert.equal(regionOf({ continent: 'EU', country: 'D\nE' }), 'unknown');
});

const where = async (call, who = owner) => {
  const [status, out] = await call(who, 'where');
  assert.equal(status, 200, out);
  for (const s of out.statements) assert.ok(signedBy(workerKey.pub, whereMessage(s.box, s.region, s.home, s.at), s.sig), 'signed by the Worker');
  return Object.fromEntries(out.statements.map((s) => [s.box, s]));
};

// Regions are the Worker's word; homes are not (docs/design/addresses.md,
// Homes): it keeps no address in any form, signs every home as unknown, and
// no longer takes the owners' names for homes
test('the region is what Cloudflare says, signed; no address and no home is kept', async () => {
  const { env, call } = await service();
  await locate(boxA.pub, US('NY'), env);
  await locate(boxB.pub, US('NY'), env);
  let w = await where(call);
  assert.equal(w[boxA.pub].region, 'NA-US-northeast');
  assert.equal(w[boxA.pub].home, UNKNOWN_HOME);
  assert.equal(w[boxB.pub].home, UNKNOWN_HOME);
  later(1);
  await locate(boxB.pub, { continent: 'EU', country: 'DE' }, env);
  w = await where(call);
  assert.equal(w[boxB.pub].region, 'EU-DE');
  // boxes ask too; a stranger does not
  assert.deepEqual(Object.keys(await where(call, boxA)).sort(), [boxA.pub, boxB.pub].sort());
  assert.equal((await call(stranger, 'where'))[0], 403);
  // the same region again writes nothing
  const fleet = env.STORAGE.get('fleet');
  const before = fleet.writes();
  await locate(boxB.pub, { continent: 'EU', country: 'DE' }, env);
  assert.equal(fleet.writes(), before);
  // the owners name homes on the boxes now, never here
  assert.equal((await call(owner, 'home', { box: boxB.pub, home: 'garage', label_at: now(), sig: '00'.repeat(64) }))[0], 410);
  assert.deepEqual((await call(owner, 'where'))[1].named, []);
  // nothing about where a box connects from, or a home, in any row
  const rows = JSON.stringify([...fleet.kept]);
  for (const word of ['"addr"', '"home"', 'garage', 'named:']) assert.ok(!rows.includes(word), word);
});

test('a box cannot say where it is', async () => {
  const { env, call } = await service();
  await locate(boxA.pub, US('NY'), env);
  const before = await where(call);
  // what it adds to its messages is not read
  await call(boxA, 'where', { region: 'EU-FR', home: 'elsewhere' });
  assert.deepEqual(await where(call), before);
  // the fleet's object is not reachable from outside
  const answer = await worker.fetch(new Request('https://storage/internal/seen', {
    method: 'POST', body: JSON.stringify({ box: boxA.pub, region: 'EU-FR' }) }), env);
  assert.equal(answer.status, 404);
  const deep = await worker.fetch(new Request('https://storage/storage/../internal/seen', {
    method: 'POST', body: JSON.stringify({ box: boxA.pub, region: 'EU-FR' }) }), env);
  assert.notEqual(deep.status, 200);
  assert.deepEqual(await where(call), before);
  // nor can a statement be moved to another box: it names its box
  const s = before[boxA.pub];
  assert.ok(!signedBy(workerKey.pub, whereMessage(boxB.pub, s.region, s.home, s.at), s.sig));
});

test('the sweep strips the keyed addresses and homes kept before, and the owners\' names', async () => {
  const { env } = await service();
  const fleet = env.STORAGE.get('fleet');
  fleet.kept.set(`where:${boxA.pub}`, { region: 'NA-US-northeast', addr: 'ab'.repeat(32), since: 1, seen: 1, at: 1, home: 'cd'.repeat(16) });
  fleet.kept.set(`named:${boxB.pub}`, { box: boxB.pub, home: 'garage', at: 1, signer: owner.pub, sig: '00' });
  await fleet.ring();
  assert.deepEqual(fleet.kept.get(`where:${boxA.pub}`), { region: 'NA-US-northeast', at: 1 });
  assert.equal(fleet.kept.get(`named:${boxB.pub}`), undefined);
});

test('a sender is its IPv4 address, or its IPv6 /56', async () => {
  assert.equal(houseOf('198.51.100.7'), 'v4:198.51.100.7');
  assert.equal(houseOf('::ffff:198.51.100.7'), 'v4:198.51.100.7');
  assert.equal(houseOf('198.51.100.256'), null);
  assert.equal(houseOf('not an address'), null);
  assert.equal(houseOf(''), null);
  // one /56, written every way, and with the device's own part changing
  const one = [
    '2001:db8:1234:5600::1',
    '2001:0db8:1234:56ff:aaaa:bbbb:cccc:dddd',
    '2001:DB8:1234:5642:0:0:0:9',
    '2001:db8:1234:56ab::192.0.2.1',
    'fe80::1%eth0'.replace('fe80::1', '2001:db8:1234:5601::7'),
  ];
  for (const a of one) assert.equal(houseOf(a), 'v6:20010db8123456', a);
  // the next /56 is another house
  assert.equal(houseOf('2001:db8:1234:5700::1'), 'v6:20010db8123457');
  for (const bad of ['2001:db8::1::2', '2001:db8:1:2:3:4:5:6:7', 'gggg::1', '1:2:3:4:5:6:7']) assert.equal(houseOf(bad), null, bad);
  // the slot ration counts one house's changing IPv6 addresses as one sender
  // (in memory only)
  const { env } = await service();
  assert.equal(await addressTag(env, '2001:db8:1234:5600::a'), await addressTag(env, '2001:db8:1234:56aa::b'));
  assert.notEqual(await addressTag(env, '198.51.100.7'), await addressTag(env, '198.51.100.8'));
});

// A device set up from the recovery key asks, as the owner's root, for the
// account the Worker took, so it extends the newest chain; a revoked device
// and a stranger are told nothing.
test('the newest account, for the owner and its devices only', async () => {
  const { env, call } = await service();
  const laptop = key(fixture.account.laptop_seed);
  const phone = key(fixture.account.phone_seed);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  let [status, body] = await call(owner, 'account-now');
  assert.equal(status, 200);
  assert.deepEqual(body.accounts, { [owner.pub]: null }, 'none taken yet');
  assert.equal(await take(fixture.account.two), 200);
  [status, body] = await call(owner, 'account-now');
  assert.equal(body.accounts[owner.pub], fixture.account.two);
  [status, body] = await call(laptop, 'account-now');
  assert.equal(body.accounts[owner.pub], fixture.account.two);
  assert.equal(await take(fixture.account.revoked), 200);
  assert.equal((await call(phone, 'account-now'))[0], 403, 'revoked');
  assert.equal((await call(boxA, 'account-now'))[0], 403, 'a box is not an owner');
  assert.equal((await call(key('77'.repeat(32)), 'account-now'))[0], 403, 'a stranger');
});

// "this box is mine" (storage/store/src/mine.rs): slots by random id, each
// written only by its own key, read by anyone, naming no owner
test('a box record is anyone\'s to read and only its slot\'s to change', async () => {
  const { call, env } = await service({ MINE_MOST: '3' });
  const list = async () => {
    const answer = await worker.fetch(new Request('https://storage/storage/mine-list', { method: 'POST', body: '{}' }), env);
    assert.equal(answer.status, 200);
    return (await answer.json()).records;
  };
  const sealed = (n) => n.toString(16).padStart(2, '0').repeat(259);
  const slotA = key(seed(0x21));
  const slotB = key(seed(0x22));
  const idA = 'a1'.repeat(32);
  const idB = 'b2'.repeat(32);
  assert.deepEqual(await list(), []);
  // a new slot is signed by the key it names
  assert.equal((await call(slotA, 'mine-put', { id: idA, slot: slotB.pub, sealed: sealed(1) }))[0], 403);
  assert.equal((await call(slotA, 'mine-put', { id: idA, slot: slotA.pub, sealed: sealed(1) }))[0], 200);
  // one length only
  assert.equal((await call(slotB, 'mine-put', { id: idB, slot: slotB.pub, sealed: 'ab'.repeat(258) }))[0], 403);
  assert.equal((await call(slotB, 'mine-put', { id: idB, slot: slotB.pub, sealed: sealed(2) }))[0], 200);
  assert.deepEqual(await list(), [{ id: idA, sealed: sealed(1) }, { id: idB, sealed: sealed(2) }]);
  // nobody else replaces or removes it, an owner's device included
  assert.equal((await call(slotB, 'mine-put', { id: idA, slot: slotB.pub, sealed: sealed(3) }))[0], 403);
  assert.equal((await call(owner, 'mine-put', { id: idA, slot: owner.pub, sealed: '' }))[0], 403);
  // its own key renames it, and hands it to a new key (a new generation)
  const next = key(seed(0x23));
  assert.equal((await call(slotA, 'mine-put', { id: idA, slot: next.pub, sealed: sealed(4) }))[0], 200);
  assert.equal((await call(slotA, 'mine-put', { id: idA, slot: slotA.pub, sealed: sealed(5) }))[0], 403);
  assert.deepEqual((await list())[0], { id: idA, sealed: sealed(4) });
  // the listing carries only ids and sealed bytes: no key, no time, no box
  assert.ok(!JSON.stringify(await list()).includes(next.pub));
  // there is room for so many slots; with all taken, a new one takes the
  // place of the oldest never written again on a later day (idB), not one
  // written since (idA)
  assert.equal((await call(stranger, 'mine-put', { id: 'c3'.repeat(32), slot: stranger.pub, sealed: sealed(6) }))[0], 200);
  later(86401);
  assert.equal((await call(next, 'mine-put', { id: idA, slot: next.pub, sealed: sealed(4) }))[0], 200);
  const fourth = key(seed(0x24));
  assert.equal((await call(fourth, 'mine-put', { id: 'd4'.repeat(32), slot: fourth.pub, sealed: sealed(7) }))[0], 200);
  assert.deepEqual((await list()).map((r) => r.id), [idA, 'c3'.repeat(32), 'd4'.repeat(32)]);
  // a removed one frees its room
  assert.equal((await call(next, 'mine-put', { id: idA, slot: next.pub, sealed: '' }))[0], 200);
  assert.equal((await call(slotB, 'mine-put', { id: idB, slot: slotB.pub, sealed: sealed(2) }))[0], 200);
  assert.deepEqual((await list()).map((r) => r.id), [idB, 'c3'.repeat(32), 'd4'.repeat(32)]);
  // a message is taken once
  const fixed = { nonce: 'ee'.repeat(16) };
  assert.equal((await call(slotB, 'mine-put', { id: idB, slot: slotB.pub, sealed: sealed(8) }, fixed))[0], 200);
  assert.equal((await call(slotB, 'mine-put', { id: idB, slot: slotB.pub, sealed: sealed(9) }, fixed))[0], 403);
});

// nothing proves a new slot is a member's, so new slots are rationed, and the
// fleet's owner clears a flood
test('new box record slots are rationed, and the fleet\'s owner clears a flood', async () => {
  const { call, env } = await service({ MINE_PER_ADDRESS: '3' });
  const sealed = 'ab'.repeat(259);
  const slot = (n) => key(seed(0x40 + n));
  const id = (n) => (n + 0x10).toString(16).repeat(64).slice(0, 64);
  // the test's calls all come from one (unknown) address: three a day
  for (let n = 0; n < 3; n += 1) assert.equal((await call(slot(n), 'mine-put', { id: id(n), slot: slot(n).pub, sealed }))[0], 200);
  assert.equal((await call(slot(3), 'mine-put', { id: id(3), slot: slot(3).pub, sealed }))[0], 403);
  // the ration is counted in memory: no address, keyed or not, is written
  assert.deepEqual([...env.STORAGE.get('fleet').kept.keys()].filter((k) => k.startsWith('minerate:')), []);
  // changing a slot one holds is not rationed
  assert.equal((await call(slot(0), 'mine-put', { id: id(0), slot: slot(0).pub, sealed: 'cd'.repeat(259) }))[0], 200);
  // a day on, more from the address
  later(86400);
  assert.equal((await call(slot(3), 'mine-put', { id: id(3), slot: slot(3).pub, sealed }))[0], 200);
  const madeAt = now();
  later(3600);
  assert.equal((await call(slot(4), 'mine-put', { id: id(4), slot: slot(4).pub, sealed }))[0], 200);
  // only the fleet's owner clears, and only what was made since the time given
  assert.equal((await call(stranger, 'mine-clear', { since: 0 }))[0], 403);
  assert.equal((await call(slot(0), 'mine-clear', { since: 0 }))[0], 403);
  const [status, answer] = await call(owner, 'mine-clear', { since: madeAt });
  assert.equal(status, 200);
  assert.equal(answer.cleared, 2);
  const list = await worker.fetch(new Request('https://storage/storage/mine-list', { method: 'POST', body: '{}' }), env);
  assert.deepEqual((await list.json()).records.map((r) => r.id), [id(0), id(1), id(2)]);
});

// a flood from many addresses: each address spends its own ration, and the
// slots members' devices keep writing are never the ones pushed out
test('a flood of box record slots locks no member out', async () => {
  const { call, env } = await service({ MINE_MOST: '4', MINE_PER_ADDRESS: '2' });
  const list = async () => (await (await worker.fetch(new Request('https://storage/storage/mine-list', { method: 'POST', body: '{}' }), env)).json()).records.map((r) => r.id);
  const sealed = 'ab'.repeat(259);
  let n = 0;
  const make = async (ip) => {
    n += 1;
    const k = key(seed(0x60 + n));
    const id = (0x100 + n).toString(16).repeat(22).slice(0, 64);
    return [(await call(k, 'mine-put', { id, slot: k.pub, sealed }, {}, ip))[0], k, id];
  };
  // a member's two slots, written again the next day by their device
  const [s1, m1, a] = await make('2001:db8:1:1::5');
  const [s2, m2, b] = await make('2001:db8:1:1::6');
  assert.deepEqual([s1, s2], [200, 200]);
  // one IPv6 /56 is one address: its ration is spent
  assert.equal((await make('2001:db8:1:1:ffff::1'))[0], 403);
  assert.equal((await make('2001:db8:1:2::1'))[0], 403);
  later(86401);
  assert.equal((await call(m1, 'mine-put', { id: a, slot: m1.pub, sealed }, {}, '2001:db8:1:1::5'))[0], 200);
  assert.equal((await call(m2, 'mine-put', { id: b, slot: m2.pub, sealed }, {}, '2001:db8:1:1::5'))[0], 200);
  // a flood from many addresses fills the rest and keeps going; writing its
  // own slots again at once earns them nothing
  for (let i = 0; i < 6; i += 1) {
    const [st, k, id] = await make(`198.51.100.${i + 1}`);
    assert.equal(st, 200);
    assert.equal((await call(k, 'mine-put', { id, slot: k.pub, sealed: 'cd'.repeat(259) }))[0], 200);
  }
  const ids = await list();
  assert.equal(ids.length, 4);
  assert.ok(ids.includes(a) && ids.includes(b), 'the member\'s slots stay');
  // a new member still gets a slot, from an address of their own
  const [s3, , c] = await make('203.0.113.9');
  assert.equal(s3, 200);
  assert.ok((await list()).includes(c));
  // slots never written again are gone after a week; written ones stay
  later(7 * 86400 + 1);
  assert.deepEqual((await list()).sort(), [a, b].sort());
  // and those after a month unwritten
  later(30 * 86400);
  assert.deepEqual(await list(), []);
});

// the ration is per IPv4 address or IPv6 /56, and nothing counts everyone
// together: one sender cannot spend the others'
test('new box record slots are rationed per address only', async () => {
  const { call } = await service({ MINE_PER_ADDRESS: '1', MINE_MOST: '200' });
  const sealed = 'ab'.repeat(259);
  let n = 0;
  const make = async (ip) => {
    n += 1;
    const k = key(seed(0x80 + n));
    return (await call(k, 'mine-put', { id: (0x200 + n).toString(16).repeat(22).slice(0, 64), slot: k.pub, sealed }, {}, ip))[0];
  };
  assert.equal(await make('2001:db8:5:5::1'), 200);
  assert.equal(await make('2001:db8:5:5:ffff::2'), 403, 'the same /64');
  assert.equal(await make('2001:db8:5:6::1'), 403, 'another /64 of the same /56');
  assert.equal(await make('2001:db8:5:100::1'), 200, 'another /56');
  assert.equal(await make('192.0.2.1'), 200);
  assert.equal(await make('192.0.2.1'), 403);
  // more senders in an hour than any count in all would let through
  for (let i = 0; i < 80; i += 1) assert.equal(await make(`198.18.${i >> 8}.${i & 255}`), 200);
});

// the ration is spent only on a slot taken: one refused (no room, or a
// message taken before) costs nothing
test('a refused box record slot spends no ration', async () => {
  const { call } = await service({ MINE_PER_ADDRESS: '2', MINE_MOST: '2' });
  const sealed = 'ab'.repeat(259);
  const k = (n) => key(seed(0xa0 + n));
  const id = (n) => (0x300 + n).toString(16).repeat(22).slice(0, 64);
  const put = (n, ip, tweak = {}) => call(k(n), 'mine-put', { id: id(n), slot: k(n).pub, sealed }, tweak, ip).then((a) => a[0]);
  // the board full of proven slots, from other addresses
  assert.equal(await put(0, '192.0.2.10'), 200);
  assert.equal(await put(1, '192.0.2.11'), 200);
  later(86400);
  assert.equal(await put(0, '192.0.2.10'), 200);
  assert.equal(await put(1, '192.0.2.11'), 200);
  // no room: refused, again and again, and nothing spent
  for (let i = 0; i < 5; i += 1) assert.equal(await put(2, '192.0.2.20'), 403);
  // room again: the address still has both
  assert.equal((await call(k(0), 'mine-put', { id: id(0), slot: k(0).pub, sealed: '' }))[0], 200);
  assert.equal((await call(k(1), 'mine-put', { id: id(1), slot: k(1).pub, sealed: '' }))[0], 200);
  assert.equal(await put(2, '192.0.2.20'), 200);
  // a message older than the key's last is refused, and costs nothing either
  assert.equal((await call(k(2), 'mine-put', { id: id(6), slot: k(2).pub, sealed }, { at: now() - 1 }, '192.0.2.20'))[0], 403);
  assert.equal(await put(3, '192.0.2.20'), 200);
  assert.equal(await put(4, '192.0.2.20'), 403, 'two a day');
});

// at the cap a new slot replaces the oldest fresh one; proven slots stay
test('a full board pushes out fresh slots only, oldest first', async () => {
  const { call, env } = await service({ MINE_MOST: '3' });
  const list = async () => (await (await worker.fetch(new Request('https://storage/storage/mine-list', { method: 'POST', body: '{}' }), env)).json()).records.map((r) => r.id);
  const sealed = 'ab'.repeat(259);
  const k = (n) => key(seed(0xc0 + n));
  const id = (n) => (0x400 + n).toString(16).repeat(22).slice(0, 64);
  const put = (n) => call(k(n), 'mine-put', { id: id(n), slot: k(n).pub, sealed }, {}, `192.0.2.${100 + n}`).then((a) => a[0]);
  assert.equal(await put(0), 200);
  later(86400);
  assert.equal(await put(0), 200, 'written again a day on: proven');
  assert.equal(await put(1), 200);
  later(10);
  assert.equal(await put(2), 200);
  // rewritten within the day: still fresh
  assert.equal(await put(1), 200);
  later(10);
  assert.equal(await put(3), 200);
  assert.deepEqual((await list()).sort(), [id(0), id(2), id(3)].sort(), 'the oldest fresh went');
  later(10);
  assert.equal(await put(4), 200);
  assert.deepEqual((await list()).sort(), [id(0), id(3), id(4)].sort());
  // every slot proven: a new one is refused, none pushed out
  later(86400);
  for (const n of [3, 4]) assert.equal(await put(n), 200);
  assert.equal(await put(5), 403);
  assert.deepEqual((await list()).sort(), [id(0), id(3), id(4)].sort());
});

// rows written before slots expired: kept as written when this runs, for a month
test('box record slots from before expiry are kept a full month', async () => {
  const { call, env } = await service();
  const list = async () => (await (await worker.fetch(new Request('https://storage/storage/mine-list', { method: 'POST', body: '{}' }), env)).json()).records.map((r) => r.id);
  const fleet = env.STORAGE.get('fleet');
  const old = 'e5'.repeat(32);
  fleet.kept.set(`mine:${old}`, { slot: 'aa'.repeat(32), sealed: 'ab'.repeat(259), made: 1 });
  assert.deepEqual(await list(), [old]);
  assert.equal(fleet.kept.get(`mine:${old}`).again, true);
  // not pushed out by new slots either
  later(8 * 86400);
  assert.deepEqual(await list(), [old]);
  later(23 * 86400);
  assert.deepEqual(await list(), []);
  void call;
});

// Members an admin removed (docs/design/storage.md, Removing a member): the
// users Worker's table, signed with its names key, is taken; a removed
// owner's devices and root are refused everything, its leases too; after the
// grace what is kept for it goes; the other owner is served as before, and a
// table not signed with the names key, or one that drops a removal, changes nothing.
test('legacy removal refuses access but a local grace timer cannot authorize deletion', async () => {
  const names = key(seed(0x31));
  const liar = key(seed(0x32));
  const other = fixture.account.other_owner;
  const otherDevice = key(fixture.account.other_seed);
  const { env, call } = await service({ OWNERS: other, NAMES_KEY: names.pub, REMOVED_EVERY: '0', REMOVED_GRACE: '100' });
  let table = { removed: [] };
  let by = names;
  let asks = 0;
  env.USERS = {
    fetch: async (req) => {
      if (String(req.url ?? req).endsWith('/v1/roots')) {
        // each owner's first root still in force
        const text = JSON.stringify({ roots: { [owner.pub]: owner.pub, [other]: other }, count: 9 });
        const signature = hex(await names.sign(new TextEncoder().encode(ROOTS_CONTEXT + text)));
        return new Response(JSON.stringify({ table: text, signature }));
      }
      if (String(req.url ?? req).endsWith('/v1/policies')) {
        const policies = Object.fromEntries([owner.pub, other].map((k) => [k, { state: 'active', revision: 0, since: 0, deadline: 0 }]));
        const text = JSON.stringify({ policies, count: 9, issued: now() });
        return new Response(JSON.stringify({ table: text, signature: hex(await names.sign(new TextEncoder().encode(POLICY_CONTEXT + text))) }));
      }
      asks += 1;
      const text = JSON.stringify({ ...table, count: 9 });
      const signature = hex(await by.sign(new TextEncoder().encode(REMOVED_CONTEXT + text)));
      return new Response(JSON.stringify({ table: text, signature }));
    },
  };
  serving(env);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  const signers = async () => new Set(await (await env.STORAGE.get(env.STORAGE.idFromName('fleet'))
    .fetch('https://storage/internal/signers', { method: 'POST' })).json());
  assert.equal(await take(fixture.account.other), 200);
  assert.equal(await take(fixture.account.two), 200);
  const OTHER_LEASE = fixture.account.other_stripe.lease;
  assert.deepEqual(await call(boxB, 'claim', { lease: OTHER_LEASE, target: PLACE, seen_gen: 0, owner: other }), [200, { granted: true, gen: 0 }]);
  assert.deepEqual(await call(boxA, 'claim', { lease: LEASE, target: PLACE, seen_gen: 0 }), [200, { granted: true, gen: 0 }]);
  assert.equal((await call(otherDevice, 'status'))[0], 200);
  assert.ok(asks > 0, 'the users Worker is asked');

  // a table someone else signed names the fleet's owner: nothing changes
  by = liar;
  table = { removed: [owner.pub] };
  assert.equal((await call(owner, 'status'))[0], 200);
  assert.ok((await signers()).has(owner.pub));

  by = names;
  table = { removed: [other] };
  later(1);
  assert.equal((await call(otherDevice, 'status'))[0], 403, 'its device');
  assert.equal((await call(otherDevice, 'account-now'))[0], 403);
  const all = await signers();
  assert.equal(all.has(otherDevice.pub) || all.has(other), false, 'not through the relay');
  assert.equal(await take(fixture.account.other), 403, 'its account is not taken');
  assert.equal((await call(boxB, 'claim', { lease: OTHER_LEASE, target: PLACE, seen_gen: 0, owner: other }))[0], 400, 'no lease in its space');
  // the fleet's owner as before, and the owners it sees no longer name it
  const [st, mine] = await call(owner, 'status');
  assert.equal(st, 200);
  assert.deepEqual(Object.keys(mine.owners), [owner.pub]);
  assert.ok(all.has(owner.pub));
  // a table that no longer names it takes nothing back
  table = { removed: [] };
  later(1);
  assert.equal((await call(otherDevice, 'status'))[0], 403);

  const kept = () => [...env.STORAGE.get('fleet').kept.keys()];
  assert.ok(kept().includes(`account:${other}`));
  assert.ok(kept().some((k) => k.startsWith(`lease:${other}:`)));
  // before the grace, kept; after it, gone, and the owner's own rows stay
  await env.STORAGE.get('fleet').ring();
  assert.ok(kept().includes(`account:${other}`));
  later(100);
  await env.STORAGE.get('fleet').ring();
  assert.equal(kept().includes(`account:${other}`), true, 'legacy timer is not an ordered purge');
  assert.equal(kept().some((k) => k.startsWith(`lease:${other}:`)), true);
  assert.ok(kept().includes('account'));
  assert.ok(kept().some((k) => k.startsWith(`lease:${owner.pub}:`)));
  assert.equal((await call(otherDevice, 'status'))[0], 403, 'and for good');
  assert.equal((await call(owner, 'status'))[0], 200);
});

test('with no names key or users Worker, nobody is removed and nothing is asked', async () => {
  const { env, call } = await service({ OWNERS: fixture.account.other_owner, REMOVED_EVERY: '0' });
  let asks = 0;
  env.USERS = { fetch: async () => { asks += 1; return new Response('{}'); } };
  assert.equal((await call(owner, 'status'))[0], 200);
  assert.equal(asks, 0);
});

test('export keeps downloads and repair, blocks uploads, extends safely and purges only by terminal order', async () => {
  const names = key(seed(0x61)); const other = fixture.account.other_owner; const member = key(fixture.account.other_seed);
  const { env } = await service({ OWNERS: other, NAMES_KEY: names.pub, POLICY_EVERY: '0' });
  let policy = { state: 'active', revision: 0, since: 0, deadline: 0 }; let count = 20; let up = true;
  env.USERS = { fetch: async (req) => {
    if (!up) throw new Error('authority unavailable');
    const path = new URL(req.url).pathname;
    let table; let context;
    if (path === '/v1/policies') {
      table = { policies: { [owner.pub]: { state: 'active', revision: 0, since: 0, deadline: 0 }, [other]: policy }, count, issued: now() }; context = POLICY_CONTEXT;
    } else if (path === '/v1/roots') { table = { roots: { [owner.pub]: owner.pub, [other]: other }, count }; context = ROOTS_CONTEXT; }
    else { table = { removed: [], count }; context = REMOVED_CONTEXT; }
    const text = JSON.stringify(table); return new Response(JSON.stringify({ table: text, signature: hex(await names.sign(new TextEncoder().encode(context + text))) }));
  } };
  serving(env);
  const take = await worker.fetch(new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: fixture.account.other }) }), env);
  assert.equal(take.status, 200);
  const { sending } = await import('./worker.js');
  const relay = async (op, path = 'pieces/test', who = member) => {
    const { frame } = await sealRequest({ op, name: `o/${other}/${path}`, to: unhex(boxA.pub) }, who.sign, unhex(who.pub));
    return sending(boxA.pub, frame, env);
  };
  assert.equal(await relay(OP.put), true);
  policy = { state: 'export', revision: 1, since: now(), deadline: now() + 100 }; count += 1;
  assert.equal(await relay(OP.put), false, 'a prior positive signer cache does not permit uploads');
  assert.equal(await relay(OP.delete), false);
  assert.equal(await relay(OP.get), true);
  assert.equal(await relay(OP.put, 'account'), true, 'credential chain maintenance stays available');
  assert.equal(await relay(OP.put, 'pieces/test', boxB), true, 'repair also needs the box edge immutable admission check');
  later(101);
  assert.equal(await relay(OP.get), false);
  await env.STORAGE.get('fleet').ring();
  assert.ok(env.STORAGE.get('fleet').kept.has(`account:${other}`), 'expired export alone never deletes');
  policy = { ...policy, revision: 2, deadline: now() + 100 }; count += 1;
  assert.equal(await relay(OP.get), true, 'accepted extension restores the export window only');
  assert.equal(await relay(OP.put), false);
  await assert.rejects(usersPolicy(env, count + 1), /stale/);
  up = false;
  // the users Worker out of reach: the last signed table taken still holds
  assert.equal(await relay(OP.get), true, 'the last signed table still applies');
  assert.equal(await relay(OP.put), false, 'and still refuses uploads');
  later(301);
  assert.equal(await relay(OP.get), false, 'past its export deadline either way');
  assert.equal(await relay(OP.put, 'account'), true, 'safe credential maintenance does not depend on policy availability');
  await env.STORAGE.get('fleet').ring();
  assert.ok(env.STORAGE.get('fleet').kept.has(`account:${other}`));
  up = true; later(101); policy = { ...policy, state: 'purged', revision: 3 }; count += 1;
  await env.STORAGE.get('fleet').ring();
  assert.equal(env.STORAGE.get('fleet').kept.has(`account:${other}`), false, 'terminal ordered purge authorizes metadata removal');
  assert.equal(policyAllows(policy, 'read', now()), false);
  assert.equal(policyAllows(policy, 'credentials', now()), true);
});

// Racing hand-overs, honest and adversarial (storage/net/examples/fixture.rs,
// race_cases): the service takes exactly what the Rust rule takes
test('racing hand-overs: the same rule as the boxes', async () => {
  for (const c of fixture.races) {
    const held = decodeAccount(unhex(c.held));
    const next = decodeAccount(unhex(c.new));
    assert.notEqual(await accountCheck(next, hex(next.owner)), null, c.name);
    assert.notEqual(await accountCheck(held, hex(held.owner)), null, c.name);
    assert.equal(replacesAccount(next, held), c.takes, c.name);
  }
  // a service holding the thief's chain keeps the owner's of the same length
  const c = fixture.races.find((x) => x.name === 'owner over thief');
  const owner = c.new;
  const { env } = await service({ OWNERS: hex(decodeAccount(unhex(owner)).owner) });
  const roots = {};
  await anchored(env, roots);
  const o = hex(decodeAccount(unhex(owner)).owner);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  roots[o] = (await accountCheck(decodeAccount(unhex(c.held)), o)).root;
  assert.equal(await take(c.held), 200);
  roots[o] = (await accountCheck(decodeAccount(unhex(owner)), o)).root;
  later(11);
  assert.equal(await take(owner), 200);
  roots[o] = (await accountCheck(decodeAccount(unhex(c.held)), o)).root;
  later(11);
  assert.equal(await take(c.held), 409, 'the thief never takes it back, even where the anchor held its root');
});

// A small-order key verifies forged signatures under a plain Ed25519 check:
// here it signs nothing (the identity point, R the identity and S zero)
test('a small-order key signs nothing', async () => {
  const identity = new Uint8Array(32); identity[0] = 1;
  const sig = new Uint8Array(64); sig[0] = 1;
  assert.equal(smallOrder(identity), true);
  assert.equal(smallOrder(unhex(fixture.owner)), false);
  const kp = { owner: identity, signedPart: new TextEncoder().encode('anything'), signature: sig };
  assert.equal(await keepValid(kp, new Set([hex(identity)])), false);
});

// a link signed again (the same body, another signature) is the same link:
// a box holding the copy takes the chain that goes on from the original
test('a link signed again is the same link', () => {
  const handed = decodeAccount(unhex(fixture.account.handed));
  const twin = decodeAccount(unhex(fixture.account.handed));
  const last = twin.links[twin.links.length - 1];
  const raw = Uint8Array.from(last.raw);
  raw[raw.length - 1] ^= 1;
  last.raw = raw;
  assert.equal(replacesAccount(handed, twin), true);
  const shorter = decodeAccount(unhex(fixture.account.handed));
  shorter.links.pop();
  assert.equal(replacesAccount(handed, shorter), true);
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

// The service takes an account only at the root the users Worker's signed
// table holds for it: a chain at another root is refused, and when the table
// cannot be read no new chain is taken (storage/net/src/removed.rs, RootGate)
test('an account only at the root the users log holds', async () => {
  const names = key(seed(0x41));
  const { env } = await service({ NAMES_KEY: names.pub });
  let roots = { [owner.pub]: 'aa'.repeat(32) };
  let up = true;
  env.USERS = {
    fetch: async () => {
      if (!up) return new Response('down', { status: 503 });
      const text = JSON.stringify({ roots, count: 3 });
      const signature = hex(await names.sign(new TextEncoder().encode(ROOTS_CONTEXT + text)));
      return new Response(JSON.stringify({ table: text, signature }));
    },
  };
  serving(env);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  assert.equal(await take(fixture.account.two), 409, 'another root in the log');
  roots = { [owner.pub]: owner.pub };
  later(11);
  assert.equal(await take(fixture.account.two), 200);
  up = false;
  later(11);
  assert.equal(await take(fixture.account.handed), 503, 'the log cannot be read: nothing new');
});

// with no users Worker to anchor a root, a service takes the first root's
// chains only: no hand-over
test('no anchor, no hand-over', async () => {
  const { env } = await service();
  serving(env);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  assert.equal(await take(fixture.account.revoked), 200);
  assert.equal(await take(fixture.account.handed), 409);
});

// The roots a log moved on from load once, for every caller at once, and
// rows of the first shape (one value holding them all) move to one row each
test('root refresh stays single flight until its durable rows are published', async () => {
  const kept = new Map();
  let entered, release;
  const writing = new Promise((r) => { entered = r; });
  const resume = new Promise((r) => { release = r; });
  let paused = false;
  const storage = {
    get: async (k) => structuredClone(kept.get(k)),
    put: async (k, v) => {
      if (k === `roots-held:${owner.pub}` && !paused) {
        paused = true;
        entered();
        await resume;
      }
      kept.set(k, structuredClone(v));
    },
    delete: async (k) => void kept.delete(k),
    list: async ({ prefix = '' } = {}) => new Map([...kept].filter(([k]) => k.startsWith(prefix))),
  };
  const names = key(seed(0x51));
  let reads = 0;
  const env = { NAMES_KEY: names.pub, USERS: {
    fetch: async () => {
      reads += 1;
      const text = JSON.stringify({ roots: { [owner.pub]: reads === 1 ? owner.pub : boxA.pub }, count: reads + 2 });
      const signature = hex(await names.sign(new TextEncoder().encode(ROOTS_CONTEXT + text)));
      return new Response(JSON.stringify({ table: text, signature }));
    },
  } };
  const s = new Storage({ storage }, env);
  const first = s.readRoots(now());
  await writing;
  const second = s.readRoots(now() + 1);
  try {
    await new Promise((r) => setImmediate(r));
    assert.equal(reads, 1, 'the second request must await publication of the first');
  } finally {
    release();
    await Promise.all([first, second]);
  }
  assert.deepEqual(await Promise.all([first, second]), [true, true]);
  assert.equal(await s.readRoots(now() + 2), true);
  assert.equal(reads, 2);
  const restarted = new Storage({ storage }, env);
  await restarted.loadRoots();
  assert.equal(restarted.rootsHeld.get(owner.pub), boxA.pub, 'a restart keeps the newest root');
  assert.equal(restarted.rootsGone.has(`${owner.pub}:${owner.pub}`), true, 'the previous root stays revoked');
  assert.equal(kept.get('roots-count'), 4);
});

test('the roots moved on from load once and keep their old rows', async () => {
  const kept = new Map([['roots-gone', ['aa:bb']], ['roots-held', [['aa', 'cc']]]]);
  let lists = 0;
  const storage = {
    get: async (k) => structuredClone(kept.get(k)),
    put: async (k, v) => void kept.set(k, structuredClone(v)),
    delete: async (k) => void kept.delete(k),
    list: async ({ prefix = '' } = {}) => {
      lists += 1;
      await new Promise((r) => setTimeout(r, 5));
      return new Map([...kept].filter(([k]) => k.startsWith(prefix)));
    },
  };
  const s = new Storage({ storage }, {});
  // no anchor: the first root only, so 'bb' would be refused anyway; 'aa' is the owner
  kept.set('roots-gone', ['aa:aa']);
  const both = await Promise.all([s.rootRefused('aa', 'aa'), s.rootRefused('aa', 'aa'), s.rootRefused('aa', 'aa')]);
  assert.deepEqual(both, [true, true, true], 'every caller sees the gone root');
  assert.equal(lists, 2, 'read once');
  assert.equal(kept.has('roots-gone'), false);
  assert.equal(kept.get('roots-gone:aa:aa'), 1);
  assert.equal(kept.get('roots-held:aa'), 'cc');
});

// The users log unreadable: what is held stays; a revoke (an extension at
// the root held that adds no one) is taken, anything else waits
test('a revoke goes through while the users log cannot be read', async () => {
  const { env, call } = await service();
  const roots = { [owner.pub]: owner.pub };
  await anchored(env, roots);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  const reachable = env.USERS;
  env.USERS = { fetch: async () => { throw new Error('down'); } };
  assert.equal(await take(fixture.account.two), 503, 'nothing held: a new chain waits');
  env.USERS = reachable;
  later(11);
  assert.equal(await take(fixture.account.two), 200);
  env.USERS = { fetch: async () => { throw new Error('down'); } };
  later(11);
  assert.equal(await take(fixture.account.revoked), 200, 'the revoke');
  assert.equal((await call(key(fixture.account.phone_seed), 'status'))[0], 403);
});

// Two chains put at once while the roots are read: the second, checked
// against what the first replaced, is refused, as a box refuses it
test('an account put meanwhile is not overwritten', async () => {
  const { env } = await service();
  const roots = { [owner.pub]: owner.pub };
  await anchored(env, roots);
  const take = async (h) => (await worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: h }) }), env)).status;
  assert.equal(await take(fixture.account.two), 200);
  const reachable = env.USERS;
  let release;
  const gate = new Promise((r) => { release = r; });
  env.USERS = { fetch: async (req) => { await gate; return reachable.fetch(req); } };
  later(11);
  const both = Promise.all([take(fixture.account.revoked), take(fixture.account.revoked)]);
  await new Promise((r) => setTimeout(r, 20));
  release();
  const statuses = (await both).sort();
  assert.deepEqual(statuses, [200, 409]);
});

// An account body is counted as it is read, whatever its length header says
test('account bodies are bounded as read', async () => {
  const { readUpTo } = await import('./worker.js');
  const stream = (n) => new ReadableStream({ start(c) { c.enqueue(new Uint8Array(n)); c.enqueue(new Uint8Array(n)); c.close(); } });
  assert.equal((await readUpTo(stream(10), 20)).length, 20);
  await assert.rejects(readUpTo(stream(11), 20));
});

// The bounds on one link, and so on a whole account, match the boxes'
test('an account body takes the longest chain the bounds allow', async () => {
  const { MOST_LINK_BYTES, MOST_ACCOUNT_BYTES, MOST_ACCOUNT_BODY } = await import('./worker.js');
  assert.equal(MOST_LINK_BYTES, 22736, 'account.rs MOST_LINK_BYTES');
  assert.ok(MOST_ACCOUNT_BODY >= 2 * MOST_ACCOUNT_BYTES + 32, 'the longest account in hex, with its JSON');
});

// An account is kept in parts, each under a stored value's limit; a row of
// the first shape (the chain in hex, in itself) still reads
test('a long account is kept in parts', async () => {
  const kept = new Map();
  const storage = {
    get: async (k) => structuredClone(kept.get(k)),
    put: async (k, v) => {
      if (v instanceof Uint8Array && v.length > 2_000_000) throw new Error('value too large');
      kept.set(k, structuredClone(v));
    },
    delete: async (k) => void kept.delete(k),
    list: async ({ prefix = '' } = {}) => new Map([...kept].filter(([k]) => k.startsWith(prefix))),
  };
  const s = new Storage({ storage }, { OWNER: 'aa' });
  const bytes = new Uint8Array(3_000_000).map((_, i) => i % 251);
  // compared by length and a few bytes: a failing assert never prints megabytes
  const same = (a, b) => a.length === b.length && [0, 1, 1_048_575, 1_048_576, b.length - 1].every((i) => i >= b.length || a[i] === b[i]);
  await s.putAccount('aa', { bytes, hash: 'h1', devices: ['d'], root: 'aa' }, undefined);
  assert.ok(same((await s.getAccount('aa')).bytes, bytes));
  assert.equal([...kept.keys()].filter((k) => k.startsWith('account#')).length, 3, 'three parts of 1 MiB');
  const before = await storage.get('account');
  await s.putAccount('aa', { bytes: new Uint8Array([1, 2]), hash: 'h2', devices: [], root: 'aa' }, before);
  assert.ok(same((await s.getAccount('aa')).bytes, new Uint8Array([1, 2])));
  assert.equal([...kept.keys()].filter((k) => k.startsWith('account#')).length, 1, 'the old parts gone');
  kept.set('account:bb', { bytes: 'ef01', devices: [], root: 'bb' });
  assert.ok(same((await s.getAccount('bb')).bytes, new Uint8Array([0xef, 0x01])));
});

// A crash can persist the negative fact before replacing the held-root row.
// Neither the old cached table nor that provisional row may revive the root.
test('a retired membership root stays refused through interrupted persistence and stale restart', async () => {
  const kept = new Map();
  let interrupt = false;
  const storage = {
    get: async (k) => structuredClone(kept.get(k)),
    put: async (k, v) => {
      if (interrupt && k === `roots-held:${owner.pub}`) throw new Error('interrupted before held replacement');
      kept.set(k, structuredClone(v));
    },
    delete: async (k) => void kept.delete(k),
    list: async ({ prefix = '' } = {}) => new Map([...kept].filter(([k]) => k.startsWith(prefix))),
  };
  const names = key(seed(0x51));
  let roots = { [owner.pub]: owner.pub, [boxB.pub]: boxB.pub };
  let count = 3;
  let up = true;
  const env = { NAMES_KEY: names.pub, ROOTS_EVERY: "10", USERS: {
    fetch: async () => {
      if (!up) return new Response('down', { status: 503 });
      const table = JSON.stringify({ roots, count });
      const signature = hex(await names.sign(new TextEncoder().encode(ROOTS_CONTEXT + table)));
      return new Response(JSON.stringify({ table, signature }));
    },
  } };
  const first = new Storage({ storage }, env);
  assert.deepEqual(new Set(await first.members()), new Set([owner.pub, boxB.pub]));
  roots = { [owner.pub]: '00'.repeat(32), [boxB.pub]: boxB.pub };
  count = 4;
  interrupt = true;
  later(11);
  assert.deepEqual(await first.members(), [boxB.pub], 'the cached positive table cannot override the durable retired root');
  assert.equal(kept.get(`roots-gone:${owner.pub}:${owner.pub}`), 1);
  assert.equal(kept.get(`roots-held:${owner.pub}`), owner.pub, 'crash boundary: the old held row still exists');
  // Restart before the positive row and count advanced, with the users service down.
  up = false;
  interrupt = false;
  const offline = new Storage({ storage }, env);
  assert.deepEqual(await offline.members(), [boxB.pub], 'provisional membership respects the persisted negative fact');
  // A correctly signed stale table at the last persisted count also cannot revive it.
  up = true;
  roots = { [owner.pub]: owner.pub, [boxB.pub]: boxB.pub };
  count = 3;
  const stale = new Storage({ storage }, env);
  assert.deepEqual(await stale.members(), [boxB.pub], 'signed stale membership does not undo retirement');
  up = false;
  assert.deepEqual(await new Storage({ storage }, env).members(), [boxB.pub]);
});

test('an old policy table allows downloads only, and only for a day; uploads need a fresh one', async () => {
  const names = key(seed(0x62)); const other = fixture.account.other_owner; const member = key(fixture.account.other_seed);
  const { env } = await service({ OWNERS: other, NAMES_KEY: names.pub, POLICY_EVERY: '0' });
  let up = true;
  env.USERS = { fetch: async (req) => {
    if (!up) throw new Error('authority unavailable');
    const path = new URL(req.url).pathname;
    let table; let context;
    if (path === '/v1/policies') { table = { policies: { [owner.pub]: { state: 'active', revision: 0, since: 0, deadline: 0 }, [other]: { state: 'active', revision: 0, since: 0, deadline: 0 } }, count: 5, issued: now() }; context = POLICY_CONTEXT; }
    else if (path === '/v1/roots') { table = { roots: { [owner.pub]: owner.pub, [other]: other }, count: 5 }; context = ROOTS_CONTEXT; }
    else { table = { removed: [], count: 5 }; context = REMOVED_CONTEXT; }
    const text = JSON.stringify(table); return new Response(JSON.stringify({ table: text, signature: hex(await names.sign(new TextEncoder().encode(context + text))) }));
  } };
  serving(env);
  assert.equal((await worker.fetch(new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: fixture.account.other }) }), env)).status, 200);
  const { sending } = await import('./worker.js');
  const relay = async (op) => {
    const { frame } = await sealRequest({ op, name: `o/${other}/pieces/test`, to: unhex(boxA.pub) }, member.sign, unhex(member.pub));
    return sending(boxA.pub, frame, env);
  };
  assert.equal(await relay(OP.put), true);
  up = false;
  later(301);
  assert.equal(await relay(OP.put), false, 'no upload on a table five minutes old');
  assert.equal(await relay(OP.get), true, 'downloads go on');
  later(24 * 60 * 60);
  assert.equal(await relay(OP.get), false, 'but not for more than a day');
  up = true;
  assert.equal(await relay(OP.put), true, 'a fresh table opens uploads again');
});

test('a policy table without its issue time is never used', async () => {
  const names = key(seed(0x63)); const other = fixture.account.other_owner; const member = key(fixture.account.other_seed);
  const { env } = await service({ OWNERS: other, NAMES_KEY: names.pub, POLICY_EVERY: '0' });
  env.USERS = { fetch: async (req) => {
    const path = new URL(req.url).pathname;
    let table; let context;
    if (path === '/v1/policies') { table = { policies: { [owner.pub]: { state: 'active', revision: 0, since: 0, deadline: 0 }, [other]: { state: 'active', revision: 0, since: 0, deadline: 0 } }, count: 5 }; context = POLICY_CONTEXT; }
    else if (path === '/v1/roots') { table = { roots: { [owner.pub]: owner.pub, [other]: other }, count: 5 }; context = ROOTS_CONTEXT; }
    else { table = { removed: [], count: 5 }; context = REMOVED_CONTEXT; }
    const text = JSON.stringify(table); return new Response(JSON.stringify({ table: text, signature: hex(await names.sign(new TextEncoder().encode(context + text))) }));
  } };
  serving(env);
  assert.equal((await worker.fetch(new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: fixture.account.other }) }), env)).status, 200);
  const { sending } = await import('./worker.js');
  const relay = async (op) => {
    const { frame } = await sealRequest({ op, name: `o/${other}/pieces/test`, to: unhex(boxA.pub) }, member.sign, unhex(member.pub));
    return sending(boxA.pub, frame, env);
  };
  assert.equal(await relay(OP.put), false);
  assert.equal(await relay(OP.get), false);
  // nor one kept from before, once the users Worker is out of reach
  env.STORAGE.get('fleet').kept.set('policy-table', { policies: { [other]: { state: 'active', revision: 0, since: 0, deadline: 0 } }, count: 5 });
  env.USERS = { fetch: async () => { throw new Error('out of reach'); } };
  assert.equal(await relay(OP.get), false);
});

test('relay frames ask the fleet object for the policy once a window, not once a frame', async () => {
  const names = key(seed(0x62)); const other = fixture.account.other_owner; const member = key(fixture.account.other_seed);
  const { env } = await service({ OWNERS: other, NAMES_KEY: names.pub });
  env.USERS = { fetch: async (req) => {
    const path = new URL(req.url).pathname;
    let table; let context;
    if (path === '/v1/policies') {
      table = { policies: { [owner.pub]: { state: 'active', revision: 0, since: 0, deadline: 0 }, [other]: { state: 'active', revision: 0, since: 0, deadline: 0 } }, count: 20, issued: now() }; context = POLICY_CONTEXT;
    } else if (path === '/v1/roots') { table = { roots: { [owner.pub]: owner.pub, [other]: other }, count: 20 }; context = ROOTS_CONTEXT; }
    else { table = { removed: [], count: 20 }; context = REMOVED_CONTEXT; }
    const text = JSON.stringify(table); return new Response(JSON.stringify({ table: text, signature: hex(await names.sign(new TextEncoder().encode(context + text))) }));
  } };
  serving(env);
  assert.equal((await worker.fetch(new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: fixture.account.other }) }), env)).status, 200);
  const fleet = env.STORAGE.get('fleet');
  const asked = [];
  const fetch = fleet.fetch.bind(fleet);
  fleet.fetch = (url, init) => { if (String(url).endsWith('/internal/policy')) asked.push(url); return fetch(url, init); };
  const { sending } = await import('./worker.js');
  for (let i = 0; i < 20; i += 1) {
    const { frame } = await sealRequest({ op: OP.put, name: `o/${other}/pieces/p${i}`, to: unhex(boxA.pub) }, member.sign, unhex(member.pub));
    assert.equal(await sending(boxA.pub, frame, env), true);
  }
  assert.equal(asked.length, 1);
  later(31);
  const { frame } = await sealRequest({ op: OP.put, name: `o/${other}/pieces/late`, to: unhex(boxA.pub) }, member.sign, unhex(member.pub));
  assert.equal(await sending(boxA.pub, frame, env), true);
  assert.equal(asked.length, 2);
});

test('a kept relay decision is never another name\'s: a newline in a name, and names under no owner, are each their own', async () => {
  const names = key(seed(0x63)); const other = fixture.account.other_owner; const member = key(fixture.account.other_seed);
  const { env } = await service({ OWNERS: other, NAMES_KEY: names.pub, POLICY_EVERY: '120' });
  const exported = { state: 'export', revision: 1, since: now(), deadline: now() + 1000 };
  env.USERS = { fetch: async (req) => {
    const path = new URL(req.url).pathname;
    let table; let context;
    if (path === '/v1/policies') {
      table = { policies: { [owner.pub]: { state: 'active', revision: 0, since: 0, deadline: 0 }, [other]: exported }, count: 20, issued: now() }; context = POLICY_CONTEXT;
    } else if (path === '/v1/roots') { table = { roots: { [owner.pub]: owner.pub, [other]: other }, count: 20 }; context = ROOTS_CONTEXT; }
    else { table = { removed: [], count: 20 }; context = REMOVED_CONTEXT; }
    const text = JSON.stringify(table); return new Response(JSON.stringify({ table: text, signature: hex(await names.sign(new TextEncoder().encode(context + text))) }));
  } };
  serving(env);
  assert.equal((await worker.fetch(new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: fixture.account.other }) }), env)).status, 200);
  const fleet = env.STORAGE.get('fleet');
  const asked = [];
  const fetch = fleet.fetch.bind(fleet);
  fleet.fetch = (url, init) => { if (String(url).endsWith('/internal/policy')) asked.push(JSON.parse(init.body).name); return fetch(url, init); };
  const { sending } = await import('./worker.js');
  const relay = async (name) => {
    const { frame } = await sealRequest({ op: OP.put, name, to: unhex(boxA.pub) }, member.sign, unhex(member.pub));
    return sending(boxA.pub, frame, env);
  };
  // a name under no owner is allowed (its box checks it), and kept for itself alone
  assert.equal(await relay('shared/one'), true);
  assert.equal(await relay('shared/two'), true);
  assert.deepEqual(asked, ['shared/one', 'shared/two']);
  // an upload under an owner in export is refused, a newline in its path or not
  assert.equal(await relay(`o/${other}/pieces\nx`), false);
  assert.equal(await relay(`o/${other}/pieces/y`), false);
  // a refusal is never kept: asked each time
  assert.equal(await relay(`o/${other}/pieces/y`), false);
  assert.equal(asked.length, 5);
});

// Where a box answers and its relay are its own to tell (docs/design/
// addresses.md, Reach records): the Worker keeps neither, lists neither,
// and only vouches, keeping nothing, that a relay names the bind's address
test('a box\'s addresses and relay are never kept nor listed; a relay at its own address is vouched for', async () => {
  const { env, call } = await service();
  const { relayMessage, relayVouchMessage, relayOk, addrOk, sameIp } = await import('./worker.js');
  const listAs = async (who) => (await call(who, 'boxes', {}))[1].boxes.find((b) => b.name === 'a');
  const spec = `https://81.2.69.142:443 7842 ${'ab'.repeat(32)}`;
  const addrs = ['http://192.168.1.21:7480', 'http://[2a02:1234:5678:9abc::21]:7480', 'udp://81.2.69.142:7481'];
  const addrsMessage = (k, at, a) => `commonty storage addrs v1\n${k}\n${at}\n${a.join(',')}`;
  const bindWith = async (r, ok, at = now(), from = '81.2.69.142', who = boxA) => call(who, 'bind', {
    name: 'a', tpm_at: now(), tpm_sig: tpmA.sign(bindingMessage('a', who.pub, now())),
    addrs, addrs_at: at, addrs_sig: hex(await who.sign(new TextEncoder().encode(addrsMessage(who.pub, at, addrs)))),
    relay: r, relay_ok: ok, relay_at: at, relay_sig: hex(await who.sign(new TextEncoder().encode(relayMessage(who.pub, at, r, ok)))),
  }, {}, from);
  later(1);
  const [status, answer] = await bindWith(spec, true);
  assert.equal(status, 200);
  // the voucher: this service's key over the box's key, the relay and when
  assert.equal(await verify(unhex(env.WORKER_KEY), new TextEncoder().encode(relayVouchMessage(boxA.pub, spec, answer.vouch_at)), unhex(answer.vouch_sig)), true);
  for (const who of [boxB, owner, stranger]) {
    const listed = await listAs(who);
    for (const field of ['addrs', 'relay', 'relay_ok', 'relay_sig', 'addrs_sig']) assert.equal(listed[field], undefined, field);
  }
  // no voucher for a relay at an address the bind did not come from, a
  // local one, an unsigned one, or none
  later(1);
  assert.equal((await bindWith(spec, true, now(), '9.9.9.9'))[1].vouch_sig, undefined);
  later(1);
  assert.equal((await bindWith(spec, true, now(), null))[1].vouch_sig, undefined);
  later(1);
  assert.equal((await bindWith(`https://127.0.0.1:443 7842 ${'ab'.repeat(32)}`, true, now(), '127.0.0.1'))[1].vouch_sig, undefined);
  later(1);
  assert.equal((await bindWith('', false))[1].vouch_sig, undefined);
  // nor for a relay dated ahead, or long ago
  later(1);
  assert.equal((await bindWith(spec, true, now() + 3600))[1].vouch_sig, undefined);
  later(1);
  assert.equal((await bindWith(spec, true, now() - 3600))[1].vouch_sig, undefined);
  const mapped = `https://81.2.69.142:44176 36045 ${'ab'.repeat(32)} mapped`;
  later(1);
  assert.equal(typeof (await bindWith(mapped, true))[1].vouch_sig, 'string');
  later(1);
  const forged = await call(boxA, 'bind', {
    name: 'a', tpm_at: now(), tpm_sig: tpmA.sign(bindingMessage('a', boxA.pub, now())),
    relay: spec, relay_ok: true, relay_at: now(), relay_sig: hex(await boxB.sign(new TextEncoder().encode(relayMessage(boxA.pub, now(), spec, true)))),
  }, {}, '81.2.69.142');
  assert.equal(forged[1].vouch_sig, undefined);
  // binding again and again writes nothing but the binding
  const fleet = env.STORAGE.get('fleet');
  later(1);
  await bindWith(spec, true);
  const before = fleet.writes();
  later(1);
  await bindWith(spec, true);
  assert.equal(fleet.writes(), before);
  // the shapes a box may name, as before
  for (const bad of ['http://127.0.0.1:7480', 'http://169.254.1.1:7480', 'http://0.0.0.0:7480', 'http://224.0.0.1:7480', 'http://255.255.255.255:7480',
    'http://192.0.2.1:7480', 'http://[::1]:7480', 'http://[::]:7480', 'http://[fe80::1]:7480', 'http://[ff02::1]:7480', 'http://[2001:db8::1]:7480',
    'http://[::ffff:7f00:1]:7480', 'http://[::ffff:127.0.0.1]:7480', 'http://192.168.1.21:22', 'http://evil.example:7480',
    'udp://192.168.1.21:7480', 'http://192.168.1.21:7481', 'udp://127.0.0.1:7481', 'udp://[::1]:7481', 'tcp://192.168.1.21:7481']) {
    assert.equal(addrOk(bad), false, bad);
  }
  for (const bad of [`https://127.0.0.1:443 7842 ${'ab'.repeat(32)}`, `https://8.8.8.8:22 7842 ${'ab'.repeat(32)}`, `https://8.8.8.8:443 53 ${'ab'.repeat(32)}`,
    `https://10.0.0.1:443 7842 ${'ab'.repeat(32)}`, `https://100.64.0.1:443 7842 ${'ab'.repeat(32)}`, `https://[fd00::1]:443 7842 ${'ab'.repeat(32)}`,
    `https://relay.example:443 7842 ${'ab'.repeat(32)}`, `https://8.8.8.8:443 7842 ab`, `https://8.8.8.8:22 36045 ${'ab'.repeat(32)} mapped`]) {
    assert.equal(relayOk(bad), false, bad);
  }
  assert.equal(sameIp('2600:1700::21', '2600:1700:0:0:0:0:0:21'), true);
  assert.equal(sameIp('8.8.8.8', '::ffff:8.8.8.8'), false);
  // the canary: no row of any object holds an address a bind carried or came from
  const rows = [];
  for (const space of [env.STORAGE, env.MAILBOX]) for (const name of ['fleet', boxA.pub, boxB.pub]) rows.push(JSON.stringify([...space.get(name).kept]));
  const all = rows.join('\n').toLowerCase();
  for (const spelled of ['81.2.69.142', '81.2.69.', '9.9.9.9', '192.168.1.21', '2a02:1234:5678:9abc', '2a02:1234:5678:9abc:0000:0000:0000:0021', '5102458e']) {
    assert.ok(!all.includes(spelled), `${spelled} kept`);
  }
  // nor anything of copies across homes: no room, decline, placement or
  // home statement (docs/design/addresses.md, Copies across homes)
  for (const word of ['room', 'declin', 'placement', 'commonty copies', 'commonty home', 'fleet-copies']) {
    assert.ok(!all.includes(word), `${word} kept`);
  }
});

// Rows from before boxes told their own addresses go at the next sweep
test('the sweep deletes the addresses and relays kept before', async () => {
  const { env, call } = await service();
  const fleet = env.STORAGE.get('fleet');
  fleet.kept.set('addrs:a', { key: boxA.pub, addrs: ['http://81.2.69.142:7480'], at: 1, sig: '00' });
  fleet.kept.set('relay:a', { key: boxA.pub, spec: `https://81.2.69.142:443 7842 ${'ab'.repeat(32)}`, ok: true, at: 1, sig: '00' });
  // its next alarm sweeps
  await fleet.ring();
  assert.ok(![...fleet.kept.keys()].some((k) => k.startsWith('addrs:') || k.startsWith('relay:')));
  assert.equal((await call(boxB, 'boxes', {}))[0], 200);
});

// The feed's wakes (docs/design/feed.md, Away and push): a phone's FCM token
// comes back as a handle only this Worker opens; a box's batch becomes one
// empty ping a device, at most one in 30 s, and none for a device no
// account lists or a box that is not the fleet's
test('a feed wake is one empty FCM ping to a device the accounts list', async () => {
  const rsa = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const sa = {
    project_id: 'commonty-test',
    client_email: 'push@commonty-test.iam.gserviceaccount.com',
    private_key: rsa.privateKey.export({ type: 'pkcs8', format: 'pem' }),
    token_uri: 'https://oauth2.example/token',
  };
  const { env } = await service({ FCM_SERVICE_ACCOUNT: JSON.stringify(sa) });
  const post = async (who, path, fields) => {
    const message = JSON.stringify({ at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(16))), ...fields });
    const sig = await who.sign(new TextEncoder().encode(`commonty storage worker v1\n${message}`));
    const answer = await worker.fetch(new Request(`https://storage${path}`, { method: 'POST', body: JSON.stringify({ key: who.pub, message, sig: hex(sig) }) }), env);
    const body = await answer.text();
    return [answer.status, answer.status === 200 ? JSON.parse(body) : body];
  };
  const token = 'fcm-token-'.repeat(8);
  // the owner's key is a signer of an account this service knows
  const [s1, { handle }] = await post(owner, '/feed/handle', { op: 'push-handle', token });
  assert.equal(s1, 200);
  assert.ok(!handle.includes(Buffer.from(token).toString('hex')), 'the token does not show');
  const [s2] = await post(stranger, '/feed/handle', { op: 'push-handle', token });
  assert.equal(s2, 403, 'only a device of the fleet gets a handle');

  const sent = [];
  const real = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    const u = String(url);
    if (u === sa.token_uri) return new Response(JSON.stringify({ access_token: 'oauth', expires_in: 3600 }), { status: 200 });
    if (u.startsWith('https://fcm.googleapis.com/')) {
      sent.push({ url: u, auth: init.headers.authorization, body: JSON.parse(init.body) });
      return new Response('{}', { status: 200 });
    }
    return real(url, init);
  };
  try {
    const items = [{ device: owner.pub, push: handle, sealed: 'ab'.repeat(48) }];
    const [w1, r1] = await post(boxA, '/feed/wake', { op: 'wake', items });
    assert.equal(w1, 200);
    assert.equal(r1.sent, 1);
    assert.equal(sent.length, 1);
    assert.equal(sent[0].url, 'https://fcm.googleapis.com/v1/projects/commonty-test/messages:send');
    assert.equal(sent[0].auth, 'Bearer oauth');
    assert.deepEqual(sent[0].body.message.data, { w: '1' }, 'the same empty ping, nothing of the space');
    assert.equal(sent[0].body.message.token, token);
    assert.equal(sent[0].body.message.notification, undefined);
    // again at once: not sent; a stranger device: never; a handle shown for
    // another device does not open
    const [, r2] = await post(boxB, '/feed/wake', { op: 'wake', items });
    assert.equal(r2.sent, 0);
    const [, r3] = await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: stranger.pub, push: handle, sealed: '' }] });
    assert.equal(r3.sent, 0);
    later(31);
    const [, r4] = await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: workerKey.pub, push: handle, sealed: '' }] });
    assert.equal(r4.sent, 0);
    // a key that is not a box of the fleet wakes nobody
    const [w5] = await post(stranger, '/feed/wake', { op: 'wake', items });
    assert.equal(w5, 403);
    const [, r6] = await post(boxA, '/feed/wake', { op: 'wake', items });
    assert.equal(r6.sent, 1, '30 seconds on');
    assert.equal(sent.length, 2);
  } finally {
    globalThis.fetch = real;
  }
});

// A phone's notify key rides in its handle (docs/design/feed.md, Notify-only
// key): a box's wake that carries a member's sealed preview reaches FCM only
// sealed once more to that key, which the Worker never had the secret of;
// without a preview, or for a handle without a notify key, the ping is the
// same empty one; and nobody else's notify key can be put in a handle
test('a preview goes to FCM sealed to the notify key the phone signed', async () => {
  const { createECDH, createDecipheriv, hkdfSync } = await import('node:crypto');
  const rsa = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const sa = {
    project_id: 'commonty-test',
    client_email: 'push@commonty-test.iam.gserviceaccount.com',
    private_key: rsa.privateKey.export({ type: 'pkcs8', format: 'pem' }),
    token_uri: 'https://oauth2.example/token',
  };
  const { env } = await service({ FCM_SERVICE_ACCOUNT: JSON.stringify(sa) });
  const post = async (who, path, fields) => {
    const message = JSON.stringify({ at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(16))), ...fields });
    const sig = await who.sign(new TextEncoder().encode(`commonty storage worker v1\n${message}`));
    const answer = await worker.fetch(new Request(`https://storage${path}`, { method: 'POST', body: JSON.stringify({ key: who.pub, message, sig: hex(sig) }) }), env);
    const body = await answer.text();
    return [answer.status, answer.status === 200 ? JSON.parse(body) : body];
  };
  const phone = createECDH('prime256v1');
  phone.generateKeys();
  const notify = phone.getPublicKey('hex');
  const open = (b64) => {
    const b = Buffer.from(b64, 'base64');
    const eph = b.subarray(0, 65);
    const shared = phone.computeSecret(eph);
    const key = Buffer.from(hkdfSync('sha256', shared, Buffer.concat([eph, Buffer.from(notify, 'hex')]), 'commonty notify v1 wake', 32));
    const d = createDecipheriv('aes-256-gcm', key, Buffer.alloc(12));
    d.setAAD(Buffer.from('wake'));
    d.setAuthTag(b.subarray(b.length - 16));
    return Buffer.concat([d.update(b.subarray(65, b.length - 16)), d.final()]);
  };
  const token = 'fcm-token-'.repeat(8);
  assert.equal((await post(owner, '/feed/handle', { op: 'push-handle', token, notify: 'ab'.repeat(65) }))[0], 400, 'not a point as a key');
  // shaped right, but off the curve: refused before it is ever sealed to
  assert.equal((await post(owner, '/feed/handle', { op: 'push-handle', token, notify: `04${'00'.repeat(63)}07` }))[0], 400, 'not on P-256');
  const [s1, { handle }] = await post(owner, '/feed/handle', { op: 'push-handle', token, notify });
  assert.equal(s1, 200);
  assert.ok(!handle.includes(notify), 'the notify key does not show either');
  const [, { handle: bare }] = await post(owner, '/feed/handle', { op: 'push-handle', token });
  const sent = [];
  const real = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    const u = String(url);
    if (u === sa.token_uri) return new Response(JSON.stringify({ access_token: 'oauth', expires_in: 3600 }), { status: 200 });
    if (u.startsWith('https://fcm.googleapis.com/')) {
      sent.push(JSON.parse(init.body).message);
      return new Response('{}', { status: 200 });
    }
    return real(url, init);
  };
  try {
    const note = 'cd'.repeat(120);
    // the last test woke this device: 30 seconds on
    later(31);
    const [w1, r1] = await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: owner.pub, push: handle, sealed: '', note }] });
    assert.equal(w1, 200);
    assert.equal(r1.previews, 1);
    assert.equal(sent[0].data.w, '1');
    assert.equal(open(sent[0].data.n).toString('hex'), note, 'the phone opens the preview the box carried');
    assert.equal(sent[0].notification, undefined, 'Google is given no words');
    later(31);
    // a handle without a notify key: the empty ping, the preview dropped
    await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: owner.pub, push: bare, sealed: '', note }] });
    assert.deepEqual(sent[1].data, { w: '1' });
    later(31);
    // a preview too long or not hex is no wake at all
    const [, r3] = await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: owner.pub, push: handle, sealed: '', note: 'ab'.repeat(800) }] });
    assert.equal(r3.skipped, 1);
    const [, r4] = await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: owner.pub, push: handle, sealed: '', note: 'xyz' }] });
    assert.equal(r4.skipped, 1);
    // a send that throws fails that item alone: the batch is answered
    later(31);
    const real2 = globalThis.fetch;
    globalThis.fetch = async (url, init) => (String(url).startsWith('https://fcm.googleapis.com/') ? Promise.reject(new Error('down')) : real2(url, init));
    const [w6, r6] = await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: owner.pub, push: handle, sealed: '', note }] });
    globalThis.fetch = real2;
    assert.equal(w6, 200);
    assert.equal(r6.skipped, 1);
    // the device dropped from its account: no preview, nothing at all
    const [, r5] = await post(boxA, '/feed/wake', { op: 'wake', items: [{ device: stranger.pub, push: handle, sealed: '', note }] });
    assert.equal(r5.sent, 0);
    assert.equal(sent.length, 2);
  } finally {
    globalThis.fetch = real;
  }
});

// The fallback socket opens only with a fresh challenge this Worker issued,
// signed for this Worker's origin by a device of the fleet
test('a feed socket needs a fresh challenge signed for this origin', async () => {
  const { env } = await service();
  const open = async (who, origin, tweak = (c) => c) => {
    const challenge = tweak(await feedChallenge(env));
    const sig = await who.sign(new TextEncoder().encode(feedSocketMessage(origin, who.pub, challenge)));
    const url = new URL(`wss://storage.example/feed/socket?device=${who.pub}&challenge=${challenge}&sig=${hex(sig)}`);
    return feedConnecting(url, env);
  };
  assert.equal((await open(owner, 'https://storage.example'))?.device, owner.pub);
  assert.equal(await open(owner, 'https://elsewhere.example'), null, 'signed for another Worker');
  assert.equal(await open(stranger, 'https://storage.example'), null, 'not a device of the fleet');
  assert.equal(await open(owner, 'https://storage.example', (c) => c.replace(/.$/, (x) => (x === '0' ? '1' : '0'))), null, 'a challenge it did not issue');
  const challenge = await feedChallenge(env);
  const sig = await owner.sign(new TextEncoder().encode(feedSocketMessage('https://storage.example', owner.pub, challenge)));
  later(61);
  const url = new URL(`wss://storage.example/feed/socket?device=${owner.pub}&challenge=${challenge}&sig=${hex(sig)}`);
  assert.equal(await feedConnecting(url, env), null, 'a minute old');
});

// Checkpoints (storage.md, Checkpoints): a chain from the root's checkpoint
// is taken over the chain before it; another root's checkpoint for this
// owner, however far on, never is, held chain or users log root alike
test('a chain from a checkpoint stands only on a root already trusted', async () => {
  const owner = hex(decodeAccount(unhex(fixture.account.handed)).owner);
  const handed = decodeAccount(unhex(fixture.account.handed));
  const cp = decodeAccount(unhex(fixture.account.checkpointed));
  const foreign = decodeAccount(unhex(fixture.account.foreign));
  assert.equal(cp.start >= handed.links.length, true);
  const checked = await accountCheck(cp, owner);
  assert.equal(checked.root, (await accountCheck(handed, owner)).root);
  assert.equal(replacesAccount(cp, handed), true);
  assert.equal(replacesAccount(handed, cp), false, 'never back');
  // it checks by itself: what it is anchored to decides
  assert.notEqual(await accountCheck(foreign, owner), null);
  assert.equal(replacesAccount(foreign, handed), false);
  assert.equal(replacesAccount(foreign, cp), false);
  assert.equal(replacesAccount(foreign, handed, checked.root), false);
  // a checkpoint whose state was changed after signing is refused
  const bytes = unhex(fixture.account.checkpointed);
  bytes[bytes.length - 70] ^= 1;
  let changed = null;
  try { changed = decodeAccount(bytes); } catch { changed = null; }
  assert.equal(changed === null || (await accountCheck(changed, owner)) === null, true);
});

// Someone who just signed up is not in the table this service holds, and it
// is not read again for a moment: "not yet", with when to ask again, and no
// read for asking; then taken. An account of nobody is refused once read.
test('a new account asked about too soon is told to ask again, then taken', async () => {
  const { env } = await service();
  const roots = {};
  await anchored(env, roots);
  let reads = 0;
  const users = env.USERS;
  env.USERS = { fetch: (req) => { if (new URL(req.url).pathname === '/v1/roots') reads += 1; return users.fetch(req); } };
  env.OWNER = '';
  const take = async () => worker.fetch(
    new Request('https://storage/storage/account', { method: 'POST', body: JSON.stringify({ account: fixture.account.two }) }), env);
  // the table read without them
  assert.equal((await take()).status, 403);
  roots[owner.pub] = owner.pub;
  const before = reads;
  for (let i = 0; i < 5; i += 1) {
    const soon = await take();
    assert.equal(soon.status, 503);
    assert.equal(soon.headers.get('retry-after'), '2');
  }
  assert.equal(reads, before, 'asking causes no read');
  clock += 2000;
  assert.equal((await take()).status, 200);
  assert.equal(reads, before + 1);
});

// the numbers of the requests, here and in the boxes' own code
test('a request has one number, here and at the boxes', () => {
  const wire = readFileSync(new URL('../../core/storage/net/src/wire.rs', import.meta.url), 'utf8');
  const theirs = Object.fromEntries([...wire.matchAll(/^    ([A-Z][A-Za-z]*) = (\d+),$/gm)].map(([, n, v]) => [n.toLowerCase(), Number(v)]));
  for (const [name, n] of Object.entries(OP)) assert.equal(theirs[name], n, name);
});
