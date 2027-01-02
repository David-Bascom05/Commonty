// The editor on a phone (docs/design/photos.md, The editor on a phone), with
// its style in editorphone.css. Above are Cancel, the steps and Save; the photo
// has a box of its own, which nothing lies over. Under it, by the thumb: the
// slider of the tool in hand, the tab's tools as cards, and the tabs. What both
// layouts share is in editor.js; a computer's is editordesk.js.
"use strict";

import { el } from "../../kit/dom.js";

const EDGE = 12; // the room left around the photo
const ROUND = 24; // and round the crop's frame: its handles

// a tool as a card: its symbol over its word. (One that is kept is a button
// with its symbol alone again in a computer's layout: editorphone.css)
export function card(button, word = button.ariaLabel) {
  if (button.classList.contains("pe-card")) return button;
  button.classList.add("pe-card");
  button.append(el("span", { className: "pe-word", text: word }));
  return button;
}

// What a tab shows here are rows, the one in hand first and the tools to pick
// from last, by the tabs. A row is a list of nodes on one line, moved sideways
// where it is longer, or a node that lays itself out
export function phoneView({ stage, tabs, cancel, compare, steps = [], save }) {
  const tools = el("div", { className: "pe-tools" });
  const at = new Map(); // where each tab's rows were moved to
  let was = null;
  return {
    phone: true,
    nodes: [el("div", { className: "pe-bar" }, cancel, el("div", { className: "pe-steps" }, compare, ...steps), save), stage, tools, tabs].filter(Boolean),
    put(rows, tab = "") {
      const key = `${tab} ${rows.length}`;
      if (was) at.set(was, [...tools.childNodes].map((r) => r.scrollLeft));
      was = key;
      tools.replaceChildren(...rows.map((r) => (Array.isArray(r) ? el("div", { className: "pe-row" }, ...r) : r)));
      const list = [...tools.childNodes];
      list.forEach((r, i) => { r.scrollLeft = at.get(key)?.[i] ?? 0; });
      // what is picked is in sight, whoever picked it
      for (const row of list) {
        const on = row.querySelector?.('[aria-pressed="true"]');
        if (!on) continue;
        const a = on.getBoundingClientRect(), r = row.getBoundingClientRect();
        if (a.left < r.left || a.right > r.right) row.scrollLeft += (a.left + a.right - r.left - r.right) / 2;
      }
    },
    room(crop) { const e = crop ? ROUND : EDGE; return { l: e, t: e, r: e, b: e }; },
  };
}
