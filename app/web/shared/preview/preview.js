// A file shown as what it is: the one door to the viewers, for every app that
// holds files (docs/design/previews.md). An app hands it a file's name, size
// and a way to its bytes, and what it would show without a viewer. Small, as
// it is read when the app starts: the viewers come with the first file.
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { adopt } from "../../kit/style.js";

// a change is as high as the window it is read in, but for this above and below:
// brought to the top, all of it is seen
const GAP = 12, LEAST = 340; // px

adopt("preview-place", `
c-preview { display: block; min-width: 0; scroll-margin-top: ${GAP}px; }
.pv-wait { display: grid; place-items: center; height: 300px; color: var(--ink-4); }
c-preview.change > .pv-wait { height: var(--pv-room, 300px); }
c-preview.fill { display: flex; flex-direction: column; min-height: 0; background: var(--paper); color: var(--ink); } c-preview.fill > .pv-wait { flex: 1; }
`);

// a name's ending, and how it is shown
const MADE = new Set(["step", "dwg"]); // by the app: what comes back is no longer the file
const KINDS = { stl: "stl", urdf: "urdf", obj: "obj", "3mf": "3mf", svg: "svg", csv: "csv", tsv: "tsv", fg: "fg", step: "step", stp: "step" };
for (const e of ["iges", "igs", "x_t", "x_b", "xmt_txt", "xmt_bin"]) KINDS[e] = "step";
for (const e of ["gbr", "ger", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gko", "gml", "gm1", "gm2", "g1", "g2", "g3", "g4", "gp1", "gp2"]) KINDS[e] = "gerber";
for (const e of ["drl", "xln", "exc"]) KINDS[e] = "drill";
KINDS.dxf = "dxf"; KINDS.dwg = "dwg";
for (const e of ["kicad_pcb", "kicad_mod", "kicad_sch", "kicad_sym"]) KINDS[e] = e;
for (const e of ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico"]) KINDS[e] = "image";
KINDS.xlsx = KINDS.xlsm = "xlsx"; KINDS.ods = "ods"; KINDS.docx = KINDS.docm = "docx"; KINDS.odt = "odt";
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

// what `e` is scrolled in
function scroller(e) {
  for (let up = e.parentElement; up && up !== document.body; up = up.parentElement) if (/auto|scroll/.test(getComputedStyle(up).overflowY)) return up;
  return null; // the page itself: the window
}
// the one brought to the top stays there in a window of another size, until it is scrolled away
let brought = null;
const placeOf = (p) => (p.within ?? document.documentElement).scrollTop;
// where it was put, or as far down as the page still goes
function stays({ p, at }) {
  const { scrollTop, scrollHeight, clientHeight } = p.within ?? document.documentElement;
  return p.isConnected && (scrollTop === at || (scrollTop < at && scrollTop >= scrollHeight - clientHeight - 1));
}
const fitAll = () => {
  if (brought && !stays(brought)) brought = null;
  for (const p of kept.values()) p.fit();
  brought?.p.bring();
};
const rooms = watchSizes(fitAll);
window.addEventListener("resize", fitAll);

class Preview extends HTMLElement {
  connectedCallback() {
    clearTimeout(this.leaving);
    near.observe(this);
    this.classList.toggle("change", Boolean(this.of?.change));
    this.classList.toggle("fill", Boolean(this.of?.fill));
    if (this.of?.change) { this.within = scroller(this); if (this.within) rooms.observe(this.within); this.fit(); }
    if (!this.firstChild) this.append(el("div", { className: "pv-wait", text: "Loading…" }));
  }
  bring() {
    this.scrollIntoView({ block: "start" });
    brought = { p: this, at: placeOf(this) };
  }
  fit() { if (this.of?.change) this.style.setProperty("--pv-room", `${Math.max(LEAST, (this.within ?? document.documentElement).clientHeight - 2 * GAP)}px`); }
  near(yes) {
    this.away = yes ? null : performance.now();
    if (yes) this.begin();
  }
  begin() {
    if (this.over || open.has(this)) return;
    open.add(this);
    const far = [...open].filter((p) => p.away).sort((a, b) => a.away - b.away);
    while (open.size > OPEN && far.length) far.shift().close();
    Promise.all([import("./open.js"), this.of.as?.()]).then(([m, as]) => {
      if (!open.has(this)) return;
      // no solid to it after all: as it is shown without one
      if (as) { this.replaceChildren(as); this.leave = () => { /* it leaves by itself */ }; } else this.leave = m.open(this, this.of);
      this.style.minHeight = "";
    })
      .catch((e) => { console.error("preview:", e); if (!this.over) this.replaceChildren(...[this.of.plain?.()].filter(Boolean)); });
  }
  close() {
    this.style.minHeight = `${this.offsetHeight}px`;
    open.delete(this);
    this.leave?.();
    this.leave = this.view = this.holds = this.flush = this.discard = null;
    delete this.dataset.state;
    this.replaceChildren(el("div", { className: "pv-wait", text: "Loading…" }));
  }
  disconnectedCallback() {
    near.unobserve(this);
    const { within } = this;
    this.within = null;
    if (within && ![...kept.values()].some((p) => p.within === within)) rooms.unobserve(within);
    this.leaving = setTimeout(() => this.end(), KEEP);
  }
  // nothing of the file stays: its reader, its picture, its text, the way to it
  end() {
    clearTimeout(this.leaving);
    if (brought?.p === this) brought = null;
    near.unobserve(this);
    this.over = true;
    if (kept.get(this.key) === this) kept.delete(this.key);
    open.delete(this);
    this.leave?.();
    this.leave = this.of = this.view = this.holds = this.flush = this.discard = null;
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

// A ForgeCAD document's solid is made by the app, as a STEP file's is, with its
// code a press away. `as()` answers what is shown instead where there is none:
// for a drawing, a board and their like, known by its start
const START = 1 << 16;
function instead(bytes, plain) {
  return async () => {
    const [{ solid }, got] = await Promise.all([import("./read/fg.js"), bytes().catch(() => null)]); // then the app is asked for its solid, and says why there is none
    const first = [got].flat()[0] ?? "";
    const start = typeof first === "string" ? Uint8Array.from(atob(first.slice(0, START)), (c) => c.charCodeAt(0)) : new Uint8Array(first).subarray(0, START);
    return solid(start) ? null : plain();
  };
}

// `id` says which bytes these are (a hash); `bytes()` answers an ArrayBuffer,
// or base64 as a string; `plain()` makes the element shown for its text, and
// `text` says there is one; `link(path)` the address of another file beside it,
// where there is one; `shapes()` answers what a file's solids look like, drawn
// by the app (core/shapes), where the app can; `beside(path)` the bytes of
// another file, of the same version as this one; `fill`: it has all the room of
// where it is put, and that place saves the file; `none(why)` makes the element shown
// where it can't be drawn after all; `found`: what a search found in it (shared/file/found.js), to begin there; `edit(ask)`:
// what a change of a spreadsheet is asked of (sheets-edit.js), where it may be changed. null: no viewer for this
export function preview({ id, name, size, text, bytes, shapes, plain, link, beside, fill, none, found, edit }) {
  const kind = kindOf(name), made = MADE.has(kind);
  if (!kind || (made && !shapes)) return null;
  if (kind === "fg" && shapes) {
    const code = () => preview({ id, name, size, text, bytes, plain, link, fill });
    return one(`${id} ${name} 3D`, { kind: "step", name, size, text: "Code", made: true, file: bytes, now: shapes, plain: code, as: instead(bytes, code), fill });
  }
  return one(`${id} ${name}`, { kind, name, size, text, made, file: bytes, now: made ? shapes : bytes, plain, link, beside, fill, none, found, edit });
}

// a change of a file: `old` and `now` are the ways to its bytes, null where
// there was none, `shapes` the same as `preview`'s, { old, now }, `from` its
// name before where that was another, `beside(path, "old" or "now")`
export function changed({ id, name, from, text, old, now, shapes, plain, beside }) {
  const kind = kindOf(name), fg = kind === "fg", made = MADE.has(kind) || fg;
  if (!kind || !(old || now) || (made && !shapes)) return null;
  const path = from && from !== name ? `${from} → ${name}` : name;
  if (!made) return one(`${id} ${name}`, { kind, name, text, change: true, path, from, file: now ?? old, old, now, plain, beside });
  // which of the two has no shapes
  const before = () => shapes.old().catch((e) => { throw new Error(now ? `Before the change: ${e.message ?? e}` : `${e.message ?? e}`); });
  return one(`${id} ${name}`, { kind: fg ? "step" : kind, name, text: fg ? "Code" : text, change: true, path, made, file: now ?? old, old: old && before, now: now && shapes.now, plain, as: fg ? instead(now ?? old, plain) : null });
}
