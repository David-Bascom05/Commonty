// Making a form: fields put on the pages for others to fill in, and totals that
// add others up. The person drags where one is to be and says what it asks.
// Fields the PDF has already are shown, and can be taken off or have their answers
// written in other letters.
//
//   pdfMake(root, pages, { ask, onSaved, onDone })
//     ->  { load(box, page, size), unload(page), open(), holds(), leave(then), close() }
//
// - ask, load, unload: as in marks.js; open: a promise, as the fields are read first
// - onSaved(session, form): the PDF saved; form: whether it has a form now
// - onDone(says): the person goes back to reading; says: what was done, if anything
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import "../../kit/select.js";

// what each kind is called, what its name asks for, and how large a click makes it, in points
const KINDS = {
  text: { label: "Text", asks: "Question", size: [160, 20] },
  lines: { label: "Several lines", asks: "Question", size: [220, 64] },
  tick: { label: "Tick box", asks: "What is ticked", size: [14, 14] },
  one: { label: "One of several", asks: "Question", size: [14, 14] },
  choice: { label: "List", asks: "Question", size: [160, 20] },
  total: { label: "Total", asks: "Name", size: [100, 20] },
};
// how the answers are written: the fonts every PDF reader has, the sizes in points (0: as large as fits) and the colours
const FACES = [{ value: "sans", label: "Plain" }, { value: "sans-bold", label: "Plain, bold" }, { value: "serif", label: "Book" }, { value: "serif-bold", label: "Book, bold" }];
const SIZES = [0, 8, 9, 10, 11, 12, 14, 18, 24].map((v) => ({ value: String(v), label: v ? String(v) : "As large as fits" }));
const INKS = [{ value: "#000000", label: "Black" }, { value: "#1d4ed8", label: "Blue" }, { value: "#c81e1e", label: "Red" }, { value: "#15803d", label: "Green" }];
const LEAST = 6;           // the sides of a field, in points, as `made.rs` has it
const MOVED = 4;           // the window's pixels a pointer goes before it draws or moves
const click = matchMedia("(pointer: coarse)").matches ? "tap" : "click";
const HOW = `Drag where the field is to be, or ${click} for one of the usual size.`;
const round = (v) => Math.round(v * 100) / 100;

export function pdfMake(root, pages, { ask, onSaved, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, over }
  let there = [];            // the fields the PDF has, one for each place: { id, of, page, box, name, kind }
  // what is put on, what is taken off (ids), and the letters of others changed (id -> letters). A value; undo is the one before
  const nothing = { on: [], off: [], as: {} };
  let now = nothing;
  let before = [];
  let picked = null;         // an id
  let count = 0;
  let last = "";             // the question of the round button put on last: the next is another answer to it
  // how the answers were written last, which the next field begins with; the size apart for one line and several
  let looks = { face: "sans", color: "#000000", size: "0", lines: "11" };
  let making = false;
  let saving = false;
  let closed = false;
  let asking = null;         // the popup that asks for a field's name

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", () => leave());
  const saves = button("Save", save, "primary");
  const changes = button("Change", () => { const f = all().find((o) => o.id === picked); if (f) describe(f); });
  const deletes = button("Delete", remove);
  const which = el("c-select", { label: "Field", bare: true, size: "small", options: Object.entries(KINDS).map(([value, { label }]) => ({ value, label })), value: "text" });
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Add fields" }), said, which,
      el("span", { className: "pdfv-acts" }, changes, deletes, undoes, leaves, saves)), wrong);

  // tick boxes and round buttons have no room for words
  const small = (f) => ["tick", "one"].includes(f.kind);
  const called = (f) => [f.name || "no name", f.answer].filter(Boolean).join(": ");
  // the round buttons being put on that answer the same question
  const others = (f, name = f.name) => now.on.filter((o) => o.kind === "one" && o.id !== f.id && o.name === name);
  const holds = () => now.on.length + now.off.length + Object.keys(now.as).length > 0;
  const all = () => [...there.filter((f) => !now.off.includes(f.id)).map((f) => now.as[f.id] ? { ...f, letters: now.as[f.id] } : f), ...now.on];
  const place = ([l, t, r, b], { w, h }) => `left:${l / w * 100}%;top:${t / h * 100}%;width:${(r - l) / w * 100}%;height:${(b - t) / h * 100}%`;

  function draw(page) {
    const p = near.get(page);
    if (!p) return;
    const focused = p.layer.contains(document.activeElement) && document.activeElement !== p.layer;
    p.layer.replaceChildren(...all().filter((f) => f.page === page).map((f) => {
      const box = f.id === picked && p.over ? p.over : f.box;
      return el("i", { className: f.of ? "pdfv-field" : "pdfv-field pdfv-fresh", role: "button", tabIndex: 0, ariaPressed: String(f.id === picked), dataset: { id: f.id },
        ariaLabel: `${KINDS[f.kind].label}: ${called(f)}`, title: called(f), style: place(box, p.size) },
      small(f) ? null : el("span", { text: f.name }), f.of || f.id !== picked ? null : el("b", { className: "pdfv-end" }));
    }), ...(p.over && !p.moves ? [el("i", { className: "pdfv-field pdfv-fresh", style: place(p.over, p.size) })] : []));
    if (focused) (p.layer.querySelector('[aria-pressed="true"]') ?? p.layer).focus({ preventScroll: true });
  }

  function show() {
    near.forEach((_, page) => draw(page));
    undoes.disabled = saving || !before.length;
    saves.disabled = saving || !holds();
    leaves.disabled = which.disabled = deletes.disabled = changes.disabled = saving;
    deletes.hidden = !picked;
    changes.hidden = !all().some((f) => f.id === picked && !(f.of && small(f)));
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    said.textContent = saving ? "Saving…" : holds() ? [now.on.length ? `${now.on.length} added` : "", now.off.length ? `${now.off.length} taken off` : "", Object.keys(now.as).length ? `${Object.keys(now.as).length} changed` : ""].filter(Boolean).join(", ") : HOW;
    pages.inert = saving;
  }

  function change(next, pick = null) {
    before.push(now);
    now = next;
    picked = pick;
    wrong.replaceChildren();
    show();
  }
  const pick = (id) => { picked = id; show(); };
  function undo() {
    if (saving || !before.length) return;
    now = before.pop();
    picked = null;
    show();
  }
  function remove() {
    if (saving || !picked) return;
    const f = all().find((o) => o.id === picked);
    // a total counts the others on; one with none left goes too
    let gone = [f.id];
    let on = now.on;
    while (gone.length) {
      on = on.filter((o) => !gone.includes(o.id)).map((o) => o.sum ? { ...o, sum: o.sum.filter((id) => !gone.includes(id)) } : o);
      gone = on.filter((o) => o.sum && !o.sum.length).map((o) => o.id);
    }
    const { [f.id]: _, ...as } = now.as;
    change({ on, off: f.of ? [...now.off, f.id] : now.off, as });
  }
  // `too`: others changed with it
  const put = (f, too = []) => {
    const next = new Map([f, ...too].map((o) => [o.id, o]));
    change({ ...now, on: [...now.on.map((o) => next.get(o.id) ?? o), ...(now.on.some((o) => o.id === f.id) ? [] : [f])] }, f.id);
  };

  // what a total can add up: boxes of one line and the totals before it
  function counted(f) {
    const at = now.on.findIndex((o) => o.id === f.id);
    const own = at < 0 ? now.on : now.on.filter((o, i) => o.kind !== "total" || i < at);
    const met = new Set();
    return [...there.filter((o) => !now.off.includes(o.id)), ...own].filter((o) => ["text", "total"].includes(o.kind) && !met.has(o.id) && met.add(o.id));
  }

  // asks how the answer of a field the PDF has is written: the rest of it is the file's
  function relabel(f, pickers, lettered) {
    const done = () => {
      asking.close();
      change({ ...now, as: { ...now.as, [f.id]: lettered() } }, f.id);
      near.get(f.page)?.layer.querySelector('[aria-pressed="true"]')?.focus({ preventScroll: true });
    };
    asking = popup({ title: f.name || KINDS[f.kind].label, className: "small", onclose: () => { asking = null; show(); }, body: el("div", { className: "pdfv-ask" }, el("div", { className: "pdfv-letters" }, Object.values(pickers))),
      foot: [button("Cancel", () => asking.close()), button("Change", done, "primary")] });
    pickers.face.focus();
  }

  // asks what a field is called, and what it lists or adds up; one that is new is on the page only then
  function describe(f) {
    const { asks, label } = KINDS[f.kind];
    const name = el("c-field", { label: asks, value: f.name, maxlength: 200 });
    if (f.kind === "one" && !f.name) name.value = last;
    const answer = f.kind === "one" ? el("c-field", { label: "Answer", value: f.answer ?? "", placeholder: "Yes", maxlength: 40 }) : null;
    const options = f.kind === "choice" ? el("c-field", { label: "Choices, one on each line", lines: 4, value: (f.options ?? []).join("\n"), maxlength: 20000 }) : null;
    const sums = f.kind === "total" ? counted(f).map((o) => [o.id, el("c-check", { label: o.name || "No name", checked: f.sum ? f.sum.includes(o.id) : o.kind === "text" })]) : [];
    const needed = f.kind === "total" ? null : el("c-check", { label: "Must be filled in", checked: Boolean(f.required) });
    const size = f.kind === "lines" ? "lines" : "size", was = f.letters ? { ...f.letters, [size]: String(f.letters.size) } : looks;
    // a size or a colour that the file has and the lists have not is one more to choose
    const having = (list, value) => list.some((o) => o.value === value) ? list : [{ value, label: list === INKS ? "As it is" : value }, ...list];
    const pickers = small(f) ? null : { face: el("c-select", { label: "Letters", options: FACES, value: was.face }), size: el("c-select", { label: "Size", options: having(SIZES, was[size]), value: was[size] }), color: el("c-select", { label: "Colour", options: having(INKS, was.color), value: was.color }) };
    const lettered = () => ({ face: pickers.face.value, size: Number(pickers.size.value), color: pickers.color.value });
    if (f.of) { relabel(f, pickers, lettered); return; }
    const done = () => {
      const is = name.value.trim(), list = options?.value.split("\n").map((o) => o.trim()).filter(Boolean), sum = sums.filter(([, c]) => c.checked).map(([id]) => id), says = answer?.value.trim();
      if (!is) { name.error = "Say what it is called."; name.focus(); return; }
      if (answer && (!says || says === "Off")) { answer.error = says ? "Write another word: “Off” stands for no answer." : "Write what it answers."; answer.focus(); return; }
      if (answer && others(f, is).some((o) => o.answer === says)) { answer.error = "This question has that answer already."; answer.focus(); return; }
      if (options && !list.length) { options.error = "Write at least one choice."; options.focus(); return; }
      if (f.kind === "total" && !sum.length) return;
      asking.close();
      const required = Boolean(needed?.checked);
      const letters = pickers && lettered();
      if (letters) looks = { ...looks, face: letters.face, color: letters.color, [size]: String(letters.size) };
      put({ ...f, name: is, required, ...(letters ? { letters } : {}), ...(options ? { options: list } : {}), ...(f.kind === "total" ? { sum } : {}), ...(answer ? { answer: says } : {}) },
        // what is said of the question is said of all its answers
        answer ? [...(f.name ? others(f) : []), ...others(f, is)].map((o) => ({ ...o, name: is, required })) : []);
      if (answer) last = is;
      near.get(f.page)?.layer.querySelector('[aria-pressed="true"]')?.focus({ preventScroll: true });
    };
    const adds = button(f.name ? "Change" : "Add", done, "primary");
    const can = () => { adds.disabled = f.kind === "total" && !sums.some(([, c]) => c.checked); };
    sums.forEach(([, c]) => c.addEventListener("change", can));
    can();
    for (const field of [name, answer]) field?.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); done(); } });
    asking = popup({ title: label, className: "small", onclose: () => { asking = null; show(); }, body: el("div", { className: "pdfv-ask" }, name, answer, options, pickers && el("div", { className: "pdfv-letters" }, Object.values(pickers)), needed,
      f.kind !== "total" ? null : sums.length ? el("div", { className: "pdfv-sums", role: "group", ariaLabel: "Adds up" }, el("b", { text: "Adds up" }), sums.map(([, c]) => c))
        : el("c-notice", { text: "There is nothing to add up yet. Put a Text field on the page first." })),
    foot: [button("Cancel", () => asking.close()), adds] });
    (answer && name.value ? answer : name).focus();
  }

  function begin(page, box) {
    const kind = which.value;
    picked = null;
    describe({ id: `new${++count}`, page, kind, box: box.map(round), name: "" });
  }

  const moved = ([l, t, r, b], dx, dy, { w, h }) => {
    const x = Math.max(-l, Math.min(dx, w - r)), y = Math.max(-t, Math.min(dy, h - b));
    return [l + x, t + y, r + x, b + y].map(round);
  };
  const sized = ([l, t], x, y, { w, h }) => [l, t, Math.min(w, Math.max(x, l + LEAST)), Math.min(h, Math.max(y, t + LEAST))].map(round);

  function hand(page, p) {
    const { layer, size } = p, { w, h } = size;
    const at = (e) => {
      const r = layer.getBoundingClientRect();
      return [(e.clientX - r.left) / r.width * w, (e.clientY - r.top) / r.height * h];
    };
    let down = null;
    const end = () => { down = null; p.over = null; p.moves = false; };
    // a second finger: the two scroll, and what the first began was not meant
    layer.addEventListener("pointerdown", (e) => {
      if (e.isPrimary || !down) return;
      down = { scrolls: true, x: down.lastX, y: down.lastY };
      p.over = null;
      draw(page);
    });
    layer.addEventListener("pointerdown", (e) => {
      if (saving || !e.isPrimary || e.button !== 0) return;
      const hit = all().find((f) => f.id === e.target.closest("[data-id]")?.dataset.id);
      down = { hit, sizes: Boolean(e.target.closest(".pdfv-end")), from: at(e), x: e.clientX, y: e.clientY, lastX: e.clientX, lastY: e.clientY };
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
      if (!p.over && Math.hypot(e.clientX - down.x, e.clientY - down.y) <= MOVED) return;
      const { hit, sizes, from: [ax, ay] } = down, [x, y] = at(e);
      if (hit?.of) return;
      p.moves = Boolean(hit);
      if (hit) picked = hit.id;
      p.over = hit ? sizes ? sized(hit.box, x, y, size) : moved(hit.box, x - ax, y - ay, size)
        : [Math.max(0, Math.min(ax, x)), Math.max(0, Math.min(ay, y)), Math.min(w, Math.max(ax, x)), Math.min(h, Math.max(ay, y))].map(round);
      draw(page);
    });
    layer.addEventListener("pointerup", (e) => {
      if (!down || !e.isPrimary) return;
      const { hit, scrolls, from } = down, { over } = p;
      end();
      if (scrolls) return;
      if (hit) {
        if (over) put({ ...hit, box: over }); else pick(hit.id === picked ? null : hit.id);
      } else if (over) {
        if (over[2] - over[0] >= LEAST && over[3] - over[1] >= LEAST) begin(page, over);
        draw(page);
      } else if (picked) pick(null);
      else {
        const [wide, tall] = KINDS[which.value].size;
        begin(page, moved([0, 0, Math.min(wide, w), Math.min(tall, h)], from[0], from[1] - tall / 2, size));
      }
    });
    layer.addEventListener("pointercancel", () => { end(); draw(page); });
    layer.addEventListener("keydown", (e) => {
      if (saving) return;
      const by = { ArrowRight: [1, 0], ArrowLeft: [-1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      const id = e.target.dataset?.id, f = now.on.find((o) => o.id === id);
      if ((e.key === "Enter" || e.key === " ") && id) pick(id === picked ? null : id);
      else if (e.key === "Enter" && e.target === layer) {
        const [wide, tall] = KINDS[which.value].size;
        begin(page, moved([0, 0, Math.min(wide, w), Math.min(tall, h)], w / 8, h / 8, size));
      } else if (by && f) {
        const [dx, dy] = by.map((v) => v * 5);
        put({ ...f, box: e.shiftKey ? sized(f.box, f.box[2] + dx, f.box[3] + dy, size) : moved(f.box, dx, dy, size) });
      } else return;
      e.preventDefault();
      e.stopPropagation();
    });
  }

  const keys = (e) => {
    if (!making || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
    else if ((e.key === "Delete" || e.key === "Backspace") && picked) { e.preventDefault(); remove(); }
  };
  root.addEventListener("keydown", keys);

  function load(box, page, size) {
    if (!making || near.has(page)) return;
    const layer = el("div", { className: "pdfv-make", role: "group", tabIndex: 0,
      ariaLabel: `Page ${page + 1}. Enter puts a field on it. Arrow keys move one, with Shift they make it larger or smaller.` });
    const p = { layer, size, over: null, moves: false };
    near.set(page, p);
    box.append(layer);
    hand(page, p);
    draw(page);
  }

  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
  }

  async function open() {
    const { pages: list } = await ask({ do: "fields" });
    if (closed) return;
    there = list.flatMap((fields, page) => fields.map((f) => ({ id: `of${f.of}`, of: f.of, page, box: f.box, name: f.name, answer: f.one ? f.state : undefined, letters: { face: f.face, size: Math.round(f.size * 100) / 100, color: f.color }, kind: f.total ? "total" : f.one ? "one" : f.kind === "text" && f.lines ? "lines" : f.kind })));
    making = true;
    wrong.replaceChildren();
    pages.parentElement.before(bars);
    show();
  }

  function stop(says = null) {
    making = saving = false;
    now = nothing;
    before = [];
    picked = null;
    [...near.keys()].forEach(unload);
    bars.remove();
    pages.inert = false;
    onDone(says);
  }

  // `then`: what the person goes on to
  function leave(then) {
    if (saving) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The form stays as it was when you last saved.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  async function save() {
    if (saving || !holds()) return;
    const alone = now.on.find((f) => f.kind === "one" && !others(f).length);
    if (alone) {
      wrong.replaceChildren(el("c-notice", { tone: "warn", text: `“${alone.name}” has only one answer. Put another one on the page with the same question.` }));
      pick(alone.id);
      return;
    }
    saving = true;
    picked = null;
    wrong.replaceChildren();
    show();
    const { on, off, as } = now, left = all().length;
    const of = (id) => id.startsWith("of") ? { there: Number(id.slice(2)) } : { new: on.findIndex((o) => o.id === id) };
    try {
      const { session, beside } = await ask({ do: "save", off: [...new Set(off.map((id) => Number(id.slice(2))))],
        make: on.map(({ page, box, name, required, kind, options, answer, sum, letters }) => ({ page, box, name, required, kind, options, answer, letters, sum: sum?.map(of) })),
        letters: Object.entries(as).map(([id, letters]) => [Number(id.slice(2)), letters]) });
      if (closed) return;
      stop(`Saved.${on.length ? " Choose Fill in to fill in the form." : ""}${beside ? " Another device changed this file too. Both versions are kept in Files." : ""}`);
      onSaved(session, left > 0);
    } catch (e) {
      if (closed) return;
      saving = false;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
      show();
    }
  }

  return { load, unload, open, holds, leave, close() { closed = true; asking?.close(); root.removeEventListener("keydown", keys); bars.remove(); } };
}
