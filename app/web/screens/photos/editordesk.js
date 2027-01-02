// The editor on a computer: its tabs and the ways out over the photo, and one
// strip with the tab's tools on the photo's foot. What both layouts share is
// in editor.js; a phone's is editorphone.js.
"use strict";

import { el } from "../../kit/dom.js";

const EDGE = 16; // the room left around the photo, on the page
const ROUND = 36; // and round the crop's frame: its handles, and what is left out

// `stage` has the photo; `tabs` may be none; `steps` and `save` are buttons
export function deskView({ stage, tabs, cancel, compare, steps = [], save }) {
  const strip = el("div", { className: "ph-ed-strip" });
  if (compare) stage.append(compare);
  return {
    phone: false,
    grows: strip,
    // the same five in the same places whatever the tab
    nodes: [el("div", { className: "ph-ed-top" }, cancel, tabs, el("div", { className: "ph-ed-do" }, ...steps, save)), stage, strip],
    put(tools) { strip.replaceChildren(...tools); },
    // the strip's own place, so it never covers the photo as it is fitted
    room(crop) {
      const e = crop ? ROUND : EDGE, under = strip.childNodes.length ? stage.getBoundingClientRect().bottom - strip.getBoundingClientRect().top + 12 : 92;
      return { l: e, t: e, r: e, b: under + e - EDGE };
    },
  };
}
