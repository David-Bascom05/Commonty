// The grid's two sizes of tile (docs/design/photos-everyday.md): about 180 and
// about 110 pixels. Ctrl and the wheel, a pinch, and the keys + and - go from
// one to the other, and what was under the hand stays under it
"use strict";

const LARGE = 180, SMALL = 110, KEY = "photos.tiles";
let now = null; // for this run, where the window keeps nothing

// the person's choice, or null: then a phone has the small and a computer the
// large. On this device alone, for it is about this screen
const chosen = () => { try { return localStorage.getItem(KEY) ?? now; } catch { return now; } };
const choose = (size) => { now = size; try { localStorage.setItem(KEY, size); } catch { /* this run only */ } };
const isSmall = (phone) => { const c = chosen(); return c ? c === "small" : phone; };

// how many tiles beside each other in `w` pixels
export const across = (w, small) => Math.max(small ? 3 : 2, Math.floor(w / (small ? SMALL : LARGE)));
export const columns = (w, phone) => across(w, isSmall(phone));

// What the fingers of a pinch say: 1 for larger tiles, -1 for smaller, 0 for
// neither yet
export const pinched = (began, is) => (is > began * 1.25 ? 1 : is < began * 0.8 ? -1 : 0);

// A wheel's turns, one change for each gesture: a notch of a mouse is one at
// once, a touchpad's come in crumbs
export function turns() {
  let sum = 0, done = false, last = -Infinity;
  return (by, at) => {
    if (at - last > 250) { sum = 0; done = false; }
    last = at;
    sum += by;
    if (done || Math.abs(sum) < 30) return 0;
    done = true;
    return sum < 0 ? 1 : -1;
  };
}

// The hands on the grid. `phone()`; `change(x, y)`: lay it out again round
// that point of the window, which is null for the keys
export function zooms(scroller, { phone, change }) {
  const to = (by, x = null, y = null) => {
    if (!by || isSmall(phone()) === by < 0) return;
    choose(by < 0 ? "small" : "large");
    change(x, y);
  };
  const turn = turns();
  scroller.addEventListener("wheel", (e) => {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault(); // not the whole window
    to(turn(e.deltaY, e.timeStamp), e.clientX, e.clientY);
  }, { passive: false });
  // a Mac's touchpad: WebKit's own events
  let over = false;
  scroller.addEventListener("gesturestart", (e) => { e.preventDefault(); over = false; });
  scroller.addEventListener("gesturechange", (e) => { e.preventDefault(); const by = over ? 0 : pinched(1, e.scale); if (by) { over = true; to(by, e.clientX, e.clientY); } });
  // two fingers
  let began = 0;
  const apart = ([a, b]) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
  scroller.addEventListener("touchstart", (e) => { began = e.touches.length === 2 ? apart(e.touches) : 0; }, { passive: true });
  scroller.addEventListener("touchmove", (e) => {
    if (e.touches.length !== 2) return;
    if (e.cancelable) e.preventDefault();
    const by = began ? pinched(began, apart(e.touches)) : 0;
    if (!by) return;
    began = 0; // one change for each pinch
    const [a, b] = e.touches;
    to(by, (a.clientX + b.clientX) / 2, (a.clientY + b.clientY) / 2);
  }, { passive: false });
  scroller.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || !["+", "=", "-"].includes(e.key)) return;
    e.preventDefault();
    to(e.key === "-" ? -1 : 1);
  });
}

// Which photo of the layout lies at `x`, `y` of the grid, the nearest row's if
// none does: { month, index, part }, `part` how far down its tile
export function photoAt(layout, from, x, y, tile, gap) {
  let r = null;
  for (let d = 0; d < 6 && !r; d++) r = [layout[from + d], layout[from - d]].find((l) => l?.kind === "row") ?? null;
  if (!r) return null;
  const c = Math.min(r.n - 1, Math.max(0, Math.floor(x / (tile + gap))));
  return { month: r.month, index: r.start + c, part: Math.min(1, Math.max(0, (y - r.top) / tile)) };
}
export const rowOf = (layout, at) => layout.find((r) => r.kind === "row" && r.month === at.month && at.index >= r.start && at.index < r.start + r.n);
