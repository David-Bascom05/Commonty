// The viewer's Pages view: every page small, dragged into another order,
// turned, deleted, each step undone; its own Cancel and Save. Nothing is
// written before Save, and Save leaves the person here.
//
//   arrangePages(host, { ask, sizes, start, picture, onSaved, onDone })  ->  { holds(), leave(), close() }
//
// - ask(action): the viewer's way to the `pdf` command
// - sizes: the pages' sizes; start: the page that was being read, shown first; picture(page, width, of): the address of the picture that wide of a page
//   this size; of: the session of another PDF it is from
// - onSaved(session, sizes): the PDF saved is another session, its pages of these sizes
// - onDone: the person goes back to reading
"use strict";

import { el } from "../../kit/dom.js";
import { arrange } from "../../kit/arrange.js";
import { confirmPopup } from "../../kit/popup.js";
import { choosePdf } from "./add.js";

const WIDE = 150;      // a small page's picture, in the window's pixels

// a finger holds first, so that the pages still scroll under it
const HOW = matchMedia("(pointer: coarse)").matches ? "Hold and drag to move, tap to pick." : "Drag to move, click to pick, Shift for a row of them.";

const count = (n, one = "page") => `${n} ${one}${n === 1 ? "" : "s"}`;

export function arrangePages(host, { ask, sizes, start = 0, picture, onSaved, onDone }) {
  // every page there is to place: the PDF's own, then those of PDFs added, copies and blank ones, each { of, page, w, h, from, copy, blank }
  let sheets = sizes.map((s, page) => ({ ...s, page }));
  // the pages as they are to be, [{ page, turn }] with `page` a place in `sheets`, and each state before
  let now = sizes.map((_, page) => ({ page, turn: 0 }));
  let before = [];
  let picked = new Set();
  let last = null;           // the page picked last: Shift picks from it on
  let saving = false;
  let looking = false;       // for blank pages
  let closed = false;
  let signed = null;         // whether the PDF is, once asked
  let tiles = new Map();     // place in `sheets` -> its tile

  const holds = () => now.length !== sizes.length || now.some((p, i) => p.page !== i || p.turn);

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", leave);
  const saves = button("Save", save, "primary");
  const every = button("Pick all", pickAll);
  const turns = [button("Turn left", () => turn(3)), button("Turn right", () => turn(1))];
  const deletes = button("Delete", remove);
  const adds = button("Add PDF or picture", () => choosePdf(ask, added));
  const twice = button("Duplicate", duplicate);
  const empties = button("Add blank page", addBlank);
  const finds = button("Pick blank pages", pickBlank);
  const parts = button("Save as new PDF", extract);
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const grid = el("div", { className: "pdfv-grid", role: "group", ariaLabel: "Pages, in order" });
  const scroll = el("div", { className: "pdfv-sheet" }, grid);
  const root = el("section", { className: "pdfv-arrange", ariaLabel: "Pages" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Pages" }),
      el("span", { className: "pdfv-acts" }, undoes, leaves, saves)),
    el("div", { className: "pdfv-bar" }, said, el("span", { className: "pdfv-acts" }, every, finds, ...turns, twice, deletes, empties, adds, parts)),
    wrong, scroll);
  host.append(root);

  // pictures for the tiles near the screen; far ones are let go
  const near = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const img = target.querySelector("img");
      if (sheets[Number(target.dataset.key)].blank) continue;
      if (isIntersecting && !img) {
        const { of, page, w, h } = sheets[Number(target.dataset.key)];
        const small = el("img", { alt: "", draggable: false, src: picture(page, WIDE * Math.min(1, w / h), { w, h, of }) });
        small.addEventListener("error", () => target.classList.add("pdfv-bad"));
        target.firstChild.append(small);
      } else if (!isIntersecting) img?.remove();
    }
  }, { root: scroll, rootMargin: "100% 0px" });

  // what a page is called wherever it stands now
  const named = (at) => { const { from, page, copy, blank } = sheets[at]; return blank ? "Blank page" : `${copy ? "Copy of page" : "Page"} ${page + 1}${from ? ` of ${from}` : ""}`; };
  // the pages as the shell is asked for them
  const asked = (list) => list.map(({ page: at, turn }) => {
    const { of, page, w, h, copy, blank } = sheets[at];
    return blank ? { blank: [w, h], turn } : { page, turn, ...(of ? { from: of } : copy ? { copy: true } : {}) };
  });

  // another PDF's pages after the last one picked, or at the end; they are picked, to be moved on
  function added({ name, session, pages, signed: was }) {
    if (closed) { ask({ do: "close", session }).catch(() => {}); return; } // it goes at a lock anyway
    const from = name.slice(name.lastIndexOf("/") + 1);
    put(pages.map((s, page) => ({ ...s, page, of: session, from })));
    if (was) breaks();
  }
  const breaks = () => wrong.replaceChildren(el("c-notice", { text: "This PDF is signed. Adding pages breaks its signature." }));

  function put(more, turned = []) {
    const first = sheets.length;
    sheets.push(...more);
    more.forEach((_, i) => tiles.set(first + i, tile(first + i)));
    const at = now.findLastIndex((p) => picked.has(p.page)) + 1 || now.length;
    const next = [...now];
    next.splice(at, 0, ...more.map((_, i) => ({ page: first + i, turn: turned[i] ?? 0 })));
    picked = new Set(more.map((_, i) => first + i));
    last = first;
    change(next);
    tiles.get(first).scrollIntoView({ block: "nearest" });
    tiles.get(first).focus({ preventScroll: true });
  }

  // of the PDF's own making: its signature, if it has one, does not hold with them
  async function own(more, turned) {
    put(more, turned);
    try { signed ??= (await ask({ do: "delete" })).signed; } catch { return; } // the save says what is wrong
    if (!closed && signed && holds()) breaks();
  }

  // the picked ones once more, after them
  function duplicate() {
    const list = now.filter((p) => picked.has(p.page));
    own(list.map((p) => ({ ...sheets[p.page], copy: true })), list.map((p) => p.turn));
  }

  // as large as the page before it, and lying as that lies
  function addBlank() {
    const before = now.findLast((p) => picked.has(p.page)) ?? now.at(-1);
    const { w, h } = sheets[before.page];
    own([{ ...(before.turn % 2 ? { w: h, h: w } : { w, h }), page: 0, blank: true }]);
  }

  // those of this PDF nothing is seen on, and the blank ones just added
  async function pickBlank() {
    looking = true;
    wrong.replaceChildren();
    show();
    try {
      const empty = new Set();
      for (let from = 0; from !== null && !closed;) {
        const got = await ask({ do: "blanks", from });
        got.pages.forEach((n) => empty.add(n));
        from = got.next;
      }
      if (closed) return;
      const is = ({ of, page, blank }) => blank || !of && empty.has(page);
      picked = new Set(now.map((p) => p.page).filter((at) => is(sheets[at])));
      const at = now.findIndex((p) => picked.has(p.page));
      if (at < 0) wrong.replaceChildren(el("c-notice", { text: "No blank page was found." }));
      else tiles.get(now[at].page).scrollIntoView({ block: "nearest" });
    } catch (e) { if (!closed) wrong.replaceChildren(el("c-notice", { failure: e })); }
    looking = false;
    if (!closed) show();
  }

  // the PDFs added are let go: saved, or not wanted
  function letGo() {
    new Set(sheets.map((s) => s.of).filter(Boolean)).forEach((session) => ask({ do: "close", session }).catch(() => {})); // they go at a lock anyway
  }

  function tile(page) {
    const t = el("button", { type: "button", className: "pdfv-small", dataset: { key: String(page), name: named(page) }, // a page to pick and drag: the kit has no such part
      onclick: (e) => pick(page, e.shiftKey) },
    el("span", { className: "pdfv-paper" }), el("span", { className: "pdfv-number" }));
    if (sheets[page].blank) {
      const { w, h } = sheets[page], paper = el("span", { className: "pdfv-blank" });
      paper.style.width = `${Math.min(1, w / h) * 100}%`;
      paper.style.aspectRatio = `${w} / ${h}`;
      t.firstChild.append(paper);
    }
    near.observe(t);
    return t;
  }

  // one more or one less; with Shift, all from the one picked last
  function pick(page, through) {
    const [a, b] = [last, page].map((k) => now.findIndex((p) => p.page === k));
    if (through && a >= 0) now.slice(Math.min(a, b), Math.max(a, b) + 1).forEach((p) => picked.add(p.page));
    else if (!picked.delete(page)) picked.add(page);
    last = page;
    show();
  }

  // the pages picked, together and in their order, with `at` of the others before them
  function together(at) {
    const others = now.filter((p) => !picked.has(p.page));
    others.splice(at, 0, ...now.filter((p) => picked.has(p.page)));
    return others;
  }

  function build() {
    near.disconnect();
    tiles.forEach((t) => t.remove());
    tiles = new Map(sizes.map((_, page) => [page, tile(page)]));
    grid.append(...tiles.values());
  }

  function show() {
    const there = [...grid.children].filter((c) => c.dataset.key);
    const keys = now.map((p) => String(p.page));
    if (there.length !== keys.length || there.some((t, i) => t.dataset.key !== keys[i])) {
      const on = document.activeElement;
      there.forEach((t) => t.remove());
      grid.append(...now.map((p) => tiles.get(p.page)));
      // a tile taken out of the page loses the focus
      if (on !== document.activeElement && grid.contains(on)) on.focus();
    }
    now.forEach(({ page, turn: q }, i) => {
      const t = tiles.get(page);
      const number = String(i + 1);
      if (t.lastChild.textContent !== number) t.lastChild.textContent = number;
      t.dataset.turn = String(q);
      // the short way round: from upright to the left is a quarter, not three
      const from = Number(t.dataset.deg ?? 0), deg = from + ((q * 90 - from) % 360 + 540) % 360 - 180;
      t.dataset.deg = String(deg);
      t.style.setProperty("--deg", `${deg}deg`);
      t.ariaPressed = String(picked.has(page));
      const { from: whose, page: n, copy, blank } = sheets[page];
      t.ariaLabel = `Page ${number}${blank ? ", blank" : copy ? `, copy of page ${n + 1}${whose ? ` of ${whose}` : ""}` : whose ? `, page ${n + 1} of ${whose}` : page === i ? "" : `, was ${page + 1}`}${q ? `, turned ${q * 90} degrees` : ""}`;
    });
    const changed = holds();
    undoes.disabled = saving || !before.length;
    saves.disabled = saving || !changed;
    leaves.disabled = saving;
    const label = changed ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    turns.forEach((b) => { b.disabled = saving || !picked.size; });
    every.disabled = saving;
    const picks = picked.size === now.length ? "Pick none" : "Pick all";
    if (every.label !== picks) every.label = picks;
    // a PDF has at least one page
    deletes.disabled = saving || !picked.size || picked.size >= now.length;
    // all of them are the PDF itself
    parts.disabled = deletes.disabled;
    twice.disabled = saving || !picked.size;
    adds.disabled = empties.disabled = saving;
    finds.disabled = saving || looking;
    grid.inert = saving;
    said.textContent = saving ? "Saving…" : picked.size ? `${count(picked.size)} picked` : `${count(now.length)}. ${HOW}`;
  }

  function change(next) {
    before.push(now);
    now = next;
    wrong.replaceChildren();
    show();
  }

  function undo() {
    if (saving || !before.length) return;
    now = before.pop();
    picked = new Set([...picked].filter((page) => now.some((p) => p.page === page)));
    show();
  }

  // all of them, and with all picked none
  function pickAll() {
    picked = new Set(picked.size === now.length ? [] : now.map((p) => p.page));
    show();
  }

  function turn(quarters) {
    change(now.map((p) => picked.has(p.page) ? { ...p, turn: (p.turn + quarters) % 4 } : p));
  }

  async function remove() {
    if (saving || !picked.size || picked.size >= now.length) return;
    wrong.replaceChildren();
    try {
      signed ??= (await ask({ do: "delete" })).signed;
    } catch (e) {
      if (!closed) wrong.replaceChildren(el("c-notice", { failure: e }));
      return;
    }
    // the person may have gone on meanwhile
    if (closed || saving || !picked.size || picked.size >= now.length || document.querySelector(".c-popup")) return;
    const at = now.findIndex((p) => picked.has(p.page));
    const what = picked.size === 1 ? `page ${at + 1}` : count(picked.size);
    confirmPopup({ title: `Delete ${what}?`, text: `${signed ? "This PDF is signed. Deleting a page breaks its signature. " : ""}You can undo this until you save.`, yes: "Delete",
      onyes: async () => {
        change(now.filter((p) => !picked.has(p.page)));
        picked.clear();
        show();
        tiles.get(now[Math.min(at, now.length - 1)].page).focus();
      } });
  }

  // the picked ones as a PDF of their own; this one stays as it is, saved or not
  async function extract() {
    if (saving || !picked.size || picked.size >= now.length) return;
    saving = true;
    wrong.replaceChildren();
    show();
    try {
      const { name, signed: was } = await ask({ do: "extract", pages: asked(now.filter((p) => picked.has(p.page))) });
      if (closed) return;
      picked.clear();
      wrong.replaceChildren(el("c-notice", { tone: "ok", text: `Saved as “${name}”, beside this PDF.${was ? " The signature is only good in the original." : ""}` }));
    } catch (e) {
      if (closed) return;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
    saving = false;
    show();
  }

  function leave() {
    if (saving) return;
    if (!holds()) { onDone(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The pages stay as they were when you last saved.", yes: "Discard", onyes: async () => onDone() });
  }

  async function save() {
    if (saving || !holds()) return;
    saving = true;
    wrong.replaceChildren();
    show();
    let word = "";
    try {
      const { session, pages, beside } = await ask({ do: "save", pages: asked(now) });
      if (closed) return;
      onSaved(session, pages);
      letGo();
      sizes = pages;
      sheets = sizes.map((s, page) => ({ ...s, page }));
      signed = null;
      now = sizes.map((_, page) => ({ page, turn: 0 }));
      before = [];
      picked = new Set();
      build();
      word = "Saved";
      if (beside) wrong.replaceChildren(el("c-notice", { text: "Another device changed this file too. Both versions are kept in Files." }));
    } catch (e) {
      if (closed) return;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
    saving = false;
    show();
    if (word) said.textContent = word;
  }

  // before the kit's own: it moves one tile
  root.addEventListener("keydown", (e) => {
    const step = e.altKey && { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key];
    const t = step && e.target.closest?.("[data-key]");
    if (!t || saving || picked.size < 2 || !picked.has(Number(t.dataset.key))) return;
    e.preventDefault();
    e.stopPropagation();
    const first = now.findIndex((p) => picked.has(p.page));
    const next = together(Math.min(Math.max(first + step, 0), now.length - picked.size));
    if (next.every((p, i) => p === now[i])) return;
    change(next);
    const from = next.findIndex((p) => picked.has(p.page)) + 1;
    said.textContent = `Now pages ${from} to ${from + picked.size - 1}`;
  }, true);

  // also where nothing has the focus, as after a drag
  const keys = (e) => {
    const k = e.key.toLowerCase();
    if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || (k !== "a" && k !== "z") || document.querySelector(".c-popup")) return;
    if (e.target !== document.body && !root.contains(e.target)) return;
    e.preventDefault();
    if (saving) return;
    if (k === "z") { undo(); return; }
    picked = new Set(now.map((p) => p.page));
    show();
  };
  document.addEventListener("keydown", keys);

  root.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && picked.size && !grid.classList.contains("arranging")) { e.preventDefault(); picked.clear(); show(); return; }
    const t = e.target.closest?.("[data-key]");
    if (!t || (e.key !== "Delete" && e.key !== "Backspace")) return;
    e.preventDefault();
    if (!picked.size) { picked.add(Number(t.dataset.key)); show(); }
    remove();
  });

  arrange(grid, (order, key) => {
    // one of several picked takes the others along
    if (picked.size > 1 && picked.has(Number(key))) {
      const next = together(order.slice(0, order.indexOf(key)).filter((k) => !picked.has(Number(k))).length);
      if (next.every((p, i) => p === now[i])) show(); else change(next);
      return;
    }
    const by = new Map(now.map((p) => [String(p.page), p]));
    change(order.map((k) => by.get(k)));
  });
  build();
  show();
  tiles.get(start)?.scrollIntoView({ block: "center", behavior: "instant" });

  return { holds, leave, close() { closed = true; letGo(); document.removeEventListener("keydown", keys); near.disconnect(); root.remove(); } };
}
