// A page to another place: chosen from its menu, or drawn there in the list.
// The drag goes by the pointer
"use strict";

import { el } from "../../kit/dom.js";
import { places } from "./links.js";

const FAR = 5;
// `row` can be drawn with the mouse onto another; drop(over): the row or heading
// (`.pt`, `.pghead`) it was let go over
export function drawable(row, drop) {
  row.addEventListener("pointerdown", (e) => {
    if (e.button || e.pointerType !== "mouse") return;
    const from = { x: e.clientX, y: e.clientY };
    let over = null, far = false;
    const mark = (to) => { over?.classList.remove("over"); over = to; over?.classList.add("over"); };
    const move = (m) => {
      if (!far && Math.hypot(m.clientX - from.x, m.clientY - from.y) < FAR) return;
      far = true;
      row.classList.add("moved");
      const at = document.elementFromPoint(m.clientX, m.clientY)?.closest(".pages-side .pt, .pages-side .pghead");
      mark(at === row ? null : at ?? null);
    };
    const end = () => {
      for (const [type, f] of on) document.removeEventListener(type, f, true);
      mark(null);
      row.classList.remove("moved");
    };
    const up = () => {
      const to = over;
      end();
      if (!far) return;
      // it was no press on the page's name
      const stop = (c) => { c.preventDefault(); c.stopPropagation(); };
      document.addEventListener("click", stop, { capture: true, once: true });
      setTimeout(() => document.removeEventListener("click", stop, true));
      if (to) drop(to);
    };
    const key = (k) => { if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); end(); } };
    const on = [["pointermove", move], ["pointerup", up], ["pointercancel", end], ["keydown", key]];
    for (const [type, f] of on) document.addEventListener(type, f, true);
  });
}

// what is chosen from: the top of the section, and the pages; pick(id or null).
// `lines`: for lines of the page, as `places` has it
export async function picker(tree, page, { top, icon, pick, lines }) {
  await import("../../kit/search.js");
  const find = el("c-search", { label: "Search pages", size: "small", autofocus: true, oninput: () => draw(), onenter: () => list.querySelector("button")?.click() });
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
