// Saves what a link shows: one thing, or all of it as a ZIP written here
"use strict";

import { far } from "./opens.js";

const HOLD = 32 << 20; // a browser may move a Blob to its disk, and not loose pieces
const STRAIGHT = 200 << 20; // from here on straight to the disk, where the browser can
const words = new TextEncoder();

// Where bytes go: { write(piece), done(), drop() }
async function sink(name, size) {
  if (size > STRAIGHT && globalThis.showSaveFilePicker) {
    // it asks where: no answer is no download
    const file = await (await showSaveFilePicker({ suggestedName: name })).createWritable();
    return { write: (b) => file.write(b), done: () => file.close(), drop: () => file.abort() };
  }
  let blobs = [], loose = [], n = 0;
  const pack = () => { blobs.push(new Blob(loose)); loose = []; n = 0; };
  return {
    write: (b) => { loose.push(b); n += b.length; if (n >= HOLD) pack(); },
    done: () => {
      pack();
      // a type no browser shows: it can only be saved
      const url = URL.createObjectURL(new Blob(blobs, { type: "application/octet-stream" }));
      const a = Object.assign(document.createElement("a"), { href: url, download: name });
      document.body.append(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
      blobs = [];
    },
    drop: () => { blobs = loose = []; },
  };
}

export async function saveOne(opened, item, signal, told) {
  const part = item.parts.whole, to = await sink(base(item.name), part.size);
  try {
    for await (const piece of opened.pieces(part, signal, far(part, told))) await to.write(piece);
    signal.throwIfAborted();
    await to.done();
  } catch (e) { await to.drop(); throw e; }
}

export const base = (name) => name.slice(name.lastIndexOf("/") + 1);

// A name for a ZIP: never out of the folder it is unpacked in
export function inside(name) {
  return name.split(/[/\\]/).map((p) => p.replace(/[\0-\x1f:*?"<>|]/g, "_").trim()).filter((p) => p && p !== "." && p !== "..").join("/") || "file";
}

const TABLE = Uint32Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? 0xEDB88320 ^ (n >>> 1) : n >>> 1; return n; });
function crc(c, bytes) {
  for (let i = 0; i < bytes.length; i++) c = TABLE[(c ^ bytes[i]) & 255] ^ (c >>> 8);
  return c;
}

// little-endian fields, [bytes each, value], and what follows them
function record(fields, ...after) {
  const head = new Uint8Array(fields.reduce((n, [w]) => n + w, 0)), v = new DataView(head.buffer);
  let at = 0;
  for (const [w, x] of fields) {
    if (w === 8) v.setBigUint64(at, BigInt(x), true); else if (w === 4) v.setUint32(at, x, true); else v.setUint16(at, x, true);
    at += w;
  }
  const out = new Uint8Array(head.length + after.reduce((n, b) => n + b.length, 0));
  out.set(head);
  at = head.length;
  for (const b of after) { out.set(b, at); at += b.length; }
  return out;
}

const FULL = 0xFFFFFFFF;
// A ZIP of files as they are, with 64-bit sizes throughout: `files` are
// { name, size, pieces }, `write` takes the bytes in order
export async function zip(files, write, told = () => {}) {
  const had = new Set(), entries = [];
  let at = 0, n = 0;
  const put = async (b) => { at += b.length; await write(b); };
  for (const f of files) {
    let name = inside(f.name);
    for (let i = 2; had.has(name.toLowerCase()); i++) name = inside(f.name).replace(/(\.[^./]*)?$/, ` (${i})$1`);
    had.add(name.toLowerCase());
    const named = words.encode(name), from = at;
    // its checksum is known once it is written, and stands behind it (bit 3); names are UTF-8 (bit 11)
    await put(record([[4, 0x04034b50], [2, 45], [2, 0x808], [2, 0], [2, 0], [2, 0x21], [4, 0], [4, FULL], [4, FULL], [2, named.length], [2, 20]],
      named, record([[2, 1], [2, 16], [8, 0], [8, 0]])));
    let c = FULL, size = 0;
    const before = n;
    // (how far it is, also within a piece)
    for await (const piece of f.pieces((here) => told(before + here))) { c = crc(c, piece); size += piece.length; await put(piece); told(n += piece.length); }
    c = (c ^ FULL) >>> 0;
    await put(record([[4, 0x08074b50], [4, c], [8, size], [8, size]]));
    entries.push(record([[4, 0x02014b50], [2, 45], [2, 45], [2, 0x808], [2, 0], [2, 0], [2, 0x21], [4, c], [4, FULL], [4, FULL], [2, named.length], [2, 28], [2, 0], [2, 0], [2, 0], [4, 0], [4, FULL]],
      named, record([[2, 1], [2, 24], [8, size], [8, size], [8, from]])));
  }
  const list = at;
  for (const e of entries) await put(e);
  const length = at - list, end = at, many = entries.length;
  await put(record([[4, 0x06064b50], [8, 44], [2, 45], [2, 45], [4, 0], [4, 0], [8, many], [8, many], [8, length], [8, list]]));
  await put(record([[4, 0x07064b50], [4, 0], [8, end], [4, 1]]));
  await put(record([[4, 0x06054b50], [2, 0], [2, 0], [2, Math.min(many, 0xFFFF)], [2, Math.min(many, 0xFFFF)], [4, FULL], [4, FULL], [2, 0]]));
}

export async function saveAll(opened, title, items, signal, told) {
  const size = items.reduce((n, i) => n + i.parts.whole.size, 0);
  const to = await sink(`${base(inside(title))}.zip`, size);
  try {
    await zip(items.map((i) => ({ name: i.name, pieces: (come) => opened.pieces(i.parts.whole, signal, far(i.parts.whole, come)) })), (b) => to.write(b), told);
    signal.throwIfAborted();
    await to.done();
  } catch (e) { await to.drop(); throw e; }
}
