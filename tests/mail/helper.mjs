// The member's side, for the mail VM test: a names table published, a box
// named as a fetcher, the hold listed, a kept message opened. Test keys only.
//   node helper.mjs <worker url> publish | fetchers <box key> | list | ack <id> | open <file>
import { createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { CONTEXT, NAMES_CONTEXT, hex, join, openSealed, unhex } from './worker.js';

const seed = (n) => n.toString(16).padStart(2, '0').repeat(32);
function key(seedHex) {
  const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seedHex, 'hex')]);
  const priv = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
  const pub = createPublicKey(priv).export({ format: 'der', type: 'spki' }).subarray(-32);
  return { pub: hex(pub), sign: (bytes) => hex(sign(null, Buffer.from(bytes), priv)) };
}
export const NAMES = key(seed(1));
export const DEVICE = key(seed(4));
export const ACCOUNT = seed(0xa1);
const MAIL_SECRET = seed(0x11);

async function mailPublic() {
  const sk = await crypto.subtle.importKey('pkcs8', join(unhex('302e020100300506032b656e04220420'), unhex(MAIL_SECRET)), { name: 'X25519' }, true, ['deriveBits']);
  return hex(Buffer.from((await crypto.subtle.exportKey('jwk', sk)).x, 'base64url'));
}

const [url, what, arg] = process.argv.slice(2);
const post = async (path, body, headers = {}) => {
  const a = await fetch(`${url}${path}`, { method: 'POST', body, headers });
  const text = await a.text();
  if (!a.ok) throw new Error(`${path}: ${a.status} ${text}`);
  return text;
};
const signed = (op, fields) => {
  const message = JSON.stringify({ op, at: Math.floor(Date.now() / 1000), nonce: hex(crypto.getRandomValues(new Uint8Array(8))), ...fields });
  return JSON.stringify({ key: DEVICE.pub, message, sig: DEVICE.sign(new TextEncoder().encode(CONTEXT + message)) });
};

if (what === 'publish') {
  const table = JSON.stringify({ seq: 1, issued: Math.floor(Date.now() / 1000), accounts: [{ account: ACCOUNT, names: ['ann'], devices: [DEVICE.pub], mail: { gen: 0, key: await mailPublic() } }] });
  console.log(await post('/directory/publish', JSON.stringify({ table, sig: NAMES.sign(new TextEncoder().encode(NAMES_CONTEXT + table)) })));
} else if (what === 'fetchers') {
  console.log(await post('/mail/fetchers', signed('fetchers', { account: ACCOUNT, keys: [arg] })));
} else if (what === 'list') {
  console.log(await post('/mail/list', signed('list', { account: ACCOUNT })));
} else if (what === 'ack') {
  // the member's device, once the kept copy is admitted to storage
  console.log(await post('/mail/ack', signed('ack', { account: ACCOUNT, id: arg })));
} else if (what === 'open') {
  const m = await openSealed(unhex(MAIL_SECRET), new Uint8Array(readFileSync(arg)));
  console.log(JSON.stringify({ summary: JSON.parse(new TextDecoder().decode(m.json)), length: m.raw.length, marker: Buffer.from(m.raw).includes('VM-PLAINTEXT-MARKER'), proof: m.proof[0] }));
}
