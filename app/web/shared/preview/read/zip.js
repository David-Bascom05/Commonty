// A ZIP's files, by its directory (as ForgeCAD's kernel/forge-mesh reads one),
// unpacked by the browser's own inflate, never past what is allowed.
"use strict";

import { Bad, MOST_OPEN } from "./bytes.js";

const BROKEN = "This file's package is damaged.";

export class Zip {
  constructor(b) {
    this.b = b;
    this.v = new DataView(b.buffer, b.byteOffset, b.byteLength);
    this.left = MOST_OPEN;
    this.files = new Map();
    let end = b.length - 22;
    const first = Math.max(0, end - 65535);
    while (end >= first && this.v.getUint32(end, true) !== 0x06054b50) end--;
    if (end < first || end < 0) throw new Bad(BROKEN);
    const n = this.v.getUint16(end + 10, true);
    let at = this.v.getUint32(end + 16, true);
    if (n === 0xffff || at === 0xffffffff) throw new Bad("This file's package is of a kind that can't be shown here.");
    if (n > 10_000) throw new Bad(BROKEN);
    const utf8 = new TextDecoder();
    for (let i = 0; i < n; i++) {
      if (at + 46 > b.length || this.v.getUint32(at, true) !== 0x02014b50) throw new Bad(BROKEN);
      const u16 = (o) => this.v.getUint16(at + o, true), u32 = (o) => this.v.getUint32(at + o, true);
      const name = utf8.decode(b.subarray(at + 46, at + 46 + u16(28))).replaceAll("\\", "/"); // as some programs on Windows write them
      this.files.set(name.replace(/^\/+/, "").toLowerCase(), { locked: (u16(8) & 1) === 1, how: u16(10), packed: u32(20), size: u32(24), at: u32(42) });
      at += 46 + u16(28) + u16(30) + u16(32);
    }
  }
  has(name) { return this.files.has(name.replace(/^\/+/, "").toLowerCase()); }
  async read(name) {
    const f = this.files.get(name.replace(/^\/+/, "").toLowerCase());
    if (!f) throw new Bad(BROKEN);
    if (f.locked) throw new Bad("This file is locked with a password.");
    if (f.at + 30 > this.b.length || this.v.getUint32(f.at, true) !== 0x04034b50) throw new Bad(BROKEN);
    const from = f.at + 30 + this.v.getUint16(f.at + 26, true) + this.v.getUint16(f.at + 28, true);
    if (from + f.packed > this.b.length) throw new Bad(BROKEN);
    const packed = this.b.subarray(from, from + f.packed);
    // the sizes it states are its own word: what comes out is counted
    if (f.size > this.left) throw new Bad("This file unpacks to more than can be shown here.");
    if (f.how === 0) { this.left -= packed.length; return packed; }
    if (f.how !== 8) throw new Bad("This file's package is of a kind that can't be shown here.");
    const out = new Uint8Array(f.size);
    let n = 0;
    const reader = new Blob([packed]).stream().pipeThrough(new DecompressionStream("deflate-raw")).getReader();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (n + value.length > f.size) { reader.cancel().catch(() => { /* let go of already */ }); throw new Bad(BROKEN); }
        out.set(value, n);
        n += value.length;
      }
    } catch (e) { throw e instanceof Bad ? e : new Bad(BROKEN); }
    if (n !== f.size) throw new Bad(BROKEN);
    this.left -= n;
    return out;
  }
}
