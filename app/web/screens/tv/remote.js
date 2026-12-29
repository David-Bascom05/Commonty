// A remote's arrows: from one thing to press to the next. A line of things
// that go side by side has [data-line]; up and down go to the line before or
// after, to what stands nearest there. Something always has the focus.
"use strict";

const seen = (e) => e.getClientRects().length > 0;
const things = (line) => [...line.querySelectorAll("button:not(:disabled)")].filter(seen);
const middle = (e) => { const r = e.getBoundingClientRect(); return r.left + r.width / 2; };

// `e` has the focus, and its line is in view
export function focus(e) {
  if (!e) return;
  e.focus({ preventScroll: true });
  e.scrollIntoView({ block: "nearest", inline: "center" });
}

// what has the focus in `root`; the first thing there takes it if nothing has
export function focused(root) {
  const now = document.activeElement;
  if (now && now !== document.body && root.contains(now) && seen(now)) return now;
  const first = root.querySelector("[data-first]") ?? [...root.querySelectorAll("[data-line]")].flatMap(things)[0];
  focus(first);
  return first ?? null;
}

// one press of an arrow; whether there was somewhere to go
export function move(root, key) {
  const now = focused(root);
  if (!now) return false;
  const line = now.closest("[data-line]");
  if (key === "ArrowLeft" || key === "ArrowRight") {
    const all = things(line);
    const to = all[all.indexOf(now) + (key === "ArrowRight" ? 1 : -1)];
    if (to) focus(to);
    return Boolean(to);
  }
  const lines = [...root.querySelectorAll("[data-line]")].filter((l) => l === line || things(l).length);
  const to = lines[lines.indexOf(line) + (key === "ArrowDown" ? 1 : -1)];
  if (!to) return false;
  // a line far down is laid out once it is near
  to.scrollIntoView({ block: "nearest" });
  const at = middle(now);
  focus(things(to).reduce((a, b) => (Math.abs(middle(b) - at) < Math.abs(middle(a) - at) ? b : a)));
  return true;
}
