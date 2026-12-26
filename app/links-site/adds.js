// Adds a file through a link (docs/design/links.md, core/links/src/added.rs):
// sealed here to a key only the link's owner has the other half of, and sent
// piece by piece. No box can read it, nor anyone else who has the link
"use strict";

import { Gone, Later, Locked, joined, hex, unhex, wait } from "./opens.js";

const SEGMENT = 256 * 1024, TAG = 16, NAME = 1024;
const LEAST = 1 << 20, MOST = 4 << 20; // how much goes at once: more while that is quick
const words = new TextEncoder();

export class Full extends Error {} // no room there now
export class TooLarge extends Error {}

// a name of at most this many bytes with its ending: the seal has room for no more
function shortened(name) {
  const dot = name.lastIndexOf("."), end = dot > 0 && name.length - dot <= 20 ? name.slice(dot) : "";
  let stem = end ? name.slice(0, dot) : name;
  while (words.encode(JSON.stringify({ name: stem + end })).length > NAME) stem = Array.from(stem).slice(0, -1).join("");
  return stem + end;
}

// `own`: a key pair made for this one file; a test gives its own
export async function sealer(adds, id, file, own = null) {
  const curve = { name: "ECDH", namedCurve: "P-256" };
  own ??= await crypto.subtle.generateKey(curve, false, ["deriveBits"]);
  const to = unhex(adds.to), from = new Uint8Array(await crypto.subtle.exportKey("raw", own.publicKey));
  const owner = await crypto.subtle.importKey("raw", to, curve, false, []);
  const shared = await crypto.subtle.importKey("raw", await crypto.subtle.deriveBits({ name: "ECDH", public: owner }, own.privateKey, 256), "HKDF", false, ["deriveKey"]);
  const key = (what) => crypto.subtle.deriveKey({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(0), info: joined(words.encode(`commonty link added v1 ${what}\0`), id, from, to) }, shared, { name: "AES-GCM", length: 256 }, false, ["encrypt"]);
  const seal = async (k, iv, aad, plain) => new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: words.encode(aad) }, k, plain));
  const name = new Uint8Array(NAME).fill(32); // spaces after a JSON text mean nothing
  name.set(words.encode(JSON.stringify({ name: shortened(file.name) })));
  const head = joined(from, await seal(await key("name"), new Uint8Array(12), "commonty link added name v1", name));
  const body = await key("file"), all = Math.max(1, Math.ceil(file.size / SEGMENT)), step = SEGMENT + TAG;
  const segment = async (n) => {
    const iv = new Uint8Array(12);
    new DataView(iv.buffer).setUint32(7, n);
    iv[11] = n + 1 === all ? 1 : 0;
    return seal(body, iv, "commonty link part v1", await file.slice(n * SEGMENT, (n + 1) * SEGMENT).arrayBuffer());
  };
  const length = head.length + file.size + all * TAG;
  // the sealed bytes from..to. The same ones each time: a file that changed
  // meanwhile is one the browser does not read
  const bytes = async (at, end) => {
    const out = at < head.length ? [head.subarray(at, end)] : [];
    const a = Math.max(0, at - head.length), b = end - head.length;
    if (b > 0) {
      const first = Math.floor(a / step), last = Math.ceil(b / step);
      const got = joined(...await Promise.all(Array.from({ length: last - first }, (_, i) => segment(first + i))));
      out.push(got.subarray(a - first * step, b - first * step));
    }
    return joined(...out);
  };
  return { length, bytes };
}

// one file, whole or not at all: `told` hears how much of it is there
export async function add(opened, adds, file, signal, told) {
  if (file.size > adds.most) throw new TooLarge("too large");
  const { id, proof } = opened.keys;
  const { length, bytes } = await sealer(adds, id, file);
  const path = `/v1/added/${hex(id)}/${hex(crypto.getRandomValues(new Uint8Array(32)))}`;
  let at = 0, step = LEAST, piece = null, tries = 0;
  while (at < length) {
    signal.throwIfAborted();
    const end = Math.min(length, at + step);
    piece ??= await bytes(at, end);
    let r = null, pause = Math.min(15, 2 ** tries);
    const began = performance.now();
    try {
      r = await opened.ask(`${path}?at=${at}&of=${length}`, { method: "PUT", body: piece, signal, cache: "no-store", credentials: "omit", redirect: "error", headers: proof ? { "link-proof": hex(proof) } : {} });
    } catch (e) { if (signal.aborted || tries >= 8) throw e; }
    const have = Number(r?.headers.get("link-have"));
    if (r?.ok || r?.status === 409) {
      // what is there already is said: it goes on from that
      if (!Number.isSafeInteger(have) || have < 0 || have > length || (r.status === 409 && ++tries > 8)) throw new Error("no answer");
      if (r.ok) { tries = 0; const took = performance.now() - began; step = took < 2000 ? Math.min(MOST, step * 2) : took > 8000 ? Math.max(LEAST / 4, step / 2) : step; }
      at = have;
      piece = null;
      told?.(Math.floor((file.size * at) / length));
      continue;
    }
    if (r?.status === 404) throw new Gone("gone");
    if (r?.status === 401) throw new Locked("locked");
    if (r?.status === 413) throw new TooLarge("too large");
    if (r?.status === 507) throw new Full("full");
    if (r?.status === 429) {
      pause = Number(r.headers.get("retry-after")) || 5;
      if (pause > 60) throw new Later(pause);
    } else if (++tries > 8) throw new Error("no answer");
    await wait(pause * 1000, signal);
  }
}
