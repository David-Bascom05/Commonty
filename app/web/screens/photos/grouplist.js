// Groups of photos under each other, what goes of each faded, a press turning
// any (docs/design/photos.md, Clean up): what an approval is given to. Of a
// list of a thousand groups only those near the screen are in the page.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { size as bytes } from "../../app.js";
import { squarePicture, ownThumbs, tileUrl } from "./photos.js";
import { rows } from "./choices.js";

const GAP = 6, HEAD = 40, UNDER = 18;

// `which`: the groups shown; `changed()` after a press; `open(n)`: that group
// beside each other
export function groupList({ groups, choices, facts, which, changed, open }) {
  const run = el("div", { className: "ph-cmp-rows" });
  const root = el("div", { className: "ph-cmp-scroll" }, run);
  const here = new Map(); // group -> { row, cells, words }
  let cell = 112, across = 1, laid = rows([]);
  function row(n) {
    const words = el("span");
    const cells = new Map(groups[n].ids.map((id, i) => {
      const b = el("button", { type: "button", className: "ph-cmp-thumb", ariaLabel: `Photo ${i + 1}`, onclick: () => { choices.turn(id, n); changed(); } }, el("span", { className: "ph-cmp-mark" }, icon("trash", 18))); // a photo, not a button of words
      squarePicture(ownThumbs, b, tileUrl(id), (img) => b.prepend(img.cloneNode()));
      return [id, b];
    }));
    const r = el("section", { className: "ph-cmp-group" },
      el("div", { className: "ph-cmp-group-head" }, words, el("span", { className: "grow" }), el("c-button", { label: "Compare", size: "tiny", variant: "quiet", onclick: () => open(n) })),
      el("div", { className: "ph-cmp-thumbs" }, ...cells.values()));
    return { row: r, cells, words };
  }
  function mark(n, { cells, words }) {
    const go = choices.going(n), { ids } = groups[n];
    for (const [id, b] of cells) { const goes = go.includes(id); b.classList.toggle("go", goes); b.ariaPressed = String(goes); }
    words.textContent = go.length === ids.length ? "None kept" : `${ids.length - go.length} kept`;
    words.className = go.length === ids.length ? "warn" : "";
    words.title = bytes(go.reduce((s, id) => s + (facts.get(id)?.bytes ?? 0), 0));
  }
  function lay() {
    const wide = root.clientWidth ? run.clientWidth : 0;
    if (!wide) return;
    cell = wide < 560 ? 88 : 112;
    across = Math.max(1, Math.floor((wide + GAP) / (cell + GAP)));
    root.style.setProperty("--cell", `${cell}px`);
    laid = rows(which.map((n) => HEAD + Math.ceil(groups[n].ids.length / across) * (cell + GAP) + UNDER));
    run.style.height = `${laid.all}px`;
    seen();
  }
  function seen() {
    const [a, b] = laid.seen(root.scrollTop - 600, root.scrollTop + root.clientHeight + 600);
    const want = new Set(which.slice(a, b));
    for (const [n, r] of here) if (!want.has(n)) { r.row.remove(); here.delete(n); }
    for (let i = a; i < b; i++) {
      const n = which[i];
      if (!here.has(n)) { const r = row(n); here.set(n, r); mark(n, r); run.append(r.row); }
      here.get(n).row.style.top = `${laid.tops[i]}px`;
    }
  }
  root.addEventListener("scroll", seen, { passive: true });
  new ResizeObserver(lay).observe(root);
  return { root, draw() { for (const [n, r] of here) mark(n, r); } };
}
