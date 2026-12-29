// Filling in a PDF's form: over each place of the form a field of the kit's.
// What the file has shows in the page's own picture; a field covers it only
// while it is typed in, or not saved. Nothing is written before Save.
//
//   pdfForm(root, pages, { ask, onSaved, onDone })
//     ->  { load(box, page, size), unload(page), open(), holds(), leave(then), close() }
//
// - ask, load, unload, onDone: as in marks.js
// - onSaved(session, drawn): the PDF saved is another session; drawn(page) is
//   to be called when a page's new picture is there
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { confirmPopup, popup } from "../../kit/popup.js";

const OTHER = "\u0000other";   // in a list one may add to: words of the person's own

export function pdfForm(root, pages, { ask, onSaved, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, at: [[field, control, its place]] }
  let form = [];             // the places, page by page
  // of -> what is to be put there. A value; undo is the one before
  let now = new Map();
  let before = [];
  let worked = new Map();    // of -> what a total comes to with that filled in, where it says something else
  let sum = 0;               // the latest time the totals were asked for
  let typing = null;         // the field whose typing is one step
  let last = null;           // the place the person was at
  let filling = false;
  let saving = false;
  let lost = false;          // saved, and not read again: the fields' numbers may be others' now
  let closed = false;

  // how large a point of the PDF is on the screen, for the letters
  const wide = watchSizes(() => near.forEach((p) => p.layer.style.setProperty("--pt", `${p.layer.clientWidth / p.size.w}px`)));

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const nexts = button("Next", next);
  const leaves = button("Done", () => leave());
  const saves = button("Save", save, "primary");
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const sums = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Fill in" }), said,
      el("span", { className: "pdfv-acts" }, undoes, nexts, leaves, saves)), sums, wrong);

  const holds = () => now.size > 0;
  const value = (f) => (f.total ? worked : now).get(f.of) ?? f.value;
  const all = () => form.flatMap((list, page) => list.filter((f) => !f.locked || f.total).map((f) => ({ f, page })));
  // what is to be answered, each once: a lone tick box may be left as it is
  const asked = () => {
    const met = new Set();
    return all().filter(({ f }) => !f.total && (f.kind !== "tick" || f.one) && !met.has(f.of) && met.add(f.of));
  };

  function show() {
    undoes.disabled = saving || lost || !before.length;
    saves.disabled = saving || !holds();
    leaves.disabled = saving;
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    const list = asked(), left = list.filter(({ f }) => !value(f)).length;
    nexts.disabled = saving || lost || !left;
    said.textContent = saving ? "Saving…" : list.length ? `${list.length - left} of ${list.length} filled in` : "";
    near.forEach((p) => p.at.forEach(([f, c, place]) => {
      const v = value(f);
      if (f.kind === "tick") { if (c.checked !== (v === f.state)) c.checked = v === f.state; }
      else if (c.value !== v) { if (f.kind === "choice") choices(c, f, v); else c.value = v; }
      // one the file has without how it looks is not in the picture
      place.classList.toggle("pdfv-new", now.has(f.of) || worked.has(f.of) || !f.drawn);
    }));
    pages.inert = saving || lost;
  }

  // the totals as they are with what is filled in: the shell works them out, as it does at the save
  async function total() {
    const mine = ++sum;
    if (!form.some((list) => list.some((f) => f.total))) return;
    try {
      const all = now.size ? await ask({ do: "totals", fields: [...now] }) : [];
      if (closed || mine !== sum || saving) return;
      worked = new Map(all);
      show();
    } catch { /* the save works them out again, and says what is wrong */ }
  }

  // the options of a list, with an empty one and any words of the person's own
  function choices(c, f, v) {
    const own = v && !f.options.some(([o]) => o === v) ? [{ value: v, label: v }] : [];
    c.update({ value: v, options: [{ value: "", label: "" }, ...f.options.map(([value, label]) => ({ value, label })), ...own, ...(f.typed ? [{ value: OTHER, label: "Other…" }] : [])] });
  }

  function set(f, v, step = null) {
    if (saving || v === value(f)) return;
    // letter after letter in one field is one step
    if (!step || typing !== step) before.push(now);
    typing = step;
    now = new Map(now);
    const saved = form.flat().find((g) => g.of === f.of).value;
    if (v === saved) now.delete(f.of); else now.set(f.of, v);
    wrong.replaceChildren();
    show();
    total();
  }

  function other(f, c) {
    const field = el("c-field", { label: f.name || "Other", value: value(f), maxlength: 1000 });
    const p = popup({ title: "Other", className: "small", body: field, foot: [button("Cancel", () => p.close()), button("Use", () => { p.close(); set(f, field.value.trim()); }, "primary")] });
    field.focus();
    choices(c, f, value(f));
  }

  function control(f) {
    const label = `${f.name || "Field"}${f.required ? ", required" : ""}`;
    if (f.total) return el("c-field", { bare: true, label: `${label}, worked out by the form`, readonly: true, value: value(f) });
    if (f.kind === "tick") {
      return el("c-check", { bare: true, label: f.one ? `${label}: ${f.state}` : label, ...(f.one ? { group: f.group, value: f.state } : {}),
        onchange: (e) => set(f, e.target.checked ? f.state : "") });
    }
    if (f.kind === "choice") {
      const c = el("c-select", { bare: true, label, onchange: () => { if (c.value === OTHER) other(f, c); else set(f, c.value); } });
      choices(c, f, value(f));
      return c;
    }
    const c = el("c-field", { bare: true, label, lines: f.lines ? 1 : 0, maxlength: f.most ?? 20000, value: value(f), oninput: () => set(f, c.value, c), onfocusout: () => { typing = null; } });
    return c;
  }

  function fields(page) {
    const p = near.get(page);
    if (!p) return;
    const { w, h } = p.size;
    p.at = (form[page] ?? []).filter((f) => !f.locked || f.total).map((f) => {
      const [l, t, r, b] = f.box;
      // as large as the letters in the file are; none: as fits
      const size = f.size || (f.lines ? 12 : Math.max(4, Math.min(24, (b - t) / 1.35)));
      const c = control(f);
      const right = (l + r) / 2 > w / 2;
      // in the font and the colour the file says; black is the window's own ink
      const own = `${f.face.startsWith("serif") ? ";--face:Times New Roman,Tinos,serif" : ""}${f.face.endsWith("bold") ? ";--heavy:700" : ""}${f.color === "#000000" ? "" : `;--own:${f.color}`}`;
      c.addEventListener("focusin", () => { last = f; });
      return [f, c, el("div", { className: `pdfv-place${f.kind === "tick" ? " pdfv-tick" : f.kind === "text" ? " pdfv-typed" : ""}`, style: `${right ? `right:${(w - r) / w * 100}%` : `left:${l / w * 100}%`};top:${t / h * 100}%;width:${(r - l) / w * 100}%;height:${(b - t) / h * 100}%;--size:${size};--align:${["left", "center", "right"][f.align]}${own}` }, c)];
    });
    p.layer.replaceChildren(...p.at.map(([, , place]) => place));
  }

  // on to what is not answered yet, after where the person is
  async function next() {
    const list = asked(), at = list.findIndex(({ f }) => f.of === last?.of);
    const to = [...list.slice(at + 1), ...list.slice(0, at + 1)].find(({ f }) => !value(f));
    if (!to) return;
    pages.children[to.page]?.scrollIntoView({ block: "nearest", behavior: "instant" });
    // its page may only now come near
    for (let i = 0; i < 20 && !near.get(to.page)?.at.length; i++) await new Promise((r) => setTimeout(r, 25));
    const c = near.get(to.page)?.at.find(([f]) => f === to.f)?.[1];
    c?.scrollIntoView({ block: "center", behavior: "instant" });
    c?.focus();
  }

  function undo() {
    if (saving || !before.length) return;
    now = before.pop();
    typing = null;
    wrong.replaceChildren();
    show();
    total();
  }

  const keys = (e) => {
    if (!filling || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
  };
  root.addEventListener("keydown", keys);

  function load(box, page, size) {
    if (!filling || near.has(page)) return;
    const layer = el("div", { className: "pdfv-fill", role: "group", ariaLabel: `Form on page ${page + 1}` });
    near.set(page, { layer, size, at: [] });
    box.append(layer);
    fields(page);
    wide.observe(layer);
    show();
  }

  function unload(page) {
    const p = near.get(page);
    if (!p) return;
    wide.unobserve(p.layer);
    p.layer.remove();
    near.delete(page);
  }

  async function read() {
    const r = await ask({ do: "fields" });
    // a file written anew has other numbers for the same fields
    if (form.length) form.forEach((list, page) => list.forEach((f, i) => Object.assign(f, r.pages[page][i])));
    else form = r.pages.map((list) => list.map((f) => ({ ...f, group: `pdfv-${f.of}` })));
    return r;
  }

  // the form is there to be filled in; false: this PDF has none
  async function open() {
    form = [];
    lost = false;
    const r = await read();
    if (closed || !all().length) return false;
    filling = true;
    wrong.replaceChildren();
    sums.replaceChildren(...(r.sums ? [el("c-notice", { text: "This form works some of its boxes out in a way Commonty does not know. Fill those in yourself." })] : []));
    pages.parentElement.before(bars);
    pages.classList.add("pdfv-fills");
    show();
    return true;
  }

  function stop() {
    filling = false;
    now = new Map();
    worked = new Map();
    sum++;
    before = [];
    last = null;
    [...near.keys()].forEach(unload);
    bars.remove();
    pages.classList.remove("pdfv-fills");
    pages.inert = false;
    onDone();
  }

  // `then`: what the person goes on to
  function leave(then) {
    if (saving) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The form stays as it was when you last saved.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  async function save() {
    if (saving || !holds()) return;
    saving = true;
    wrong.replaceChildren();
    show();
    let word = "";
    try {
      const { session, beside } = await ask({ do: "save", fields: [...now] });
      if (closed) return;
      // what was typed stays over a page until its new picture is there
      const typed = [...near].map(([page, p]) => [page, p.at.filter(([f]) => now.has(f.of) || worked.has(f.of)).map(([, , place]) => place)]);
      const drawn = new Set(typed.map(([page]) => page));
      form.flat().forEach((f) => { f.value = value(f); });
      now = new Map();
      worked = new Map();
      sum++;
      before = [];
      onSaved(session, (page) => {
        if (!drawn.delete(page) || closed) return;
        typed.find(([p]) => p === page)[1].forEach((place) => place.classList.remove("pdfv-kept"));
      });
      typed.forEach(([, list]) => list.forEach((place) => place.classList.add("pdfv-kept")));
      word = "Saved";
      if (beside) wrong.append(el("c-notice", { text: "Another device changed this file too. Both versions are kept in Files." }));
      await read().catch((e) => {
        lost = true;
        wrong.append(el("c-notice", { failure: `Your answers are saved, but the form could not be read again. To go on, choose Done and then Fill in. ${String(e)}` }));
      });
      if (closed) return;
    } catch (e) {
      if (closed) return;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
    saving = false;
    show();
    if (word) said.textContent = word;
  }

  return { load, unload, open, holds, leave, close() { closed = true; wide.disconnect(); root.removeEventListener("keydown", keys); bars.remove(); } };
}
