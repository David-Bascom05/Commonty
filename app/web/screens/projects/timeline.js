// A time line of bars (docs/design/projects.md, Roadmap): grouped rows, a
// month ruler, today marked; a bar dragged moves its dates, its right edge
// dragged moves its end. Plain elements, drawn at once, saved behind
"use strict";

import { el, icon } from "../../kit/dom.js";

const DAY = 86_400_000;
export const toDays = (s) => Math.floor(Date.parse(`${s}T00:00:00Z`) / DAY);
export const fromDays = (n) => new Date(n * DAY).toISOString().slice(0, 10);
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

// the days shown: every bar and today, with room either side
export function span(items, today) {
  const t = toDays(today);
  let lo = t - 30;
  let hi = t + 90;
  for (const i of items) {
    if (i.start) lo = Math.min(lo, toDays(i.start) - 14);
    if (i.end) hi = Math.max(hi, toDays(i.end) + 14);
  }
  return [lo, Math.min(hi, lo + 3 * 366)];
}

export function ruler(lo, hi, px) {
  const r = el("div", { className: "pj-ruler", ariaHidden: "true" });
  for (let d = lo; d <= hi; d++) {
    const date = new Date(d * DAY);
    if (date.getUTCDate() !== 1 && d !== lo) continue;
    // each month as wide as its days in the window
    let next = d + 1;
    while (next <= hi && new Date(next * DAY).getUTCDate() !== 1) next++;
    const word = `${MONTHS[date.getUTCMonth()]}${date.getUTCMonth() === 0 || d === lo ? ` ${date.getUTCFullYear()}` : ""}`;
    r.append(el("span", { className: "pj-month", style: `width:${(next - d) * px}px`, text: word, title: word }));
  }
  return r;
}

// a bar that moves and resizes by pointer, telling `move(start, end)` once let go
export function dragBar(bar, item, lo, px) {
  bar.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || !item.move) return;
    e.preventDefault();
    const edge = e.target.classList.contains("pj-edge");
    const s0 = toDays(item.start);
    const e0 = toDays(item.end);
    const x0 = e.clientX;
    let moved = 0;
    bar.setPointerCapture(e.pointerId);
    const onmove = (m) => {
      moved = Math.round((m.clientX - x0) / px);
      const s = edge ? s0 : s0 + moved;
      const en = Math.max(s, e0 + moved);
      bar.style.marginLeft = `${(s - lo) * px}px`;
      bar.style.width = `${Math.max(1, en - s + 1) * px}px`;
    };
    const onup = () => {
      bar.removeEventListener("pointermove", onmove);
      bar.removeEventListener("pointerup", onup);
      if (!moved) { item.open?.(); return; }
      const s = edge ? s0 : s0 + moved;
      const en = Math.max(s, e0 + moved);
      item.move(fromDays(s), fromDays(en));
    };
    bar.addEventListener("pointermove", onmove);
    bar.addEventListener("pointerup", onup);
  });
}

export function timeline(items, today, { px = 6 } = {}) {
  const [lo, needed] = span(items, today);
  // as many days as the widest page shows
  const hi = Math.max(needed, lo + Math.ceil(Math.max(screen.width, innerWidth) / px));
  const width = (hi - lo + 1) * px;
  const body = el("div", { className: "pj-tl-body", style: `width:${width}px;--today:${(toDays(today) - lo) * px}px` });
  const names = el("div", { className: "pj-tl-names" });
  const groups = [...new Set(items.map((i) => i.group))];
  for (const g of groups) {
    names.append(el("div", { className: "pj-tl-group", text: g, title: g }));
    body.append(el("div", { className: "pj-tl-grouprow" }));
    for (const i of items.filter((x) => x.group === g)) {
      names.append(el("button", { type: "button", className: "pj-tl-name", title: i.label, onclick: () => i.open?.() }, ...i.mark()));
      const row = el("div", { className: "pj-tl-row" });
      if (i.start && i.end) {
        const s = toDays(i.start);
        const e = Math.max(s, toDays(i.end));
        const bar = el("div", { className: `pj-tl-bar t-${i.tone ?? ""}`, role: "button", tabIndex: 0, ariaLabel: `${i.label}, ${i.start} to ${i.end}`,
          title: `${i.label}, ${i.start} to ${i.end}`, style: `margin-left:${(s - lo) * px}px;width:${(e - s + 1) * px}px;--done:${Math.round((i.done ?? 0) * 100)}%`, onkeydown: (k) => { if (k.key === "Enter") i.open?.(); } },
        el("span", { className: "label", text: i.label }), el("span", { className: "pj-edge" }));
        dragBar(bar, i, lo, px);
        row.append(bar);
      } else {
        row.append(el("button", { type: "button", className: "pj-tl-place", style: `margin-left:${(toDays(today) - lo) * px}px`,
          onclick: () => i.move?.(today, fromDays(toDays(today) + 30)) }, icon("calendar", 14), "Set dates"));
      }
      body.append(row);
    }
  }
  body.prepend(ruler(lo, hi, px));
  const scroller = el("div", { className: "pj-tl-scroll" }, body);
  queueMicrotask(() => { scroller.scrollLeft = Math.max(0, (toDays(today) - lo) * px - 200); });
  if (!items.length) return el("div", { className: "pj-none", text: "No projects yet" });
  return el("div", { className: "pj-tl" }, names, scroller);
}
