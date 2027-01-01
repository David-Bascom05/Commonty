// Adjust's masks (docs/design/photos.md, Adjust: the spec): a place of the
// photo with sliders of its own, put there by a brush, a line, a round, or a
// range of light or of colour. While its place is set it lies over the photo in
// red, as the device will draw it. Places are fractions of the photo as it was
// taken, so a turn or a crop moves nothing (photos-core, masks.rs).
"use strict";

import { el } from "../../kit/dom.js";
import { fail } from "../../app.js";
import { iconButton } from "../../shared/photo/parts.js";
import { dropper } from "./dropper.js";
import { fromSource, toSource } from "./frame.js";

const KINDS = [["brush", "Brush", "brush"], ["line", "Line", "fade"], ["round", "Round", "ellipse"], ["light", "Range of light", "brightness"], ["colour", "Range of colour", "dropper"]];
const MOST = 16;
const START = {
  line: () => ({ kind: "line", from: [0.5, 0.2], to: [0.5, 0.6] }),
  round: () => ({ kind: "round", at: [0.5, 0.5], size: [0.2, 0.2], turn: 0, soft: 0.5 }),
  light: () => ({ kind: "light", from: 0.7, to: 1, soft: 0.1 }),
};
const tidy = (v) => Math.round(v * 1e4) / 1e4;
const near = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1]);

// `groups`: Adjust's own, so a mask holds the same tools
export function masks(ed, groups) {
  let at = 0, group = "Place", hand = null, drop = null, waiting = null, seen = null;
  const picked = Object.fromEntries(groups.map(([g, list]) => [g, list[0][2]]));
  const brush = { size: 0.08, soft: 0.5, erase: false };
  let redraw = () => {};
  const all = () => ed.tool("masks")?.list ?? [];
  const now = () => (waiting ? null : all()[at]);
  const save = (list) => ed.use("masks", list.length ? { list } : null);
  const change = (to) => save(all().map((m, i) => (i === at ? { ...m, ...to } : m)));
  const shape = (to) => change({ shape: { ...now().shape, ...to } });
  // the red is over it only while its place is set
  const red = () => { ed.over = open() && group === "Place" && now() ? { mask: at } : null; };
  // (the panel is on the page: another tab or tool may have taken its place)
  let box = null;
  const open = () => Boolean(box?.isConnected);

  function add(kind) {
    drop?.stop();
    group = "Place";
    waiting = null;
    if (kind === "brush") waiting = "brush"; // there is none until something is painted
    else if (kind === "colour") pickColour(true);
    else { at = all().length; save([...all(), { shape: START[kind](), tools: {} }]); ed.done(); }
    ed.again();
  }
  function pickColour(more) {
    waiting = more ? "colour" : null;
    drop = dropper(ed, (c) => {
      drop = null;
      waiting = null;
      if (c) {
        const of = [c.r, c.g, c.b];
        if (more) { at = all().length; save([...all(), { shape: { kind: "colour", of, wide: 0.4 }, tools: {} }]); } else shape({ of });
        ed.done();
      }
      ed.again();
    });
  }

  // --- on the photo: fractions of it as taken, and its sides in parts of the longer
  const sides = () => { const m = Math.max(ed.src.w, ed.src.h); return [ed.src.w / m, ed.src.h / m]; };
  const where = (e) => { const p = toSource(ed.at(e), ed.src, ed.recipe); return [p.x, p.y]; };
  const page = ([x, y], b) => { const p = fromSource({ x, y }, ed.src, ed.recipe); return [b.x + p.x * b.w, b.y + p.y * b.h]; };
  // the places that can be taken hold of, each with what moving it there does
  function grips() {
    const s = now()?.shape, [sx, sy] = ed.src ? sides() : [1, 1];
    if (s?.kind === "line") return [[s.from, (p) => shape({ from: p })], [s.to, (p) => shape({ to: p })]];
    if (s?.kind !== "round") return [];
    const a = (s.turn * Math.PI) / 180, [rx, ry] = s.size;
    const end = (r, cos, sin) => [s.at[0] + (r * cos) / sx, s.at[1] + (r * sin) / sy];
    const from = (p) => [(p[0] - s.at[0]) * sx, (p[1] - s.at[1]) * sy], wide = (d) => tidy(Math.min(4, Math.max(0.01, Math.hypot(...d))));
    return [[s.at, (p) => shape({ at: p })],
      [end(rx, Math.cos(a), Math.sin(a)), (p) => { const d = from(p); shape({ size: [wide(d), ry], turn: tidy((Math.atan2(d[1], d[0]) * 180) / Math.PI) }); }],
      [end(ry, -Math.sin(a), Math.cos(a)), (p) => shape({ size: [rx, wide(from(p))] })]];
  }
  const painting = () => open() && group === "Place" && (waiting === "brush" || now()?.shape.kind === "brush");
  const takes = (e) => {
    if (!open() || group !== "Place" || drop || !ed.src) return -1;
    const r = ed.stage.getBoundingClientRect(), to = [e.clientX - r.left, e.clientY - r.top];
    const far = grips().map(([p]) => near(page(p, ed.box), to));
    const i = far.indexOf(Math.min(...far));
    return i >= 0 && far[i] < 26 ? i : -1;
  };
  const held = ([x, y]) => [x, y].map((v) => tidy(Math.min(4, Math.max(-3, v))));
  function down(e) {
    if (e.button !== 0 || !ed.src || drop) return;
    if (painting()) {
      const stroke = { ...brush, at: [held(where(e))] };
      if (waiting) { if (brush.erase) return; waiting = null; at = all().length; save([...all(), { shape: { kind: "brush", strokes: [stroke] }, tools: {} }]); } else shape({ strokes: [...now().shape.strokes, stroke] });
      hand = "stroke";
      red();
      ed.paint();
    } else {
      const i = takes(e);
      if (i < 0) return;
      hand = i;
    }
    ed.stage.setPointerCapture(e.pointerId);
  }
  function move(e) {
    if (!open()) return;
    if (painting() && e.pointerType !== "touch") { const r = ed.stage.getBoundingClientRect(); seen = [e.clientX - r.left, e.clientY - r.top]; if (hand === null) { ed.paint(); return; } }
    if (hand === null) return;
    const p = held(where(e));
    if (hand !== "stroke") { grips()[hand]?.[1](p); return; }
    const strokes = now().shape.strokes, last = strokes.at(-1), [sx, sy] = sides(), q = last.at.at(-1);
    if (Math.hypot((p[0] - q[0]) * sx, (p[1] - q[1]) * sy) < last.size / 10) return;
    shape({ strokes: [...strokes.slice(0, -1), { ...last, at: [...last.at, p] }] });
  }
  function up() { if (hand === null) return; hand = null; ed.done(); redraw(); }
  // a second finger moves the photo: what the first began is dropped
  function two() {
    if (hand === "stroke") { const s = now().shape.strokes.slice(0, -1); if (s.length) shape({ strokes: s }); else { save(all().filter((_, i) => i !== at)); waiting = "brush"; } }
    hand = null;
    red();
    ed.paint();
  }
  for (const [type, f] of [["pointerdown", down], ["pointermove", move], ["pointerup", up], ["pointercancel", up], ["two", two], ["pointerleave", () => { if (seen && hand === null) { seen = null; if (open()) ed.paint(); } }]]) ed.stage.addEventListener(type, f);

  const act = (label, icon, f, on) => { const b = iconButton(label, icon, f); if (on !== undefined) b.ariaPressed = String(on); return b; };
  const share = (label, value, set, more) => el("c-slider", { label, min: 0, max: 100, value: Math.round(value * 100), ...more, oninput: (e) => set(e.detail / 100), onchange: () => ed.done() });

  function place() {
    const s = now()?.shape, kind = waiting ?? s?.kind;
    const own = [];
    if (kind === "brush") {
      const tool = (label, icon, erase) => act(label, icon, () => { brush.erase = erase; redraw(); }, brush.erase === erase);
      own.push(tool("Paint", "brush", false), tool("Erase", "eraser", true),
        el("c-slider", { label: "Size", min: 1, max: 50, value: brush.size * 100, oninput: (e) => { brush.size = e.detail / 100; } }),
        el("c-slider", { label: "Softness", min: 0, max: 100, value: brush.soft * 100, oninput: (e) => { brush.soft = e.detail / 100; } }));
    } else if (kind === "round") own.push(share("Softness", s.soft, (soft) => shape({ soft })));
    else if (kind === "light") own.push(share("From", s.from, (v) => shape({ from: Math.min(v, now().shape.to) })), share("To", s.to, (v) => shape({ to: Math.max(v, now().shape.from) })));
    else if (kind === "colour" && s) own.push(act("Pick another colour", "dropper", () => { if (drop) drop.stop(); else pickColour(false); }), share("How near", s.wide, (v) => shape({ wide: Math.max(0.01, v) }), { min: 1 }));
    if (!now()) return own;
    return [...own, act("Turn inside out", "invert", () => { change({ invert: !now().invert }); ed.done(); redraw(); }, Boolean(now().invert)),
      act("Delete the mask", "trash", () => { save(all().filter((_, i) => i !== at)); at = Math.max(0, at - 1); ed.done(); ed.again(); })];
  }
  function tools() {
    const list = groups.find(([g]) => g === group)[1], name = picked[group], [label, , , min = -100, max = 100, step = 1] = list.find((t) => t[2] === name);
    const held = () => now()?.tools ?? {};
    const picks = list.map(([l, icon, n]) => Object.assign(act(l, icon, () => { picked[group] = n; redraw(); }, n === name), { value: n }));
    const dots = () => picks.forEach((b) => b.classList.toggle("set", Boolean(held()[b.value])));
    dots();
    return [...picks, el("i", { className: "ph-ed-line" }), el("c-slider", { label, min, max, step, from: 0, reset: 0, value: held()[name]?.amount ?? 0,
      oninput: (e) => { const t = { ...held() }; if (e.detail) t[name] = { v: 1, amount: e.detail }; else delete t[name]; change({ tools: t }); dots(); }, onchange: () => ed.done() })];
  }

  return {
    tools(changed) {
      at = Math.min(at, Math.max(0, all().length - 1));
      box = el("div", { className: "ph-masks" });
      redraw = () => {
        changed();
        red();
        const picks = all().map((m, i) => { const [, label, icon] = KINDS.find(([k]) => k === m.shape.kind) ?? [null, "Selection", "mask"]; return act(`${label} ${i + 1}`, icon, () => { drop?.stop(); waiting = null; at = i; redraw(); }, !waiting && i === at); });
        const more = act("Add a mask", "plus", () => import("../../kit/menu.js").then(({ menu }) => more.isConnected && menu(more, KINDS.map(([kind, label, icon]) => ({ label, icon, onpick: () => add(kind) })), {}), fail));
        more.disabled = all().length >= MOST;
        const some = waiting || now();
        box.replaceChildren(...[el("div", { className: "ph-dots" }, ...picks, more),
          now() && el("c-tabs", { className: "ph-groups", active: group, tabs: ["Place", ...groups.map(([g]) => g)].map((key) => ({ key, label: key })), onchange: (e) => { group = e.detail; redraw(); } }),
          some && el("div", { className: "ph-adjusts" }, ...(group === "Place" || !now() ? place() : tools()))].filter(Boolean));
        ed.room();
        ed.paint();
      };
      queueMicrotask(redraw);
      return box;
    },
    // (a press that paints or takes hold of something moves no photo)
    idle: (e) => !drop && !painting() && takes(e) < 0,
    draw(g, b) {
      if (!open() || group !== "Place" || !ed.src) return;
      const d = devicePixelRatio, ring = (x, y, r) => { for (const [c, w] of [["#0008", 4], ["#fff", 2]]) { g.strokeStyle = c; g.lineWidth = w * d; g.beginPath(); g.arc(x, y, r, 0, 7); g.stroke(); } };
      const points = grips().map(([p]) => page(p, b));
      if (points.length) { for (const [c, w] of [["#0008", 4], ["#fff", 1.5]]) { g.strokeStyle = c; g.lineWidth = w * d; g.beginPath(); for (const p of points.slice(1)) { g.moveTo(...points[0]); g.lineTo(...p); } g.stroke(); } }
      for (const [x, y] of points) ring(x, y, 8 * d);
      // the brush where it would paint
      if (painting() && seen) { const a = page([0, 0], b), z = page([1, 0], b); ring(seen[0] * d, seen[1] * d, Math.max(2, (brush.size / 2) * near(a, z) / sides()[0])); }
    },
    let() { drop?.stop(); hand = null; if (ed.over) { ed.over = null; ed.paint(); } },
    close() { box = null; seen = null; waiting = null; },
  };
}
