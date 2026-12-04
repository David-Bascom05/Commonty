// The mail service on an ordinary machine, for tests: the same worker.js,
// over plain HTTP. With TEST_EMAIL=1, POST /test/email hands the body to
// email() as Email Routing would (to and from in x-to and x-from) and answers
// with the bounce, if any. Notices are appended to NOTICES, one a line.
//
// From the environment: DOMAIN, NAMES_KEY, USERS_KEY, WORKER_SEED, WORKER_KEY,
// NOTICE_FROM, LINK_ORIGIN, PORT, NOTICES, TEST_EMAIL.
import { appendFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { local } from './local.mjs';
import worker from './worker.js';

const { env } = local(process.env);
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
    res.writeHead(answer.status, Object.fromEntries(answer.headers));
    res.end(Buffer.from(await answer.arrayBuffer()));
  } catch (e) {
    res.writeHead(500);
    res.end(String(e?.stack ?? e));
  }
}).listen(Number(process.env.PORT ?? 8790));
