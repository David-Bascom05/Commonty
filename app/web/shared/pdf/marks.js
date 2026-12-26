// The marks on a PDF's pages: drawn over the pictures always, and put on and
// taken off while the person marks, each step undone. Nothing is written
// before Save, and Save leaves the person here.
//
//   pdfMarks(root, pages, { ask, onSaved, onDone })
//     ->  { load(box, page, size), unload(page), lay(), open(), holds(), leave(), close() }
//
// - ask(action): the viewer's way to the `pdf` command
// - load, unload: a page comes near and goes; lay: the pages are others now
// - onSaved(session): the PDF saved is another session, its pages the same
// - onDone: the person goes back to reading
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";

// what goes into the PDF, not the app's own colours
const COLORS = [{ key: "#ffe66d", label: "Yellow" }, { key: "#a8e6b0", label: "Green" }, { key: "#ffb3a7", label: "Red" }, { key: "#a9d2ff", label: "Blue" }];
const MOVED = 4;           // the window's pixels a pointer goes before it draws

const SIGN = 20;           // a note's sign on the page, in points

const click = matchMedia("(pointer: coarse)").matches ? "Tap" : "Click";
const TOOLS = [{ key: "highlight", label: "Highlight" }, { key: "note", label: "Note" }];
const HOW = {
  highlight: `Drag over words. ${click} a highlight to change it.`,
  note: `${click} where the note goes, or a note to change it.`,
};
const NONE = { gone: [], fresh: [] };

export function pdfMarks(root, pages, { ask, onSaved, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, saved, words }
  // what is to change: marks of the file taken off, marks put on. A value; undo is the one before
  let now = NONE;
  let before = [];
  let picked = null;
  let color = COLORS[0].key;
  let tool = TOOLS[0].key;
  let marking = false;
  let saving = false;
  let closed = false;

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", leave);
  const saves = button("Save", save, "primary");
  const deletes = button("Delete", remove);
  const writes = button("Comment", () => { if (!saving && picked) write(picked); });
  const tools = el("c-tabs", { tabs: TOOLS, active: tool, ariaLabel: "What to put on the page" });
  const colors = el("c-tabs", { tabs: COLORS, active: color, ariaLabel: "Colour" });
  // in the place of the tools while a mark is picked
  const picks = el("span", { className: "pdfv-acts", hidden: true }, writes, deletes);
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Mark" }), said,
      el("span", { className: "pdfv-acts" }, undoes, leaves, saves)),
    el("div", { className: "pdfv-bar" }, tools, picks, colors),
    wrong);

  const holds = () => now.gone.length + now.fresh.length > 0;
  const on = (page) => [...(near.get(page)?.saved ?? []).filter((m) => !now.gone.includes(m)), ...now.fresh.filter((m) => m.page === page)];

  const place = ([l, t, r, b], { w, h }) => `left:${l / w * 100}%;top:${t / h * 100}%;width:${(r - l) / w * 100}%;height:${(b - t) / h * 100}%`;

  function draw(page) {
    const p = near.get(page);
    if (!p) return;
    const focused = p.layer.contains(document.activeElement) && document.activeElement !== p.layer;
    p.layer.replaceChildren(...on(page).map((m) => {
      const says = Boolean(m.text || m.answers?.length);
      const mark = el("div", { className: `pdfv-mark${says ? " pdfv-says" : ""}` }, m.kind === "note"
        ? el("i", { className: "pdfv-sign", style: `${place(area(m)[0], p.size)};background:${m.color}` }, icon("comment"))
        : m.boxes.map((b) => el("i", { style: `${place(b, p.size)};background:${m.color}` })));
      if (says && !marking) mark.addEventListener("click", () => write(m));
      if (says || marking) {
        Object.assign(mark, { role: "button", tabIndex: 0, ariaPressed: marking ? String(m === picked) : null,
          ariaLabel: `${m.kind === "note" ? "Note" : "Highlight"} on page ${page + 1}${m.text ? `: ${m.text}` : ""}` });
        mark.addEventListener("keydown", (e) => {
          if (e.target !== mark || (e.key !== "Enter" && e.key !== " ")) return;
          e.preventDefault();
          e.stopPropagation();
          if (!marking || m.kind === "note") write(m); else pick(m === picked ? null : m);
        });
      }
      return mark;
    }), ...(p.over ?? []).map((b) => el("i", { className: "pdfv-over", style: `${place(b, p.size)};background:${color}` })));
    if (focused) (p.layer.querySelector('[aria-pressed="true"]') ?? p.layer).focus({ preventScroll: true });
    p.layer.tabIndex = marking ? 0 : -1;
    p.layer.ariaLabel = marking ? `Page ${page + 1}. Arrow keys go from word to word, with Shift over several. Enter ${tool === "note" ? "puts a note there" : "highlights"}.` : null;
  }

  function show() {
    near.forEach((_, page) => draw(page));
    undoes.disabled = saving || !before.length;
    saves.disabled = saving || !holds();
    leaves.disabled = saving;
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    tools.hidden = Boolean(picked);
    picks.hidden = !picked;
    if (colors.active !== color) colors.active = color;
    said.textContent = saving ? "Saving…" : picked ? picked.text || "Highlight picked" : HOW[tool];
    pages.classList.toggle("pdfv-draws", marking);
    pages.inert = saving;
  }

  function change(next, pickedNow = null) {
    before.push(now);
    now = next;
    picked = pickedNow;
    wrong.replaceChildren();
    show();
  }

  function pick(m) {
    picked = m;
    if (m && COLORS.some((c) => c.key === m.color)) color = m.color;
    show();
  }

  const without = (m) => m.at === undefined ? { ...now, fresh: now.fresh.filter((f) => f !== m) } : { ...now, gone: [...now.gone, m] };

  function put(page, boxes) {
    if (boxes.length) change({ ...now, fresh: [...now.fresh, { page, kind: "highlight", color, boxes, text: "" }] });
  }

  // `m` with some of it other. A mark of the file stays itself, with what else it holds
  function alter(m, props) {
    const { at, ...rest } = m;
    const other = { ...rest, ...props, was: at === undefined ? m.was : m };
    const next = without(m);
    change({ ...next, fresh: [...next.fresh, other] }, m === picked ? other : null);
  }

  // where on the page a mark is
  const area = (m) => m.kind === "note" ? [[m.spot[0], m.spot[1], m.spot[0] + SIGN, m.spot[1] + SIGN]] : m.boxes;

  // a mark's words, to read, and while the person marks to write. `fresh`: it is not on the page yet
  function write(m, fresh = false) {
    const field = marking ? el("c-field", { label: "Text", lines: 5, maxlength: 20000, value: m.text }) : null;
    const line = (by, text) => el("p", { className: "c-popup-text", style: "white-space:pre-wrap;overflow-wrap:anywhere" }, by ? el("b", { text: `${by}: ` }) : null, text);
    const done = () => {
      const text = field.value.trim();
      p.close();
      if (fresh) { if (text) change({ ...now, fresh: [...now.fresh, { ...m, text }] }); } else if (text !== m.text) alter(m, { text });
    };
    const acts = marking ? [
      ...(fresh ? [] : [button("Delete", () => { p.close(); change(without(m)); })]),
      button("Cancel", () => p.close()),
      button(fresh ? "Add" : "Change", done, "primary")] : null;
    const p = popup({ title: m.kind === "note" ? "Note" : "Comment", className: "small",
      body: el("div", {}, field ?? line(m.by, m.text), (m.answers ?? []).map((a) => line(a.by, a.text))), foot: acts });
    field?.focus();
  }

  function note(page, x, y) {
    const { w, h } = near.get(page).size;
    const on = (v, most) => Math.max(0, Math.min(v - SIGN / 2, most - SIGN));
    write({ page, kind: "note", color, spot: [on(x, w), on(y, h)], text: "" }, true);
  }

  function remove() {
    if (!saving && picked) change(without(picked));
  }

  function undo() {
    if (saving || !before.length) return;
    now = before.pop();
    picked = null;
    show();
  }

  colors.addEventListener("change", (e) => {
    color = e.detail;
    if (!picked || picked.color === color) { show(); return; }
    alter(picked, { color });
  });
  tools.addEventListener("change", (e) => {
    tool = e.detail;
    picked = null;
    show();
  });

  // the words of a page, asked for once: [[left, top, right, bottom, run]]
  function words(page) {
    const p = near.get(page);
    p.words ??= ask({ do: "words", page }).then((r) => { p.read = r.words; }).catch(() => { p.words = null; });
  }

  // the word nearest a place; a line counts for more than how far along it
  function nearest(list, x, y) {
    let best = -1, least = Infinity;
    list.forEach(([l, t, r, b], i) => {
      const away = Math.max(l - x, 0, x - r) + 4 * Math.max(t - y, 0, y - b);
      if (away < least) { least = away; best = i; }
    });
    return { at: best, away: least };
  }

  // words `a` to `b`, those of one line in one box
  function boxed(list, a, b) {
    const out = [];
    let run = null;
    for (const [l, t, r, bottom, of] of list.slice(Math.min(a, b), Math.max(a, b) + 1)) {
      const last = out.at(-1);
      if (of === run) { last[0] = Math.min(last[0], l); last[1] = Math.min(last[1], t); last[2] = Math.max(last[2], r); last[3] = Math.max(last[3], bottom); } else out.push([l, t, r, bottom]);
      run = of;
    }
    return out;
  }

  function hand(page, p) {
    const { layer, size } = p;
    const at = (e) => {
      const r = layer.getBoundingClientRect();
      return [(e.clientX - r.left) / r.width * size.w, (e.clientY - r.top) / r.height * size.h];
    };
    // the boxes between two places: words, or on a page without any (a scan) what lies between
    const between = (from, to) => {
      if (!p.read) return [];
      if (p.read.length) return boxed(p.read, nearest(p.read, ...from).at, nearest(p.read, ...to).at);
      return [[Math.min(from[0], to[0]), Math.min(from[1], to[1]), Math.max(from[0], to[0]), Math.max(from[1], to[1])]];
    };
    let down = null;
    let tapped = null;
    const end = () => { down = null; p.over = null; };
    layer.addEventListener("pointerdown", (e) => {
      if (!marking || saving || !e.isPrimary || e.button !== 0) return;
      down = { x: e.clientX, y: e.clientY, from: at(e), draws: false };
      p.cursor = null;
      layer.setPointerCapture(e.pointerId);
    });
    layer.addEventListener("pointermove", (e) => {
      if (!down || !e.isPrimary) return;
      down.draws ||= tool === "highlight" && Math.hypot(e.clientX - down.x, e.clientY - down.y) > MOVED;
      if (down.draws) { p.over = between(down.from, at(e)); draw(page); }
    });
    layer.addEventListener("pointerup", (e) => {
      if (!down || !e.isPrimary) return;
      const { from, draws } = down;
      end();
      tapped = draws ? null : from;
      if (draws) { put(page, between(from, at(e))); draw(page); }
    });
    // a click comes after all a finger sends, the last of which would close a popup opened before
    layer.addEventListener("click", () => {
      const from = tapped;
      tapped = null;
      if (!from || !marking || saving) return;
      const hit = on(page).findLast((m) => area(m).some(([l, t, r, b]) => from[0] >= l && from[0] <= r && from[1] >= t && from[1] <= b));
      if (hit?.kind === "note") { picked = null; show(); write(hit); return; }
      if (tool === "note") { note(page, ...from); return; }
      if (hit) { pick(hit === picked ? null : hit); return; }
      const word = p.read?.length ? nearest(p.read, ...from) : null;
      if (word && word.away < 3) put(page, boxed(p.read, word.at, word.at)); else pick(null);
    });
    // the page scrolled under a finger instead
    layer.addEventListener("pointercancel", () => { end(); draw(page); });
    layer.addEventListener("keydown", (e) => {
      if (!marking || e.target !== layer) return;
      if (e.key === "Enter" && tool === "note") {
        const [x, y] = p.over?.[0] ?? [SIGN, SIGN];
        e.preventDefault();
        end();
        note(page, x, y);
        return;
      }
      if (!p.read?.length) return;
      const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (step) {
        const to = p.cursor ? Math.min(p.read.length - 1, Math.max(0, p.cursor.to + step)) : 0;
        p.cursor = { from: e.shiftKey && p.cursor ? p.cursor.from : to, to };
        p.over = boxed(p.read, p.cursor.from, to);
        draw(page);
      } else if (e.key === "Enter" && p.over) {
        const { over } = p;
        end();
        put(page, over);
      } else return;
      e.preventDefault();
    });
    layer.addEventListener("blur", () => { if (!down && p.over) { p.over = null; draw(page); } });
  }

  const keys = (e) => {
    if (!marking || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
    else if ((e.key === "Delete" || e.key === "Backspace") && picked) { e.preventDefault(); remove(); }
  };
  root.addEventListener("keydown", keys);

  const read = (page) => ask({ do: "marks", page }).then((r) => r.marks.map((m) => ({ ...m, page })));

  function load(box, page, size) {
    if (near.has(page)) return;
    const layer = el("div", { className: "pdfv-marks", role: "group" });
    const p = { layer, size, saved: [], words: null, read: null, over: null, cursor: null };
    near.set(page, p);
    box.append(layer);
    hand(page, p);
    // what was taken off is still known by its place
    read(page).then((marks) => {
      if (closed || near.get(page) !== p) return;
      p.saved = marks.map((m) => now.gone.find((g) => g.page === page && g.at === m.at) ?? m);
      draw(page);
    }).catch(() => {}); // only a session that is gone has none, and then the page itself says so
    if (marking) { words(page); draw(page); }
  }

  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
    if (picked?.page === page) { picked = null; show(); }
  }

  function open() {
    marking = true;
    wrong.replaceChildren();
    root.insertBefore(bars, pages);
    near.forEach((_, page) => words(page));
    show();
  }

  function stop() {
    marking = false;
    now = NONE;
    before = [];
    picked = null;
    bars.remove();
    show();
    onDone();
  }

  function leave() {
    if (saving) return;
    if (!holds()) { stop(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The marks stay as they were when you last saved.", yes: "Discard", onyes: async () => stop() });
  }

  async function save() {
    if (saving || !holds()) return;
    saving = true;
    picked = null;
    wrong.replaceChildren();
    show();
    let word = "";
    try {
      const { session, beside } = await ask({ do: "save", marks: {
        gone: now.gone.filter((g) => !now.fresh.some((m) => m.was === g)).map((g) => [g.page, g.at]),
        new: now.fresh.map((m) => ({ ...m, was: m.was?.at })) } });
      if (closed) return;
      onSaved(session);
      // the marks as the file has them now, all at once: nothing blinks
      const fresh = await Promise.all([...near.keys()].map(async (page) => [page, await read(page).catch(() => null)])); // the same: the session is gone
      if (closed) return;
      for (const [page, marks] of fresh) if (marks && near.has(page)) near.get(page).saved = marks;
      now = NONE;
      before = [];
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

  return { load, unload, open, holds, leave, lay() { near.clear(); }, close() { closed = true; root.removeEventListener("keydown", keys); bars.remove(); } };
}
