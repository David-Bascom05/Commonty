// The mail service on an ordinary machine, for tests: the same worker.js,
// over plain HTTP. With TEST_EMAIL=1, POST /test/email hands the body to
// email() as Email Routing would (to and from in x-to and x-from) and answers
// with the bounce, if any. Notices are appended to NOTICES, one a line.
//
// From the environment: DOMAIN, NAMES_KEY, USERS_KEY, WORKER_SEED, WORKER_KEY,
// NOTICE_FROM, LINK_ORIGIN, PORT, NOTICES, TEST_EMAIL, FAKE_CF, FAKE_RELAY. Once
// listening it prints `listening <port>`.
import { appendFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { local } from './local.mjs';
import { relay } from './relay.mjs';
import worker from './worker.js';

const { env } = local(process.env);

// FAKE_RELAY=1: mail to people outside goes to a relay in memory. POST
// /test/relay answers with what it took; with ?down=1 or 0 it is away, or back
const outward = relay();
// one alarm at a time, as Cloudflare rings them; over when all before it are
let rung = Promise.resolve();
const ring = () => (rung = rung.catch(() => {}).then(async () => {
  if (process.env.FAKE_RELAY !== '1') return;
  const o = env.OUTSIDE.get('outside');
  const due = await o.alarm();
  if (due !== null && due <= Date.now()) await o.ring();
}));
if (process.env.FAKE_RELAY === '1') env.OUTSIDE_CONNECT = outward.connect;

// FAKE_CF=1: Cloudflare's Email Routing addresses API kept in memory, for
// tests; POST /test/confirm?email= marks an address confirmed, as its owner
// clicking Cloudflare's link would
const fakeAddresses = [];
if (process.env.FAKE_CF === '1') {
  env.CF_API = 'https://cf.invalid';
  const real = globalThis.fetch;
  globalThis.fetch = async (url, init = {}) => {
    const u = String(url);
    if (!u.startsWith('https://cf.invalid/')) return real(url, init);
    if ((init.method ?? 'GET') === 'POST') {
      const { email } = JSON.parse(init.body);
      if (!fakeAddresses.some((a) => a.email === email)) fakeAddresses.push({ email, verified: null });
      return new Response(JSON.stringify({ success: true, result: {} }));
    }
    return new Response(JSON.stringify({ success: true, result: fakeAddresses }));
  };
}
env.NOTICE = { send: async (m) => appendFileSync(process.env.NOTICES ?? '/dev/null', `${JSON.stringify(m)}\n`) };

const read = (req) => new Promise((resolve, reject) => {
  const parts = [];
  req.on('data', (c) => parts.push(c));
  req.on('end', () => resolve(Buffer.concat(parts)));
  req.on('error', reject);
});

createServer(async (req, res) => {
  try {
    const body = await read(req);
    const url = new URL(req.url, `http://${req.headers.host}`);
    if (url.pathname === '/test/confirm' && process.env.FAKE_CF === '1') {
      const a = fakeAddresses.find((x) => x.email === url.searchParams.get('email'));
      if (a) a.verified = new Date().toISOString();
      res.writeHead(a ? 200 : 404);
      res.end();
      return;
    }
    if (url.pathname === '/test/relay' && process.env.FAKE_RELAY === '1') {
      const down = url.searchParams.get('down');
      if (down !== null) outward.says = down === '1' ? (l) => (l.startsWith('EHLO') ? null : undefined) : () => undefined;
      if (url.searchParams.get('again') === '1') await env.OUTSIDE.get('outside').ring();
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(outward.got));
      return;
    }
    if (url.pathname === '/test/email' && process.env.TEST_EMAIL === '1') {
      const bytes = new Uint8Array(body);
      const message = {
        from: req.headers['x-from'],
        to: req.headers['x-to'],
        rawSize: bytes.length,
        headers: new Headers(),
        raw: new ReadableStream({
          start(c) {
            for (let at = 0; at < bytes.length; at += 64 * 1024) c.enqueue(bytes.slice(at, at + 64 * 1024));
            c.close();
          },
        }),
        rejected: null,
        setReject(r) {
          this.rejected = r;
        },
      };
      await worker.email(message, env);
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ rejected: message.rejected }));
      return;
    }
    const answer = await worker.fetch(new Request(url, {
      method: req.method,
      headers: Object.entries(req.headers).filter(([, v]) => typeof v === 'string'),
      body: req.method === 'GET' || req.method === 'HEAD' ? undefined : body,
    }), env);
    const said = Buffer.from(await answer.arrayBuffer());
    // what is due goes to the relay before the answer: a test that heard
    // "taken" and looks at once finds it there
    await ring();
    res.writeHead(answer.status, Object.fromEntries(answer.headers));
    res.end(said);
  } catch (e) {
    res.writeHead(500);
    res.end(String(e?.stack ?? e));
  }
}).listen(Number(process.env.PORT ?? 8790), function () {
  // with PORT=0 the system picks the port: a test reads it from this line
  console.log(`listening ${this.address().port}`);
});
