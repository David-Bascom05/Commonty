// The photo viewer every app opens (docs/design/photos.md, Browsing): one
// picture over the whole window, zoomed and moved by look.js, arrows to the
// ones beside it and its details under it. It knows no app: it is handed
// what it shows and what it may do.
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "./parts.js";
import { look, deep, fitted } from "./look.js";

// how long the arrows and the zoom buttons stay once the pointer rests
const REST = 2000;

// `actions`: the bar's buttons, around its "Details" one ("details" in the
// list). `step(way)`: the one beside it asked for. `again(id)`: its picture
// for the stage's size now. `original(id)`: { w, h, url(level, column, row) }
// once its own pixels can be read, `letGo(id)` when they are not needed.
export function viewer({ actions, step, again, original, letGo }) {
  const stage = el("div", { className: "ph-stage" });
  const info = el("aside", { className: "ph-info", ariaLabel: "Details" });
  const side = (way) => { if (!eye.moving) step(way); };
  const back = iconButton("Previous", "back", () => side(-1), { className: "ph-step" });
  const on = iconButton("Next", "back", () => side(1), { className: "ph-step ph-next" });
  const much = el("button", { type: "button", className: "ph-much", title: "Fit to the window (0)", onclick: () => eye.fit() });
  const waits = el("span", { className: "ph-waits", role: "status" });
  const zoom = el("div", { className: "ph-zoom", hidden: true }, waits, iconButton("Zoom out", "minus", () => eye.by(1 / 1.5), { key: "-" }), much, iconButton("Zoom in", "plus", () => eye.by(1.5), { key: "+" }));
  // the details are under the photo: scrolled to, or by the button and "i"
  const toDetails = () => root.scrollTo({ top: root.scrollTop > 8 ? 0 : Math.min(info.offsetHeight, left.offsetHeight), behavior: "smooth" });
  const bar = el("div", { className: "ph-bar" }, ...actions.map((a) => (a === "details" ? iconButton("Details", "info", toDetails, { key: "i" }) : a)));
  const left = el("div", { className: "ph-left" }, stage, bar, back, on, zoom);
  const root = el("div", { className: "ph-viewer" }, left, info);
  back.hidden = on.hidden = true;

  // the picture there now: { id, box, img, layer, sharp }
  let shown = null;
  const eye = look(stage, {
    swipe: (way) => step(way),
    drawn(l) {
      if (!shown) return;
      const v = l.view;
      const px = (n) => (v.s === 1 ? Math.round(n * devicePixelRatio) / devicePixelRatio : n);
      shown.box.style.cssText = `left:${px(v.x)}px;top:${px(v.y)}px;width:${l.pic.w * v.s}px;height:${l.pic.h * v.s}px`;
      shown.box.classList.toggle("pixels", l.pixel() >= 2);
      much.textContent = l.bigger();
      shown.layer.hidden = v.s === 1;
      if (v.s === 1) return;
      sharpen(shown);
      shown.sharp?.show(v, l.box(), l.pic, l.original);
    },
  });
  // The person zoomed: the original's own pixels, from this device or read
  // from the boxes meanwhile; until then what is here is what is zoomed
  function sharpen(s) {
    if (s.asked) return;
    s.asked = true;
    const late = setTimeout(() => { if (shown === s) waits.textContent = "Loading the original"; }, 150);
    original(s.id).then((o) => {
      if (shown !== s) return;
      s.sharp = deep(s.layer, o.url);
      eye.known({ w: o.w, h: o.h });
    }, () => { /* no original this device can draw: the screen's picture stays */ }).finally(() => { clearTimeout(late); if (shown === s) waits.textContent = ""; });
  }
  function gone() {
    if (!shown?.asked) return;
    shown.sharp?.clear();
    letGo(shown.id);
  }
  // fitted for this window it is drawn one for one; another size's picture
  // fits it, one made for a narrower window as far as the original goes
  const sizeOf = (img, original) => {
    const own = { w: img.naturalWidth / devicePixelRatio, h: img.naturalHeight / devicePixelRatio };
    const b = eye.box(), all = fitted(b, own);
    if (own.w > b.w + 1 || own.h > b.h + 1) return all;
    const most = original ? Math.max(original.w, original.h) / devicePixelRatio / Math.max(own.w, own.h) : 1;
    const k = Math.min(all.w / own.w, most);
    return k * Math.max(own.w, own.h) > Math.max(own.w, own.h) + 1 ? { w: own.w * k, h: own.h * k } : own;
  };
  // the same photo's picture for this window, the view as it is
  const swap = (s, img) => {
    if (s.img === img) return;
    img.draggable = false;
    s.img.replaceWith(img);
    s.img = img;
    eye.resize(() => sizeOf(img, eye.original));
  };
  let refit = 0;
  const seen = new ResizeObserver(() => {
    if (!shown) return;
    eye.resize(() => sizeOf(shown.img, eye.original));
    clearTimeout(refit);
    refit = setTimeout(() => {
      const s = shown;
      if (s) again(s.id).then((img) => { if (img && shown === s) swap(s, img); });
    }, 200);
  });
  seen.observe(stage);

  // the arrows and the zoom buttons: there while the pointer moves
  let rest = 0;
  const wake = () => { left.classList.add("awake"); clearTimeout(rest); rest = setTimeout(() => left.classList.remove("awake"), REST); };
  left.addEventListener("pointermove", (e) => { if (e.pointerType !== "touch") wake(); });
  left.addEventListener("pointerleave", () => left.classList.remove("awake"));
  const keys = (k) => {
    if (k.ctrlKey || k.metaKey || k.altKey || k.target.closest?.("input, textarea, select, [contenteditable], .c-veil")) return;
    const f = { ArrowRight: () => side(1), ArrowLeft: () => side(-1), i: toDetails, I: toDetails,
      ...(shown ? { "+": () => eye.by(1.5), "=": () => eye.by(1.5), "-": () => eye.by(1 / 1.5), 0: () => eye.fit() } : {}) }[k.key];
    if (!f || (k.target.closest?.("video") && k.key.startsWith("Arrow"))) return;
    k.preventDefault();
    wake();
    f();
  };
  document.addEventListener("keydown", keys);

  const api = {
    root, stage, info,
    // whether there is one before it, and one after
    ends(before, after) { back.hidden = !before; on.hidden = !after; },
    // a decoded picture; `size` its original's, where it is known
    show(id, img, size) {
      if (shown?.img === img) {
        if (size && !shown.size && !shown.sharp) { shown.size = size; eye.known(size); }
        return;
      }
      gone();
      waits.textContent = "";
      const layer = el("div", { className: "ph-deep" });
      const box = el("div", { className: "ph-pic" }, img, layer);
      img.draggable = false;
      stage.replaceChildren(box);
      shown = { id, size, box, img, layer, sharp: null, asked: false };
      zoom.hidden = false;
      eye.resize();
      eye.show(sizeOf(img, size), size ?? { w: img.naturalWidth, h: img.naturalHeight });
    },
    // the next is on its way: not zoomed any more
    fit(id) { if (shown && shown.id !== id) eye.fit(); },
    // no picture: these instead, or what the app puts there itself
    empty(...what) { gone(); shown = null; zoom.hidden = true; waits.textContent = ""; if (what.length) stage.replaceChildren(...what); },
    leave() { document.removeEventListener("keydown", keys); seen.disconnect(); clearTimeout(rest); clearTimeout(refit); gone(); shown = null; },
  };
  return api;
}
