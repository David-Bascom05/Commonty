// The contents list of a PDF, changed: lines named, moved, put under one
// another, taken out, and put in for the page being read. A line keeps the
// lines under it wherever it goes. Closed without Save or Cancel, what was
// changed is here again when it is opened next.
//
//   const list = pdfContents({ ask, count, at, onSaved, onLeft });
//   list.open(headings);   as { do: "contents" } gives them
//   list.holds(), list.close()
//
// - count(), at(): how many pages there are, and { page, down } being read
// - onSaved({ session, pages, beside }): the PDF is saved with the new list
// - onLeft(): the popup was closed with changes in it
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";

const MOST = 1000;         // lines changed here
const TITLE = 500;         // letters of one
const DEEPEST = 15;

export function pdfContents({ ask, count, at, onSaved, onLeft }) {
  let lines = null, changed = false, p = null;

  function open(headings) {
    if (headings.length > MOST) throw new Error("This contents list is too long to be changed here.");
    lines ??= headings.map((h, of) => ({ of, title: h.title, depth: h.depth, page: h.page ?? null, had: h.page ?? null }));
    // read when it is needed: the app starts without it
    const menus = import("../../kit/menu.js");
    const body = el("div", { className: "pdfv-lines", role: "list" });
    const wrong = el("div");
    const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
    const saves = button("Save", save, "primary");
    const none = el("p", { className: "c-popup-text", text: "No lines yet. Add one for the page you are reading." });
    let left = true;       // closed neither by Save nor by Cancel
    p = popup({ title: "Contents list", body: el("div", { className: "pdfv-ask" }, none, body, wrong),
      foot: [button("Add this page", add), button("Cancel", () => { left = false; p.close(); }), saves],
      onclose: () => { p = null; if (left && changed) onLeft(); else { lines = null; changed = false; } } });

    // a line and those under it: from `i` up to, without, what this gives
    const end = (i) => { let j = i + 1; while (j < lines.length && lines[j].depth > lines[i].depth) j += 1; return j; };
    // the line of the same depth before it, under the same one
    const before = (i) => { let j = i - 1; while (j >= 0 && lines[j].depth > lines[i].depth) j -= 1; return j >= 0 && lines[j].depth === lines[i].depth ? j : -1; };
    const deeper = (i, by) => { for (let j = i, z = end(i); j < z; j += 1) lines[j].depth += by; };
    function swap(a, b) {  // the block at `a`, and the one at `b` right after it
      const z = end(b), second = lines.splice(b, z - b);
      lines.splice(a, 0, ...second);
      return a + second.length;
    }
    function moved(line) { changed = true; show(line); }
    function row(line) {
      const title = el("c-field", { label: "Title", bare: true, value: line.title, maxlength: TITLE });
      title.addEventListener("input", () => { line.title = title.value; title.error = ""; changed = true; });
      title.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); save(); } });
      // one that goes nowhere, or to the web, has no page
      const page = el("c-field", { label: "Page", bare: true, inputmode: "numeric", value: line.typed ?? (line.page === null ? "" : String(line.page + 1)), disabled: line.page === null });
      page.addEventListener("input", () => { line.typed = page.value; page.error = ""; changed = true; });
      const more = el("c-iconbutton", { icon: "more", label: "Move or remove" });
      menus.then(({ menuButton }) => menuButton(more, () => {
        const i = lines.indexOf(line), up = before(i), next = end(i), last = next >= lines.length || lines[next].depth < line.depth;
        const deep = Math.max(...lines.slice(i, next).map((l) => l.depth));
        return [
          { label: "Move up", icon: "up", disabled: up < 0, onpick: () => { swap(up, i); moved(line); } },
          { label: "Move down", icon: "down", disabled: last, onpick: () => { swap(i, next); moved(line); } },
          { label: "Put under the line above", icon: "next", disabled: up < 0 || deep >= DEEPEST, onpick: () => { deeper(i, 1); moved(line); } },
          { label: "Move out", icon: "previous", disabled: !line.depth, onpick: () => { deeper(i, -1); moved(line); } },
          "-",
          { label: next - i > 1 ? "Remove, with the lines under it" : "Remove", icon: "trash", danger: true, onpick: () => { lines.splice(i, next - i); moved(lines[Math.min(i, lines.length - 1)]); } }];
      }, { label: "Move or remove", align: "end" })).catch(() => {}); // the viewer has read it already
      line.row = el("div", { className: "pdfv-heading", role: "listitem", style: `--deep: ${Math.min(line.depth, 6)}` }, title, page, more);
      Object.assign(line, { titled: title, paged: page });
      return line.row;
    }
    function show(line) {
      none.hidden = lines.length > 0;
      body.replaceChildren(...lines.map(row));
      if (line) { line.titled.focus(); line.row.scrollIntoView({ block: "nearest" }); }
    }
    // after the last line that stands on or before the page being read, as deep as that one
    function add() {
      if (lines.length >= MOST) return;
      const { page, down } = at();
      const i = lines.findLastIndex((l) => l.page !== null && l.page <= page);
      const line = { title: "", depth: i < 0 ? 0 : lines[i].depth, page, down, had: null };
      lines.splice(i < 0 ? 0 : end(i), 0, line);
      moved(line);
    }
    async function save() {
      if (saves.disabled) return;
      if (!changed) { left = false; p.close(); return; }
      const out = [];
      for (const l of lines) {
        const n = l.typed === undefined ? null : Number(l.typed.trim());
        if (n !== null && !(/^[0-9]{1,9}$/.test(l.typed.trim()) && n >= 1 && n <= count())) { l.paged.error = `1 to ${count()}`; l.paged.focus(); return; }
        const to = n === null ? l.page : n - 1;
        const stays = l.of !== undefined && to === l.had;
        if (!stays && !l.title.trim()) { l.titled.error = "Type a title."; l.titled.focus(); return; }
        out.push(stays ? { title: l.title, depth: l.depth, of: l.of } : { title: l.title, depth: l.depth, page: to, down: to === l.page ? l.down ?? 0 : 0 });
      }
      saves.disabled = true;
      wrong.replaceChildren();
      try {
        const saved = await ask({ do: "save", contents: out });
        left = false;
        p?.close();
        lines = null;
        changed = false;
        onSaved(saved);
      } catch (e) {
        saves.disabled = false;
        wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
      }
    }
    show();
    if (!lines.length) add();
  }
  return { open, holds: () => changed, close: () => { p?.close(); lines = null; changed = false; } };
}
