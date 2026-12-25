// A tooltip: el(..., { dataset: { tip: "Rotate" } }) and this module loaded.
// One listener and one tooltip for the whole page. Shown to a resting mouse
// or a keyboard's focus; it repeats a name the control has already, so
// screen readers are not told twice
"use strict";

import { el } from "./dom.js";
import { host, place } from "./layer.js";
import { adopt } from "./style.js";

adopt("tip", `
.c-tip { position: fixed; z-index: 90; left: 0; top: 0; max-width: 260px; padding: 6px 10px; border-radius: var(--r-sm); background: var(--navy-deep); color: #fff;
  font: 500 var(--t-xs)/1.35 var(--sans); box-shadow: var(--shadow-pop); pointer-events: none; }
.c-dark ~ .c-tip, .c-tip.c-dark { background: var(--paper); }
@media (forced-colors: active) { .c-tip { border: 1px solid CanvasText; } }
`);

const REST = 500;
// one with nothing to say now is none
const HAS = "[data-tip]:not([data-tip=''])";
let on = null, timer = 0, tip = null;

function hide() {
  clearTimeout(timer);
  tip?.remove();
  on = null;
}
function show(t) {
  if (!t.isConnected || !t.dataset.tip || t.ariaExpanded === "true") return;
  tip ??= el("div", { className: "c-tip", ariaHidden: "true" });
  tip.textContent = t.dataset.tip;
  tip.classList.toggle("c-dark", Boolean(t.closest(".c-dark")));
  host(t).append(tip);
  place(tip, t, { side: "top", align: "center", gap: 6 });
}
function over(e) {
  const t = e.target.closest?.(HAS) ?? null;
  if (t === on) return;
  hide();
  if (!t || e.pointerType === "touch") return;
  on = t;
  timer = setTimeout(() => show(t), REST);
}
document.addEventListener("pointerover", over);
document.addEventListener("focusin", (e) => {
  const t = e.target.closest?.(HAS);
  let keyed = false;
  try { keyed = e.target.matches(":focus-visible"); } catch { /* an older WebKit: mouse only */ }
  hide();
  if (t && keyed) { on = t; show(t); }
});
for (const gone of ["focusout", "pointerdown", "keydown"]) document.addEventListener(gone, hide, true);
window.addEventListener("scroll", hide, true);
