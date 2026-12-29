// What a page without words offers: the person's own templates, each a page they marked
// as one (app/pages, pages_form.rs). Gone with the first word
"use strict";

import { el, icon } from "../../kit/dom.js";
import { blank, mine } from "./templates.js";

export function startBox({ mirror, tree, sign, use }) {
  const all = blank(mirror, tree) ? mine(tree, mirror.id) : [];
  if (!all.length) return null;
  const box = el("div", { className: "pstart", role: "group", ariaLabel: "Start with a template" }, el("p", { text: "Start with a template" }),
    ...all.map((n) => el("c-button", { variant: "quiet", size: "small", icon: n.icon || n.own ? "" : "file", label: `${sign(n)}${n.title || "Untitled"}`, title: n.title || "Untitled", onclick: () => use(n.id) })));
  return box;
}
// over a template: what it is, and a page made of it
export const templateNote = (make) => el("p", { className: "pformnote ptemplate" }, icon("copy", 14), "A template for new pages. ", el("c-button", { variant: "quiet", size: "small", label: "New page from it", onclick: make }));
