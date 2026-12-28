// Opens a link (docs/design/links.md, core/links/src/link.rs and seal.rs):
// the keys from the part after the #, which is sent to nobody, and the sealed
// bytes, opened here with what the browser itself has. No library.
"use strict";

const VERSION = 1, ROUNDS = 600_000; // the version says the rounds, never a box
export const SEGMENT = 256 * 1024;
const TAG = 16;
const MOST = 4 << 20; // what one answer has at most
const STEP = 4096, MOST_LIST = 16 << 20; // the list is a multiple of the first, and no longer than the other
const AT_ONCE = 8; // segments in one question
const words = new TextEncoder();
export const hex = (b) => Array.from(new Uint8Array(b), (x) => x.toString(16).padStart(2, "0")).join("");
export const unhex = (s) => Uint8Array.from(s.match(/../g) ?? [], (x) => parseInt(x, 16));
export const joined = (...all) => {
  const out = new Uint8Array(all.reduce((n, b) => n + b.byteLength, 0));
  let at = 0;
  for (const b of all) { out.set(new Uint8Array(b.buffer ?? b, b.byteOffset ?? 0, b.byteLength), at); at += b.byteLength; }
  return out;
};

export class Gone extends Error {} // never made, ended, past its end: all alike
export class Locked extends Error {} // a password is asked for, and this is not it
export class Damaged extends Error {} // not what was sealed
export class Newer extends Error {} // a link of a version made after this page
export class Later extends Error { constructor(seconds) { super("later"); this.seconds = seconds; } }

// the link in what stands after the #, or null
export function read(hash) {
  const text = hash.replace(/^#/, "");
  if (!/^[A-Za-z0-9_-]{44}$/.test(text)) return null;
  const all = Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
  if (all[0] !== VERSION) throw new Newer("newer");
  return { secret: all.slice(1) };
}

async function derived(from, what) {
  const key = await crypto.subtle.importKey("raw", from, "HKDF", false, ["deriveBits"]);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(0), info: words.encode(`commonty link v1 ${what}`) }, key, 256));
}

export async function keys({ secret }, password = null) {
  const id = await derived(secret, "id");
  if (password === null) return { id, list: await derived(secret, "list"), proof: null };
  const typed = await crypto.subtle.importKey("raw", words.encode(password.normalize("NFC")), "PBKDF2", false, ["deriveBits"]);
  const stretched = await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt: await derived(secret, "password salt"), iterations: ROUNDS }, typed, 256);
  const both = joined(secret, stretched);
  return { id, list: await derived(both, "list with password"), proof: await derived(both, "proof") };
}

const opener = (key) => crypto.subtle.importKey("raw", key, "AES-GCM", false, ["decrypt"]);
async function open(key, iv, additionalData, sealed) {
  try { return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv, additionalData }, key, sealed)); } catch { throw new Damaged("damaged"); }
}

export async function openList(sealed, { id, list }) {
  const plain = await open(await opener(list), sealed.subarray(0, 12), joined(words.encode("commonty link list v1"), id), sealed.subarray(12));
  return JSON.parse(new TextDecoder().decode(plain));
}

// how much of a part is here, told as it comes
export const far = (part, told) => { let n = 0; return (more) => { n += more; told(Math.min(part.size, n)); }; };

const segments = (size) => Math.max(1, Math.ceil(size / SEGMENT));
// a segment's place and whether it is the last are in its nonce
export async function openSegment(key, size, n, sealed) {
  const iv = new Uint8Array(12);
  new DataView(iv.buffer).setUint32(7, n);
  iv[11] = n + 1 === segments(size) ? 1 : 0;
  return open(key, iv, words.encode("commonty link part v1"), sealed);
}

export const wait = (ms, signal) => new Promise((done, stop) => {
  signal?.throwIfAborted();
  const t = setTimeout(done, ms);
  signal?.addEventListener("abort", () => { clearTimeout(t); stop(signal.reason); }, { once: true });
});

// an answer as it comes (Safari cannot go through one with for await)
async function* parts(body) {
  const from = body.getReader();
  for (let r = await from.read(); !r.done; r = await from.read()) yield r.value;
}

// One link open: asks its box, again and again where that helps
export class Opened {
  constructor(link, ask = fetch.bind(globalThis)) { this.opening = null; this.link = link; this.ask = ask; this.opened = new Map(); }

  // `came`: how many more bytes are here, as they come; fewer again when an
  // answer was cut short
  async pull(pack, from, to, signal, told, came) {
    const { id, proof } = this.keys;
    const path = `/v1/packs/${hex(id)}/${pack}?from=${from}&to=${to}`;
    for (let tries = 0; ; tries++) {
      signal?.throwIfAborted();
      let pause = Math.min(15, 2 ** tries), r = null, n = 0;
      try {
        r = await this.ask(path, { signal, cache: "no-store", credentials: "omit", redirect: "error", headers: { ...(proof && { "link-proof": hex(proof) }), ...(this.opening && { "link-opening": this.opening }) } });
        if (r.ok) {
          told?.(Number(r.headers.get("link-length")));
          if (!came || !r.body) return new Uint8Array(await r.arrayBuffer());
          const got = [];
          for await (const b of parts(r.body)) { got.push(b); n += b.length; came(b.length); }
          return joined(...got);
        }
      } catch (e) {
        if (n) came(-n);
        // the network, or an answer cut short
        if (signal?.aborted || tries >= 8) throw e;
      }
      if (r?.status === 404) throw new Gone("gone");
      if (r?.status === 401) throw new Locked("locked");
      if (r?.status === 429) {
        pause = Number(r.headers.get("retry-after")) || 5;
        if (pause > 60) throw new Later(pause);
      } else if (r && tries >= 8) throw new Error("no answer");
      await wait(pause * 1000, signal);
    }
  }

  // of a link that opens so many times: this is one of them, and the box gives
  // what it holds to this number again for a while
  open() { this.opening ??= hex(crypto.getRandomValues(new Uint8Array(32))); }

  // What is shared: throws Locked until the password is right
  async list(password = null) {
    this.keys = await keys(this.link, password);
    return this.again();
  }

  // the list as it is now
  async again() {
    // changed while it was read in parts, it is read again
    for (let tries = 0; ; tries++) {
      let length = STEP;
      const got = [await this.pull("list", 0, STEP, null, (n) => { length = Math.min(n, MOST_LIST); })];
      try {
        for (let at = STEP; at < length; at += MOST) got.push(await this.pull("list", at, Math.min(length, at + MOST)));
        return await openList(joined(...got), this.keys);
      } catch (e) { if (tries >= 2 || !(e instanceof Damaged || e instanceof Gone)) throw e; }
    }
  }

  key(part) {
    let key = this.opened.get(part.key);
    if (!key) this.opened.set(part.key, key = opener(unhex(part.key)));
    return key;
  }

  // the plain bytes of `count` segments from `first`
  async run(part, first, count, signal, came) {
    const step = SEGMENT + TAG, all = segments(part.size), end = Math.min(all, first + count);
    const whole = part.size + all * TAG;
    const sealed = await this.pull(part.pack, part.at + first * step, part.at + Math.min(end * step, whole), signal, null, came);
    const key = await this.key(part);
    return joined(...await Promise.all(Array.from({ length: end - first }, (_, i) => openSegment(key, part.size, first + i, sealed.subarray(i * step, (i + 1) * step)))));
  }

  // the plain bytes from..to, or fewer: at least one, for what plays
  async bytes(part, from, to, signal) {
    const first = Math.floor(from / SEGMENT), count = Math.min(AT_ONCE, Math.ceil(to / SEGMENT) - first);
    const got = await this.run(part, first, count, signal);
    return got.subarray(from - first * SEGMENT, to - first * SEGMENT);
  }

  // all of it, piece after piece, the next one fetched meanwhile
  async *pieces(part, signal, came) {
    const all = segments(part.size);
    const ask = (n) => { if (n >= all) return null; const p = this.run(part, n, AT_ONCE, signal, came); p.catch(() => { /* said when it is waited for */ }); return p; };
    let now = ask(0), next = ask(AT_ONCE);
    for (let n = AT_ONCE; now; n += AT_ONCE) {
      yield await now;
      [now, next] = [next, ask(n + AT_ONCE)];
    }
  }

  async whole(part, signal, told) {
    const got = [];
    for await (const piece of this.pieces(part, signal, told && far(part, told))) got.push(piece);
    return got;
  }
}
