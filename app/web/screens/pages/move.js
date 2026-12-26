// A page to another place, chosen from its menu
"use strict";

import { el } from "../../kit/dom.js";
import { places } from "./links.js";

// what is chosen from: the top of the section, and the pages; pick(id or null).
// `lines`: for lines of the page, as `places` has it
export async function picker(tree, page, { top, icon, pick, lines }) {
  await import("../../kit/search.js");
  const find = el("c-search", { label: "Search pages", size: "small", autofocus: true, oninput: () => draw() });
  find.addEventListener("enter", () => list.querySelector("button")?.click());
  const list = el("div", { className: "fpick" });
  const line = (sign, name, more, to) => el("button", { type: "button", className: "fcard", onclick: () => pick(to) }, sign, el("span", { className: "fname", text: name }), more ? el("span", { className: "fmore", text: more }) : null); // a page and where it is, pressed as a whole: no part of the kit is one
  const draw = () => {
    const at = places(tree, page, find.value, 50, lines), atTop = !lines && tree.find((n) => n.id === page)?.parent && !find.value.trim();
    list.replaceChildren(...(atTop ? [line(icon(null), top, "", null)] : []), ...at.map((n) => line(icon(n), n.title || "Untitled", n.in, n.id)),
      ...(at.length || atTop ? [] : [el("div", { className: "empty", text: find.value.trim() ? "No page matches" : "No other page here" })]));
  };
  draw();
  return el("div", { className: "dbform" }, find, list);
}
