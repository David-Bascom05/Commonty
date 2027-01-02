// The editor's crop (docs/design/photos.md, Editing): the frame's handles, the
// photo dragged or zoomed under it, and the shapes it can be held to. The
// frame moves under the hand; let go, it is brought to fill the room.
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { turned } from "./frame.js";
import { whole, tidy, shape, resizedCrop, movedCrop, scaledCrop, shaped, grabbed, pixels } from "./crop.js";

const RATIOS = [["Free", 0], ["Original", -1], ["Square", 1, "1:1"], ["4:5", 5 / 4], ["4:3", 4 / 3], ["3:2", 3 / 2], ["16:9", 16 / 9]];
const STANDS = "4:5"; // the one that is upright, whatever the photo is

export function cropper(ed) {
  const { stage } = ed;
  let ratio = "Free", tall = false; // tall: that shape on its side
  let wanted = null; // the crop last made by hand: what a shape is made from
  const downs = new Map();
  let from = null, resting = 0;
  const size = () => turned(ed.src, ed.recipe), crop = () => ed.recipe.crop ?? whole;
  const cut = el("div", { className: "ph-ed-cut" }, ...["nw", "n", "ne", "e", "se", "s", "sw", "w"].map((h) => el("i", { dataset: { h } })));

  const value = () => {
    const [, v] = RATIOS.find(([name]) => name === ratio), s = size(), r = v < 0 ? s.w / s.h : v;
    return r && tall ? 1 / r : r;
  };
  const picks = RATIOS.map(([name, v, said = name]) => {
    // its symbol: the shape itself
    const mark = el("i", { className: `ph-shape${v ? "" : " free"}` });
    const b = iconButton(name, "crop", () => pick(name));
    b.value = name;
    b.replaceChildren(mark, el("span", { text: said }));
    return Object.assign(b, { mark, ratio: v });
  });
  const swap = iconButton("Turn the frame on its side", "swap", () => {
    letGo();
    if (ratio === "Free") { to(shaped(crop(), 1 / shape(crop(), size()), size())); return; }
    tall = !tall;
    to(shaped(wanted ?? crop(), value(), size()));
  });
  const much = el("output", { className: "ph-pixels", title: "Size in pixels" });
  const tools = el("div", { className: "ph-shapes", role: "toolbar", ariaLabel: "Shape" }, ...picks, swap, much);

  function pick(name) {
    letGo();
    const s = ed.recipe.crop ? pixels(ed.src, ed.recipe) : size();
    ratio = name;
    tall = name === STANDS || (name !== "Original" && s.h > s.w);
    if (name === "Free") { show(); return; }
    to(shaped(wanted ?? crop(), value(), size()));
  }
  // the frame moved there at once, a step of its own
  function to(c) {
    const r = ed.recipe, b = ed.box;
    ed.framed(tidy(c), r, standing(c, b, crop()));
    ed.settle();
    ed.done();
    show();
  }
  // where a crop stands on the page while `was` stands in `b`
  const standing = (c, b, was) => { const [w, h] = [b.w / was.w, b.h / was.h]; return { x: b.x + (c.x - was.x) * w, y: b.y + (c.y - was.y) * h, w: c.w * w, h: c.h * h }; };

  function show() {
    if (!ed.src) return;
    // a shape no longer the photo's (undone, turned) is not the one picked
    const is = shape(crop(), size()), like = (v) => Math.abs(is / v - 1) < 0.01;
    if (ratio !== "Free" && !like(value())) { if (like(1 / value())) tall = !tall; else ratio = "Free"; }
    const s = size(), out = pixels(ed.src, ed.recipe), upright = ratio === "Free" ? false : tall;
    for (const b of picks) {
      b.ariaPressed = String(b.value === ratio);
      const v = b.ratio < 0 ? s.w / s.h : b.ratio || 1.25, r = b.ratio && (b.value === ratio ? upright : upright || b.value === STANDS) ? 1 / v : v;
      b.mark.style.width = `${Math.round(18 * Math.min(1, r))}px`;
      b.mark.style.height = `${Math.round(18 * Math.min(1, 1 / r))}px`;
    }
    much.textContent = `${out.w} × ${out.h}`;
  }

  // --- the hands
  const place = (e) => { const r = stage.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
  const begin = (e, name) => { from = { recipe: ed.recipe, crop: crop(), box: ed.hold(), at: place(e), name, moved: false }; };
  const spread = () => { const [a, b] = [...downs.values()]; return { d: Math.max(1, Math.hypot(a.x - b.x, a.y - b.y)), x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }; };
  function set(c, box) {
    from.moved = true;
    ed.framed(tidy(c), from.recipe, box);
    show();
  }
  // what is in hand is put down: a step, and the frame fills the room again
  function letGo() {
    clearTimeout(resting);
    if (!from) return;
    const { moved } = from;
    from = null;
    stage.classList.remove("framing");
    if (!moved) { ed.settle(); return; }
    wanted = crop();
    ed.settle();
    ed.done();
  }
  // before the photo's own zooming hears it (shared/photo/look.js)
  const hear = (type, f) => stage.addEventListener(type, (e) => { if (!ed.cutting()) return; e.stopImmediatePropagation(); f(e); }, { capture: true, passive: false });
  hear("pointerdown", (e) => {
    if ((e.pointerType === "mouse" && e.button !== 0) || downs.size === 2) return;
    letGo();
    ed.stepped();
    downs.set(e.pointerId, place(e));
    const p = place(e);
    begin(e, downs.size === 1 ? grabbed(p.x, p.y, ed.box, e.pointerType === "touch" ? 28 : 18) : "");
    if (downs.size === 2) from.pinch = spread();
    stage.classList.add("framing");
    try { stage.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
  });
  hear("pointermove", (e) => {
    const p = place(e);
    if (!downs.has(e.pointerId)) { if (!from) stage.dataset.grab = grabbed(p.x, p.y, ed.box, 18) || "photo"; return; }
    downs.set(e.pointerId, p);
    if (!from) return;
    const { box: b, crop: c } = from, all = { w: b.w / c.w, h: b.h / c.h };
    if (from.pinch) {
      const now = spread(), was = from.pinch;
      const k = scaledCrop(c, now.d / was.d, { x: (was.x - b.x) / b.w, y: (was.y - b.y) / b.h }, size()), z = c.w / k.w;
      set(movedCrop(k, (now.x - was.x) / all.w / z, (now.y - was.y) / all.h / z), b);
      return;
    }
    const [dx, dy] = [p.x - from.at.x, p.y - from.at.y];
    if (!from.moved && Math.hypot(dx, dy) < 2) return;
    if (!from.name) { if (ed.recipe.crop) set(movedCrop(c, dx / all.w, dy / all.h), b); return; }
    // the edge goes as far as the hand did, wherever on it the press was
    const q = { x: (from.name.includes("w") ? c.x : c.x + c.w) + dx / all.w, y: (from.name.includes("n") ? c.y : c.y + c.h) + dy / all.h };
    const next = resizedCrop(c, from.name, q, size(), value() || (e.shiftKey ? shape(c, size()) : 0));
    set(next, standing(next, b, c));
  });
  const up = (e) => { if (!downs.delete(e.pointerId)) return; letGo(); };
  hear("pointerup", up);
  hear("pointercancel", up);
  // zoomed about a place on the page; one step once it has rested
  function by(k, e) {
    if (downs.size) return;
    if (!from) { ed.stepped(); begin(e ?? { clientX: 0, clientY: 0 }, ""); }
    const b = from.box, p = e ? place(e) : { x: b.x + b.w / 2, y: b.y + b.h / 2 }, part = (v) => Math.max(0, Math.min(1, v));
    set(scaledCrop(crop(), k, { x: part((p.x - b.x) / b.w), y: part((p.y - b.y) / b.h) }, size()), b);
    stage.classList.add("framing");
    clearTimeout(resting);
    resting = setTimeout(letGo, 350);
  }
  hear("wheel", (e) => {
    e.preventDefault();
    const dy = e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1);
    if (dy) by(Math.exp(-Math.max(-30, Math.min(30, dy)) / (e.ctrlKey ? 100 : 200)), e);
  });
  let pinched = 1;
  hear("gesturestart", (e) => { e.preventDefault(); pinched = 1; });
  hear("gesturechange", (e) => { e.preventDefault(); by(e.scale / pinched, e); pinched = e.scale; });
  return { cut, tools, swap, show, by, let: letGo, forget() { wanted = null; } };
}
