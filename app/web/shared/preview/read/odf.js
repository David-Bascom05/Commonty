// What OpenDocument's texts and spreadsheets have alike (ISO 26300): styles
// that take after others, and what kind of file it is.
"use strict";

import { Bad } from "./bytes.js";
import { DAMAGED, hex, long, opened } from "./office.js";
import { Tags } from "./xml.js";

const MOST_STYLES = 100_000;
const DEEP = 32; // a style after a style

export function unpacked(b) {
  const zip = opened(b);
  if (!zip.has("content.xml")) throw new Bad(DAMAGED);
  return zip;
}
// one with a password says so only here: its files unpack to nothing readable
export async function readable(zip) {
  if (!zip.has("META-INF/manifest.xml")) return;
  const t = new Tags(await zip.read("META-INF/manifest.xml"), ["encryption-data"]);
  while (t.next()) if (t.name === "encryption-data") throw new Bad("This file is locked with a password.");
}

const border = (s) => {
  const m = /^\s*([\d.]+(?:pt|cm|in|mm|px))\s+(solid|dotted|dashed|double\S*|fine-dashed|dash-dot\S*)\s+(#[0-9a-f]{6})/i.exec(s ?? "");
  return m ? [Math.max(1, Math.min(6, Math.round(long(m[1]) ?? 1))), m[2] === "solid" ? "solid" : /^dou/.test(m[2]) ? "double" : m[2] === "dotted" ? "dotted" : "dashed", m[3].toLowerCase()] : s === "none" ? null : undefined;
};
const SIDES = ["left", "right", "top", "bottom"];
const NAMES = ["style", "default-style", "text-properties", "paragraph-properties", "table-cell-properties", "table-column-properties", "table-row-properties", "table-properties", "graphic-properties", "tab-stop"];

export class Styles {
  constructor() { this.all = new Map(); this.made = new Map(); }
  // the styles written in one of the package's files
  read(b) {
    const t = new Tags(b, NAMES);
    let now = null;
    while (t.next()) {
      if (t.close) { if (t.name === "style" || t.name === "default-style") now = null; continue; }
      if (!t.name) continue;
      if (t.name === "style" || t.name === "default-style") {
        const family = t.text("family") ?? "";
        now = { of: {}, after: t.text("parent-style-name"), master: t.text("master-page-name"), list: t.text("list-style-name") };
        if (this.all.size >= MOST_STYLES) throw new Bad(DAMAGED);
        this.all.set(`${family} ${t.name === "style" ? t.text("name") ?? "" : ""}`, now);
        if (t.empty) now = null;
        continue;
      }
      if (now) this.#take(t, now.of);
    }
  }
  #take(t, o) {
    const set = (k, v) => { if (v !== null && v !== undefined && !Number.isNaN(v)) o[k] = v; };
    switch (t.name) {
      case "text-properties": {
        const weight = t.text("font-weight"), slant = t.text("font-style"), size = t.text("font-size"), place = t.text("text-position"), under = t.text("text-underline-style"), struck = t.text("text-line-through-style") ?? t.text("text-line-through-type");
        set("colour", hex(t.text("color")));
        if (weight) o.bold = weight === "bold" || Number(weight) >= 600;
        if (slant) o.italic = slant !== "normal";
        if (under) o.under = under !== "none";
        if (struck) o.struck = struck !== "none";
        if (size && !size.includes("%")) set("size", (long(size) ?? NaN) * 0.75); else if (size) o.by = Math.min(4, Math.max(0.2, parseFloat(size) / 100)) || 1;
        if (place) o.place = /^(super|[1-9])/.test(place) ? "super" : /^(sub|-)/.test(place) ? "sub" : null;
        const back = t.text("background-color"), caps = t.text("text-transform");
        if (back) o.mark = hex(back);
        if (caps) o.caps = caps === "uppercase";
        if (t.text("font-variant")) o.small = t.text("font-variant") === "small-caps";
        set("font", t.text("font-name") ?? t.text("font-family"));
        if (t.text("display")) o.hidden = t.text("display") === "none";
        break;
      }
      case "paragraph-properties": {
        const across = t.text("text-align"), high = t.text("line-height");
        if (across) o.across = { center: "center", end: "right", right: "right", justify: "justify" }[across] ?? "left";
        set("left", long(t.text("margin-left"))); set("right", long(t.text("margin-right"))); set("first", long(t.text("text-indent")));
        set("above", long(t.text("margin-top"))); set("below", long(t.text("margin-bottom")));
        if (high?.endsWith("%")) o.line = Math.min(5, Math.max(0.5, parseFloat(high) / 100)) || undefined;
        const back = t.text("background-color"), page = t.text("break-before"), after = t.text("break-after");
        if (back) o.ground = hex(back);
        if (t.text("contextual-spacing")) o.close = t.text("contextual-spacing") === "true";
        if (page) o.page = page === "page";
        if (after) o.pageAfter = after === "page";
        if (t.text("writing-mode")) o.rtl = t.text("writing-mode") === "rl-tb";
        this.#sides(t, o);
        break;
      }
      case "table-cell-properties": {
        const back = t.text("background-color"), down = t.text("vertical-align"), wrap = t.text("wrap-option");
        if (back) o.ground = hex(back);
        if (down) o.down = { top: "top", middle: "center" }[down];
        if (wrap) o.wrap = wrap === "wrap";
        this.#sides(t, o);
        break;
      }
      case "table-column-properties": set("wide", long(t.text("column-width"))); break;
      case "table-row-properties": set("high", long(t.text("row-height"))); break;
      case "table-properties": if (t.text("display")) o.shown = t.text("display") !== "false"; set("wide", long(t.text("width"))); if (t.text("align")) o.align = t.text("align"); if (t.text("break-before")) o.page = t.text("break-before") === "page"; break;
      case "graphic-properties": if (t.text("horizontal-pos")) o.across = t.text("horizontal-pos"); if (t.text("wrap")) o.beside = t.text("wrap"); if (t.text("clip")) o.clip = t.text("clip"); break;
      case "tab-stop": if (t.text("type") === "right" || t.text("type") === "end") o.rightTab = (t.text("leader-style") ?? "none") !== "none" ? "dots" : "plain"; else if (t.text("type") === "center") o.midTab = true; break;
      default:
    }
  }
  #sides(t, o) {
    const all = border(t.text("border"));
    for (const k of SIDES) { const v = border(t.text(`border-${k}`)) ?? all; if (v !== undefined) o[`b-${k}`] = v; }
  }
  // what a style is, with all it takes after
  of(family, name) {
    const key = `${family} ${name ?? ""}`, had = this.made.get(key);
    if (had) return had;
    const line = [];
    for (let at = this.all.get(key), n = 0; at && n < DEEP; at = at.after ? this.all.get(`${family} ${at.after}`) : null, n++) line.push(at.of);
    const out = Object.assign({}, this.all.get(`${family} `)?.of, ...line.reverse());
    this.made.set(key, out);
    return out;
  }
  parent(family, name) { return this.all.get(`${family} ${name}`)?.after ?? null; }
  raw(family, name) { return this.all.get(`${family} ${name}`) ?? null; }
}
