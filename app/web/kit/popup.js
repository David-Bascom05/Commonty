// A popup over the page: the screen below the header dimmed and blurred,
// the header sharp and still working. Closed with its X, Esc or a click on
// the dimmed page, and gone with the screen it was opened on.
//   const p = popup({ title: "New computer", body, foot, onclose });
//   p.close();
"use strict";

import { el, icon, focusFirst } from "./dom.js";

export function popup({ title, body, foot = null, className = "", onclose = null }) {
  let open = true;
  const close = () => {
    if (!open) return;
    open = false;
    document.removeEventListener("keydown", keys, true);
    veil.remove();
    onclose?.();
  };
  const keys = (e) => {
    if (!veil.isConnected) { close(); return; }
    if (e.key === "Escape") { e.preventDefault(); close(); }
  };
  const box = el("section", { className: `c-popup ${className}`.trim(), role: "dialog", ariaModal: "true", ariaLabel: title },
    el("header", { className: "c-popup-head" },
      el("h2", { text: title }),
      el("button", { type: "button", className: "c-popup-x", ariaLabel: "Close", onclick: close }, icon("x", 16))),
    el("div", { className: "c-popup-body" }, body),
    foot ? el("footer", { className: "c-popup-foot" }, foot) : null);
  const veil = el("div", { className: "c-veil", onmousedown: (e) => { if (e.target === veil) close(); } }, box);
  (document.getElementById("view") ?? document.body).append(veil);
  document.addEventListener("keydown", keys, true);
  focusFirst(box.querySelector("[autofocus]") ?? box.querySelector("input, button:not(.c-popup-x)"));
  return { el: box, close };
}

// a question in a popup: `yes` runs on the danger button, then it closes
export function confirmPopup({ title, text, yes, danger = true, onyes, onclose = null }) {
  const go = el("button", { type: "button", className: `c-btn ${danger ? "danger" : "primary"}`, text: yes, onclick: async () => {
    go.disabled = true;
    try { await onyes(); p.close(); } catch { go.disabled = false; }
  } });
  const p = popup({ title, className: "small", onclose, body: el("p", { className: "c-popup-text", text }),
    foot: [el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() }), go] });
  go.focus();
  return p;
}
