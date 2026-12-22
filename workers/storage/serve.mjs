// The storage service on an ordinary machine, for tests: the same worker.js,
// with a small WebSocket server (RFC 6455, binary messages) standing in for
// Cloudflare's. Mail is appended to MAILBOX, one message a line.
//
// From the environment: OWNER, BOXES, WORKER_SEED, WORKER_KEY, FROM, TO, PORT,
// MAILBOX, CHECK_EVERY, BEHIND, USERS_URL and NAMES_KEY (the users service,
// asked for removed members over HTTP where Cloudflare has a service
// binding), REMOVED_EVERY, REMOVED_GRACE, RELAY_SCALE (the relay's caps times
// it: this relay bills nobody), and for tests only FAKE_CF: JSON, a box's
// address as this machine sees it to {cf, address}, what Cloudflare would
// say of it (Cloudflare's request.cf and CF-Connecting-IP); none is used
// when it is unset.
import { createHash } from 'node:crypto';
import { appendFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { local } from './local.mjs';
import { socketOn } from './socket.mjs';
import worker, { connecting, locate } from './worker.js';

const { env } = local(process.env);
env.MAIL = { send: async (message) => appendFileSync(process.env.MAILBOX ?? '/dev/null', `${JSON.stringify(message)}\n`) };
const FAKE_CF = JSON.parse(process.env.FAKE_CF ?? '{}');

const server = createServer(async (incoming, outgoing) => {
  const chunks = [];
  for await (const chunk of incoming) chunks.push(chunk);
  // for the tests' canary: every row every object keeps, to look for
  // addresses in (docs/design/addresses.md, Tests); Cloudflare has no such door
  if (incoming.method === 'GET' && incoming.url === '/test/rows') {
    const rows = [...env.STORAGE.all(), ...env.MAILBOX.all()].map((o) => [...o.kept]);
    outgoing.writeHead(200);
    outgoing.end(JSON.stringify(rows));
    return;
  }
  // the caller's address as Cloudflare would name it
  const seen = FAKE_CF[incoming.socket.remoteAddress?.replace(/^::ffff:/, '')]?.address ?? incoming.socket.remoteAddress?.replace(/^::ffff:/, '');
  const request = new Request(`http://storage${incoming.url}`, {
    method: incoming.method,
    headers: seen ? { 'cf-connecting-ip': seen } : {},
    body: ['GET', 'HEAD'].includes(incoming.method) ? undefined : Buffer.concat(chunks),
  });
  const answer = await worker.fetch(request, env);
  if (!incoming.url.startsWith('/relay/send/') || answer.status !== 200) console.log(incoming.method, incoming.url.slice(0, 60), answer.status);
  outgoing.writeHead(answer.status);
  outgoing.end(Buffer.from(await answer.arrayBuffer()));
});

server.on('upgrade', async (incoming, conn) => {
  const url = new URL(`http://storage${incoming.url}`);
  const box = url.pathname === '/relay/connect' ? await connecting(url, env) : null;
  if (!box) {
    conn.end('HTTP/1.1 403 Forbidden\r\n\r\n');
    return;
  }
  const seenAs = FAKE_CF[String(incoming.socket.remoteAddress ?? '').replace(/^::ffff:/, '')] ?? {};
  await locate(box, seenAs.cf, seenAs.address, env).catch((e) => console.error(String(e)));
  const socket = socketOn(conn);
  if (!(await env.MAILBOX.get(box).accept(socket, Number(url.searchParams.get('at'))))) return;
  socket.upgraded = true;
  const accept = createHash('sha1').update(`${incoming.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
  conn.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
  conn.setNoDelay(true);
  console.log('connected', box.slice(0, 12));
});

server.listen(Number(process.env.PORT ?? 8787), '0.0.0.0');
