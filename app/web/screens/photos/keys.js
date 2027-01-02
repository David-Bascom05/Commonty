// The grid by the keyboard (docs/design/photos-everyday.md): one Tab stop,
// the arrows, Home, End and the Page keys from photo to photo, whether the one
// gone to is drawn yet or not. Enter opens it, being a button; Space takes it
// (select.js).
"use strict";

// From the photo in row `i`, place `c`, by `key`: { i, c } in `layout`'s rows,
// or null where the key goes nowhere. `want`: the column the arrows up and
// down keep to over shorter rows; `h`: the height of a screen
export function stepped(layout, { i, c }, key, { want = c, h = 0 } = {}) {
  const row = (from, way) => { let k = from + way; while (layout[k] && layout[k].kind !== "row") k += way; return layout[k] ? k : -1; };
  const at = (k, col) => (k < 0 ? null : { i: k, c: Math.min(col, layout[k].n - 1) });
  switch (key) {
    case "ArrowRight": return c + 1 < layout[i].n ? { i, c: c + 1 } : at(row(i, 1), 0);
    case "ArrowLeft": return c > 0 ? { i, c: c - 1 } : at(row(i, -1), Infinity);
    case "ArrowDown": return at(row(i, 1), want);
    case "ArrowUp": return at(row(i, -1), want);
    case "Home": return at(row(-1, 1), 0);
    case "End": return at(row(layout.length, -1), Infinity);
    case "PageDown": case "PageUp": {
      const way = key === "PageDown" ? 1 : -1;
      let to = i;
      for (let k = row(i, way); k >= 0; k = row(k, way)) { if (to !== i && Math.abs(layout[k].top - layout[i].top) > h) break; to = k; }
      return to === i ? null : at(to, want);
    }
    default: return null;
  }
}
// how far a page scrolled to `top` is to go for a row to be seen whole, with
// what is over it
export function into(top, h, r, over = 48) {
  if (r.top - over < top) return Math.max(0, r.top - over);
  return r.top + r.height + 8 > top + h ? r.top + r.height + 8 - h : top;
}

const KEYS = new Set(["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp", "Home", "End", "PageDown", "PageUp"]);

// `layout()`: the rows as they are now; `row(i)`: the one drawn there, if it
// is; `draw()`: drawn for where the page is scrolled to
export function walks({ scroller, layout, row, draw }) {
  let now = null; // the photo gone to last: { month, index, want }
  let going = 0, left = false;
  const rowOf = (p) => layout().findIndex((r) => r.kind === "row" && r.month === p.month && p.index >= r.start && p.index < r.start + r.n);
  const seen = (r) => r.top + r.height > scroller.scrollTop && r.top < scroller.scrollTop + scroller.clientHeight;
  // where the keys go on from: the tile with the focus, else the last one
  // gone to, else the first that is seen whole
  function from() {
    const all = layout(), t = document.activeElement?.closest?.(".ph-tile");
    if (t?.entry) {
      const i = all.findIndex((r, k) => r.kind === "row" && row(k) === t.parentNode), c = i < 0 ? -1 : [...t.parentNode.children].indexOf(t);
      if (c >= 0) return { i, c, want: now && now.month === all[i].month && now.index === all[i].start + c ? now.want : c };
    }
    if (now) { const i = rowOf(now); if (i >= 0 && seen(all[i])) return { i, c: now.index - all[i].start, want: now.want }; }
    const i = all.findIndex((r) => r.kind === "row" && r.top >= scroller.scrollTop);
    return i < 0 ? null : { i, c: 0, first: true };
  }
  // the focus to it, once it is drawn: its month may still be read
  function to(at, want) {
    const all = layout(), r = all[at.i], mine = ++going;
    now = { month: r.month, index: r.start + at.c, want };
    const top = into(scroller.scrollTop, scroller.clientHeight, r);
    if (top !== scroller.scrollTop) { scroller.scrollTop = top; draw(); }
    let tries = 120;
    const look = () => {
      if (mine !== going || left) return;
      const t = row(rowOf(now))?.children[at.c];
      if (t?.entry) t.focus({ preventScroll: true }); else if (--tries) requestAnimationFrame(look);
    };
    look();
  }
  const keys = (e) => {
    if (!KEYS.has(e.key) || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || document.querySelector(".c-veil, [role=menu]:not([hidden])")) return;
    // the page's other parts keep their keys; a tile taken out of the page
    // left the focus to nobody
    if (e.target !== document.body && !scroller.contains(e.target)) return;
    const f = from();
    if (!f) return;
    e.preventDefault();
    const way = e.key === "ArrowRight" || e.key === "ArrowLeft", col = f.want ?? f.c;
    const next = f.first && !["Home", "End"].includes(e.key) ? f : stepped(layout(), f, e.key, { want: col, h: scroller.clientHeight - 48 });
    if (next) to(next, way || f.first ? next.c : col);
  };
  // One Tab stop: the grid itself, which hands on to a photo. While a photo
  // has the focus the grid is none, so Tab and Shift and Tab go past it
  scroller.addEventListener("focusin", (e) => {
    if (e.target !== scroller) { scroller.tabIndex = -1; return; }
    if (!scroller.matches(":focus-visible")) return;
    const f = from();
    if (f) to(f, f.want ?? f.c);
  });
  scroller.addEventListener("focusout", (e) => { if (!scroller.contains(e.relatedTarget)) scroller.tabIndex = 0; });
  document.addEventListener("keydown", keys);
  return {
    // the photo last looked at: the keys go on from there
    at(month, index) { now = { month, index, want: 0 }; const r = layout()[rowOf(now)]; if (r) now.want = index - r.start; },
    // the photo with the focus, { month, index }, and the focus to it again
    // once the rows are others
    held() { const f = document.activeElement?.closest?.(".ph-tile") && from(), r = f && layout()[f.i]; return r ? { month: r.month, index: r.start + f.c } : null; },
    hold(p) { const i = rowOf(p), r = layout()[i]; if (r) to({ i, c: p.index - r.start }, p.index - r.start); },
    leave() { left = true; document.removeEventListener("keydown", keys); },
  };
}
