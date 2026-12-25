// Just enough XML for the packages read here: its tags in order, each with its
// attributes, no string made of what nobody asks for. No entities of a file's
// own, so none can grow.
"use strict";

import { Bad, num, space } from "./bytes.js";

const BROKEN = "This file's XML is damaged.";
const MOST_ATTRS = 64;
const utf8 = new TextDecoder();
const KNOWN = { amp: "&", lt: "<", gt: ">", quot: "\"", apos: "'" };

export const unescaped = (s) => (s.includes("&") ? s.replace(/&(#x[0-9a-f]{1,6}|#\d{1,7}|\w{2,4});/gi, (all, e) => {
  if (e[0] !== "#") return KNOWN[e] ?? all;
  const c = /^#x/i.test(e) ? parseInt(e.slice(2), 16) : Number(e.slice(1));
  return c > 0 && c <= 0x10ffff && !(c >= 0xd800 && c < 0xe000) ? String.fromCodePoint(c) : "";
}) : s);

// Each tag's name without its prefix comes from `names`, the few the caller
// asks for, null for any other: compared as bytes
export class Tags {
  constructor(b, names, { doctype = false } = {}) {
    this.doctype = doctype; // passed over where it has no part of its own
    this.b = b;
    this.at = this.from = 0;
    this.names = names.map((n) => [n, Uint8Array.from(n, (c) => c.charCodeAt(0))]);
    this.keys = new Int32Array(MOST_ATTRS * 4);
    this.n = 0;
    this.name = null;
    this.close = this.empty = false;
  }
  find(from, to) {
    for (const [name, w] of this.names) {
      if (w.length !== to - from) continue;
      let i = 0;
      while (i < w.length && this.b[from + i] === w[i]) i++;
      if (i === w.length) return name;
    }
    return null;
  }
  // past `mark`, which must come
  past(mark) {
    const b = this.b;
    for (let i = this.at; i <= b.length - mark.length; i++) {
      let k = 0;
      while (k < mark.length && b[i + k] === mark.charCodeAt(k)) k++;
      if (k === mark.length) { this.at = i + k; return; }
    }
    throw new Bad(BROKEN);
  }
  // a document type: only its name and address, which are not fetched
  type() {
    const b = this.b;
    if (!this.doctype) throw new Bad(BROKEN);
    let q = 0;
    for (let i = this.at; i < b.length; i++) {
      if (q) { if (b[i] === q) q = 0; continue; }
      if (b[i] === 34 || b[i] === 39) q = b[i];
      else if (b[i] === 91) break;
      else if (b[i] === 62) { this.at = i + 1; return; }
    }
    throw new Bad(BROKEN);
  }
  // false at the end
  next() {
    const b = this.b, end = b.length;
    for (;;) {
      const lt = b.indexOf(60, this.at);
      if (lt < 0) return false;
      this.at = lt + 1;
      if (b[this.at] === 63) { this.past("?>"); continue; }
      if (b[this.at] !== 33) break;
      if (b[this.at + 1] === 45 && b[this.at + 2] === 45) { this.at += 3; this.past("-->"); }
      else if (b[this.at + 1] === 91) this.past("]]>");
      else this.type();
    }
    this.from = this.at - 1;
    let i = this.at;
    this.close = b[i] === 47;
    if (this.close) i++;
    let from = i;
    for (; i < end && !space(b[i]) && b[i] !== 62 && b[i] !== 47; i++) if (b[i] === 58) from = i + 1;
    this.name = this.find(from, i);
    this.span = [from, i];
    this.n = 0;
    this.empty = false;
    for (;;) {
      while (i < end && space(b[i])) i++;
      if (i >= end) throw new Bad(BROKEN);
      if (b[i] === 62) { this.at = i + 1; return true; }
      if (b[i] === 47) { this.empty = true; i++; continue; }
      let k0 = i;
      for (; i < end && b[i] !== 61 && !space(b[i]) && b[i] !== 62; i++) if (b[i] === 58) k0 = i + 1;
      const k1 = i;
      while (i < end && space(b[i])) i++;
      if (b[i] !== 61) throw new Bad(BROKEN);
      i++;
      while (i < end && space(b[i])) i++;
      const q = b[i];
      if (q !== 34 && q !== 39) throw new Bad(BROKEN);
      const v0 = i + 1;
      i = v0;
      while (i < end && b[i] !== q) i++;
      if (i >= end) throw new Bad(BROKEN);
      if (this.n >= MOST_ATTRS && this.doctype) throw new Bad(BROKEN); // none may go unseen
      if (this.n < MOST_ATTRS) { this.keys.set([k0, k1, v0, i], this.n * 4); this.n++; }
      i++;
    }
  }
  // where an attribute's value is: its place among the keys, or -1
  attr(key) {
    const { b, keys } = this;
    for (let a = 0; a < this.n * 4; a += 4) {
      if (keys[a + 1] - keys[a] !== key.length) continue;
      let k = 0;
      while (k < key.length && b[keys[a] + k] === key.charCodeAt(k)) k++;
      if (k === key.length) return a;
    }
    return -1;
  }
  text(key) {
    const a = this.attr(key);
    return a < 0 ? null : this.valueAt(a);
  }
  // of any tag and attribute, for a caller that must see them all
  whole() { return utf8.decode(this.b.subarray(...this.span)); }
  keyAt(a) { return utf8.decode(this.b.subarray(this.keys[a], this.keys[a + 1])); }
  valueAt(a) { return unescaped(utf8.decode(this.b.subarray(this.keys[a + 2], this.keys[a + 3]))); }
  num(key) {
    const a = this.attr(key);
    if (a < 0) return NaN;
    let i = this.keys[a + 2];
    while (i < this.keys[a + 3] && space(this.b[i])) i++;
    return num(this.b, i, this.keys[a + 3]);
  }
}
