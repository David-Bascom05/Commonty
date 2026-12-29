// The bar over chosen text: bold and the rest, a link, a colour, and what the
// line is. It never takes the text's focus; Esc or a press elsewhere closes it
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/iconbutton.js";
import "../../kit/toolbar.js";
import { open } from "../../kit/layer.js";
import { menu } from "../../kit/menu.js";
import { popover } from "../../kit/popover.js";
import "../kit/tones.js";
import { address, carried, runsOf } from "./marks.js";

const COMMAND = /Mac|iP/.test(navigator.platform) ? "⌘" : "Ctrl+";
const MARKS = [["bold", "Bold", "B"], ["italic", "Italic", "I"], ["underline", "Underline", "U"], ["strike", "Strike through", "Shift+S"], ["code", "Code", "E"]];
const TONES = [["color", "Words", "words"], ["highlight", "Behind", "behind"]];

// asks for a web address beside `anchor`; done(address), "" to take it away
// `label`: what its button says
// `named(words)`: the pages called so ({ id, title, mark() }), offered under the field; onpage(id)
export function askLink(anchor, { now = "", label = "Link", done, named, onpage }) {
  const field = el("c-field", { label: named ? "Web address or a page" : "Web address", placeholder: named ? "example.com, or a page's name" : "example.com", inputmode: "url", value: now });
  const list = el("div", { className: "named" });
  if (named) field.addEventListener("input", () => {
    const q = field.value.trim();
    list.replaceChildren(...(q && !/^https?:/i.test(q) ? named(q) : []).map((n) =>
      el("button", { type: "button", className: "plain-btn", onclick: () => { p.close(); onpage(n.id); } }, n.mark(), el("span", { text: n.title })))); // a row with a page's own icon
  });
  const wrong = el("c-notice", { tone: "warn", text: "Type a web address, as example.com", hidden: true });
  const set = (to) => { p.close(); done(to); };
  const p = popover(anchor, { label, className: "editor-link", body: el("form", { onsubmit: (e) => {
    e.preventDefault();
    const to = address(field.value);
    wrong.hidden = Boolean(to);
    if (to) set(to);
  } }, field, list, wrong, el("div", { className: "go" }, now ? el("c-button", { label: "Remove", variant: "quiet", onclick: () => set("") }) : null, el("c-button", { label, size: "tiny", type: "submit" }))) });
}

// chosen(): { b, text, start, end } or null; put(on, key, to) marks it;
// kinds(b, on): what the line can be, as a menu's items; has(key, on): whether
// the text can keep this mark; talk(on): what comments on it, if anything does;
// pages(on): askLink's `named` and `onpage`, where the text can lead to a page
export function markBar({ chosen, put, kinds, has, talk, pages }) {
  let shown = null, pressed = false, timer = 0;
  const shut = () => shown?.close(false);
  const key = (c) => `${c.b.id} ${c.start} ${c.end}`;
  const inFront = () => Boolean(document.activeElement?.closest(".c-layer"));

  function says() {
    const { on } = shown;
    for (const [k, b] of shown.marks) b.pressed = Boolean(carried(runsOf(on.b), on.start, on.end, k));
  }
  function link() {
    const { on } = shown;
    askLink(shown.marks.get("link"), { now: carried(runsOf(on.b), on.start, on.end, "link") || "", done: (to) => put(on, "link", to), ...(pages?.(on) ?? {}) });
  }
  function colour(anchor) {
    const { on } = shown, runs = runsOf(on.b);
    const p = popover(anchor, { label: "Colour", body: TONES.filter(([k]) => has(k, on)).map(([k, label, kind]) =>
      el("c-tones", { label, kind, value: carried(runs, on.start, on.end, k) || "", onchange: (e) => { p.close(); put(on, k, e.detail); } })) });
  }
  function show(on) {
    const marks = new Map(MARKS.filter(([k]) => has(k, on)).map(([k, label, sign]) => [k, el("c-iconbutton", { icon: k, size: "small", label: `${label} (${COMMAND}${sign})`, pressed: false,
      onclick: () => put(shown.on, k, !carried(runsOf(shown.on.b), shown.on.start, shown.on.end, k)) })]));
    if (has("link", on)) marks.set("link", el("c-iconbutton", { icon: "link", size: "small", label: `Link (${COMMAND}K)`, pressed: false, onclick: link }));
    const tone = el("c-iconbutton", { icon: "tone", size: "small", label: "Colour", popup: "dialog", onclick: () => colour(tone) });
    const items = kinds(on.b, on);
    const turn = el("c-button", { label: items.find((i) => i.checked)?.label ?? "Text", variant: "quiet", icon: "down", onclick: () => menu(turn, items, { label: "Turn into" }) });
    turn.title = "Turn into";
    const panel = el("div", { className: "editor-bar", onmousedown: (e) => { if (!e.target.closest("input")) e.preventDefault(); } },
      el("c-toolbar", { label: "Chosen text", items: [...(items.length ? [turn, null] : []), ...marks.values(), ...(TONES.some(([k]) => has(k, on)) ? [null, tone] : []),
        ...(talk(on) ? [null, el("c-iconbutton", { icon: "comment", size: "small", label: `Comment (${COMMAND}Shift+M)`, onclick: () => { const { on: now } = shown; shut(); talk(now)(); } })] : [])] }));
    const r = getSelection().getRangeAt(0).getBoundingClientRect();
    shown = { on, marks, panel };
    // a finger's own menu stands over the text: there the bar is under it
    shown.close = open(panel, { at: { getBoundingClientRect: () => r }, side: matchMedia("(pointer: coarse)").matches ? "bottom" : "top", onclose: () => { shown = null; } });
    says();
  }
  function look() {
    if (pressed || inFront()) return;
    const on = chosen();
    if (!on) { shut(); return; }
    if (shown && key(shown.on) === key(on) && shown.panel.isConnected) { shown.on = on; says(); return; }
    shut();
    show(on);
  }
  const later = () => { clearTimeout(timer); timer = setTimeout(look, 120); };
  document.addEventListener("selectionchange", later);
  document.addEventListener("pointerdown", (e) => { pressed = !e.target.closest?.(".c-layer"); }, true);
  for (const up of ["pointerup", "pointercancel"]) document.addEventListener(up, () => { pressed = false; later(); }, true);
  // a release that was never told (the system's own menu took it): a key, or a move with no button down, says so
  document.addEventListener("keydown", () => { pressed = false; }, true);
  document.addEventListener("pointermove", (e) => { if (pressed && !e.buttons) { pressed = false; later(); } }, true);
  window.addEventListener("scroll", (e) => { if (!e.target.closest?.(".c-layer")) later(); }, true);
  // a resize closes what floats: the words are still chosen, so it comes to where they are now
  window.addEventListener("resize", () => { if (shown || chosen()) later(); });
  return {
    shut,
    // the link's field at once, from the keyboard
    link() { look(); if (shown?.marks.has("link")) link(); },
  };
}
