// The mail service (docs/design/email.md). Six jobs:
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
// - Notices to members' outside addresses: invites, new devices and address changes only,
//   asked for by the users Worker (USERS_KEY), sent through Cloudflare to
//   addresses Cloudflare has verified.
// - Mail to people outside Commonty, given to a relay: outside.js.
// - A member's holiday notice, answered with while they are away: away.js.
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
// destination addresses: read and write), CF_API (tests), PUSH_VAPID (JWK:
// the VAPID key wakes are signed with) and PUSH_SUBJECT (its contact).
//
// Wakes: a member's device may leave a push address (op "push", signed by
// the device, one per device). When a message is whole in the hold, each of
// the account's current devices that left one is woken with a content-free
// Web Push message (push.js), or, for a phone that left its notify key too
// and mail from outside, who wrote and the subject sealed to that key; a
// device the names table no longer lists (revoked) is forgotten instead.

import { RelaxedBody, bodyStart, dnsKey, fromOf, parseHead, senderChecks, utf8 } from './arc.js';
import { answerMail, fromAPerson, onceEach, readNotice, readSkip, skipped } from './away.js';
import { Outside } from './outside.js';
import { WAKE, checkSubscription, mailNote, notifyKeyOk, sealNotify, wake } from './push.js';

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
// box entries kept, named or removed
const MOST_BOXES = 256;
// a device is woken at most once a minute, and forgotten after five wakes failed running
export const WAKE_EVERY = 60;
// boxes watching one account's hold at once (Hold.watch)
export const MOST_WATCHERS = 8;
// a socket stands this long, then its box signs a new one
export const WATCH_FOR = 24 * 60 * 60;
export const WAKE_FAILURES = 5;
// a sealed message of MOST bytes: head, summary, and each piece's tag and length
const MOST_SEALED = MOST + MOST_PIECES * 24 + 64 * 1024 + 80;
const MOST_SUMMARY_FIELD = 998;
// What a box takes of a message, and no more (core/mail/box: MOST_HEAD,
// MOST_BODY). One it refuses would wait here for good, so none is let in;
// core/mail/box/tests/limits.json is tried on both.
export const MOST_SEALED_HEAD = 72 + 64 * 1024;
const MOST_BODY = MOST + MOST_PIECES * 16;
function boxRefuses({ head, pieces }) {
  if (head.length > MOST_SEALED_HEAD) return 'the head is too large';
  if (!pieces.length) return 'no pieces';
  return pieces.reduce((n, p) => n + p.length, 0) > MOST_BODY ? 'too large' : null;
}
// the most messages in one answer to `list`
export const MOST_LISTED = 5000;
// the most messages of one member that wait here
export const MOST_FROM_ONE = 500;
// how far into a message its header block is looked for
const HEAD_MOST = 64 * 1024;

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const now = () => Math.floor(Date.now() / 1000);
export const text = (status, body = '') => new Response(body, { status });
export const json = (value) => new Response(JSON.stringify(value), { headers: { 'content-type': 'application/json' } });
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

// An account's ban state, from the signed names table the users Worker
// publishes (docs/design/accounts.md, Bans and download access): banned,
// nothing new goes in or out and reading lasts until the deadline. Checked
// here against the table held, never asked of the users Worker per message.
// The table is signed again every few minutes (accounts worker mailside.rs,
// REPUBLISH_SECS); a held table older than this allows reading only, so a ban
// or a removed device cannot be outrun by keeping the users Worker away.
export const TABLE_FRESH = 900;
// a table without its issue time counts as old
const tableFresh = (time, issued) => Number.isSafeInteger(issued) && Number.isSafeInteger(time) && time - issued <= TABLE_FRESH;
export function policyAllows(policy, purpose, time, issued) {
  if (purpose !== 'read' && !tableFresh(time, issued)) return false;
  const state = policy?.state ?? 'active';
  if (state === 'active') return true;
  if (state === 'export') return purpose === 'read' && Number.isSafeInteger(policy.deadline) && time < policy.deadline;
  return false;
}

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
// A raw copy count cannot establish home diversity or a complete recovery
// commitment. The unlocked recipient acknowledges only after storage admission.
export const mayDrop = (_acks, _fetchers, deviceTook) => deviceTook;

// ---- keys and signatures

// The small-order Ed25519 points (libsodium's list; the top bit ignored): a
// key among them verifies forged signatures under a plain check, so none is
// ever a signer here, whatever WebCrypto does
const SMALL_ORDER = [
  '0000000000000000000000000000000000000000000000000000000000000000',
  '0100000000000000000000000000000000000000000000000000000000000000',
  '26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05',
  'c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a',
  'ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f',
  'edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f',
  'eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f',
];
// a point encoded the one way: y below 2^255 - 19 (storage/store/src/keys.rs,
// canonical), so the Worker and the boxes never disagree on a signature
export function canonical(b) {
  if (b.length !== 32) return false;
  for (let i = 31; i >= 0; i -= 1) {
    const y = i === 31 ? b[i] & 0x7f : b[i];
    const p = i === 0 ? 0xed : i === 31 ? 0x7f : 0xff;
    if (y !== p) return y < p;
  }
  return false;
}

export function smallOrder(key) {
  if (key.length !== 32) return true;
  const k = Uint8Array.from(key);
  k[31] &= 0x7f;
  const h = Array.from(k, (b) => b.toString(16).padStart(2, '0')).join('');
  return SMALL_ORDER.includes(h);
}

export async function verify(key, message, sig) {
  try {
    // a small-order key or R takes forged signatures, and the boxes' strict
    // check refuses both: so does this one
    if (smallOrder(key) || sig.length !== 64 || smallOrder(sig.slice(0, 32))) return false;
    if (!canonical(key) || !canonical(sig.slice(0, 32))) return false;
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

export async function checkSigned(storage, { key, message, sig }, allowed) {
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
//     "devices": [hex Ed25519], "mail": {"gen": n, "key": hex X25519} | null,
//     "guest": true (a guest's account: its names hold their place, and no mail
//     goes to or from it, docs/design/games.md, Guests)}]}
// signed over "commonty mail names v1\n" + the table's text.
export const NAMES_CONTEXT = 'commonty mail names v1\n';

export function parseTable(textValue) {
  const t = JSON.parse(textValue);
  if (!Number.isSafeInteger(t.seq) || t.seq < 1 || !Array.isArray(t.accounts) || t.accounts.length > 10_000) throw new Error('table');
  if (!Number.isSafeInteger(t.issued) || t.issued > now() + 120) throw new Error('issued');
  const accounts = {};
  const names = [];
  for (const a of t.accounts) {
    if (!HEX64.test(a.account) || accounts[a.account]) throw new Error('account');
    if (!Array.isArray(a.names) || !Array.isArray(a.devices) || a.devices.length > 64) throw new Error('account fields');
    if (!a.devices.every((d) => HEX64.test(d))) throw new Error('device');
    const mail = a.mail ?? null;
    if (mail !== null && !(Number.isSafeInteger(mail.gen) && mail.gen >= 0 && HEX64.test(mail.key))) throw new Error('mail key');
    const policy = a.policy ?? { state: 'active' };
    if (!['active', 'export', 'purged'].includes(policy.state)
      || (policy.state === 'export' && !Number.isSafeInteger(policy.deadline))) throw new Error('policy');
    if (a.guest !== undefined && a.guest !== true) throw new Error('guest');
    // a guest has no mailbox: whatever else the table says, nothing reaches it or speaks for it
    accounts[a.account] = a.guest === true
      ? { names: a.names, devices: [], mail: null, policy, guest: true }
      : { names: a.names, devices: a.devices, mail, policy };
    for (const n of a.names) names.push({ name: n, account: a.account });
  }
  return { seq: t.seq, issued: t.issued, accounts, names };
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
    if (path === '/internal/account') {
      const t = await this.table();
      const a = t.accounts[url.searchParams.get('account')];
      return json(a && !a.guest ? { ...a, issued: t.issued } : null);
    }
    if (path === '/internal/deliver') {
      return json((await this.lookup(url.searchParams.get('address') ?? '')) ?? { account: null, issued: (await this.table()).issued });
    }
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
      if (m.op === 'lookup') {
        const member = this.memberOf(t, key);
        return member !== null && policyAllows(t.accounts[member].policy, 'read', now(), t.issued);
      }
      if (!HEX64.test(m.account ?? '') || !(t.accounts[m.account]?.devices ?? []).includes(key)) return false;
      return policyAllows(t.accounts[m.account].policy, m.op === 'aliases' ? 'read' : 'write', now(), t.issued);
    });
    if (refused) return refused;
    if (`/mail/${msg.op}` !== path) return text(400, 'signed for another action');
    if (msg.op === 'lookup') {
      const found = await this.lookup(lower(String(msg.address ?? '')), true);
      return json(found && policyAllows(t.accounts[found.account]?.policy, 'write', now(), t.issued) ? found : null);
    }
    if (msg.op === 'aliases') return json(await this.aliasesOf(msg.account));
    if (msg.op === 'alias-make') return this.make(msg);
    if (msg.op === 'alias-switch') return this.switch(msg);
    return text(404, 'no such action');
  }

  memberOf(t, key) {
    for (const [account, a] of Object.entries(t.accounts)) if (!a.guest && a.devices.includes(key)) return account;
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
    // a guest's name is no address: refused, as one nobody holds
    if (a?.guest) return null;
    return { account, mail: a?.mail ?? null, ...(forMember ? {} : { devices: a?.devices ?? [], policy: a?.policy ?? null, issued: t.issued }) };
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
    // 409 is "not newer" alone (the users Worker publishes past it); a table
    // this Worker will not take is 422, which the users Worker never skips
    const refused = checkNames(old.names, next.names);
    if (refused) return text(422, refused);
    // A purge in the signed table: the account's hold drops what it keeps.
    // Persisted before acknowledging, so the alarm retries a failed drop.
    const purged = JSON.parse(tableText).purged ?? [];
    if (!Array.isArray(purged) || !purged.every((a) => HEX64.test(a))) return text(422, 'purge hints');
    for (const account of purged) await this.storage.put(`purge:${account}`, true);
    if (purged.length && (await this.storage.getAlarm()) === null) await this.storage.setAlarm(Date.now() + 1000);
    await this.storage.put('table', next);
    return json({ seq: next.seq });
  }

  async alarm() {
    const pending = await this.storage.list({ prefix: 'purge:', limit: 32 });
    for (const key of [...pending.keys()].slice(0, 32)) {
      const account = key.slice('purge:'.length);
      try {
        const answer = await hold(this.env, account).fetch(new Request('https://mail/internal/policy', {
          method: 'POST', headers: { 'x-account': JSON.stringify({ id: account }) },
        }));
        const queued = !this.env.OUTSIDE || (await outside(this.env).fetch(new Request('https://mail/internal/purge', {
          method: 'POST', headers: { 'x-account': JSON.stringify({ id: account }) },
        }))).ok;
        if (answer.ok && queued) await this.storage.delete(key);
      } catch { /* persisted pending hint remains for the next alarm */ }
    }
    if ((await this.storage.list({ prefix: 'purge:', limit: 1 })).size) await this.storage.setAlarm(Date.now() + 60000);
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
  // users Worker asks, signed; invites, new devices and address changes only.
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

// an erased account's address taken off Cloudflare's destinations: true
// once it is not there (any more)
export async function forget(env, email) {
  const want = email.toLowerCase();
  for (let page = 1; page <= 10; page += 1) {
    const { ok, body } = await cloudflare(env, `?page=${page}&per_page=50`);
    if (!ok) return false;
    const list = body.result ?? [];
    const found = list.find((a) => String(a.email).toLowerCase() === want);
    if (found) {
      if (!/^[A-Za-z0-9]{1,64}$/.test(String(found.id ?? ''))) return false;
      return (await cloudflare(env, `/${found.id}`, { method: 'DELETE' })).ok;
    }
    if (list.length < 50) return true;
  }
  return false;
}

// A notice as HTML, in the app's look (the design's EmailInvite and
// EmailSignin): inline styles only, as mail readers want. Paragraphs are
// lists of text and { b: text }; every value is escaped
const escapeHtml = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const SANS = "'Public Sans',Helvetica,Arial,sans-serif";

export function noticePage(title, paragraphs, code = '', button = null) {
  const p = (parts) => `<p style="margin:0 0 18px;font-size:16px;line-height:1.6">${parts.map((x) => (typeof x === 'string' ? escapeHtml(x) : `<b>${escapeHtml(x.b)}</b>`)).join('')}</p>`;
  const box = code
    ? `<div style="margin:0 0 18px;padding:16px;border-radius:10px;background:#F4F6F9;border:1px solid #D5D9D3;font-family:'IBM Plex Mono',Menlo,Consolas,monospace;font-size:20px;font-weight:600;color:#16304F;text-align:center;letter-spacing:.04em">${escapeHtml(code)}</div>`
    : '';
  const go = button
    ? `<a href="${escapeHtml(button[1])}" style="display:block;padding:14px 16px;border-radius:10px;background:#1D5C42;border:1px solid #1D5C42;color:#FFFFFF;font:600 15px ${SANS};text-decoration:none;text-align:center">${escapeHtml(button[0])}</a>`
    : '';
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>${escapeHtml(title)}</title></head>`
    + `<body style="margin:0;padding:0;background:#EEF1F5"><div style="background:#EEF1F5;padding:40px 16px;font-family:${SANS};color:#1A1F1C">`
    + '<div style="max-width:560px;margin:0 auto">'
    + '<div style="margin:0 0 20px;font-size:18px;font-weight:700;color:#16304F">Commonty</div>'
    + '<div style="background:#FFFFFF;border:1px solid #D5D9D3;border-radius:14px;padding:32px">'
    + `<h1 style="margin:0 0 18px;font-size:24px;font-weight:700;line-height:1.3">${escapeHtml(title)}</h1>`
    + paragraphs.map(p).join('') + box + go
    + '</div><div style="margin-top:20px;padding:0 4px;font-size:13px;color:#3B433E">commonty.org</div></div></div></body></html>';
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
  let page;
  const at = (when) => new Date(when * 1000).toISOString().replace('T', ' ').slice(0, 16);
  if (msg.op === 'invite') {
    const origin = String(env.LINK_ORIGIN ?? '');
    if (!oneLine(msg.by, 39) || !oneLine(msg.link, 500) || !origin || !msg.link.startsWith(`${origin}/`)) return text(400, 'invite: by and link');
    subject = 'You are invited to Commonty';
    lines = [`${msg.by} invited you to Commonty.`, '', `To join, open this link on the device you will use: ${msg.link}`, '', 'If you did not expect this, you can ignore it.'];
    const code = msg.link.includes('#') ? msg.link.slice(msg.link.indexOf('#') + 1) : '';
    page = noticePage(`${msg.by} invited you to Commonty`, [['Use this code in the Commonty app to join.']], code, ['Join', msg.link]);
  } else if (msg.op === 'device') {
    if (!oneLine(msg.username, 39) || !oneLine(msg.device, 80) || !Number.isSafeInteger(msg.when)) return text(400, 'device: username, device and when');
    subject = 'A new device signed in to your Commonty account';
    lines = [
      `A new device was added to the account ${msg.username}: ${msg.device}, at ${at(msg.when)} UTC.`,
      '',
      'If it was not you, open Commonty on one of your devices and remove it.',
    ];
    page = noticePage('A new device can open your account', [
      [{ b: msg.device }, ' was added to ', { b: msg.username }, ` at ${at(msg.when)} UTC.`],
      ["If this wasn't you, open Commonty on a device you trust and remove it in Settings."],
    ]);
  } else if (msg.op === 'address-changed') {
    // to the address it was changed from
    if (!oneLine(msg.username, 39) || !Number.isSafeInteger(msg.when)) return text(400, 'address-changed: username and when');
    subject = 'Is this you?';
    lines = [
      `The email address of the account ${msg.username} was changed, at ${at(msg.when)} UTC. This address still hears of any removal asked this week.`,
      '',
      'If it was not you, open Commonty on one of your devices: remove any device you do not know, and set the address back.',
    ];
    page = noticePage('Is this you?', [
      ['The email address of ', { b: msg.username }, ` was changed at ${at(msg.when)} UTC. This address still hears of any removal asked this week.`],
      ["If this wasn't you, open Commonty on a device you trust: remove any device you do not know, and set the address back."],
    ]);
  } else if (msg.op === 'removal') {
    // "Is this you?": a removal of one of the member's ways in, asked; its
    // link (a users-key-signed token naming the ask) only puts it on hold
    const ASKERS = { device: 'A device signed in to your account', passkey: 'A passkey of your account', 'security key': 'A security key of your account', password: 'Your account\'s password', 'recovery key': 'Your recovery key', unapproved: 'A way in your devices never approved' };
    const WAYS = ['device', 'passkey', 'security key', 'password'];
    const hold = msg.hold ?? null;
    if (!oneLine(msg.username, 39) || !WAYS.includes(msg.way) || !Object.hasOwn(ASKERS, msg.asker)
      || !Number.isSafeInteger(msg.when) || !Number.isSafeInteger(msg.until)
      || (hold !== null && (typeof hold !== 'string' || !/^[A-Za-z0-9_-]{1,400}$/.test(hold)))) {
      return text(400, 'removal: username, way, asker, when, until and hold');
    }
    const link = hold === null ? null : `${String(env.USERS_ORIGIN ?? 'https://users.commonty.org')}/v1/is-this-you?t=${hold}`;
    const who = ASKERS[msg.asker];
    // what stops it: a device's ask is disputed from another device or
    // decided by the recovery key; any device contests the others by syncing
    const byWay = msg.asker !== 'recovery key' && msg.asker !== 'unapproved';
    const stop = byWay
      ? "If it wasn't you, dispute it from another of your devices, or decide it with your recovery key, before then."
      : msg.contestable === false
        ? "If it wasn't you, someone has your recovery key: in Commonty, use it to call this off and replace it, before then."
        : "If it wasn't you, open Commonty on one of your devices before then.";
    subject = 'Is this you?';
    lines = [
      `${who} asked to remove a ${msg.way} from the account ${msg.username}, at ${at(msg.when)} UTC.`,
      `Signing in with it ends at ${at(msg.until)} UTC. A device's access to files may already be cut off.`,
      '',
      link
        ? `If it wasn't you, put it on hold: ${link}\nThe removal then waits for your recovery key.`
        : stop,
    ];
    page = noticePage('Is this you?', [
      [who, ' asked to remove a ', { b: msg.way }, ' from ', { b: msg.username }, ` at ${at(msg.when)} UTC.`],
      [`Signing in with it ends at ${at(msg.until)} UTC. A device's access to files may already be cut off.`],
      link ? ["If it wasn't you, put it on hold. The removal then waits for your recovery key."] : [stop],
    ], '', link ? ["No, it wasn't me", link] : null);
  } else if (msg.op === 'root-ask') {
    // a device asked to replace the account's recovery key: it takes over
    // at `until` unless a device or the recovery key calls it off
    if (!oneLine(msg.username, 39) || !Number.isSafeInteger(msg.when) || !Number.isSafeInteger(msg.until)) {
      return text(400, 'root-ask: username, when and until');
    }
    subject = 'Is this you?';
    lines = [
      `A device signed in to the account ${msg.username} asked to replace its recovery key, at ${at(msg.when)} UTC.`,
      `The new key takes over at ${at(msg.until)} UTC.`,
      '',
      "If it wasn't you, open Commonty on any of your devices and call it off before then.",
    ];
    page = noticePage('Is this you?', [
      ['A device signed in to ', { b: msg.username }, ` asked to replace its recovery key at ${at(msg.when)} UTC.`],
      [`The new key takes over at ${at(msg.until)} UTC.`],
      ["If this wasn't you, open Commonty on any of your devices and call it off before then."],
    ]);
  } else if (msg.op === 'account-closed') {
    // closed with the recovery key (docs/design/accounts.md, Closing an
    // account): restorable and downloadable until `until`, then erased
    if (!oneLine(msg.username, 39) || !Number.isSafeInteger(msg.when) || !Number.isSafeInteger(msg.until)) {
      return text(400, 'account-closed: username, when and until');
    }
    subject = 'Your Commonty account was closed';
    lines = [
      `The account ${msg.username} was closed with its recovery key, at ${at(msg.when)} UTC.`,
      `Until ${at(msg.until)} UTC you can still restore it or download everything in it, from any of your devices. Then everything in it is erased for good. Its username stays reserved.`,
      '',
      "If it wasn't you, someone has your recovery key: open Commonty on one of your devices, restore the account and replace the key.",
    ];
    page = noticePage('Your account was closed', [
      [{ b: msg.username }, ` was closed with its recovery key at ${at(msg.when)} UTC.`],
      [`Until ${at(msg.until)} UTC you can still restore it or download everything in it. Then everything in it is erased for good. Its username stays reserved.`],
      ["If this wasn't you, someone has your recovery key: open Commonty on a device you trust, restore the account and replace the key."],
    ]);
  } else if (msg.op === 'account-closing') {
    // a week before a closed account is erased
    if (!oneLine(msg.username, 39) || !Number.isSafeInteger(msg.until)) return text(400, 'account-closing: username and until');
    subject = 'Your Commonty account will be erased in a week';
    lines = [
      `The account ${msg.username} is closed. Until ${at(msg.until)} UTC you can still restore it or download everything in it, from any of your devices.`,
      'Then everything in it is erased for good. Its username stays reserved.',
    ];
    page = noticePage('Your account will be erased in a week', [
      [{ b: msg.username }, ` is closed. Until ${at(msg.until)} UTC you can still restore it or download everything in it.`],
      ['Then everything in it is erased for good. Its username stays reserved.'],
    ]);
  } else if (msg.op === 'account-erased') {
    // the last notice, after which this address is forgotten too (`forget`:
    // no other account uses it)
    if (!oneLine(msg.username, 39) || typeof msg.forget !== 'boolean') return text(400, 'account-erased: username and forget');
    subject = 'Your Commonty account was erased';
    lines = [
      `The account ${msg.username} was closed 90 days ago and everything in it is now erased. Its username stays reserved.`,
      '',
      'This is the last email Commonty sends to this address for it.',
    ];
    page = noticePage('Your account was erased', [
      [{ b: msg.username }, ' was closed 90 days ago and everything in it is now erased. Its username stays reserved.'],
      ['This is the last email Commonty sends to this address for it.'],
    ]);
    const sent = await confirmed(env, to);
    if (sent) await env.NOTICE.send({ from: env.NOTICE_FROM, to, subject, text: `${lines.join('\n')}\n`, html: page });
    if (msg.forget && !(await forget(env, to))) return text(502, 'Cloudflare did not forget the address');
    return json({ sent, forgotten: msg.forget });
  } else {
    return text(400, 'only invites, new devices, address changes, removals, recovery key replacements and closed accounts are sent');
  }
  if (!(await confirmed(env, to))) return text(409, 'that address is not confirmed yet');
  await env.NOTICE.send({ from: env.NOTICE_FROM, to, subject, text: `${lines.join('\n')}\n`, html: page });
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
    this.purged ||= !!await this.storage.get('terminal-purge');
    const account = JSON.parse(request.headers.get('x-account') ?? 'null');
    if (path === '/internal/policy') {
      if (!HEX64.test(account?.id ?? '')) return text(400, 'account');
      // only the directory asks, from a purge in the signed names table
      await this.purge((await this.storage.get('terminal-purge')) ?? { at: now() });
      return json({ purged: true });
    }
    if (this.purged) return text(403, 'mail was purged');
    if (path === '/internal/receive') return this.receive(request);
    if (!account) return text(404, 'no such account');
    if (path === '/mail/deliver') return this.deliverSealed(request, account);
    if (path === '/mail/watch') return this.watch(request, account);
    let body;
    try {
      body = await request.json();
    } catch {
      return text(400, 'not json');
    }
    const fetchers = (await this.storage.get('fetchers')) ?? [];
    const [msg, refused] = await checkSigned(this.storage, body, async (key, m) => {
      if (m.account !== account.id) return false;
      if (['fetchers', 'push', 'away'].includes(m.op)) return account.devices.includes(key);
      return account.devices.includes(key) || fetchers.includes(key);
    });
    if (refused) return refused;
    if (`/mail/${msg.op}` !== path) return text(400, 'signed for another action');
    if (msg.op === 'list') return json(await this.list(msg.key));
    if (msg.op === 'get') return this.get(msg);
    if (msg.op === 'ack') return this.ack(msg, account, fetchers);
    if (msg.op === 'fetchers') return this.setFetchers(msg, account.devices);
    if (msg.op === 'push') return this.setPush(msg);
    if (msg.op === 'away') return this.setAway(msg, account.devices);
    return text(404, 'no such action');
  }

  // A box that fetches this account's mail keeps a socket here and is told
  // "mail" when some comes, instead of asking every minute
  // (docs/internal/cloudflare-budget.md). The socket hibernates: an idle one
  // costs no Durable Object time, and the box's protocol pings are not billed.
  async watch(request, account) {
    if (request.headers.get('upgrade') !== 'websocket') return text(426, 'a WebSocket');
    let signed;
    try {
      signed = JSON.parse(request.headers.get('x-commonty-signed') ?? '');
    } catch {
      return text(400, 'not a signed message');
    }
    const fetchers = (await this.storage.get('fetchers')) ?? [];
    const [msg, refused] = await checkSigned(this.storage, signed, async (key, m) =>
      m.account === account.id && (account.devices.includes(key) || fetchers.includes(key)));
    if (refused) return refused;
    if (msg.op !== 'watch') return text(400, 'signed for another action');
    // one socket a key: a reconnect replaces the old one
    for (const old of this.ctx.getWebSockets(msg.key)) old.close(1000, 'replaced');
    const sockets = this.ctx.getWebSockets();
    if (sockets.length >= MOST_WATCHERS) sockets[0].close(1000, 'too many');
    const pair = new WebSocketPair();
    // tagged with the key it was signed by, and when: what wakes it is checked against both
    this.ctx.acceptWebSocket(pair[1], [msg.key, `at:${now()}`]);
    return new Response(null, { status: 101, webSocket: pair[0] });
  }

  // a watching socket's key and when it was opened
  watcher(socket) {
    const tags = this.ctx.getTags?.(socket) ?? [];
    return { key: tags[0], at: Number(String(tags[1] ?? '').slice(3)) || 0 };
  }

  closeWatchers(gone) {
    for (const socket of this.ctx.getWebSockets?.() ?? []) {
      if (!gone(this.watcher(socket).key)) continue;
      try {
        socket.close(1000, 'no longer a fetcher');
      } catch { /* closed */ }
    }
  }

  // "mail" to each socket whose key is still the account's fetcher or
  // device; a socket older than WATCH_FOR is closed (its box signs again)
  async wakeBoxes(devices) {
    const sockets = this.ctx.getWebSockets?.() ?? [];
    if (!sockets.length) return;
    const fetchers = (await this.storage.get('fetchers')) ?? [];
    for (const socket of sockets) {
      const { key, at } = this.watcher(socket);
      try {
        if (!(fetchers.includes(key) || (devices ?? []).includes(key)) || now() - at > WATCH_FOR) socket.close(1000, 'sign again');
        else socket.send('mail');
      } catch { /* gone: its box polls */ }
    }
  }

  webSocketMessage() {}

  webSocketClose(socket, code) {
    try {
      socket.close(code === 1005 ? 1000 : code, 'closed');
    } catch { /* already closed */ }
  }

  // A device's push address, or null to stop: the device's own, kept by its key
  // With it, the phone's notify key (docs/design/feed.md, Notify-only key):
  // a message from outside is then said with who it is from and its subject,
  // sealed to that key; without one, "New mail" alone
  async setPush({ key, subscription, notify }) {
    if (subscription === null) {
      await this.storage.delete(`push:${key}`);
      return json({ push: false });
    }
    let sub;
    try {
      sub = checkSubscription(subscription, this.env);
    } catch (e) {
      return text(400, e.message);
    }
    if (notify !== undefined && notify !== null && (typeof notify !== 'string' || !(await notifyKeyOk(notify)))) return text(400, 'not a notify key');
    if (notify) sub.notify = notify;
    await this.keep(`push:${key}`, sub);
    return json({ push: true });
  }

  // "You have mail" to each listed device that left a push address, at most
  // once a minute each (a wake already said new mail); one no longer listed,
  // whose address is gone, or that failed WAKE_FAILURES times running, is
  // forgotten. Never fails the mail
  async wakeDevices(devices, note = null) {
    const kept = await this.storage.list({ prefix: 'push:' });
    for (const [name, sub] of kept) {
      const key = name.slice('push:'.length);
      if (!Array.isArray(devices) || !devices.includes(key)) {
        await this.storage.delete(name);
        continue;
      }
      if (sub.woken && now() - sub.woken < WAKE_EVERY) continue;
      let status = 0;
      try {
        // a preview only to the notify key this device itself left, never stored
        const payload = note && sub.notify
          ? join(WAKE, await sealNotify(unhex(sub.notify), 'mail', encoder.encode(JSON.stringify(note))))
          : WAKE;
        status = await wake(sub, this.env, payload);
      } catch {
        status = 0;
      }
      if (status === 404 || status === 410) {
        await this.storage.delete(name);
        continue;
      }
      const failed = status >= 200 && status < 300 ? 0 : (sub.failed ?? 0) + 1;
      if (failed >= WAKE_FAILURES) await this.storage.delete(name);
      else await this.keep(name, { ...sub, woken: now(), failed });
    }
  }

  later(work) {
    if (this.ctx.waitUntil) this.ctx.waitUntil(work);
    else return work;
  }

  // ARC_DOMAIN's key, kept a day
  async arcKey(selector) {
    const kept = await this.storage.get(`arckey:${selector}`);
    if (kept && now() - kept.at < DAY) return kept.der;
    // DNS out of reach leaves the checks unverified, never the message refused
    const der = await dnsKey(this.env, selector).catch(() => null);
    if (der) await this.keep(`arckey:${selector}`, { der, at: now() });
    return der;
  }

  // An ordered terminal purge also stops an already-admitted stream from
  // recreating pieces while it awaits network/crypto. Keep this check before
  // enqueueing each storage write, with no await between check and enqueue.
  keep(key, value) {
    if (this.purged) throw new Error('mail was purged');
    return this.storage.put(key, value);
  }

  async sweepSoon() {
    if ((await this.storage.getAlarm()) === null) await this.storage.setAlarm(Date.now() + SWEEP * 1000);
  }

  async drop(id) {
    const m = await this.storage.get(`m:${id}`);
    if (!m) return;
    await this.storage.delete(`h:${id}`);
    for (let i = 0; i < m.pieces; i += 1) await this.storage.delete(`p:${id}:${i}`);
    const others = m.by ? ((await this.storage.get(`from:${m.by}`)) ?? 1) - 1 : 0;
    // together, as they came
    const gone = [this.storage.delete(`m:${id}`)];
    if (m.by) gone.push(others > 0 ? this.storage.put(`from:${m.by}`, others) : this.storage.delete(`from:${m.by}`));
    await Promise.all(gone);
  }

  // The holiday notice left, taken away (null), or with neither read: as the
  // device that wrote last has it, whatever order they come in. One of a device
  // since removed stands for nothing: any device there now may replace it, but
  // with an end of it only by something newer
  async setAway({ key, notice, sig, made, skip }, devices) {
    const had = await this.storage.get('away');
    if (notice !== undefined) {
      if (!Number.isSafeInteger(made) || made < 0 || made > now() + SKEW) return text(400, 'made: when it was written');
      let read;
      let skips;
      try {
        read = readNotice({ notice, sig });
        skips = readSkip(skip);
      } catch (e) {
        return text(400, `not a notice: ${e.message}`);
      }
      const orphan = had?.notice && !devices.includes(had.key);
      if (made > (had?.made ?? -1) || orphan) {
        // the same words again are no new notice
        await Promise.all([this.keep('away', { made, ...(read && { notice, sig, key, skip: skips }) }), had?.notice !== notice && this.storage.delete('away-had')]);
      } else if (read && made === had.made && notice === had.notice) await this.keep('away', { ...had, skip: skips });
    }
    const is = await this.storage.get('away');
    return json({ outside: Boolean(this.env.OUTSIDE_LOGIN), made: is?.made ?? null, notice: is?.notice ?? null, key: is?.key ?? null });
  }

  // The notice, if mail to `to` from `whom` is answered with it now; that it
  // was is kept first, so none is answered twice. `account`: whose hold this
  // is, with its devices as they are now: one no longer theirs says nothing
  async answers(to, whom, outside, account) {
    const is = await this.storage.get('away');
    // an alias says nothing of whose it is, and nor does its silence
    if (!is?.notice || kind(to) !== 'username' || !(account?.devices ?? []).includes(is.key)) return null;
    const read = readNotice(is);
    if (now() < read.from || now() >= read.until || (outside && !read.outside)) return null;
    if (outside && is.skip?.length) {
      const its = await Promise.all([whom, whom.slice(whom.lastIndexOf('@'))].map((w) => skipped(account.id, w)));
      if (its.some((n) => is.skip.includes(n))) return null;
    }
    const had = await onceEach(this.env.WORKER_SEED, await this.storage.get('away-had'), whom, now());
    if (!had) return null;
    await this.keep('away-had', had);
    return { ...is, text: read.text };
  }

  async answerOutside(summary, fields, id, account) {
    const from = `${summary.to}@${String(this.env.DOMAIN).toLowerCase()}`;
    const sender = lower(summary.sender);
    const ids = (fields ?? []).filter(([n]) => n.toLowerCase() === 'message-id').map(([, v]) => v.trim());
    // (a sender's own address, which their server vouches for: else the
    // answer would go to somebody whose address was only written there)
    if (!this.env.OUTSIDE_LOGIN || summary.checks?.dmarc !== 'pass' || lower(summary.from_address) !== sender) return null;
    if (ids.length !== 1 || !/^<[^<>\s]{1,900}>$/.test(ids[0]) || !fromAPerson(fields, sender, [from])) return null;
    const is = await this.answers(summary.to, sender, true, account);
    return is && { from, to: summary.sender, raw: answerMail({ from, to: summary.sender, subject: summary.subject, inReplyTo: ids[0], text: is.text, id: `away.${id}`, at: now() }) };
  }

  // A message streaming in from Email Routing, sealed piece by piece. It is
  // listed only once its last piece is stored; one cut off is swept.
  async receive(request) {
    const { gen, key, summary } = JSON.parse(request.headers.get('x-mail'));
    const s = await StreamSealer.start({ recipient: unhex(key), gen });
    const id = hex(s.id);
    const meta = { id, gen, size: 0, pieces: 0, at: now(), complete: false, acks: [], took: false, from: 'outside' };
    await this.keep(`m:${id}`, meta);
    await this.sweepSoon();
    const store = async (piece) => {
      await this.keep(`p:${id}:${meta.pieces}`, piece);
      meta.pieces += 1;
    };
    // the header block, kept in memory only, and the body's relaxed hash:
    // what the sender checks need, read as the message passes
    let head = [];
    let headLength = 0;
    let body = null;
    let fields = null;
    try {
      const reader = request.body.getReader();
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        for (const piece of await s.push(value)) await store(piece);
        if (body) body.update(value);
        else if (head) {
          head.push(value);
          headLength += value.length;
          const sofar = join(...head);
          const at = bodyStart(sofar);
          if (at >= 0) {
            head = sofar.subarray(0, at);
            body = new RelaxedBody();
            body.update(sofar.subarray(at));
          } else if (headLength > HEAD_MOST) head = null;
        }
      }
      if (Array.isArray(head)) {
        head = join(...head);
        body = new RelaxedBody();
      }
      // one reading of the header block, for what is shown and what is checked
      fields = head ? parseHead(head) : null;
      const from = fields ? fromOf(fields) : null;
      const one = (name) => {
        const f = (fields ?? []).filter(([n]) => n.toLowerCase() === name);
        return f.length === 1 ? field(utf8(f[0][1].trim())) : null;
      };
      summary.from = from ? field(utf8(from.value)) : summary.from;
      // one longer than any address can be is none: a cut one would be another's
      summary.from_address = from && from.address.length <= 320 ? from.address : '';
      summary.subject = one('subject') ?? summary.subject;
      summary.date = one('date') ?? summary.date;
      summary.checks = await senderChecks({
        fields,
        address: from?.address ?? null,
        bodyHash: body ? body.digest() : null,
        sender: summary.sender,
        now: now(),
        keyFor: (selector) => this.arcKey(selector),
      });
      await s.summarize(encoder.encode(JSON.stringify(summary)), await signer(this.env));
      await this.keep(`h:${id}`, s.head);
      await store(await s.finish());
    } catch (e) {
      await this.keep(`m:${id}`, meta);
      await this.drop(id);
      return text(e.message === 'too large' ? 413 : 500, e.message);
    }
    meta.size = s.size;
    meta.complete = true;
    await this.keep(`m:${id}`, meta);
    const account = JSON.parse(request.headers.get('x-account') ?? 'null');
    await this.wakeBoxes(account?.devices);
    await this.later(this.wakeDevices(account?.devices, mailNote(summary, now(), id, Boolean(this.env.OUTSIDE_LOGIN))));
    // the message is here: what becomes of the answer changes nothing of that
    const away = await this.answerOutside(summary, fields, id, account).catch(() => null);
    return json({ id, ...(away && { away }) });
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
    // counted before the bytes are read, and again when they are here
    const waiting = async () => (await this.storage.get(`from:${account.member}`)) ?? 0;
    const full = () => text(429, 'too many of your messages wait for this member: send it again later');
    if ((await waiting()) >= MOST_FROM_ONE) return full();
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
    const refuses = boxRefuses(s);
    if (refuses) return text(413, refuses);
    const id = hex(s.id);
    if (await this.storage.get(`m:${id}`)) return text(409, 'already here');
    const others = await waiting();
    if (others >= MOST_FROM_ONE) return full();
    await this.keep(`h:${id}`, s.head);
    for (let i = 0; i < s.pieces.length; i += 1) await this.keep(`p:${id}:${i}`, s.pieces[i]);
    const meta = {
      id, gen: s.gen, size: bytes.length, pieces: s.pieces.length, at: now(), complete: true, acks: [], took: false, from: 'member', by: account.member,
    };
    // together, with no await between: a message and its place in the count
    await Promise.all([this.keep(`m:${id}`, meta), this.keep(`from:${account.member}`, others + 1)]);
    await this.wakeBoxes(account.devices);
    await this.later(this.wakeDevices(account.devices));
    const away = await this.answers(lower(String(msg.to ?? '')), account.member, false, account).catch(() => null);
    return json({ id, ...(away && { away: { notice: away.notice, sig: away.sig, key: away.key } }) });
  }

  // MOST_LISTED at most, the oldest first: a box takes no answer longer than
  // 1 MiB. Those it has said it keeps come after the others, and one with no
  // piece, which no box keeps, after them. When more are left than one answer
  // holds, the next begins after the last of this one, and round again: so
  // none hides another for good, whatever the box does with it.
  async list(key) {
    const order = (a, b) => a.at - b.at || (a.id < b.id ? -1 : Number(a.id > b.id));
    const all = [...(await this.storage.list({ prefix: 'm:' })).values()].filter((m) => m.complete).sort(order);
    const kept = (m) => m.acks.includes(key);
    let left = all.filter((m) => m.pieces && !kept(m));
    if (left.length > MOST_LISTED) {
      const last = await this.storage.get(`listed:${key}`);
      const from = last ? left.findIndex((m) => order(m, last) > 0) : 0;
      if (from > 0) left = [...left.slice(from), ...left.slice(0, from)];
      const { at, id } = left[MOST_LISTED - 1];
      await this.keep(`listed:${key}`, { at, id });
    }
    const rest = left.length < MOST_LISTED ? [...all.filter((m) => m.pieces && kept(m)), ...all.filter((m) => !m.pieces)] : [];
    return [...left, ...rest].slice(0, MOST_LISTED).map((m) => ({ id: m.id, gen: m.gen, size: m.size, pieces: m.pieces, at: m.at, from: m.from }));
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
    await this.keep(`m:${m.id}`, m);
    return json({ dropped: false, acks: m.acks.length });
  }

  // Which boxes may collect. A device sends `boxes`, an entry each: {key, at,
  // removed}. The newest `at` a key has been given wins (removed, on a tie), so
  // devices that know different things, in any order, come to one list, and a
  // device that has not heard of a removal cannot bring the box back. A list set
  // before stays: only a removal takes a key out. `boxes: []` reads the list.
  // `keys`, as set by hand, replaces the list, less the removed
  async setFetchers({ keys, boxes }, devices) {
    const given = boxes === undefined ? keys : boxes;
    const most = boxes === undefined ? MOST_FETCHERS : MOST_BOXES;
    const entry = (b) => b && HEX64.test(b.key) && Number.isSafeInteger(b.at) && b.at >= 0 && typeof b.removed === 'boolean';
    const fine = boxes === undefined ? (k) => HEX64.test(k) : entry;
    if (!Array.isArray(given) || given.length > most || !given.every(fine)) return text(400, `keys: up to ${MOST_FETCHERS} hex keys, or boxes: up to ${MOST_BOXES} entries`);
    const known = (await this.storage.get('boxes')) ?? {};
    const before = (await this.storage.get('fetchers')) ?? [];
    let changed = false;
    for (const { key, at, removed } of boxes ?? []) {
      const had = known[key];
      if (had && !(at > had.at || (at === had.at && removed && !had.removed))) continue;
      known[key] = { at, removed };
      changed = true;
    }
    // over the most kept, the oldest entries go
    const kept = Object.entries(known).sort((x, y) => y[1].at - x[1].at).slice(0, MOST_BOXES);
    if (changed) await this.keep('boxes', Object.fromEntries(kept));
    const gone = (k) => known[k]?.removed === true;
    const named = [...new Set(boxes === undefined ? keys : before)].filter((k) => !gone(k));
    // past the most named: those already named stay, then the others by key
    const more = Object.keys(known).filter((k) => !known[k].removed && !named.includes(k)).sort();
    const list = boxes === undefined ? named : [...named, ...more].slice(0, MOST_FETCHERS);
    const left = boxes === undefined ? 0 : named.length + more.length - list.length;
    if (list.join() !== before.join()) {
      await this.keep('fetchers', list);
      // a box no longer named loses its socket at once
      this.closeWatchers((key) => !list.includes(key) && !(devices ?? []).includes(key));
    }
    return json(boxes === undefined ? { fetchers: list.length } : { fetchers: list, left });
  }

  async purge(terminal) {
    this.purged = true;
    this.closeWatchers(() => true);
    await this.storage.put('terminal-purge', terminal);
    for (const key of (await this.storage.list({})).keys()) {
      if (key !== 'terminal-purge') await this.storage.delete(key);
    }
  }

  async alarm() {
    const terminal = await this.storage.get('terminal-purge');
    if (terminal) { await this.purge(terminal); return; }
    for (const m of (await this.storage.list({ prefix: 'm:' })).values()) {
      if (!m.complete && now() - m.at > SWEEP) await this.drop(m.id);
    }
    if ([...(await this.storage.list({ prefix: 'm:' })).values()].some((m) => !m.complete)) await this.sweepSoon();
  }
}

// ---- the front: Email Routing, and requests

const directory = (env) => env.DIRECTORY.get(env.DIRECTORY.idFromName('directory'));
const outside = (env) => env.OUTSIDE.get(env.OUTSIDE.idFromName('outside'));
const hold = (env, account) => env.HOLD.get(env.HOLD.idFromName(account));

const field = (v) => String(v ?? '').replace(/[\r\n]+\s*/g, ' ').slice(0, MOST_SUMMARY_FIELD).toWellFormed();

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
  // A bounce is for good, so only for what the table states or the aliases
  // here say. What the next table may change is an error, on which the
  // sender's server tries again later.
  const old = !tableFresh(now(), found.issued);
  if (!found.account) {
    // nobody holds it, or the alias is switched off; a name may be newer than an old table
    if (old && kind(local) === 'username') throw new Error('the names table is old');
    message.setReject('No such address here');
    return;
  }
  // banned: no new mail goes in (accounts.md, Bans and download access)
  if ((found.policy?.state ?? 'active') !== 'active') {
    message.setReject(found.mail ? 'This account is not accepting new mail' : 'No such address here');
    return;
  }
  if (old) throw new Error('the names table is old');
  if (!found.mail) {
    // a member whose mail key is not published yet, or again; no device: removed
    if (found.devices.length) throw new Error('no mail key yet');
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
    headers: {
      'x-mail': JSON.stringify({ gen: found.mail.gen, key: found.mail.key, summary }),
      // the devices a wake may go to
      'x-account': JSON.stringify({ id: found.account, devices: found.devices }),
    },
  });
  if (answer.status === 413) {
    message.setReject('Message too large: 25 MB at most');
    return;
  }
  // anything else is Cloudflare's to retry: the sender sees a delay, not a bounce
  if (!answer.ok) throw new Error(`the hold refused: ${answer.status}`);
  // the holiday notice: one that cannot go is let go, or the mail would come again
  try {
    const { away } = await answer.json();
    if (!away) return;
    const Mail = env.EMAIL_MESSAGE ?? (await import('cloudflare:email')).EmailMessage;
    await message.reply(new Mail(away.from, away.to, away.raw));
  } catch {
    // (nothing is logged of whose mail it was)
  }
}

// a box's socket on an account's hold: signed as the hold's other requests,
// in a header since an upgrade has no body
async function watchHold(request, env) {
  let account;
  try {
    account = JSON.parse(JSON.parse(request.headers.get('x-commonty-signed') ?? '{}').message).account;
  } catch {
    return text(400, 'not a signed message');
  }
  if (!HEX64.test(String(account))) return text(400, 'account: hex');
  const a = await accountOf(env, account);
  if (!a) return text(404, 'no such account');
  if (!policyAllows(a.policy, 'read', now(), a.issued)) return text(403, 'mail operation refused');
  const headers = new Headers(request.headers);
  headers.set('x-account', JSON.stringify({ id: account, devices: a.devices }));
  return hold(env, account).fetch(new Request(request.url, { headers }));
}

// The directory's word on an account, kept a little while per isolate, so a
// box's or device's mail request costs one Durable Object request (its hold),
// not two (docs/internal/cloudflare-budget.md). A ban or a new device reaches
// the hold at most ACCOUNT_KEPT seconds later; the table it comes from is
// itself up to TABLE_FRESH old.
export const ACCOUNT_KEPT = 30;
const MOST_ACCOUNTS = 1024;
const accountCaches = new WeakMap();
async function accountOf(env, account) {
  const kept = accountCaches.get(env) ?? new Map();
  accountCaches.set(env, kept);
  const t = Date.now();
  const hit = kept.get(account);
  if (hit && t - hit.at < Number(env.ACCOUNT_KEPT ?? ACCOUNT_KEPT) * 1000) return hit.a;
  const a = await (await directory(env).fetch(`https://mail/internal/account?account=${account}`)).json();
  if (kept.size >= MOST_ACCOUNTS) kept.clear();
  kept.set(account, { at: t, a });
  return a;
}

const HOLD_OPS = ['list', 'get', 'ack', 'fetchers', 'push', 'away'];
const DIRECTORY_OPS = ['lookup', 'aliases', 'alias-make', 'alias-switch'];

const OUTSIDE_OPS = ['outside-send', 'outside-state', 'outside-drop'];

export { Outside };

// a device's request about mail to people outside: whose device it is, and
// that the mail is from an address of theirs, before the queue hears of it
async function toOutside(request, env, op) {
  if (!env.OUTSIDE) return text(501, 'not switched on');
  const send = op === 'outside-send';
  const body = send ? request.body : await request.text();
  let msg;
  try {
    msg = JSON.parse(JSON.parse(send ? request.headers.get('x-commonty-signed') ?? '' : body).message);
  } catch {
    return text(400, 'not a signed message');
  }
  if (!HEX64.test(String(msg?.account))) return text(400, 'account: hex');
  const a = await accountOf(env, msg.account);
  if (!a) return text(404, 'no such account');
  if (!policyAllows(a.policy, op === 'outside-state' ? 'read' : 'write', now(), a.issued)) return text(403, 'mail operation refused');
  if (send) {
    const from = String(msg.from ?? '');
    const at = from.lastIndexOf('@');
    const mine = at > 0 && from === lower(from) && from.slice(at + 1) === String(env.DOMAIN).toLowerCase()
      && await (await directory(env).fetch(`https://mail/internal/deliver?address=${encodeURIComponent(from.slice(0, at))}`)).json();
    if (mine?.account !== msg.account) return text(403, 'not an address of yours');
  }
  const headers = new Headers(request.headers);
  headers.set('x-account', JSON.stringify({ id: msg.account, devices: a.devices }));
  return outside(env).fetch(new Request(request.url, { method: 'POST', headers, body, duplex: 'half' }));
}

export default {
  async email(message, env) {
    await receive(message, env);
  },

  async fetch(request, env) {
    try {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path === '/mail/watch') return await watchHold(request, env);
    if (request.method !== 'POST') return text(405, 'POST only');
    if (path === '/directory/publish' || path === '/notice') return directory(env).fetch(request);
    if (path === '/outside/events') return env.OUTSIDE ? await outside(env).fetch(request) : text(404, 'no such path');
    const op = path.replace(/^\/mail\//, '');
    if (OUTSIDE_OPS.includes(op)) return await toOutside(request, env, op);
    if (DIRECTORY_OPS.includes(op)) return await directory(env).fetch(request);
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
      if (!to.account) return text(404, 'no such address');
      const senderKey = JSON.parse(request.headers.get('x-commonty-signed')).key;
      const member = await (await d.fetch(`https://mail/internal/member?key=${encodeURIComponent(senderKey ?? '')}`)).json();
      if (!member) return text(403, 'only members deliver');
      const sender = await (await d.fetch(`https://mail/internal/account?account=${member}`)).json();
      if (!policyAllows(sender?.policy, 'write', now(), sender?.issued)) return text(403, 'mail upload refused');
      if (!policyAllows(to.policy, 'write', now(), to.issued)) return text(403, 'account not accepting new mail');
      const headers = new Headers(request.headers);
      headers.set('x-account', JSON.stringify({ id: to.account, devices: to.devices, sender: senderKey, member }));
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
      const a = await accountOf(env, account);
      if (!a) return text(404, 'no such account');
      // Existing downloads and their fetcher/push setup stay available during
      // export. Acknowledgement can erase retained mail, so it needs write.
      if (!policyAllows(a.policy, op === 'ack' || op === 'away' ? 'write' : 'read', now(), a.issued)) return text(403, 'mail operation refused');
      return hold(env, account).fetch(new Request(request.url, {
        method: 'POST',
        body,
        headers: { 'x-account': JSON.stringify({ id: account, devices: a.devices }) },
      }));
    }
    return text(404, 'no such path');
    } catch {
      return text(503, 'mail unavailable');
    }
  },
};
