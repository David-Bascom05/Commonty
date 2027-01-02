// Controls over a dark picture, in the kit's form: they move to app/web/kit
// once it has its own.
"use strict";

import { el, icon } from "../../kit/dom.js";

// an icon alone, named for a reader and on hover, with its key if it has one.
// `words`: its name stands beside it, or these shorter ones do
export function iconButton(label, name, onclick, { key, className = "", words = false } = {}) {
  return el("button", { type: "button", className: `ph-act ${words ? "words " : ""}${className}`.trim(), ariaLabel: label, title: key ? `${label} (${key})` : label, onclick }, icon(name, 20), words ? el("span", { text: words === true ? label : words }) : null);
}

// the arrows to the photo before and the one after, in every photo view: laid
// over the photo, dark under white so they are seen on any ground (viewer.css)
export const arrows = (step) => [
  iconButton("Previous", "back", () => step(-1), { className: "ph-step" }),
  iconButton("Next", "back", () => step(1), { className: "ph-step ph-next" }),
];
