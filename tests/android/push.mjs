// The mail service's side of the emulator's "you have mail" test
// (tests/android/walk.sh): the mail Worker as it runs (workers/mail, on
// local objects), a member whose phone left the push address the app got
// from its distributor (signed by the phone's device key, as the app signs
// it), then a message from outside for that member. What the Worker sends to
// the push service is printed as base64, for the test to hand to the
// distributor. With the phone's notify key, the message carries who it is
// from and its subject, sealed to that key (docs/design/feed.md, Notify-only key).
//   node push.mjs <workers/mail> '<{"endpoint","p256dh","auth"}>' [live|-] [notify key]
// With "live", for a real phone: the wake goes to the real push service
// (ntfy.sh or FCM, as the mail service sends by default), and the status is
// printed instead.
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto';

const [dir, subscriptionText, mode, notify] = process.argv.slice(2);
const live = mode === 'live';
const { local } = await import(`${dir}/local.mjs`);
const worker = (await import(`${dir}/worker.js`)).default;
const { CONTEXT, NAMES_CONTEXT, hex, join } = await import(`${dir}/worker.js`);
const { RelaxedBody, amsInput, arcSealInput, arcSets, headerFields } = await import(`${dir}/arc.js`);
const encoder = new TextEncoder();

function key(n) {
  const seed = n.toString(16).padStart(2, '0').repeat(32);
  const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seed, 'hex')]);
  const priv = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
  const pub = createPublicKey(priv).export({ format: 'der', type: 'spki' }).subarray(-32);
  return { seed, pub: hex(pub), sign: (b) => new Uint8Array(sign(null, Buffer.from(b), priv)) };
}
const names = key(1);
const hold = key(3);
const phone = key(4);
const ANN = 'a1'.repeat(32);
const mailKey = 'b2'.repeat(32);

// Cloudflare's ARC set, as workers/mail/worker.test.mjs makes it
const cloudflareKey = generateKeyPairSync('rsa', { modulusLength: 2048 });
const SPKI = cloudflareKey.publicKey.export({ type: 'spki', format: 'der' }).toString('base64');
function sealArc(headText, body, results) {
  const t = Math.floor(Date.now() / 1000);
  const bodyBytes = encoder.encode(body);
  const rb = new RelaxedBody();
  rb.update(bodyBytes);
  const bh = Buffer.from(rb.digest()).toString('base64');
  const plain = headerFields(encoder.encode(headText));
  const h = 'from:subject:date';
  const aar = ['ARC-Authentication-Results', ` i=1; ${results}`];
  const ams = ['ARC-Message-Signature', ` i=1; a=rsa-sha256; c=relaxed/relaxed; d=email.cloudflare.net; s=cf2024-1; t=${t};\r\n\th=${h}; bh=${bh}; b=`];
  const unfold = ([n, v]) => [n, v.replace(/\r\n/g, '')];
  ams[1] += sign('sha256', Buffer.from(amsInput(plain.filter(([n]) => !/^arc-/i.test(n)), unfold(ams), h)), cloudflareKey.privateKey).toString('base64');
  const seal = ['ARC-Seal', ` i=1; a=rsa-sha256; s=cf2024-1; d=email.cloudflare.net; t=${t}; cv=none;\r\n\tb=`];
  const fields = [...plain, aar, ams, seal].map(unfold);
  seal[1] += sign('sha256', Buffer.from(arcSealInput(arcSets(fields))), cloudflareKey.privateKey).toString('base64').replace(/(.{60})/g, '$1\r\n\t');
  return join(encoder.encode(`${seal[0]}:${seal[1]}\r\n${ams[0]}:${ams[1]}\r\n${aar[0]}:${aar[1]}\r\n${headText}`), bodyBytes);
}

const { env } = local({
  DOMAIN: 'commonty.org', NAMES_KEY: names.pub, USERS_KEY: key(2).pub, WORKER_SEED: hold.seed, WORKER_KEY: hold.pub,
  NOTICE_FROM: 'notices@commonty.org', LINK_ORIGIN: 'https://commonty.org', CF_ACCOUNT: 'a', CF_API_TOKEN: 't', CF_API: 'https://cf.invalid',
  // the test distributor's made-up push service
  ...(live ? {} : { PUSH_HOSTS: 'up.push.test' }),
});
const pushed = [];
const realFetch = globalThis.fetch;
globalThis.fetch = live ? async (url, init = {}) => {
  const r = await realFetch(url, init);
  if (String(url).startsWith(JSON.parse(subscriptionText).endpoint)) pushed.push(r.status);
  return r;
} : async (url, init = {}) => {
  const u = new URL(String(url));
  // Cloudflare's ARC sealing key, as its DNS would answer it (signed)
  if (u.hostname === 'cloudflare-dns.com' && u.searchParams.get('type') === 'TXT') {
    return new Response(JSON.stringify({ Status: 0, AD: true, Answer: [{ type: 16, data: `"v=DKIM1; h=sha256; k=rsa; p=${SPKI.slice(0, 200)}" "${SPKI.slice(200)}"` }] }));
  }
  // the push service's name, as public DNS would answer it
  if (u.hostname === 'cloudflare-dns.com') {
    return new Response(JSON.stringify({ Status: 0, Answer: u.searchParams.get('type') === 'A' ? [{ type: 1, data: '203.0.113.9' }] : [] }));
  }
  if (u.hostname.endsWith('push.test')) {
    pushed.push(new Uint8Array(init.body));
    return new Response(null, { status: 201 });
  }
  return new Response('{}', { status: 500 });
};

const table = JSON.stringify({ seq: 1, issued: Math.floor(Date.now() / 1000), accounts: [{ account: ANN, names: ['ann'], devices: [phone.pub], mail: { gen: 1, key: mailKey } }] });
const published = await worker.fetch(new Request('https://mail/directory/publish', {
  method: 'POST', body: JSON.stringify({ table, sig: hex(names.sign(encoder.encode(NAMES_CONTEXT + table))) }),
}), env);
if (!published.ok) throw new Error(`the names table: ${await published.text()}`);

const message = JSON.stringify({ op: 'push', at: Math.floor(Date.now() / 1000), nonce: 'n1', account: ANN, subscription: JSON.parse(subscriptionText), ...(notify ? { notify } : {}) });
const left = await worker.fetch(new Request('https://mail/mail/push', {
  method: 'POST', body: JSON.stringify({ key: phone.pub, message, sig: hex(phone.sign(encoder.encode(CONTEXT + message))) }),
}), env);
if (!left.ok) throw new Error(`the push address: ${left.status} ${await left.text()}`);

// as Cloudflare hands it on: its checks (the sender passed DMARC) sealed on
// top with ARC, so the mail service shows the checked sender
const raw = sealArc('From: Shop <shop@example.net>\r\nSubject: Your order\r\nDate: Thu, 03 Dec 2026 10:00:00 +0000\r\n\r\n', 'It shipped.\r\n',
  'mx.cloudflare.net; dkim=pass header.d=example.net header.s=s1; dmarc=pass header.from=example.net; spf=pass smtp.mailfrom=shop@example.net');
await worker.email({
  from: 'shop@example.net', to: 'ann@commonty.org', rawSize: raw.length,
  headers: new Headers({ from: 'Shop <shop@example.net>', subject: 'Your order' }),
  raw: new ReadableStream({ start(c) { c.enqueue(raw); c.close(); } }),
  setReject(r) { throw new Error(`refused: ${r}`); },
}, env);
if (pushed.length !== 1) throw new Error(`${pushed.length} wakes sent`);
process.stdout.write(live ? `push service answered ${pushed[0]}` : Buffer.from(pushed[0]).toString('base64'));
