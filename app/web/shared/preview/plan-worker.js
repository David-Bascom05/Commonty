// Reads a flat drawing away from the page and draws it there too: the page
// gets pictures of it, at the scale and place it asks for (plan.js).
"use strict";

import { Bad } from "./read/bytes.js";
import { serve } from "./read/given.js";
import { board } from "./read/board.js";
import { drill } from "./read/drill.js";
import { dwg } from "./read/dwg.js";
import { dxf } from "./read/dxf.js";
import { gerber } from "./read/gerber.js";
import { namesIn, schematic, symbols } from "./read/schematic.js";
import { ink } from "./read/ink.js";
import { told } from "./read/told.js";

const READ = {
  kicad_pcb: (b) => board(b), kicad_mod: (b) => board(b), kicad_sch: (b) => schematic(b),
  gerber: (b, other, name) => gerber(b, name), drill: (b) => drill(b), dxf: (b) => dxf(b), dwg: (b) => dwg(b),
  kicad_sym: (b, other) => symbols(b, other ? namesIn(other) : []),
};
const TURN = 24; // ms of drawing, then a look at what is asked by now
const FIRST = 250; // ms, then what there is of a first picture is shown
const RED = "#d64545", GREEN = "#2f9e5f";
let files = {}, colours = {};
const turns = {}; // the last one asked for of each side: one side's look never ends the other's

const joined = (a, b) => [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])];

serve(Object.keys(READ), ({ kind, name, old, now }) => {
  files = {};
  if (now) files.now = READ[kind](now, old, name);
  if (old) files.old = READ[kind](old, now, name);
  const all = Object.values(files), one = files.now ?? files.old;
  if (all.every((f) => !Number.isFinite(f.plan.box[0]))) throw new Bad("There is nothing drawn in this file.");
  const layers = new Map();
  for (const f of all) for (const l of f.layers ?? []) if (!layers.has(l.name)) layers.set(l.name, l);
  if (files.old && files.now) [files.old.other, files.now.other] = told(files.old.plan, files.now.plan);
  // the same grey for what stayed, on a light sheet or a dark one
  const dark = one.ground === "#001023";
  colours = { stayed: dark ? "#5a6b7f" : "#a9aeb6", under: dark ? "#14263c" : "#ebebe6" };
  const about = (f) => f && { box: f.plan.box, page: f.page ?? null, cut: f.cut ?? f.plan.box, left: f.plan.left, sheets: f.sheets ?? [], found: f.found ?? [], count: f.count ?? null, unit: f.unit ?? "mm" };
  postMessage({ is: "drawing", ground: one.ground, layers: [...layers.values()], box: all.map((f) => f.plan.box).filter((b) => Number.isFinite(b[0])).reduce(joined), old: about(files.old), now: about(files.now), changed: files.old && files.now ? files.now.other.includes(1) || files.old.other.includes(1) : null });
}, async (ask) => {
  const mine = turns[ask.of] = (turns[ask.of] ?? 0) + 1, off = new Set(ask.off), view = ask.view, on = (l) => l.of.some((n) => !off.has(n)) || !files.now?.layers;
  const c = new OffscreenCanvas(view.w, view.h), q = c.getContext("2d", { alpha: false });
  q.fillStyle = ask.ground;
  q.fillRect(0, 0, view.w, view.h);
  let began = performance.now(), since = began;
  const steps = function* () {
    if (ask.of !== "over") { if (files[ask.of]) yield* ink(q, files[ask.of].plan, view, { on }); return; }
    const { old, now } = files;
    // what is wiped out again (gerber.js) shows its ground: more of it is less
    // drawn, and the other way about
    const wiped = (c) => c === ask.ground;
    // the large areas first: they would hide what stayed on the layers under them
    const large = (l) => l.name === "fills" || l.name.endsWith(" zones");
    yield* ink(q, now.plan, view, { on: (l) => large(l) && on(l), tone: (i, c) => (now.other[i] ? null : wiped(c) ? c : colours.under) });
    yield* ink(q, now.plan, view, { on: (l) => !large(l) && on(l), tone: (i, c) => (now.other[i] ? null : wiped(c) ? c : colours.stayed) });
    yield* ink(q, old.plan, view, { on, tone: (i, c) => (old.other[i] ? (wiped(c) ? GREEN : RED) : null) });
    yield* ink(q, now.plan, view, { on, tone: (i, c) => (now.other[i] ? (wiped(c) ? RED : GREEN) : null) });
  };
  for (const _ of steps()) {
    void _;
    if (performance.now() - began < TURN) continue;
    await new Promise((r) => setTimeout(r, 0));
    if (mine !== turns[ask.of] && !ask.whole) { c.width = c.height = 1; return; }
    if (ask.whole && performance.now() - since > FIRST) { since = performance.now(); const part = await createImageBitmap(c); postMessage({ is: "seen", of: ask.of, no: ask.no, view, whole: true, part: true, picture: part }, [part]); }
    began = performance.now();
  }
  const picture = c.transferToImageBitmap();
  postMessage({ is: "seen", of: ask.of, no: ask.no, view, whole: ask.whole, picture }, [picture]);
});
