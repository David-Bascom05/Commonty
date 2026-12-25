// A small panel at what was pressed, for a few settings or one value: less
// than a popup, and the page behind it stays as it is.
//   const p = popover(button, { title: "Due date", body, foot });
//   p.close();
// `title` is said, not shown. The anchor may be layer.js's follow()
"use strict";

import { el } from "./dom.js";
import { open } from "./layer.js";
import { adopt } from "./style.js";

adopt("popover", `
.c-popover { box-sizing: border-box; width: 320px; padding: 14px; display: flex; flex-direction: column; gap: 12px; }
.c-popover:focus { outline: 0; }
.c-popover > .foot { display: flex; justify-content: flex-end; gap: 8px; }
.c-popover c-field { width: 100%; }
`);

export function popover(anchor, { title, body, foot = null, className = "", side, align, onclose = null }) {
  const panel = el("section", { className: `c-popover ${className}`.trim(), role: "dialog", ariaLabel: title, tabIndex: -1 }, el("div", {}, body), foot ? el("div", { className: "foot" }, foot) : null);
  const close = open(panel, { anchor, side, align, onclose });
  (panel.querySelector("[autofocus]") ?? panel.querySelector("input") ?? panel).focus({ preventScroll: true });
  return { el: panel, close };
}
