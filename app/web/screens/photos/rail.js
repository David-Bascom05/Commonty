// The years at the grid's right edge: its scroll bar (docs/design/photos.md,
// Where one is in time). A click goes there, a drag says the month beside the
// hand; the arrow keys go by months. On a phone it shows while the grid moves.
// It reads nothing from the page while the grid scrolls.
"use strict";

import { handheld } from "../../kit/handheld.js";
import { adopt } from "../../kit/style.js";
import { el } from "../../kit/dom.js";

adopt("photos-rail", `
.ph-box { position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; }
.ph-box > .ph-scroll { scrollbar-width: none; }
.ph-box > .ph-scroll::-webkit-scrollbar { display: none; }
.ph-rail { position: absolute; top: 0; right: 0; z-index: 3; width: 52px; cursor: pointer; touch-action: none; user-select: none; -webkit-user-select: none; contain: layout style; }
.ph-rail[hidden] { display: none; }
.ph-years span { position: absolute; right: 12px; translate: 0 -50%; color: var(--ink-4); font: 11px/1 var(--mono); }
.ph-hand { position: absolute; top: 0; right: 2px; width: 4px; height: 32px; border-radius: 2px; background: var(--navy-2); will-change: transform; }
.ph-rail-says { position: absolute; top: 0; right: 52px; padding: 6px 10px; margin-top: -14px; border-radius: var(--r-sm); background: var(--navy); color: #fff; font-size: var(--t-sm); font-weight: 600; line-height: 16px; white-space: nowrap; pointer-events: none; }
@media (max-width: 720px) { .ph-rail { bottom: 0; } }
@media (pointer: coarse) and (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
  .ph-rail { width: 44px; pointer-events: none; opacity: 0; transition: opacity .2s; }
  .ph-rail.on { opacity: 1; }
  .ph-rail.on .ph-hand { pointer-events: auto; }
  .ph-hand { right: -4px; width: 32px; height: 44px; border-radius: 22px 0 0 22px; background: linear-gradient(#fff, #fff) 11px 18px / 12px 2px no-repeat, linear-gradient(#fff, #fff) 11px 24px / 12px 2px no-repeat, var(--navy); }
  .ph-years { visibility: hidden; }
  .ph-rail.held .ph-years { visibility: visible; }
  .ph-years span { right: 40px; padding: 3px 6px; border-radius: 9px; background: var(--paper); color: var(--ink); }
  .ph-rail-says { right: 88px; }
}
`);

const APART = 20; // the least between two years' middles

// `name(month)`: how a month is called
export function rail({ scroller, name }) {
  const hand = el("span", { className: "ph-hand" }), years = el("span", { className: "ph-years", ariaHidden: "true" });
  const says = el("span", { className: "ph-rail-says", hidden: true });
  const bar = el("div", { className: "ph-rail", role: "scrollbar", tabIndex: 0, ariaLabel: "Time", ariaOrientation: "vertical", ariaValueMin: "0", ariaValueMax: "100", hidden: true }, years, hand, says);
  let months = [], h = -1, tall = 0, stood = 0, range = 0, track = 0, size = 32, now = -1, held = null, quiet = 0;
  const monthAt = (top) => { let lo = 0, hi = months.length - 1; while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (months[mid].top <= top) lo = mid; else hi = mid - 1; } return lo; };
  function lay() {
    size = handheld() ? 44 : 32;
    // with what the scroller has below the grid (Monty's room); read here, once
    range = Math.max(0, scroller.scrollHeight - h);
    // no bar where there is next to nothing to scroll
    bar.hidden = range < h / 2;
    tall = bar.clientHeight; // less than the grid's where Monty stands below
    track = Math.max(1, tall - size);
    const said = [];
    let was = -APART, year = 0;
    for (const m of months) {
      const y = Math.floor(m.month / 100);
      if (y === year || !y) continue; // (what only looks like a search has no year)
      year = y;
      const at = Math.min(1, m.top / (range || 1)) * track + size / 2;
      if (at - was < APART) continue;
      was = at;
      const s = el("span", { text: String(y) });
      s.style.top = `${at}px`;
      said.push(s);
    }
    years.replaceChildren(...said);
  }
  const say = (y, top) => {
    says.hidden = false;
    says.textContent = name(months[monthAt(top)].month);
    says.style.transform = `translateY(${y}px)`;
  };
  const topAt = (y) => Math.max(0, Math.min(1, (y - size / 2) / track)) * range;
  const yOf = (e) => e.clientY - held.edge;
  const to = (e) => {
    const y = Math.max(size / 2, Math.min(tall - size / 2, yOf(e) - held.off));
    scroller.scrollTop = topAt(y);
    say(y, topAt(y));
  };
  bar.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || !months.length) return;
    e.preventDefault();
    bar.setPointerCapture(e.pointerId);
    held = { edge: bar.getBoundingClientRect().top, off: 0 };
    // taken by the hand, it stays under the finger where it was taken
    const mid = (scroller.scrollTop / (range || 1)) * track + size / 2;
    if (Math.abs(yOf(e) - mid) <= size / 2) held.off = yOf(e) - mid;
    bar.classList.add("held");
    to(e);
  });
  let over = 0; // its top edge, read as the mouse comes
  bar.addEventListener("pointerenter", () => { over = bar.getBoundingClientRect().top; });
  bar.addEventListener("pointermove", (e) => {
    if (held) to(e);
    else if (e.pointerType === "mouse" && months.length) { const y = Math.max(size / 2, Math.min(tall - size / 2, e.clientY - over)); say(y, topAt(y)); }
  });
  const end = () => { held = null; bar.classList.remove("held"); says.hidden = true; rest(); };
  bar.addEventListener("pointerup", end);
  bar.addEventListener("pointercancel", end);
  bar.addEventListener("pointerleave", () => { if (!held) says.hidden = true; });
  bar.addEventListener("keydown", (e) => {
    const top = scroller.scrollTop, i = monthAt(top + 1);
    const go = { ArrowDown: () => months[i + 1]?.top ?? range, ArrowUp: () => (top > months[i].top + 1 ? months[i].top : months[i - 1]?.top ?? 0),
      PageDown: () => months.find((m, k) => k > i && Math.floor(m.month / 100) < Math.floor(months[i].month / 100))?.top ?? range,
      PageUp: () => months.find((m) => Math.floor(m.month / 100) <= Math.floor(months[i].month / 100) + (top > 1 && months.findIndex((x) => Math.floor(x.month / 100) === Math.floor(months[i].month / 100)) === i ? 1 : 0))?.top ?? 0,
      Home: () => 0, End: () => range }[e.key];
    if (!go || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    scroller.scrollTop = go();
  });
  new ResizeObserver(() => { if (h > 0 && bar.clientHeight !== tall && !bar.hidden) { lay(); place(stood); } }).observe(bar);
  // written only once it moves half a pixel: in a large library most frames move it by less
  let stands = -1;
  const place = (top) => {
    const y = Math.round(2 * Math.min(1, top / (range || 1)) * track) / 2;
    if (y !== stands) { stands = y; hand.style.transform = `translateY(${y}px)`; }
  };
  const rest = () => { clearTimeout(quiet); quiet = setTimeout(() => { if (!held) bar.classList.remove("on"); }, 1200); };
  return {
    bar,
    // the grid laid out: where each month begins
    set(list) { months = list; now = -1; h = -1; },
    // the grid as it stands now, a screen `high`; `moving`: it is being scrolled
    at(top, high, moving) {
      if (!months.length) return;
      stood = top;
      if (high !== h) { h = high; lay(); }
      place(top);
      // a phone's shows while the grid moves, and a little after
      if (moving && size === 44) { if (!bar.classList.contains("on")) bar.classList.add("on"); rest(); }
      const i = monthAt(top + 1);
      if (i === now) return;
      now = i;
      bar.ariaValueNow = String(Math.round((100 * Math.min(top, range)) / (range || 1)));
      bar.ariaValueText = name(months[i].month);
    },
    none() { months = []; bar.hidden = true; },
  };
}
