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
const HOW = matchMedia("(pointer: coarse)").matches ? "Hold and drag to move, tap to pick." : "Drag to move, click to pick.";

const count = (n, one = "page") => `${n} ${one}${n === 1 ? "" : "s"}`;

export function arrangePages(host, { ask, sizes, picture, onSaved, onDone }) {
  // the pages as they are to be, [{ page, turn }], and each state before
  let now = sizes.map((_, page) => ({ page, turn: 0 }));
  let before = [];
  let picked = new Set();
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
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const grid = el("div", { className: "pdfv-grid", role: "group", ariaLabel: "Pages, in order" });
  const scroll = el("div", { className: "pdfv-sheet" }, grid);
  const root = el("section", { className: "pdfv-arrange", ariaLabel: "Pages" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Pages" }),
      el("span", { className: "pdfv-acts" }, undoes, leaves, saves)),
    el("div", { className: "pdfv-bar" }, said, el("span", { className: "pdfv-acts" }, turns, deletes)),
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
      onclick: () => { if (!picked.delete(page)) picked.add(page); show(); } },
    el("span", { className: "pdfv-paper" }), el("span", { className: "pdfv-number" }));
    near.observe(t);
    return t;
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
      there.forEach((t) => t.remove());
      grid.append(...now.map((p) => tiles.get(p.page)));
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

  root.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); return; }
    const t = e.target.closest?.("[data-key]");
    if (!t || (e.key !== "Delete" && e.key !== "Backspace")) return;
    e.preventDefault();
    if (!picked.size) { picked.add(Number(t.dataset.key)); show(); }
    remove();
  });

  arrange(grid, (keys) => {
    const by = new Map(now.map((p) => [String(p.page), p]));
    change(keys.map((k) => by.get(k)));
  });
  build();
  show();

  return { holds, leave, close() { closed = true; near.disconnect(); root.remove(); } };
}
