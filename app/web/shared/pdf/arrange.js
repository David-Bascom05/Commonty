// The viewer's Pages view: every page small, dragged into another order,
// turned, deleted, each step undone; its own Cancel and Save. Nothing is
// written before Save, and Save leaves the person here.
//
//   arrangePages(host, { ask, sizes, picture, onSaved, onDone })  ->  { holds(), leave(), close() }
//
// - ask(action): the viewer's way to the `pdf` command
// - sizes: the pages' sizes; picture(page, width): the address of a page's picture that wide
// - onSaved(session, sizes): the PDF saved is another session, its pages of these sizes
// - onDone: the person goes back to reading
"use strict";

import { el } from "../../kit/dom.js";
import { arrange } from "../../kit/arrange.js";
import { confirmPopup } from "../../kit/popup.js";

const WIDE = 150;      // a small page's picture, in the window's pixels

// a finger holds first, so that the pages still scroll under it
const HOW = matchMedia("(pointer: coarse)").matches ? "Hold and drag to move, tap to pick." : "Drag to move, click to pick, Shift for a row of them.";

const count = (n, one = "page") => `${n} ${one}${n === 1 ? "" : "s"}`;

export function arrangePages(host, { ask, sizes, picture, onSaved, onDone }) {
  // the pages as they are to be, [{ page, turn }], and each state before
  let now = sizes.map((_, page) => ({ page, turn: 0 }));
  let before = [];
  let picked = new Set();
  let last = null;           // the page picked last: Shift picks from it on
  let saving = false;
  let closed = false;
  let signed = null;         // whether the PDF is, once asked
  let tiles = new Map();     // page of the file -> its tile

  const holds = () => now.length !== sizes.length || now.some((p, i) => p.page !== i || p.turn);

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", leave);
  const saves = button("Save", save, "primary");
  const turns = button("Turn", turn);
  const deletes = button("Delete", remove);
  const parts = button("Save as new PDF", extract);
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const grid = el("div", { className: "pdfv-grid", role: "group", ariaLabel: "Pages, in order" });
  const scroll = el("div", { className: "pdfv-sheet" }, grid);
  const root = el("section", { className: "pdfv-arrange", ariaLabel: "Pages" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Pages" }),
      el("span", { className: "pdfv-acts" }, undoes, leaves, saves)),
    el("div", { className: "pdfv-bar" }, said, el("span", { className: "pdfv-acts" }, turns, deletes, parts)),
    wrong, scroll);
  host.append(root);

  // pictures for the tiles near the screen; far ones are let go
  const near = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const img = target.querySelector("img");
      if (isIntersecting && !img) {
        const page = Number(target.dataset.key);
        const { w, h } = sizes[page];
        const small = el("img", { alt: "", draggable: false, src: picture(page, WIDE * Math.min(1, w / h)) });
        small.addEventListener("error", () => target.classList.add("pdfv-bad"));
        target.firstChild.append(small);
      } else if (!isIntersecting) img?.remove();
    }
  }, { root: scroll, rootMargin: "100% 0px" });

  function tile(page) {
    const t = el("button", { type: "button", className: "pdfv-small", dataset: { key: String(page), name: `Page ${page + 1}` }, // a page to pick and drag: the kit has no such part
      onclick: (e) => pick(page, e.shiftKey) },
    el("span", { className: "pdfv-paper" }), el("span", { className: "pdfv-number" }));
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
      t.ariaPressed = String(picked.has(page));
      t.ariaLabel = `Page ${number}${page === i ? "" : `, was ${page + 1}`}${q ? `, turned ${q * 90} degrees` : ""}`;
    });
    const changed = holds();
    undoes.disabled = saving || !before.length;
    saves.disabled = saving || !changed;
    leaves.disabled = saving;
    const label = changed ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    turns.disabled = saving || !picked.size;
    // a PDF has at least one page
    deletes.disabled = saving || !picked.size || picked.size >= now.length;
    // all of them are the PDF itself
    parts.disabled = deletes.disabled;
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

  function turn() {
    change(now.map((p) => picked.has(p.page) ? { ...p, turn: (p.turn + 1) % 4 } : p));
  }

  async function remove() {
    if (saving || !picked.size || picked.size >= now.length) return;
    wrong.replaceChildren();
    try {
      signed ??= (await ask({ do: "delete" })).signed;
    } catch (e) {
      if (!closed) wrong.replaceChildren(el("c-notice", { tone: "warn", text: String(e) }));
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
      const { name, signed: was } = await ask({ do: "extract", pages: now.filter((p) => picked.has(p.page)) });
      if (closed) return;
      picked.clear();
      wrong.replaceChildren(el("c-notice", { tone: "ok", text: `Saved as “${name}”, beside this PDF.${was ? " The signature is only good in the original." : ""}` }));
    } catch (e) {
      if (closed) return;
      wrong.replaceChildren(el("c-notice", { tone: "warn", text: `Not saved. ${String(e)}` }));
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
      const { session, pages, beside } = await ask({ do: "save", pages: now });
      if (closed) return;
      onSaved(session, pages);
      sizes = pages;
      signed = null;
      now = sizes.map((_, page) => ({ page, turn: 0 }));
      before = [];
      picked = new Set();
      build();
      word = "Saved";
      if (beside) wrong.replaceChildren(el("c-notice", { text: "Another device changed this file too. Both versions are kept in Files." }));
    } catch (e) {
      if (closed) return;
      wrong.replaceChildren(el("c-notice", { tone: "warn", text: `Not saved. ${String(e)}` }));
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

  return { holds, leave, close() { closed = true; document.removeEventListener("keydown", keys); near.disconnect(); root.remove(); } };
}
