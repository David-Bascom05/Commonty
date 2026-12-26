// A file shown as what it is: the one door to the viewers, for every app that
// holds files (docs/design/previews.md). An app hands it a file's name, size
// and a way to its bytes, and what it would show without a viewer. Small, as
// it is read when the app starts: the viewers come with the first file.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";

adopt("preview-place", `
c-preview { display: block; min-width: 0; }
.pv-wait { display: grid; place-items: center; height: 300px; color: var(--ink-4); }
`);

// a name's ending, and how it is shown
const KINDS = { stl: "stl", "3mf": "3mf", svg: "svg", csv: "csv", tsv: "tsv", fg: "fg", step: "step", stp: "step" };
for (const e of ["kicad_pcb", "kicad_mod", "kicad_sch", "kicad_sym"]) KINDS[e] = e;
for (const e of ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"]) KINDS[e] = "image";
// named as pictures, but none that can be checked before the browser reads it (docs/design/previews.md)
KINDS.avif = "unshown";
export function kindOf(name) {
  const end = /\.([a-z0-9_]+)$/i.exec(name)?.[1].toLowerCase();
  return Object.hasOwn(KINDS, end) ? KINDS[end] : null;
}

// The last few, by what they show: a page drawn again gets the same one back,
// turned as it was left
const kept = new Map();
const KEEP = 1000; // ms without a place on the page

// Each open one holds a picture on the graphics card, and a browser gives out
// few: one opens when it comes near the window, and past this many the one
// longest out of sight closes, keeping its place, until it comes back
const OPEN = 6;
const open = new Set();
const near = new IntersectionObserver((seen) => { for (const { target, isIntersecting } of seen) target.near(isIntersecting); }, { rootMargin: "400px" });

class Preview extends HTMLElement {
  connectedCallback() {
    clearTimeout(this.leaving);
    near.observe(this);
    if (!this.firstChild) this.append(el("div", { className: "pv-wait", text: "Loading…" }));
  }
  near(yes) {
    this.away = yes ? null : performance.now();
    if (yes) this.begin();
  }
  begin() {
    if (this.over || open.has(this)) return;
    open.add(this);
    const far = [...open].filter((p) => p.away).sort((a, b) => a.away - b.away);
    while (open.size > OPEN && far.length) far.shift().close();
    import("./open.js").then((m) => { if (open.has(this)) { this.leave = m.open(this, this.of); this.style.minHeight = ""; } })
      .catch((e) => { console.error("preview:", e); if (!this.over) this.replaceChildren(...[this.of.plain?.()].filter(Boolean)); });
  }
  close() {
    this.style.minHeight = `${this.offsetHeight}px`;
    open.delete(this);
    this.leave?.();
    this.leave = this.view = null;
    delete this.dataset.state;
    this.replaceChildren(el("div", { className: "pv-wait", text: "Loading…" }));
  }
  disconnectedCallback() {
    near.unobserve(this);
    this.leaving = setTimeout(() => this.end(), KEEP);
  }
  // nothing of the file stays: its reader, its picture, its text, the way to it
  end() {
    clearTimeout(this.leaving);
    near.unobserve(this);
    this.over = true;
    if (kept.get(this.key) === this) kept.delete(this.key);
    open.delete(this);
    this.leave?.();
    this.leave = this.of = this.view = null;
    this.replaceChildren();
  }
}
customElements.define("c-preview", Preview);

// locked: at once, on the page or not
window.addEventListener("commonty-locked", () => { for (const p of [...kept.values()]) p.end(); });

function one(key, of) {
  const had = kept.get(key);
  if (had && !had.over) return had;
  const p = document.createElement("c-preview");
  Object.assign(p, { key, of });
  kept.set(key, p);
  // one shown by nobody is let go of too
  p.leaving = setTimeout(() => { if (!p.isConnected) p.end(); }, KEEP);
  return p;
}

// `id` says which bytes these are (a hash); `bytes()` answers an ArrayBuffer,
// or base64 as a string; `plain()` makes the element shown for its text, and
// `text` says there is one; `link(path)` the address of another file beside it,
// where there is one; `shapes()` answers what a file's solids look like, drawn
// by the app (core/shapes), where the app can. null: no viewer for this
export function preview({ id, name, size, text, bytes, shapes, plain, link }) {
  const kind = kindOf(name), made = kind === "step";
  if (!kind || (made && !shapes)) return null;
  return one(`${id} ${name}`, { kind, name, size, text, made, file: bytes, now: made ? shapes : bytes, plain, link });
}

// a change of a file: `old` and `now` are the ways to its bytes, null where
// there was none, `shapes` the same as `preview`'s, { old, now }, `from` its
// name before where that was another
export function changed({ id, name, from, text, old, now, shapes, plain }) {
  const kind = kindOf(name), made = kind === "step";
  if (made && !shapes) return null;
  // a change of code is its lines, as every text's
  return kind && kind !== "fg" && (old || now) ? one(`${id} ${name}`, { kind, name, text, change: true, path: from && from !== name ? `${from} → ${name}` : name, made, file: now ?? old, old: made ? old && shapes.old : old, now: made ? now && shapes.now : now, plain }) : null;
}
