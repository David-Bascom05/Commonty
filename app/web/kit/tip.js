// A tooltip: el(..., { dataset: { tip: "Rotate" } }) and this module loaded.
// One listener and one tooltip for the whole page. Shown to a resting mouse
// or a keyboard's focus; it repeats a name the control has already, so
// screen readers are not told twice.
// A plain `title` is shown by it too, in place of the system's own tooltip:
// that one is a window over the page, and a click that lands on it is lost.
// `data-keys`: the keys that do the same, shown beside it as key caps.
// Where the title only repeats the words beside it, it shows when they are cut
"use strict";

import { el } from "./dom.js";
import { caps } from "./keys.js";
import { host, place } from "./layer.js";
import { adopt } from "./style.js";

adopt("tip", `
.c-tip { position: fixed; z-index: 90; left: 0; top: 0; max-width: 260px; padding: 6px 10px; border-radius: var(--r-sm); background: var(--navy-deep); color: #fff; white-space: pre-line; overflow-wrap: anywhere;
  font: 500 var(--t-xs)/1.35 var(--sans); box-shadow: var(--shadow-pop); pointer-events: none; }
.c-dark ~ .c-tip, .c-tip.c-dark { background: var(--paper); }
.c-tip .c-keys { margin-left: 8px; vertical-align: 1px; } .c-tip .c-keys kbd { border-color: rgba(255, 255, 255, .3); background: transparent; color: inherit; }
@media (forced-colors: active) { .c-tip { border: 1px solid CanvasText; } }
`);

const REST = 500;
// one with nothing to say now is none
const HAS = "[data-tip]:not([data-tip=''])";
let on = null, timer = 0, tip = null;

// the titles under the mouse, kept here while it is on them (WebKit looks
// past an empty title to those around it, so all of them)
let kept = new Map();
function keep(from) {
  const all = new Map();
  for (let t = from?.closest?.("[title]:not(iframe)"); t; t = t.parentElement?.closest("[title]:not(iframe)")) {
    // an SVG element's title attribute has no property to write it by: left to the system
    if (!(t instanceof HTMLElement)) continue;
    const now = t.getAttribute("title"), had = kept.get(t);
    // a button with no other name keeps this one meanwhile
    const names = had?.names ?? Boolean(now && !t.hasAttribute("aria-label") && !t.textContent.trim());
    if (now) t.title = "";
    if (now && names) t.ariaLabel = now;
    if (now || had) all.set(t, { words: now || had.words, names });
  }
  for (const [t, { words, names }] of kept) {
    if (all.has(t)) continue;
    if (t.getAttribute("title") === "") t.title = words;
    if (names) t.removeAttribute("aria-label");
  }
  kept = all;
}
const bare = (s) => s.replace(/\s+/g, "");
const cut = (t) => [t, ...t.querySelectorAll("*")].some((e) => {
  const s = getComputedStyle(e);
  return (s.overflowX !== "visible" && e.scrollWidth > e.clientWidth) || (s.overflowY !== "visible" && e.scrollHeight > e.clientHeight + 2);
});
// what there is to say of an element now
function words(t) {
  if (t.dataset.tip) return t.dataset.tip;
  const said = kept.get(t)?.words ?? "";
  return said && bare(t.textContent).includes(bare(said)) && !cut(t) ? "" : said;
}

function hide() {
  clearTimeout(timer);
  tip?.remove();
  on = null;
}
function show(t) {
  const said = t.isConnected && t.ariaExpanded !== "true" ? words(t) : "";
  if (!said) return;
  tip ??= el("div", { className: "c-tip", ariaHidden: "true" });
  const keys = t.dataset.keys;
  tip.textContent = keys && said.endsWith(` (${keys})`) ? said.slice(0, -keys.length - 3) : said;
  if (keys) tip.append(caps(keys));
  tip.classList.toggle("c-dark", Boolean(t.closest(".c-dark")));
  host(t).append(tip);
  place(tip, t, { side: "top", align: "center", gap: 6 });
}
function over(e) {
  if (e.pointerType !== "touch") keep(e.target);
  const t = e.target.closest?.(`${HAS}, [title]:not(iframe)`) ?? null;
  if (t === on) return;
  hide();
  if (!t || e.pointerType === "touch") return;
  on = t;
  timer = setTimeout(() => show(t), REST);
}
document.addEventListener("pointerover", over);
// a title set anew under the mouse, and the mouse gone from the window
document.addEventListener("pointermove", (e) => { for (const t of kept.keys()) if (t.getAttribute("title")) { keep(e.target); break; } });
document.addEventListener("pointerout", (e) => { if (!e.relatedTarget && kept.size) { hide(); keep(null); } });
document.addEventListener("focusin", (e) => {
  const t = e.target.closest?.(HAS);
  let keyed = false;
  try { keyed = e.target.matches(":focus-visible"); } catch { /* an older WebKit: mouse only */ }
  hide();
  if (t && keyed) { on = t; show(t); }
});
for (const gone of ["focusout", "pointerdown", "keydown"]) document.addEventListener(gone, hide, true);
window.addEventListener("scroll", hide, true);
window.addEventListener("resize", hide);
