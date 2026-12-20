// The unlock service on an ordinary machine, for tests: the same worker.js,
// with its storage in memory. The caller's address is what Cloudflare would
// have seen: the socket's, unless the file PUBLIC_IP names says otherwise. Its
// storage is also kept in STATE_FILE, if named, and taken up again from there.
//
// From the environment: ADMIN_KEYS, PORT, PUBLIC_IP, STATE_FILE.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import worker from './worker.js';

const file = process.env.STATE_FILE;
const kept = new Map(file && existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : []);
const keep = () => file && writeFileSync(file, JSON.stringify([...kept]));
const env = {
  ADMIN_KEYS: process.env.ADMIN_KEYS,
  STATE: {
    get: async (key) => (kept.has(key) ? kept.get(key) : null),
    put: async (key, value) => void (kept.set(key, value), keep()),
    delete: async (key) => void (kept.delete(key), keep()),
    list: async ({ prefix = '' } = {}) => ({
      keys: [...kept.keys()].filter((k) => k.startsWith(prefix)).map((name) => ({ name })), list_complete: true,
    }),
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
  // every test house is behind the one provider
  Object.defineProperty(request, 'cf', { value: { asn: 64500, country: 'US' } });
  const answer = await worker.fetch(request, env);
  console.log(incoming.method, incoming.url, answer.status);
  outgoing.writeHead(answer.status);
  outgoing.end(Buffer.from(await answer.arrayBuffer()));
}).listen(Number(process.env.PORT ?? 8000), '0.0.0.0');
