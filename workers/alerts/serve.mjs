// The alerts service on an ordinary machine, for tests: the same worker.js.
// Mail is appended to MAILBOX, one message a line.
//
// From the environment: ADMIN_KEYS, OWNERS, FROM, PORT, MAILBOX, SILENCE, WEEK,
// WAVE, ASK.
import { appendFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { local } from './local.mjs';
import worker from './worker.js';

const { env } = local(process.env);
env.MAIL = { send: async (message) => appendFileSync(process.env.MAILBOX, `${JSON.stringify(message)}\n`) };

createServer(async (incoming, outgoing) => {
  const chunks = [];
  for await (const chunk of incoming) chunks.push(chunk);
  const request = new Request(`http://alerts${incoming.url}`, {
    method: incoming.method,
    body: ['GET', 'HEAD'].includes(incoming.method) ? undefined : Buffer.concat(chunks),
  });
  const answer = await worker.fetch(request, env);
  console.log(incoming.method, incoming.url, answer.status);
  outgoing.writeHead(answer.status);
  outgoing.end(Buffer.from(await answer.arrayBuffer()));
}).listen(Number(process.env.PORT ?? 8001), '0.0.0.0');
