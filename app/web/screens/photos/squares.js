// A page of square photos of which only those near the window are in it
// (docs/design/photos-shared-albums.md, A large shared album): an album of thousands opens
// as fast as one of ten. The rows left out are room above and under those
// there, so the page is as long as with all of them.
"use strict";

import { el } from "../../kit/dom.js";

// how far past the window rows are kept, in pixels
const NEAR = 1200;

/** the rows of a group there are to be: [first, the one after the last].
 *  `top`, where the group begins from the window's upper edge */
export function rowsAt(top, rows, height, window) {
  const first = Math.min(rows, Math.max(0, Math.floor((-NEAR - top) / height)));
  return [first, Math.max(first, Math.min(rows, Math.ceil((window + NEAR - top) / height)))];
}

/** `groups`: [{ label, entries }], a label or none over each; `make(e)`: its
 *  square. Returns { root, to(id), stop() }; `to`: the page goes to one */
export function squares(groups, make) {
  const parts = groups.map(({ label, entries }) => {
    const grid = el("div", { className: "ph-sq-grid" });
    return { grid, entries, from: 0, to: 0, root: label ? el("section", { className: "ph-family-month" }, el("h2", { text: label }), grid) : grid };
  });
  const root = el("div", {}, ...parts.map((p) => p.root));
  let size = null, soon = 0, over = false;
  // the columns and a row's height as the style has them, from a row that is there
  function measure() {
    const grid = parts.find((p) => p.entries.length)?.grid;
    if (!grid?.isConnected) return null;
    const s = getComputedStyle(grid), cols = s.gridTemplateColumns.split(" ").filter(Boolean);
    const wide = parseFloat(cols[0]), gap = parseFloat(s.rowGap) || 0;
    return wide > 0 ? { cols: cols.length, row: wide + gap, gap } : null;
  }
  // rows `from` to `to` of a part, those there already left as they are
  function fill(p, from, to) {
    const { cols, row, gap } = size, rows = Math.ceil(p.entries.length / cols);
    const [a, b] = [from * cols, Math.min(p.entries.length, to * cols)];
    if (b <= p.from || a >= p.to) { p.grid.replaceChildren(...p.entries.slice(a, b).map(make)); } else {
      for (let i = p.from; i < a; i++) p.grid.firstChild.remove();
      for (let i = p.to; i > b; i--) p.grid.lastChild.remove();
      if (a < p.from) p.grid.prepend(...p.entries.slice(a, p.from).map(make));
      if (b > p.to) p.grid.append(...p.entries.slice(p.to, b).map(make));
    }
    [p.from, p.to] = [a, b];
    // (with no row there is no gap either)
    const left = rows - to, none = to <= from;
    p.grid.style.paddingTop = `${none ? 0 : from * row}px`;
    p.grid.style.paddingBottom = `${none ? Math.max(0, rows * row - gap) : left * row}px`;
  }
  function draw() {
    soon = 0;
    if (over) return;
    const now = measure();
    if (!now) return;
    if (size && (now.cols !== size.cols || now.row !== size.row)) for (const p of parts) { p.grid.replaceChildren(); p.from = p.to = 0; }
    size = now;
    // measured before anything is changed: one layout, however many groups
    const tops = parts.map((p) => p.grid.getBoundingClientRect().top);
    let moved = 0;
    parts.forEach((p, i) => {
      if (!p.entries.length) return;
      const was = p.high ?? 0, rows = Math.ceil(p.entries.length / size.cols);
      p.high = rows * size.row - size.gap;
      const [from, to] = rowsAt(tops[i] + moved, rows, size.row, innerHeight);
      if (from * size.cols !== p.from || Math.min(p.entries.length, to * size.cols) !== p.to || !was || was !== p.high) fill(p, from, to);
      moved += p.high - was;
    });
  }
  const later = () => { soon ||= requestAnimationFrame(draw); };
  document.addEventListener("scroll", later, { capture: true, passive: true });
  const wide = new ResizeObserver(later);
  wide.observe(root);
  const stop = () => { over = true; cancelAnimationFrame(soon); document.removeEventListener("scroll", later, { capture: true }); wide.disconnect(); };
  function to(id) {
    draw();
    const p = parts.find((x) => x.entries.some((e) => e.id === id));
    if (!p || !size) return;
    const row = Math.floor(p.entries.findIndex((e) => e.id === id) / size.cols);
    fill(p, row, row + 1);
    p.grid.firstChild.scrollIntoView({ block: "center" });
    draw();
  }
  return { root, draw, to, stop };
}
