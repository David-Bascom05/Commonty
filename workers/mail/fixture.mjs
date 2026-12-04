// A message the Worker's hold seals, for the Rust side to open
// (core/mail/seal/tests/worker.rs):
//   node workers/mail/fixture.mjs > core/mail/seal/tests/from-worker.json
import { readFileSync } from 'node:fs';
import { StreamSealer, encodeSealed, hex, unhex } from './worker.js';

const fixture = JSON.parse(readFileSync(new URL('./fixture.json', import.meta.url)));
const seed = '33'.repeat(32);
const b64url = (b) => Buffer.from(b).toString('base64url');
const key = await crypto.subtle.importKey('jwk', { kty: 'OKP', crv: 'Ed25519', d: b64url(unhex(seed)), x: b64url(unhex(fixture.hold)) }, { name: 'Ed25519' }, false, ['sign']);
const sign = { key: unhex(fixture.hold), sign: async (m) => new Uint8Array(await crypto.subtle.sign({ name: 'Ed25519' }, key, m)) };
const summary = { from: 'Shop <shop@example.net>', sender: 'shop@example.net', to: 'ann', subject: 'from the worker', date: 'Thu, 03 Dec 2026 10:00:00 +0000', received: 1800000000, size: 3000, checks: { spf: 'pass', dkim: 'pass', dmarc: 'pass' } };
const raw = Uint8Array.from({ length: 3000 }, (_, i) => (i * 13) % 256);
const s = await StreamSealer.start({ recipient: unhex(fixture.public), gen: 5, summary: new TextEncoder().encode(JSON.stringify(summary)), sign });
const pieces = await s.push(raw);
pieces.push(await s.finish());
console.log(JSON.stringify({ sealed: hex(encodeSealed(s.head, pieces)), summary }));
