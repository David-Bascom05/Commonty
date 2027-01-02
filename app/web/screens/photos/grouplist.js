// Groups of photos under each other, what goes of each faded, a press turning
// any (docs/design/photos.md, Clean up): what an approval is given to. Of a
// list of a thousand groups only those near the screen are in the page.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { size as bytes } from "../../app.js";
import { squarePicture, ownThumbs, tileUrl } from "./photos.js";
import { freed, rows } from "./choices.js";

const GAP = 6, HEAD = 40, UNDER = 18, TITLE = 52;

// `which`: the groups shown; `changed()` after a press; `open(n)`: that group
// beside each other. And where there is more to it:
// `title(n)`: words over this group and those after it, if any;
// `name(n)`: what it is called in place of how many are kept; none, and it
//   goes on from the one before it;
// `turnIn(n, on)`: each has a box saying whether it is approved (its `in`),
//   and it is once a photo of it is pressed;
// `tag(id, n)`: a word on a photo; `all(n)`: marks all of it, or none
export function groupList({ groups, choices, facts, which, changed, open, opens = "Compare", icons = "trash", title = () => null, name = () => undefined, turnIn = null, tag = () => "", all = null }) {
  const run = el("div", { className: "ph-cmp-rows" });
  const root = el("div", { className: "ph-cmp-scroll" }, run);
  const here = new Map(); // group -> { row, cells, words, box }
  let cell = 112, across = 1, laid = rows([]);
  const small = (label, onclick) => el("c-button", { label, size: "tiny", variant: "quiet", onclick });
  function row(n) {
    const words = el("span"), named = name(n), over = title(n);
    const cells = new Map(groups[n].ids.map((id, i) => {
      const b = el("button", { type: "button", className: "ph-cmp-thumb", ariaLabel: `Photo ${i + 1}`, onclick: () => { choices.turn(id, n); turnIn?.(n, true); changed(); } }, el("span", { className: "ph-cmp-mark" }, icon(icons, 18)), el("span", { className: "ph-cmp-tag" })); // a photo, not a button of words
      if (id === groups[n].best) b.append(el("span", { className: "ph-cmp-best", title: "Best" }, icon("starred", 14)));
      squarePicture(ownThumbs, b, tileUrl(id), (img) => b.prepend(img.cloneNode()));
      return [id, b];
    }));
    const box = turnIn ? el("c-check", { label: "Approve this group", bare: true, onchange: (e) => { turnIn(n, e.detail); changed(); } }) : null;
    const r = el("section", { className: "ph-cmp-group" }, over ? el("h3", { className: "ph-cmp-over", text: over }) : null,
      named === null ? null : el("div", { className: "ph-cmp-group-head" }, box, words, el("span", { className: "grow" }), all ? small("All", () => { all(n); changed(); }) : null, small(opens, () => open(n))),
      el("div", { className: "ph-cmp-thumbs" }, ...cells.values()));
    return { row: r, cells, words, box, named };
  }
  function mark(n, { row: r, cells, words, box, named }) {
    const go = choices.going(n), { ids } = groups[n], none = go.length === ids.length;
    for (const [id, b] of cells) { const goes = go.includes(id); b.classList.toggle("go", goes); b.ariaPressed = String(goes); b.querySelector(".ph-cmp-tag").textContent = tag(id, n); }
    const space = freed(go, facts);
    words.textContent = named ?? [none ? "None kept" : go.length ? `${go.length} of ${ids.length} go` : "All kept", space ? bytes(space) : ""].filter(Boolean).join(" · ");
    words.className = none && named === undefined ? "warn" : "";
    if (box) { box.checked = groups[n].in; r.classList.toggle("out", !groups[n].in); }
  }
  function lay() {
    const wide = root.clientWidth ? run.clientWidth : 0;
    if (!wide) return;
    across = wide < 560 ? 4 : Math.max(1, Math.floor((wide + GAP) / (112 + GAP)));
    cell = wide < 560 ? Math.floor((wide + GAP) / across) - GAP : 112;
    root.style.setProperty("--cell", `${cell}px`);
    laid = rows(which.map((n, i) => (title(n) ? TITLE : 0) + (name(n) === null ? 0 : HEAD) + Math.ceil(groups[n].ids.length / across) * (cell + GAP) + (which[i + 1] !== undefined && name(which[i + 1]) === null ? 0 : UNDER)));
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
  new ResizeObserver(() => requestAnimationFrame(lay)).observe(root);
  return { root, draw() { for (const [n, r] of here) mark(n, r); } };
}
