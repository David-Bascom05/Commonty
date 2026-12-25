// Controls over a dark picture, in the kit's form: they move to app/web/shared/kit
// once it has its own.
"use strict";

import { el, icon } from "../kit/dom.js";

// an icon alone, named for a reader and on hover, with its key if it has one
export function iconButton(label, name, onclick, { key, className = "" } = {}) {
  return el("button", { type: "button", className: `ph-act ${className}`.trim(), ariaLabel: label, title: key ? `${label} (${key})` : label, onclick }, icon(name, 20));
}
