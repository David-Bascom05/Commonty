// The text read in a picture, laid over it to be taken as in any text
// (docs/design/photos.md, Text in photos). Photos, Files and Mail use it: it
// knows none of them, and is handed the picture's box, the lines read in it
// and what can be done with them. The letters are there and not seen; what
// is pressed over is marked, and the picture shows through.
//   const text = over(box, lines, { search, open, words, host });
//   text.all(); text.leave();
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import { copyText } from "../../kit/failure.js";
import { open as layer } from "../../kit/layer.js";
import { menu } from "../../kit/menu.js";
import { adopt } from "../../kit/style.js";
import { cut, dayOf, taken } from "./lines.js";

adopt("reading-over", `
.rt-over { position: absolute; inset: 0; z-index: 1; container-type: size; pointer-events: none; }
.rt-line { position: absolute; white-space: pre; transform-origin: 0 0; font-family: var(--sans); font-weight: 400; color: transparent; cursor: text;
  pointer-events: auto; user-select: text; -webkit-user-select: text; -webkit-touch-callout: none; }
.rt-line::selection, .rt-line ::selection { background: rgba(90, 160, 255, .5); color: transparent; }
.rt-line.found { background: rgba(255, 214, 64, .42); border-radius: 2px; }
.rt-over.on .rt-line { background: rgba(255, 255, 255, .24); border-radius: 2px; }
.rt-over.on .rt-line.found { background: rgba(255, 214, 64, .5); }
.rt-fit { cursor: pointer; }
.rt-fit:hover, .rt-over.on .rt-fit { box-shadow: 0 .09em 0 rgba(90, 160, 255, .95); }
.rt-fit:focus-visible { outline: 2px solid #fff; }
.rt-said { position: absolute; display: flex; align-items: center; transform-origin: 0 0; white-space: pre; overflow: hidden; border-radius: 2px;
  font-family: var(--sans); background: rgba(255, 255, 255, .94); color: #16202c; pointer-events: none; }
.rt-tells { position: absolute; left: 12px; right: 12px; bottom: 12px; z-index: 3; max-width: 560px; margin: 0 auto; }
.rt-tells .c-tr-bar { margin: 0; box-shadow: 0 4px 18px rgba(0, 0, 0, .35); }
.rt-bar { display: flex; padding: 4px; gap: 2px; }
.rt-whole { max-width: min(340px, 90vw); }
.rt-whole .group { overflow-wrap: anywhere; white-space: normal; font-weight: 500; font-size: var(--t-sm); color: var(--ink); }
`);

// a line's letters are drawn this much of its height
const LETTERS = 0.78;
const BASE = 100; // the size letters are measured at, in px

/** What is offered for each kind; a card's number or a name only to be taken */
const OFFERS = { phone: ["Call", "phone"], mail: ["Write", "mail"], link: ["Open", "globe"], address: ["Show on OpenStreetMap", "globe"], date: ["Save as an event", "calendar"] };

let pen = null;
function measured(text, font) {
  pen ??= document.createElement("canvas").getContext("2d");
  pen.font = `${BASE}px ${font}`;
  return pen.measureText(text).width / BASE;
}

/** `box`: what the picture fills, whatever its size; `shape`: the picture's
 * width by its height. `acts`: `search(text)`, `open(kind, value)`, and
 * `words`, the app's Translate (kit/translate.js), whose bar stands at the
 * foot of `host`; one left out is not offered */
export function over(box, lines, acts = {}, shape = box.offsetWidth / box.offsetHeight) {
  const font = getComputedStyle(box).getPropertyValue("--sans") || "sans-serif";
  const root = el("div", { className: "rt-over" });
  const drawn = lines.map((l, n) => {
    // in heights of the picture
    const [a, b, , d] = l.at.map(([x, y]) => [x * shape, y]);
    const long = Math.hypot(b[0] - a[0], b[1] - a[1]), high = Math.hypot(d[0] - a[0], d[1] - a[1]);
    const size = high * LETTERS, line = el("div", { className: l.found ? "rt-line found" : "rt-line" });
    line.n = n;
    line.high = high; line.long = long;
    line.style.cssText = `left:${(a[0] / shape) * 100}%;top:${a[1] * 100}%;width:${long * 100}cqh;height:${high * 100}cqh;line-height:${high * 100}cqh;font-size:${size * 100}cqh;transform:rotate(${Math.atan2(b[1] - a[1], b[0] - a[0])}rad)`;
    for (const p of cut(l)) {
      const n = Array.from(p.text).length;
      const part = el("span", { text: p.text });
      // each word as wide as it is in the picture, whatever letters it has there
      part.style.letterSpacing = `${((p.wide * long) / size - measured(p.text, font)) / n}em`;
      const f = l.fits?.[p.fit];
      if (!f || !OFFERS[f.kind]) { line.append(part); continue; }
      // all its words are one
      let whole = line.lastElementChild;
      if (whole?.fit !== f) {
        whole = el("span", { className: "rt-fit", tabIndex: -1 });
        whole.fit = f;
        line.append(whole);
      }
      whole.append(part);
    }
    return line;
  });
  root.append(...drawn);
  box.append(root);

  const picked = () => {
    const s = getSelection();
    if (!s.rangeCount || s.isCollapsed) return [];
    const r = s.getRangeAt(0);
    return drawn.filter((l) => r.intersectsNode(l)).map((l) => {
      const own = document.createRange();
      own.selectNodeContents(l);
      if (l.contains(r.startContainer)) own.setStart(r.startContainer, r.startOffset);
      if (l.contains(r.endContainer)) own.setEnd(r.endContainer, r.endOffset);
      return own.toString();
    });
  };
  const text = () => taken(picked());

  // what fits one number, link or date: what it is, whole, and then what may
  // be done with it. Nothing is opened before that is seen
  const offer = (part, at) => {
    const { kind, value, or } = part.fit, [what, pic] = OFFERS[kind];
    const ways = kind === "date" && or ? [value, or] : [value];
    // a date that can be read two ways is said both ways
    const items = [{ heading: kind !== "date" ? value : or ? part.textContent.trim() : dayOf(value) },
      ...(acts.open ? ways.map((v) => ({ label: ways.length > 1 ? dayOf(v) : what, icon: pic, onpick: () => acts.open(kind, v, part.parentElement.textContent) })) : []),
      { label: "Copy", icon: "copy", onpick: () => copyText(kind === "date" ? part.textContent.trim() : value) }];
    menu(part, items, { label: what, at }).el.classList.add("rt-whole");
  };

  // the translation lies over the lines it is of, each in its place and no
  // longer than it; the picture under it is as it was
  let told = null;
  const translate = (them) => {
    told?.close();
    const over = them.map((line) => { const s = el("div", { className: "rt-said" }); s.style.cssText = line.style.cssText; return s; });
    const t = acts.words.lines(them.map((line) => lines[line.n].text), {
      draw: (out) => out.forEach((text, i) => {
        if (!text || over[i].textContent === text) return;
        const { high, long } = them[i], pad = high * 0.12;
        over[i].textContent = text;
        over[i].style.fontSize = `${Math.min(high * LETTERS, (long - pad * 2) / (measured(text, font) || 1)) * 100}cqh`;
        over[i].style.padding = `0 ${pad * 100}cqh`;
        over[i].style.boxSizing = "border-box";
        if (!over[i].isConnected) root.append(over[i]);
      }),
      onclose: () => { for (const s of over) s.remove(); told = null; foot.remove(); },
    });
    const foot = el("div", { className: "rt-tells" }, t.bar);
    (acts.host ?? box.parentElement).append(foot);
    told = t;
  };

  let bar = null;
  const noBar = () => { const b = bar; bar = null; b?.(false); };
  const showBar = () => {
    noBar();
    const t = text();
    if (!t) return;
    const does = (label, name, f) => el("c-button", { label, icon: name, size: "small", variant: "quiet", onclick: () => f(t) });
    const s = getSelection().getRangeAt(0);
    const fit = [...root.querySelectorAll(".rt-fit")].filter((x) => s.intersectsNode(x));
    const row = el("div", { className: "rt-bar", role: "toolbar", ariaLabel: "Text" },
      does("Copy", "copy", (x) => { copyText(x); noBar(); }),
      acts.search ? does("Search", "search", (x) => { noBar(); acts.search(x.replace(/\s+/g, " ").slice(0, 200)); }) : null,
      acts.words?.can ? does("Translate", "translate", () => { const them = drawn.filter((l) => s.intersectsNode(l)); api.none(); translate(them); }) : null,
      fit.length === 1 && acts.open ? does(OFFERS[fit[0].fit.kind][0], OFFERS[fit[0].fit.kind][1], () => { noBar(); offer(fit[0]); }) : null);
    // a press in it leaves what is taken taken
    row.addEventListener("pointerdown", (e) => e.preventDefault());
    row.addEventListener("mousedown", (e) => e.preventDefault());
    const rects = [...s.getClientRects()], last = rects.at(-1) ?? s.getBoundingClientRect();
    const at = { getBoundingClientRect: () => last };
    bar = layer(row, { at, anchor: box, side: "bottom", gap: 10, onclose: () => { bar = null; } });
  };

  // the mouse over words takes them, and moves the picture everywhere else. A
  // finger moves the picture, and takes words once it rests on one
  let down = null;
  const press = (e) => {
    noBar();
    down = e.pointerType === "touch" ? null : [e.clientX, e.clientY];
    if (e.pointerType !== "touch") { e.stopPropagation(); if (e.button === 0 && !e.shiftKey) root.classList.remove("on"); }
  };
  const up = () => { if (!down) return; down = null; setTimeout(() => { if (root.isConnected) showBar(); }); };
  let rests = 0;
  const changed = () => {
    if (down || !root.isConnected) return;
    clearTimeout(rests);
    if (!picked().length) { root.classList.remove("on"); noBar(); return; }
    rests = setTimeout(() => { if (!bar && root.isConnected) showBar(); }, 350);
  };
  const click = (e) => {
    const part = e.target.closest(".rt-fit");
    if (part && getSelection().isCollapsed) { e.stopPropagation(); offer(part, e.detail ? { x: e.clientX, y: e.clientY } : null); }
  };
  const copied = (e) => { const t = text(); if (!t) return; e.preventDefault(); e.clipboardData.setData("text/plain", t); };
  const stop = (e) => e.stopPropagation();
  root.addEventListener("pointerdown", press);
  root.addEventListener("dblclick", stop);
  root.addEventListener("click", click);
  document.addEventListener("pointerup", up);
  document.addEventListener("selectionchange", changed);
  document.addEventListener("copy", copied);

  const api = {
    root,
    /** Every line taken, and shown where it is */
    all() {
      if (!drawn.length) return;
      root.classList.add("on");
      const r = document.createRange();
      r.setStartBefore(drawn[0]);
      r.setEndAfter(drawn.at(-1));
      const s = getSelection();
      s.removeAllRanges();
      s.addRange(r);
      showBar();
    },
    none() { root.classList.remove("on"); noBar(); if (picked().length) getSelection().removeAllRanges(); },
    get on() { return root.classList.contains("on"); },
    leave() {
      clearTimeout(rests);
      noBar();
      told?.close();
      document.removeEventListener("pointerup", up);
      document.removeEventListener("selectionchange", changed);
      document.removeEventListener("copy", copied);
      root.remove();
    },
  };
  return api;
}
