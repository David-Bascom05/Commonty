// The storage service (docs/design/storage.md, Repair). Three jobs, none of
// which needs to read anything a box holds:
//
// - The relay: a box behind a home router dials out to its own object here
//   and keeps the socket open; the owner's devices and other boxes post signed
//   requests to it, and the box's signed answers come back. Both ends sign
//   (storage/net/src/wire.rs), so the relay can only drop or delay.
// - Repair leases: one box at a time may rebuild a piece, and a committed
//   rebuild is signed as a receipt. Receipts delete nothing: only the
//   owner's signed keep record lets a box drop a copy.
//   The same rules as LocalArbiter in storage/store/src/repair.rs.
// - Spot checks: now and then a random box is asked for a random block of a
//   random piece, which it can answer only with the bytes; failures and
//   repair falling behind are mailed to the owner.
//
// Bindings: MAILBOX and STORAGE (Durable Objects), MAIL (send_email, as the
// alerts service), OWNER (the fleet's owner's root storage key, hex: its
// account, brought by a device or read from a box, says which devices sign,
// and it sees the whole fleet's status), OWNERS (more owners, space-separated,
// for a service with no users Worker; with one, every current member of its
// signed roots table is served besides: docs/design/storage.md, Placement),
// BOXES (JSON: box name
// to {tpm}: its TPM key, as in boxes/<name>.key), WORKER_SEED and WORKER_KEY (this service's own Ed25519
// key, hex: it signs receipts, spot checks and where boxes are), HOME_SECRET
// (keys the hash that tells a box's address again without keeping it; WORKER_SEED's
// hash when unset), FROM and TO (mail), CHECK_EVERY and BEHIND (seconds, for tests),
// MINE_MOST (how many "this box is mine" slots), MINE_PER_ADDRESS (new slots
// a day from one IPv4 address or IPv6 /56), MINE_NEW and MINE_IDLE
// (seconds a slot written once, and one written since, is kept unwritten),
// USERS (the users Worker, a service binding; USERS_URL on an ordinary
// machine), NAMES_KEY (hex: the users Worker's names key), REMOVED_EVERY and
// REMOVED_GRACE, POLICY_EVERY and ROOTS_EVERY (seconds, for tests), CONTROL
// (the alerts Worker's KV namespace, read for its `quiet` key: the relay's
// budget below).
//
// Members an admin removed (docs/design/storage.md, Removing a member): the
// users Worker's table of their storage keys, signed with its names key as
// the mail Worker's names table is. Their devices are refused from then on;
// after the grace what is kept here for them (account, leases, keep
// revisions) goes. The table only grows. This service erases no piece: the
// boxes do, on the whole names log checked themselves, never on this word.
//
// "This box is mine" (docs/design/accounts.md, Privacy): members' records of
// their own boxes, each sealed to its owner's devices and one length, kept in
// slots by random id. Anyone may list them; nothing here says whose they are
// or which box each names.
//
// Where boxes are (docs/design/storage.md, Placement): a box's region is where
// Cloudflare sees its address, and boxes seen at one address are one home.
// Neither is the box's to say: the service signs both, and devices and boxes
// place pieces by what it signed.

import { signedByBox } from '../unlock/worker.js';

const SKEW = 120;
const LEASE_FOR = 600;
// a signed connect is good for this long, and once
const CONNECT_SKEW = 30;
const CHECK_EVERY = 4 * 60 * 60;
const CHECKS = 3;
const BEHIND = 2 * 24 * 60 * 60;
// a box's state is written when it changes, otherwise at most this often
const REFRESH = 24 * 60 * 60;
const WAIT = 60_000;
const BLOCK = 64 * 1024;
const MOST_FRAME = 30 * 1024 * 1024;
const HEX64 = /^[0-9a-f]{64}$/;
// a sealed "this box is mine" record, hex (storage/store/src/mine.rs, SEALED_LEN)
const MINE_SEALED = /^[0-9a-f]{518}$/;
const MINE_SPARE = 64;
const MINE_PER_ADDRESS = 16;
// devices write each slot of theirs again daily (storage/store/src/mine.rs, REFRESH)
const MINE_NEW = 7 * 24 * 60 * 60;
const MINE_IDLE = 30 * 24 * 60 * 60;
export const REMOVED_CONTEXT = 'commonty users removed v1\n';
export const ROOTS_CONTEXT = 'commonty users roots v1\n';
export const POLICY_CONTEXT = 'commonty users storage policy v1\n';
// an answer of the users Worker's roots is good this long for a match; a
// mismatch asks again after ROOTS_RETRY (storage/net/src/removed.rs, RootGate)
const ROOTS_EVERY = 60;
const ROOTS_RETRY = 2;
// how often the users Worker's signed ban table is read again; how old a
// table may be for an upload, and for a download (users Worker out of reach)
const POLICY_EVERY = 120;
const POLICY_FRESH = 300;
const POLICY_STALE_READ = 24 * 60 * 60;
const REMOVED_EVERY = 5 * 60;
// a removed account's root in the roots table: no key at all
const NO_ROOT = '0'.repeat(64);
// (storage/net/src/removed.rs, PROVISIONAL)
const MEMBERS_PROVISIONAL = 10 * 60;
// as long as the boxes keep a removed member's pieces (storage/net/src/removed.rs, GRACE)
const REMOVED_GRACE = 30 * 24 * 60 * 60;

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const now = () => Math.floor(Date.now() / 1000);
const text = (status, body = '') => new Response(body, { status });
const json = (value) => new Response(JSON.stringify(value), { headers: { 'content-type': 'application/json' } });
const fresh = (at) => Number.isInteger(at) && Math.abs(now() - at) <= SKEW;

const HEX_BYTE = Array.from({ length: 256 }, (_, b) => b.toString(16).padStart(2, '0'));
// (in pieces: a long chain makes no array of millions of strings)
export const hex = (bytes) => {
  const out = [];
  for (let at = 0; at < bytes.length; at += 65536) {
    let piece = '';
    const end = Math.min(bytes.length, at + 65536);
    for (let i = at; i < end; i += 1) piece += HEX_BYTE[bytes[i]];
    out.push(piece);
  }
  return out.join('');
};
export function unhex(s) {
  if (typeof s !== 'string' || s.length % 2 || /[^0-9a-f]/i.test(s)) throw new Error('not hex');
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

// BLAKE3, as the boxes hash (the reference algorithm, unkeyed, 32 bytes)
const IV = Uint32Array.of(0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19);
const PERMUTE = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const [CHUNK_START, CHUNK_END, PARENT, ROOT] = [1, 2, 4, 8];

function compress(cv, m, counter, len, flags) {
  const s = new Uint32Array(16);
  s.set(cv);
  s.set(IV.subarray(0, 4), 8);
  s[12] = counter % 0x100000000;
  s[13] = Math.floor(counter / 0x100000000);
  s[14] = len;
  s[15] = flags;
  const g = (a, b, c, d, x, y) => {
    s[a] = s[a] + s[b] + x;
    s[d] = ((s[d] ^ s[a]) >>> 16) | ((s[d] ^ s[a]) << 16);
    s[c] = s[c] + s[d];
    s[b] = ((s[b] ^ s[c]) >>> 12) | ((s[b] ^ s[c]) << 20);
    s[a] = s[a] + s[b] + y;
    s[d] = ((s[d] ^ s[a]) >>> 8) | ((s[d] ^ s[a]) << 24);
    s[c] = s[c] + s[d];
    s[b] = ((s[b] ^ s[c]) >>> 7) | ((s[b] ^ s[c]) << 25);
  };
  let w = Uint32Array.from(m);
  for (let r = 0; r < 7; r += 1) {
    g(0, 4, 8, 12, w[0], w[1]);
    g(1, 5, 9, 13, w[2], w[3]);
    g(2, 6, 10, 14, w[4], w[5]);
    g(3, 7, 11, 15, w[6], w[7]);
    g(0, 5, 10, 15, w[8], w[9]);
    g(1, 6, 11, 12, w[10], w[11]);
    g(2, 7, 8, 13, w[12], w[13]);
    g(3, 4, 9, 14, w[14], w[15]);
    w = Uint32Array.from(PERMUTE, (i) => w[i]);
  }
  for (let i = 0; i < 8; i += 1) {
    s[i] ^= s[i + 8];
    s[i + 8] ^= cv[i];
  }
  return s;
}

function words(bytes) {
  const block = new Uint8Array(64);
  block.set(bytes);
  const v = new DataView(block.buffer);
  return Uint32Array.from({ length: 16 }, (_, i) => v.getUint32(i * 4, true));
}

// what a chunk or parent leaves for the last compression: inputs, not yet run
function chunkOutput(bytes, counter) {
  let cv = IV;
  const blocks = Math.max(1, Math.ceil(bytes.length / 64));
  for (let b = 0; b < blocks - 1; b += 1) {
    cv = compress(cv, words(bytes.subarray(b * 64, b * 64 + 64)), counter, 64, b === 0 ? CHUNK_START : 0).subarray(0, 8);
  }
  const last = bytes.subarray((blocks - 1) * 64);
  return { cv, m: words(last), counter, len: last.length, flags: (blocks === 1 ? CHUNK_START : 0) | CHUNK_END };
}

const chain = (o) => compress(o.cv, o.m, o.counter, o.len, o.flags).subarray(0, 8);
const parent = (left, right) => {
  const m = new Uint32Array(16);
  m.set(left);
  m.set(right, 8);
  return { cv: IV, m, counter: 0, len: 64, flags: PARENT };
};

export function blake3(bytes) {
  const chunks = Math.max(1, Math.ceil(bytes.length / 1024));
  const stack = [];
  for (let i = 0; i < chunks - 1; i += 1) {
    let cv = chain(chunkOutput(bytes.subarray(i * 1024, i * 1024 + 1024), i));
    let total = i + 1;
    while ((total & 1) === 0) {
      cv = chain(parent(stack.pop(), cv));
      total >>= 1;
    }
    stack.push(cv);
  }
  let out = chunkOutput(bytes.subarray((chunks - 1) * 1024), chunks - 1);
  while (stack.length) out = parent(stack.pop(), chain(out));
  const root = compress(out.cv, out.m, out.counter, out.len, out.flags | ROOT);
  const result = new Uint8Array(32);
  const v = new DataView(result.buffer);
  for (let i = 0; i < 8; i += 1) v.setUint32(i * 4, root[i], true);
  return result;
}

// the boxes' byte layout (storage/store/src/codec.rs): little-endian
// integers, and u64-length-prefixed strings
class Writer {
  constructor() {
    this.parts = [];
  }
  raw(b) {
    this.parts.push(b);
    return this;
  }
  u8(v) {
    return this.raw(Uint8Array.of(v));
  }
  u32(v) {
    const b = new Uint8Array(4);
    new DataView(b.buffer).setUint32(0, v, true);
    return this.raw(b);
  }
  u64(v) {
    const b = new Uint8Array(8);
    new DataView(b.buffer).setBigUint64(0, BigInt(v), true);
    return this.raw(b);
  }
  bytes(b) {
    return this.u64(b.length).raw(b);
  }
  done() {
    return join(...this.parts);
  }
}

class Reader {
  constructor(b) {
    this.b = b;
    this.at = 0;
  }
  raw(n) {
    if (n < 0 || this.at + n > this.b.length) throw new Error('truncated');
    const out = this.b.subarray(this.at, this.at + n);
    this.at += n;
    return out;
  }
  u8() {
    return this.raw(1)[0];
  }
  u32() {
    return new DataView(this.raw(4).slice().buffer).getUint32(0, true);
  }
  big() {
    return new DataView(this.raw(8).slice().buffer).getBigUint64(0, true);
  }
  u64() {
    const v = this.big();
    if (v > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error('too large');
    return Number(v);
  }
  bytes() {
    return this.raw(this.u64());
  }
  rest() {
    return this.raw(this.b.length - this.at);
  }
}

// Ed25519 through WebCrypto, which Workers and Node both have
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
  return async (message) => new Uint8Array(await crypto.subtle.sign({ name: 'Ed25519' }, key, message));
}

// Requests and answers (storage/net/src/wire.rs)
export const OP = { get: 1, range: 2, exists: 3, put: 4, delete: 5, list: 6, free: 7, spot: 8, disks: 10 };
const REQUEST = encoder.encode('commonty storage request v1\0');
const ANSWER = encoder.encode('commonty storage answer v1\0');

// disk 0 as CSQ1, which every box reads; another disk of the box as CSQ2,
// its number after the op (storage/core/src/disks.rs)
function requestHead({ op, disk = 0, name, a = 0, b = 0, to, from, time, nonce }, bodyHash) {
  const w = new Writer();
  if (disk === 0) w.raw(encoder.encode('CSQ1')).u8(op);
  else w.raw(encoder.encode('CSQ2')).u8(op).u64(disk);
  return w.bytes(encoder.encode(name)).u64(a).u64(b)
    .raw(to).raw(from).u64(time).raw(nonce).raw(bodyHash).done();
}

export async function sealRequest(req, sign, from) {
  const nonce = crypto.getRandomValues(new Uint8Array(16));
  const body = req.body ?? new Uint8Array(0);
  const head = requestHead({ ...req, from, time: now(), nonce }, blake3(body));
  const sig = await sign(join(REQUEST, head));
  return { frame: new Writer().bytes(head).raw(sig).raw(body).done(), id: blake3(head) };
}

// the parts of a request the relay looks at, signature checked; the body is
// left to the box (hashing megabytes is not the relay's to pay for)
export async function peekRequest(frame) {
  const r = new Reader(frame);
  const head = r.bytes();
  const sig = r.raw(64);
  const h = new Reader(head);
  const magic = decoder.decode(h.raw(4));
  if (magic !== 'CSQ1' && magic !== 'CSQ2') throw new Error('not a request');
  const op = h.u8();
  if (magic === 'CSQ2') h.u64();
  const name = decoder.decode(h.bytes());
  h.raw(16);
  const to = h.raw(32);
  const from = h.raw(32);
  const time = h.u64();
  if (!(await verify(from, join(REQUEST, head), sig))) throw new Error('not signed');
  return { to: hex(to), from: hex(from), time, op, name };
}

export async function openAnswer(frame, boxKey, id) {
  const r = new Reader(frame);
  const head = r.raw(4 + 1 + 32 + 32 + 32);
  const sig = r.raw(64);
  const body = r.rest();
  const h = new Reader(head);
  if (decoder.decode(h.raw(4)) !== 'CSA1') throw new Error('not an answer');
  const status = h.u8();
  const req = h.raw(32);
  const bodyHash = h.raw(32);
  const from = h.raw(32);
  if (hex(from) !== hex(boxKey) || hex(req) !== hex(id) || hex(blake3(body)) !== hex(bodyHash)) {
    throw new Error('an answer from another box, to another request, or changed');
  }
  if (!(await verify(boxKey, join(ANSWER, head), sig))) throw new Error('answer not signed');
  return { status, body };
}

// A stripe record (storage/store/src/stripe.rs): the owner-signed facts and
// the unsigned list of holders
export function decodeStripe(bytes) {
  const r = new Reader(bytes);
  if (decoder.decode(r.raw(18)) !== 'commonty stripe v2') throw new Error('not a stripe record');
  const bundle = r.raw(32);
  const k = r.u32();
  const m = r.u32();
  const pieceLen = r.u64();
  const len = r.u64();
  const count = (size) => {
    const n = r.u64();
    if (n * size > bytes.length) throw new Error('count beyond the data');
    return n;
  };
  const fingerprints = Array.from({ length: count(32) }, () => r.raw(32));
  const roots = Array.from({ length: count(32) }, () => r.raw(32));
  const signedPart = bytes.subarray(0, r.at);
  const owner = r.raw(32);
  const signature = r.raw(64);
  const rev = r.big();
  const holders = Array.from({ length: count(24) }, () => ({ piece: r.u64(), place: String(r.big()), gen: r.big() }));
  return { bundle, k, m, pieceLen, len, fingerprints, roots, signedPart, owner, signature, rev, holders };
}

// signed by the owner's root or a device its account lists now (`signers`, a Set)
export async function stripeValid(st, signers) {
  const n = st.k + st.m;
  return signers.has(hex(st.owner)) && st.k >= 1 && st.fingerprints.length === n && st.roots.length === n
    && (await verify(st.owner, st.signedPart, st.signature));
}

export const blocksIn = (st) => Math.max(1, Math.ceil(st.pieceLen / BLOCK));

// a spot check's answer (storage/net/src/server.rs, spot_body) against the
// root the owner signed (storage/store/src/piece.rs, merkle_check)
export function checkSpot(st, piece, leaf, body) {
  try {
    const r = new Reader(body);
    const block = r.bytes();
    const steps = r.u64();
    if (steps > 64) return false;
    const path = Array.from({ length: steps }, () => (r.u8() === 1 ? r.raw(32) : null));
    if (r.at !== body.length) return false;
    const root = st.roots[piece];
    const want = Math.min(BLOCK, Math.max(0, st.pieceLen - leaf * BLOCK));
    if (!root || block.length !== want) return false;
    let h = blake3(block);
    let i = leaf;
    for (const sib of path) {
      if (sib) h = i % 2 === 0 ? blake3(join(Uint8Array.of(1), h, sib)) : blake3(join(Uint8Array.of(1), sib, h));
      else if (i % 2 === 1) return false;
      i = Math.floor(i / 2);
    }
    return i === 0 && hex(h) === hex(root);
  } catch {
    return false;
  }
}

// The owner's keep record (storage/store/src/stripe.rs, Keep): where the
// owner's device keeps each piece, signed by that device
export function decodeKeep(bytes) {
  const r = new Reader(bytes);
  if (decoder.decode(r.raw(16)) !== 'commonty keep v2') throw new Error('not a keep record');
  const bundle = r.raw(32);
  const k = r.u32();
  const m = r.u32();
  const rev = r.big();
  const g = r.u64();
  if (g * 8 > bytes.length) throw new Error('count beyond the data');
  const seen = Array.from({ length: g }, () => r.u64());
  const n = r.u64();
  if (n * 16 > bytes.length) throw new Error('count beyond the data');
  const kept = Array.from({ length: n }, () => ({ piece: r.u64(), place: String(r.big()) }));
  const signedPart = bytes.subarray(0, r.at);
  const owner = r.raw(32);
  const signature = r.raw(64);
  if (r.at !== bytes.length) throw new Error('keep record');
  return { bundle, k, m, rev, seen, kept, signedPart, owner, signature };
}

export async function keepValid(kp, signers) {
  return signers.has(hex(kp.owner)) && (await verify(kp.owner, kp.signedPart, kp.signature));
}

// The owner's account (storage/store/src/account.rs): a chain of links, each
// naming the devices after it and their key generation. The first is signed
// by the owner's first root key, which names the account; each later one by
// the root in force or a device of the link before (storage/core/src/
// account.rs, chain_ok); a device leaving moves the generation on, and a
// hand-over moves the root to a new key (docs/design/storage.md, Replacing
// the recovery key). Its devices and the root in force sign the owner's
// records and requests.
// A chain with a checkpoint (CTYACCT2, docs/design/storage.md, Checkpoints)
// says where it starts, the hash of the link before, and each link's kind
// (1: a hand-over, 2: a checkpoint, which carries the state the rules need of
// the links before it).
const MOST_EVER = 65536;
const MOST_ARCHIVE = MOST_EVER * 104 + 40;
const CHECKPOINT = 'commonty checkpoint v1';
export function decodeAccount(bytes) {
  const r = new Reader(bytes);
  const magic = decoder.decode(r.raw(8));
  if (magic !== 'CTYACCT1' && magic !== 'CTYACCT2') throw new Error('not an account');
  const v2 = magic === 'CTYACCT2';
  const owner = r.raw(32);
  const start = v2 ? r.u64() : 0;
  const before = v2 ? r.raw(32) : new Uint8Array(32);
  const n = r.u64();
  if (n * 8 > bytes.length) throw new Error('count beyond the data');
  if (n > MOST_LINKS) throw new Error('account too long');
  const links = [];
  for (let i = 0; i < n; i += 1) {
    let raw = r.bytes();
    let kind = null;
    if (v2) {
      if (!raw.length || raw[0] > 7) throw new Error('account link: kind');
      kind = raw[0];
      raw = raw.subarray(1);
    }
    const l = new Reader(raw);
    const gen = l.big();
    const recovery = hex(l.raw(32));
    const nd = l.u64();
    if (nd * 80 > raw.length) throw new Error('count beyond the data');
    // MOST_DEVICES
    if (nd > 64) throw new Error('account link: too many devices');
    const devices = [];
    const deviceSeals = [];
    for (let j = 0; j < nd; j += 1) {
      l.big();
      if (l.bytes().length > MOST_NAME) throw new Error('account link: device name too long');
      devices.push(hex(l.raw(32)));
      deviceSeals.push(hex(l.raw(32)));
    }
    const ns = l.u64();
    if (ns * 40 > raw.length) throw new Error('count beyond the data');
    // MOST_SEALS
    if (ns > 65) throw new Error('account link: too many seals');
    const sealedTo = [];
    for (let j = 0; j < ns; j += 1) {
      sealedTo.push(hex(l.raw(32)));
      if (l.bytes().length > MOST_SEALED) throw new Error('account link: seal too long');
    }
    const prev = l.bytes();
    if (prev.length > MOST_PREV) throw new Error('account link: generation before too long');
    const signer = l.raw(32);
    // after the signer: the signature alone, or a hand-over's new root and
    // witness, their signatures and the signature
    let newRoot = null;
    let witness = null;
    let proof = null;
    let witnessed = null;
    // and the protection mark after those (PROTECT1)
    const left = raw.length - l.at;
    const handsOver = kind === null ? left === 256 || left === 264 : (kind & 1) === 1;
    if (kind === null && ![64, 72, 256, 264].includes(left)) throw new Error('account link');
    if (handsOver) {
      newRoot = hex(l.raw(32));
      witness = hex(l.raw(32));
    }
    let checkpoint = null;
    if (kind !== null && (kind & 2) === 2) {
      if (decoder.decode(l.raw(CHECKPOINT.length)) !== CHECKPOINT) throw new Error('account link: checkpoint');
      const root = hex(l.raw(32));
      const lists = [64, MOST_EVER, MOST_EVER].map((most) => {
        const c = l.u64();
        if (c * 32 > raw.length || c > most) throw new Error('account link: checkpoint too long');
        return Array.from({ length: c }, () => hex(l.raw(32)));
      });
      if (l.bytes().length > MOST_ARCHIVE) throw new Error('account link: archive too long');
      checkpoint = { root, vouched: lists[0], roots: lists[1], devices: lists[2] };
    }
    const protectedMark = kind === null ? left === 72 || left === 264 : (kind & 4) === 4;
    if (protectedMark && decoder.decode(l.raw(8)) !== 'PROTECT1') throw new Error('account link');
    const body = raw.subarray(0, l.at);
    if (newRoot !== null) {
      proof = l.raw(64);
      witnessed = l.raw(64);
    }
    const signature = l.raw(64);
    if (l.at !== raw.length) throw new Error('account link');
    links.push({ raw, body, gen, recovery, devices, deviceSeals, sealedTo, signer, signature, newRoot, witness, proof, witnessed, sealsPrev: prev.length > 0, checkpoint, protected: protectedMark });
  }
  if (r.at !== bytes.length) throw new Error('account');
  // MOST_HAND_OVERS
  if (links.filter((l) => l.newRoot !== null).length > 32) throw new Error('account: too many hand-overs');
  if (start > 0 && !links[0]?.checkpoint) throw new Error('account: starts from no checkpoint');
  return { owner, start, before, links };
}

// the checkpoint a chain starts from, if it starts from one
function baseOf(acc) {
  return (acc.start ?? 0) > 0 ? acc.links[0].checkpoint : null;
}

// the same chain from link `start` on (a checkpoint), or null
export function rebasedAccount(acc, start) {
  const i = start - (acc.start ?? 0);
  if (i < 0) return null;
  if (i === 0) return acc;
  if (i >= acc.links.length || !acc.links[i].checkpoint) return null;
  return { owner: acc.owner, start, before: blake3(acc.links[i - 1].raw), links: acc.links.slice(i) };
}

// two chains from one start, or null when they cannot be (one leaves before
// a checkpoint the other starts from)
function alignedAccounts(a, b) {
  const start = Math.max(a.start ?? 0, b.start ?? 0);
  const x = rebasedAccount(a, start);
  const y = rebasedAccount(b, start);
  if (!x || !y) return null;
  if (start > 0 && x.links.length && y.links.length
    && (hex(x.before) !== hex(y.before) || hex(x.links[0].body) !== hex(y.links[0].body))) return null;
  return [x, y];
}

// the root in force for link `upto`: the last one handed over to before it
export function rootAt(acc, upto) {
  let root = baseOf(acc)?.root ?? hex(acc.owner);
  for (let i = 0; i < upto && i < acc.links.length; i += 1) if (acc.links[i].newRoot !== null) root = acc.links[i].newRoot;
  return root;
}

// The vouched devices after the links before `upto` (storage/core/src/
// account.rs, vouched): the first link's, and any a link signed by a vouched
// device added; a link the root alone signed only takes devices away; a
// hand-over made when none was vouched vouches for the devices it lists
export function vouchedAt(acc, upto) {
  const base = baseOf(acc);
  if (base && upto === 0) return [...base.vouched];
  if (upto === 0 || !acc.links.length) return [];
  let v = base ? [...base.vouched] : [...acc.links[0].devices];
  let root = base?.root ?? hex(acc.owner);
  for (let i = 1; i < upto && i < acc.links.length; i += 1) {
    const l = acc.links[i];
    const signer = hex(l.signer);
    const byDevice = signer !== root && v.includes(signer);
    // the recovery path: the witness alone is vouched for from then on
    if (l.newRoot !== null && v.length === 0) v = l.devices.filter((d) => d === l.witness);
    else v = l.devices.filter((d) => v.includes(d) || (byDevice && !acc.links[i - 1].devices.includes(d)));
    if (l.newRoot !== null) root = l.newRoot;
  }
  return v;
}

// links up to and including the last hand-over: a branch off before it is never taken
export function pinnedOf(acc) {
  let n = baseOf(acc) ? 1 : 0;
  acc.links.forEach((l, i) => { if (l.newRoot !== null) n = i + 1; });
  return n;
}

// The devices after the last link and the root in force, if every link is
// signed as the rules say (storage/core/src/account.rs, chain_ok): who signs,
// generations, recovery halves, seals only to a link's recovery half and
// devices, hand-overs signed by both roots and never back to a root, no root
// ever a device.
// a part of an account's chain, in bytes: well under the 2 MB a stored value
// may hold
const ACCOUNT_PART = 1024 * 1024;

// storage/store/src/account.rs: the longest link and account its bounds allow
export const MOST_NAME = 64;
export const MOST_SEALED = 160;
export const MOST_PREV = 160;
export const MOST_LINK_BYTES = 8 + 32 + 8 + 64 * (8 + 8 + MOST_NAME + 32 + 32) + 8 + 65 * (32 + 8 + MOST_SEALED) + 8 + MOST_PREV + 32 + 256 + 8;
export const MOST_ACCOUNT_BYTES = 8 + 32 + 8 + 1024 * (8 + MOST_LINK_BYTES);
// the body: the account in hex, in a little JSON
export const MOST_ACCOUNT_BODY = 2 * MOST_ACCOUNT_BYTES + 1024;

// {"account": "<hex>"} as bytes, read without a string copy of the hex: the
// account's bytes, or null
export function accountFromJson(raw) {
  const key = encoder.encode('"account"');
  let i = 0;
  find: for (; i + key.length <= raw.length; i += 1) {
    for (let j = 0; j < key.length; j += 1) if (raw[i + j] !== key[j]) continue find;
    break;
  }
  if (i + key.length > raw.length) return null;
  i += key.length;
  const space = (c) => c === 0x20 || c === 0x09 || c === 0x0a || c === 0x0d;
  while (i < raw.length && space(raw[i])) i += 1;
  if (raw[i] !== 0x3a) return null;
  i += 1;
  while (i < raw.length && space(raw[i])) i += 1;
  if (raw[i] !== 0x22) return null;
  i += 1;
  let end = i;
  while (end < raw.length && raw[end] !== 0x22) end += 1;
  if (end >= raw.length || (end - i) % 2 !== 0) return null;
  const nib = (c) => (c >= 0x30 && c <= 0x39 ? c - 0x30 : c >= 0x61 && c <= 0x66 ? c - 0x57 : c >= 0x41 && c <= 0x46 ? c - 0x37 : -1);
  const out = new Uint8Array((end - i) / 2);
  for (let k = 0; k < out.length; k += 1) {
    const hi = nib(raw[i + 2 * k]);
    const lo = nib(raw[i + 2 * k + 1]);
    if (hi < 0 || lo < 0) return null;
    out[k] = hi * 16 + lo;
  }
  return out;
}

// a body read as it streams, refused the moment it passes `most` bytes
export async function readUpTo(stream, most) {
  if (!stream) return new Uint8Array(0);
  const reader = stream.getReader();
  const parts = [];
  let n = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    n += value.length;
    if (n > most) {
      await reader.cancel();
      throw new Error('too long');
    }
    parts.push(value);
  }
  const out = new Uint8Array(n);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

// storage/store/src/account.rs MOST_LINKS, HEADROOM
const MOST_LINKS = 1024;
const HEADROOM = 256;
const DEVICE_RUN = 10;

// `trusted`: how many first links were checked before (the chain held, which
// this one extends); their signatures are not checked again
export async function accountCheck(acc, owner, trusted = 0) {
  if (hex(acc.owner) !== owner || !acc.links.length) return null;
  const start = acc.start ?? 0;
  const base = baseOf(acc);
  let prev = null;
  let root = base?.root ?? owner;
  const roots = new Set(base ? base.roots : [owner]);
  // every key a link before listed as a device
  const pastDevices = new Set(base ? base.devices : []);
  const isSorted = (list) => list.every((k, j) => j === 0 || list[j - 1] < k);
  // device links in a row since the root last signed
  let run = 0;
  // the devices vouched for before link i (vouchedAt, carried along: linear)
  let vouched = [];
  for (let i = 0; i < acc.links.length; i += 1) {
    const l = acc.links[i];
    const signer = hex(l.signer);
    if (!l.sealedTo.every((t) => t === l.recovery || l.deviceSeals.includes(t))) return null;
    const cp = l.checkpoint;
    if (cp) {
      // the root's, at the generation it is at, sealed again to each device
      // and the recovery half; its lists sorted
      if (l.newRoot !== null || cp.root !== signer || signer !== root || !cp.roots.includes(cp.root)
        || ![cp.vouched, cp.roots, cp.devices].every(isSorted)
        || ![...l.deviceSeals, l.recovery].every((k) => l.sealedTo.includes(k))) return null;
      if (prev === null && start === 0) return null;
    }
    if (prev === null && base) {
      // the checkpoint this chain starts from: its root's word, consistent
      if (!cp.vouched.every((d) => l.devices.includes(d)) || !l.devices.every((d) => cp.devices.includes(d))) return null;
    } else if (prev === null) {
      if (signer !== owner || l.newRoot !== null) return null;
    } else {
      // protection is never taken back
      if (prev.protected && !l.protected) return null;
      const byRoot = signer === root;
      if (!byRoot && !prev.devices.includes(signer)) return null;
      // the last HEADROOM links below MOST_LINKS are the root's alone, and a
      // device's link changes the generation or the devices (account.rs, room_ok)
      if (!byRoot && i >= MOST_LINKS - HEADROOM) return null;
      run = byRoot ? 0 : run + 1;
      if (run > DEVICE_RUN) return null;
      const pairs = (x) => x.devices.map((d, j) => `${d}:${x.deviceSeals[j]}`).sort().join(',');
      // unless its one change is the protection mark (account.rs, mark_protected)
      if (!byRoot && l.gen === prev.gen && pairs(l) === pairs(prev) && !(l.protected && !prev.protected)) return null;
      const removed = prev.devices.some((d) => !l.devices.includes(d));
      // a device moves the generation to the next; the root past any
      const up = byRoot ? l.gen > prev.gen : l.gen === prev.gen + 1n;
      // only a link that moves the generation seals the one before
      if (!(up || (!removed && l.gen === prev.gen && !l.sealsPrev))) return null;
      if (l.newRoot !== null) {
        // by the root in force, witnessed by a vouched device of the link
        // before (any of its devices when none is vouched), a new generation
        // sealing the one before, to a key never a root nor ever a device
        const v = vouched;
        const witnessOk = v.length ? v.includes(l.witness) : prev.devices.includes(l.witness);
        if (!byRoot || !(l.gen > prev.gen) || !l.sealsPrev || !witnessOk
          || roots.has(l.newRoot) || pastDevices.has(l.newRoot)) return null;
      } else if (l.recovery !== prev.recovery) return null;
    }
    if (l.newRoot !== null) roots.add(l.newRoot);
    if (l.devices.some((d) => roots.has(d))) return null;
    const before = prev ? blake3(prev.raw) : (start > 0 ? acc.before : new Uint8Array(32));
    const message = new Writer().raw(encoder.encode('commonty account link v1')).raw(acc.owner).u64(start + i)
      .raw(before).raw(l.body).done();
    if (i >= trusted) {
      if (!(await verify(l.signer, message, l.signature))) return null;
      if (l.newRoot !== null && !(await verify(unhex(l.newRoot), message, l.proof))) return null;
      if (l.newRoot !== null && !(await verify(unhex(l.witness), message, l.witnessed))) return null;
    }
    // vouched for after this link, as vouchedAt has it
    if (prev === null) vouched = base ? [...base.vouched] : [...l.devices];
    else {
      const byDevice = signer !== root && vouched.includes(signer);
      if (l.newRoot !== null && vouched.length === 0) vouched = l.devices.filter((d) => d === l.witness);
      else vouched = l.devices.filter((d) => vouched.includes(d) || (byDevice && !prev.devices.includes(d)));
    }
    if (l.newRoot !== null) root = l.newRoot;
    for (const d of l.devices) pastDevices.add(d);
    // a checkpoint after the first: the state of the links before, exactly
    if (cp && prev !== null) {
      const same = (a, b) => a.length === b.length && a.every((k, j) => k === b[j]);
      if (!same(cp.vouched, [...vouched].sort()) || !same(cp.roots, [...roots].sort())
        || !same(cp.devices, [...pastDevices].sort())) return null;
    }
    prev = l;
  }
  return { devices: prev.devices, root };
}

export async function accountDevices(acc, owner) {
  return (await accountCheck(acc, owner))?.devices ?? null;
}

// The owner's hand-over against a branch only a root key made (storage/core/
// src/account.rs, race_wins): `next` hands over from the fork on and a device
// vouched for at the fork took part in it (signed a link or witnessed the
// hand-over); none took part in `old` from the fork on
// (storage/core/src/account.rs, backed_from): the set follows the branch,
// a device it drops gone for good
function backed(acc, from, v0) {
  let v = [...v0];
  for (const l of acc.links.slice(from)) {
    if (v.includes(hex(l.signer)) || (l.newRoot !== null && v.includes(l.witness))) return true;
    v = v.filter((d) => l.devices.includes(d));
  }
  return false;
}
export function raceWins(old, next, common) {
  if (common === 0 || common >= old.links.length || common >= next.links.length) return false;
  const v = vouchedAt(old, common);
  return next.links.slice(common).some((l) => l.newRoot !== null) && backed(next, common, v) && !backed(old, common, v);
}

// whether `next` replaces `old` (storage/core/src/account.rs, may_replace):
// an extension always; the owner's witnessed hand-over over a rival one at
// the fork where they part (raceWins); another branch only when longer, its
// first link off `old` is the root's in force there (the owner taking its
// account back), and it leaves `old` after the last hand-over `old` holds
// `next` is `old` and links after it (a true extension), its devices each as
// `old` last listed them, signing and sealing keys alike: a revoke, never an add
export function extendsKeeping(nextWhole, oldWhole) {
  const both = hex(nextWhole.owner) === hex(oldWhole.owner) ? alignedAccounts(nextWhole, oldWhole) : null;
  if (!both) return false;
  const [next, old] = both;
  if (next.links.length < old.links.length) return false;
  for (let i = 0; i < old.links.length; i += 1) if (hex(old.links[i].body) !== hex(next.links[i].body)) return false;
  const pairs = (acc) => {
    const last = acc.links[acc.links.length - 1];
    return last.devices.map((d, i) => `${d}:${last.deviceSeals[i]}`);
  };
  const before = new Set(pairs(old));
  return pairs(next).every((p) => before.has(p));
}

// `logRoot`: the root the users log holds for this owner, when known
export function replacesAccount(nextWhole, oldWhole, logRoot = null) {
  if (hex(nextWhole.owner) !== hex(oldWhole.owner)) return false;
  // a chain that drops the protection mark never replaces one holding it
  if (oldWhole.links.some((l) => l.protected) && !nextWhole.links.some((l) => l.protected)) return false;
  const len = (a) => (a.start ?? 0) + a.links.length;
  const both = alignedAccounts(nextWhole, oldWhole);
  // a checkpoint past everything held, whose links before it are not here:
  // only one signed by the root in force held here or by the users log's
  // root, and going further (anyone can sign a checkpoint with a key of
  // their own: length alone never decides)
  if (!both) {
    const base = baseOf(nextWhole);
    // the checkpoint's root, or the root in force at the chain's head (which
    // signed a hand-over in it), is the root held here or the users log's
    const held = rootAt(oldWhole, oldWhole.links.length);
    const head = rootAt(nextWhole, nextWhole.links.length);
    const anchored = base !== null && [base.root, head].some((r) => r === held || (logRoot !== null && r === logRoot));
    return anchored && (nextWhole.start ?? 0) >= len(oldWhole) && len(nextWhole) > len(oldWhole);
  }
  const [next, old] = both;
  let common = 0;
  while (common < old.links.length && common < next.links.length
    // a link is what its signer signed: a copy signed again is the same link
    && hex(old.links[common].body) === hex(next.links[common].body)) common += 1;
  if (common >= old.links.length) return next.links.length >= old.links.length;
  if (raceWins(old, next, common)) return true;
  const at = next.links[common];
  const byRoot = at !== undefined && hex(at.signer) === rootAt(next, common);
  return byRoot && common >= pinnedOf(old) && common < next.links.length && next.links.length > old.links.length;
}

// A repair receipt (storage/store/src/repair.rs, Receipt)
// v2 names the owner whose space the piece is in, so one owner's receipt
// cannot stand for another's piece
export function receiptMessage(owner, { bundle, k, m, piece }, place, gen) {
  return new Writer().raw(encoder.encode('commonty storage receipt v2\0')).raw(unhex(owner)).raw(bundle)
    .u32(k).u32(m).u64(piece).u64(place).u64(gen).done();
}

// "<bundle hex>.<k>-<m>.<piece>", numbers written one way only (no leading
// zeros), so one piece has one key
const LEASE = /^([0-9a-f]{64})\.(0|[1-9]\d{0,2})-(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})$/;
export function parseLease(name) {
  const p = LEASE.exec(String(name));
  if (!p) return null;
  const [k, m, piece] = [Number(p[2]), Number(p[3]), Number(p[4])];
  if (k < 1 || k + m > 255 || piece >= k + m) return null;
  return { bundle: unhex(p[1]), k, m, piece, key: `${p[1]}.${k}-${m}.${piece}` };
}

// a u64 written the one way the boxes write it: digits, no leading zero,
// at most 2^64 - 1; anything else is not a number here
const U64_MAX = (1n << 64n) - 1n;
export function canonU64(value) {
  const s = String(value);
  if (!/^(0|[1-9]\d{0,19})$/.test(s)) return null;
  const n = BigInt(s);
  return n <= U64_MAX ? n : null;
}

// The fleet's boxes as the admin names them: each name with the box's TPM key
// (boxes/<name>.key). A box's network key counts only once that TPM key has
// signed it (bind), and the place is the network key's, as the boxes count it.
const tpmKeys = (env) => JSON.parse(env.BOXES ?? '{}');
export function placeId(keyHex) {
  const h = blake3(encoder.encode(`commonty box ${keyHex}`));
  return String(new DataView(h.buffer, h.byteOffset, 8).getBigUint64(0, true));
}
// A box with several data disks is a place a disk: disk 0 the box's own id,
// disk d that plus d steps (storage/core/src/disks.rs, disk_place), at most
// MAX_DISKS of them
export const MAX_DISKS = 16;
const DISK_STEP = 0x9E3779B97F4A7C15n;
export function diskPlace(place, disk) {
  return String((BigInt(place) + BigInt(disk) * DISK_STEP) & U64_MAX);
}
// each disk place of the known boxes, to the box's key and the disk
export function diskPlaces(known) {
  // every box's own place first: no disk of another box ever stands for it,
  // and of two that would be one place, the first named keeps it
  const out = new Map();
  for (const [key, b] of Object.entries(known)) out.set(diskPlace(b.place, 0), { key, disk: 0 });
  for (const [key, b] of Object.entries(known)) {
    for (let d = 1; d < MAX_DISKS; d += 1) {
      const id = diskPlace(b.place, d);
      if (!out.has(id)) out.set(id, { key, disk: d });
    }
  }
  return out;
}
export const bindingMessage = (name, keyHex, at) => `commonty storage key v2\0${name}\0${keyHex}\0${at}`;

// the bound boxes, as the Worker's front sees them: asked of the fleet's
// object, kept a little while, asked again at once for a key not in it
const caches = new WeakMap();
async function fleetBoxes(env, key) {
  const t = Date.now();
  const cached = caches.get(env) ?? { at: 0, boxes: {} };
  const stale = t - cached.at > 30_000 || (key && !Object.hasOwn(cached.boxes, key) && t - cached.at > 2_000);
  if (!stale) return cached.boxes;
  const answer = await env.STORAGE.get(env.STORAGE.idFromName('fleet')).fetch('https://storage/internal/bound', { method: 'POST' });
  const fresh = { at: t, boxes: await answer.json() };
  caches.set(env, fresh);
  return fresh.boxes;
}

// the owner's root and its account's devices, for the relay
const signerCaches = new WeakMap();
async function fleetSigners(env, key) {
  const t = Date.now();
  const cached = signerCaches.get(env) ?? { at: 0, keys: new Set() };
  const stale = t - cached.at > 30_000 || (key && !cached.keys.has(key) && t - cached.at > 2_000);
  if (!stale) return cached.keys;
  const answer = await env.STORAGE.get(env.STORAGE.idFromName('fleet')).fetch('https://storage/internal/signers', { method: 'POST' });
  const fresh = { at: t, keys: new Set(await answer.json()) };
  signerCaches.set(env, fresh);
  return fresh.keys;
}

// the users Worker's table of removed members' storage keys, checked
// against its names key: their hex keys, or an error
export async function usersRemoved(env) {
  const at = 'https://users/v1/removed';
  const answer = env.USERS ? await env.USERS.fetch(new Request(at))
    : await fetch(`${String(env.USERS_URL).replace(/\/+$/, '')}/v1/removed`);
  if (answer.status !== 200) throw new Error(`the users service answered ${answer.status}`);
  const { table, signature } = await answer.json();
  if (typeof table !== 'string' || typeof signature !== 'string' || !/^[0-9a-f]{128}$/.test(signature)) {
    throw new Error('not a signed table');
  }
  if (!(await verify(unhex(env.NAMES_KEY), encoder.encode(REMOVED_CONTEXT + table), unhex(signature)))) {
    throw new Error('not signed by the names key');
  }
  const t = JSON.parse(table);
  if (!Array.isArray(t.removed) || !t.removed.every((r) => typeof r === 'string' && HEX64.test(r))) {
    throw new Error('not a table of keys');
  }
  return t.removed;
}

// Each account's root in force by storage name, as the users Worker signs it
// with the names key (accounts worker removed.rs, roots_table)
export async function usersRoots(env) {
  const at = 'https://users/v1/roots';
  const answer = env.USERS ? await env.USERS.fetch(new Request(at))
    : await fetch(`${String(env.USERS_URL).replace(/\/+$/, '')}/v1/roots`);
  if (answer.status !== 200) throw new Error(`the users service answered ${answer.status}`);
  const { table, signature } = await answer.json();
  if (typeof table !== 'string' || typeof signature !== 'string' || !/^[0-9a-f]{128}$/.test(signature)) {
    throw new Error('not a signed table');
  }
  if (!(await verify(unhex(env.NAMES_KEY), encoder.encode(ROOTS_CONTEXT + table), unhex(signature)))) {
    throw new Error('not signed by the names key');
  }
  const t = JSON.parse(table);
  if (typeof t.roots !== 'object' || t.roots === null || !Number.isInteger(t.count)
    || !Object.entries(t.roots).every(([k, v]) => HEX64.test(k) && typeof v === 'string' && HEX64.test(v))) {
    throw new Error('not a table of roots');
  }
  return { roots: t.roots, count: t.count };
}

// Each account's ban state by storage name, as the users Worker signs it with
// the names key (accounts worker removed.rs, policies_table): read like the
// roots table and checked here, not asked for each request
export async function usersPolicy(env, floor = 0) {
  const answer = env.USERS ? await env.USERS.fetch(new Request('https://users/v1/policies'))
    : await fetch(`${String(env.USERS_URL).replace(/\/+$/, '')}/v1/policies`);
  if (answer.status !== 200) throw new Error('storage policy unavailable');
  const { table, signature } = await answer.json();
  if (typeof table !== 'string' || table.length > 4_000_000 || !/^[0-9a-f]{128}$/.test(signature ?? '')
    || !(await verify(unhex(env.NAMES_KEY), encoder.encode(POLICY_CONTEXT + table), unhex(signature)))) throw new Error('invalid storage policy signature');
  const t = JSON.parse(table);
  if (!Number.isSafeInteger(t.count) || t.count < floor || !Number.isSafeInteger(t.issued) || t.issued > now() + 120
    || typeof t.policies !== 'object' || t.policies === null || Array.isArray(t.policies)) throw new Error('stale or malformed storage policy');
  for (const [owner, p] of Object.entries(t.policies)) {
    if (!HEX64.test(owner) || !['active', 'export', 'purged', 'legacy-removed'].includes(p.state)
      || ![p.revision, p.since, p.deadline].every((n) => Number.isSafeInteger(n) && n >= 0)
      || (['export', 'purged'].includes(p.state) && (p.revision === 0 || p.deadline < p.since))) throw new Error('invalid account policy');
  }
  return t;
}

export function policyAllows(policy, purpose, time) {
  if (!policy) return false;
  if (policy.state === 'active') return true;
  if (policy.state === 'legacy-removed') return false;
  if (purpose === 'credentials') return true;
  return policy.state === 'export' && ['read', 'repair'].includes(purpose) && time < policy.deadline;
}

async function mail(env, subject, lines) {
  await env.MAIL.send({ from: env.FROM, to: env.TO, subject: `Commonty: ${subject}`, text: `${lines.join('\n')}\n` });
}

// One box's end of the relay: its socket, and the requests waiting for answers.
export class Mailbox {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
    this.waiting = new Map();
    this.next = 1;
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/connect') {
      const pair = new WebSocketPair();
      if (!(await this.accept(pair[1], Number(request.headers.get('x-commonty-at'))))) {
        return text(403, 'that connection was already made');
      }
      return new Response(null, { status: 101, webSocket: pair[0] });
    }
    if (path === '/send') {
      // a frame from outside (the Worker's relay path marks it; this
      // service's own spot checks are paced by their alarm): the box's relay
      // budget first, before the frame is read or sent on
      const counted = request.headers.get(RELAYED_HEADER);
      if (counted) {
        const from = request.headers.get(RELAY_FROM_HEADER) ?? '';
        const reserved = request.headers.get(RELAY_CLASS_HEADER) === 'reserved';
        const [wait, whose] = counted === 'old' ? await this.oldBudget(now(), from) : await this.budget(now(), counted === 'quiet', from, reserved);
        if (wait > 0) {
          const r = budgetRefusal(wait, whose === 'box' ? 'that box\'s relay budget is spent' : 'your share of that box\'s relay budget is spent');
          r.headers.set(SPENT_HEADER, whose);
          return r;
        }
      }
      return this.send(new Uint8Array(await request.arrayBuffer()));
    }
    if (path === '/connected') return text(this.ctx.getWebSockets().length ? 200 : 502);
    // a feed signal sealed to the device on this socket: sent, no answer
    if (path === '/notify') {
      const [socket] = this.ctx.getWebSockets();
      if (!socket) return text(502, 'not connected');
      try {
        socket.send(new Uint8Array(await request.arrayBuffer()));
      } catch {
        return text(502, 'gone');
      }
      return text(200);
    }
    return text(404);
  }

  // The box's relay budget (RELAY_BOX, or RELAY_QUIET_BOX while the fleet is
  // quiet): counted in memory, the day's count written every
  // RELAY_SAVE_EVERY requests and read back once a wake, so a flood is
  // counted exactly and costs a row written per RELAY_SAVE_EVERY frames.
  // No one sender may starve the rest: each sender has at most
  // RELAY_SHARE of the box's day and minute, and RELAY_RESERVED of the day
  // is kept for the fleet's boxes (repair), this service and the fleet
  // owner's devices, which other members' devices cannot spend.
  // [seconds to wait, 'box' or 'sender'], or [0, ''] for a frame let through.
  // Seconds to wait, or 0 for a request let through.
  async budget(t, quiet, from = '', reserved = false) {
    const fresh = (d) => ({ d, normal: { n: 0, open: 0, by: {} }, quiet: { n: 0, open: 0, by: {} } });
    this.relay ??= (await this.ctx.storage.get('relay')) ?? fresh(0);
    if (!this.relay.normal) this.relay = fresh(0);
    this.minute ??= { m: 0, n: 0, open: 0, by: {} };
    const d = Math.floor(t / 86400);
    const m = Math.floor(t / 60);
    if (this.relay.d !== d) this.relay = fresh(d);
    if (this.minute.m !== m) this.minute = { m, n: 0, open: 0, by: {} };
    const caps = scaled(this.env, quiet ? RELAY_QUIET_BOX : RELAY_BOX);
    const day = quiet ? this.relay.quiet : this.relay.normal;
    const toMidnight = (d + 1) * 86400 - t;
    const toMinute = (m + 1) * 60 - t;
    if (day.n >= caps.day) return [toMidnight, 'box'];
    if (this.minute.n >= caps.minute) return [toMinute, 'box'];
    // each sender's share; senders past MOST_SHARES share one count
    const who = from && (Object.hasOwn(day.by, from) || Object.keys(day.by).length < MOST_SHARES) ? from : 'others';
    if ((day.by[who] ?? 0) >= Math.max(1, Math.floor(caps.day * RELAY_SHARE))) return [toMidnight, 'sender'];
    if ((this.minute.by[who] ?? 0) >= Math.max(1, Math.ceil(caps.minute * RELAY_SHARE))) return [toMinute, 'sender'];
    // members' devices other than the owner's: never into the reserve, the
    // day's nor the minute's, so 'box' (everyone held back) only ever comes
    // once reserved senders spent their part too
    if (!reserved && day.open >= caps.day - Math.floor(caps.day * RELAY_RESERVED)) return [toMidnight, 'sender'];
    if (!reserved && this.minute.open >= caps.minute - Math.floor(caps.minute * RELAY_RESERVED)) return [toMinute, 'sender'];
    this.minute.n += 1;
    if (!reserved) this.minute.open += 1;
    this.minute.by[who] = (this.minute.by[who] ?? 0) + 1;
    day.n += 1;
    day.by[who] = (day.by[who] ?? 0) + 1;
    if (!reserved) day.open += 1;
    if ((this.relay.normal.n + this.relay.quiet.n) % RELAY_SAVE_EVERY === 0) await this.ctx.storage.put('relay', this.relay);
    return [0, ''];
  }

  // the frames of a box of 0.46 (RELAY_OLD), counted beside the budget above:
  // they spend none of it, and it holds none of them back
  async oldBudget(t, from) {
    const d = Math.floor(t / 86400);
    const m = Math.floor(t / 60);
    this.old ??= (await this.ctx.storage.get('relay-old')) ?? { d, by: {} };
    if (this.old.d !== d) this.old = { d, by: {} };
    if (this.oldMinute?.m !== m) this.oldMinute = { m, by: {} };
    const caps = scaled(this.env, RELAY_OLD);
    if ((this.old.by[from] ?? 0) >= caps.day) return [(d + 1) * 86400 - t, 'sender'];
    if ((this.oldMinute.by[from] ?? 0) >= caps.minute) return [(m + 1) * 60 - t, 'sender'];
    this.old.by[from] = (this.old.by[from] ?? 0) + 1;
    this.oldMinute.by[from] = (this.oldMinute.by[from] ?? 0) + 1;
    if (this.old.by[from] % RELAY_SAVE_EVERY === 0) await this.ctx.storage.put('relay-old', this.old);
    return [0, ''];
  }

  // A box has one socket: a new one replaces the old. Each signed connect
  // is good once: its time must be newer than the last one taken (one write
  // per connection), so a copied URL opens nothing.
  async accept(socket, at) {
    const last = (await this.ctx.storage.get('connected')) ?? 0;
    if (!Number.isSafeInteger(at) || at <= last) {
      try {
        socket.close(1008, 'used');
      } catch {
        // never opened
      }
      return false;
    }
    await this.ctx.storage.put('connected', at);
    for (const old of this.ctx.getWebSockets()) {
      try {
        old.close(1000, 'replaced');
      } catch {
        // already gone
      }
    }
    this.ctx.acceptWebSocket(socket);
    return true;
  }

  async send(frame) {
    const [socket] = this.ctx.getWebSockets();
    if (!socket) return text(502, 'that box is not connected');
    const id = this.next;
    this.next = (this.next % 0xffffffff) + 1;
    const head = new Uint8Array(4);
    new DataView(head.buffer).setUint32(0, id, true);
    const answer = new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.waiting.delete(id);
        resolve(null);
      }, WAIT);
      this.waiting.set(id, (bytes) => {
        clearTimeout(timer);
        resolve(bytes);
      });
    });
    try {
      socket.send(join(head, frame));
    } catch {
      this.waiting.delete(id);
      return text(502, 'that box went away');
    }
    const bytes = await answer;
    return bytes ? new Response(bytes) : text(504, 'that box did not answer');
  }

  webSocketMessage(socket, message) {
    if (typeof message === 'string') return;
    const bytes = new Uint8Array(message);
    if (bytes.length < 4) return;
    const id = new DataView(bytes.buffer, bytes.byteOffset, 4).getUint32(0, true);
    const done = this.waiting.get(id);
    if (!done) return;
    this.waiting.delete(id);
    done(bytes.slice(4));
  }

  webSocketClose(socket, code) {
    try {
      socket.close(code, 'closing');
    } catch {
      // already closed
    }
  }
}

// Leases, receipts, spot checks and what boxes report: one object for the fleet.
// Storage: lease:<owner>:<name> {holder, until, gen, target, claimed, grants, owner}; box:<key> {pass, fail,
// failing, report, behindSince, alerted, at}.
export class Storage {
  constructor(ctx, env) {
    this.storage = ctx.storage;
    this.env = env;
    // new "this box is mine" slots today, by keyed address: in memory only,
    // never written, and gone when the object is evicted
    this.mineRates = new Map();
  }

  async fetch(request) {
    // the first request starts the spot checks
    if ((await this.storage.getAlarm()) === null) {
      await this.storage.setAlarm(Date.now() + Number(this.env.CHECK_EVERY ?? CHECK_EVERY) * 1000);
    }
    await this.learnRemoved();
    const url = new URL(request.url);
    if (url.pathname === '/internal/bound') return json(await this.boxes());
    if (url.pathname === '/internal/signers') return json([...(await this.allSigners())]);
    if (url.pathname === '/internal/owner-signers') return json([...(await this.signers())]);
    if (url.pathname === '/internal/seen') return this.seen(await request.json());
    if (url.pathname === '/internal/policy') return json({ allowed: await this.relayPolicy(await request.json()) });
    const path = url.pathname.replace(/^\/storage\//, '');
    // an account comes as its bytes (the front unhexed it): never a JSON copy
    if (path === 'account' && request.headers.get('content-type') === 'application/octet-stream') {
      return this.takeAccount(new Uint8Array(await request.arrayBuffer()));
    }
    let body;
    try {
      body = await request.json();
    } catch {
      return text(400, 'not json');
    }
    if (path === 'bind') return this.bind(body, request.headers.get('x-commonty-ip'));
    // "this box is mine" (storage/store/src/mine.rs): anyone reads the sealed
    // records, only a slot's own key writes one, and no request names an owner
    if (path === 'mine-list') return json(await this.mineList());
    // the fleet's boxes, each signed with this service's key: what a new
    // member's device starts from (docs/design/storage.md, Placement)
    if (path === 'boxes') return json(await this.boxList());
    if (path === 'mine-put') return this.minePut(body, request.headers.get('x-commonty-from') ?? 'unknown');
    // the owner's account proves itself: anyone may bring a newer one
    if (path === 'account') {
      try {
        return this.takeAccount(unhex(String(body.account ?? '')));
      } catch {
        return text(400, 'not an account');
      }
    }
    const [msg, key, refused] = await this.signed(body);
    if (refused) return refused;
    if (msg.op !== path) return text(400, 'signed for another action');
    const known = await this.boxes();
    // where boxes are: for the fleet's boxes and owners' devices alike
    // the fleet's boxes and its owner's devices see all of it; other owners'
    // devices only what their own placement needs (where())
    if (path === 'where') {
      if (Object.hasOwn(known, key) || (await this.signers()).has(key)) return json(await this.where(true));
      if ((await this.allSigners()).has(key)) return json(await this.where(false));
    }
    if (['claim', 'commit', 'report'].includes(path)) {
      if (!Object.hasOwn(known, key)) return text(403, 'not a box this service knows');
      if (path === 'claim') return this.claim(key, msg);
      if (path === 'commit') return this.commit(key, msg);
      return this.report(key, msg);
    }
    if (!(await this.allSigners()).has(key)) return text(403, 'only an owner may ask that');
    // the newest account taken for each owner the caller signs for: a device
    // set up from the recovery key, reaching boxes only through the relay,
    // adds itself to this one, not to an older one a box in another home holds
    if (path === 'account-now') return json(await this.accountsFor(key));
    if (path === 'status') return json(await this.status(key));
    if (path === 'home') return this.nameHome(key, msg);
    if (path === 'mine-clear') return this.mineClear(key, msg);
    // fleet-wide spot checks: the fleet's owner's alone, as clearing slots
    // and naming homes are; a member asks only about their own storage
    if (path === 'check') {
      if (!(await this.signers()).has(key)) return text(403, 'only the fleet\'s owner starts checks');
      const count = msg.count ?? CHECKS;
      if (!Number.isSafeInteger(count) || count < 1 || count > 50) return text(400, 'count: 1 to 50');
      return json(await this.checkRound(count));
    }
    return text(404, 'no such action');
  }

  // `allowed`: whether this key, for this message, may write a replay row
  async signed({ key, message, sig }, allowed = async (k) => (await this.allSigners()).has(k) || (await this.knows(k))) {
    if (typeof key !== 'string' || !HEX64.test(key) || typeof message !== 'string' || typeof sig !== 'string') {
      return [null, null, text(400, 'not a signed message')];
    }
    let good = false;
    try {
      good = await verify(unhex(key), encoder.encode(`commonty storage worker v1\n${message}`), unhex(sig));
    } catch {
      good = false;
    }
    if (!good) return [null, null, text(403, 'not signed by that key')];
    const msg = JSON.parse(message);
    if (!fresh(msg.at) || typeof msg.nonce !== 'string' || msg.nonce.length > 64) return [null, null, text(403, 'stale')];
    // only the owner and the fleet's boxes get a row: a stranger writes nothing
    if (!(await allowed(key, msg))) return [null, null, text(403, 'not a key this service knows')];
    // Each key's messages only move forward, and survive the object being
    // evicted: kept is the newest second taken and the nonces taken in it.
    // One row per key, written with each message the key sends.
    const hw = (await this.storage.get(`hw:${key}`)) ?? { at: 0, nonces: [] };
    if (msg.at < hw.at || (msg.at === hw.at && (hw.nonces.includes(msg.nonce) || hw.nonces.length >= 64))) {
      return [null, null, text(403, 'repeated or older than the last')];
    }
    const next = msg.at === hw.at ? { at: hw.at, nonces: [...hw.nonces, msg.nonce] } : { at: msg.at, nonces: [msg.nonce] };
    await this.storage.put(`hw:${key}`, next);
    return [msg, key, null];
  }

  // boxes keep each owner's blobs under its own prefix (storage/store/src/boxes.rs)
  space(owner = this.env.OWNER) {
    return `o/${owner}/`;
  }

  async policyTable() {
    // The original standalone, statically named storage installation has no
    // accounts authority. Joined fleets configure both bindings and refuse
    // an unavailable/malformed policy; there is no stale-positive fallback.
    if (!this.env.USERS && !this.env.USERS_URL && !this.env.NAMES_KEY) return null;
    if (!HEX64.test(this.env.NAMES_KEY ?? '') || (!this.env.USERS && !this.env.USERS_URL)) throw new Error('storage policy authority is incomplete');
    // the signed table, read again at most every POLICY_EVERY seconds; with
    // the users Worker out of reach, the last one taken (never an older one)
    const t = now();
    if (this.policyTaken !== undefined && t < this.policyAt + Number(this.env.POLICY_EVERY ?? POLICY_EVERY)) return this.policyTaken;
    const floor = (await this.storage.get('policy-count')) ?? 0;
    try {
      const table = await usersPolicy(this.env, floor);
      await this.storage.put('policy-count', table.count);
      await this.storage.put('policy-table', table);
      this.policyTaken = table;
    } catch (e) {
      const kept = (await this.storage.get('policy-table')) ?? null;
      // a kept table from before issue times, or a bad one, is not used
      this.policyTaken = kept !== null && Number.isSafeInteger(kept.issued) ? kept : null;
      if (this.policyTaken === null) throw e;
    }
    this.policyAt = t;
    return this.policyTaken;
  }
  async policy(owner, purpose) {
    try {
      const table = await this.policyTable();
      if (table === null) return [this.env.OWNER, ...String(this.env.OWNERS ?? '').split(/\s+/)].includes(owner);
      // a table too old to know of a recent ban allows reading only, and
      // not for long: nothing is uploaded on an old word
      // a table without its issue time counts as old
      const limit = purpose === 'read' ? POLICY_STALE_READ : POLICY_FRESH;
      if (!Number.isSafeInteger(table.issued) || !(now() - table.issued <= limit)) return false;
      return policyAllows(table.policies[owner], purpose, now());
    } catch { return false; }
  }
  async relayPolicy({ from, op, name }) {
    const scope = relayScope(op, name);
    // Shared namespaces verify way/ACL and the fresh account policy at their
    // content-head authority and box edge, rather than guessing a person
    // from an organisation/access-record identifier here.
    if (!scope) return true;
    const { owner, credential } = scope;
    // These exact paths carry only the independently checked account chain;
    // every export/purge policy preserves safe credential maintenance. Do
    // not turn policy-service downtime into permission to upload other data.
    if (credential) return true;
    const reads = [OP.get, OP.range, OP.exists, OP.list, OP.spot].includes(op);
    const peer = Object.hasOwn(await this.boxes(), from);
    const purpose = credential ? 'credentials' : reads ? 'read' : op === OP.put && peer ? 'repair' : 'write';
    return this.policy(owner, purpose);
  }

  // The owners whose boxes this service relays for: OWNER, whose files it
  // checks and who may ask for status, any in OWNERS (space-separated), and
  // every current member of the users Worker's signed roots table (an
  // account with a root in force); never one an admin removed. `want`: an
  // owner asked about, read the table again for when it is not in it and
  // the table is ROOTS_RETRY seconds old (a member who just signed up)
  async owners(want) {
    const listed = [this.env.OWNER, ...String(this.env.OWNERS ?? '').split(/\s+/)];
    const all = [...listed, ...(await this.members(want))];
    return [...new Set(all.filter((o) => HEX64.test(o) && !this.gone?.has(o)))];
  }

  // the storage names of the accounts the roots table holds with a root in
  // force (a removed account's is all zeros), read again when older than
  // ROOTS_EVERY; with the users Worker unreadable, the table last taken, or
  // after a restart the roots held as stored
  async members(want) {
    const usable = HEX64.test(this.env.NAMES_KEY ?? '') && (this.env.USERS || this.env.USERS_URL);
    if (!usable) return [];
    const t = now();
    const failed = this.rootsFailed !== undefined && t < this.rootsFailed + ROOTS_RETRY;
    const known = this.rootsTable !== undefined && t < this.rootsAt + Number(this.env.ROOTS_EVERY ?? ROOTS_EVERY);
    const asked = want !== undefined && this.rootsTable !== undefined && this.rootsTable[want] === undefined
      && t >= this.rootsAt + ROOTS_RETRY;
    this.membersSince ??= t;
    if (!failed && (!known || asked)) await this.readRoots(t);
    await this.loadRoots();
    // after a start with the users Worker unreadable, the roots held stand
    // for the members they named for MEMBERS_PROVISIONAL only, never a new one
    if (this.rootsTable === undefined && t >= this.membersSince + MEMBERS_PROVISIONAL) return [];
    const table = this.rootsTable ?? Object.fromEntries(this.rootsHeld);
    // A negative fact may have persisted before the held row was replaced.
    // Neither cached membership nor a provisional/stale row can undo it.
    return Object.entries(table).filter(([s, r]) => r !== NO_ROOT && !this.rootsGone.has(`${s}:${r}`)).map(([s]) => s);
  }

  // The removed members' keys, kept in `removed` ({at, roots: {key: {at,
  // dropped}}}) and asked of the users Worker again at most every
  // REMOVED_EVERY seconds; a table that does not come or does not check out
  // changes nothing. Keys of owners this service never served are kept too:
  // OWNERS may name them later.
  async learnRemoved() {
    if (!this.gone) {
      const row = (await this.storage.get('removed')) ?? { at: 0, roots: {} };
      this.gone = new Set(Object.keys(row.roots));
      this.removedAt = row.at;
    }
    const usable = HEX64.test(this.env.NAMES_KEY ?? '') && (this.env.USERS || this.env.USERS_URL);
    if (!usable || now() - this.removedAt < Number(this.env.REMOVED_EVERY ?? REMOVED_EVERY)) return;
    this.removedAt = now();
    let roots;
    try {
      roots = await usersRemoved(this.env);
    } catch (error) {
      console.error(`removed members: ${error.message}`);
      return;
    }
    const row = (await this.storage.get('removed')) ?? { at: 0, roots: {} };
    row.at = this.removedAt;
    for (const r of roots) row.roots[r] ??= { at: now(), dropped: false };
    await this.storage.put('removed', row);
    this.gone = new Set(Object.keys(row.roots));
  }

  // what is kept here for a removed member, once its grace has passed: its
  // account and its devices' replay rows, its leases and keep revisions
  async dropRemoved() {
    let table;
    try { table = await this.policyTable(); } catch { return; }
    if (!table) return;
    for (const [o, policy] of Object.entries(table.policies)) {
      // Only a terminal ordered decision authorizes deletion. An old export
      // deadline, even after it passes, cannot race an accepted extension.
      if (policy.state !== 'purged') continue;
      const done = (await this.storage.get(`purged:${o}`)) ?? 0;
      if (done >= policy.revision) continue;
      const stored = await this.storage.get(this.accountRow(o));
      for (const d of [...(stored?.devices ?? []), stored?.root ?? o]) await this.storage.delete(`hw:${d}`);
      await this.dropAccount(o);
      for (const prefix of [`lease:${o}:`, `keeprev:${o}:`]) {
        for (const [k] of await this.storage.list({ prefix })) await this.storage.delete(k);
      }
      await this.storage.put(`purged:${o}`, policy.revision);
    }
  }

  // who signs for an owner (OWNER by default): its root in force, and the
  // devices of the newest account taken for it; a revoked device, and a root
  // handed over from, are refused once the link is taken
  async signers(owner = this.env.OWNER) {
    if (this.gone?.has(owner)) return new Set();
    const stored = await this.storage.get(this.accountRow(owner));
    const root = stored?.root ?? owner;
    // a root the users log has moved on from signs nothing here, even before
    // the hand-over reaches this Worker (an unreadable log changes nothing)
    const out = new Set((await this.rootRefused(owner, root)) ? [] : [root]);
    if (stored) for (const d of stored.devices) out.add(d);
    return out;
  }

  async accountsFor(key) {
    const accounts = {};
    for (const o of await this.owners()) {
      if (!(await this.signers(o)).has(key)) continue;
      const stored = await this.getAccount(o);
      accounts[o] = stored ? hex(stored.bytes) : null;
    }
    return { accounts };
  }

  // every served owner's signers: who may send through the relay
  async allSigners() {
    const out = new Set();
    for (const o of await this.owners()) for (const k of await this.signers(o)) out.add(k);
    return out;
  }

  // a newer account, kept only when it is the owner's and extends the one here
  async takeAccount(bytes) {
    let acc;
    try {
      acc = decodeAccount(bytes);
    } catch {
      return text(400, 'not an account');
    }
    const hash = hex(blake3(bytes));
    const owner = hex(acc.owner);
    if (!(await this.owners(owner)).includes(owner)) return text(403, 'not an owner this service serves');
    // the links held here, byte for byte, were checked when taken: only what
    // follows them is checked again (a revoke costs one link, not the chain)
    const stored = await this.getAccount(owner);
    const heldAcc = stored ? this.decodedHeld(owner, stored) : null;
    let trusted = 0;
    if (heldAcc && (heldAcc.start ?? 0) === (acc.start ?? 0) && hex(heldAcc.before ?? new Uint8Array(32)) === hex(acc.before ?? new Uint8Array(32))) {
      const old = heldAcc;
      while (trusted < old.links.length && trusted < acc.links.length
        && hex(old.links[trusted].raw) === hex(acc.links[trusted].raw)) trusted += 1;
    }
    const checked = await accountCheck(acc, owner, trusted);
    if (!checked) return text(403, 'not the owner\'s account');
    // only at the root the users log holds for this account; the log
    // unreadable, an extension at the root already held (a revoke) is taken
    // unless the log is known to have moved on from it
    const at = await this.rootAt(owner, checked.root);
    // (the log unreadable: only an extension at the root held that adds no one)
    const sameRoot = stored !== undefined && (stored.root ?? owner) === checked.root
      && extendsKeeping(acc, heldAcc) && !(await this.rootRefused(owner, checked.root));
    if (at === false || (at === null && !sameRoot)) {
      return text(at === null ? 503 : 409, at === null ? 'the users service cannot be read: try again' : 'not the root the users log holds');
    }
    if (stored) {
      const base = baseOf(acc);
      const logRoot = base && (await this.rootAt(owner, checked.root)) === true ? checked.root
        : base && (await this.rootAt(owner, base.root)) === true ? base.root : null;
      if (!replacesAccount(acc, heldAcc, logRoot)) return text(409, 'not newer than the account here');
      // the same chain: nothing to keep (a different one of the same length,
      // the race's, is kept below)
      if (hash === stored.hash) return json({ ok: true });
    }
    // other requests ran while the roots were read: what was checked against
    // must still be what is held, as the box checks under its lock (one
    // check-and-write at a time)
    const write = async () => {
      const again = await this.storage.get(this.accountRow(owner));
      const mark = (r) => (r ? r.gen ?? r.bytes : null);
      if (mark(again) !== (stored?.mark ?? null)) {
        return text(409, 'the account here changed meanwhile: try again');
      }
      await this.putAccount(owner, { bytes, hash, devices: checked.devices, root: checked.root }, again);
      return json({ ok: true });
    };
    const turn = (this.accountWrites ?? Promise.resolve()).then(write, write);
    this.accountWrites = turn.catch(() => {});
    return turn;
  }

  // An owner's account: a small row (its devices, root, and which parts hold
  // its chain, in hex) and the parts, each well under a stored value's limit;
  // a row of the first shape holds the chain itself. A new chain's parts are
  // written first, under a new number, then the row: readers see one or the
  // other, never a mix
  accountRow(owner) {
    return owner === this.env.OWNER ? 'account' : `account:${owner}`;
  }

  // (the chain's bytes, a Uint8Array, and their blake3 in `hash`)
  async getAccount(owner) {
    const row = await this.storage.get(this.accountRow(owner));
    if (!row) return undefined;
    if (row.parts === undefined) {
      const bytes = unhex(row.bytes);
      return { bytes, hash: hex(blake3(bytes)), devices: row.devices, root: row.root, mark: row.bytes };
    }
    const parts = [];
    let n = 0;
    for (let i = 0; i < row.parts; i += 1) {
      const p = (await this.storage.get(`${this.accountRow(owner)}#${row.gen}:${i}`)) ?? new Uint8Array(0);
      parts.push(p);
      n += p.length;
    }
    const bytes = new Uint8Array(n);
    let at = 0;
    for (const p of parts) {
      bytes.set(p, at);
      at += p.length;
    }
    return { bytes, hash: row.hash, devices: row.devices, root: row.root, gen: row.gen, parts: row.parts, mark: row.gen };
  }

  async putAccount(owner, value, before) {
    const name = this.accountRow(owner);
    const gen = (before?.gen ?? 0) + 1;
    let parts = 0;
    for (let at = 0; at < value.bytes.length; at += ACCOUNT_PART) {
      await this.storage.put(`${name}#${gen}:${parts}`, value.bytes.slice(at, at + ACCOUNT_PART));
      parts += 1;
    }
    await this.storage.put(name, { devices: value.devices, root: value.root, hash: value.hash, gen, parts });
    for (let i = 0; i < (before?.parts ?? 0); i += 1) await this.storage.delete(`${name}#${before.gen}:${i}`);
  }

  async dropAccount(owner) {
    const row = await this.storage.get(this.accountRow(owner));
    for (let i = 0; i < (row?.parts ?? 0); i += 1) await this.storage.delete(`${this.accountRow(owner)}#${row.gen}:${i}`);
    await this.storage.delete(this.accountRow(owner));
  }

  // the chain held for `owner`, decoded once and kept while it is the one held
  decodedHeld(owner, stored) {
    this.heldDecoded ??= new Map();
    const kept = this.heldDecoded.get(owner);
    if (kept && kept.hash === stored.hash) return kept.acc;
    const acc = decodeAccount(stored.bytes);
    this.heldDecoded.set(owner, { hash: stored.hash, acc });
    return acc;
  }

  // whether `root` is the users log's root for `owner`: true, false, or null
  // when the log cannot be read (storage/net/src/removed.rs, RootGate). An
  // owner the table does not name, or a service with no names key or users
  // Worker, takes its first root only: no hand-over without an anchor.
  async rootAt(owner, root) {
    const usable = HEX64.test(this.env.NAMES_KEY ?? '') && (this.env.USERS || this.env.USERS_URL);
    if (!usable) return root === owner;
    const t = now();
    const says = (table) => (this.rootsGone?.has(`${owner}:${root}`) ? false
      : table[owner] === undefined ? root === owner : table[owner] === root);
    if (this.rootsFailed !== undefined && t < this.rootsFailed + ROOTS_RETRY) return null;
    if (this.rootsTable) {
      const yes = says(this.rootsTable);
      if (t < this.rootsAt + (yes ? Number(this.env.ROOTS_EVERY ?? ROOTS_EVERY) : ROOTS_RETRY)) return yes;
    }
    if (!(await this.readRoots(t))) return null;
    return says(this.rootsTable);
  }

  // The users Worker's roots table read and taken (one read at a time:
  // concurrent callers wait for the same answer); false when it cannot be
  // read or is older than one taken
  async readRoots(t) {
    // Share the entire read and persistence operation, not just the HTTP
    // request: an older writer must not overwrite a newer table's rows.
    this.rootsReading ??= this.readRootsOnce(t).finally(() => { this.rootsReading = undefined; });
    return this.rootsReading;
  }

  async readRootsOnce(t) {
    try {
      const { roots, count } = await usersRoots(this.env);
      // never an older table than one taken: the log only grows
      this.rootsCount ??= (await this.storage.get('roots-count')) ?? 0;
      if (count < this.rootsCount) throw new Error('an older roots table');
      await this.loadRoots();
      // (and again after waiting: a newer table may have been taken meanwhile)
      if (count < (this.rootsCount ?? 0)) throw new Error('an older roots table');
      // a root a table held and a later one moved on from is gone for good
      await this.loadRoots();
      // kept in storage, one row each: a restart forgets no root the log moved on from
      for (const [s, r] of this.rootsHeld) {
        if (roots[s] !== undefined && roots[s] !== r && !this.rootsGone.has(`${s}:${r}`)) {
          this.rootsGone.add(`${s}:${r}`);
          await this.storage.put(`roots-gone:${s}:${r}`, 1);
        }
      }
      for (const [s, r] of Object.entries(roots)) {
        if (this.rootsHeld.get(s) === r) continue;
        this.rootsHeld.set(s, r);
        await this.storage.put(`roots-held:${s}`, r);
      }
      // a name the table no longer lists is held for nobody
      for (const s of [...this.rootsHeld.keys()]) {
        if (roots[s] !== undefined) continue;
        this.rootsHeld.delete(s);
        await this.storage.delete(`roots-held:${s}`);
      }
      // (and once more: a newer table may have been taken while rows were written)
      if (count < (this.rootsCount ?? 0)) throw new Error('an older roots table');
      this.rootsTable = roots;
      this.rootsCount = count;
      // kept, so a restart takes no older table either
      await this.storage.put('roots-count', count);
      this.rootsAt = t;
      this.rootsFailed = undefined;
    } catch (error) {
      console.error(`roots: ${error.message}`);
      this.rootsFailed = t;
      return false;
    }
    return true;
  }

  // the roots each account's log held, and those it moved on from, as stored
  // (read once, by one shared promise every caller awaits; rows of the first
  // shape, one value holding them all, are taken in and moved to one row each)
  async loadRoots() {
    if (this.rootsHeld && this.rootsGone) return;
    this.rootsLoading ??= (async () => {
      const held = new Map();
      for (const [k, r] of await this.storage.list({ prefix: 'roots-held:' })) held.set(k.slice('roots-held:'.length), r);
      const gone = new Set();
      for (const [k] of await this.storage.list({ prefix: 'roots-gone:' })) gone.add(k.slice('roots-gone:'.length));
      const oldHeld = await this.storage.get('roots-held');
      const oldGone = await this.storage.get('roots-gone');
      for (const [s, r] of oldHeld ?? []) {
        if (!held.has(s)) {
          held.set(s, r);
          await this.storage.put(`roots-held:${s}`, r);
        }
      }
      for (const g of oldGone ?? []) {
        if (!gone.has(g)) {
          gone.add(g);
          await this.storage.put(`roots-gone:${g}`, 1);
        }
      }
      if (oldHeld !== undefined) await this.storage.delete('roots-held');
      if (oldGone !== undefined) await this.storage.delete('roots-gone');
      this.rootsHeld = held;
      this.rootsGone = gone;
    })().finally(() => { this.rootsLoading = undefined; });
    await this.rootsLoading;
  }

  // whether requests `root` signs for `owner` are refused: the users log has
  // moved on from it (now, or ever: a root never comes back), or, the log
  // unreadable, the last table read says so
  async rootRefused(owner, root) {
    const says = await this.rootAt(owner, root);
    await this.loadRoots();
    if (this.rootsGone.has(`${owner}:${root}`)) return true;
    if (says !== null) return says === false;
    if (this.rootsTable !== undefined && this.rootsTable[owner] !== undefined) return this.rootsTable[owner] !== root;
    // after a restart, the roots held as stored; an owner with none, its
    // first root only (as a box)
    return this.rootsHeld.has(owner) ? this.rootsHeld.get(owner) !== root : root !== owner;
  }

  // Each record is fixed-length and sealed to its owner's devices; a slot is
  // a random id and the public half of a key derived from the owner's
  // generation and that id. Listed in id order, nothing else beside them.
  async mineList() {
    const records = [];
    for (const [k, r] of await this.live()) records.push({ id: k.slice(5), sealed: r.sealed });
    return { records };
  }

  // the slots, those left unwritten too long dropped: one never written
  // again after MINE_NEW (a flood's), any after MINE_IDLE
  async live() {
    const t = now();
    const rows = await this.storage.list({ prefix: 'mine:' });
    for (const [k, r] of rows) {
      // a row from before slots expired counts as written now, once
      if (r.touched === undefined) {
        Object.assign(r, { touched: t, again: true });
        await this.storage.put(k, r);
      }
      const touched = r.touched;
      const keep = r.again ? Number(this.env.MINE_IDLE ?? MINE_IDLE) : Number(this.env.MINE_NEW ?? MINE_NEW);
      if (t - touched > keep) {
        await this.storage.delete(k);
        rows.delete(k);
      }
    }
    return rows;
  }

  // how many slots there may be: room for every box the admin named, and more
  mineMost() {
    return Number(this.env.MINE_MOST ?? MINE_SPARE + 4 * Object.keys(tpmKeys(this.env)).length);
  }

  // A new slot, signed by the key it names, within its address's ration; a
  // slot's record replaced (a new name, a new generation's key, the same
  // bytes again to keep it) or removed (sealed empty), signed by the key the
  // slot holds now. Nothing proves a new slot is a member's: that would need
  // an anonymous credential (accounts' upload tokens), so new slots are
  // rationed per address instead, and the fleet's owner can clear the ones
  // made since a time. With every slot taken, a new one takes the place of
  // the oldest fresh one (not written again a day or more after it was
  // made); a proven slot is never pushed out for a new one. The ration is
  // spent only on a slot taken.
  async minePut(body, from) {
    const shaped = (msg) => msg.op === 'mine-put' && HEX64.test(msg.id ?? '') && HEX64.test(msg.slot ?? '')
      && (msg.sealed === '' || (typeof msg.sealed === 'string' && MINE_SEALED.test(msg.sealed)));
    let fresh = false;
    const allowed = async (key, msg) => {
      if (!shaped(msg)) return false;
      const row = await this.storage.get(`mine:${msg.id}`);
      if (row) return row.slot === key;
      if (msg.sealed === '' || msg.slot !== key) return false;
      fresh = (await this.mineRation(from)).left > 0 && (await this.mineRoom()) !== false;
      return fresh;
    };
    const [msg, , refused] = await this.signed(body, allowed);
    if (refused) return refused;
    if (fresh) {
      // checked again where nothing else runs between: room first, then the ration
      const room = await this.mineRoom();
      const ration = await this.mineRation(from);
      if (room === false || ration.left <= 0) return text(403, 'no room for a new slot');
      if (room !== true) await this.storage.delete(room);
      this.mineRates.set(from, { day: ration.day, n: ration.n + 1 });
    }
    if (msg.sealed === '') {
      await this.storage.delete(`mine:${msg.id}`);
    } else {
      const old = await this.storage.get(`mine:${msg.id}`);
      await this.storage.put(`mine:${msg.id}`, { slot: msg.slot, sealed: msg.sealed, made: old?.made ?? now(), touched: now(), again: this.writtenAgain(old) });
    }
    return json({ ok: true });
  }

  // room for a new slot: true, the fresh slot it would replace, or false
  async mineRoom() {
    const rows = await this.live();
    if (rows.size < this.mineMost()) return true;
    let oldest = null;
    for (const [k, r] of rows) {
      if (r.again) continue;
      if (oldest === null || r.made < oldest[1]) oldest = [k, r.made];
    }
    return oldest === null ? false : oldest[0];
  }

  // A slot is proven once written again a day or more after it was made: a
  // flood's own key rewriting at once earns nothing
  writtenAgain(old) {
    if (!old) return false;
    return Boolean(old.again) || now() - (old.made ?? now()) >= 86400;
  }

  // this address's ration today, MINE_PER_ADDRESS new slots (an IPv4
  // address, or an IPv6 /56, one place as for homes); nothing counts everyone together, so one
  // sender cannot spend the others'. Counted in memory only: no address,
  // keyed or not, is written, so an evicted object starts the day again
  async mineRation(from) {
    const day = Math.floor(now() / 86400);
    if (this.mineDay !== day) {
      this.mineRates.clear();
      this.mineDay = day;
    }
    const r = this.mineRates.get(from) ?? { day, n: 0 };
    const n = r.day === day ? r.n : 0;
    return { day, n, left: Number(this.env.MINE_PER_ADDRESS ?? MINE_PER_ADDRESS) - n };
  }

  // the fleet's owner clears the slots made since `since` (a flood of them):
  // members whose records go add their boxes again
  async mineClear(key, msg) {
    if (!(await this.signers()).has(key)) return text(403, 'only the fleet\'s owner clears slots');
    if (!Number.isSafeInteger(msg.since) || msg.since < 0) return text(400, 'since: seconds since 1970');
    let cleared = 0;
    for (const [k, r] of await this.storage.list({ prefix: 'mine:' })) {
      if ((r.made ?? 0) >= msg.since) {
        await this.storage.delete(k);
        cleared += 1;
      }
    }
    return json({ cleared });
  }

  async knows(key) {
    return Object.hasOwn(await this.boxes(), key);
  }

  // network key to {name, place}, for every box whose TPM key signed its key
  async boxes() {
    const out = {};
    const names = tpmKeys(this.env);
    for (const [k, b] of await this.storage.list({ prefix: 'bind:' })) {
      if (Object.hasOwn(names, k.slice(5))) out[b.key] = { name: k.slice(5), place: b.place };
    }
    return out;
  }

  // The names of the boxes whose last repair report does not say they know
  // the relay's budget (RELAY_OLD), one that never reported among them
  async budgetUnknownTo() {
    const out = [];
    for (const [key, b] of Object.entries(await this.boxes())) {
      if ((await this.boxState(key)).report?.relay_budget !== true) out.push(b.name);
    }
    return out.sort();
  }
  // from a week before RELAY_OLD_UNTIL, once a day: who is held to the budget
  // from then on without knowing it, a box gone back to 0.46 since too
  async warnOld(t = now()) {
    const until = oldUntil(this.env);
    const day = Math.floor(t / 86400);
    if (t < until - RELAY_OLD_WARN || (await this.storage.get('old-warned')) === day) return;
    const old = await this.budgetUnknownTo();
    if (!old.length) return;
    const from = t < until ? `from ${new Date(until * 1000).toISOString().slice(0, 10)} it is` : 'it is now';
    try {
      await mail(this.env, 'boxes not updated yet', old.map((name) => `${name} runs a release that does not know the relay's budget: ${from} held to it, and may rebuild pieces nobody lost. Update it`));
      await this.storage.put('old-warned', day);
    } catch (error) {
      console.error(`not mailed: ${error.message}`);
    }
  }

  // Each bound box of the fleet: its name, network key and when its TPM key
  // bound it, with the TPM's signature where it was kept, and this service's
  // signature over the three. Anyone may ask: nothing here says whose a box is
  // Names and keys only: where a box answers and its relay are its own to
  // tell, from box to box and box to device (docs/design/addresses.md,
  // Reach records); nothing here keeps an address
  async boxList() {
    const sign = await signer(this.env);
    const names = tpmKeys(this.env);
    const boxes = [];
    for (const [k, b] of await this.storage.list({ prefix: 'bind:' })) {
      const name = k.slice(5);
      if (!Object.hasOwn(names, name)) continue;
      const sig = await sign(encoder.encode(boxMessage(name, b.key, b.at)));
      boxes.push({ name, key: b.key, at: b.at, tpm_sig: b.tpmSig ?? null, sig: hex(sig) });
    }
    return { boxes };
  }

  // A box says which network key is its own: signed by that key (it holds
  // it) and by its TPM key, as the admin listed it. Written only when the
  // key changes; a stranger writes nothing.
  // `ip`: the address the bind came from, as Cloudflare saw it (the front
  // sets it; nothing else reaches this object), used for the relay's
  // voucher and never kept
  async bind(body, ip = null) {
    // the TPM's word first, then the same replay rule as every message
    const vouched = async (key, msg) => {
      const tpm = tpmKeys(this.env)[msg.name]?.tpm;
      return msg.op === 'bind' && typeof tpm === 'string' && typeof msg.tpm_sig === 'string'
        && Number.isSafeInteger(msg.tpm_at) && msg.tpm_at > 0
        && signedByBox(tpm, bindingMessage(msg.name, key, msg.tpm_at), msg.tpm_sig);
    };
    const [msg, key, refused] = await this.signed(body, vouched);
    if (refused) return refused;
    // Bindings only move forward: the TPM signed when it vouched, a binding
    // must be newer than the one kept, and a key once replaced is never
    // taken again (a copied old binding cannot bring back a leaked key).
    const old = (await this.storage.get(`bind:${msg.name}`)) ?? { key: null, at: 0, retired: [] };
    if (old.retired.includes(key)) return text(403, 'that key was replaced');
    if (old.key === key && msg.tpm_at === old.at) {
      // a binding kept before the TPM's signature was: kept with it now
      if (old.tpmSig === undefined) await this.storage.put(`bind:${msg.name}`, { ...old, tpmSig: msg.tpm_sig });
      return json({ bound: true, place: placeId(key), ...(await this.vouch(key, msg, ip)) });
    }
    if (msg.tpm_at <= old.at) return text(403, 'an older binding than the one kept');
    const retired = old.key && old.key !== key ? [...old.retired, old.key].slice(-32) : old.retired;
    await this.storage.put(`bind:${msg.name}`, { key, place: placeId(key), at: msg.tpm_at, retired, tpmSig: msg.tpm_sig });
    return json({ bound: true, place: placeId(key), ...(await this.vouch(key, msg, ip)) });
  }

  // The relay a box offers, as it signed it (Worker::bind, relay_message),
  // vouched for when it names the address the bind came from (`ip`), so a
  // box names a relay at its own address only and never sends members to
  // someone else's. Nothing is kept: the box carries the voucher in its own
  // reach record (core/storage/net/src/reach.rs).
  async vouch(key, msg, ip = null) {
    const { relay, relay_ok: ok, relay_at: at, relay_sig: sig } = msg;
    if (typeof relay !== 'string' || relay === '' || typeof ok !== 'boolean' || !Number.isSafeInteger(at)) return {};
    if (!/^[0-9a-f]{128}$/.test(sig ?? '') || !relayOk(relay) || !sameIp(relayIp(relay), ip)) return {};
    // signed now, as every message here is: a voucher never covers a record
    // dated ahead, which would stay newest wherever it is passed on
    if (!fresh(at)) return {};
    if (!(await verify(unhex(key), encoder.encode(relayMessage(key, at, relay, ok)), unhex(sig)))) return {};
    const t = now();
    const vouch = await (await signer(this.env))(encoder.encode(relayVouchMessage(key, relay, t)));
    return { vouch_at: t, vouch_sig: hex(vouch) };
  }

  // rows for messages that are stale anyway
  async forgetOld() {
    for (const [k, v] of await this.storage.list({ prefix: 'hw:' })) {
      if (now() - v.at > SKEW) await this.storage.delete(k);
    }
    // rows from when rations were written: none is written now
    for (const [k] of await this.storage.list({ prefix: 'minerate:' })) await this.storage.delete(k);
    // boxes' addresses and relays, kept before boxes told them themselves
    // (docs/design/addresses.md, Migration)
    for (const prefix of ['addrs:', 'relay:']) {
      for (const [k] of await this.storage.list({ prefix })) await this.storage.delete(k);
    }
    await this.live();
  }

  // LocalArbiter::claim: refused if a newer rebuild was committed than the
  // claimant has seen, or another box holds an unexpired lease. The target is
  // bound here, and is never the claimant's own place.
  // whose space a box's lease is in, as its signed request says: an owner
  // this service serves (OWNER for boxes that do not say)
  async leaseOwner(owner) {
    const o = owner ?? this.env.OWNER;
    return (await this.owners()).includes(o) && (await this.policy(o, 'repair')) ? o : null;
  }

  async claim(key, { lease, target, seen_gen: seenGen, owner, by }) {
    const l = parseLease(lease);
    const to = canonU64(target);
    const o = await this.leaseOwner(owner);
    if (!l || to === null || !Number.isSafeInteger(seenGen) || seenGen < 0 || !o) {
      return text(400, 'not a lease');
    }
    if (String(to) === (await this.boxes())[key]?.place) return json({ granted: false });
    // the owner is the one whose space the stripe is in: the claiming box
    // serves that owner's signed record of it, or no lease
    const named = `${this.space(o)}stripes/${hex(l.bundle)}.${l.k}-${l.m}`;
    // the claimant's disk keeps the record: the one whose place it names
    // (boxes from before disks do not say, and claim for disk 0)
    const mine = (await this.boxes())[key]?.place;
    let disk = 0;
    for (let d = 1; mine && by !== undefined && d < MAX_DISKS; d += 1) {
      if (diskPlace(mine, d) === String(canonU64(by))) disk = d;
    }
    const st = await this.record(key, named, o, disk).catch(() => null);
    if (!st || l.piece >= st.k + st.m) return json({ granted: false });
    const place = String(to);
    lease = `${o}:${l.key}`;
    const t = now();
    const e = (await this.storage.get(`lease:${lease}`)) ?? { holder: key, until: 0, target: place, gen: null, grants: [], owner: o };
    if (e.gen !== null && e.gen > seenGen) return json({ granted: false });
    if (e.holder !== key && t < e.until) return json({ granted: false });
    e.holder = key;
    e.until = t + LEASE_FOR;
    // the target the commit will name; `target` stays where the last
    // committed rebuild went, the copy checks ask for, until then
    e.claimed = place;
    await this.storage.put(`lease:${lease}`, e);
    return json({ granted: true });
  }

  // LocalArbiter::commit: the lease holder, in time. The receipt names the
  // target bound at the claim and the next generation: nothing the box says.
  async commit(key, { lease, owner }) {
    const l = parseLease(lease);
    const o = await this.leaseOwner(owner);
    if (!l || !o) return text(400, 'not a commit');
    lease = `${o}:${l.key}`;
    const t = now();
    const e = await this.storage.get(`lease:${lease}`);
    if (!e || e.holder !== key || t >= e.until) return json({ committed: false });
    const gen = (e.gen ?? 0) + 1;
    e.until = 0;
    e.gen = gen;
    // a lease claimed before claims kept their target apart has it in `target`
    e.target = e.claimed ?? e.target;
    delete e.claimed;
    e.grants = [...e.grants, { box: key, place: e.target, gen, at: t }].slice(-8);
    await this.storage.put(`lease:${lease}`, e);
    const message = receiptMessage(o, l, BigInt(e.target), gen);
    const sig = await (await signer(this.env))(message);
    return json({ committed: true, receipt: hex(join(message, unhex(this.env.WORKER_KEY), sig)) });
  }

  async boxState(key) {
    return (await this.storage.get(`box:${key}`)) ?? { pass: 0, fail: 0, failing: false, alerted: {}, at: 0 };
  }

  // A box's repair round: written only when what it says changes, or once a
  // day. Stuck stripes, missing room, and waiting for longer than BEHIND are
  // mailed once each, and their mending once.
  async report(key, { report }) {
    const fields = ['stripes', 'rebuilt', 'removed', 'bad_pieces', 'waiting', 'stuck', 'no_room', 'lease_refused'];
    if (!report || !fields.every((f) => Number.isSafeInteger(report[f]) && report[f] >= 0)) {
      return text(400, 'not a report');
    }
    const t = now();
    const name = (await this.boxes())[key].name;
    const s = await this.boxState(key);
    const before = JSON.stringify(s);
    const behindFor = Number(this.env.BEHIND ?? BEHIND);
    s.behindSince = report.waiting > 0 ? (s.behindSince ?? t) : null;
    const wrong = {
      stuck: report.stuck > 0 ? `${report.stuck} stripe(s) have too few pieces left to rebuild` : null,
      room: report.no_room > 0 ? `${report.no_room} piece(s) have nowhere to go: add room` : null,
      behind: s.behindSince !== null && t - s.behindSince >= behindFor
        ? `${report.waiting} piece(s) waiting for repair since ${new Date(s.behindSince * 1000).toISOString()}` : null,
      damaged: report.bad_pieces > 0 ? `${report.bad_pieces} damaged piece(s) found and thrown away` : null,
    };
    const lines = [];
    for (const [what, line] of Object.entries(wrong)) {
      if (line && !s.alerted[what]) lines.push(`wrong: ${line}`);
      if (!line && s.alerted[what] && what !== 'damaged') lines.push(`well again: ${what}`);
    }
    if (lines.length) {
      try {
        await mail(this.env, `storage on ${name}`, lines);
        for (const [what, line] of Object.entries(wrong)) {
          if (what === 'damaged') s.alerted.damaged = false;
          else s.alerted[what] = Boolean(line);
        }
      } catch (error) {
        console.error(`not mailed: ${error.message}`);
      }
    }
    s.summary = { waiting: report.waiting > 0, stuck: report.stuck, no_room: report.no_room };
    s.report = { ...report, at: t };
    const kept = (x) => JSON.stringify([x.alerted, x.behindSince ?? null, x.summary ?? null, x.report?.relay_budget === true]);
    if (kept(s) !== kept(JSON.parse(before)) || t - s.at >= REFRESH) {
      s.at = t;
      await this.storage.put(`box:${key}`, s);
    }
    return json({ ok: true });
  }

  // a request to a box through its relay object, signed by this service
  async ask(boxKey, op, name, a = 0, b = 0, disk = 0) {
    const sign = await signer(this.env);
    const { frame, id } = await sealRequest({ op, disk, name, a, b, to: unhex(boxKey) }, sign, unhex(this.env.WORKER_KEY));
    const mailbox = this.env.MAILBOX.get(this.env.MAILBOX.idFromName(boxKey));
    const answer = await mailbox.fetch('https://mailbox/send', { method: 'POST', body: frame });
    if (answer.status !== 200) throw new Error(`box unreachable: ${answer.status}`);
    return openAnswer(new Uint8Array(await answer.arrayBuffer()), unhex(boxKey), id);
  }

  // A check never trusts a holder list: half the time it picks a rebuild this
  // service committed (the receipt names the box), otherwise a record a box
  // serves, which it keeps only while it holds pieces of that stripe. The box
  // must then prove every piece it says it has, and have at least one.
  // The disks of a box this service knows hold data, whatever the box says:
  // disk 0, and each disk a rebuild was granted onto. The audit picks among
  // these, so a box cannot steer it to its good disks
  async disksHolding(box, known) {
    const places = diskPlaces(known);
    const out = new Set([0]);
    for (const [, e] of await this.storage.list({ prefix: 'lease:' })) {
      const at = places.get(String(e.target));
      if (at && at.key === box) out.add(at.disk);
    }
    return [...out].sort((a, b) => a - b);
  }

  async checkOne(known, places, pick) {
    if (pick(2) === 0) {
      const r = await this.checkCommitted(places, pick);
      if (r) return r;
    }
    return this.checkServed(known, pick);
  }

  // The record a box serves under `name`, if it is that stripe's (its bundle
  // and ratio are the name's, in that owner's space) and signed for the owner
  async record(box, name, owner, disk = 0) {
    const m = name.match(/^o\/([0-9a-f]{64})\/stripes\/([0-9a-f]{64})\.(\d+)-(\d+)$/);
    if (!m || m[1] !== owner) return null;
    const rec = await this.ask(box, OP.get, name, 0, 0, disk);
    if (rec.status !== 0) return null;
    try {
      const st = decodeStripe(rec.body);
      if (hex(st.bundle) !== m[2] || String(st.k) !== m[3] || String(st.m) !== m[4]) return null;
      if (await stripeValid(st, await this.signers(owner))) return st;
      // signed by a device this service has not heard of yet: the box's
      // account may be newer
      const a = await this.ask(box, OP.get, `${this.space(owner)}account`, 0, 0, disk);
      if (a.status === 0) await this.takeAccount(hex(a.body));
      return (await stripeValid(st, await this.signers(owner))) ? st : null;
    } catch {
      return null;
    }
  }

  async spot(box, name, st, piece, pick, disk = 0) {
    const leaf = pick(blocksIn(st));
    const a = await this.ask(box, OP.spot, name, piece, leaf, disk);
    if (a.status === 1) return null;
    return a.status === 0 && checkSpot(st, piece, leaf, a.body);
  }

  async checkCommitted(places, pick) {
    const committed = [...(await this.storage.list({ prefix: 'lease:' }))]
      .filter(([, e]) => e.gen !== null && places.has(e.target));
    if (!committed.length) return null;
    const [key, e] = committed[pick(committed.length)];
    // the lease's owner, kept when it was granted: only its records count
    const owner = key.slice(6, 6 + 64);
    const l = parseLease(key.slice(6 + 65));
    if (!l || !(await this.owners()).includes(owner)) return null;
    // the box, and which of its disks the piece was rebuilt onto
    const { key: box, disk } = places.get(e.target);
    const why = `could not prove it holds piece ${l.piece} of ${hex(l.bundle).slice(0, 12)}, rebuilt onto it`;
    // the owner has since kept the piece elsewhere: the box may have dropped
    // it, and its record with it
    if (await this.movedAway(box, l, e, owner, disk)) return null;
    const name = `${this.space(owner)}stripes/${hex(l.bundle)}.${l.k}-${l.m}`;
    const st = await this.record(box, name, owner, disk);
    if (!st) return { box, ok: false, why };
    const ok = (await this.spot(box, name, st, l.piece, pick, disk)) === true;
    return { box, ok, why: ok ? '' : why };
  }

  // The owner kept the piece elsewhere after this rebuild: the box serves an
  // owner-signed keep record whose device had seen this very rebuild (the
  // receipt's generation, which this service gave out last), no older than
  // any keep record seen for the stripe, that does not keep the piece there.
  // The challenged box chooses what it serves, so a record signed before the
  // rebuild, whatever the device's clock said, moves nothing; nor does one
  // claiming a generation this service never gave.
  async movedAway(box, l, e, owner, disk = 0) {
    if (!Number.isSafeInteger(e.gen)) return false;
    const stripe = `${hex(l.bundle)}.${l.k}-${l.m}`;
    const a = await this.ask(box, OP.get, `${this.space(owner)}keep/${stripe}`, 0, 0, disk);
    if (a.status !== 0) return false;
    let kp;
    try {
      kp = decodeKeep(a.body);
    } catch {
      return false;
    }
    const same = hex(kp.bundle) === hex(l.bundle) && kp.k === l.k && kp.m === l.m;
    if (!same || !(await keepValid(kp, await this.signers(owner)))) return false;
    const seen = BigInt((await this.storage.get(`keeprev:${owner}:${stripe}`)) ?? '0');
    if (kp.rev < seen) return false;
    if (kp.rev > seen) await this.storage.put(`keeprev:${owner}:${stripe}`, String(kp.rev));
    if (kp.seen[l.piece] !== e.gen) return false;
    return !kp.kept.some((x) => x.piece === l.piece && x.place === String(e.target));
  }

  async checkServed(known, pick) {
    const keys = Object.keys(known);
    const box = keys[pick(keys.length)];
    // every owner the boxes serve is checked, one at random each time
    const owners = await this.owners();
    const owner = owners[pick(owners.length)];
    // one of the disks known to hold data, chosen here: one the box says is
    // down or not there fails the check, never skips it
    const disks = await this.disksHolding(box, known);
    const disk = disks[pick(disks.length)];
    const list = await this.ask(box, OP.list, `${this.space(owner)}stripes/`, 0, 0, disk);
    if (disk !== 0 && list.status !== 0) return { box, ok: false, why: `disk ${disk}, which holds rebuilt pieces, did not answer` };
    if (list.status !== 0) return null;
    const names = decoder.decode(list.body).split('\n').filter(Boolean);
    if (!names.length) return null;
    const name = names[pick(names.length)];
    const st = await this.record(box, name, owner, disk);
    if (!st) return { box, ok: false, why: 'served a record the owner did not sign' };
    const short = hex(st.bundle).slice(0, 12);
    let held = 0;
    for (let piece = 0; piece < st.k + st.m; piece += 1) {
      const ok = await this.spot(box, name, st, piece, pick, disk);
      if (ok === false) return { box, ok: false, why: `could not prove it holds piece ${piece} of ${short}` };
      if (ok) held += 1;
    }
    if (!held) return { box, ok: false, why: `keeps the record of ${short} but none of its pieces` };
    return { box, ok: true, why: '' };
  }

  async checkRound(count) {
    const known = await this.boxes();
    const places = diskPlaces(known);
    const pick = (n) => crypto.getRandomValues(new Uint32Array(1))[0] % n;
    const results = [];
    for (let i = 0; i < count; i += 1) {
      try {
        const r = await this.checkOne(known, places, pick);
        if (r) results.push(r);
      } catch (error) {
        results.push({ skipped: error.message });
      }
    }
    // one write per box checked, however many checks it had
    const byBox = new Map();
    for (const r of results.filter((x) => x.box)) byBox.set(r.box, [...(byBox.get(r.box) ?? []), r]);
    for (const [key, rs] of byBox) {
      const s = await this.boxState(key);
      const failed = rs.filter((r) => !r.ok);
      s.pass += rs.length - failed.length;
      s.fail += failed.length;
      const was = s.failing;
      s.failing = failed.length > 0;
      if (s.failing !== was) {
        const name = known[key].name;
        try {
          await mail(this.env, s.failing ? `${name} failed a storage check` : `${name} passes its storage checks again`,
            s.failing ? failed.map((f) => `wrong: ${f.why}`) : [`${name} proved it holds what it should.`]);
        } catch (error) {
          console.error(`not mailed: ${error.message}`);
        }
      }
      await this.storage.put(`box:${key}`, s);
    }
    return results;
  }

  // a box connected: where it is now (seeBox), written for the boxes that changed
  async seen({ box, region, addr }) {
    if (!HEX64.test(box ?? '') || !(await this.knows(box))) return text(403, 'not a box this service knows');
    const all = {};
    for (const [k, r] of await this.storage.list({ prefix: 'where:' })) all[k.slice(6)] = r;
    const changed = seeBox(all, box, String(region), typeof addr === 'string' ? addr : null, now());
    for (const [k, r] of Object.entries(changed)) await this.storage.put(`where:${k}`, r);
    return json({ ok: true });
  }

  // The fleet's owner names a box's home itself: signed by one of its devices
  // over homeMessage, kept for devices to check against the account. The
  // newest wins (label_at: the device's clock, in milliseconds); an empty
  // name hands the box back to its address.
  async nameHome(key, msg) {
    if (!(await this.signers()).has(key)) return text(403, 'only the fleet\'s owner names homes');
    const { box, home, sig } = msg;
    const at = msg.label_at;
    if (!HEX64.test(box ?? '') || !(await this.knows(box))) return text(400, 'not a box this service knows');
    if (typeof home !== 'string' || (home !== '' && !LABEL.test(home)) || !Number.isSafeInteger(at) || typeof sig !== 'string') {
      return text(400, 'a home is up to 63 printable characters');
    }
    if (!(await verify(unhex(key), encoder.encode(homeMessage(box, home, at)), unhex(sig)))) return text(403, 'not signed by that key');
    const old = await this.storage.get(`named:${box}`);
    if (old && old.at >= at) return text(409, 'not newer than the name here');
    await this.storage.put(`named:${box}`, { box, home, at, signer: key, sig });
    return json({ ok: true });
  }

  // Where each box is, signed: the region and home this service saw, and the
  // owner's own names for homes as its device signed them. A box's own word
  // is in none of it. `full` is for the fleet's owner and boxes. Another
  // owner the boxes serve places its own pieces on them, so it gets the
  // signed regions and homes (opaque ids) it spreads by, but not the fleet
  // owner's names for homes nor which of its devices signed them.
  async where(full) {
    const sign = await signer(this.env);
    const known = await this.boxes();
    const statements = [];
    for (const [k, r] of await this.storage.list({ prefix: 'where:' })) {
      const box = k.slice(6);
      if (!Object.hasOwn(known, box)) continue;
      // as of its last change: a home changed by a housemate's connect is newer too
      const at = r.at ?? r.seen;
      const sig = await sign(encoder.encode(whereMessage(box, r.region, r.home, at)));
      statements.push({ box, region: r.region, home: r.home, at, sig: hex(sig) });
    }
    const named = [];
    if (full) for (const [, n] of await this.storage.list({ prefix: 'named:' })) if (Object.hasOwn(known, n.box)) named.push(n);
    return { statements, named };
  }

  // What the caller may see: its own owner's leases and account; the boxes'
  // health, and every owner served, only for the fleet's OWNER
  async status(caller) {
    const mine = [];
    const owners = await this.owners();
    for (const o of owners) if ((await this.signers(o)).has(caller)) mine.push(o);
    const fleet = mine.includes(this.env.OWNER);
    const out = { boxes: {}, leases: {}, owners: {} };
    for (const o of fleet ? owners : mine) {
      const stored = await this.storage.get(this.accountRow(o));
      out.owners[o] = { devices: stored ? stored.devices.length : 0 };
    }
    if (fleet) {
      for (const key of Object.keys(await this.boxes())) out.boxes[key] = await this.boxState(key);
      out.relay_budget_unknown_to = await this.budgetUnknownTo();
    }
    for (const [name, e] of await this.storage.list({ prefix: 'lease:' })) {
      const owner = name.slice(6, 6 + 64);
      if (mine.includes(owner)) out.leases[name.slice(6 + 65)] = e;
    }
    return out;
  }

  async alarm() {
    await this.learnRemoved();
    await this.dropRemoved();
    await this.forgetOld();
    await this.warnOld();
    await this.checkRound(CHECKS);
    await this.storage.setAlarm(Date.now() + Number(this.env.CHECK_EVERY ?? CHECK_EVERY) * 1000);
  }
}

// Where a box is, as the service sees it (docs/design/storage.md, Placement)

// the four US Census regions, by state
const CENSUS = {
  northeast: 'CT ME MA NH RI VT NJ NY PA',
  midwest: 'IL IN MI OH WI IA KS MN MO NE ND SD',
  south: 'DE DC FL GA MD NC SC VA WV AL KY MS TN AR LA OK TX',
  west: 'AZ CO ID MT NV NM UT WY AK CA HI OR WA',
};
const STATE_REGION = Object.fromEntries(
  Object.entries(CENSUS).flatMap(([region, states]) => states.split(' ').map((s) => [s, region])),
);
const CODE = /^[A-Z]{2}$/;

// A coarse label from what Cloudflare says of the connection: a US Census
// region inside the US, the country elsewhere; never a city. "unknown"
// when it says nothing usable.
export function regionOf(cf) {
  const continent = String(cf?.continent ?? '').toUpperCase();
  const country = String(cf?.country ?? '').toUpperCase();
  if (!CODE.test(continent) || !CODE.test(country)) return 'unknown';
  if (country !== 'US') return `${continent}-${country}`;
  const state = String(cf?.regionCode ?? '').toUpperCase();
  return `${continent}-US-${STATE_REGION[state] ?? 'other'}`;
}

// The address, kept only as a keyed hash: enough to tell it again, not to
// read it back. The key is HOME_SECRET, or derived from WORKER_SEED.
// The part of an address that is the house's: an IPv4 address whole; for
// IPv6, its /56. Providers delegate a home a prefix (a /56 most often, some a
// /48 or a /64) and every device in it, a box too, takes addresses inside it
// that change (privacy addresses); one house would otherwise be many homes,
// spread that is not there. A /48 home whose boxes sit on different /56s
// still looks like several homes: the owner names its home then. Null for
// anything that does not read as an address.
// an IPv6 address by its first `v6` hex digits: a /56 is one place
export function houseOf(ip, v6 = 14) {
  if (typeof ip !== 'string' || ip.length === 0 || ip.length > 64) return null;
  const v4 = (a) => {
    const p = a.split('.');
    return p.length === 4 && p.every((x) => /^\d{1,3}$/.test(x) && Number(x) <= 255) ? p.map(Number).join('.') : null;
  };
  if (!ip.includes(':')) return v4(ip) && `v4:${v4(ip)}`;
  let a = ip.toLowerCase().replace(/%.*$/, '');
  // an IPv4 address written as IPv6 (::ffff:a.b.c.d) is that IPv4 address
  const mapped = a.match(/^::ffff:(\d+\.\d+\.\d+\.\d+)$/);
  if (mapped) return v4(mapped[1]) && `v4:${v4(mapped[1])}`;
  const tail = a.match(/:(\d+\.\d+\.\d+\.\d+)$/);
  if (tail) {
    const q = v4(tail[1]);
    if (!q) return null;
    const [b0, b1, b2, b3] = q.split('.').map(Number);
    a = `${a.slice(0, -tail[1].length)}${((b0 << 8) | b1).toString(16)}:${((b2 << 8) | b3).toString(16)}`;
  }
  const halves = a.split('::');
  if (halves.length > 2) return null;
  const groups = (h) => (h === '' ? [] : h.split(':'));
  const head = groups(halves[0]);
  const rest = halves.length === 2 ? groups(halves[1]) : [];
  const fill = 8 - head.length - rest.length;
  if ((halves.length === 2 && fill < 1) || (halves.length === 1 && fill !== 0)) return null;
  const all = [...head, ...Array(halves.length === 2 ? fill : 0).fill('0'), ...rest];
  if (all.length !== 8 || !all.every((g) => /^[0-9a-f]{1,4}$/.test(g))) return null;
  const hex16 = all.map((g) => g.padStart(4, '0')).join('');
  return `v6:${hex16.slice(0, v6)}`;
}

export async function addressTag(env, ip, v6 = 14) {
  const house = houseOf(ip, v6);
  if (!house) return null;
  ip = house;
  const secret = env.HOME_SECRET ? encoder.encode(env.HOME_SECRET) : blake3(encoder.encode(`commonty storage home key\0${env.WORKER_SEED}`));
  const k = await crypto.subtle.importKey('raw', secret, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return hex(new Uint8Array(await crypto.subtle.sign('HMAC', k, encoder.encode(ip))));
}

// what the service signs: this box is in this region and home, as of `at`
export const whereMessage = (box, region, home, at) => `commonty storage where v1\n${box}\n${region}\n${home}\n${at}`;
// what this service signs of each of the fleet's boxes: its name and the
// network key its TPM key bound at `at` (storage/net/src/arbiter.rs, box_message)
// An address a box may name for itself (storage/net/src/arbiter.rs,
// addr_ok): http to a unicast address others can reach, on the piece
// server's port, or udp on the transport's (docs/design/transport.md);
// never loopback, unspecified, link-local, multicast, broadcast,
// documentation or IPv4-mapped forms
export const PIECE_PORT = 7480;
export const TRANSPORT_PORT = 7481;
export function addrOk(a) {
  if (typeof a !== 'string' || a.length > 64) return false;
  const port = a.startsWith('http://') ? PIECE_PORT : a.startsWith('udp://') ? TRANSPORT_PORT : null;
  if (port === null) return false;
  const v4 = /^(?:http|udp):\/\/(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3}):(\d{1,5})$/.exec(a);
  if (v4) {
    const [o0, o1, o2, o3] = v4.slice(1, 5).map(Number);
    if ([o0, o1, o2, o3].some((o) => o > 255) || Number(v4[5]) !== port) return false;
    if (o0 === 0 || o0 === 127 || o0 >= 224) return false;
    if (o0 === 169 && o1 === 254) return false;
    if ((o0 === 192 && o1 === 0 && o2 === 2) || (o0 === 198 && o1 === 51 && o2 === 100) || (o0 === 203 && o1 === 0 && o2 === 113)) return false;
    return true;
  }
  const v6 = /^(?:http|udp):\/\/\[([0-9a-f:]+)\]:(\d{1,5})$/.exec(a);
  if (!v6 || Number(v6[2]) !== port) return false;
  const groups = expand6(v6[1]);
  if (!groups) return false;
  if (groups.slice(0, 6).every((g) => g === 0)) return false; // ::, ::1, ::a.b.c.d
  if (groups.slice(0, 5).every((g) => g === 0) && groups[5] === 0xffff) return false; // mapped
  if ((groups[0] & 0xffc0) === 0xfe80 || (groups[0] & 0xff00) === 0xff00) return false;
  if (groups[0] === 0x2001 && groups[1] === 0x0db8) return false;
  return true;
}
// an IPv6 address's eight groups, or null
function expand6(text) {
  const halves = text.split('::');
  if (halves.length > 2) return null;
  const part = (h) => (h === '' ? [] : h.split(':'));
  const head = part(halves[0]);
  const tail = halves.length === 2 ? part(halves[1]) : [];
  const fill = 8 - head.length - tail.length;
  if (halves.length === 1 ? fill !== 0 : fill < 1) return null;
  const all = [...head, ...Array(halves.length === 2 ? fill : 0).fill('0'), ...tail];
  if (!all.every((g) => /^[0-9a-f]{1,4}$/.test(g))) return null;
  return all.map((g) => parseInt(g, 16));
}
// What a box signs of the relay it offers (storage/net/src/arbiter.rs,
// relay_message), and the shape of one (relay_ok): https to a public
// address (never RFC 1918, CGNAT 100.64/10 or unique-local fc00::/7, nor any
// addrOk refuses) on the relay's own ports, 443 and 7842 for its address
// discovery, or, marked "mapped", the unprivileged ports a router mapped them
// onto; and its certificate's SHA-256
export const RELAY_TCP = 443;
export const RELAY_UDP = 7842;
export const relayMessage = (key, at, spec, ok) => `commonty storage relay v1\n${key}\n${at}\n${spec}\n${ok ? 1 : 0}`;
// what this service signs of a relay that names its box's own address
// (core/storage/net/src/reach.rs, vouch_message)
export const relayVouchMessage = (key, spec, at) => `commonty storage relay vouch v1\n${key}\n${spec}\n${at}`;
export function relayOk(spec) {
  if (typeof spec !== 'string' || spec.length > 200) return false;
  const m = /^https:\/\/(\d{1,3}(?:\.\d{1,3}){3}|\[[0-9a-f:]+\]):([1-9]\d{0,4}) ([1-9]\d{0,4}) [0-9a-f]{64}( mapped)?$/.exec(spec);
  if (!m) return false;
  const [port, qad] = [Number(m[2]), Number(m[3])];
  const own = port === RELAY_TCP && qad === RELAY_UDP;
  const mapping = m[4] !== undefined && port >= 1024 && port <= 65535 && qad >= 1024 && qad <= 65535;
  if (!own && !mapping) return false;
  if (m[1].startsWith('[')) {
    const g = expand6(m[1].slice(1, -1));
    if (!g || (g[0] & 0xe000) !== 0x2000) return false;
  } else {
    const [a, b] = m[1].split('.').map(Number);
    if (a === 10 || (a === 172 && (b & 0xf0) === 16) || (a === 192 && b === 168) || (a === 100 && (b & 0xc0) === 64)) return false;
  }
  return addrOk(`http://${m[1]}:${PIECE_PORT}`);
}
// the IP a relay spec names, and whether two IPs are one (IPv6 compared by
// its groups)
export const relayIp = (spec) => /^https:\/\/(\d{1,3}(?:\.\d{1,3}){3}|\[[0-9a-f:]+\]):/.exec(spec)?.[1].replace(/^\[|\]$/g, '') ?? null;
export function sameIp(a, b) {
  if (typeof a !== 'string' || typeof b !== 'string') return false;
  if (!a.includes(':') || !b.includes(':')) return a === b;
  const [x, y] = [expand6(a.toLowerCase()), expand6(b.toLowerCase())];
  return Boolean(x && y) && x.every((g, i) => g === y[i]);
}
export const boxMessage = (name, key, at) => `commonty storage box v1\n${name}\n${key}\n${at}`;
// what an owner's device signs to name a box's home itself
export const homeMessage = (box, home, at) => `commonty storage home v1\n${box}\n${home}\n${at}`;
const LABEL = /^[\x21-\x7e][\x20-\x7e]{0,62}$/;

// A box that proved its key is seen: its region and address go to the fleet's
// object. The address itself is dropped here.
export async function locate(box, cf, ip, env) {
  const region = regionOf(cf);
  const addr = await addressTag(env, ip);
  await env.STORAGE.get(env.STORAGE.idFromName('fleet')).fetch('https://storage/internal/seen', {
    method: 'POST',
    body: JSON.stringify({ box, region, addr }),
  });
}

// The home most of `recs` are in, leaving out `not`; ties to the smaller id
function mostHome(recs, not) {
  const n = new Map();
  for (const r of recs) if (r.home && r.home !== not && r.home !== UNKNOWN_HOME) n.set(r.home, (n.get(r.home) ?? 0) + 1);
  let best = null;
  for (const [h, c] of n) if (best === null || c > n.get(best) || (c === n.get(best) && h < best)) best = h;
  return best;
}
const freshHome = () => hex(crypto.getRandomValues(new Uint8Array(16)));
// no address heard: the one home shared by every box not known to be apart
// (as devices count a box with nothing signed), never a home of its own
export const UNKNOWN_HOME = 'unknown';

// Homes from addresses. A box joins the home of the boxes at its address. A
// box that comes from a new address keeps its home (its housemates may move
// with it, and reconnect later); it leaves only when a housemate that stayed
// is seen at the old address after the move. So homes only ever merge too
// much, never split wrongly: carrier-grade NAT can make two houses one
// home, which spreads less, never more than is true.
export function seeBox(all, box, region, addr, t) {
  const changed = {};
  const others = Object.entries(all).filter(([k]) => k !== box).map(([k, r]) => ({ key: k, ...r }));
  const me = all[box];
  if (!addr) {
    // no address heard: the region, and the unknown home until one is
    changed[box] = { region, addr: null, since: t, seen: t, at: t, home: UNKNOWN_HOME };
    return changed;
  }
  const atAddr = others.filter((r) => r.addr === addr);
  if (!me) {
    changed[box] = { region, addr, since: t, seen: t, at: t, home: mostHome(atAddr) ?? freshHome() };
    return changed;
  }
  if (me.addr === addr && me.home !== UNKNOWN_HOME) {
    changed[box] = { ...me, region, seen: t, at: t };
    // housemates that moved off this address since: they left this home
    const moved = others.filter((r) => r.home === me.home && r.addr && r.addr !== addr && r.since > me.since);
    for (const a of new Set(moved.map((r) => r.addr))) {
      const there = others.filter((r) => r.addr === a);
      const home = mostHome(there, me.home) ?? freshHome();
      for (const r of there) if (r.home === me.home) changed[r.key] = { ...all[r.key], home, at: t };
    }
    return changed;
  }
  // a new address: the home of the boxes there, or its own (a new one when
  // it had none)
  const own = me.home === UNKNOWN_HOME ? freshHome() : me.home;
  changed[box] = { region, addr, since: t, seen: t, at: t, home: mostHome(atAddr) ?? own };
  return changed;
}

// a box proves its key to open its own end of the relay
export async function connecting(url, env) {
  const box = url.searchParams.get('box') ?? '';
  const at = Number(url.searchParams.get('at'));
  if (!HEX64.test(box) || !Number.isSafeInteger(at) || Math.abs(now() - at) > CONNECT_SKEW) return null;
  if (!Object.hasOwn(await fleetBoxes(env, box), box)) return null;
  try {
    const sig = unhex(url.searchParams.get('sig') ?? '');
    return (await verify(unhex(box), encoder.encode(`commonty relay connect v1\n${box}\n${at}`), sig)) ? box : null;
  } catch {
    return null;
  }
}

// What a relay decision depends on, besides the sender and the operation:
// the owner a name is under and whether it is the account chain's own path.
// Null for a name under no owner. The one parse both the fleet object's
// decision and the Worker's kept decisions use.
export function relayScope(op, name) {
  const match = typeof name === 'string' && /^o\/([0-9a-f]{64})\/([\s\S]*)$/.exec(name);
  if (!match) return null;
  const [, owner, path] = match;
  return { owner, credential: (path === 'account' || path === 'account-head') && op !== OP.delete };
}

// The fleet object's word on a relay request (its ban table), kept a little
// while per isolate (POLICY_EVERY, as the object rereads the table) so each
// relay frame costs one Durable Object request, the box's own, not two
// (docs/internal/cloudflare-budget.md). A ban reaches the relay at most
// POLICY_EVERY (120 s) later; the box itself checks the users log on every
// request it serves.
export const POLICY_KEPT = 30;
const MOST_POLICIES = 1024;
const policyCaches = new WeakMap();
async function policyFor(env, from, op, name) {
  const kept = policyCaches.get(env) ?? new Map();
  policyCaches.set(env, kept);
  // what the decision depends on (Storage.relayPolicy, relayScope): the
  // sender, the operation, the owner and whether it is the chain's own path;
  // a name under no owner is its own entry
  const scope = relayScope(op, name);
  const key = JSON.stringify(scope ? [from, op, scope.owner, scope.credential] : [from, op, 'name', String(name)]);
  const t = Date.now();
  const hit = kept.get(key);
  if (hit && t - hit.at < Number(env.POLICY_EVERY ?? POLICY_KEPT) * 1000) return hit.allowed;
  const policy = await object(env.STORAGE, 'fleet').fetch('https://storage/internal/policy', {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ from, op, name }),
  });
  const allowed = policy.status === 200 && (await policy.json()).allowed === true;
  // only a yes is kept: a refusal is asked again each time, and a ban turns a
  // kept yes into a no within POLICY_EVERY
  if (allowed) {
    if (kept.size >= MOST_POLICIES) kept.clear();
    kept.set(key, { at: t, allowed });
  }
  return allowed;
}

// ---- The relay's budget (docs/internal/cloudflare-budget.md, Per path caps)
//
// 2026-12-20: one box of a new release whose reach book stayed empty sent
// every repair request through the relay, 144,295 Durable Object requests
// in an hour, and the account's free plan was out until midnight. Each
// relay frame is a Worker request and a Durable Object request (the box's
// mailbox), so the relay is held to hard caps:
// - each box's mailbox counts the frames sent to it (RELAY_BOX), the only
//   exact count: an object is one per box;
// - each sender is counted in the Worker's memory before any object is
//   asked (RELAY_FROM: a little above what a box or device holds itself to,
//   core/storage/net/src/relay_budget.rs), and a mailbox's refusal is kept
//   there until it runs out, so a refused flood costs Worker requests only;
// - while the fleet is quiet (the alerts Worker's CONTROL key `quiet`, past
//   60% of the day's Worker or Durable Object requests) only urgent frames
//   go, at the quiet caps, and every answer says so (BUDGET_HEADER).
// A refusal is a 429 with Retry-After; the nodes back off.
export const RELAY_BOX = { minute: 30, day: 1000 };
export const RELAY_QUIET_BOX = { minute: 5, day: 100 };
export const RELAY_FROM = { minute: 20, day: 600 };
export const RELAY_QUIET_FROM = { minute: 2, day: 30 };
// A box of 0.46 knows none of this: a refusal is a lost piece to it, which it
// rebuilds at once. It says nothing of urgency (every later sender does), so
// a frame of a box of the fleet that does not is held to these caps alone,
// apart from everyone's, quiet or not: also when the box once did, as boxes go
// back to 0.46 by themselves when an update fails. It ends for all at
// RELAY_OLD_UNTIL (a date; from a week before it, a mail each day names the
// boxes that do not know it), or with RELAY_ALL_KNOW "1". A box that lies
// about its age gets these, where the Worker of 0.46 had none. It all goes
// with the code for 0.46
export const RELAY_OLD = { minute: 300, day: 10000 };
export const RELAY_OLD_WARN = 7 * 86400;
// Most of what such a box sends goes to a box that is off, a frame for each
// piece it held, every round: those are not counted above, or they would
// spend what it needs to reach the boxes that are up. The mailbox says it has
// no box, and the Worker answers so itself for RELAY_OFF seconds, short, as
// a box that just came back looks off meanwhile. One frame at a time asks
// whether a box not known to be there is, counted as any; those that come
// meanwhile wait for its answer, never taking a box that is up for off. A
// mailbox asked in vain more than RELAY_OFF_ASKS times a day (by this
// isolate) is asked once in RELAY_OFF_LONG
export const RELAY_OFF = 5;
export const RELAY_OFF_LONG = 60;
export const RELAY_OFF_ASKS = 2000;
export const RELAY_SAVE_EVERY = 10;
export const BUDGET_HEADER = 'x-commonty-budget';
export const URGENT_HEADER = 'x-commonty-urgent';
// from the Worker to a mailbox: a frame from outside, counted ("1",
// "quiet" while the fleet is quiet, or "old" for a box of 0.46), its sender as the Worker checked it,
// and whether the sender may spend the box's reserve; nothing else sets them
const RELAYED_HEADER = 'x-commonty-relayed';
const RELAY_FROM_HEADER = 'x-commonty-relay-from';
const RELAY_CLASS_HEADER = 'x-commonty-relay-class';
// one sender's most of a box's mailbox budget, and the share kept for the
// fleet's boxes, this service and the fleet owner's devices
export const RELAY_SHARE = 0.25;
export const RELAY_RESERVED = 0.4;
const MOST_SHARES = 256;
// from a mailbox's refusal: the whole box is spent ('box'), or only that
// sender's share ('sender'); only the first is held for everyone
const SPENT_HEADER = 'x-commonty-spent';
// the alerts Worker's key in the shared CONTROL namespace (its brake), and
// how long a read of it is kept per isolate
export const QUIET_KEY = 'quiet';
export const QUIET_KEPT = 300;
const MOST_COUNTED = 10_000;
// the caps times RELAY_SCALE: for tests on an ordinary machine (serve.mjs),
// whose relay bills nobody
export const scaled = (env, caps) => {
  const k = Number(env.RELAY_SCALE ?? 1) || 1;
  return { minute: caps.minute * k, day: caps.day * k };
};

export function budgetRefusal(wait, why, quiet = null) {
  const headers = { 'retry-after': String(Math.max(1, Math.ceil(wait))) };
  if (quiet) headers[BUDGET_HEADER] = `quiet ${quiet.until}`;
  return new Response(why, { status: 429, headers });
}

// One request in a minute's and a day's window kept in `counts` under
// `key`: 0 when it is let through, else the seconds to wait. The map is kept
// in order of use: when full, the sender heard from longest ago goes, never
// all of them, so no number of new keys resets a sender still sending.
// Only senders the fleet knows are counted (relayCount): a stranger's frame
// is refused before it is counted, so strangers cannot fill it either.
export function relayTake(counts, key, caps, t) {
  const m = Math.floor(t / 60);
  const d = Math.floor(t / 86400);
  let c = counts.get(key);
  if (c) {
    counts.delete(key);
  } else {
    if (counts.size >= MOST_COUNTED) counts.delete(counts.keys().next().value);
    c = { m, nm: 0, d, nd: 0, until: 0 };
  }
  counts.set(key, c);
  if (c.until > t) return c.until - t;
  if (c.m !== m) {
    c.m = m;
    c.nm = 0;
  }
  if (c.d !== d) {
    c.d = d;
    c.nd = 0;
  }
  if (c.nd >= caps.day) c.until = (d + 1) * 86400;
  else if (c.nm >= caps.minute) c.until = (m + 1) * 60;
  if (c.until > t) return c.until - t;
  c.nm += 1;
  c.nd += 1;
  return 0;
}

// A box's mailbox refused: kept until it runs out, so no object is asked
// meanwhile. Holds are their own map, one a box of the fleet (only a box
// whose mailbox answered 429 is held), and only those run out go to make room
export function relayHold(holds, box, until, t = now()) {
  if (!holds.has(box) && holds.size >= MOST_COUNTED) {
    for (const [k, h] of holds) if (h <= t) holds.delete(k);
    if (holds.size >= MOST_COUNTED) return;
  }
  holds.set(box, Math.max(holds.get(box) ?? 0, until));
}

const relayCounts = new WeakMap();
// this isolate's counts: senders (in order of use) and boxes held
export function relayCountsFor(env) {
  let c = relayCounts.get(env);
  if (!c) {
    c = { senders: new Map(), holds: new Map(), off: new Map(), asking: new Map() };
    relayCounts.set(env, c);
  }
  return c;
}

// Whether the fleet is quiet: { until } or null. One KV read an isolate
// every QUIET_KEPT seconds; none without the binding
const quietKept = new WeakMap();
export async function fleetQuiet(env, t = now()) {
  if (!env.CONTROL) return null;
  let kept = quietKept.get(env);
  if (!kept || t - kept.at >= QUIET_KEPT) {
    let until = 0;
    try {
      until = Number(await env.CONTROL.get(QUIET_KEY)) || 0;
    } catch {
      until = kept?.until ?? 0;
    }
    kept = { at: t, until };
    quietKept.set(env, kept);
  }
  return kept.until > t ? { until: kept.until } : null;
}

// the fleet's word on its budget on an answer, while it is quiet
export function withBudget(response, quiet) {
  if (!quiet || response.status === 101) return response;
  const out = new Response(response.body, response);
  out.headers.set(BUDGET_HEADER, `quiet ${quiet.until}`);
  return out;
}

// A relay frame, before anything is read or any object asked: refused (a
// Response) while the fleet is quiet and it is not urgent; else null
export function relayGate(env, box, urgent, quiet, t = now()) {
  if (quiet && !urgent) return budgetRefusal(quiet.until - t, 'the fleet is quiet: urgent frames only', quiet);
  return null;
}

// A known sender's frame for a box whose mailbox said it is spent: refused
// (a Response) while the hold lasts, unless the sender may spend the box's
// reserve, whose own frames the mailbox counts and refuses itself
export function relayHeld(env, box, reserved, quiet, t = now()) {
  if (reserved) return null;
  const until = relayCountsFor(env).holds.get(box) ?? 0;
  if (until <= t) return null;
  const r = budgetRefusal(until - t, 'that box\'s relay budget is spent', quiet);
  r.headers.set(SPENT_HEADER, 'box');
  return r;
}

// whether `from` may send through the relay at all: this service, a device
// of a served account, a box of the fleet (the answers kept per isolate)
async function knownSender(env, from) {
  return from === env.WORKER_KEY || (await fleetSigners(env, from)).has(from) || Object.hasOwn(await fleetBoxes(env, from), from);
}

// whether a known sender may spend a box's reserve: a box of the fleet,
// this service, or a device of the fleet's owner (OWNER's signers, kept per
// isolate as the fleet's signers are)
const ownerCaches = new WeakMap();
async function reservedSender(env, from) {
  if (from === env.WORKER_KEY || Object.hasOwn(await fleetBoxes(env), from)) return true;
  const t = Date.now();
  const cached = ownerCaches.get(env);
  if (cached && t - cached.at <= 30_000) return cached.keys.has(from);
  const answer = await env.STORAGE.get(env.STORAGE.idFromName('fleet')).fetch('https://storage/internal/owner-signers', { method: 'POST' });
  const fresh = { at: t, keys: new Set(answer.status === 200 ? await answer.json() : []) };
  ownerCaches.set(env, fresh);
  return fresh.keys.has(from);
}

// A known sender's frame counted against its caps: refused (a Response)
// past them, else null. Called only once `from` is known (knownSender)
export function relayCount(env, from, quiet, t = now()) {
  const wait = relayTake(relayCountsFor(env).senders, `${quiet ? 'quiet:' : ''}${from}`, scaled(env, quiet ? RELAY_QUIET_FROM : RELAY_FROM), t);
  return wait > 0 ? budgetRefusal(wait, 'your relay budget is spent', quiet) : null;
}

// a box whose mailbox had no socket: answered for from here a while. Boxes
// of the fleet only (sending), so one entry a box
export function relayOff(off, box, t = now()) {
  const d = Math.floor(t / 86400);
  const was = off.get(box);
  const asked = was?.d === d ? was.asked + 1 : 1;
  off.set(box, { d, asked, on: false, until: t + (asked > RELAY_OFF_ASKS ? RELAY_OFF_LONG : RELAY_OFF) });
}
// a box whose mailbox has one: not asked about again until a frame fails
function relayOn(off, box, t) {
  const was = off.get(box);
  off.set(box, { d: was?.d ?? Math.floor(t / 86400), asked: was?.asked ?? 0, on: true, until: 0 });
}

// A frame of a box of 0.46, checked already: a Response when it goes no
// further (its box off, its sender's caps spent), else null, and counted
const RELAY_ASK = 5000;
export async function relayOldGate(env, box, from, t = now()) {
  const { off, asking } = relayCountsFor(env);
  const away = () => ((off.get(box)?.until ?? 0) > t ? text(502, 'that box is not connected') : null);
  if (away()) return away();
  if (off.get(box)?.on) return relayCountOld(env, from, t);
  const under = asking.get(box);
  if (under) {
    // whoever asks may be gone before its answer: then this one goes itself
    await Promise.race([under, new Promise((done) => setTimeout(done, RELAY_ASK))]);
    return away() ?? relayCountOld(env, from, t);
  }
  // counted and asking in one step, so of many at once one is
  const over = relayCountOld(env, from, t);
  if (over) return over;
  const ask = (async () => {
    const there = await object(env.MAILBOX, box).fetch('https://mailbox/connected', { method: 'POST' }).catch(() => null);
    if (there?.status === 502) relayOff(off, box, t);
    else if (there?.status === 200) relayOn(off, box, t);
  })();
  asking.set(box, ask);
  setTimeout(() => asking.get(box) === ask && asking.delete(box), RELAY_ASK);
  await ask;
  if (asking.get(box) === ask) asking.delete(box);
  return away();
}

// when boxes of 0.46 stop having caps of their own, in seconds: past already
// with RELAY_ALL_KNOW, never with no date set
function oldUntil(env) {
  if (env.RELAY_ALL_KNOW === '1') return 0;
  const at = Date.parse(env.RELAY_OLD_UNTIL ?? '') / 1000;
  return Number.isFinite(at) ? at : Infinity;
}

// the same for a box of 0.46 (RELAY_OLD)
export function relayCountOld(env, from, t = now()) {
  const wait = relayTake(relayCountsFor(env).senders, `old:${from}`, scaled(env, RELAY_OLD), t);
  return wait > 0 ? budgetRefusal(wait, 'your relay budget is spent') : null;
}

// whoever sends through the relay signs for a box of the fleet: the owner or
// one of its devices, another box, or this service. `peeked`: the request's
// parts as peekRequest read them already
export async function sending(box, frame, env, peeked = null) {
  if (!HEX64.test(box) || frame.length > MOST_FRAME) return false;
  try {
    if (!Object.hasOwn(await fleetBoxes(env, box), box)) return false;
    const { to, from, time, op, name } = peeked ?? (await peekRequest(frame));
    const allowed = from === env.WORKER_KEY || (await fleetSigners(env, from)).has(from)
      || Object.hasOwn(await fleetBoxes(env, from), from);
    if (to !== box || !allowed || Math.abs(now() - time) > SKEW) return false;
    return await policyFor(env, from, op, name);
  } catch {
    return false;
  }
}

// The live change feed's wakes (docs/design/feed.md, Away and push). A box
// sends a batch of wakes for devices that follow no box; a phone's goes to
// FCM as the same empty ping every time (with a member's preview, only that
// preview sealed to the phone's notify key), a computer's to its fallback
// socket as a signal sealed to it. Nothing about pushes is stored here: a
// phone's handle is its FCM token and notify key sealed under a key made
// from FCM_SERVICE_ACCOUNT, and only this Worker opens it, only to send.
export const FEED_SOCKET_CONTEXT = 'commonty feed socket v1\n';
export const MOST_WAKES = 500;
// one wake a device in this many seconds, whatever boxes ask
export const WAKE_EVERY = 30;
// a box's wakes an hour, at most
export const BOX_WAKES = 600;
const FCM_SCOPE = 'https://www.googleapis.com/auth/firebase.messaging';
const woken = new Map();
const boxWakes = new Map();
const fcmTokens = new WeakMap();

function serviceAccount(env) {
  try {
    const sa = JSON.parse(env.FCM_SERVICE_ACCOUNT ?? '');
    return typeof sa.private_key === 'string' && typeof sa.client_email === 'string' && typeof sa.project_id === 'string' ? sa : null;
  } catch {
    return null;
  }
}

async function handleKey(sa) {
  const ikm = await crypto.subtle.importKey('raw', encoder.encode(sa.private_key), 'HKDF', false, ['deriveKey']);
  return crypto.subtle.deriveKey(
    { name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(0), info: encoder.encode('commonty push handle v1') },
    ikm, { name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt'],
  );
}

// A handle carries the phone's FCM token and, when it has one, its notify
// key (docs/design/feed.md, Notify-only key), both under the Worker's key
export async function sealHandle(env, device, token, notify = '') {
  const sa = serviceAccount(env);
  if (!sa) return null;
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const plain = notify ? JSON.stringify({ t: token, n: notify }) : token;
  const ct = await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: unhex(device) }, await handleKey(sa), encoder.encode(plain));
  return hex(join(iv, new Uint8Array(ct)));
}

// the handle's token and notify key ('' for none); null for one that does not open
export async function openHandle(env, device, handle) {
  const sa = serviceAccount(env);
  if (!sa || !/^[0-9a-f]{58,2048}$/.test(handle)) return null;
  let plain;
  try {
    const b = unhex(handle);
    plain = decoder.decode(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: b.slice(0, 12), additionalData: unhex(device) }, await handleKey(sa), b.slice(12)));
  } catch {
    return null;
  }
  // an FCM token never starts with a brace; handles from before notify keys are the token alone
  if (!plain.startsWith('{')) return { token: plain, notify: '' };
  try {
    const { t, n } = JSON.parse(plain);
    return typeof t === 'string' && NOTIFY_KEY.test(n ?? '') ? { token: t, notify: n } : null;
  } catch {
    return null;
  }
}

// a notify key as a phone gives it: 65 bytes, uncompressed, in hex
export const NOTIFY_KEY = /^04[0-9a-f]{128}$/;
// a notify key that is a point of P-256, as the seal will import it
export async function notifyKeyOk(hexKey) {
  if (!NOTIFY_KEY.test(hexKey)) return false;
  try {
    await crypto.subtle.importKey('raw', unhex(hexKey), { name: 'ECDH', namedCurve: 'P-256' }, false, []);
    return true;
  } catch {
    return false;
  }
}

// a shared space's preview as a member's app sealed it (core/feed notify.rs MOST_NOTE)
export const MOST_NOTE = 768;

// A preview sealed to a phone's notify key (core/feed's notify.rs seals and
// opens the same way; workers/mail/push.js has the same): an ephemeral P-256
// key, ECDH, HKDF-SHA256 over both public keys and the label, AES-256-GCM
// under that once-used key
export async function sealNotify(to, label, plain) {
  const pair = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']);
  const eph = new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey));
  const them = await crypto.subtle.importKey('raw', to, { name: 'ECDH', namedCurve: 'P-256' }, false, []);
  const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: 'ECDH', public: them }, pair.privateKey, 256));
  const ikm = await crypto.subtle.importKey('raw', shared, 'HKDF', false, ['deriveKey']);
  const key = await crypto.subtle.deriveKey(
    { name: 'HKDF', hash: 'SHA-256', salt: join(eph, to), info: encoder.encode(`commonty notify v1 ${label}`) },
    ikm, { name: 'AES-GCM', length: 256 }, false, ['encrypt'],
  );
  const iv = new Uint8Array(12);
  return join(eph, new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: encoder.encode(label) }, key, plain)));
}

// an OAuth token for FCM, kept per isolate until a minute before it ends
async function fcmToken(env, sa) {
  const kept = fcmTokens.get(env);
  if (kept && kept.until > now() + 60) return kept.token;
  const pem = sa.private_key.replace(/-----[A-Z ]+-----/g, '').replace(/\s+/g, '');
  const der = Uint8Array.from(atob(pem), (c) => c.charCodeAt(0));
  const key = await crypto.subtle.importKey('pkcs8', der, { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' }, false, ['sign']);
  const at = now();
  const head = b64url(encoder.encode(JSON.stringify({ alg: 'RS256', typ: 'JWT' })));
  const claims = b64url(encoder.encode(JSON.stringify({ iss: sa.client_email, scope: FCM_SCOPE, aud: sa.token_uri ?? 'https://oauth2.googleapis.com/token', iat: at, exp: at + 3600 })));
  const sig = new Uint8Array(await crypto.subtle.sign('RSASSA-PKCS1-v1_5', key, encoder.encode(`${head}.${claims}`)));
  const answer = await fetch(sa.token_uri ?? 'https://oauth2.googleapis.com/token', {
    method: 'POST',
    headers: { 'content-type': 'application/x-www-form-urlencoded' },
    body: `grant_type=${encodeURIComponent('urn:ietf:params:oauth:grant-type:jwt-bearer')}&assertion=${head}.${claims}.${b64url(sig)}`,
  });
  if (answer.status !== 200) throw new Error(`FCM token: HTTP ${answer.status}`);
  const { access_token: token, expires_in: life } = await answer.json();
  fcmTokens.set(env, { token, until: at + Number(life ?? 3600) });
  return token;
}

// one ping: no title, no text, no space; the same byte every time, and with
// a preview only that preview sealed to the phone's notify key (`n`)
async function fcmPing(env, sa, token, sealedNote = null) {
  const data = sealedNote ? { w: '1', n: btoa(String.fromCharCode(...sealedNote)) } : { w: '1' };
  const answer = await fetch(`https://fcm.googleapis.com/v1/projects/${sa.project_id}/messages:send`, {
    method: 'POST',
    headers: { authorization: `Bearer ${await fcmToken(env, sa)}`, 'content-type': 'application/json' },
    body: JSON.stringify({ message: { token, data, android: { priority: 'HIGH', collapse_key: 'w', ttl: '3600s' } } }),
  });
  // a token Google no longer knows: the box drops the handle
  if (answer.status === 404 || answer.status === 400) return 'gone';
  return answer.status === 200 ? 'sent' : 'failed';
}

async function signedBy(body, context, allowed) {
  const { key, message, sig } = body ?? {};
  if (!HEX64.test(key ?? '') || typeof message !== 'string' || !/^[0-9a-f]{128}$/.test(sig ?? '') || message.length > 400_000) return null;
  if (!(await allowed(key))) return null;
  if (!(await verify(unhex(key), encoder.encode(`${context}${message}`), unhex(sig)))) return null;
  let msg;
  try {
    msg = JSON.parse(message);
  } catch {
    return null;
  }
  if (!Number.isSafeInteger(msg.at) || Math.abs(now() - msg.at) > SKEW) return null;
  return [key, msg];
}

// A phone's FCM token, signed by its device key (a device of an account this
// service knows), back as its handle
export async function pushHandle(body, env) {
  const got = await signedBy(body, 'commonty storage worker v1\n', async (k) => (await fleetSigners(env, k)).has(k));
  if (!got) return text(403, 'not a device of the fleet');
  const [device, msg] = got;
  if (msg.op !== 'push-handle' || typeof msg.token !== 'string' || msg.token.length < 20 || msg.token.length > 4096) return text(400, 'no token');
  // the phone's notify key, signed with the device key above: previews go
  // to it only while the device is the account's
  const notify = msg.notify ?? '';
  if (typeof notify !== 'string' || (notify && !(await notifyKeyOk(notify)))) return text(400, 'not a notify key');
  const handle = await sealHandle(env, device, msg.token, notify);
  if (!handle) return text(503, 'push is not set up');
  return json({ handle });
}

// A box's batch of wakes: each a device, its handle (or none) and the signal
// sealed to it. A device no account lists any more is woken by nobody.
export async function wakes(body, env) {
  const got = await signedBy(body, 'commonty storage worker v1\n', async (k) => Object.hasOwn(await fleetBoxes(env, k), k));
  if (!got) return text(403, 'not a box of the fleet');
  const [box, msg] = got;
  if (msg.op !== 'wake' || !Array.isArray(msg.items) || msg.items.length > MOST_WAKES) return text(400, 'no wakes');
  const t = now();
  const hour = Math.floor(t / 3600);
  const used = boxWakes.get(box);
  const count = used?.hour === hour ? used.count : 0;
  if (boxWakes.size > 10_000) boxWakes.clear();
  if (woken.size > 100_000) {
    for (const [d, at] of woken) if (t - at >= WAKE_EVERY) woken.delete(d);
  }
  const signers = await fleetSigners(env);
  const sa = serviceAccount(env);
  const out = { sent: 0, socket: 0, gone: [], skipped: 0 };
  let n = count;
  try {
    for (const item of msg.items) {
      const { device, push = '', sealed = '', note = '' } = item ?? {};
      if (!HEX64.test(device ?? '') || typeof push !== 'string' || typeof sealed !== 'string' || sealed.length > 512
        || typeof note !== 'string' || note.length > 2 * MOST_NOTE || !/^([0-9a-f]{2})*$/.test(note)) {
        out.skipped += 1;
        continue;
      }
      if (!signers.has(device) || n >= BOX_WAKES || (woken.has(device) && t - woken.get(device) < WAKE_EVERY)) {
        out.skipped += 1;
        continue;
      }
      n += 1;
      woken.set(device, t);
      // one bad item (a handle or preview that does not seal) fails only itself
      try {
        if (push) {
          const opened = await openHandle(env, device, push);
          if (!opened || !sa) {
            out.gone.push(device);
            continue;
          }
          // a preview goes only to the notify key the device itself signed for
          // this handle; this Worker never opens it
          const sealedNote = note && opened.notify ? await sealNotify(unhex(opened.notify), 'wake', unhex(note)) : null;
          if (sealedNote) out.previews = (out.previews ?? 0) + 1;
          const r = await fcmPing(env, sa, opened.token, sealedNote);
          if (r === 'sent') out.sent += 1;
          if (r === 'gone') out.gone.push(device);
        } else if (/^[0-9a-f]+$/.test(sealed)) {
          const answer = await object(env.MAILBOX, `feed:${device}`).fetch('https://mailbox/notify', { method: 'POST', body: unhex(sealed) });
          if (answer.status === 200) out.socket += 1;
        }
      } catch {
        out.skipped += 1;
      }
    }
  } finally {
    // counted whatever happened to the batch
    boxWakes.set(box, { hour, count: n });
  }
  return json(out);
}

// A device that reaches no box opens its fallback socket with a challenge
// this Worker issued a minute before (stateless: a MAC under a key from
// WORKER_SEED) and its device key's signature over this Worker's origin, the
// device and the challenge: a captured signature opens nothing elsewhere,
// and nothing here after the minute or twice (the object takes each
// challenge's time once)
export const CHALLENGE_FOR = 60;
async function challengeKey(env) {
  return crypto.subtle.importKey('raw', encoder.encode(`commonty feed challenge v1\n${env.WORKER_SEED ?? ''}`), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
}
async function challengeMac(env, at, r) {
  return hex(new Uint8Array(await crypto.subtle.sign('HMAC', await challengeKey(env), encoder.encode(`${at}.${r}`))));
}
export async function feedChallenge(env) {
  const at = now();
  const r = hex(crypto.getRandomValues(new Uint8Array(16)));
  return `${at}.${r}.${await challengeMac(env, at, r)}`;
}
export const feedSocketMessage = (origin, device, challenge) => `${FEED_SOCKET_CONTEXT}${origin}\n${device}\n${challenge}`;

// the device, and the challenge's time, or null
export async function feedConnecting(url, env) {
  const device = url.searchParams.get('device') ?? '';
  const challenge = url.searchParams.get('challenge') ?? '';
  const sig = url.searchParams.get('sig') ?? '';
  const m = /^(\d{1,12})\.([0-9a-f]{32})\.([0-9a-f]{64})$/.exec(challenge);
  if (!HEX64.test(device) || !m || !/^[0-9a-f]{128}$/.test(sig)) return null;
  const at = Number(m[1]);
  if (now() - at > CHALLENGE_FOR || at > now() + 5) return null;
  if ((await challengeMac(env, at, m[2])) !== m[3]) return null;
  if (!(await fleetSigners(env, device)).has(device)) return null;
  const origin = `https://${url.host}`;
  return (await verify(unhex(device), encoder.encode(feedSocketMessage(origin, device, challenge)), unhex(sig))) ? { device, at } : null;
}

const object = (space, name) => space.get(space.idFromName(name));

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;
    try {
      if (path === '/relay/connect') {
        if (request.headers.get('upgrade') !== 'websocket') return text(426, 'a WebSocket');
        const box = await connecting(url, env);
        if (!box) return text(403, 'not a box this service knows');
        try {
          await locate(box, request.cf, request.headers.get('cf-connecting-ip'), env);
        } catch (error) {
          console.error(error.stack ?? String(error));
        }
        const headers = new Headers(request.headers);
        headers.set('x-commonty-at', url.searchParams.get('at'));
        return object(env.MAILBOX, box).fetch('https://mailbox/connect', new Request(request, { headers }));
      }
      if (path === '/feed/socket') {
        if (request.headers.get('upgrade') !== 'websocket') return text(426, 'a WebSocket');
        const got = await feedConnecting(url, env);
        if (!got) return text(403, 'not a device of the fleet');
        const { device, at } = got;
        const headers = new Headers(request.headers);
        headers.set('x-commonty-at', String(at));
        return object(env.MAILBOX, `feed:${device}`).fetch('https://mailbox/connect', new Request(request, { headers }));
      }
      if (path === '/feed/challenge' && request.method === 'GET') return json({ challenge: await feedChallenge(env) });
      if (request.method !== 'POST') return text(404, 'not here');
      if (path === '/feed/wake' || path === '/feed/handle') {
        if (Number(request.headers.get('content-length') ?? 0) > 400_000) return text(413, 'too long');
        let body;
        try {
          body = JSON.parse(decoder.decode(await readUpTo(request.body, 400_000)));
        } catch {
          return text(400, 'not json');
        }
        return path === '/feed/wake' ? wakes(body, env) : pushHandle(body, env);
      }
      if (path.startsWith('/relay/send/')) {
        const box = path.slice('/relay/send/'.length);
        if (Number(request.headers.get('content-length') ?? 0) > MOST_FRAME) return text(413, 'too long');
        const t = now();
        const quiet = await fleetQuiet(env, t);
        const urgent = request.headers.get(URGENT_HEADER) === '1';
        const mayBeOld = !request.headers.has(URGENT_HEADER);
        // the cheap refusals first: nothing read, no object asked
        const gated = relayGate(env, box, urgent, quiet, t);
        if (gated && !mayBeOld) return gated;
        const frame = new Uint8Array(await request.arrayBuffer());
        let peeked;
        try {
          peeked = await peekRequest(frame);
        } catch {
          return text(403, 'not a signed request for a box of the fleet');
        }
        // counted only once the sender is one the fleet knows: a stranger's
        // key, made up per frame, is refused and never counted
        if (!(await knownSender(env, peeked.from))) return text(403, 'not a signed request for a box of the fleet');
        const old = mayBeOld && t < oldUntil(env) && Object.hasOwn(await fleetBoxes(env, peeked.from), peeked.from);
        if (gated && !old) return gated;
        const over = old ? null : relayCount(env, peeked.from, quiet, t);
        if (over) return over;
        const reserved = await reservedSender(env, peeked.from);
        const held = relayHeld(env, box, reserved, quiet, t);
        if (held) return held;
        if (!(await sending(box, frame, env, peeked))) return text(403, 'not a signed request for a box of the fleet');
        if (old) {
          const held = await relayOldGate(env, box, peeked.from, t);
          if (held) return held;
        }
        const headers = {
          [RELAYED_HEADER]: old ? 'old' : quiet ? 'quiet' : '1',
          [RELAY_FROM_HEADER]: peeked.from,
          [RELAY_CLASS_HEADER]: reserved ? 'reserved' : 'member',
        };
        const answer = await object(env.MAILBOX, box).fetch('https://mailbox/send', { method: 'POST', headers, body: frame });
        if (old && answer.status === 502) relayOff(relayCountsFor(env).off, box, t);
        if (answer.status === 429 && answer.headers.get(SPENT_HEADER) === 'box') relayHold(relayCountsFor(env).holds, box, t + (Number(answer.headers.get('retry-after')) || 60), t);
        return withBudget(answer, quiet);
      }
      if (path.startsWith('/storage/')) {
        // an account may be its whole chain, in hex; the rest is small. The
        // bytes read are counted, whatever the request says its length is
        const most = path === '/storage/account' ? MOST_ACCOUNT_BODY : 65536;
        if (Number(request.headers.get('content-length') ?? 0) > most) return text(413, 'too long');
        let raw;
        try {
          raw = await readUpTo(request.body, most);
        } catch {
          return text(413, 'too long');
        }
        const store = object(env.STORAGE, 'fleet');
        // an account goes on as its bytes, unhexed here: the object never
        // holds the hex or a JSON copy of a long chain
        if (path === '/storage/account') {
          const bytes = accountFromJson(raw);
          if (!bytes) return text(400, 'not an account');
          const answer = await store.fetch('https://storage/storage/account', {
            method: 'POST', headers: { 'content-type': 'application/octet-stream' }, body: bytes,
          });
          if (answer.status === 200) signerCaches.delete(env);
          return answer;
        }
        const body = decoder.decode(raw);
        // new record slots are counted per IPv4 address or IPv6 /56 (a keyed hash, as homes are)
        const headers = {};
        if (path === '/storage/mine-put') headers['x-commonty-from'] = (await addressTag(env, request.headers.get('cf-connecting-ip') ?? '')) ?? 'unknown';
        // where a bind came from: a box's relay is taken only at that address
        if (path === '/storage/bind') headers['x-commonty-ip'] = request.headers.get('cf-connecting-ip') ?? '';
        const answer = await store.fetch(`https://storage${path}`, { method: 'POST', headers, body });
        // the fleet's budget, said on every answer while it is quiet
        return withBudget(answer, await fleetQuiet(env));
      }
    } catch (error) {
      console.error(error.stack ?? String(error));
      return text(500, 'failed');
    }
    return text(404, 'not here');
  },
};
