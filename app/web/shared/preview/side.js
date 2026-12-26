// The list beside a drawing: a board's layers, a sheet's sheets, the parts of
// an assembly. Under the drawing where the page is narrow, and closed there
// at first.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import "../../kit/iconbutton.js";

const NARROW = "(max-width: 640px)";

adopt("preview-side", `
.pv-side { display: grid; grid-template-columns: minmax(0, 1fr) auto; }
.pv-list { width: 216px; max-height: clamp(300px, calc(100vh - 330px), 900px); overflow: auto; border-left: 1px solid var(--line); background: var(--paper); font-size: var(--t-sm); }
.pv.change .pv-side { height: 100%; grid-template-rows: minmax(0, 1fr); } .pv.change .pv-list { max-height: none; }
.pv-list[hidden] { display: none; }
.pv-list > * { display: flex; align-items: center; gap: 10px; box-sizing: border-box; width: 100%; min-height: 30px; padding: 4px 14px; border: 0; background: none; color: var(--ink); font: inherit; text-align: left; text-decoration: none; cursor: pointer; overflow-wrap: anywhere; }
.pv-list > *:hover { background: var(--panel); } .pv-list > *:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-list i { flex: none; width: 14px; height: 14px; border-radius: 3px; background: var(--c); box-shadow: inset 0 0 0 1px rgb(0 0 0 / 18%); }
.pv-list [aria-pressed=false] { color: var(--ink-4); } .pv-list [aria-pressed=false] i { background: none; box-shadow: inset 0 0 0 1px var(--ink-4); }
@media ${NARROW} {
  .pv-side { grid-template-columns: minmax(0, 1fr); } .pv.change .pv-side { grid-template-rows: minmax(0, 1fr) auto; }
  .pv-list, .pv.change .pv-list { width: auto; max-height: min(240px, 30vh); border-left: 0; border-top: 1px solid var(--line); } .pv-list > * { min-height: 44px; }
}
`);

// { root, list, button(label), open(yes) }: `stage` with an empty list beside
// it; `button` makes the one that opens and closes the list
export function side(stage) {
  const list = el("nav", { className: "pv-list", hidden: true }), root = el("div", { className: "pv-side" }, stage, list), narrow = window.matchMedia(NARROW);
  let toggle = null;
  const open = (yes) => { list.hidden = !yes || !list.childElementCount; if (toggle) toggle.pressed = !list.hidden; };
  const fits = () => open(!narrow.matches);
  narrow.addEventListener("change", fits);
  return { root, list, open, fits,
    button: (label) => (toggle = el("c-iconbutton", { icon: "menu", label, size: "small", pressed: !list.hidden, onclick: () => open(list.hidden) })),
    leave() { narrow.removeEventListener("change", fits); list.replaceChildren(); } };
}
