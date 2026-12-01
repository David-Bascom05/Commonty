// The unlock service on an ordinary machine, for tests: the same worker.js,
// with its storage in memory. The caller's address is what Cloudflare would
// have seen: the socket's, unless the file PUBLIC_IP names says otherwise.
//
// From the environment: ADMIN_KEYS, PORT, PUBLIC_IP.
import { existsSync, readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import worker from './worker.js';

const kept = new Map();
const env = {
  ADMIN_KEYS: process.env.ADMIN_KEYS,
  STATE: {
    get: async (key) => (kept.has(key) ? kept.get(key) : null),
    put: async (key, value) => void kept.set(key, value),
    delete: async (key) => void kept.delete(key),
  },
};
const override = process.env.PUBLIC_IP;

createServer(async (incoming, outgoing) => {
  const chunks = [];
  for await (const chunk of incoming) chunks.push(chunk);
  const headers = new Headers(incoming.headers);
  const seen = override && existsSync(override) ? readFileSync(override, 'utf8').trim() : incoming.socket.remoteAddress;
  headers.set('cf-connecting-ip', seen);
  const request = new Request(`http://unlock${incoming.url}`, {
    method: incoming.method,
    headers,
    body: ['GET', 'HEAD'].includes(incoming.method) ? undefined : Buffer.concat(chunks),
  });
  const answer = await worker.fetch(request, env);
  console.log(incoming.method, incoming.url, answer.status);
  outgoing.writeHead(answer.status);
  outgoing.end(Buffer.from(await answer.arrayBuffer()));
}).listen(Number(process.env.PORT ?? 8000), '0.0.0.0');
