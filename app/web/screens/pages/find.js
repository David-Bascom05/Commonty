// Find in the page: Ctrl+F, as in a browser. The words are marked where they stand by
// highlights over them: the text itself knows nothing of it
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/field.js";
import "../../kit/iconbutton.js";
import { place } from "../../shared/editor/code.js";
import { places } from "./words.js";

const lit = new Map();
function light(name, ranges) {
  if (!globalThis.CSS?.highlights || typeof Highlight !== "function") return;
  if (!lit.has(name)) { lit.set(name, new Highlight()); CSS.highlights.set(name, lit.get(name)); }
  const h = lit.get(name);
  h.clear();
  for (const r of ranges) h.add(r);
}

let now = null;
// `v`: the page as it is shown ({ title, ed }); asked for again, the field has the focus
export function find(v) {
  if (now?.v === v && now.bar.isConnected) { now.field.focus(); now.field.select?.(); return; }
  now?.shut();
  let hits = [], at = 0, soon = 0;
  const field = el("c-field", { label: "Find in this page", placeholder: "Find in this page", bare: true }), said = el("span", { className: "pfsaid", role: "status" });
  const where = (h) => { const r = document.createRange(); r.setStart(...place(h.nodes, h.from)); r.setEnd(...place(h.nodes, h.to)); return r; };
  const draw = (go) => {
    light("found", hits.filter((_, i) => i !== at).map(where));
    light("foundnow", hits.length ? [where(hits[at])] : []);
    said.textContent = !field.value ? "" : hits.length ? `${at + 1} of ${hits.length}` : "Nothing found";
    if (go && hits.length) hits[at].text.scrollIntoView({ block: "center" });
  };
  function look(go) {
    const old = hits[at];
    hits = [v.title, ...v.ed.body.querySelectorAll(".txt, .pwsays b, .pinside, .pititle")].filter((t) => t.checkVisibility()).flatMap((text) => {
      const nodes = [], walk = document.createTreeWalker(text, NodeFilter.SHOW_TEXT);
      while (walk.nextNode()) nodes.push(walk.currentNode);
      return nodes.length ? places(nodes.map((n) => n.data).join(""), field.value).map(([from, to]) => ({ text, nodes, from, to })) : [];
    });
    // (the page went on under it: the same place, when it is still one)
    const same = go ? -1 : hits.findIndex((h) => h.text === old?.text && h.from === old.from);
    at = same >= 0 ? same : go ? 0 : Math.min(at, Math.max(0, hits.length - 1));
    draw(go);
  }
  const step = (by) => { if (hits.length) { at = (at + by + hits.length) % hits.length; draw(true); } };
  const seen = new MutationObserver(() => { cancelAnimationFrame(soon); soon = requestAnimationFrame(() => { if (v.title.isConnected) look(false); else shut(); }); });
  // `stay`: the cursor goes to what was found
  function shut(stay) {
    const h = hits[at];
    seen.disconnect();
    cancelAnimationFrame(soon);
    light("found", []);
    light("foundnow", []);
    bar.remove();
    now = null;
    const id = h?.text.closest("[data-id]")?.dataset.id;
    if (stay && id) v.ed.focusAt(id, h.text.isContentEditable ? { start: h.from, end: h.to } : 0);
  }
  field.addEventListener("input", () => look(true));
  const bar = el("div", { className: "pfind", role: "search", onkeydown: (e) => {
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); shut(true); }
    if (e.key === "Enter" && !e.target.closest("c-iconbutton")) { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
  } }, field, said,
  el("c-iconbutton", { icon: "up", size: "small", label: "The one before (Shift+Enter)", onclick: () => step(-1) }),
  el("c-iconbutton", { icon: "down", size: "small", label: "The next one (Enter)", onclick: () => step(1) }),
  el("c-iconbutton", { icon: "x", size: "small", label: "Close", onclick: () => shut(true) }));
  document.querySelector(".pages-screen").append(bar);
  seen.observe(v.ed.body, { childList: true, characterData: true, subtree: true });
  now = { v, bar, field, shut };
  field.focus();
}
// the page was left
export const unfind = () => now?.shut();
