// The mail service (docs/design/email.md). Four jobs:
//
// - Receiving: Cloudflare Email Routing hands every message for the domain
//   to email(). The address is looked up in the directory; mail to an
//   address nobody holds, to a switched-off alias, or over 25 MiB is refused
//   with an ordinary bounce. Otherwise the message streams into its member's
//   hold, a Durable Object that seals it as it arrives: 1 MiB pieces under a
//   key of its own, sealed to the member's mail key, beside a small sealed
//   summary the hold signs. Nothing unsealed is ever stored.
// - The hold: the member's boxes (and devices) list, fetch and acknowledge
//   sealed messages with signed requests; a message goes once enough of them
//   have it (commonty-mail-core hold.rs). A member's app may drop mail it
//   sealed itself into another member's hold (/mail/deliver): it arrives
//   sealed and stays so.
// - The directory: which account each address is. Usernames, old ones
//   included, come from the names table the users Worker signs (NAMES_KEY);
//   aliases are made and switched off here by the account's devices.
// - Notices to members' outside addresses: invites and new devices only,
//   asked for by the users Worker (USERS_KEY), sent through Cloudflare to
//   addresses Cloudflare has verified.
//
// The address rules are commonty-mail-core's (core/mail/core), copied here
// and checked against the Rust in worker.test.mjs with fixture.json.
//
// Bindings: HOLD and DIRECTORY (Durable Objects), NOTICE (send_email),
// DOMAIN (commonty.org), NAMES_KEY (hex Ed25519: who signs the names table),
// USERS_KEY (hex Ed25519: the users Worker, which asks for notices),
// WORKER_SEED and WORKER_KEY (hex: the hold's own Ed25519 key; devices
// believe sender checks only under it), NOTICE_FROM, LINK_ORIGIN (invite
// links must start with it), CF_ACCOUNT and CF_API_TOKEN (Email Routing
// destination addresses: read and write), CF_API (tests).

const SKEW = 120;
const HEX64 = /^[0-9a-f]{64}$/;
export const PIECE = 1024 * 1024;
export const MOST = 25 * 1024 * 1024;
export const MOST_PIECES = MOST / PIECE + 1;
export const MAX_ALIASES = 100;
export const ALIASES_A_DAY = 10;
const DAY = 24 * 60 * 60;
// a message that never finished arriving is swept after this long
const SWEEP = 60 * 60;
const MOST_FETCHERS = 16;
// a sealed message of MOST bytes: head, summary, and each piece's tag and length
const MOST_SEALED = MOST + MOST_PIECES * 24 + 64 * 1024 + 80;
const MOST_SUMMARY_FIELD = 998;
// how far into a message its header block is looked for
const HEAD_MOST = 64 * 1024;
const headerEnd = (b) => {
  for (let i = 0; i + 1 < b.length; i += 1) {
    if (b[i] === 10 && (b[i + 1] === 10 || (b[i + 1] === 13 && b[i + 2] === 10))) return true;
  }
  return false;
};

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const now = () => Math.floor(Date.now() / 1000);
const text = (status, body = '') => new Response(body, { status });
const json = (value) => new Response(JSON.stringify(value), { headers: { 'content-type': 'application/json' } });
const fresh = (at) => Number.isInteger(at) && Math.abs(now() - at) <= SKEW;

export const hex = (bytes) => [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
export function unhex(s) {
  if (typeof s !== 'string' || s.length % 2 || /[^0-9a-f]/.test(s)) throw new Error('not hex');
  return Uint8Array.from(s.match(/../g) ?? [], (h) => parseInt(h, 16));
}
export function join(...parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}
const u64 = (v) => {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigUint64(0, BigInt(v), true);
  return b;
};
const readU64 = (b, at) => {
  const v = new DataView(b.buffer, b.byteOffset + at, 8).getBigUint64(0, true);
  if (v > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error('too large');
  return Number(v);
};

// ---- the address rules (core/mail/core/src/address.rs, directory.rs)

const letterOrDigit = (c) => (c >= 97 && c <= 122) || (c >= 48 && c <= 57);
const addressByte = (c) => letterOrDigit(c) || c === 45 || c === 46;
export const hasDot = (s) => s.includes('.');
function bytesOk(s) {
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (!addressByte(c)) return false;
    if (!letterOrDigit(c) && i + 1 < s.length && !letterOrDigit(s.charCodeAt(i + 1))) return false;
  }
  return true;
}
const ends = (s) => letterOrDigit(s.charCodeAt(0)) && letterOrDigit(s.charCodeAt(s.length - 1));
export const usernameOk = (s) => typeof s === 'string' && s.length >= 2 && s.length <= 39 && ends(s) && !hasDot(s) && bytesOk(s);
export const aliasOk = (s) => typeof s === 'string' && s.length >= 3 && s.length <= 64 && ends(s) && hasDot(s) && bytesOk(s);
export const kind = (s) => (usernameOk(s) ? 'username' : aliasOk(s) ? 'alias' : 'neither');
export const lower = (s) => s.replace(/[A-Z]/g, (c) => c.toLowerCase());

// d: { names: [{ name, account }], aliases: [{ name, account, on, day }] }
export function holder(d, s) {
  const n = d.names.find((x) => x.name === s);
  if (n) return n.account;
  const a = d.aliases.find((x) => x.name === s);
  return a ? a.account : null;
}

export function deliver(d, address) {
  const s = lower(address);
  const k = kind(s);
  if (k === 'username') return d.names.find((x) => x.name === s)?.account ?? null;
  if (k === 'alias') {
    const a = d.aliases.find((x) => x.name === s);
    return a && a.on ? a.account : null;
  }
  return null;
}

export function checkNames(old, next) {
  if (!next.every((n) => usernameOk(n.name))) return 'NotAUsername';
  if (next.some((n, i) => next.findIndex((m) => m.name === n.name) !== i)) return 'NameTwice';
  for (const o of old) {
    const n = next.find((x) => x.name === o.name);
    if (!n || n.account !== o.account) return 'NameMoved';
  }
  return null;
}

export function makeAlias(d, account, name, day) {
  if (!aliasOk(name)) return 'NotAnAlias';
  if (holder(d, name) !== null) return 'Taken';
  const mine = d.aliases.filter((a) => a.account === account);
  if (mine.length >= MAX_ALIASES) return 'TooMany';
  if (mine.filter((a) => a.day === day).length >= ALIASES_A_DAY) return 'TooManyToday';
  d.aliases.push({ name, account, on: true, day });
  return null;
}

export function switchAlias(d, account, name, on) {
  const a = d.aliases.find((x) => x.name === name);
  if (!a) return 'NoSuchAlias';
  if (a.account !== account) return 'NotYours';
  a.on = on;
  return null;
}

// core/mail/core/src/hold.rs
export const mayDrop = (acks, fetchers, deviceTook) => deviceTook || acks >= (fetchers >= 2 ? 2 : 1);

// ---- keys and signatures

async function verify(key, message, sig) {
  try {
    const k = await crypto.subtle.importKey('raw', key, { name: 'Ed25519' }, false, ['verify']);
    return await crypto.subtle.verify({ name: 'Ed25519' }, k, sig, message);
  } catch {
    return false;
  }
}

const b64url = (b) => btoa(String.fromCharCode(...b)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
async function signer(env) {
  const key = await crypto.subtle.importKey(
    'jwk',
    { kty: 'OKP', crv: 'Ed25519', d: b64url(unhex(env.WORKER_SEED)), x: b64url(unhex(env.WORKER_KEY)) },
    { name: 'Ed25519' },
    false,
    ['sign'],
  );
  return { key: unhex(env.WORKER_KEY), sign: async (m) => new Uint8Array(await crypto.subtle.sign({ name: 'Ed25519' }, key, m)) };
}

// ---- HPKE (RFC 9180), base mode, DHKEM(X25519, HKDF-SHA256), HKDF-SHA256,
// AES-256-GCM: what the Rust side opens with the hpke crate. Only the
// exporter is used: the message's keys are exports of it.

const I2OSP2 = (n) => Uint8Array.of(n >> 8, n & 255);
const SUITE = join(encoder.encode('HPKE'), I2OSP2(0x20), I2OSP2(1), I2OSP2(2));
const KEM_SUITE = join(encoder.encode('KEM'), I2OSP2(0x20));
const EMPTY = new Uint8Array(0);

async function hmac(key, data) {
  const k = await crypto.subtle.importKey('raw', key.length ? key : new Uint8Array(32), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return new Uint8Array(await crypto.subtle.sign('HMAC', k, data));
}
const labeledExtract = (suite, salt, label, ikm) => hmac(salt, join(encoder.encode('HPKE-v1'), suite, encoder.encode(label), ikm));
async function labeledExpand(suite, prk, label, info, len) {
  const full = join(I2OSP2(len), encoder.encode('HPKE-v1'), suite, encoder.encode(label), info);
  const out = [];
  let t = EMPTY;
  for (let i = 1; out.length * 32 < len; i += 1) {
    t = await hmac(prk, join(t, full, Uint8Array.of(i)));
    out.push(t);
  }
  return join(...out).subarray(0, len);
}

async function exporterSecret(shared, info) {
  const pskIdHash = await labeledExtract(SUITE, EMPTY, 'psk_id_hash', EMPTY);
  const infoHash = await labeledExtract(SUITE, EMPTY, 'info_hash', info);
  const secret = await labeledExtract(SUITE, shared, 'secret', EMPTY);
  return labeledExpand(SUITE, secret, 'exp', join(Uint8Array.of(0), pskIdHash, infoHash), 32);
}

async function x25519(privateKey, publicBytes) {
  const pub = await crypto.subtle.importKey('raw', publicBytes, { name: 'X25519' }, false, []);
  const dh = new Uint8Array(await crypto.subtle.deriveBits({ name: 'X25519', public: pub }, privateKey, 256));
  if (dh.every((b) => b === 0)) throw new Error('a small-order key');
  return dh;
}

async function sharedSecret(dh, enc, pkR) {
  const eae = await labeledExtract(KEM_SUITE, EMPTY, 'eae_prk', dh);
  return labeledExpand(KEM_SUITE, eae, 'shared_secret', join(enc, pkR), 32);
}

const INFO = encoder.encode('commonty mail v1\0');
async function exports(exp) {
  return {
    body: await labeledExpand(SUITE, exp, 'sec', encoder.encode('commonty mail body'), 32),
    summary: await labeledExpand(SUITE, exp, 'sec', encoder.encode('commonty mail summary'), 32),
  };
}

export async function keysTo(pkR, id) {
  const eph = await crypto.subtle.generateKey({ name: 'X25519' }, true, ['deriveBits']);
  const enc = new Uint8Array(await crypto.subtle.exportKey('raw', eph.publicKey));
  const shared = await sharedSecret(await x25519(eph.privateKey, pkR), enc, pkR);
  return { enc, keys: await exports(await exporterSecret(shared, join(INFO, id))) };
}

// the recipient's side, for tests: secret is the 32-byte X25519 secret
export async function keysFrom(secret, enc, id) {
  const sk = await crypto.subtle.importKey('pkcs8', join(unhex('302e020100300506032b656e04220420'), secret), { name: 'X25519' }, true, ['deriveBits']);
  const jwk = await crypto.subtle.exportKey('jwk', sk);
  const pkR = Uint8Array.from(atob(jwk.x.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));
  const shared = await sharedSecret(await x25519(sk, enc), enc, pkR);
  return { keys: await exports(await exporterSecret(shared, join(INFO, id))), public: pkR };
}

// ---- the sealed message (core/mail/seal/src/sealed.rs, summary.rs)

export const MAGIC = encoder.encode('CTYMAIL1');
const SUMMARY_MAGIC = encoder.encode('CTYSUM1\0');
const HOLD = encoder.encode('commonty mail hold v1\0');

// stream::nonce: 3 zero bytes, the index big-endian in 8, the last flag
export function nonce(index, last) {
  const n = new Uint8Array(12);
  new DataView(n.buffer).setBigUint64(3, BigInt(index), false);
  n[11] = last ? 1 : 0;
  return n;
}

async function gcm(key, iv, aad, data, op = 'encrypt') {
  const k = await crypto.subtle.importKey('raw', key, { name: 'AES-GCM' }, false, [op]);
  return new Uint8Array(await crypto.subtle[op]({ name: 'AES-GCM', iv, additionalData: aad }, k, data));
}

export const holdSigned = (id, recipient, body) => join(HOLD, id, recipient, u64(body.length), body);

export function envelope(body, proof) {
  const p = proof ? join(Uint8Array.of(1), proof.key, proof.sig) : Uint8Array.of(0);
  return join(SUMMARY_MAGIC, u64(body.length), body, p);
}

export function encodeHead({ id, gen, enc, summary }) {
  return join(MAGIC, id, u64(gen), enc, u64(summary.length), summary);
}

export function decodeHead(b) {
  if (b.length < 72 || hex(b.subarray(0, 8)) !== hex(MAGIC)) throw new Error('not a sealed message');
  const n = readU64(b, 64);
  if (72 + n > b.length) throw new Error('truncated');
  return { id: b.slice(8, 24), gen: readU64(b, 24), enc: b.slice(32, 64), summary: b.slice(72, 72 + n), length: 72 + n };
}

// head, then the count and each piece with its length: Sealed::encode
export const encodeSealed = (head, pieces) => join(head, u64(pieces.length), ...pieces.flatMap((p) => [u64(p.length), p]));

export function decodeSealed(b) {
  const head = decodeHead(b);
  let at = head.length;
  const n = readU64(b, at);
  at += 8;
  if (n > MOST_PIECES) throw new Error('too many pieces');
  const pieces = [];
  for (let i = 0; i < n; i += 1) {
    const len = readU64(b, at);
    at += 8;
    if (len > PIECE + 16 || at + len > b.length) throw new Error('truncated');
    pieces.push(b.slice(at, at + len));
    at += len;
  }
  if (at !== b.length) throw new Error('trailing bytes');
  return { head: b.subarray(0, head.length), id: head.id, gen: head.gen, pieces };
}

// Seals a message as it streams in: a full piece is sealed only once more
// follows, since it may be the last.
export class StreamSealer {
  static async start({ recipient, gen, summary = null, sign = null }) {
    const s = new StreamSealer();
    s.id = crypto.getRandomValues(new Uint8Array(16));
    const { enc, keys } = await keysTo(recipient, s.id);
    s.keys = keys;
    s.recipient = recipient;
    s.gen = gen;
    s.enc = enc;
    s.aad = join(MAGIC, s.id);
    s.buf = new Uint8Array(PIECE);
    s.fill = 0;
    s.count = 0;
    s.size = 0;
    if (summary) await s.summarize(summary, sign);
    return s;
  }

  // the summary, signed by the hold when `sign` is given: the head is ready after it
  async summarize(summary, sign) {
    const proof = sign ? { key: sign.key, sig: await sign.sign(holdSigned(this.id, this.recipient, summary)) } : null;
    const sealedSummary = await gcm(this.keys.summary, new Uint8Array(12), join(MAGIC, this.id, encoder.encode('summary')), envelope(summary, proof));
    this.head = encodeHead({ id: this.id, gen: this.gen, enc: this.enc, summary: sealedSummary });
  }

  async seal(plain, last) {
    if (this.count >= MOST_PIECES) throw new Error('too large');
    const piece = await gcm(this.keys.body, nonce(this.count, last), this.aad, plain);
    this.count += 1;
    return piece;
  }

  // the pieces this chunk completes
  async push(chunk) {
    this.size += chunk.length;
    if (this.size > MOST) throw new Error('too large');
    const out = [];
    let at = 0;
    while (at < chunk.length) {
      if (this.fill === PIECE) {
        out.push(await this.seal(this.buf, false));
        this.fill = 0;
      }
      const n = Math.min(PIECE - this.fill, chunk.length - at);
      this.buf.set(chunk.subarray(at, at + n), this.fill);
      this.fill += n;
      at += n;
    }
    return out;
  }

  finish() {
    return this.seal(this.buf.subarray(0, this.fill), true);
  }
}

// Opening, for tests: the envelope and the body, pieces strictly in order
export async function openSealed(secret, bytes) {
  const s = decodeSealed(bytes);
  const head = decodeHead(s.head);
  const { keys, public: pkR } = await keysFrom(secret, head.enc, head.id);
  const env = await gcm(keys.summary, new Uint8Array(12), join(MAGIC, head.id, encoder.encode('summary')), head.summary, 'decrypt');
  const aad = join(MAGIC, head.id);
  const parts = [];
  let done = false;
  for (let i = 0; i < s.pieces.length; i += 1) {
    if (done) throw new Error('a piece after the last');
    let opened = null;
    for (const last of [false, true]) {
      try {
        opened = [await gcm(keys.body, nonce(i, last), aad, s.pieces[i], 'decrypt'), last];
        break;
      } catch {
        // the other flag
      }
    }
    if (!opened) throw new Error('a piece changed, moved or from another message');
    parts.push(opened[0]);
    done = opened[1];
  }
  if (!done) throw new Error('cut short');
  const n = readU64(env, 8);
  return { id: head.id, gen: head.gen, json: env.subarray(16, 16 + n), proof: env.subarray(16 + n), raw: join(...parts), recipient: pkR };
}

// ---- signed requests: {key, message, sig}, the message JSON with op, at,
// nonce; signed over "commonty mail worker v1\n" + message

export const CONTEXT = 'commonty mail worker v1\n';

async function checkSigned(storage, { key, message, sig }, allowed) {
  if (typeof key !== 'string' || !HEX64.test(key) || typeof message !== 'string' || typeof sig !== 'string') {
    return [null, text(400, 'not a signed message')];
  }
  let good = false;
  try {
    good = await verify(unhex(key), encoder.encode(CONTEXT + message), unhex(sig));
  } catch {
    good = false;
  }
  if (!good) return [null, text(403, 'not signed by that key')];
  let msg;
  try {
    msg = JSON.parse(message);
  } catch {
    return [null, text(400, 'not json')];
  }
  if (!fresh(msg.at) || typeof msg.nonce !== 'string' || msg.nonce.length > 64) return [null, text(403, 'stale')];
  // a stranger writes nothing
  if (!(await allowed(key, msg))) return [null, text(403, 'not a key allowed that')];
  const hw = (await storage.get(`hw:${key}`)) ?? { at: 0, nonces: [] };
  if (msg.at < hw.at || (msg.at === hw.at && (hw.nonces.includes(msg.nonce) || hw.nonces.length >= 64))) {
    return [null, text(403, 'repeated or older than the last')];
  }
  await storage.put(`hw:${key}`, msg.at === hw.at ? { at: hw.at, nonces: [...hw.nonces, msg.nonce] } : { at: msg.at, nonces: [msg.nonce] });
  return [{ ...msg, key }, null];
}

// ---- the directory: one object, so two people cannot take one alias

// The names table, as the users Worker signs it:
//   {"seq": n, "accounts": [{"account": hex, "names": [current, ...old],
//     "devices": [hex Ed25519], "mail": {"gen": n, "key": hex X25519} | null}]}
// signed over "commonty mail names v1\n" + the table's text.
export const NAMES_CONTEXT = 'commonty mail names v1\n';

export function parseTable(textValue) {
  const t = JSON.parse(textValue);
  if (!Number.isSafeInteger(t.seq) || t.seq < 1 || !Array.isArray(t.accounts) || t.accounts.length > 10_000) throw new Error('table');
  const accounts = {};
  const names = [];
  for (const a of t.accounts) {
    if (!HEX64.test(a.account) || accounts[a.account]) throw new Error('account');
    if (!Array.isArray(a.names) || !Array.isArray(a.devices) || a.devices.length > 64) throw new Error('account fields');
    if (!a.devices.every((d) => HEX64.test(d))) throw new Error('device');
    const mail = a.mail ?? null;
    if (mail !== null && !(Number.isSafeInteger(mail.gen) && mail.gen >= 0 && HEX64.test(mail.key))) throw new Error('mail key');
    accounts[a.account] = { names: a.names, devices: a.devices, mail };
    for (const n of a.names) names.push({ name: n, account: a.account });
  }
  return { seq: t.seq, accounts, names };
}

export class Directory {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
  }

  async table() {
    return (await this.storage.get('table')) ?? { seq: 0, accounts: {}, names: [] };
  }

  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path === '/internal/account') return json((await this.table()).accounts[url.searchParams.get('account')] ?? null);
    if (path === '/internal/deliver') return json(await this.lookup(url.searchParams.get('address') ?? ''));
    if (path === '/internal/member') return json(this.memberOf(await this.table(), url.searchParams.get('key')));
    let body;
    try {
      body = await request.json();
    } catch {
      return text(400, 'not json');
    }
    if (path === '/directory/publish') return this.publish(body);
    if (path === '/notice') return this.notice(body);
    const t = await this.table();
    const [msg, refused] = await checkSigned(this.storage, body, async (key, m) => {
      // an account's devices manage its aliases; any member's device may look an address up
      if (m.op === 'lookup') return this.memberOf(t, key) !== null;
      return HEX64.test(m.account ?? '') && (t.accounts[m.account]?.devices ?? []).includes(key);
    });
    if (refused) return refused;
    if (`/mail/${msg.op}` !== path) return text(400, 'signed for another action');
    if (msg.op === 'lookup') return json(await this.lookup(lower(String(msg.address ?? '')), true));
    if (msg.op === 'aliases') return json(await this.aliasesOf(msg.account));
    if (msg.op === 'alias-make') return this.make(msg);
    if (msg.op === 'alias-switch') return this.switch(msg);
    return text(404, 'no such action');
  }

  memberOf(t, key) {
    for (const [account, a] of Object.entries(t.accounts)) if (a.devices.includes(key)) return account;
    return null;
  }

  async aliasesOf(account) {
    const names = (await this.storage.get(`aliases:${account}`)) ?? [];
    const out = [];
    for (const n of names) out.push({ name: n, ...(await this.storage.get(`alias:${n}`)) });
    return out;
  }

  // the directory as far as one step needs it: every name, and the aliases
  // of `account` and of `name`
  async view(name, account) {
    const t = await this.table();
    const aliases = [];
    if (account) aliases.push(...(await this.aliasesOf(account)));
    if (name && !aliases.some((a) => a.name === name)) {
      const a = await this.storage.get(`alias:${name}`);
      if (a) aliases.push({ name, ...a });
    }
    return { t, d: { names: t.names, aliases } };
  }

  // who mail to `address` goes to, and the key it is sealed to
  async lookup(address, forMember = false) {
    const s = lower(String(address));
    const { t, d } = await this.view(kind(s) === 'alias' ? s : null, null);
    const account = deliver(d, s);
    if (!account) return null;
    const a = t.accounts[account];
    return { account, mail: a?.mail ?? null, ...(forMember ? {} : { devices: a?.devices ?? [] }) };
  }

  async publish({ table: tableText, sig }) {
    if (typeof tableText !== 'string' || typeof sig !== 'string' || !HEX64.test(this.env.NAMES_KEY ?? '')) return text(400, 'not a signed table');
    let good = false;
    try {
      good = await verify(unhex(this.env.NAMES_KEY), encoder.encode(NAMES_CONTEXT + tableText), unhex(sig));
    } catch {
      good = false;
    }
    if (!good) return text(403, 'not signed by the names key');
    let next;
    try {
      next = parseTable(tableText);
    } catch (e) {
      return text(400, `malformed table: ${e.message}`);
    }
    const old = await this.table();
    if (next.seq <= old.seq) return text(409, 'not newer than the table held');
    const refused = checkNames(old.names, next.names);
    if (refused) return text(409, refused);
    await this.storage.put('table', next);
    return json({ seq: next.seq });
  }

  async make(msg) {
    const name = String(msg.name ?? '');
    const { d } = await this.view(name, msg.account);
    const refused = makeAlias(d, msg.account, name, Math.floor(now() / DAY));
    if (refused) return text(409, refused);
    const made = d.aliases[d.aliases.length - 1];
    await this.storage.put(`alias:${name}`, { account: made.account, on: true, day: made.day });
    await this.storage.put(`aliases:${msg.account}`, [...((await this.storage.get(`aliases:${msg.account}`)) ?? []), name]);
    return json({ name, on: true });
  }

  async switch(msg) {
    const name = String(msg.name ?? '');
    if (typeof msg.on !== 'boolean') return text(400, 'on: true or false');
    const { d } = await this.view(name, null);
    const refused = switchAlias(d, msg.account, name, msg.on);
    if (refused) return text(409, refused);
    const a = d.aliases.find((x) => x.name === name);
    await this.storage.put(`alias:${name}`, { account: a.account, on: a.on, day: a.day });
    return json({ name, on: a.on });
  }

  // Notices (docs/design/email.md, Notices to members' own inboxes): the
  // users Worker asks, signed; invites and new devices only.
  async notice(body) {
    if (!HEX64.test(this.env.USERS_KEY ?? '')) return text(503, 'no users key set');
    const [msg, refused] = await checkSigned(this.storage, body, async (key) => key === this.env.USERS_KEY);
    if (refused) return refused;
    return sendNotice(this.env, msg);
  }
}

// ---- notices

const EMAIL = /^[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]{1,64}@[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)+$/;
const oneLine = (s, most = 200) => typeof s === 'string' && s.length > 0 && s.length <= most && !/[\x00-\x1f\x7f]/.test(s);

async function cloudflare(env, path, init = {}) {
  const base = env.CF_API ?? 'https://api.cloudflare.com/client/v4';
  const answer = await fetch(`${base}/accounts/${env.CF_ACCOUNT}/email/routing/addresses${path}`, {
    ...init,
    headers: { authorization: `Bearer ${env.CF_API_TOKEN}`, 'content-type': 'application/json' },
  });
  const body = await answer.json().catch(() => ({}));
  return { ok: answer.ok && body.success !== false, body };
}

// whether Cloudflare holds the address as a destination its owner confirmed
export async function confirmed(env, email) {
  const want = email.toLowerCase();
  for (let page = 1; page <= 10; page += 1) {
    const { ok, body } = await cloudflare(env, `?page=${page}&per_page=50`);
    if (!ok) throw new Error('Cloudflare did not answer');
    const list = body.result ?? [];
    const found = list.find((a) => String(a.email).toLowerCase() === want);
    if (found) return Boolean(found.verified);
    if (list.length < 50) return false;
  }
  return false;
}

export async function sendNotice(env, msg) {
  const to = msg.email;
  if (typeof to !== 'string' || to.length > 254 || !EMAIL.test(to)) return text(400, 'not an email address');
  if (msg.op === 'verify') {
    // Cloudflare mails its own confirmation; once clicked the address is the member's
    const { ok, body } = await cloudflare(env, '', { method: 'POST', body: JSON.stringify({ email: to }) });
    if (!ok) return text(502, `Cloudflare refused: ${JSON.stringify(body.errors ?? [])}`);
    return json({ asked: true });
  }
  if (msg.op === 'status') return json({ confirmed: await confirmed(env, to) });
  let subject;
  let lines;
  if (msg.op === 'invite') {
    const origin = String(env.LINK_ORIGIN ?? '');
    if (!oneLine(msg.by, 39) || !oneLine(msg.link, 500) || !origin || !msg.link.startsWith(`${origin}/`)) return text(400, 'invite: by and link');
    subject = 'You are invited to Commonty';
    lines = [`${msg.by} invited you to Commonty.`, '', `To join, open this link on the device you will use: ${msg.link}`, '', 'If you did not expect this, you can ignore it.'];
  } else if (msg.op === 'device') {
    if (!oneLine(msg.username, 39) || !oneLine(msg.device, 80) || !Number.isSafeInteger(msg.when)) return text(400, 'device: username, device and when');
    subject = 'A new device signed in to your Commonty account';
    lines = [
      `A new device was added to the account ${msg.username}: ${msg.device}, at ${new Date(msg.when * 1000).toISOString().replace('T', ' ').slice(0, 16)} UTC.`,
      '',
      'If it was not you, open Commonty on one of your devices and remove it.',
    ];
  } else {
    return text(400, 'only invites and new devices are sent');
  }
  if (!(await confirmed(env, to))) return text(409, 'that address is not confirmed yet');
  await env.NOTICE.send({ from: env.NOTICE_FROM, to, subject, text: `${lines.join('\n')}\n` });
  return json({ sent: true });
}

// ---- the hold: one object per account

// a body read as it streams, refused the moment it passes `most` bytes
export async function readAtMost(body, most) {
  const parts = [];
  let n = 0;
  if (!body) return new Uint8Array(0);
  const reader = body.getReader();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    n += value.length;
    if (n > most) {
      await reader.cancel();
      throw new Error('longer than it said');
    }
    parts.push(value);
  }
  return join(...parts);
}

export class Hold {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.storage = ctx.storage;
    this.env = env;
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/internal/receive') return this.receive(request);
    const account = JSON.parse(request.headers.get('x-account') ?? 'null');
    if (!account) return text(404, 'no such account');
    if (path === '/mail/deliver') return this.deliverSealed(request, account);
    let body;
    try {
      body = await request.json();
    } catch {
      return text(400, 'not json');
    }
    const fetchers = (await this.storage.get('fetchers')) ?? [];
    const [msg, refused] = await checkSigned(this.storage, body, async (key, m) => {
      if (m.account !== account.id) return false;
      if (m.op === 'fetchers') return account.devices.includes(key);
      return account.devices.includes(key) || fetchers.includes(key);
    });
    if (refused) return refused;
    if (`/mail/${msg.op}` !== path) return text(400, 'signed for another action');
    if (msg.op === 'list') return json(await this.list());
    if (msg.op === 'get') return this.get(msg);
    if (msg.op === 'ack') return this.ack(msg, account, fetchers);
    if (msg.op === 'fetchers') return this.setFetchers(msg);
    return text(404, 'no such action');
  }

  // ARC_DOMAIN's key, kept a day
  async arcKey(selector) {
    const kept = await this.storage.get(`arckey:${selector}`);
    if (kept && now() - kept.at < DAY) return kept.der;
    const der = await dnsKey(this.env, selector);
    if (der) await this.storage.put(`arckey:${selector}`, { der, at: now() });
    return der;
  }

  async sweepSoon() {
    if ((await this.storage.getAlarm()) === null) await this.storage.setAlarm(Date.now() + SWEEP * 1000);
  }

  async drop(id) {
    const m = await this.storage.get(`m:${id}`);
    if (!m) return;
    await this.storage.delete(`h:${id}`);
    for (let i = 0; i < m.pieces; i += 1) await this.storage.delete(`p:${id}:${i}`);
    await this.storage.delete(`m:${id}`);
  }

  // A message streaming in from Email Routing, sealed piece by piece. It is
  // listed only once its last piece is stored; one cut off is swept.
  async receive(request) {
    const { gen, key, summary } = JSON.parse(request.headers.get('x-mail'));
    const s = await StreamSealer.start({ recipient: unhex(key), gen });
    const id = hex(s.id);
    const meta = { id, gen, size: 0, pieces: 0, at: now(), complete: false, acks: [], took: false, from: 'outside' };
    await this.storage.put(`m:${id}`, meta);
    await this.sweepSoon();
    const store = async (piece) => {
      await this.storage.put(`p:${id}:${meta.pieces}`, piece);
      meta.pieces += 1;
    };
    // the header block, kept in memory only until the summary is sealed
    let head = [];
    let headLength = 0;
    const sealHead = async () => {
      const bytes = join(...head);
      summary.checks = await senderChecks(bytes, (selector) => this.arcKey(selector));
      await s.summarize(encoder.encode(JSON.stringify(summary)), await signer(this.env));
      await this.storage.put(`h:${id}`, s.head);
      for (const chunk of head) for (const piece of await s.push(chunk)) await store(piece);
      head = null;
    };
    try {
      const reader = request.body.getReader();
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (head) {
          head.push(value);
          headLength += value.length;
          const sofar = join(...head);
          if (headLength >= HEAD_MOST || headerEnd(sofar)) await sealHead();
        } else {
          for (const piece of await s.push(value)) await store(piece);
        }
      }
      if (head) await sealHead();
      await store(await s.finish());
    } catch (e) {
      await this.storage.put(`m:${id}`, meta);
      await this.drop(id);
      return text(e.message === 'too large' ? 413 : 500, e.message);
    }
    meta.size = s.size;
    meta.complete = true;
    await this.storage.put(`m:${id}`, meta);
    return json({ id });
  }

  // A member's app drops mail it sealed to this member: kept as it came.
  async deliverSealed(request, account) {
    let signed;
    try {
      signed = JSON.parse(request.headers.get('x-commonty-signed') ?? '');
    } catch {
      return text(400, 'not a signed message');
    }
    // who sent it and how long it is, before a byte of it is read
    const [msg, refused] = await checkSigned(this.storage, signed, async (key, m) => m.op === 'deliver' && account.sender === key);
    if (refused) return refused;
    const length = request.headers.get('content-length');
    if (!/^(0|[1-9]\d{0,9})$/.test(length ?? '') || Number(length) > MOST_SEALED) return text(411, 'a length of at most 26 MB');
    let bytes;
    try {
      bytes = await readAtMost(request.body, Number(length));
    } catch (e) {
      return text(413, e.message);
    }
    const digest = hex(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)));
    if (msg.sha256 !== digest) return text(400, 'not the bytes signed for');
    let s;
    try {
      s = decodeSealed(bytes);
    } catch (e) {
      return text(400, `not a sealed message: ${e.message}`);
    }
    const id = hex(s.id);
    if (await this.storage.get(`m:${id}`)) return text(409, 'already here');
    await this.storage.put(`h:${id}`, s.head);
    for (let i = 0; i < s.pieces.length; i += 1) await this.storage.put(`p:${id}:${i}`, s.pieces[i]);
    await this.storage.put(`m:${id}`, {
      id, gen: s.gen, size: bytes.length, pieces: s.pieces.length, at: now(), complete: true, acks: [], took: false, from: 'member',
    });
    return json({ id });
  }

  async list() {
    const out = [];
    for (const m of (await this.storage.list({ prefix: 'm:' })).values()) {
      if (m.complete) out.push({ id: m.id, gen: m.gen, size: m.size, pieces: m.pieces, at: m.at, from: m.from });
    }
    return out;
  }

  // part -1 is the head, 0.. the pieces
  async get({ id, part }) {
    const m = await this.storage.get(`m:${String(id)}`);
    if (!m || !m.complete || !Number.isInteger(part) || part < -1 || part >= m.pieces) return text(404, 'no such part');
    const bytes = await this.storage.get(part === -1 ? `h:${id}` : `p:${id}:${part}`);
    return new Response(bytes, { headers: { 'content-type': 'application/octet-stream' } });
  }

  async ack({ id, key }, account, fetchers) {
    const m = await this.storage.get(`m:${String(id)}`);
    if (!m || !m.complete) return text(404, 'no such message');
    if (account.devices.includes(key)) m.took = true;
    else if (!m.acks.includes(key)) m.acks.push(key);
    if (mayDrop(m.acks.length, fetchers.length, m.took)) {
      await this.drop(m.id);
      return json({ dropped: true });
    }
    await this.storage.put(`m:${m.id}`, m);
    return json({ dropped: false, acks: m.acks.length });
  }

  async setFetchers({ keys }) {
    if (!Array.isArray(keys) || keys.length > MOST_FETCHERS || !keys.every((k) => HEX64.test(k))) return text(400, 'keys: up to 16 hex keys');
    await this.storage.put('fetchers', [...new Set(keys)]);
    return json({ fetchers: keys.length });
  }

  async alarm() {
    for (const m of (await this.storage.list({ prefix: 'm:' })).values()) {
      if (!m.complete && now() - m.at > SWEEP) await this.drop(m.id);
    }
    if ([...(await this.storage.list({ prefix: 'm:' })).values()].some((m) => !m.complete)) await this.sweepSoon();
  }
}

// ---- the front: Email Routing, and requests

const directory = (env) => env.DIRECTORY.get(env.DIRECTORY.idFromName('directory'));
const hold = (env, account) => env.HOLD.get(env.HOLD.idFromName(account));

// Cloudflare's sender checks, as labels, believed only under Cloudflare's
// own signature. Email Routing seals what its MX found (SPF, DKIM, DMARC)
// into an ARC set (RFC 8617): ARC-Authentication-Results, signed by its
// ARC-Seal with the key of ARC_DOMAIN (email.cloudflare.net), published in
// DNS. Only the newest set, sealed by that domain and verified here, counts;
// anything a sender wrote, any other header, any set that does not verify,
// leaves every check "unverified", never "pass".
export const ARC_DOMAIN = 'email.cloudflare.net';
export const TRUSTED_AUTHSERV = 'mx.cloudflare.net';
const UNVERIFIED = { spf: 'unverified', dkim: 'unverified', dmarc: 'unverified' };
const ARC_NAMES = ['arc-authentication-results', 'arc-message-signature', 'arc-seal'];
const MOST_ARC = 50;

// the header fields of a raw message head, unfolded, topmost first, names as written
export function headerFields(head) {
  const lines = decoder.decode(head).split(/\r?\n/);
  const out = [];
  for (const line of lines) {
    if (line === '') break;
    if (/^[ \t]/.test(line)) {
      if (out.length) out[out.length - 1][1] += ` ${line}`;
    } else {
      const at = line.indexOf(':');
      if (at > 0) out.push([line.slice(0, at), line.slice(at + 1)]);
    }
  }
  return out;
}

// DKIM's relaxed header canonicalization (RFC 6376 3.4.2)
export const relaxed = (name, value) => `${name.trim().toLowerCase()}:${value.replace(/[ \t\r\n]+/g, ' ').trim()}`;

// a DKIM tag list: tag to value, folding whitespace removed from b, bh and p
export function tagList(value) {
  const out = new Map();
  for (const part of value.split(';')) {
    const at = part.indexOf('=');
    if (at < 0) {
      if (part.trim()) return null;
      continue;
    }
    const tag = part.slice(0, at).trim();
    if (!/^[A-Za-z][A-Za-z0-9_]*$/.test(tag) || out.has(tag)) return null;
    let v = part.slice(at + 1).trim();
    if (['b', 'bh', 'p'].includes(tag)) v = v.replace(/[ \t\r\n]+/g, '');
    out.set(tag, v);
  }
  return out;
}

// The ARC sets of a message, by instance: null when any is malformed,
// repeated, or missing a part, or the instances are not 1..N
export function arcSets(fields) {
  const sets = new Map();
  for (const [name, value] of fields) {
    const n = name.trim().toLowerCase();
    if (!ARC_NAMES.includes(n)) continue;
    const i = /^\s*i\s*=\s*([1-9]\d?)\s*;/.exec(value);
    if (!i) return null;
    const set = sets.get(Number(i[1])) ?? {};
    if (set[n]) return null;
    set[n] = [name, value];
    sets.set(Number(i[1]), set);
  }
  const top = sets.size;
  if (top === 0 || top > MOST_ARC) return null;
  for (let i = 1; i <= top; i += 1) {
    const set = sets.get(i);
    if (!set || ARC_NAMES.some((n) => !set[n])) return null;
  }
  return { top, sets };
}

// what the newest ARC-Seal signs (RFC 8617 5.1.1): every set in order, its
// results, message signature and seal, the newest seal last with b= empty
export function arcSealInput({ top, sets }) {
  const lines = [];
  for (let i = 1; i <= top; i += 1) {
    const set = sets.get(i);
    for (const n of ARC_NAMES) {
      let line = relaxed(...set[n]);
      if (i === top && n === 'arc-seal') line = line.replace(/(^arc-seal:|;)(\s*b\s*=)[^;]*/i, '$1$2').trimEnd();
      lines.push(line);
    }
  }
  return lines.join('\r\n');
}

const b64 = (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));

// The newest ARC set's results when its seal verifies under ARC_DOMAIN's
// key; null otherwise. keyFor(selector) gives the key's DER (SPKI) or null.
export async function sealedResults(head, keyFor) {
  const arc = arcSets(headerFields(head));
  if (!arc) return null;
  const set = arc.sets.get(arc.top);
  const seal = tagList(set['arc-seal'][1]);
  if (!seal || seal.get('a') !== 'rsa-sha256' || (seal.get('d') ?? '').toLowerCase() !== ARC_DOMAIN) return null;
  if (!/^[A-Za-z0-9._-]{1,63}$/.test(seal.get('s') ?? '') || !(arc.top === 1 ? seal.get('cv') === 'none' : seal.get('cv') === 'pass')) return null;
  try {
    const der = await keyFor(seal.get('s'));
    if (!der) return null;
    const key = await crypto.subtle.importKey('spki', der, { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' }, false, ['verify']);
    if (!(await crypto.subtle.verify('RSASSA-PKCS1-v1_5', key, b64(seal.get('b')), encoder.encode(arcSealInput(arc))))) return null;
  } catch {
    return null;
  }
  return set['arc-authentication-results'][1].replace(/^\s*i\s*=\s*\d+\s*;/, '');
}

// RFC 8601's resinfo list: comments dropped, split on ';' outside quoted strings
export function resinfos(value) {
  const parts = [''];
  let depth = 0;
  let quoted = false;
  for (let i = 0; i < value.length; i += 1) {
    const c = value[i];
    if (c === '\\' && (quoted || depth > 0)) {
      if (!depth) parts[parts.length - 1] += c + (value[i + 1] ?? '');
      i += 1;
    } else if (quoted) {
      parts[parts.length - 1] += c;
      if (c === '"') quoted = false;
    } else if (c === '(') depth += 1;
    else if (c === ')') depth = Math.max(0, depth - 1);
    else if (depth > 0) continue;
    else if (c === '"') {
      quoted = true;
      parts[parts.length - 1] += c;
    } else if (c === ';') parts.push('');
    else parts[parts.length - 1] += c;
  }
  if (quoted || depth > 0) return null;
  return parts.map((p) => p.replace(/\s+/g, ' ').trim());
}

// The labels from verified results: each method's result at the start of
// its resinfo. SPF is the envelope sender's (smtp.mailfrom) when there is a
// HELO check beside it; a method given twice otherwise is "unverified".
export function readResults(value) {
  const parts = value === null ? null : resinfos(value);
  if (!parts || (parts.shift() ?? '').split(' ')[0].toLowerCase() !== TRUSTED_AUTHSERV) return { ...UNVERIFIED };
  const found = { spf: [], dkim: [], dmarc: [] };
  for (const p of parts) {
    const m = /^([A-Za-z0-9_-]+)(?:\/\d+)?\s*=\s*([A-Za-z]+)(?:\s|$)/.exec(p);
    if (m && Object.hasOwn(found, m[1].toLowerCase())) found[m[1].toLowerCase()].push({ result: m[2].toLowerCase(), rest: p });
  }
  const pick = (list) => (list.length === 0 ? 'none' : list.length === 1 ? list[0].result : 'unverified');
  const mailfrom = found.spf.filter((r) => /\bsmtp\.mailfrom\s*=/i.test(r.rest));
  return { spf: found.spf.length > 1 ? pick(mailfrom) : pick(found.spf), dkim: pick(found.dkim), dmarc: pick(found.dmarc) };
}

// ARC_DOMAIN's key for a selector, from DNS over HTTPS, answered with DNSSEC
export async function dnsKey(env, selector) {
  const url = `${env.DOH ?? 'https://cloudflare-dns.com/dns-query'}?name=${selector}._domainkey.${ARC_DOMAIN}&type=TXT`;
  const answer = await fetch(url, { headers: { accept: 'application/dns-json' } });
  const body = await answer.json();
  if (!answer.ok || body.Status !== 0 || body.AD !== true) return null;
  const records = (body.Answer ?? []).filter((a) => a.type === 16).map((a) => String(a.data).replace(/"\s*"/g, '').replace(/"/g, ''));
  if (records.length !== 1) return null;
  const tags = tagList(records[0]);
  if (!tags || (tags.get('k') ?? 'rsa') !== 'rsa' || !tags.get('p')) return null;
  return b64(tags.get('p'));
}

export async function senderChecks(head, keyFor) {
  return readResults(await sealedResults(head, keyFor));
}

const field = (v) => String(v ?? '').replace(/[\r\n]+\s*/g, ' ').slice(0, MOST_SUMMARY_FIELD);

export async function receive(message, env) {
  const address = lower(String(message.to ?? ''));
  const at = address.lastIndexOf('@');
  const local = address.slice(0, at);
  if (at < 1 || address.slice(at + 1) !== String(env.DOMAIN).toLowerCase()) {
    message.setReject('No such address here');
    return;
  }
  if (!(message.rawSize <= MOST)) {
    message.setReject('Message too large: 25 MB at most');
    return;
  }
  const found = await (await directory(env).fetch(`https://mail/internal/deliver?address=${encodeURIComponent(local)}`)).json();
  // nobody holds it, the alias is switched off, or the account has no mail key yet
  if (!found || !found.mail) {
    message.setReject('No such address here');
    return;
  }
  const summary = {
    from: field(message.headers.get('from')),
    sender: field(message.from),
    to: local,
    subject: field(message.headers.get('subject')),
    date: field(message.headers.get('date')),
    received: now(),
    size: message.rawSize,
  };
  const answer = await hold(env, found.account).fetch('https://mail/internal/receive', {
    method: 'POST',
    body: message.raw,
    duplex: 'half',
    headers: { 'x-mail': JSON.stringify({ gen: found.mail.gen, key: found.mail.key, summary }) },
  });
  if (answer.status === 413) {
    message.setReject('Message too large: 25 MB at most');
    return;
  }
  // anything else is Cloudflare's to retry: the sender sees a delay, not a bounce
  if (!answer.ok) throw new Error(`the hold refused: ${answer.status}`);
}

const HOLD_OPS = ['list', 'get', 'ack', 'fetchers'];
const DIRECTORY_OPS = ['lookup', 'aliases', 'alias-make', 'alias-switch'];

export default {
  async email(message, env) {
    await receive(message, env);
  },

  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (request.method !== 'POST') return text(405, 'POST only');
    if (path === '/directory/publish' || path === '/notice') return directory(env).fetch(request);
    const op = path.replace(/^\/mail\//, '');
    if (DIRECTORY_OPS.includes(op)) return directory(env).fetch(request);
    if (op === 'deliver') {
      // a member's sealed mail to another member: the recipient by address,
      // the sender by its device key, the bytes checked in the hold
      let msg;
      try {
        msg = JSON.parse(JSON.parse(request.headers.get('x-commonty-signed') ?? '{}').message);
      } catch {
        return text(400, 'not a signed message');
      }
      const d = directory(env);
      const to = await (await d.fetch(`https://mail/internal/deliver?address=${encodeURIComponent(String(msg.to ?? ''))}`)).json();
      if (!to) return text(404, 'no such address');
      const sender = await (await d.fetch(`https://mail/internal/member?key=${encodeURIComponent(JSON.parse(request.headers.get('x-commonty-signed')).key ?? '')}`)).json();
      if (!sender) return text(403, 'only members deliver');
      const headers = new Headers(request.headers);
      headers.set('x-account', JSON.stringify({ id: to.account, devices: to.devices, sender: JSON.parse(request.headers.get('x-commonty-signed')).key }));
      return hold(env, to.account).fetch(new Request(request.url, { method: 'POST', headers, body: request.body, duplex: 'half' }));
    }
    if (HOLD_OPS.includes(op)) {
      const body = await request.text();
      let account;
      try {
        account = JSON.parse(JSON.parse(body).message).account;
      } catch {
        return text(400, 'not a signed message');
      }
      if (!HEX64.test(String(account))) return text(400, 'account: hex');
      const a = await (await directory(env).fetch(`https://mail/internal/account?account=${account}`)).json();
      if (!a) return text(404, 'no such account');
      return hold(env, account).fetch(new Request(request.url, {
        method: 'POST',
        body,
        headers: { 'x-account': JSON.stringify({ id: account, devices: a.devices }) },
      }));
    }
    return text(404, 'no such path');
  },
};
