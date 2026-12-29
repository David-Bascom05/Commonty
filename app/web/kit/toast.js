// What just happened, said for a moment at the foot of the window, with Undo
// where it can be taken back.
//   toast("Moved to Trash", { undo: () => restore() });
//   toast("Saved Trip.pdf", { actions: [["Open", () => open()]] });
//   toast(e, { tone: "error" });     an error, a failure or a string
// An error has Copy details, and stays until closed or 30 s untouched. It
// waits while the mouse or the focus is on it; three at most
"use strict";

import { el, icon } from "./dom.js";
import { beside, failure, keep } from "./failure.js";
import { adopt } from "./style.js";

adopt("toast", `
.c-toasts { position: fixed; left: 50%; bottom: 32px; z-index: 80; transform: translateX(-50%); display: flex; flex-direction: column; align-items: center; gap: var(--s2); width: max-content; max-width: min(640px, calc(100vw - 32px)); }
/* under a menu that is open, in a popup too: what is picked there is never covered */
:root:has(.c-layer) .c-toasts { z-index: 59; } :root:has(.c-veil .c-layer) .c-toasts { z-index: 49; }
.c-toast { display: flex; align-items: center; gap: var(--s3); max-width: 100%; min-height: 46px; padding: 6px 8px 6px 18px; border-radius: var(--r-md); background: var(--navy); color: #fff; font: 500 var(--t) var(--sans); box-shadow: var(--shadow-pop); animation: c-toast .15s ease-out; }
@keyframes c-toast { from { opacity: 0; transform: translateY(8px); } }
.c-toast .words { flex: 1; padding: 6px 0; overflow-wrap: anywhere; }
.c-toast > .icon { color: #7CCBA2; }
.c-toast.error { background: var(--warn-bg); color: var(--warn-ink); border: 1px solid #E9C2B4; } .c-toast.error > .icon { color: inherit; }
.c-toast button:not(.c-copy, .c-again) { display: grid; place-items: center; min-width: 34px; height: 34px; padding: 0 10px; border: 0; border-radius: var(--r-sm); background: none; color: inherit; font: 700 var(--t-sm) var(--sans); cursor: pointer; }
.c-toast button:hover { background: rgba(255, 255, 255, .14); } .c-toast.error button:hover { background: rgba(143, 50, 21, .1); }
/* what can be done now goes under the words where both have no room */
@media (max-width: 560px) { .c-toast.acts { flex-wrap: wrap; justify-content: flex-end; } .c-toast.acts .words { flex-basis: calc(100% - 60px); } }
@media (pointer: coarse) { .c-toast button { min-width: 44px; height: 44px; } }
@media (prefers-reduced-motion: reduce) { .c-toast { animation: none; } }
@media (forced-colors: active) { .c-toast { border: 1px solid CanvasText; } }
`);

let place = null;

export function toast(text, { tone = "", undo = null, undoLabel = "Undo", actions = [], ms = tone === "error" ? 30000 : undo ? 7000 : 4000 } = {}) {
  const wrong = tone === "error" ? keep(failure(text)) : null;
  const words = wrong ? wrong.text : text;
  // the page has it from its start (index.html): a place made together with
  // its first words is missed by a screen reader
  place = document.querySelector(".c-toasts");
  if (!place) { place = el("div", { className: "c-toasts", role: "status", ariaLive: "polite" }); document.body.append(place); }
  // the same error again takes the place of the one showing
  if (wrong) for (const x of [...place.children]) if (x.says === words) x.remove();
  let timer = 0;
  // what it was asked with is not held longer than it can be tried again
  const close = () => { clearTimeout(timer); t.remove(); if (wrong) wrong.tried = undefined; };
  const wait = () => { clearTimeout(timer); timer = setTimeout(close, ms); };
  const t = el("div", { className: `c-toast ${tone}${actions.length ? " acts" : ""}`.trim(), onpointerenter: () => clearTimeout(timer), onpointerleave: wait, onfocusin: () => clearTimeout(timer), onfocusout: wait },
    icon(tone === "error" ? "warn" : "ok"), el("span", { className: "words", text: words }),
    ...(wrong ? beside(wrong, { inPage: false, did: () => close() }) : []),
    undo ? el("button", { type: "button", text: undoLabel, onclick: () => { close(); undo(); } }) : null,
    ...actions.map(([label, does]) => el("button", { type: "button", text: label, onclick: () => does() })),
    el("button", { type: "button", ariaLabel: "Dismiss", onclick: close }, icon("x", 14)));
  if (wrong) t.says = words;
  place.append(t);
  while (place.children.length > 3) place.firstChild.remove();
  wait();
  return close;
}
// at the lock: what they say is the person's
export function clear() { for (const t of [...(place?.children ?? [])]) t.remove(); }
