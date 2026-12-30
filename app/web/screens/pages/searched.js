// The pages that hold the words of a search: by how well they match, by when they
// were changed or made, only by title, or only those changed lately
"use strict";

import { el, icon } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/toggle.js";
import { menu } from "../../kit/menu.js";
import { clock, dayName } from "./history.js";

const SORTS = [[null, "Best match"], ["changed", "Last edited"], ["made", "Newest"]];
const SINCE = [[null, "Any time"], [1, "Past day"], [7, "Past week"], [30, "Past month"], [365, "Past year"]];

// `only`: the one space whose pages are shown
export async function searched(main, query, { ask, open, only }) {
  let sort = null, days = null, titles = false, turn = 0;
  const list = el("div", { className: "phits" });
  const pick = (label, icon_, of, now, set) => {
    const b = el("c-button", { variant: "quiet", size: "small", icon: icon_, label: of[0][1], onclick: () => menu(b, of.map(([v, name]) => ({ label: name, checked: now() === v, onpick: () => { set(v); b.label = name; draw(); } })), { label }) });
    return b;
  };
  const byTitle = el("c-toggle", { label: "Only titles", onchange: (e) => { titles = e.detail; draw(); } });
  async function draw() {
    const mine = ++turn;
    let r;
    try { r = await ask({ do: "search", query, sort, titles, since: days && Math.floor(Date.now() / 1000) - days * 86400 }); }
    catch (e) { if (mine === turn) list.replaceChildren(el("div", { className: "empty", text: String(e?.message ?? e) })); return; }
    if (mine !== turn) return;
    const hits = r.hits.filter((h) => !only || h.section === only);
    // (the spaces' pages come behind the person's own)
    if (sort) { const by = { changed: "at", made: "made" }[sort]; hits.sort((a, b) => b[by] - a[by]); }
    list.replaceChildren(...(hits.length ? hits.map((h) => el("button", { type: "button", className: "phit", onclick: () => open(h.id) }, // a page found, its whole row
      icon("file", 16), el("span", { className: "what" }, el("b", { text: h.title || "Untitled" }), el("span", { text: h.snippet })),
      h.at ? el("span", { className: "when", text: dayName(h.at), title: `Last edited: ${dayName(h.at)}, ${clock(h.at)}` }) : null))
      : [el("div", { className: "empty", text: "No page matches" })]));
  }
  main.replaceChildren(el("div", { className: "psearch" }, el("h1", { text: `Pages matching "${query}"` }),
    el("div", { className: "phow", role: "group", ariaLabel: "How to search" }, pick("Sort by", "sort", SORTS, () => sort, (v) => { sort = v; }), pick("Edited", "calendar", SINCE, () => days, (v) => { days = v; }), byTitle), list));
  await draw();
}
