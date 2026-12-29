// The list of pages as wide as the person draws it, by its edge or, with the edge
// chosen, the arrow keys. A double press puts it back. Kept on this device
"use strict";

import { el } from "../../kit/dom.js";

const KEPT = "pages.side", LEAST = 200, MOST = 480, USUAL = 272, STEP = 16;
export const within = (n) => (Number.isFinite(n) ? Math.round(Math.min(MOST, Math.max(LEAST, n))) : USUAL);

function kept() { try { return within(Number(localStorage.getItem(KEPT) ?? USUAL)); } catch { return USUAL; } }

export function sideEdge(wrap) {
  let width = 0, from = null;
  const set = (n) => { width = within(n); wrap.style.setProperty("--side", `${width}px`); edge.ariaValueNow = String(width); };
  const keep = () => { try { localStorage.setItem(KEPT, String(width)); } catch { /* not kept */ } };
  const edge = el("div", { className: "pside-edge", role: "separator", tabIndex: 0, ariaLabel: "Width of the list of pages", ariaOrientation: "vertical", ariaValueMin: String(LEAST), ariaValueMax: String(MOST),
    onpointerdown: (e) => { if (e.button) return; e.preventDefault(); from = { x: e.clientX, width }; edge.setPointerCapture(e.pointerId); },
    onpointermove: (e) => { if (from) set(from.width + e.clientX - from.x); },
    onpointerup: () => { if (from) { from = null; keep(); } },
    onpointercancel: () => { if (from) { set(from.width); from = null; } },
    ondblclick: () => { set(USUAL); keep(); },
    onkeydown: (e) => {
      const to = { ArrowLeft: width - STEP, ArrowRight: width + STEP, Home: LEAST, End: MOST }[e.key];
      if (to === undefined || e.ctrlKey || e.metaKey || e.altKey) return;
      e.preventDefault();
      set(to);
      keep();
    } });
  set(kept());
  return edge;
}
