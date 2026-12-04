// Cloudflare's sender checks, believed only under Cloudflare's signature
// (docs/design/email.md, Reading: the Worker labels, the app filters).
//
// Email Routing seals what its MX found (SPF, DKIM, DMARC) into an ARC set
// (RFC 8617): ARC-Authentication-Results, an ARC-Message-Signature over this
// message's headers and body, and an ARC-Seal over the ARC headers, both by
// ARC_DOMAIN (email.cloudflare.net) with a key it publishes in DNS. The
// newest set counts only when:
//
// - its seal verifies, and its time is within the last FRESH seconds;
// - its message signature verifies over this message's headers (From
//   among them) and its body hash is this body's;
// - its results name this message's From domain (dmarc header.from) and
//   this envelope sender (spf smtp.mailfrom), when they give them.
//
// Anything else leaves every check "unverified", never "pass": a sender's
// own Authentication-Results, a genuine set copied from another message, a
// stale one. Only relaxed canonicalization and rsa-sha256 are read, as
// Email Routing writes them.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export const ARC_DOMAIN = 'email.cloudflare.net';
export const TRUSTED_AUTHSERV = 'mx.cloudflare.net';
// a seal older than this is not taken: a set is made as the message arrives
export const FRESH = 6 * 60 * 60;
const AHEAD = 5 * 60;
export const UNVERIFIED = Object.freeze({ spf: 'unverified', dkim: 'unverified', dmarc: 'unverified' });
const ARC_NAMES = ['arc-authentication-results', 'arc-message-signature', 'arc-seal'];
const MOST_ARC = 50;

// ---- SHA-256 that takes a body as it streams (FIPS 180-4)

const K256 = Uint32Array.of(
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
);

export class Sha256 {
  constructor() {
    this.h = Uint32Array.of(0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19);
    this.block = new Uint8Array(64);
    this.fill = 0;
    this.length = 0;
    this.w = new Uint32Array(64);
  }

  compress(b, at) {
    const w = this.w;
    for (let i = 0; i < 16; i += 1) w[i] = (b[at + 4 * i] << 24) | (b[at + 4 * i + 1] << 16) | (b[at + 4 * i + 2] << 8) | b[at + 4 * i + 3];
    for (let i = 16; i < 64; i += 1) {
      const x = w[i - 15];
      const y = w[i - 2];
      const s0 = ((x >>> 7) | (x << 25)) ^ ((x >>> 18) | (x << 14)) ^ (x >>> 3);
      const s1 = ((y >>> 17) | (y << 15)) ^ ((y >>> 19) | (y << 13)) ^ (y >>> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0;
    }
    let [a, bb, c, d, e, f, g, h] = this.h;
    for (let i = 0; i < 64; i += 1) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const t1 = (h + S1 + ((e & f) ^ (~e & g)) + K256[i] + w[i]) | 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const t2 = (S0 + ((a & bb) ^ (a & c) ^ (bb & c))) | 0;
      h = g;
      g = f;
      f = e;
      e = (d + t1) | 0;
      d = c;
      c = bb;
      bb = a;
      a = (t1 + t2) | 0;
    }
    const s = this.h;
    s[0] += a; s[1] += bb; s[2] += c; s[3] += d; s[4] += e; s[5] += f; s[6] += g; s[7] += h;
  }

  update(bytes) {
    this.length += bytes.length;
    let at = 0;
    if (this.fill) {
      const n = Math.min(64 - this.fill, bytes.length);
      this.block.set(bytes.subarray(0, n), this.fill);
      this.fill += n;
      at = n;
      if (this.fill < 64) return this;
      this.compress(this.block, 0);
      this.fill = 0;
    }
    for (; at + 64 <= bytes.length; at += 64) this.compress(bytes, at);
    this.block.set(bytes.subarray(at), 0);
    this.fill = bytes.length - at;
    return this;
  }

  digest() {
    const bits = this.length * 8;
    const pad = new Uint8Array(((this.fill < 56 ? 56 : 120) - this.fill) + 8);
    pad[0] = 0x80;
    const v = new DataView(pad.buffer);
    v.setUint32(pad.length - 8, Math.floor(bits / 0x100000000));
    v.setUint32(pad.length - 4, bits >>> 0);
    this.update(pad);
    const out = new Uint8Array(32);
    const o = new DataView(out.buffer);
    for (let i = 0; i < 8; i += 1) o.setUint32(i * 4, this.h[i]);
    return out;
  }
}

// ---- DKIM's relaxed body canonicalization (RFC 6376 3.4.4), as the body
// streams in: whitespace runs to one space, none at a line's end, no empty
// lines at the end, every line ending CRLF

export class RelaxedBody {
  constructor() {
    this.hash = new Sha256();
    this.out = new Uint8Array(64 * 1024);
    this.n = 0;
    this.empties = 0;
    this.started = false;
    this.space = false;
    this.cr = false;
  }

  emit(b) {
    this.out[this.n] = b;
    this.n += 1;
    if (this.n === this.out.length) this.flush();
  }

  flush() {
    this.hash.update(this.out.subarray(0, this.n));
    this.n = 0;
  }

  byte(b) {
    if (b === 0x20 || b === 0x09) {
      this.space = true;
      return;
    }
    if (!this.started) {
      for (; this.empties > 0; this.empties -= 1) {
        this.emit(13);
        this.emit(10);
      }
      this.started = true;
    }
    if (this.space) this.emit(0x20);
    this.space = false;
    this.emit(b);
  }

  lineEnd() {
    if (this.started) {
      this.emit(13);
      this.emit(10);
    } else {
      this.empties += 1;
    }
    this.started = false;
    this.space = false;
  }

  update(bytes) {
    for (let i = 0; i < bytes.length; i += 1) {
      const b = bytes[i];
      if (this.cr) {
        this.cr = false;
        if (b === 10) {
          this.lineEnd();
          continue;
        }
        this.byte(13);
      }
      if (b === 13) this.cr = true;
      else if (b === 10) this.lineEnd();
      else this.byte(b);
    }
  }

  digest() {
    if (this.cr) this.byte(13);
    this.cr = false;
    if (this.started) this.lineEnd();
    this.flush();
    return this.hash.digest();
  }
}

// ---- headers

// Header text is read byte for byte (latin1), so what is signed, checked and
// shown is the same bytes; display values are decoded as UTF-8 afterwards.
export const latin1 = (bytes) => {
  let out = '';
  for (let i = 0; i < bytes.length; i += 8192) out += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return out;
};
export const latin1Bytes = (str) => Uint8Array.from(str, (c) => c.charCodeAt(0) & 0xff);
export const utf8 = (str) => decoder.decode(latin1Bytes(str));

// The header block of a raw message (up to and including its empty line),
// strictly: every line ends one way (all CRLF or all LF), no other CR, every
// field "name: value" with a printable name, continuations only after a
// field. Unfolded, topmost first. Anything else: null, malformed.
export function parseHead(bytes) {
  const text = latin1(bytes);
  const crlf = /^[^\n]*\r\n/.test(text);
  const lines = text.split(crlf ? '\r\n' : '\n');
  // the empty line ends the block: the last two entries are '' and ''
  if (lines.length < 3 || lines[lines.length - 1] !== '' || lines[lines.length - 2] !== '') return null;
  lines.length -= 2;
  const out = [];
  for (const line of lines) {
    if (line.includes('\r') || line.includes('\n') || line.includes('\0')) return null;
    if (/^[ \t]/.test(line)) {
      if (!out.length) return null;
      out[out.length - 1][1] += ` ${line}`;
      continue;
    }
    const at = line.indexOf(':');
    if (at < 1 || !/^[!-9;-~]+$/.test(line.slice(0, at))) return null;
    out.push([line.slice(0, at), line.slice(at + 1)]);
  }
  return out;
}

// lenient, for tests and tools: the fields of a head, or of the start of a message
export function headerFields(head) {
  const b = typeof head === 'string' ? latin1Bytes(head) : head;
  const at = bodyStart(b);
  return parseHead(at >= 0 ? b.subarray(0, at) : b) ?? [];
}

// where the body starts: after the first empty line, or -1
export function bodyStart(bytes) {
  for (let i = 0; i < bytes.length; i += 1) {
    if (bytes[i] !== 10) continue;
    if (bytes[i + 1] === 10) return i + 2;
    if (bytes[i + 1] === 13 && bytes[i + 2] === 10) return i + 3;
  }
  return -1;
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

// a signature header with its b= value emptied, canonicalized
const withoutB = (name, value) => relaxed(name, value).replace(/(:|;)(\s*b\s*=)[^;]*/, '$1$2').trimEnd();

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
    for (const n of ARC_NAMES) lines.push(i === top && n === 'arc-seal' ? withoutB(...set[n]) : relaxed(...set[n]));
  }
  return lines.join('\r\n');
}

// what an ARC-Message-Signature signs (RFC 6376 3.7, RFC 8617 4.1.2): the
// headers h= names, each name taking its instances from the bottom up, then
// the signature itself with b= empty
export function amsInput(fields, ams, h) {
  const used = new Set();
  const lines = [];
  for (const want of h.split(':').map((x) => x.trim().toLowerCase()).filter(Boolean)) {
    for (let i = fields.length - 1; i >= 0; i -= 1) {
      if (used.has(i) || fields[i][0].trim().toLowerCase() !== want) continue;
      used.add(i);
      lines.push(`${relaxed(...fields[i])}\r\n`);
      break;
    }
  }
  return lines.join('') + withoutB(...ams);
}

const b64 = (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));
const b64of = (bytes) => btoa(String.fromCharCode(...bytes));

async function rsaVerify(der, sig, data) {
  try {
    const key = await crypto.subtle.importKey('spki', der, { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' }, false, ['verify']);
    return await crypto.subtle.verify('RSASSA-PKCS1-v1_5', key, b64(sig), latin1Bytes(data));
  } catch {
    return false;
  }
}

const ours = (tags) => tags && tags.get('a') === 'rsa-sha256' && (tags.get('d') ?? '').toLowerCase() === ARC_DOMAIN
  && /^[A-Za-z0-9._-]{1,63}$/.test(tags.get('s') ?? '');

// The newest ARC set's results when it is Cloudflare's, for this message,
// and fresh; null otherwise. keyFor(selector) gives the key's DER (SPKI).
// `bodyHash`: this message's body, canonicalized relaxed and hashed.
export async function sealedResults({ fields, bodyHash, now, keyFor }) {
  const arc = arcSets(fields);
  if (!arc) return null;
  const set = arc.sets.get(arc.top);
  const seal = tagList(set['arc-seal'][1]);
  const ams = tagList(set['arc-message-signature'][1]);
  if (!ours(seal) || !ours(ams)) return null;
  if (!(arc.top === 1 ? seal.get('cv') === 'none' : seal.get('cv') === 'pass')) return null;
  const t = Number(seal.get('t'));
  if (!Number.isSafeInteger(t) || t < now - FRESH || t > now + AHEAD) return null;
  if (ams.has('t') && !(Number(ams.get('t')) >= now - FRESH && Number(ams.get('t')) <= now + AHEAD)) return null;
  if (ams.get('c') !== 'relaxed/relaxed' || ams.has('l')) return null;
  const h = ams.get('h') ?? '';
  if (!h.split(':').some((x) => x.trim().toLowerCase() === 'from')) return null;
  if (!bodyHash || ams.get('bh') !== b64of(bodyHash)) return null;
  const sealKey = await keyFor(seal.get('s'));
  const amsKey = ams.get('s') === seal.get('s') ? sealKey : await keyFor(ams.get('s'));
  if (!sealKey || !amsKey) return null;
  if (!(await rsaVerify(sealKey, seal.get('b'), arcSealInput(arc)))) return null;
  // the message's own headers: ARC headers are not what a message signature covers
  const plain = fields.filter(([n]) => !ARC_NAMES.includes(n.trim().toLowerCase()));
  if (!(await rsaVerify(amsKey, ams.get('b'), amsInput(plain, set['arc-message-signature'], h)))) return null;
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

const prop = (rest, name) => new RegExp(`(?:^|\\s)${name.replace('.', '\\.')}\\s*=\\s*("[^"]*"|[^\\s;]+)`, 'i').exec(rest)?.[1]?.replace(/"/g, '').toLowerCase() ?? null;
const domainOf = (address) => {
  const a = String(address ?? '').toLowerCase();
  return a.includes('@') ? a.slice(a.lastIndexOf('@') + 1) : a;
};

const ADDRESS = /^[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]{1,64}@[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+$/;

// The one From of a header block: its value as written, and the single
// plain address in it, from "address" or "display name <address>". Two From
// fields, two addresses, a group, a quoted or encoded address, or a display
// name holding '@', '<' or '>' (a name made to look like an address): null.
export function fromOf(fields) {
  const froms = fields.filter(([n]) => n.toLowerCase() === 'from');
  if (froms.length !== 1) return null;
  const value = froms[0][1].replace(/[ \t]+/g, ' ').trim();
  const m = /^(?:("[^"\\@<>]*"|[^<>@,;:"\\]*?)\s*<([^<>\s]+)>|([^<>\s,;:"\\]+))$/.exec(value);
  if (!m) return null;
  const address = (m[2] ?? m[3]).toLowerCase();
  if (!ADDRESS.test(address) || address.includes('=?')) return null;
  return { value, address };
}

// The labels from verified results, for this message: each method's result
// at the start of its own resinfo. SPF is the envelope sender's (smtp.mailfrom)
// when a HELO check stands beside it; a method given twice otherwise is
// "unverified". Results about another From domain or envelope sender are
// another message's: all "unverified".
export function readResults(value, { from = null, sender = null } = {}) {
  const parts = value === null ? null : resinfos(value);
  if (!parts || (parts.shift() ?? '').split(' ')[0].toLowerCase() !== TRUSTED_AUTHSERV) return { ...UNVERIFIED };
  const found = { spf: [], dkim: [], dmarc: [] };
  for (const p of parts) {
    const m = /^([A-Za-z0-9_-]+)(?:\/\d+)?\s*=\s*([A-Za-z]+)(?:\s|$)/.exec(p);
    if (m && Object.hasOwn(found, m[1].toLowerCase())) found[m[1].toLowerCase()].push({ result: m[2].toLowerCase(), rest: p });
  }
  // every header.from the results give is this From's domain, and they give one
  const headerFroms = parts.map((p) => prop(p, 'header.from')).filter((x) => x !== null);
  if (from !== null && (!headerFroms.length || headerFroms.some((hf) => hf !== domainOf(from)))) return { ...UNVERIFIED };
  for (const r of found.spf) {
    const mf = prop(r.rest, 'smtp.mailfrom');
    if (sender !== null && mf !== null && mf !== String(sender).toLowerCase() && mf !== domainOf(sender)) return { ...UNVERIFIED };
  }
  const pick = (list) => (list.length === 0 ? 'none' : list.length === 1 ? list[0].result : 'unverified');
  const mailfrom = found.spf.filter((r) => prop(r.rest, 'smtp.mailfrom') !== null);
  const out = { spf: found.spf.length > 1 ? pick(mailfrom) : pick(found.spf), dkim: pick(found.dkim), dmarc: pick(found.dmarc) };
  // a result that does not say whose it is says nothing about this message
  if (found.spf.length && !mailfrom.length) out.spf = 'unverified';
  if (found.dmarc.some((r) => prop(r.rest, 'header.from') === null)) out.dmarc = 'unverified';
  return out;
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

// The checks for one message: its header fields (parseHead), the From
// address the inbox will show (fromOf of the same fields), its body's
// relaxed hash, the envelope sender Email Routing gave.
export async function senderChecks({ fields, address, bodyHash, sender, now, keyFor }) {
  if (!fields || !address) return { ...UNVERIFIED };
  const from = fromOf(fields);
  if (!from || from.address !== address) return { ...UNVERIFIED };
  const results = await sealedResults({ fields, bodyHash, now, keyFor });
  return readResults(results, { from: address, sender });
}
