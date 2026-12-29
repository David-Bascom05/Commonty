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
// when it is unset; ROWS, a file the objects' rows are read from at start and
// written to at a stop (another version of the Worker takes them over, as at a
// deploy).
import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { deserialize, serialize } from 'node:v8';
import { local } from './local.mjs';
import { socketOn } from './socket.mjs';
import worker, { connecting, locate } from './worker.js';

const { env } = local(process.env);
env.MAIL = { send: async (message) => appendFileSync(process.env.MAILBOX ?? '/dev/null', `${JSON.stringify(message)}\n`) };
const ROWS = process.env.ROWS;
if (ROWS && existsSync(ROWS)) {
  for (const [space, name, kept] of deserialize(readFileSync(ROWS))) {
    for (const [k, v] of kept) env[space].get(name).kept.set(k, v);
  }
}
if (ROWS) {
  process.on('SIGTERM', () => {
    const rows = ['STORAGE', 'MAILBOX'].flatMap((space) => env[space].all().map((o) => [space, o.name, [...o.kept]]));
    writeFileSync(ROWS, serialize(rows));
    process.exit(0);
  });
}
// frames sent through the relay since the start, by the machine that sent them
const relayed = {};
// the same frames one by one: when, by whom, to which box, the answer,
// and the seconds it asks to be left alone
const asks = [];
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
  if (incoming.method === 'GET' && incoming.url === '/test/relayed') {
    outgoing.writeHead(200);
    outgoing.end(JSON.stringify(relayed));
    return;
  }
  if (incoming.method === 'GET' && incoming.url === '/test/asks') {
    outgoing.writeHead(200);
    outgoing.end(JSON.stringify(asks));
    return;
  }
  const by = String(incoming.socket.remoteAddress ?? '').replace(/^::ffff:/, '');
  const at = Date.now() / 1000;
  if (incoming.url.startsWith('/relay/send/')) {
    relayed[by] = (relayed[by] ?? 0) + 1;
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
  if (incoming.url.startsWith('/relay/send/')) asks.push({ at, by, to: incoming.url.split('/')[3], status: answer.status, wait: Number(answer.headers.get('retry-after') ?? 0) });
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
  // the Worker of 0.46 took the address too
  await (locate.length === 4 ? locate(box, seenAs.cf, seenAs.address, env) : locate(box, seenAs.cf, env)).catch((e) => console.error(String(e)));
  const socket = socketOn(conn);
  if (!(await env.MAILBOX.get(box).accept(socket, Number(url.searchParams.get('at'))))) return;
  socket.upgraded = true;
  const accept = createHash('sha1').update(`${incoming.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
  conn.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
  conn.setNoDelay(true);
  console.log('connected', box.slice(0, 12));
});

server.listen(Number(process.env.PORT ?? 8787), '0.0.0.0', () => {
  // with PORT=0 the system picks the port: a test reads it from this line
  console.log(`listening ${server.address().port}`);
});
