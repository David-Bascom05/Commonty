// Cropping a PDF's pages: the person draws a frame around what is to show, on
// one page or as far from the edges on every page, or has the white edges found.
// What lies outside is hidden and not taken out, and they are told so.
//
//   pdfCrop(root, pages, { ask, sizes, at, onSaved, onDone })
//     ->  { load(box, page, size), unload(page), open(), holds(), leave(then), close() }
//
// - ask, load, unload: as in marks.js
// - sizes(): the pages' sizes, each with `cut` where there is more of it than shows
// - at(): the page being read
// - onSaved(session, sizes): the PDF saved, with its pages as they are now
// - onDone(says): the person goes back to reading; says: what was done, if anything
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";

const LEAST = 18;          // the sides of what is left of a page, in points, as `crop.rs` has it
const REACH = 14;          // how near a corner a pointer takes hold of it, in the window's pixels
const HOW = "Drag a frame around what is to show, or drag its corners.";
const CORNERS = ["Left top", "Right top", "Left bottom", "Right bottom"];
const round = (v) => Math.round(v * 100) / 100;

export function pdfCrop(root, pages, { ask, sizes, at: reading, onSaved, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, over }
  // what is to show of the pages: page -> its box, or null for all there is of it. A value; undo is the one before
  let now = new Map();
  let before = [];
  let last = null;           // the page cropped last, for the others to follow
  let cropping = false;
  let saving = false;
  let looking = null;        // the white edges are being looked for: how far, for the person
  let asked = null;          // the look for them that is still wanted
  let closed = false;

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", () => leave());
  const saves = button("Save", save, "primary");
  const wholes = button("Show whole pages", () => change(new Map(sizes().flatMap((s, i) => s.cut ? [[i, null]] : []))));
  const whites = button("White edges", edges);
  const which = el("c-select", { label: "Crop", bare: true, size: "small", options: [{ value: "one", label: "This page" }, { value: "all", label: "Every page" }], value: "one" });
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Crop" }), said, which,
      el("span", { className: "pdfv-acts" }, whites, wholes, undoes, leaves, saves)), wrong);

  const holds = () => now.size > 0;
  const frame = (page) => now.get(page) ?? [0, 0, sizes()[page].w, sizes()[page].h];

  function draw(page) {
    const p = near.get(page);
    if (!p) return;
    const { w, h } = p.size, [l, t, r, b] = p.over ?? frame(page);
    const at = (v, of) => `${v / of * 100}%`;
    Object.assign(p.frame.style, { left: at(l, w), top: at(t, h), width: at(r - l, w), height: at(b - t, h) });
    p.layer.classList.toggle("pdfv-whole", now.get(page) === null && !p.over);
    p.note.textContent = now.get(page) === null && !p.over ? "All of this page shows once you save" : "";
  }

  function show() {
    near.forEach((_, page) => draw(page));
    undoes.disabled = saving || Boolean(looking) || !before.length;
    saves.disabled = saving || Boolean(looking) || !holds();
    leaves.disabled = saving;
    whites.disabled = which.disabled = saving || Boolean(looking);
    wholes.hidden = !sizes().some((s, i) => s.cut && now.get(i) !== null);
    wholes.disabled = saving || Boolean(looking);
    const label = holds() || looking ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    said.textContent = saving ? "Saving…" : looking ?? (holds() ? `${now.size} page${now.size === 1 ? "" : "s"} changed` : HOW);
    pages.inert = saving || Boolean(looking);
  }

  function change(next) {
    before.push(now);
    now = next;
    wrong.replaceChildren();
    show();
  }
  function undo() {
    if (saving || looking || !before.length) return;
    now = before.pop();
    which.value = "one";
    show();
  }

  const whole = ([l, t, r, b], { w, h }) => l <= 0 && t <= 0 && r >= w && b >= h;
  // every page cropped as far from its edges as `page` is by `box`; one too small for that stays as it is
  function follow(page, box) {
    const { w, h } = sizes()[page], [l, t, r, b] = [box[0], box[1], w - box[2], h - box[3]];
    const all = sizes().map((s, i) => [i, [l, t, round(s.w - r), round(s.h - b)]]);
    return new Map(all.filter(([i, [x, y, to, low]]) => to - x >= LEAST && low - y >= LEAST && !whole([x, y, to, low], sizes()[i])));
  }

  // without the white around what is seen, on the page being read or on every page. Pages of one size stay of one size:
  // each is cropped as the others are, so that nothing seen on any of them goes
  async function edges() {
    if (saving || looking) return;
    const all = which.value === "all", mine = {}, count = sizes().length;
    looking = "Looking for the white edges…";
    asked = mine;
    wrong.replaceChildren();
    show();
    const found = new Map();
    try {
      for (let from = all ? 0 : reading(); from !== null && asked === mine;) {
        const got = await ask({ do: "edges", from, one: !all });
        got.pages.forEach(([page, box]) => found.set(page, box));
        from = got.next;
        if (from !== null && asked === mine) { looking = `Looking for the white edges… page ${from} of ${count}`; said.textContent = looking; }
      }
    } catch (e) { if (asked === mine) wrong.replaceChildren(el("c-notice", { failure: e })); }
    if (asked !== mine) return;
    looking = asked = null;
    if (wrong.firstChild) { show(); return; }
    const parts = new Map(), next = new Map(now), size = (page) => `${Math.round(sizes()[page].w)} ${Math.round(sizes()[page].h)}`;
    found.forEach((box, page) => {
      const was = parts.get(size(page));
      if (box) parts.set(size(page), was ? [Math.min(was[0], box[0]), Math.min(was[1], box[1]), Math.max(was[2], box[2]), Math.max(was[3], box[3])] : box);
    });
    let some = false;
    found.forEach((_, page) => {
      const part = parts.get(size(page)), { w, h } = sizes()[page];
      if (!part) return;
      const box = [part[0], part[1], Math.min(part[2], w), Math.min(part[3], h)].map(round);
      // less than a point is no edge
      if (whole([box[0] - 1, box[1] - 1, box[2] + 1, box[3] + 1], sizes()[page])) return;
      next.set(page, box);
      some = true;
    });
    if (some) { last = null; change(next); return; }
    wrong.replaceChildren(el("c-notice", { text: all ? "No page has white edges to take off." : `Page ${reading() + 1} has no white edges to take off.` }));
    show();
  }
  function put(page, box) {
    last = page;
    if (which.value === "all") { change(follow(page, box)); return; }
    const next = new Map(now);
    if (whole(box, sizes()[page])) next.delete(page); else next.set(page, box);
    change(next);
  }
  which.addEventListener("change", () => {
    const box = now.get(last);
    if (which.value === "all" && box) change(follow(last, box)); else show();
  });

  // `box` with a corner at a place, and no smaller than a page may be
  function pulled([l, t, r, b], corner, [x, y], { w, h }) {
    const wide = Math.min(LEAST, w), high = Math.min(LEAST, h);
    return [corner & 1 ? l : Math.max(0, Math.min(x, r - wide)), corner & 2 ? t : Math.max(0, Math.min(y, b - high)),
      corner & 1 ? Math.min(w, Math.max(x, l + wide)) : r, corner & 2 ? Math.min(h, Math.max(y, t + high)) : b].map(round);
  }

  function hand(page, p) {
    const { layer, size } = p, { w, h } = size;
    const at = (e) => {
      const r = layer.getBoundingClientRect();
      return [(e.clientX - r.left) / r.width * w, (e.clientY - r.top) / r.height * h];
    };
    let down = null;
    const end = () => { down = null; p.over = null; };
    // a second finger: the two scroll, and what the first began was not meant
    layer.addEventListener("pointerdown", (e) => {
      if (e.isPrimary || !down) return;
      down = { scrolls: true, x: down.lastX, y: down.lastY };
      p.over = null;
      draw(page);
    });
    layer.addEventListener("pointerdown", (e) => {
      if (saving || looking || !e.isPrimary || e.button !== 0) return;
      const from = at(e), box = frame(page), reach = REACH * w / layer.clientWidth;
      const corner = [0, 1, 2, 3].findLast((c) => Math.hypot(box[c & 1 ? 2 : 0] - from[0], box[c & 2 ? 3 : 1] - from[1]) <= reach);
      const cropped = !whole(box, size) && from[0] > box[0] && from[0] < box[2] && from[1] > box[1] && from[1] < box[3];
      down = { from, box, corner, moves: cropped, x: e.clientX, y: e.clientY, lastX: e.clientX, lastY: e.clientY };
      layer.setPointerCapture(e.pointerId);
    });
    layer.addEventListener("pointermove", (e) => {
      if (!down || !e.isPrimary) return;
      if (down.scrolls) {
        pages.scrollBy({ left: down.x - e.clientX, top: down.y - e.clientY, behavior: "instant" });
        [down.x, down.y] = [e.clientX, e.clientY];
        return;
      }
      [down.lastX, down.lastY] = [e.clientX, e.clientY];
      if (!p.over && Math.hypot(e.clientX - down.x, e.clientY - down.y) <= 4) return;
      const { from: [ax, ay], box, corner, moves } = down, [x, y] = at(e);
      if (corner !== undefined) p.over = pulled(box, corner, [x, y], size);
      else if (moves) {
        const dx = Math.max(-box[0], Math.min(x - ax, w - box[2])), dy = Math.max(-box[1], Math.min(y - ay, h - box[3]));
        p.over = [box[0] + dx, box[1] + dy, box[2] + dx, box[3] + dy].map(round);
      } else p.over = [Math.max(0, Math.min(ax, x)), Math.max(0, Math.min(ay, y)), Math.min(w, Math.max(ax, x)), Math.min(h, Math.max(ay, y))].map(round);
      draw(page);
    });
    layer.addEventListener("pointerup", (e) => {
      if (!down || !e.isPrimary) return;
      const { over } = p;
      end();
      if (over && over[2] - over[0] >= Math.min(LEAST, w) && over[3] - over[1] >= Math.min(LEAST, h)) put(page, over); else draw(page);
    });
    layer.addEventListener("pointercancel", () => { end(); draw(page); });
    p.corners.forEach((c, i) => c.addEventListener("keydown", (e) => {
      const by = { ArrowRight: [1, 0], ArrowLeft: [-1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      if (!by || saving || looking) return;
      e.preventDefault();
      e.stopPropagation();
      const step = e.shiftKey ? 1 : 10, box = frame(page);
      put(page, pulled(box, i, [box[i & 1 ? 2 : 0] + by[0] * step, box[i & 2 ? 3 : 1] + by[1] * step], size));
    }));
  }

  const keys = (e) => {
    if (!cropping || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
  };
  root.addEventListener("keydown", keys);

  function load(box, page, size) {
    if (!cropping || near.has(page)) return;
    const corners = CORNERS.map((name) => el("b", { className: "pdfv-end", role: "button", tabIndex: 0, ariaLabel: `${name} corner of what shows of page ${page + 1}. Arrow keys move it, with Shift a little.` }));
    const note = el("span", { className: "pdfv-shows" }), inner = el("i", { className: "pdfv-frame" }, corners);
    const layer = el("div", { className: "pdfv-crop", role: "group", ariaLabel: `Page ${page + 1}` }, inner, note);
    const p = { layer, size, frame: inner, corners, note, over: null };
    near.set(page, p);
    box.append(layer);
    hand(page, p);
    draw(page);
  }

  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
  }

  function open() {
    cropping = true;
    wrong.replaceChildren();
    pages.parentElement.before(bars);
    show();
  }

  function stop(says = null) {
    cropping = saving = false;
    looking = asked = null;
    now = new Map();
    before = [];
    last = null;
    [...near.keys()].forEach(unload);
    bars.remove();
    pages.inert = false;
    onDone(says);
  }

  // `then`: what the person goes on to
  function leave(then) {
    if (saving) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The pages stay as they were when you last saved.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  async function save() {
    if (saving || !holds()) return;
    saving = true;
    wrong.replaceChildren();
    show();
    const cuts = [...now.values()].some((to) => to);
    try {
      const { session, pages: all, beside } = await ask({ do: "save", crop: [...now] });
      if (closed) return;
      stop(`Saved.${cuts ? " What lies outside is hidden, and still in the file. To take something out for good, use Redact." : ""}${beside ? " Another device changed this file too. Both versions are kept in Files." : ""}`);
      onSaved(session, all);
    } catch (e) {
      if (closed) return;
      saving = false;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
      show();
    }
  }

  return { load, unload, open, holds, leave, close() { closed = true; asked = null; root.removeEventListener("keydown", keys); bars.remove(); } };
}
