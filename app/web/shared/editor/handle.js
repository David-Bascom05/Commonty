// The handle beside a line: pressed, it opens what can be done with the line;
// drawn, it takes the line, and what stands inside it, to another place. One
// handle for the page, beside the line under the pointer or with the cursor
"use strict";

import { el } from "../../kit/dom.js";
import { menu } from "./menus.js";

const FAR = 5;
// where the pointer is: an engine says it moved too when the page did, under it
let at = "", still = false;
document.addEventListener("pointermove", (e) => { const now = `${e.clientX} ${e.clientY}`; still = now === at; at = now; }, true);

// body: where the lines stand, each a child in the order of the page;
// items(i): the menu of line i; drop(i, gap): line i goes before line `gap`
export function handle({ body, items, drop }) {
  const button = el("c-iconbutton", { icon: "grip", size: "small", label: "Line", popup: "menu" });
  const grip = el("span", { className: "pgrip" }, button);
  const mark = el("div", { className: "pdrop", hidden: true });
  const holder = el("div", { className: "plines" }, body, grip, mark);
  // `cursor`: the line that had it last
  let row = null, drag = null, cursor = null;
  const lines = () => [...body.children].filter((r) => !r.hidden);
  const beside = (r) => {
    if (drag || !r || r === row && grip.classList.contains("on")) return;
    row = r;
    const first = r.querySelector(".txt, .pititle, .pinside") ?? r;
    const line = Math.min(first.getBoundingClientRect().height, parseFloat(getComputedStyle(first).lineHeight) || 24);
    grip.style.top = `${first.getBoundingClientRect().top - holder.getBoundingClientRect().top + line / 2 - 16}px`;
    grip.classList.add("on");
  };
  const rowOf = (e) => (e.target.closest ? [...body.children].find((r) => r.contains(e.target)) : null);
  holder.addEventListener("pointermove", (e) => { if (e.pointerType === "mouse" && !still) beside(rowOf(e)); });
  holder.addEventListener("pointerleave", (e) => { if (e.pointerType === "mouse" && !drag && !holder.contains(document.activeElement)) grip.classList.remove("on"); });
  body.addEventListener("focusin", (e) => { cursor = rowOf(e)?.dataset.id ?? null; grip.classList.remove("on"); beside(rowOf(e)); });
  const place = () => [...body.children].indexOf(row);
  const show = () => { if (row?.isConnected) menu(button, items(place()), { label: "Line" }); };
  // the place before the line whose upper half is under `y`, and where that is
  const gapAt = (y) => {
    const all = lines();
    const next = all.find((r) => { const b = r.getBoundingClientRect(); return y < b.top + b.height / 2; });
    const at = next ? next.getBoundingClientRect().top : all.at(-1).getBoundingClientRect().bottom;
    return { gap: next ? [...body.children].indexOf(next) : body.children.length, at };
  };
  const onKey = (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); stop(); } };
  const stop = () => { if (drag) document.removeEventListener("keydown", onKey, true); drag = null; mark.hidden = true; body.classList.remove("moving"); row?.classList.remove("moved"); };
  grip.addEventListener("pointerdown", (e) => {
    if (e.button || !row?.isConnected) return;
    // (the cursor stays in its line)
    e.preventDefault();
    drag = { y: e.clientY, gap: null };
    document.addEventListener("keydown", onKey, true);
    grip.setPointerCapture(e.pointerId);
  });
  grip.addEventListener("pointermove", (e) => {
    if (!drag || drag.gap === null && Math.abs(e.clientY - drag.y) < FAR) return;
    const { gap, at } = gapAt(e.clientY);
    drag.gap = gap;
    row.classList.add("moved");
    mark.hidden = false;
    mark.style.top = `${at - holder.getBoundingClientRect().top - 1}px`;
    if (e.clientY < 90) scrollBy(0, -12); else if (e.clientY > innerHeight - 60) scrollBy(0, 12);
  });
  let dragged = false;
  grip.addEventListener("pointerup", () => {
    if (!drag) return;
    const { gap } = drag, i = place();
    stop();
    dragged = gap !== null;
    if (dragged) drop(i, gap);
  });
  grip.addEventListener("pointercancel", stop);
  grip.addEventListener("click", () => { if (dragged) { dragged = false; return; } show(); });
  // the lines were drawn again: beside the one it was beside, or the one the
  // cursor is in now, when that is another than before
  const drawn = () => {
    const id = grip.classList.contains("on") ? row?.dataset.id : null;
    stop();
    grip.classList.remove("on");
    row = null;
    const all = [...body.children];
    const has = all.find((r) => r.contains(document.activeElement)), before = id && all.find((r) => r.dataset.id === id);
    const other = has && has.dataset.id !== cursor;
    cursor = has?.dataset.id ?? null;
    beside(other ? has : before || has);
  };
  return { holder, drawn };
}
