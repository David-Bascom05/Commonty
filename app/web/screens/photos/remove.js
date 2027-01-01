// The Remove tab (docs/design/photos.md, Selecting and Remove): a spot goes at
// a tap; anything else is selected first, shown on the photo, and goes with
// the button. The device finds and fills (photos_select.rs); what is done is
// one step of the edit.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { iconButton } from "../../shared/photo/parts.js";
import { boxOf, inPhoto, onto, tinted, unpacked } from "./picked.js";

const TOOLS = [["spot", "Spot", "spot"], ["tap", "Tap", "select"], ["circle", "Circle", "lasso"], ["brush", "Brush", "highlighter"], ["box", "Box", "rect"]];
const RESULTS = 3;

export function remove(ed) {
  let tool = "tap", taking = false, size = 0.04;
  let now = null; // what is selected: { id, mask, shadow }, each a canvas, no shadow where none was found
  let shade = true; // whether the shadow goes too
  let line = null; // what is being drawn, in places of the edited picture
  let last = null; // the newest thing taken out: { id, which, before, after }, for another result of it
  let busy = false, begun = false, over = false;
  const act = { do: "asked", id: ed.id };
  const ask = (action) => invoke("photos", { action: { id: ed.id, ...action } });
  const place = (p) => inPhoto(p, ed.src, ed.recipe);

  // said after the work's own word is gone
  const nothing = () => setTimeout(() => { if (!over) ed.waits("Nothing found there"); setTimeout(() => ed.waits("", "Nothing found there"), 1500); });

  // one thing at a time; a word over the photo if it takes a while
  async function work(says, f) {
    if (busy || over) return;
    busy = true;
    const late = setTimeout(() => ed.waits(says), 250);
    try { await f(); } catch (e) { if (!over) ed.wrong(e); }
    clearTimeout(late);
    ed.waits("", says);
    busy = false;
    if (shown()) { bar.replaceChildren(...parts()); ed.paint(); }
  }

  async function canvas(mask, edged) {
    const on = el("canvas", { width: mask.w, height: mask.h });
    on.getContext("2d").putImageData(new ImageData(tinted(mask, await unpacked(mask), edged), mask.w, mask.h), 0, 0);
    return on;
  }
  const select = (what) => work("Selecting", async () => {
    const got = await ask({ do: "select", ask: what, selection: now?.id, how: now ? (taking ? "take" : "add") : "new" });
    if (over) return;
    if (!got.found) nothing();
    if (!got.box) { now = null; taking = false; return; }
    now = { id: got.selection, mask: await canvas(got.mask), shadow: got.shadow && await canvas(got.shadow, false) };
    last = null;
  });
  // the edit as the device leaves it, one step
  async function asked(how, from) {
    const { recipe, said } = await ask({ ...act, recipe: from, tools: { remove: how } });
    if (over) return false;
    if (!said.remove.taken) { nothing(); return false; }
    const { v, ...set } = recipe.tools.remove;
    ed.use("remove", set, v);
    ed.done();
    return true;
  }
  const spot = (at) => work("Removing", async () => { last = null; await asked({ spot: at }, ed.recipe); });
  const take = () => now && work("Removing", async () => {
    const { id } = now, before = ed.recipe;
    if (!await asked({ selection: id, which: 0, shadow: shade }, before)) return;
    now = null;
    taking = false;
    last = { id, shade, which: 0, before, after: ed.recipe };
  });
  // another way to fill the same place, in the place of the one there
  const result = (which) => which !== last.which && work("Removing", async () => {
    const { id, before, shade: shadow } = last;
    if (await asked({ selection: id, which, shadow }, before)) last = { id, shade: shadow, which, before, after: ed.recipe };
  });
  // the model that tells things apart: until it is here they are told by colour
  let model = null;
  async function looked(get = false) {
    try { model = await ask({ do: get ? "selectGet" : "selectModel" }); } catch (e) { if (shown()) ed.wrong(e); return; }
    if (!shown() || busy) return;
    bar.replaceChildren(...parts());
    if (model.getting) setTimeout(() => shown() && looked(), 1000);
  }
  function offer() {
    if (!model?.offered || model.ready) return [];
    const size = `${Math.round(model.size / 1e6)} MB`;
    return [el("i", { className: "ph-ed-line" }), model.getting ? el("span", { className: "ph-getting", role: "status", text: `${Math.floor((model.got / model.size) * 100)}% of ${size}` })
      : el("c-button", { label: `Select better (${size})`, size: "small", variant: "secondary", onclick: () => looked(true) })];
  }
  const clear = () => { now = last = null; taking = false; };

  function parts() {
    const button = ([name, label, symbol]) => Object.assign(iconButton(label, symbol, () => { tool = name; if (name === "spot") clear(); again(); }), { ariaPressed: String(tool === name) });
    const rule = () => el("i", { className: "ph-ed-line" });
    const out = TOOLS.map(button);
    if (tool === "brush") out.push(rule(), el("c-slider", { className: "ph-brush", label: "Size", min: 1, max: 20, value: Math.round(size * 100), oninput: (e) => { size = e.detail / 100; } }));
    // only while the edit is what it left: an undo or another step ends it
    if (last && last.after !== ed.recipe) last = null;
    if (now) {
      if (now.shadow) out.push(rule(), Object.assign(iconButton("Shadow", "shadow", () => { shade = !shade; again(); }), { ariaPressed: String(shade) }));
      out.push(rule(), Object.assign(iconButton("Take away", "minus", () => { taking = !taking; again(); }), { ariaPressed: String(taking) }),
        iconButton("Clear", "x", () => { clear(); again(); }), el("c-button", { label: "Remove", size: "small", onclick: take }));
    } else if (last) {
      out.push(rule(), ...Array.from({ length: RESULTS }, (_, i) => el("button", { type: "button", className: "ph-act ph-result", text: String(i + 1), ariaLabel: `Result ${i + 1}`, title: `Result ${i + 1}`, ariaPressed: String(last.which === i), onclick: () => result(i) })));
    }
    else out.push(...offer());
    return out;
  }
  const bar = el("div", { className: "ph-remove" });
  // whether this tab is the one in the strip
  const shown = () => !over && bar.isConnected;
  const again = () => { bar.replaceChildren(...parts()); ed.paint(); };

  const inside = (p) => p.x >= 0 && p.y >= 0 && p.x <= 1 && p.y <= 1;
  function down(e) {
    if (!shown() || e.button || !ed.src || busy || e.target.closest?.("button, input")) return;
    const p = ed.at(e);
    if (!inside(p)) return;
    line = { points: [p], box: ed.box };
    // spot and tap do what they do as the finger is lifted
    if (tool === "brush") ed.paint();
  }
  function move(e) {
    if (!line) return;
    for (const c of e.getCoalescedEvents?.() ?? [e]) line.points.push(ed.at(c));
    ed.paint();
  }
  function up(e) {
    if (!line) return;
    const { points, box } = line, [first] = points, end = ed.at(e);
    line = null;
    const went = Math.max(...[...points, end].map((p) => Math.hypot((p.x - first.x) * box.w, (p.y - first.y) * box.h)));
    if (e.type !== "pointerup") { ed.paint(); return; }
    const round = points.map(place);
    if (tool === "spot") { if (went < 8) spot(place(first)); return; }
    if (tool === "brush") select({ brush: { line: round, size } });
    // a press that drew nothing is a tap, whatever is in hand
    else if (tool === "tap" || went < 8) { if (went < 8) select({ point: place(first) }); }
    else if (tool === "circle") { if (round.length > 2) select({ circle: round }); }
    else {
      // straight on the page; in the photo what its corners reach, if it is turned
      const b = boxOf(first, end), at = [[b.x, b.y], [b.x + b.w, b.y], [b.x, b.y + b.h], [b.x + b.w, b.y + b.h]].map(([x, y]) => place({ x, y }));
      const [xs, ys] = [at.map((p) => p.x), at.map((p) => p.y)];
      const r = boxOf({ x: Math.min(...xs), y: Math.min(...ys) }, { x: Math.max(...xs), y: Math.max(...ys) });
      if (r.w && r.h) select({ box: r });
    }
    ed.paint();
  }
  const two = () => { line = null; ed.paint(); };
  const hears = [["pointerdown", down], ["pointermove", move], ["pointerup", up], ["pointercancel", up], ["two", two]];
  for (const [type, f] of hears) ed.stage.addEventListener(type, f);

  return {
    tools() {
      // the photo is read before the first tap
      if (!begun) { begun = true; ask({ do: "selecting" }).catch((e) => { if (shown()) ed.wrong(e); }); setTimeout(looked); }
      bar.replaceChildren(...parts());
      return [bar];
    },
    let() { line = null; },
    draw(g, b) {
      if (!ed.src) return;
      g.save();
      g.beginPath();
      g.rect(b.x, b.y, b.w, b.h);
      g.clip();
      if (now) {
        g.save();
        g.transform(...onto(b, ed.src, ed.recipe));
        if (shade && now.shadow) g.drawImage(now.shadow, 0, 0, 1, 1);
        g.drawImage(now.mask, 0, 0, 1, 1);
        g.restore();
      }
      if (line && tool !== "tap" && tool !== "spot") {
        const at = line.points.map((p) => [b.x + p.x * b.w, b.y + p.y * b.h]);
        g.lineCap = g.lineJoin = "round";
        g.beginPath();
        if (tool === "box") { const r = boxOf(line.points[0], line.points.at(-1)); g.rect(b.x + r.x * b.w, b.y + r.y * b.h, r.w * b.w, r.h * b.h); } else {
          at.forEach((p, i) => g[i ? "lineTo" : "moveTo"](...p));
          if (at.length === 1) g.lineTo(...at[0]);
        }
        const wide = Math.hypot(...onto(b, ed.src, ed.recipe).slice(0, 2)) * size;
        for (const [color, w] of tool === "brush" ? [["rgba(255, 190, 60, .5)", wide]] : [["rgba(10, 25, 45, .7)", 4 * devicePixelRatio], ["#fff", 2 * devicePixelRatio]]) { g.strokeStyle = color; g.lineWidth = w; g.stroke(); }
      }
      g.restore();
    },
    idle: () => false,
    key(e) {
      if (e.key === "Escape" && (now || line)) { clear(); line = null; again(); return true; }
      if ((e.key === "Enter" || e.key === "Delete" || e.key === "Backspace") && now) { take(); return true; }
      return false;
    },
    leave() { over = true; for (const [type, f] of hears) ed.stage.removeEventListener(type, f); },
  };
}
