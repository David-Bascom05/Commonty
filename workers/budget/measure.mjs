// The JavaScript Workers' costs, measured by running their own code on the
// harnesses their tests use, metered as Cloudflare bills (local.mjs `meter`):
// a box's day of alerts, a mail account's idle round and one message, a relay
// frame. Each: workers (requests to the Worker), objects (requests to
// Durable Objects, alarms included), reads and writes (rows).
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto';
import { local as alertsLocal } from '../alerts/local.mjs';
import alerts from '../alerts/worker.js';
import { local as mailLocal } from '../mail/local.mjs';
import mail, { CONTEXT, NAMES_CONTEXT, hex, join, unhex } from '../mail/worker.js';

const DAY = 86400;
let clock = Date.parse('2026-12-09T00:00:00Z');
const realNow = Date.now;
const now = () => Math.floor(clock / 1000);

function ed25519(n) {
  const seedHex = n.toString(16).padStart(2, '0').repeat(32);
  const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seedHex, 'hex')]);
  const priv = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
  const pub = createPublicKey(priv).export({ format: 'der', type: 'spki' }).subarray(-32);
  return { pub: hex(pub), sign: (bytes) => new Uint8Array(sign(null, Buffer.from(bytes), priv)) };
}

const meterOf = () => ({ requests: 0, reads: 0, writes: 0 });
const cost = (workers, m) => ({ workers, objects: m.requests, reads: m.reads, writes: m.writes });
const per = (c, n) => Object.fromEntries(Object.entries(c).map(([k, v]) => [k, v / n]));

// A box's day: a report every `heartbeat` seconds, nothing changing, and
// its alarm rung whenever it is due
async function alertsBoxDay(heartbeat) {
  const m = meterOf();
  const { env } = alertsLocal({ ADMIN_KEYS: '', FROM: 'a@example.org', OWNERS: '{"admin":"me@example.org"}' }, { timers: false, meter: m });
  const pair = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const pub = pair.publicKey.export({ type: 'spki', format: 'der' }).toString('base64');
  // the admin's list, as the Fleet takes it: straight to the box object
  await env.BOX.get('home').fetch('https://object/expect', { method: 'POST', body: JSON.stringify({ name: 'home', key: pub, owner: 'admin', epoch: 1 }) });
  const report = JSON.stringify([
    { name: 'disks', ok: true, detail: '' },
    { name: 'release', ok: true, detail: '', kept: 5, trial: null, booted: true, bootId: '00000000-0000-0000-0000-000000000001', failed: null },
  ]);
  const digest = Buffer.from(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(report))).toString('hex');
  const post = async () => {
    const at = now();
    const sig = sign('sha256', Buffer.from(`commonty report v1\0home\0${at}\0${digest}`), pair.privateKey).toString('base64url');
    await alerts.fetch(new Request('https://alerts/api/report', { method: 'POST', body: JSON.stringify({ box: 'home', at, sig, report }) }), env);
  };
  // the first day settles (the release and health first written); the second is counted
  let workers = 0;
  const box = env.BOX.get('home');
  for (let day = 0; day < 2; day += 1) {
    if (day === 1) Object.assign(m, meterOf());
    for (let t = 0; t < DAY; t += 60) {
      clock += 60_000;
      if (t % heartbeat === 0) {
        await post();
        if (day === 1) workers += 1;
      }
      if (box.alarmAt() !== null && box.alarmAt() <= clock) await box.ring();
    }
  }
  return cost(workers, m);
}

// A mail account: its table published, a box named its fetcher; then the
// cost of one round's list, and of one message coming in
async function mailUnits() {
  const m = meterOf();
  const names = ed25519(1);
  const phone = ed25519(4);
  const box = ed25519(5);
  const account = 'a1'.repeat(32);
  const hold = ed25519(3);
  const { env } = mailLocal({ DOMAIN: 'commonty.org', NAMES_KEY: names.pub, WORKER_SEED: '03'.repeat(32), WORKER_KEY: hold.pub, ACCOUNT_KEPT: '30' }, { meter: m });
  const sk = await crypto.subtle.importKey('pkcs8', join(unhex('302e020100300506032b656e04220420'), unhex('11'.repeat(32))), { name: 'X25519' }, true, ['deriveBits']);
  const mailPub = hex(Buffer.from((await crypto.subtle.exportKey('jwk', sk)).x, 'base64url'));
  const table = JSON.stringify({ seq: 1, issued: now(), accounts: [{ account, names: ['ann'], devices: [phone.pub], mail: { gen: 0, key: mailPub } }] });
  await mail.fetch(new Request('https://mail/directory/publish', { method: 'POST', body: JSON.stringify({ table, sig: hex(names.sign(new TextEncoder().encode(NAMES_CONTEXT + table))) }) }), env);
  const call = async (who, op, fields) => {
    const message = JSON.stringify({ op, at: now(), nonce: hex(crypto.getRandomValues(new Uint8Array(16))), account, ...fields });
    const sig = hex(who.sign(new TextEncoder().encode(CONTEXT + message)));
    const answer = await mail.fetch(new Request(`https://mail/mail/${op}`, { method: 'POST', body: JSON.stringify({ key: who.pub, message, sig }) }), env);
    if (answer.status !== 200) throw new Error(`mail ${op}: ${answer.status} ${await answer.text()}`);
  };
  await call(phone, 'fetchers', { keys: [box.pub] });
  // one list, the directory's word already kept
  await call(box, 'list', {});
  Object.assign(m, meterOf());
  for (let i = 0; i < 10; i += 1) {
    clock += 1000;
    await call(box, 'list', {});
  }
  const list = per(cost(10, m), 10);
  // one message in, through Email Routing
  Object.assign(m, meterOf());
  const raw = new TextEncoder().encode('From: a@shop.example\r\nSubject: hi\r\n\r\nhello\r\n');
  const msg = {
    from: 'a@shop.example', to: 'ann@commonty.org', rawSize: raw.length,
    headers: new Headers({ from: 'a@shop.example', subject: 'hi' }),
    raw: new ReadableStream({ start(c) { c.enqueue(raw); c.close(); } }),
    setReject(r) { throw new Error(r); },
  };
  await mail.email(msg, env);
  const receive = cost(1, m);
  return {
    // a round's list a fallback period, and the socket made again four times a day
    mailIdleDay: (every) => per({ workers: (DAY / every + 4) * list.workers, objects: (DAY / every + 4) * list.objects, reads: (DAY / every + 4) * list.reads, writes: (DAY / every + 4) * list.writes }, 1),
    // a message: taken in, then the box's list, the head and a piece, and the acknowledgement
    mailMessage: { workers: receive.workers + 4 * list.workers, objects: receive.objects + 4 * list.objects, reads: receive.reads + 4 * list.reads, writes: receive.writes + 4 * list.writes },
  };
}

export async function measure({ heartbeat }) {
  Date.now = () => clock;
  try {
    const alertsBox = await alertsBoxDay(heartbeat);
    const mailU = await mailUnits();
    return {
      alertsBoxDay: alertsBox,
      // a box waiting in a rollout asks every 5 minutes (a Worker request, its
      // object and the fleet's); the fleet reads each box's view once a minute
      rolloutMinute: { workers: 1 / 5, objects: 2 / 5 + 1, reads: 6, writes: 0.2 },
      ...mailU,
      // a relay frame: the Worker, the box's mailbox object; the fleet's
      // bound, signer and ban answers are kept per isolate (storage worker.js)
      relayFrame: { workers: 1, objects: 1.05, reads: 0, writes: 0 },
    };
  } finally {
    Date.now = realNow;
  }
}
