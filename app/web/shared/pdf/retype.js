// The page's own text changed, a line or a paragraph at a time. Each change is made in a
// draft of the PDF, whose pages are shown, so that the person sees the page as
// it will be; the file has it once they save.
//
//   pdfRetype(root, pages, { ask, onDraft, onSaved, onDone })
//     ->  { load(box, page, size), unload(page), open(), holds(), leave(then), close() }
//
// - ask, load, unload: as in marks.js
// - onDraft(session): the pages are drawn from this one now; null: from the PDF as it is saved
// - onSaved(session): the PDF is saved with its new text, and has this session
// - onDone(): the person goes back to reading
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";

const click = matchMedia("(pointer: coarse)").matches ? "Tap" : "Click";
const HOW = `${click} a line or a paragraph to change its words.`;

export function pdfRetype(root, pages, { ask, onDraft, onSaved, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, lines }
  // the lines changed, [{ page, line, text, was, now }], `now` its place in the draft. A value; undo is the one before
  let now = [];
  let before = [];
  let draft = null;          // the session the changed pages are drawn from
  let writing = false;
  let busy = "";
  let closed = false;
  let field = null;          // the popup with a line in it

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", () => leave());
  const saves = button("Save", save, "primary");
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Edit text" }), said,
      el("span", { className: "pdfv-acts" }, undoes, leaves, saves)), wrong);

  const holds = () => now.length > 0;
  const changed = (page, line) => now.find((c) => c.page === page && c.line === line);
  const place = ({ box: [l, t, r, b], turn }, { w, h }) => `left:${l / w * 100}%;top:${t / h * 100}%;width:${(r - l) / w * 100}%;height:${(b - t) / h * 100}%${turn ? `;rotate:${turn}deg` : ""}`;

  function draw(page) {
    const p = near.get(page);
    if (!p?.lines) return;
    const had = [...p.layer.children].indexOf(document.activeElement);
    p.layer.replaceChildren(...p.lines.map((l, i) => {
      const is = changed(page, i);
      // one of a page's lines is reached with Tab, the others from it with the arrows
      return el("button", { type: "button", className: `${is ? "pdfv-retyped" : ""} ${l.turn ? "pdfv-aslant" : ""}`.trim(), tabIndex: i === Math.max(had, 0) ? 0 : -1, ariaLabel: is ? is.text || "Text taken away" : l.text, // a place on the picture
        style: place(is?.now ?? l, p.size), onclick: () => write(page, i) });
    }));
    if (had >= 0) p.layer.children[had]?.focus({ preventScroll: true });
  }

  const bare = () => { const all = [...near.values()]; return all.length > 0 && all.every((p) => p.lines?.length === 0); };

  function show() {
    near.forEach((_, page) => draw(page));
    undoes.disabled = Boolean(busy) || !before.length;
    saves.disabled = Boolean(busy) || !holds();
    leaves.disabled = Boolean(busy);
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    said.textContent = busy || (holds() ? `${now.length} change${now.length === 1 ? "" : "s"}` : bare() ? "No text here can be changed. A scan is a picture of its words." : HOW);
    pages.inert = Boolean(busy);
  }

  const letGo = (id) => ask({ do: "close", session: id }).catch(() => {}); // a draft that is gone is what was asked for

  // where the lines changed are now, which are longer or shorter than they were
  async function placed(next, session) {
    const on = new Map();
    for (const page of new Set(next.map((c) => c.page))) on.set(page, (await ask({ do: "typed", page, session })).lines);
    return next.map((c) => {
      const [l, t] = c.was;
      return { ...c, now: on.get(c.page).find((x) => x.text === c.text && Math.abs(x.at[0] - l) < 2 && Math.abs(x.at[1] - t) < 2) };
    });
  }

  // the PDF as it is with `next`, drawn; the draft before is let go
  async function turn(next) {
    busy = "Changing…";
    show();
    try {
      const made = next.length ? (await ask({ do: "retype", lines: next.map((c) => [c.page, c.line, c.text]) })).session : null;
      const all = made ? await placed(next, made).catch(() => next) : next; // not known where: the boxes stay as they were
      if (closed) { if (made) letGo(made); return; }
      const old = draft;
      draft = made;
      now = all;
      onDraft(draft);
      if (old) letGo(old);
    } finally {
      busy = "";
      if (!closed) show();
    }
  }

  function write(page, line) {
    const own = near.get(page).lines[line].text, is = changed(page, line)?.text ?? own;
    const many = near.get(page).lines[line].lines > 1;
    const input = el("c-field", { label: "Text", lines: many ? 9 : 3, bare: true, maxlength: many ? 10000 : 2000, value: is });
    const done = async () => {
      // a line stays one, and a paragraph's lines are broken anew
      const text = input.value.replace(/\s*\n\s*/g, " ");
      if (text === is) { field?.close(); return; }
      const rest = now.filter((c) => c.page !== page || c.line !== line), last = now;
      try {
        await turn(text === own ? rest : [...rest, { page, line, text, was: near.get(page).lines[line].at }]);
      } catch (e) {
        input.error = String(e);
        return;
      }
      if (closed) return;
      before.push(last);
      show();
      field?.close();
      // the button it was opened from was drawn anew
      near.get(page)?.layer.children[line]?.focus({ preventScroll: true });
    };
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); if (!busy) done(); } });
    field = popup({ title: many ? "Change this paragraph" : "Change this line", className: many ? "" : "small", onclose: () => { field = null; }, body: el("div", {}, input),
      foot: [button("Cancel", () => field.close()), button("Change", () => { if (!busy) done(); }, "primary")] });
    input.focus();
  }

  const failed = (e, what) => { if (!closed) wrong.replaceChildren(el("c-notice", { failure: `${what} ${String(e)}` })); };

  async function undo() {
    if (busy || !before.length) return;
    wrong.replaceChildren();
    try {
      await turn(before.at(-1));
      before.pop();
      if (!closed) show();
    } catch (e) { failed(e, "Not undone."); }
  }

  const keys = (e) => {
    if (!writing || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
  };
  root.addEventListener("keydown", keys);

  function read(page) {
    const p = near.get(page);
    ask({ do: "typed", page }).then((r) => {
      if (closed || near.get(page) !== p) return;
      p.lines = r.lines;
      p.layer.ariaLabel = r.lines.length ? `Page ${page + 1}. Arrow keys go from one line or paragraph to the next. Enter changes one.` : `Page ${page + 1} has no text that can be changed`;
      draw(page);
      if (said.textContent === HOW) show();
    }).catch((e) => failed(e, `The text of page ${page + 1} cannot be changed.`));
  }

  function load(box, page, size) {
    if (!writing || near.has(page)) return;
    const layer = el("div", { className: "pdfv-lines", role: "group" });
    near.set(page, { layer, size, lines: null });
    box.append(layer);
    layer.addEventListener("keydown", (e) => {
      const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
      const at = [...layer.children].indexOf(e.target), to = layer.children[at + step];
      if (!step || at < 0) return;
      e.preventDefault();
      e.stopPropagation();
      if (!to) return;
      e.target.tabIndex = -1;
      to.tabIndex = 0;
      to.focus();
    });
    read(page);
  }

  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
  }

  function open() {
    writing = true;
    wrong.replaceChildren();
    pages.parentElement.before(bars);
    show();
  }

  function stop() {
    writing = false;
    if (draft) { const old = draft; draft = null; onDraft(null); letGo(old); }
    now = [];
    before = [];
    [...near.keys()].forEach(unload);
    bars.remove();
    pages.inert = false;
    onDone();
  }

  // `then`: what the person goes on to
  function leave(then) {
    if (busy) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The text stays as it was when you last saved.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  async function save() {
    if (busy || !holds()) return;
    busy = "Saving…";
    wrong.replaceChildren();
    show();
    let word = "";
    try {
      const { session, beside } = await ask({ do: "save", lines: now.map((c) => [c.page, c.line, c.text]) });
      if (closed) return;
      const old = draft;
      draft = null;
      now = [];
      before = [];
      onSaved(session);
      if (old) letGo(old);
      // the lines as the file has them now
      [...near.keys()].forEach(read);
      word = "Saved";
      if (beside) wrong.replaceChildren(el("c-notice", { text: "Another device changed this file too. Both versions are kept in Files." }));
    } catch (e) { failed(e, "Not saved."); }
    busy = "";
    if (closed) return;
    show();
    if (word) said.textContent = word;
  }

  return { load, unload, open, holds, leave, close() {
    closed = true;
    field?.close();
    if (draft) letGo(draft);
    root.removeEventListener("keydown", keys);
    bars.remove();
  } };
}
