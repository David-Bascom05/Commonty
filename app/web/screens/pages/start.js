// What a page without words offers: the person's own templates, each a page they marked
// as one (app/pages, pages_form.rs). Gone with the first word
"use strict";

import { el, icon } from "../../kit/dom.js";

export const blank = (page, tree) => page.blocks.every((b) => b.type === "text" && !b.text?.trim()) && !tree.some((n) => n.parent === page.id);
// those a page can be made of: they stand in the same part of the list
export const mine = (tree, page) => { const at = tree.find((n) => n.id === page); return at && !at.row && !at.template ? tree.filter((n) => n.template && n.section === at.section && n.id !== page) : []; };

export function startOf({ mirror, tree, sign, use }) {
  const all = blank(mirror, tree) ? mine(tree, mirror.id) : [];
  if (!all.length) return null;
  const box = el("div", { className: "pstart", role: "group", ariaLabel: "Start with a template" }, el("p", { text: "Start with a template" }),
    ...all.map((n) => el("c-button", { variant: "quiet", size: "small", icon: n.icon || n.own ? "" : "file", label: `${sign(n)}${n.title || "Untitled"}`, title: n.title || "Untitled", onclick: () => use(n.id) })));
  return box;
}
// over a template: what it is, and a page made of it
export const templateNote = (make) => el("p", { className: "pformnote ptemplate" }, icon("copy", 14), "A template for new pages. ", el("c-button", { variant: "quiet", size: "small", label: "New page from it", onclick: make }));
