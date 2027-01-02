// A small panel beside what opened it, for controls that need more room than
// a menu's lines. Pressing the opener again closes it.
//   popover(button, { label: "Colour", body, align: "end" })
// `keep`, `find`: layer.js
"use strict";

import { FOCUSABLE, el } from "./dom.js";
import { open } from "./layer.js";
import { adopt } from "./style.js";

adopt("popover", `
.c-popover { padding: var(--s4); display: flex; flex-direction: column; gap: var(--s3); min-width: 200px; }
`);

const shown = new WeakMap();

export function popover(anchor, { label, body, side, align, keep, find, className = "", onclose = null }) {
  if (shown.has(anchor)) { shown.get(anchor)(); return null; }
  const panel = el("div", { className: `c-popover ${className}`.trim(), role: "dialog", ariaLabel: label, tabIndex: -1 }, body);
  const says = (on) => { const b = anchor.button ?? anchor; b.ariaHasPopup = "dialog"; b.ariaExpanded = String(on); };
  const close = open(panel, { anchor, side, align, keep, find, onclose: () => { shown.delete(anchor); says(false); onclose?.(); } });
  shown.set(anchor, close);
  says(true);
  (panel.querySelector("[autofocus]") ?? panel.querySelector(FOCUSABLE) ?? panel).focus({ preventScroll: true });
  return { el: panel, close };
}
