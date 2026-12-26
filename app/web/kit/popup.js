// A popup over the page: the screen below the header dimmed and blurred,
// the header sharp and still working. Closed with its X, Esc or a click on
// the dimmed page, and gone with the screen it was opened on. Tab stays in
// it, and what had the focus has it again afterwards.
//   const p = popup({ title: "New computer", body, foot, onclose });
//   p.close();
"use strict";

import { el, icon, wrapTab } from "./dom.js";

// whether one may open now (app.js: not once the app is locked); `anytime`
// for what must be answered even then
let may = () => true;
export function onlyWhile(f) { may = f; }

export function popup({ title, body, foot = null, className = "", onclose = null, anytime = false }) {
  let open = true;
  const back = document.activeElement;
  const close = () => {
    if (!open) return;
    open = false;
    document.removeEventListener("keydown", keys, true);
    const had = veil.contains(document.activeElement);
    veil.remove();
    // first: the page it was opened on may be inert until its opener is told
    onclose?.();
    if (had && back?.isConnected && [null, document.body].includes(document.activeElement)) back.focus({ preventScroll: true });
  };
  const keys = (e) => {
    if (!veil.isConnected) { close(); return; }
    // the topmost popup alone answers
    if ([...document.querySelectorAll(".c-veil")].pop() !== veil) return;
    if (e.key === "Escape") { e.preventDefault(); close(); }
    if (e.key === "Tab" && !document.activeElement?.closest(".c-layer") && (veil.contains(document.activeElement) || document.activeElement === document.body)) wrapTab(e, box);
  };
  const box = el("section", { className: `c-popup ${className}`.trim(), role: "dialog", ariaModal: "true", ariaLabel: title },
    el("header", { className: "c-popup-head" },
      el("h2", { text: title }),
      el("button", { type: "button", className: "c-popup-x", ariaLabel: "Close", onclick: close }, icon("x", 16))),
    el("div", { className: "c-popup-body" }, body),
    foot ? el("footer", { className: "c-popup-foot" }, foot) : null);
  const veil = el("div", { className: "c-veil", onmousedown: (e) => { if (e.target === veil) close(); } }, box);
  if (!anytime && !may()) { queueMicrotask(close); return { el: box, close }; }
  (document.getElementById("view") ?? document.body).append(veil);
  document.addEventListener("keydown", keys, true);
  (box.querySelector("[autofocus]") ?? box.querySelector("input, button:not(.c-popup-x)"))?.focus();
  return { el: box, close };
}

// a question in a popup: `yes` runs on the danger button, then it closes. `safe`: Cancel has the
// focus, for what cannot be had back. In place of the window's own confirm(), whose answer the app's
// window gives as a promise, so that what stands after it goes on without one
export function confirmPopup({ title, text, yes, danger = true, safe = false, onyes, onclose = null, anytime = false }) {
  const no = el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() });
  const go = el("button", { type: "button", className: `c-btn ${danger ? "danger" : "primary"}`, text: yes, onclick: async () => {
    go.disabled = true;
    try { await onyes(); p.close(); } catch { go.disabled = false; }
  } });
  const p = popup({ title, className: "small", onclose, anytime, body: el("p", { className: "c-popup-text", text }),
    foot: [no, go] });
  (safe ? no : go).focus();
  return p;
}
