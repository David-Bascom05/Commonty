// The handle beside a line: pressed, it opens what can be done with the line;
// drawn, it takes the line, and what stands inside it, to another place. One
// handle for the page, beside the line under the pointer or with the cursor
"use strict";

import { el } from "../../kit/dom.js";

const FAR = 5;
// where the pointer is: an engine says it moved too when the page did, under it
let at = "", still = false;
document.addEventListener("pointermove", (e) => { const now = `${e.clientX} ${e.clientY}`; still = now === at; at = now; }, true);

// wide enough for columns side by side (editor.css)
const wide = matchMedia("(min-width: 721px)");

// body: where the lines stand; rows(): each line's element, in the order of the page;
// items(i): the menu of line i, opened by menu(at, items, { label }); drop(i, { gap, column }): line i goes before line `gap`,
// into that column; add(i, above): the "+" was pressed (no "+" without it); `copies` (a third value of drop): Alt was held; or drop(i, { by }): into a column of its own, right of line `by`,
// where `sides(i, by)` lets it; or drop(i, { into }): into the page of line `into`, where `takes(i, into)`
export function handle({ body, rows, items, drop, sides, menu, add, takes }) {
  const button = el("c-iconbutton", { icon: "grip", size: "small", label: "Line", popup: "menu" });
  const grip = el("span", { className: "pgrip" }, button);
  const plus = el("span", { className: "pplus" }, el("c-iconbutton", { icon: "plus", size: "small", label: "Add a line. With Alt above this one", onclick: (e) => { if (row?.isConnected) add(place(), e.altKey); } }));
  plus.hidden = !add;
  // (the cursor stays in its line)
  plus.addEventListener("pointerdown", (e) => e.preventDefault());
  const mark = el("div", { className: "pdrop", hidden: true });
  const holder = el("div", { className: "plines" }, body, plus, grip, mark);
  // `cursor`: the line that had it last
  let row = null, drag = null, cursor = null;
  const off = () => { for (const x of [grip, plus]) x.classList.remove("on"); };
  const beside = (r) => {
    if (drag || !r || r === row && grip.classList.contains("on")) return;
    row = r;
    const first = r.querySelector(".syhead, .txt, .pititle, .pinside") ?? r;
    const line = Math.min(first.getBoundingClientRect().height, parseFloat(getComputedStyle(first).lineHeight) || 24);
    const top = `${first.getBoundingClientRect().top - holder.getBoundingClientRect().top + line / 2 - 16}px`;
    const col = wide.matches && r.closest(".col");
    for (const x of [grip, plus]) {
      x.style.top = top;
      x.style.setProperty("--col", col ? `${col.getBoundingClientRect().left - holder.getBoundingClientRect().left}px` : "0px");
      x.classList.add("on");
    }
  };
  // (in an editor inside a line, that one's own handle is shown)
  const inner = (e) => { const at = e.target.closest?.(".plines"); return Boolean(at) && at !== holder; };
  const rowOf = (e) => (e.target.closest && !inner(e) ? rows().find((r) => r.contains(e.target)) : null);
  holder.addEventListener("pointermove", (e) => { if (e.pointerType !== "mouse" || still) return; if (inner(e) && !drag) { off(); row = null; } else beside(rowOf(e)); });
  holder.addEventListener("pointerleave", (e) => { if (e.pointerType === "mouse" && !drag && !holder.contains(document.activeElement)) off(); });
  body.addEventListener("focusin", (e) => { cursor = rowOf(e)?.dataset.id ?? null; off(); beside(rowOf(e)); });
  const place = () => rows().indexOf(row);
  const show = () => { if (row?.isConnected) menu(button, items(place()), { label: "Line", search: "Search actions" }); };
  // the place before the line whose upper half is under `y`, and where that is: among
  // the lines of the column at `x`, or beside the line whose right end is there
  const gapAt = (x, y) => {
    const all = rows(), box = (r) => r.getBoundingClientRect(), seen = (r) => !r.hidden;
    const cols = [...body.children].find((r) => seen(r) && r.classList.contains("cols") && y >= box(r).top && y < box(r).bottom);
    // (the handle is left of its column)
    const col = cols && (wide.matches ? [...cols.children].findLast((c) => x >= box(c).left - 36) ?? cols.firstChild : [...cols.children].find((c) => y < box(c).bottom) ?? cols.lastChild);
    const over = wide.matches && all.find((r) => seen(r) && (!cols || col.contains(r)) && y >= box(r).top && y < box(r).bottom);
    if (over && x > box(over).right - box(over).width / 3 && x < box(over).right + 40) {
      const by = all.indexOf(over);
      if (sides?.(place(), by)) return { by, box: { left: (cols ? box(col) : box(over)).right + (cols ? 18 : 2), top: box(over).top, height: box(over).height } };
    }
    // on the middle of a page's line: into that page
    const on = all.findIndex((r) => seen(r) && !r.contains(row) && y >= box(r).top + box(r).height / 4 && y < box(r).bottom - box(r).height / 4 && x >= box(r).left - 36 && x < box(r).right);
    if (on >= 0 && takes?.(place(), on)) { const r = box(all[on]); return { into: on, box: { left: r.left, top: r.top, width: r.width, height: r.height } }; }
    const near = [...(col ?? body).children].filter(seen), next = near.find((r) => y < box(r).top + box(r).height / 2);
    const { left, width } = box(col ?? body);
    // (a line that is a group of columns: before its first)
    const first = (r) => all.findIndex((l) => r.contains(l));
    const last = col?.lastElementChild;
    return { gap: next ? first(next) : last ? all.indexOf(last) + 1 : all.length, column: col ? Number(col.dataset.n) : null, box: { left, width, top: next ? box(next).top : box(near.at(-1)).bottom } };
  };
  const onKey = (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); stop(); } };
  const stop = () => { if (drag) document.removeEventListener("keydown", onKey, true); drag = null; mark.hidden = true; body.classList.remove("moving"); row?.classList.remove("moved"); };
  grip.addEventListener("pointerdown", (e) => {
    if (e.button || !row?.isConnected) return;
    // (the cursor stays in its line)
    e.preventDefault();
    drag = { x: e.clientX, y: e.clientY, to: null };
    document.addEventListener("keydown", onKey, true);
    grip.setPointerCapture(e.pointerId);
  });
  grip.addEventListener("pointermove", (e) => {
    if (!drag || !drag.to && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < FAR) return;
    const { box, ...to } = gapAt(e.clientX, e.clientY), from = holder.getBoundingClientRect();
    drag.to = to;
    row.classList.add("moved");
    mark.hidden = false;
    mark.classList.toggle("side", Boolean(box.height) && to.into === undefined);
    mark.classList.toggle("into", to.into !== undefined);
    Object.assign(mark.style, { left: `${box.left - from.left}px`, top: `${box.top - from.top - (box.height ? 0 : 1)}px`, width: box.width ? `${box.width}px` : "", height: box.height ? `${box.height}px` : "" });
    if (e.clientY < 90) scrollBy(0, -12); else if (e.clientY > innerHeight - 60) scrollBy(0, 12);
  });
  let dragged = false;
  grip.addEventListener("pointerup", (e) => {
    if (!drag) return;
    const { to } = drag, i = place();
    stop();
    dragged = Boolean(to);
    // (the press that ends a drawing is none, the one after it is)
    if (dragged) { setTimeout(() => { dragged = false; }, 100); drop(i, to, e.altKey); }
  });
  grip.addEventListener("pointercancel", stop);
  grip.addEventListener("click", () => { if (dragged) { dragged = false; return; } show(); });
  // the lines were drawn again: beside the one it was beside, or the one the
  // cursor is in now, when that is another than before
  const drawn = () => {
    const id = grip.classList.contains("on") ? row?.dataset.id : null;
    stop();
    off();
    row = null;
    const all = rows();
    const has = all.find((r) => r.contains(document.activeElement)), before = id && all.find((r) => r.dataset.id === id);
    const other = has && has.dataset.id !== cursor;
    cursor = has?.dataset.id ?? null;
    beside(other ? has : before || has);
  };
  return { holder, drawn, show };
}
