// What floats over the page (a menu, a popover, a tooltip): put beside its
// anchor and kept inside the window, closed with Esc or a press elsewhere,
// focus given back. One over another closes one at a time, the top one first
"use strict";

import { wrapTab } from "./dom.js";
import { adopt } from "./style.js";

adopt("layer", `
.c-layer { position: fixed; z-index: 60; left: 0; top: 0; max-width: calc(100vw - 16px); overflow: auto; background: var(--paper); color: var(--ink);
  border: 1px solid var(--line); border-radius: var(--r-md); box-shadow: var(--shadow-pop); animation: c-layer .1s ease-out; }
.c-layer.keep { z-index: 45; }
@keyframes c-layer { from { opacity: 0; } }
@media (prefers-reduced-motion: reduce) { .c-layer { animation: none; } }
`);

const EDGE = 8;
const stack = [];

// `panel` beside `anchor` (an element, or a point { x, y }): below it or
// above, whichever holds it (`side` "right": at its right or left, where one of
// them does), and scrolled to where it was. Reads, then writes
export function place(panel, anchor, { side = "bottom", align = "start", gap = 6 } = {}) {
  const s = panel.style, at = panel.scrollTop;
  s.left = s.top = "0";
  s.maxHeight = "";
  const a = anchor.getBoundingClientRect?.() ?? { left: anchor.x, right: anchor.x, top: anchor.y, bottom: anchor.y, width: 0 };
  const p = panel.getBoundingClientRect();
  // p.left, p.top: where 0, 0 is, which is not the window's in a blurred popup
  const top = Math.max(0, p.top) + EDGE, end = innerHeight - EDGE;
  if (side === "right" && (a.right + gap + p.width <= innerWidth - EDGE || a.left - gap - p.width >= EDGE)) {
    const h = Math.min(p.height, end - top);
    if (h < p.height) s.maxHeight = `${h}px`;
    s.left = `${(a.right + gap + p.width <= innerWidth - EDGE ? a.right + gap : a.left - gap - p.width) - p.left}px`;
    // its first line beside the anchor's
    s.top = `${Math.max(top, Math.min(a.top - 7, end - h)) - p.top}px`;
    if (at) panel.scrollTop = at;
    return;
  }
  const below = end - a.bottom - gap, above = a.top - gap - top;
  const under = side !== "top" ? p.height <= below || below >= above : p.height > above && below > above;
  const h = Math.min(p.height, Math.max(under ? below : above, 80), end - top);
  // cut short, it has a scroll bar, and may be wider for it
  if (h < p.height) s.maxHeight = `${h}px`;
  const w = h < p.height ? panel.getBoundingClientRect().width : p.width;
  const x = align === "end" ? a.right - w : align === "center" ? a.left + (a.width - w) / 2 : a.left;
  const y = under ? a.bottom + gap : a.top - gap - h;
  s.left = `${Math.max(EDGE, Math.min(x, innerWidth - EDGE - w)) - p.left}px`;
  s.top = `${Math.max(top, Math.min(y, end - h)) - p.top}px`;
  if (at) panel.scrollTop = at;
}

// where a floating panel goes: inside the popup or dialog its anchor is in,
// else with the screen, and gone with it
export function host(anchor) {
  if (anchor?.closest?.(".c-toasts")) return document.body;
  return anchor?.closest?.(".c-veil, dialog") ?? document.fullscreenElement ?? document.getElementById("view") ?? document.body;
}

function onKey(e) {
  prune();
  const l = stack[stack.length - 1];
  if (!l || asks(l)) return;
  if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); l.close(); return; }
  if (e.key !== "Tab" || !l.panel.contains(document.activeElement)) return;
  if (l.tabCloses) { e.stopImmediatePropagation(); l.close(); return; }
  wrapTab(e, l.panel);
  // (a field in it may have its own use for the key: popup.js leaves it alone too)
  if (e.defaultPrevented) e.stopImmediatePropagation();
}
function onPress(e) {
  prune();
  for (let i = stack.length - 1; i >= 0; i--) {
    const l = stack[i];
    if (l.panel.contains(e.target) || l.anchor?.contains?.(e.target) || asks(l)) return;
    l.close(false);
  }
}
let waiting = 0;
function onMove(e) {
  if (waiting || (e.type === "scroll" && stack.some((l) => l.panel.contains(e.target)))) return;
  waiting = requestAnimationFrame(() => {
    waiting = 0;
    prune();
    for (const l of [...stack]) if (l.anchor) place(l.panel, l.anchor, l.opts); else l.close(false);
  });
}
// a press in a message, or in another window, reaches this page only as a
// lost focus. One that keeps (`keep`: it asks for something the person writes,
// or for a file of the system's) stays: only a press on the page closes it
function onBlur() { for (const l of [...stack].reverse()) { if (l.keep) return; l.close(false); } }
// a question over one that keeps: it answers the keys and the presses
const asks = (l) => l.keep && [...document.querySelectorAll(".c-veil")].some((v) => !v.contains(l.panel));
// panels that went with their screen, or whose anchor did
function prune() {
  // the page drawn anew: the same thing on it, where its opener can find it
  for (const l of stack) if (l.anchor && !l.anchor.isConnected) l.anchor = l.find?.() ?? l.anchor;
  for (const l of [...stack].reverse()) if (!l.panel.isConnected || (l.anchor && !l.anchor.isConnected)) l.close(false);
}

function listen(on) {
  const f = on ? "addEventListener" : "removeEventListener";
  // the window's capture comes before popup.js's on the document: Esc closes
  // the menu in a popup, not the popup
  window[f]("keydown", onKey, true);
  window[f]("pointerdown", onPress, true);
  window[f]("scroll", onMove, true);
  window[f]("resize", onMove);
  window[f]("blur", onBlur);
}

// every one closed, what had the focus before them has it again
export function closeAll() { for (const l of [...stack].reverse()) l.close(); }

// open `panel`; answers its close(giveFocusBack = true)
export function open(panel, { anchor = null, at = null, tabCloses = false, keep = false, find = null, onclose = null, ...opts }) {
  const back = document.activeElement;
  // its screen went while it was on its way (a lock)
  if (!at && anchor?.isConnected === false) { if (onclose) queueMicrotask(onclose); return () => {}; }
  panel.classList.add("c-layer");
  panel.classList.toggle("keep", keep);
  if (anchor?.closest?.(".c-dark")) panel.classList.add("c-dark");
  host(anchor).append(panel);
  // put right when what is in it comes later, or grows
  // in the next frame: placed inside the observer it changes the size told of
  let next = 0;
  const grown = new ResizeObserver(() => {
    cancelAnimationFrame(next);
    next = requestAnimationFrame(() => { if (at || l.anchor?.isConnected) place(panel, at ?? l.anchor, opts); });
  });
  place(panel, at ?? anchor, opts);
  grown.observe(panel);
  if (!stack.length) listen(true);
  const l = { panel, anchor: at ? null : anchor, find, opts, tabCloses, keep, close(giveBack = true) {
    const i = stack.indexOf(l);
    if (i < 0) return;
    // what was opened from this one goes first
    for (const over of stack.slice(i + 1).reverse()) over.close(false);
    stack.splice(i, 1);
    if (!stack.length) listen(false);
    grown.disconnect();
    cancelAnimationFrame(next);
    panel.remove();
    if (giveBack && back?.isConnected) back.focus({ preventScroll: true });
    onclose?.();
  } };
  stack.push(l);
  return l.close;
}
