// A menu at a point (a right-click) or under an element (a button's):
//   menu({ x, y } | element, [{ label, icon, danger, onclick }, "-", ...])
// Closed by a pick, Esc, a click elsewhere, a scroll or the window losing
// focus; arrow keys move along it. One at a time
"use strict";

import { el, icon } from "./dom.js";

let open = null;

export function menu(at, items) {
  open?.close();
  const buttons = [];
  const box = el("div", { className: "c-menu", role: "menu" }, ...items.map((it) => {
    if (it === "-") return el("div", { role: "separator" });
    const b = el("button", { type: "button", role: "menuitem", className: it.danger ? "danger" : "",
      onclick: () => { close(); it.onclick(); } }, it.icon ? icon(it.icon, 16) : null, el("span", { text: it.label }));
    buttons.push(b);
    return b;
  }));
  const away = (e) => { if (!box.contains(e.target)) close(); };
  const keys = (e) => {
    if (e.key === "Escape") { e.preventDefault(); close(); return; }
    const i = buttons.indexOf(document.activeElement);
    const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: buttons.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    buttons[(to + buttons.length) % buttons.length]?.focus();
  };
  const close = () => {
    if (open?.box !== box) return;
    open = null;
    box.remove();
    document.removeEventListener("pointerdown", away, true);
    document.removeEventListener("keydown", keys, true);
    window.removeEventListener("blur", close);
    document.removeEventListener("scroll", close, true);
  };
  document.body.append(box);
  const r = at instanceof Element ? at.getBoundingClientRect() : { left: at.x, bottom: at.y };
  const w = box.offsetWidth, h = box.offsetHeight;
  box.style.left = `${Math.max(8, Math.min(r.left, innerWidth - w - 8))}px`;
  box.style.top = `${Math.max(8, Math.min(r.bottom, innerHeight - h - 8))}px`;
  document.addEventListener("pointerdown", away, true);
  document.addEventListener("keydown", keys, true);
  window.addEventListener("blur", close);
  document.addEventListener("scroll", close, true);
  buttons[0]?.focus();
  open = { box, close };
  return open;
}
