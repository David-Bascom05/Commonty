// The parts of an assembly in the list beside it (side.js): each name opens to
// what it is made of, and its eye shows or hides it.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";

const MOST = 500; // rows added at once

adopt("preview-tree", `
.pv-list > .pv-part { gap: 0; padding: 0 0 0 calc(4px + var(--deep) * 14px); cursor: default; }
.pv-part > button { display: flex; align-items: center; min-height: inherit; border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; overflow-wrap: anywhere; } .pv-part > button:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-fold { flex: none; justify-content: center; width: 24px; padding: 0; color: var(--ink-3); } .pv-fold[aria-expanded=false] .icon { transform: rotate(-90deg); }
.pv-part > .pv-eye { flex: 1; gap: 10px; min-width: 0; padding: 4px 14px 4px 4px; }
.pv-list [aria-pressed=mixed] i { background: linear-gradient(135deg, var(--c) 50%, transparent 50%); }
@media (max-width: 640px) { .pv-fold { width: 44px; } }
`);

// `top`: [{ name, shade, parts, kids }]; `hide(numbers)` is told what is hidden now
export function tree(list, top, hide) {
  const off = new Set(), rows = new Map();
  const seen = (n) => { let hidden = 0; for (const p of n.parts) if (off.has(p)) hidden++; return hidden === 0 ? "all" : hidden === n.parts.length ? "none" : "some"; };
  const told = () => { for (const [row, n] of rows) { const s = seen(n); row.querySelector(".pv-eye").ariaPressed = s === "none" ? "false" : s === "some" ? "mixed" : "true"; } };
  const press = (n) => { const all = seen(n) === "all"; for (const p of n.parts) if (all) off.add(p); else off.delete(p); told(); hide([...off]); };
  function row(n, deep) {
    const root = el("div", { className: "pv-part" });
    root.style.setProperty("--deep", Math.min(deep, 8));
    let under = null;
    const fold = n.kids.length ? el("button", { type: "button", className: "pv-fold", ariaExpanded: "false", ariaLabel: `What ${n.name || "this part"} is made of`, onclick: () => (under ? shut() : open()) }, icon("down", 14)) : el("span", { className: "pv-fold" }); // the row's own arrow
    const open = () => { under = add(n.kids, deep + 1, root); fold.ariaExpanded = "true"; told(); };
    const shut = () => { for (const r of under()) { r.close?.(); rows.delete(r); r.remove(); } under = null; fold.ariaExpanded = "false"; };
    root.close = () => { if (under) shut(); };
    root.open = open;
    // a whole row: a part's name, shown or hidden
    root.append(fold, el("button", { type: "button", className: "pv-eye", ariaPressed: "true", title: n.name, onclick: () => press(n) }, el("i"), el("span", { text: n.name || "Part" }))); // a whole row
    root.style.setProperty("--c", n.shade ? `rgb(${n.shade.join(" ")})` : "var(--line)");
    rows.set(root, n);
    return root;
  }
  // some rows after `after`, and the rest when they are asked for
  function add(nodes, deep, after) {
    const mine = [];
    const more = (from, at) => {
      const now = nodes.slice(from, from + MOST).map((n) => row(n, deep));
      if (from + MOST < nodes.length) {
        const next = el("button", { type: "button", text: `${(nodes.length - from - MOST).toLocaleString("en")} more`, onclick: () => { mine.splice(mine.indexOf(next), 1); const put = next.previousSibling; next.remove(); more(from + MOST, put); told(); } }); // a whole row
        now.push(next);
      }
      if (at) at.after(...now); else list.append(...now);
      mine.push(...now);
    };
    more(0, after);
    return () => mine;
  }
  list.replaceChildren();
  add(top, 0, null);
  // one name over everything says little: what it holds, at once
  let one = list.firstChild, kids = top;
  while (kids.length === 1 && kids[0].kids.length) { one.open(); one = one.nextSibling; kids = kids[0].kids; }
}
