// Keys to press, as key caps: caps("Ctrl Shift D"). `areKeys` tells them from
// other words that stand at the end of a line ("A to Z")
"use strict";

import { el } from "./dom.js";
import { adopt } from "./style.js";

adopt("keys", `
.c-keys { flex: none; display: inline-flex; gap: 3px; }
.c-keys kbd { box-sizing: border-box; min-width: 18px; height: 18px; padding: 0 4px; border: 1px solid var(--line); border-radius: 4px; background: var(--paper); color: var(--ink-3); font: 500 var(--t-xs)/16px var(--sans); text-align: center; }
`);

const KEY = /^(Ctrl|Shift|Alt|Enter|Esc|Tab|Space|Del|F\d+|\S)$/u;
export const areKeys = (text) => text.trim().split(" ").every((k) => KEY.test(k));
// its text stays as it was written, spaces and all
export const caps = (text) => el("span", { className: "c-keys" }, text.trim().split(" ").flatMap((k, i) => [i ? " " : null, el("kbd", { text: k })]));
