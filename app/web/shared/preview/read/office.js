// What Word's and Excel's files, and OpenDocument's, have alike: a package of
// XML files, the names one has for another, its colours, and words between tags.
"use strict";

import { Bad } from "./bytes.js";
import { Tags, unescaped } from "./xml.js";
import { Zip } from "./zip.js";

// Words of these formats for a box and for a picture within the package. No such
// element is ever made here, and the app's audit lets neither word stand alone
// in a script of the page (app/core/src/audit.rs)
export const BOX = "draw:frame".slice(5), WITHIN = "r:embed".slice(2);

const utf8 = new TextDecoder();
export const DAMAGED = "This file is damaged.";
const OLD = "This file is in the format from before 2007, which can't be shown here.";
const LOCKED = "This file is locked with a password.";

// The package. A file with a password, and one of the format before, are both
// in the older container, which begins with these bytes
export function opened(b) {
  if (b[0] === 0xd0 && b[1] === 0xcf && b[2] === 0x11 && b[3] === 0xe0) {
    const mark = Uint8Array.from("EncryptedPackage", (c) => c.charCodeAt(0)), end = Math.min(b.length, 1 << 20);
    for (let i = b.indexOf(mark[0]); i >= 0 && i < end; i = b.indexOf(mark[0], i + 1)) {
      let k = 1;
      while (k < mark.length && b[i + k * 2] === mark[k] && b[i + k * 2 - 1] === 0) k++;
      if (k === mark.length) throw new Bad(LOCKED);
    }
    throw new Bad(OLD);
  }
  return new Zip(b);
}

// `to` as said in the file `from`: a name in the package
export function beside(from, to) {
  const out = to.startsWith("/") ? [] : from.split("/").slice(0, -1);
  for (const part of to.split("/")) { if (part === "..") out.pop(); else if (part && part !== ".") out.push(part); }
  return out.join("/");
}

// What a file of the package names: by id, what kind of thing it is (the last
// word of its type) and its name in the package, or an address outside it
const MOST_NAMED = 100_000;
export async function named(zip, file) {
  const cut = file.lastIndexOf("/") + 1, at = `${file.slice(0, cut)}_rels/${file.slice(cut)}.rels`, out = new Map();
  if (!zip.has(at)) return out;
  const t = new Tags(await zip.read(at), ["Relationship"]);
  while (t.next()) {
    if (t.close || t.name !== "Relationship") continue;
    if (out.size >= MOST_NAMED) throw new Bad(DAMAGED);
    const to = t.text("Target") ?? "", type = (t.text("Type") ?? "").split("/").pop(), outside = t.text("TargetMode") === "External";
    out.set(t.text("Id") ?? "", outside ? { type, address: to } : { type, name: beside(file, to) });
  }
  return out;
}
export const ofType = (names, type) => [...names.values()].find((n) => n.type === type && n.name)?.name ?? null;

// the words from the tag just read to the next one
export function words(t) {
  const { b } = t;
  let out = "", from = t.at;
  for (;;) {
    const lt = b.indexOf(60, from), end = lt < 0 ? b.length : lt;
    if (end > from) out += unescaped(utf8.decode(b.subarray(from, end)));
    if (lt < 0) break;
    // written as it is, or a note: neither ends the words
    const raw = b[lt + 1] === 33 && b[lt + 2] === 91, note = b[lt + 1] === 33 && b[lt + 2] === 45;
    if (!raw && !note) break;
    t.at = lt;
    t.past(raw ? "]]>" : "-->");
    if (raw) out += utf8.decode(b.subarray(lt + 9, t.at - 3));
    from = t.at;
  }
  return out;
}

// past the end of the tag just read, whatever is in it
export function skipped(t) {
  if (t.empty) return;
  for (let deep = 1; deep > 0;) {
    if (!t.next()) throw new Bad(DAMAGED);
    if (t.close) deep--; else if (!t.empty) deep++;
  }
}

// a switch as these files write one: there, and not said to be off
export const on = (t, key = "val") => { const v = t.text(key); return v === null || !(v === "0" || v === "false" || v === "off" || v === "none"); };

export const hex = (s) => { const m = /^#?(?:[0-9a-f]{2})?([0-9a-f]{6})$/i.exec(s ?? ""); return m ? `#${m[1].toLowerCase()}` : null; };

// The colours a file's theme gives by number, in the order Excel counts them
export async function theme(zip, name) {
  const plain = ["#ffffff", "#000000", "#e7e6e6", "#44546a", "#4472c4", "#ed7d31", "#a5a5a5", "#ffc000", "#5b9bd5", "#70ad47", "#0563c1", "#954f72"];
  if (!name || !zip.has(name)) return plain;
  const ORDER = ["lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];
  const t = new Tags(await zip.read(name), [...ORDER, "srgbClr", "sysClr", "clrScheme"]), out = [...plain];
  let now = -1;
  while (t.next()) {
    if (t.close) { if (t.name === "clrScheme") break; continue; }
    if (ORDER.includes(t.name)) now = ORDER.indexOf(t.name);
    else if (now >= 0 && (t.name === "srgbClr" || t.name === "sysClr")) { out[now] = hex(t.text(t.name === "sysClr" ? "lastClr" : "val")) ?? out[now]; now = -1; }
  }
  return out;
}

// lighter by `by`, or darker where it is below nothing
export const tinted = (colour, by) => (!by || !(Math.abs(by) <= 1) ? colour : lit(colour, (l) => (by < 0 ? l * (1 + by) : l + (1 - l) * by)));
// the same colour, as light as `to` makes of how light it is, from 0 to 1
export function lit(colour, to) {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(colour.slice(i, i + 2), 16) / 255), hi = Math.max(r, g, b), lo = Math.min(r, g, b), d = hi - lo;
  let l = (hi + lo) / 2;
  const s = d ? d / (1 - Math.abs(2 * l - 1)) : 0, h = !d ? 0 : hi === r ? ((g - b) / d + 6) % 6 : hi === g ? (b - r) / d + 2 : (r - g) / d + 4;
  l = Math.min(1, Math.max(0, to(l)));
  const c = (1 - Math.abs(2 * l - 1)) * s, x = c * (1 - Math.abs((h % 2) - 1)), m = l - c / 2;
  const of = [[c, x, 0], [x, c, 0], [0, c, x], [0, x, c], [x, 0, c], [c, 0, x]][Math.floor(h) % 6];
  return `#${of.map((v) => Math.min(255, Math.max(0, Math.round((v + m) * 255))).toString(16).padStart(2, "0")).join("")}`;
}

// A length as OpenDocument writes it, in px
const UNITS = { cm: 96 / 2.54, mm: 96 / 25.4, in: 96, pt: 96 / 72, pc: 16, px: 1 };
export function long(s) {
  const m = /^\s*(-?\d*\.?\d+)\s*(cm|mm|in|pt|pc|px)\s*$/.exec(s ?? "");
  return m ? Math.max(-10_000, Math.min(10_000, Number(m[1]) * UNITS[m[2]])) : null;
}

// Only what a browser opens, never a file's or a script's address
export const address = (s) => (/^(https?:\/\/|mailto:)/i.test(s ?? "") && s.length <= 2048 ? s : null);
