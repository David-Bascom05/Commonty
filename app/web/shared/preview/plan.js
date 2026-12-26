// Flat drawings in the frame (open.js): KiCad's sheets and boards, and any
// other plan. The worker draws; the page only moves the pictures it was given
// and asks for sharper ones, so it is smooth whatever the drawing.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import "../../kit/iconbutton.js";
import { hand } from "./hand.js";

const WHOLE = 3_000_000; // pixels of the picture of all of it
const SPARE = 0.25; // of the window more on each side, to move into
const LONGEST = 20_000; // ms a picture may take
const STALE = 160; // ms after which a newer look goes before one asked for

adopt("preview-plan", `
.pv-plan { display: grid; grid-template-columns: minmax(0, 1fr) auto; }
.pv-plan .pv-pic { height: clamp(300px, calc(100vh - 330px), 900px); }
.pv.change .pv-plan .pv-pic { height: clamp(300px, 56vh, 640px); }
.pv-plan canvas { display: block; width: 100%; height: 100%; touch-action: none; cursor: grab; } .pv-plan canvas.held { cursor: grabbing; } .pv-plan canvas:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-plan .pv-pic { position: relative; overflow: hidden; }
.pv-plan.dark .pv-names span { color: #c6d2df; } .pv-plan.dark .pv-names span + span { border-color: #33455a; }
.pv-list { width: 216px; max-height: clamp(300px, calc(100vh - 330px), 900px); overflow: auto; border-left: 1px solid var(--line); background: var(--paper); font-size: var(--t-sm); }
.pv.change .pv-list { max-height: clamp(300px, 56vh, 640px); }
.pv-list[hidden] { display: none; }
.pv-list > * { display: flex; align-items: center; gap: 10px; box-sizing: border-box; width: 100%; min-height: 30px; padding: 4px 14px; border: 0; background: none; color: var(--ink); font: inherit; text-align: left; text-decoration: none; cursor: pointer; overflow-wrap: anywhere; }
.pv-list > *:hover { background: var(--panel); } .pv-list > *:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-list i { flex: none; width: 14px; height: 14px; border-radius: 3px; background: var(--c); box-shadow: inset 0 0 0 1px rgb(0 0 0 / 18%); }
.pv-list [aria-pressed=false] { color: var(--ink-4); } .pv-list [aria-pressed=false] i { background: none; box-shadow: inset 0 0 0 1px var(--ink-4); }
@media (max-width: 640px) {
  .pv-plan { grid-template-columns: minmax(0, 1fr); }
  .pv-plan .pv-pic, .pv.change .pv-plan .pv-pic { height: min(62vh, 460px); }
  .pv-list, .pv.change .pv-list { width: auto; max-height: 240px; border-left: 0; border-top: 1px solid var(--line); } .pv-list > * { min-height: 44px; }
}
`);

const long = (v) => (v >= 100 ? v.toFixed(1) : v.toFixed(2)).replace(/\.?0+$/, "");

export function make({ of, root, body, size, tools, offer, ask, plainly }) {
  const canvas = el("canvas", { tabIndex: 0, role: "img" }), pen = canvas.getContext("2d", { alpha: false });
  const names = el("div", { className: "pv-names", hidden: true }, el("span", { text: "Before" }), el("span", { text: "After" }));
  const stage = el("div", { className: "pv-pic" }, canvas, names), list = el("nav", { className: "pv-list" }), box = el("div", { className: "pv-plan" }, stage, list);
  const keys = el("span", { className: "pv-keys", hidden: true }, el("span", { className: "pv-key", text: "Added" }), el("span", { className: "pv-key gone", text: "Removed" }));
  // the pictures there are of each, `whole` and `near`: { picture, view }
  const seen = {}, off = new Set(), waits = new Map();
  let about = null, at = null, way = "", asked = 0, fitted = true, over = false, no = 0, told = null;

  const place = () => [stage.clientWidth, stage.clientHeight], dpr = () => Math.min(2, window.devicePixelRatio || 1);
  const shown = () => (way === "beside" ? ["old", "now"] : way === "over" ? ["over"] : [about.now ? "now" : "old"]);
  function panes() {
    const [w, h] = place();
    if (way !== "beside") return [[0, 0, w, h]];
    return getComputedStyle(names).flexDirection === "column" ? [[0, 0, w, h / 2], [0, h / 2, w, h / 2]] : [[0, 0, w / 2, h], [w / 2, 0, w / 2, h]];
  }
  function to([x0, y0, x1, y1], room = 24) {
    const [[, , w, h]] = panes();
    if (!w || !h) return;
    fitted = false;
    at = { x: (x0 + x1) / 2, y: (y0 + y1) / 2, k: Math.min((w - room * 2) / Math.max(1e-6, x1 - x0), (h - room * 2) / Math.max(1e-6, y1 - y0)) };
    stir();
  }
  const whole = () => { const p = (about.now ?? about.old).page; return p ? [Math.min(0, about.box[0]), Math.min(0, about.box[1]), Math.max(p[0], about.box[2]), Math.max(p[1], about.box[3])] : about.box; };
  const fit = () => { to(whole(), whole() === about.box ? 24 : 0); fitted = true; };
  function closer(by, px, py) {
    const [x, y, w, h] = panes().find(([l, t, pw, ph]) => px >= l && px < l + pw && py >= t && py < t + ph) ?? panes()[0], b = whole(), one = Math.min(w / (b[2] - b[0]), h / (b[3] - b[1]));
    const dx = px - x - w / 2, dy = py - y - h / 2, k = Math.min(Math.max(one, 1) * 400, Math.max(one * 0.4, at.k * by));
    at = { x: at.x + dx / at.k - dx / k, y: at.y + dy / at.k - dy / k, k };
    fitted = false;
    stir();
  }
  function shift(dx, dy) {
    const b = whole();
    at = { ...at, x: Math.min(b[2], Math.max(b[0], at.x - dx / at.k)), y: Math.min(b[3], Math.max(b[1], at.y - dy / at.k)) };
    fitted = false;
    stir();
  }

  const stir = () => { if (!over) asked ||= requestAnimationFrame(draw); };
  function draw() {
    asked = 0;
    const [w, h] = place(), d = dpr();
    if (!w || !h || !at) return;
    const cw = Math.round(w * d), ch = Math.round(h * d);
    if (canvas.width !== cw || canvas.height !== ch) { canvas.width = cw; canvas.height = ch; }
    pen.fillStyle = about.ground;
    pen.fillRect(0, 0, cw, ch);
    shown().forEach((of_, i) => {
      const [x, y, pw, ph] = panes()[i], k = at.k * d, ox = (x + pw / 2) * d - at.x * k, oy = (y + ph / 2) * d - at.y * k;
      pen.save();
      pen.beginPath(); pen.rect(x * d, y * d, pw * d, ph * d); pen.clip();
      for (const p of [seen[of_]?.whole, seen[of_]?.near]) {
        if (!p) continue;
        const s = k / p.view.k, same = Math.abs(s - 1) < 1e-6;
        pen.imageSmoothingEnabled = !same;
        pen.imageSmoothingQuality = "medium";
        pen.drawImage(p.picture, ...[ox - p.view.x * s, oy - p.view.y * s].map((v) => (same ? Math.round(v) : v)), p.picture.width * s, p.picture.height * s);
      }
      pen.restore();
      want(of_, [x, y, pw, ph]);
    });
  }
  // a sharper picture of what is seen, where the one there is falls short
  function want(of_, [, , w, h]) {
    const d = dpr(), k = at.k * d, had = seen[of_]?.near, all = seen[of_]?.whole;
    if (!all && !waits.has(`${of_} whole`)) {
      const b = whole(), bw = b[2] - b[0], bh = b[3] - b[1], [sw, sh] = place(), one = Math.min(sw / bw, sh / bh) * d * 1.02, z = Math.min(one, Math.sqrt(WHOLE / (bw * bh)), 4096 / bw, 4096 / bh);
      send(of_, true, { k: z, x: -b[0] * z + 2, y: -b[1] * z + 2, w: Math.max(1, Math.ceil(bw * z) + 4), h: Math.max(1, Math.ceil(bh * z) + 4), thin: d });
      return;
    }
    if (!all) return;
    const left = at.x - w / 2 / at.k, top = at.y - h / 2 / at.k, right = left + w / at.k, low = top + h / at.k, b = whole();
    const has = (p, near) => p && Math.abs(p.view.k / k - 1) < near && -p.view.x / p.view.k <= Math.max(left, b[0]) + 1e-6 && -p.view.y / p.view.k <= Math.max(top, b[1]) + 1e-6 && (p.view.w - p.view.x) / p.view.k >= Math.min(right, b[2]) - 1e-6 && (p.view.h - p.view.y) / p.view.k >= Math.min(low, b[3]) - 1e-6;
    if (has(all, 0.03)) { clearTimeout(waits.get(`${of_} near`)?.late); waits.delete(`${of_} near`); if (had) { had.picture.close(); seen[of_].near = null; stir(); } return; }
    if (has(had, 0.001)) return;
    const waiting = waits.get(`${of_} near`);
    if (waiting && performance.now() - waiting.since < STALE) { clearTimeout(told); told = setTimeout(stir, STALE); return; }
    if (waiting && waiting.k === k && waiting.x === at.x && waiting.y === at.y) return;
    const mw = w * SPARE, mh = h * SPARE;
    send(of_, false, { k, x: Math.round((w / 2 + mw) * d - at.x * k), y: Math.round((h / 2 + mh) * d - at.y * k), w: Math.ceil((w + 2 * mw) * d), h: Math.ceil((h + 2 * mh) * d), thin: d });
  }
  function send(of_, all, view) {
    const key = `${of_} ${all ? "whole" : "near"}`, had = waits.get(key);
    clearTimeout(had?.late);
    waits.set(key, { no: ++no, since: performance.now(), k: at.k * dpr(), x: at.x, y: at.y, late: setTimeout(() => plainly("This file takes too long to draw."), LONGEST) });
    ask({ of: of_, whole: all, no, view, off: [...off], ground: about.ground });
  }
  function got({ of: of_, no: n, view, whole: all, part, picture }) {
    const key = `${of_} ${all ? "whole" : "near"}`, w = waits.get(key), slot = all ? "whole" : "near";
    if (over || !w || w.no !== n) { picture.close(); return false; }
    if (!part) { clearTimeout(w.late); waits.delete(key); }
    seen[of_] ??= {};
    seen[of_][slot]?.picture.close();
    seen[of_][slot] = { picture, view };
    stir();
    return all ? (part ? true : "done") : false;
  }
  // everything is drawn anew: other layers are looked at
  function anew() { for (const w of waits.values()) clearTimeout(w.late); waits.clear(); for (const [k, s] of Object.entries(seen)) { old.push(s); delete seen[k]; } for (const s of old.splice(0)) for (const p of Object.values(s)) p?.picture.close(); stir(); }
  const old = [];

  function sheetAt(px, py) {
    const i = panes().findIndex(([l, t, w, h]) => px >= l && px < l + w && py >= t && py < t + h), one = about[shown()[i] === "old" ? "old" : "now"];
    if (i < 0 || !one || !of.link) return null;
    const [x, y, w, h] = panes()[i], dx = at.x + (px - x - w / 2) / at.k, dy = at.y + (py - y - h / 2) / at.k;
    return one.sheets.find((s) => dx >= s.box[0] && dx <= s.box[2] && dy >= s.box[1] && dy <= s.box[3]) ?? null;
  }
  const beside = (file) => { const to_ = [...of.name.split("/").slice(0, -1)]; for (const p of file.split("/")) { if (p === "..") { if (!to_.length) return null; to_.pop(); } else if (p && p !== ".") to_.push(p); } return /^[^\\:]+$/.test(file) && !file.startsWith("/") ? to_.join("/") : null; };
  hand(canvas, { ready: () => at, size: place, closer, shift, fit, press: (x, y) => { const s = sheetAt(x, y), file = s && beside(s.file); if (file) el("a", { href: of.link(file) }).click(); } });
  canvas.addEventListener("pointermove", (e) => { if (!e.buttons && at) { const r = canvas.getBoundingClientRect(), s = sheetAt(e.clientX - r.left, e.clientY - r.top); canvas.style.cursor = s ? "pointer" : ""; } });

  function lists() {
    const one = about.now ?? about.old;
    if (about.layers.length) {
      list.ariaLabel = "Layers";
      list.replaceChildren(...about.layers.map((l) => {
        const row = el("button", { type: "button", ariaPressed: "true", onclick: () => { if (off.delete(l.name)) row.ariaPressed = "true"; else { off.add(l.name); row.ariaPressed = "false"; } anew(); } }, el("i"), el("span", { text: l.label })); // a whole row: a layer's colour and name
        row.style.setProperty("--c", l.colour);
        return row;
      }));
    } else if (one.sheets.length) {
      list.ariaLabel = "Sheets";
      list.replaceChildren(...one.sheets.map((s) => { const file = beside(s.file); return of.link && file ? el("a", { href: of.link(file), title: s.file, text: s.name }) : el("span", { title: s.file, text: s.name }); }));
    } else if (one.found.length > 1) {
      list.ariaLabel = "Symbols";
      list.replaceChildren(...one.found.map((f) => el("button", { type: "button", onclick: () => to(f.box, 12), text: f.name }))); // a whole row: a symbol's name
    }
    return list.childElementCount > 0;
  }
  const measure = (f) => (f.page ? null : f.count !== null ? `${f.count.toLocaleString("en")} ${f.count === 1 ? "symbol" : "symbols"}` : `${long(f.cut[2] - f.cut[0])} × ${long(f.cut[3] - f.cut[1])} mm`);
  const looks = new ResizeObserver(() => { if (at && fitted) fit(); else if (at) stir(); });
  // not when the drawing is told its size: the list changes that size
  const narrow = window.matchMedia("(max-width: 640px)"), fits = () => { if (about) open_(!narrow.matches); };
  narrow.addEventListener("change", fits);
  let toggle = null;
  const open_ = (yes) => { list.hidden = !yes || !list.childElementCount; if (toggle) toggle.pressed = !list.hidden; };

  return {
    asks: true,
    heard(data) {
      if (data.is === "seen") return got(data);
      about = data;
      box.classList.toggle("dark", about.ground === "#001023");
      const some = lists(), { old: a, now: b } = about, said = [a, b].filter(Boolean).map(measure).filter(Boolean), left = (b ?? a).left;
      size.textContent = [said.length === 2 && said[0] !== said[1] ? said.join(" → ") : said.at(-1), left ? `${left} ${left === 1 ? "item" : "items"} not shown` : ""].filter(Boolean).join(", ");
      toggle = some ? el("c-iconbutton", { icon: "menu", label: list.ariaLabel, size: "small", pressed: true, onclick: () => { open_(list.hidden); } }) : null;
      tools.replaceChildren(...[keys,
        el("c-iconbutton", { icon: "minus", label: "Farther", size: "small", onclick: () => closer(0.8, place()[0] / 2, place()[1] / 2) }),
        el("c-iconbutton", { icon: "plus", label: "Closer", size: "small", onclick: () => closer(1.25, place()[0] / 2, place()[1] / 2) }),
        el("c-iconbutton", { icon: "full", label: "Fit", size: "small", onclick: fit }), toggle].filter(Boolean));
      body.replaceChildren(box);
      fits();
      looks.observe(stage);
      root.view = { camera: () => at, fit, closer, to, get still() { return !asked && !waits.size; } };
      offer(a && b ? [["beside", "Side by side"], ["over", "Overlay"]] : [["now", of.change ? (b ? "After" : "Before") : { kicad_sch: "Schematic", kicad_pcb: "Board", kicad_mod: "Footprint", kicad_sym: "Symbols" }[of.kind] ?? "Drawing"]]);
      return false;
    },
    show(next) {
      way = next;
      names.hidden = way !== "beside";
      keys.hidden = way !== "over";
      if (way === "over" && about.changed === false) keys.textContent = "Nothing drawn has changed";
      canvas.ariaLabel = way === "now" ? of.name : `${of.name} before and after`;
      const { found } = about.now ?? about.old;
      // a library opens at its first symbol, not on all of them, too small to tell apart
      if (!at && found.length > 12) to(found[0].box, 40); else if (!at || fitted) fit(); else stir();
    },
    leave() {
      over = true;
      cancelAnimationFrame(asked);
      clearTimeout(told);
      looks.disconnect();
      narrow.removeEventListener("change", fits);
      for (const w of waits.values()) clearTimeout(w.late);
      waits.clear();
      for (const s of Object.values(seen)) for (const p of Object.values(s)) p?.picture.close();
      for (const k of Object.keys(seen)) delete seen[k];
      canvas.width = canvas.height = 0;
      list.replaceChildren();
      about = null;
    },
  };
}
