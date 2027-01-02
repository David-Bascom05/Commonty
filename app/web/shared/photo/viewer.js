// The photo viewer every app opens (docs/design/photos.md, Browsing): one
// picture over the whole window, zoomed and moved by look.js, arrows to the
// ones beside it and its details under it. It knows no app: it is handed
// what it shows and what it may do.
"use strict";

import { handheld } from "../../kit/handheld.js";
import { el } from "../../kit/dom.js";
import { iconButton, arrows } from "./parts.js";
import { follow } from "./follow.js";
import { strip } from "./strip.js";
import { look, deep, fitted, called, onPixel } from "./look.js";

// how long the bar and the buttons stay once nothing moves
const REST = 2000;

// `title`: what stands beside Back, `actions`: the bar's buttons, along the foot
// on a phone, `above`: those that stay at the top there ("details" in either
// list is its own). `step(way)`: the one beside it asked for. `close()`: Escape. `again(id)`: its picture
// for the stage's size now. `beside(way)`: { p, size }, the picture of the one
// there and its original's size, for a finger to draw in. `small(n)`, `go(n,
// quick)`: the strip along the foot (strip.js). `original(id)`: { w, h, url(level, column, row) }
// once its own pixels can be read, `letGo(id)` when they are not needed.
// `keys`: the app's own, by their names, each once a press.
export function viewer({ title = null, above = [], actions, step, close, again, beside = () => null, small = null, go = null, original, letGo, keys: own = {} }) {
  const stage = el("div", { className: "ph-stage" });
  const info = el("aside", { className: "ph-info", ariaLabel: "Details" });
  const side = (way) => { if (!eye.moving) step(way); };
  const [back, on] = arrows(side);
  const much = el("button", { type: "button", className: "ph-much", title: "Fit to the window (0)", onclick: () => eye.fit() });
  const waits = el("span", { className: "ph-waits", role: "status" });
  const zoom = el("div", { className: "ph-zoom", hidden: true }, waits, iconButton("Zoom out", "minus", () => eye.by(1 / 1.5), { key: "-" }), much, iconButton("Zoom in", "plus", () => eye.by(1.5), { key: "+" }));
  // the details are under the photo: scrolled to, or by the button and "i"
  // on a phone a sheet over the lower part, the photo in sight above it
  const far = () => Math.min(info.offsetHeight, Math.round(left.offsetHeight * (handheld() ? 0.6 : 1)));
  const toDetails = () => root.scrollTo({ top: root.scrollTop > 8 ? 0 : far(), behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  const ours = (a) => (a === "details" ? iconButton("Details", "info", toDetails, { key: "i" }) : a);
  const bar = el("div", { className: "ph-bar" }, iconButton("Back", "back", close, { key: "Esc" }), title, el("span", { className: "grow" }),
    ...above.map(ours), el("div", { className: "ph-acts" }, ...actions.map(ours)));
  const foot = small ? strip({ beside: small, go: (n, quick) => { wake(); go(n, quick); } }) : null;
  const left = el("div", { className: "ph-left" }, stage, bar, back, on, zoom, foot?.el);
  // the photo stands still until the details have come up to its foot, and
  // goes up with them from there: nothing empty between the two
  const stand = el("div", { className: "ph-stand" }, left);
  const root = el("div", { className: "ph-viewer" }, stand, info);
  let under = 0; // what is empty under it
  const empties = (n) => { if (n !== under) { under = n; root.style.setProperty("--under", `${n}px`); } };
  back.hidden = on.hidden = true;
  // the strip once the first photo is on the screen, or its video plays; or
  // after a second, where neither comes
  let waiting = 0;
  const begins = (ms) => { if (!foot) return; clearTimeout(waiting); waiting = setTimeout(() => foot.begin(), ms); };
  begins(1000);
  stage.addEventListener("playing", () => begins(200), { capture: true, once: true });

  // the picture there now: { id, box, img, layer, sharp }
  let shown = null;
  const hand = follow({ stage, root, close, step, details: far, beside: (way) => { const o = beside(way); return o && { p: o.p, place: (img) => sizeOf(img, o.size) }; } });
  const eye = look(stage, {
    hand,
    // its bar and buttons are over the photo: a pinch on them is the photo's
    over: left,
    there: () => Boolean(shown),
    // its details are under it: the wheel goes down to them, and up again
    below: (down) => down || root.scrollTop > 0,
    drawn(l) {
      if (!shown) return;
      const v = l.view;
      shown.box.style.cssText = `left:${onPixel(v.x, devicePixelRatio)}px;top:${onPixel(v.y, devicePixelRatio)}px;width:${l.pic.w * v.s}px;height:${l.pic.h * v.s}px`;
      if (v.s === 1) empties(Math.max(0, Math.floor(l.box().h - v.y - l.pic.h)));
      const percent = l.percent();
      shown.box.classList.toggle("pixels", percent >= 200);
      much.textContent = called(v.s, percent);
      much.title = v.s === 1 ? `${percent} % of its own size` : "Fit to the window (0)";
      shown.layer.hidden = v.s === 1 && !shown.coarse;
      if (v.s === 1 && !shown.coarse) return;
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
      // left meanwhile: said again now that it is there, for the device may
      // have heard the first word before it began
      if (shown !== s) { if (shown?.id !== s.id || !shown.asked) letGo(s.id); return; }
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
    s.coarse = isCoarse(s);
    eye.resize(() => sizeOf(img, eye.original));
  };
  // a part of a photo (`size.part`) larger in the original than in this
  // picture is drawn from the original without zooming
  const isCoarse = (s) => Boolean(s.size?.part) && sizeOf(s.img, s.size).w * devicePixelRatio > s.img.naturalWidth * 1.02;
  let refit = 0;
  const seen = new ResizeObserver(() => {
    if (!shown) return;
    eye.resize(() => sizeOf(shown.img, eye.original));
    shown.coarse = isCoarse(shown);
    clearTimeout(refit);
    refit = setTimeout(() => {
      const s = shown;
      if (s) again(s.id).then((img) => { if (img && shown === s) swap(s, img); });
    }, 200);
  });
  seen.observe(stage);

  // The bar and the buttons: there while something moves, and for as long as
  // one of them has the keyboard or the mouse on it, or its menu is open.
  // Not seen they are still there for a screen reader, which brings them back
  // (a button the mouse pressed has the focus too, and nobody's keyboard)
  let rest = 0, byKeys = false;
  const OURS = ".ph-bar button, .ph-step, .ph-zoom button, .ph-strip, .ph-controls :is(button, input)";
  const used = () => foot?.busy || (byKeys && left.querySelector(OURS.replace(/[^,]+/g, "$&:focus"))) || left.querySelector(OURS.replace(/[^,]+/g, "$&[aria-expanded=true]"))
    || (!left.classList.contains("touch") && left.querySelector(OURS.replace(/[^,]+/g, "$&:hover"))) || document.querySelector("[role=menu]:not([hidden]), .c-veil");
  const sleep = () => { clearTimeout(rest); if (used()) rest = setTimeout(sleep, REST); else left.classList.remove("awake"); };
  const wake = () => { left.classList.add("awake"); clearTimeout(rest); rest = setTimeout(sleep, REST); };
  const byHand = (touch) => left.classList.toggle("touch", touch);
  byHand(matchMedia("(pointer: coarse)").matches);
  // over the page itself: a mouse that comes back from a menu is heard too
  let tapped = null, woken = -Infinity;
  // (a page that changes under a mouse at rest says it moved, to where it is)
  let mouse = "";
  left.addEventListener("pointermove", (e) => {
    const at = `${e.clientX} ${e.clientY}`;
    if (e.pointerType === "touch" || at === mouse) return;
    mouse = at;
    byHand(false);
    wake();
  });
  // a finger on the photo is ours alone: else the browser sees a throw in it,
  // and the next tap, on whatever is there by then, only stops that
  stage.addEventListener("touchmove", (e) => { if (e.cancelable) e.preventDefault(); }, { passive: false });
  let pressed = -Infinity;
  left.addEventListener("pointerdown", (e) => {
    pressed = e.timeStamp;
    byKeys = false;
    byHand(e.pointerType === "touch");
    if (e.pointerType !== "touch" || e.target.closest("button, .ph-strip, .ph-controls")) { tapped = null; wake(); return; }
    tapped = e.isPrimary ? { x: e.clientX, y: e.clientY, at: e.timeStamp } : null;
  });
  // a tap on the photo brings them, and the next takes them away
  left.addEventListener("pointerup", (e) => {
    const t = tapped;
    tapped = null;
    if (!t || e.timeStamp - t.at > 400 || Math.hypot(e.clientX - t.x, e.clientY - t.y) > 10) return;
    if (left.classList.contains("awake")) { clearTimeout(rest); left.classList.remove("awake"); } else { woken = e.timeStamp; wake(); }
  });
  // the tap that brought them presses none of them: its click comes after it,
  // and finds the button that stands there by then
  left.addEventListener("click", (e) => { if (e.timeStamp - woken < 400) { e.stopPropagation(); e.preventDefault(); } woken = -Infinity; }, true);
  left.addEventListener("focusin", (e) => { byKeys = e.timeStamp - pressed > 50; wake(); });
  left.addEventListener("wheel", wake, { passive: true });
  wake();
  // Escape: out of the photo, whatever has the focus and however it is looked
  // at. Heard before the page's others, so an open menu or question, which it
  // closes, is still seen to be open; not for a key held down since the
  // editor, nor one that ends a video's full screen
  const out = (k) => {
    if (k.key !== "Escape" || k.repeat || k.isComposing || document.fullscreenElement || k.target.closest?.("c-header input")
      || document.querySelector(".c-veil, [role=menu]:not([hidden])")) return;
    k.preventDefault();
    // words being written are kept, as when their field is left
    if (info.contains(document.activeElement)) document.activeElement.blur();
    close();
  };
  document.addEventListener("keydown", out, true);
  const keys = (k) => {
    if (k.ctrlKey || k.metaKey || k.altKey || k.target.closest?.("input, textarea, select, [contenteditable], .c-veil")) return;
    const f = { ArrowRight: () => side(1), ArrowLeft: () => side(-1), i: toDetails, I: toDetails,
      ...(shown ? { "+": () => eye.by(1.5), "=": () => eye.by(1.5), "-": () => eye.by(1 / 1.5), 0: () => eye.fit() } : {}) }[k.key]
      // held down it is one press: a held Delete is one photo
      ?? (k.repeat ? undefined : own[k.key] ?? own[k.key.toLowerCase()]);
    if (!f || (k.target.closest?.("video") && k.key.startsWith("Arrow"))) return;
    k.preventDefault();
    wake();
    f();
  };
  document.addEventListener("keydown", keys);

  const api = {
    root, stage, info, details: toDetails,
    // the hand is a finger, as far as it is known
    get touched() { return left.classList.contains("touch"); },
    // whether there is one before it, and one after
    ends(before, after) { back.hidden = !before; on.hidden = !after; foot?.draw(); },
    // a decoded picture; `size` its original's, where it is known
    show(id, img, size) {
      if (!shown) begins(200);
      if (shown?.img === img) {
        if (size && !shown.size && !shown.sharp) { shown.size = size; eye.known(size); }
        return;
      }
      gone();
      waits.textContent = "";
      const layer = el("div", { className: "ph-deep" });
      const box = el("div", { className: "ph-pic" }, img, layer);
      img.draggable = false;
      // (a finger may be at the next already, with those beside it drawn)
      stage.replaceChildren(box, ...stage.querySelectorAll(".ph-near"));
      shown = { id, size, box, img, layer, sharp: null, asked: false, coarse: false };
      shown.coarse = isCoarse(shown);
      zoom.hidden = false;
      eye.resize();
      eye.show(sizeOf(img, size), size ?? { w: img.naturalWidth, h: img.naturalHeight });
    },
    // the next is on its way: not zoomed any more
    fit(id) { if (shown && shown.id !== id) eye.fit(); },
    // no picture: these instead, or what the app puts there itself
    empty(...what) { gone(); shown = null; empties(0); zoom.hidden = true; waits.textContent = ""; if (what.length) stage.replaceChildren(...what); },
    leave() { document.removeEventListener("keydown", keys); document.removeEventListener("keydown", out, true); seen.disconnect(); clearTimeout(rest); clearTimeout(refit); hand.leave(); clearTimeout(waiting); foot?.leave(); gone(); shown = null; },
  };
  return api;
}
