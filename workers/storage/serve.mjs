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
// frames sent through the relay since the start, by the machine that sent
// them; and by it, what they ask (core/storage/net/src/wire.rs, Op), of whom
// and what came back
const relayed = {};
const relayedFor = {};
// of the last ten minutes, each question of how much room a box has (what a
// round of repair begins with) and each frame that failed or took over a
// second: [when (ms), by, op, to, status, the box's own word, how long (ms),
// whether the asker was still there]. The box's word is its signed answer's
// first byte after the magic (wire.rs, Status), -1 for none
const FREE = 7;
const heard = [];
const HEARD_FOR = 600_000;
const MOST = 32 * 1024 * 1024;
const FAKE_CF = JSON.parse(process.env.FAKE_CF ?? '{}');

function frame(opcode, payload) {
  const n = payload.length;
  const head = n < 126 ? Buffer.from([0x80 | opcode, n])
    : n < 65536 ? Buffer.from([0x80 | opcode, 126, n >> 8, n & 255])
      : Buffer.concat([Buffer.from([0x80 | opcode, 127]), (() => {
        const b = Buffer.alloc(8);
        b.writeBigUInt64BE(BigInt(n));
        return b;
      })()]);
  return Buffer.concat([head, payload]);
}

// one box's socket: frames in (masked, from the box), frames out
function socketOn(conn) {
  let buffered = Buffer.alloc(0);
  let parts = [];
  let open = true;
  const socket = {
    upgraded: false,
    send(bytes) {
      if (open) conn.write(frame(2, Buffer.from(bytes)));
    },
    close(code = 1000) {
      if (!socket.upgraded) {
        conn.end('HTTP/1.1 403 Forbidden\r\n\r\n');
        return;
      }
      if (!open) return;
      open = false;
      const b = Buffer.alloc(2);
      b.writeUInt16BE(code);
      conn.end(frame(8, b));
    },
  };
  const gone = () => {
    if (open) open = false;
    socket.onclose?.(1006);
    socket.onclose = null;
  };
  conn.on('close', gone);
  conn.on('error', gone);
  conn.on('data', (chunk) => {
    buffered = Buffer.concat([buffered, chunk]);
    for (;;) {
      if (buffered.length < 2) return;
      const fin = buffered[0] & 0x80;
      const opcode = buffered[0] & 0x0f;
      const masked = buffered[1] & 0x80;
      let len = buffered[1] & 0x7f;
      let at = 2;
      if (len === 126) {
        if (buffered.length < 4) return;
        len = buffered.readUInt16BE(2);
        at = 4;
      } else if (len === 127) {
        if (buffered.length < 10) return;
        len = Number(buffered.readBigUInt64BE(2));
        at = 10;
      }
      if (len > MOST) {
        conn.destroy();
        return;
      }
      const mask = masked ? buffered.subarray(at, at + 4) : null;
      if (masked) at += 4;
      if (buffered.length < at + len) return;
      const payload = Buffer.from(buffered.subarray(at, at + len));
      buffered = buffered.subarray(at + len);
      if (mask) for (let i = 0; i < payload.length; i += 1) payload[i] ^= mask[i & 3];
      if (opcode === 8) {
        socket.close(1000);
        return;
      }
      if (opcode === 9) {
        if (open) conn.write(frame(10, payload));
        continue;
      }
      if (opcode === 10) continue;
      parts.push(payload);
      if (fin) {
        const whole = Buffer.concat(parts);
        parts = [];
        if (opcode !== 1) socket.onmessage?.(whole.buffer.slice(whole.byteOffset, whole.byteOffset + whole.length));
      }
    }
  });
  return socket;
}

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
    outgoing.end(JSON.stringify({ frames: relayed, asks: relayedFor }));
    return;
  }
  if (incoming.method === 'GET' && incoming.url === '/test/heard') {
    outgoing.writeHead(200);
    outgoing.end(JSON.stringify(heard));
    return;
  }
  if (incoming.url.startsWith('/relay/send/')) {
    const by = String(incoming.socket.remoteAddress ?? '').replace(/^::ffff:/, '');
    relayed[by] = (relayed[by] ?? 0) + 1;
  }
  // the caller's address as Cloudflare would name it
  const seen = FAKE_CF[incoming.socket.remoteAddress?.replace(/^::ffff:/, '')]?.address ?? incoming.socket.remoteAddress?.replace(/^::ffff:/, '');
  const request = new Request(`http://storage${incoming.url}`, {
    method: incoming.method,
    // what a box says of a relay frame goes on as sent (worker.js, URGENT_HEADER)
    headers: {
      ...(seen ? { 'cf-connecting-ip': seen } : {}),
      ...(incoming.headers['x-commonty-urgent'] === undefined ? {} : { 'x-commonty-urgent': incoming.headers['x-commonty-urgent'] }),
    },
    body: ['GET', 'HEAD'].includes(incoming.method) ? undefined : Buffer.concat(chunks),
  });
  const asked = Date.now();
  const answer = await worker.fetch(request, env);
  if (incoming.url.startsWith('/relay/send/')) {
    const by = String(incoming.socket.remoteAddress ?? '').replace(/^::ffff:/, '');
    const ask = `${by} ${Buffer.concat(chunks)[12]} ${incoming.url.slice('/relay/send/'.length)} ${answer.status}`;
    relayedFor[ask] = (relayedFor[ask] ?? 0) + 1;
    const op = Buffer.concat(chunks)[12];
    const said = answer.status === 200 ? (new Uint8Array(await answer.clone().arrayBuffer())[4] ?? -1) : -1;
    const took = Date.now() - asked;
    if (op === FREE || answer.status !== 200 || said !== 0 || took > 1000) {
      while (heard.length && heard[0][0] < asked - HEARD_FOR) heard.shift();
      heard.push([asked, by, op, incoming.url.slice('/relay/send/'.length), answer.status, said, took, !incoming.socket.destroyed]);
    }
  }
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

server.listen(Number(process.env.PORT ?? 8787), '0.0.0.0');
