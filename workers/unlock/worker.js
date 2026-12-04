// The unlock service (docs/design/os.md, Unlock): it keeps one half of each
// box's disk key, and gives it only to a request that box's TPM signed, from
// where the box last was or where the admin has approved since, and never
// while the box is marked stolen. A half is useless without its box's TPM.
//
// Which boxes exist, and every admin action, is a message signed with one of
// the admin's SSH keys, so this code never changes to add a box.
//
// Bindings: STATE, a KV namespace; ADMIN_KEYS, SSH public keys, one a line.
// KV: boxes {at, boxes: {name: key}}; share:<box>; home:<box> {ip, mac, asn, at};
// pending:<box> {ip, mac, asn, at}; approved:<box> {ip, mac, asn, asked, until}; stolen:<box>;
// seen:<box> the signed time of the last request a half was given to;
// done:<action>:<box> the same for the admin's actions.

const SKEW = 600;
const APPROVAL = 15 * 60;
// a box checks in every few minutes and the free plan counts writes: where it
// is gets written when that changes, and otherwise once in this long
const REFRESH = 24 * 60 * 60;
// a waiting box asks every half minute: that it waits is written when where it
// waits changes, and otherwise once in this long
const STILL_WAITING = 10 * 60;
const NAMESPACE = 'commonty-unlock';
const NAME = /^[a-z][a-z0-9-]{0,31}$/;
const MAC = /^[0-9a-f]{2}(:[0-9a-f]{2}){5}$/;
const SHARE = /^[0-9a-f]{64}$/;

const encoder = new TextEncoder();
const now = () => Math.floor(Date.now() / 1000);
const text = (status, body = '') => new Response(body, { status });
const fresh = (at) => Number.isInteger(at) && Math.abs(now() - at) <= SKEW;

function bytes(base64) {
  const plain = String(base64).replace(/-/g, '+').replace(/_/g, '/');
  return Uint8Array.from(atob(plain), (c) => c.charCodeAt(0));
}

function join(...parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

// an ECDSA integer, as the 32 bytes WebCrypto wants
function word(integer) {
  let i = 0;
  while (integer.length - i > 32 && integer[i] === 0) i += 1;
  const trimmed = integer.slice(i);
  if (trimmed.length > 32) throw new Error('not a signature');
  const out = new Uint8Array(32);
  out.set(trimmed, 32 - trimmed.length);
  return out;
}

// a TPM may give r and s as they are, or in DER
function rawSignature(signature) {
  if (signature.length === 64) return signature;
  if (signature[0] !== 0x30) throw new Error('not a signature');
  let i = 2;
  const part = () => {
    if (signature[i] !== 0x02) throw new Error('not a signature');
    const length = signature[i + 1];
    const value = signature.slice(i + 2, i + 2 + length);
    i += 2 + length;
    return word(value);
  };
  const r = part();
  return join(r, part());
}

export async function signedByBox(publicKey, message, signature) {
  try {
    const key = await crypto.subtle.importKey(
      'spki', bytes(publicKey), { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify'],
    );
    return await crypto.subtle.verify(
      { name: 'ECDSA', hash: 'SHA-256' }, key, rawSignature(bytes(signature)), encoder.encode(message),
    );
  } catch {
    return false;
  }
}

// An SSH file signature, as `ssh-keygen -Y sign` writes it (OpenSSH's
// PROTOCOL.sshsig), read strictly: the two kinds of key an admin has, and not
// a byte more or less than the format says. The mathematics is WebCrypto's.

// the length-prefixed strings SSH is made of
function reader(data) {
  let at = 0;
  const take = (n) => {
    if (n > data.length - at) throw new Error('cut short');
    at += n;
    return data.subarray(at - n, at);
  };
  const number = () => {
    const [a, b, c, d] = take(4);
    return ((a << 24) | (b << 16) | (c << 8) | d) >>> 0;
  };
  const end = () => {
    if (at !== data.length) throw new Error('more than the format says');
  };
  return { take, number, string: () => take(number()), end };
}

function sshString(value) {
  const length = new Uint8Array(4);
  new DataView(length.buffer).setUint32(0, value.length);
  return join(length, value);
}

const same = (found, expected) => {
  const wanted = encoder.encode(expected);
  return found.length === wanted.length && wanted.every((byte, i) => found[i] === byte);
};

// an SSH integer, positive and in its one proper form, as 32 bytes
function integer(value) {
  let digits = value;
  if (digits.length === 0 || digits[0] & 0x80) throw new Error('not a positive integer');
  if (digits[0] === 0) {
    if (digits.length < 2 || !(digits[1] & 0x80)) throw new Error('padded integer');
    digits = digits.subarray(1);
  }
  return word(digits);
}

// each kind of key: how to read it and its signatures, and how to check them
const KINDS = {
  'ssh-ed25519': {
    algorithm: { name: 'Ed25519' },
    key: (fields) => {
      const key = fields.string();
      if (key.length !== 32) throw new Error('not a key');
      return key;
    },
    signature: (value) => {
      if (value.length !== 64) throw new Error('not a signature');
      return value;
    },
  },
  'ecdsa-sha2-nistp256': {
    algorithm: { name: 'ECDSA', namedCurve: 'P-256', hash: 'SHA-256' },
    key: (fields) => {
      if (!same(fields.string(), 'nistp256')) throw new Error('another curve');
      const point = fields.string();
      if (point.length !== 65 || point[0] !== 4) throw new Error('not a key');
      return point;
    },
    signature: (value) => {
      const fields = reader(value);
      const r = integer(fields.string());
      const s = integer(fields.string());
      fields.end();
      return join(r, s);
    },
  },
};

const ARMOR = /^-----BEGIN SSH SIGNATURE-----\n([A-Za-z0-9+/=\n]+)\n-----END SSH SIGNATURE-----\n?$/;
const HASHES = { sha256: 'SHA-256', sha512: 'SHA-512' };

// Was `message` signed for `purpose` by one of these public keys
export async function signedByAdmin(keys, message, armored, purpose = NAMESPACE) {
  try {
    const body = ARMOR.exec(armored)[1];
    const file = reader(bytes(body.replace(/\n/g, '')));
    if (!same(file.take(6), 'SSHSIG') || file.number() !== 1) return false;
    const publicKey = file.string();
    const namespace = file.string();
    const reserved = file.string();
    const hashName = file.string();
    const signature = reader(file.string());
    file.end();
    // made for this service, and nothing else the same key signs
    if (!same(namespace, purpose) || reserved.length !== 0) return false;
    const hash = Object.keys(HASHES).find((name) => same(hashName, name));
    if (!hash) return false;

    // the signature names a key: it counts only if it is one of ours
    const given = btoa(String.fromCharCode(...publicKey));
    const trusted = keys.split('\n').map((line) => line.trim().split(/\s+/)).find((line) => line[1] === given);
    if (!trusted || !Object.hasOwn(KINDS, trusted[0])) return false;
    const [type] = trusted;
    const kind = KINDS[type];

    const fields = reader(publicKey);
    if (!same(fields.string(), type)) return false;
    const raw = kind.key(fields);
    fields.end();
    if (!same(signature.string(), type)) return false;
    const value = kind.signature(signature.string());
    signature.end();

    const digest = new Uint8Array(await crypto.subtle.digest(HASHES[hash], encoder.encode(message)));
    const signed = join(
      encoder.encode('SSHSIG'),
      sshString(namespace),
      sshString(reserved),
      sshString(hashName),
      sshString(digest),
    );
    const key = await crypto.subtle.importKey('raw', raw, kind.algorithm, false, ['verify']);
    return await crypto.subtle.verify(kind.algorithm, key, value, signed);
  } catch {
    return false;
  }
}

const read = async (env, key) => {
  const value = await env.STATE.get(key);
  return value === null ? null : JSON.parse(value);
};
const write = (env, key, value) => env.STATE.put(key, JSON.stringify(value));

// What a box asks, at boot and while running
// Where a request came from: the address and the internet provider as
// Cloudflare saw them, which the box cannot choose, and the router the box says
// it sees, which it can
const samePlace = (a, b) => a.ip === b.ip && a.mac === b.mac && a.asn === b.asn;

// Home is the same address; or, for an address the provider has since changed,
// the same router behind the same provider. The router alone says nothing: any
// router can be given another's address.
const isHome = (here, home) =>
  Boolean(here.ip) && here.ip === home.ip
    ? true
    : Boolean(here.mac) && here.mac === home.mac && here.asn !== null && here.asn === home.asn;

async function fromBox(env, path, body, { ip, asn }) {
  const { box, at, sig, mac = '', share } = body;
  const words = {
    '/api/unlock': 'unlock',
    '/api/unlock/checkin': 'unlock checkin',
    '/api/unlock/share': 'unlock share',
  }[path];
  const list = await read(env, 'boxes');
  if (typeof box !== 'string' || !NAME.test(box) || !list || !Object.hasOwn(list.boxes, box)) {
    return text(403, 'not a box I know');
  }
  const last = path === '/api/unlock/share' ? share : mac;
  const message = `commonty ${words} v1\0${box}\0${at}\0${last}`;
  if (!(await signedByBox(list.boxes[box], message, sig))) return text(403, 'not signed by that box');
  if (!fresh(at)) return text(403, 'stale');
  if (await env.STATE.get(`stolen:${box}`)) return text(403, 'marked stolen');
  const here = { ip, asn, mac: MAC.test(mac) ? mac : '', at };
  const home = await read(env, `home:${box}`);

  const kept = await env.STATE.get(`share:${box}`);
  if (path === '/api/unlock/checkin') {
    // a running box asks whether it could unlock if it restarted: only if a
    // half is kept for it (and it is not marked stolen, above)
    if (kept === null) return text(404, 'nothing kept');
    if (home && at <= home.at) return text(200);
    if (!home || !samePlace(home, here) || at - home.at >= REFRESH) {
      await write(env, `home:${box}`, here);
    }
    return text(200);
  }

  if (path === '/api/unlock/share') {
    if (!SHARE.test(share ?? '')) return text(400, 'not a half');
    if (kept !== null) return text(409, 'already kept');
    await env.STATE.put(`share:${box}`, share);
    // the router is not part of this request: the next check-in adds it
    await write(env, `home:${box}`, { ip, asn, mac: home?.mac ?? '', at });
    return text(200);
  }

  // a request that was once given the half is never given it again, nor is any
  // older one
  if (at <= ((await read(env, `seen:${box}`)) ?? 0)) return text(403, 'stale');
  if (kept === null) return text(404, 'nothing kept');
  const atHome = home && isHome(here, home);
  const approval = await read(env, `approved:${box}`);
  // asked after the request the admin saw and approved, from the same place
  const approved = approval && approval.until >= now() && at > approval.asked &&
    samePlace(approval, here);
  const waiting = await read(env, `pending:${box}`);
  if (!atHome && !approved) {
    if (!waiting || !samePlace(waiting, here) || at - waiting.at >= STILL_WAITING) {
      await write(env, `pending:${box}`, here);
    }
    return text(202, 'waiting for approval');
  }
  await write(env, `seen:${box}`, at);
  await write(env, `home:${box}`, here);
  if (approval) await env.STATE.delete(`approved:${box}`);
  if (waiting) await env.STATE.delete(`pending:${box}`);
  return text(200, kept);
}

// A message the admin signed: {at, ...}
async function signedMessage(env, body) {
  const { message, signature } = body;
  if (typeof message !== 'string' || !(await signedByAdmin(env.ADMIN_KEYS ?? '', message, String(signature)))) {
    return [null, text(403, 'not signed by an admin key')];
  }
  const parsed = JSON.parse(message);
  if (!fresh(parsed.at)) return [null, text(403, 'stale: check the clock, and sign again')];
  return [parsed, null];
}

// The whole list of boxes and their keys. A box whose key changed is a new
// box: what was kept for the old one goes.
async function putBoxes(env, body) {
  const [list, refused] = await signedMessage(env, body);
  if (refused) return refused;
  const { boxes, at } = list;
  if (!boxes || typeof boxes !== 'object' || !Object.entries(boxes).every(([n, k]) => NAME.test(n) && typeof k === 'string')) {
    return text(400, 'not a list of boxes');
  }
  const old = await read(env, 'boxes');
  if (old && at <= old.at) return text(409, 'the list kept is as new or newer');
  for (const [name, key] of Object.entries(old?.boxes ?? {})) {
    if (boxes[name] !== key) {
      for (const part of ['share', 'home', 'pending', 'approved', 'seen']) await env.STATE.delete(`${part}:${name}`);
    }
  }
  await write(env, 'boxes', { at, boxes });
  return text(200, `${Object.keys(boxes).length} boxes`);
}

async function admin(env, body) {
  const [order, refused] = await signedMessage(env, body);
  if (refused) return refused;
  const { action, box, at } = order;
  const list = await read(env, 'boxes');
  if (action === 'status') {
    const out = [];
    for (const name of Object.keys(list?.boxes ?? {}).sort()) {
      out.push({
        box: name,
        enrolled: (await env.STATE.get(`share:${name}`)) !== null,
        lastHome: (await read(env, `home:${name}`))?.at ?? null,
        waiting: await read(env, `pending:${name}`),
        stolen: Boolean(await env.STATE.get(`stolen:${name}`)),
      });
    }
    return text(200, JSON.stringify(out));
  }
  if (!['approve', 'stolen', 'found'].includes(action)) return text(400, 'no such action');
  if (!list || !Object.hasOwn(list.boxes, box)) return text(404, 'no such box');
  const done = `done:${action}:${box}`;
  if (at <= ((await read(env, done)) ?? 0)) return text(409, 'that order was already carried out');
  if (action === 'approve') {
    const waiting = await read(env, `pending:${box}`);
    if (!waiting) return text(409, 'that box is not waiting');
    await write(env, `approved:${box}`, {
      ip: waiting.ip, mac: waiting.mac, asn: waiting.asn, asked: waiting.at, until: now() + APPROVAL,
    });
  } else if (action === 'stolen') {
    await env.STATE.put(`stolen:${box}`, '1');
    await env.STATE.delete(`approved:${box}`);
  } else {
    await env.STATE.delete(`stolen:${box}`);
  }
  await write(env, done, at);
  return text(200);
}

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    if (request.method !== 'POST') return text(404, 'not here');
    if (Number(request.headers.get('content-length') ?? 0) > 65536) return text(413, 'too long');
    let body;
    try {
      body = await request.json();
    } catch {
      return text(400, 'not json');
    }
    try {
      if (path === '/api/boxes') return await putBoxes(env, body);
      if (path === '/api/admin') return await admin(env, body);
      if (['/api/unlock', '/api/unlock/checkin', '/api/unlock/share'].includes(path)) {
        // set by Cloudflare on every request: a caller cannot name its own
        const from = { ip: request.headers.get('cf-connecting-ip') ?? '', asn: request.cf?.asn ?? null };
        return await fromBox(env, path, body, from);
      }
    } catch (error) {
      console.error(error.stack ?? String(error));
      return text(500, 'failed');
    }
    return text(404, 'not here');
  },
};
