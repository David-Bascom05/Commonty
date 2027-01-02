// Redacting a PDF: the person covers places on its pages, and a new PDF is
// made without what is under them. The original stays unless they replace it.
// Nothing is written before they have seen what is still said elsewhere.
//
//   pdfRedact(root, pages, { ask, onReplaced, onDone })
//     ->  { load(box, page, size), unload(page), open(), holds(), leave(then), close() }
//
// - ask, load, unload: as in marks.js
// - onReplaced(session, sizes): the redacted PDF is in the original's place
// - onDone(says): the person goes back to reading; says: what was saved, if anything
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import { boxed, nearest } from "./words.js";

const MOVED = 4;           // the window's pixels a pointer goes before it covers
const SAME = 0.1;          // points: a box from a click is rounded
const MOST = 5000;         // places covered at once
const LEAST = 2;           // the sides of a box, in points, at least

const click = matchMedia("(pointer: coarse)").matches ? "Tap" : "Click";
const HOW = `Drag over what is to go, or ${click.toLowerCase()} a word.`;

const list = (all) => all.length < 2 ? String(all[0] ?? "") : `${all.slice(0, -1).join(", ")} and ${all.at(-1)}`;

export function pdfRedact(root, pages, { ask, onReplaced, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, read, over, cursor }
  // what is covered, [{ page, box }]. A value; undo is the one before
  let now = [];
  let before = [];
  let picked = null;
  let covering = false;
  let making = false;
  let closed = false;
  let choice = null;         // the popup that asks where it goes

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const finds = button("Cover every…", findAll);
  const undoes = button("Undo", undo);
  const leaves = button("Done", () => leave());
  const makes = button("Save", make, "primary");
  const deletes = button("Uncover", remove);
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Redact" }), said,
      el("span", { className: "pdfv-acts" }, deletes, finds, undoes, leaves, makes)), wrong);

  const holds = () => now.length > 0;
  const place = ([l, t, r, b], { w, h }) => `left:${l / w * 100}%;top:${t / h * 100}%;width:${(r - l) / w * 100}%;height:${(b - t) / h * 100}%`;

  function draw(page) {
    const p = near.get(page);
    if (!p) return;
    const focused = p.layer.contains(document.activeElement) && document.activeElement !== p.layer;
    p.layer.replaceChildren(...now.filter((c) => c.page === page).map((c) => {
      const cover = el("i", { className: "pdfv-covered", role: "button", tabIndex: 0, ariaPressed: String(c === picked), ariaLabel: `Covered on page ${page + 1}`, style: place(c.box, p.size) });
      cover.addEventListener("keydown", (e) => {
        if (e.key !== "Enter" && e.key !== " ") return;
        e.preventDefault();
        e.stopPropagation();
        pick(c === picked ? null : c);
      });
      return cover;
    }), ...(p.over ?? []).map((b) => el("i", { className: "pdfv-covers", style: place(b, p.size) })));
    if (focused) (p.layer.querySelector('[aria-pressed="true"]') ?? p.layer).focus({ preventScroll: true });
  }

  function show() {
    near.forEach((_, page) => draw(page));
    undoes.disabled = making || !before.length;
    makes.disabled = making || !holds();
    leaves.disabled = finds.disabled = making;
    deletes.hidden = !picked;
    deletes.disabled = making;
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    const on = new Set(now.map((c) => c.page)).size;
    said.textContent = making ? "Taking it out…" : holds() ? `${now.length} covered, on ${on} page${on === 1 ? "" : "s"}` : HOW;
    pages.inert = making;
  }

  function change(next) {
    before.push(now);
    now = next;
    picked = null;
    wrong.replaceChildren();
    show();
  }
  const pick = (c) => { picked = c; show(); };
  function remove() { if (!making && picked) change(now.filter((c) => c !== picked)); }
  function undo() {
    if (making || !before.length) return;
    now = before.pop();
    picked = null;
    show();
  }

  // every place of a word, a name or a number: as one step, to be undone as one
  function findAll() {
    if (making) return;
    const text = el("c-field", { label: "Word, name or number", maxlength: 200 });
    const inside = el("c-check", { label: "Also inside longer words" });
    const told = el("div");
    const covers = button("Cover", cover, "primary");
    let gone = false;
    const p = choice = popup({ title: "Cover every place", className: "small", onclose: () => { gone = true; choice = null; },
      body: el("div", { className: "pdfv-ask" }, text, inside, el("p", { className: "c-popup-text", text: "Words in scans and pictures are not found. Cover those by hand." }), told),
      foot: [button("Cancel", () => p.close()), covers] });
    text.addEventListener("input", () => { text.error = ""; told.replaceChildren(); });
    text.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); cover(); } });
    text.focus();
    async function cover() {
      const what = text.value.trim();
      if (covers.busy) return;
      if (!what) { text.error = "Type what is to be covered."; text.focus(); return; }
      covers.busy = true;
      told.replaceChildren();
      const all = [];
      try {
        for (let from = 0; from !== null;) {
          const r = await ask({ do: "places", text: what, inside: inside.checked, from });
          if (gone || closed) return;
          all.push(...r.boxes);
          from = r.next;
          if (all.length > MOST) throw new Error(`“${what}” is there more than ${MOST} times. Type more of it.`);
        }
        // what is covered already is not covered twice
        const fresh = all.filter(([page, b]) => !now.some((c) => c.page === page && c.box[0] <= b[0] + SAME && c.box[1] <= b[1] + SAME && c.box[2] >= b[2] - SAME && c.box[3] >= b[3] - SAME));
        if (!fresh.length) { told.replaceChildren(el("c-notice", { text: all.length ? "Every place of it is covered already." : `“${what}” is not in the text of this PDF.` })); return; }
        p.close();
        change([...now, ...fresh.map(([page, box]) => ({ page, box }))]);
      } catch (e) { if (!gone) told.replaceChildren(el("c-notice", { failure: String(e.message ?? e) })); }
      finally { covers.busy = false; }
    }
  }

  function put(page, boxes) {
    const { w, h } = near.get(page).size;
    const inside = boxes.map(([l, t, r, b]) => [Math.max(0, l), Math.max(0, t), Math.min(w, r), Math.min(h, b)].map((v) => Math.round(v * 100) / 100));
    const all = inside.filter(([l, t, r, b]) => r - l >= LEAST && b - t >= LEAST);
    if (all.length) change([...now, ...all.map((box) => ({ page, box }))]);
  }

  function hand(page, p) {
    const { layer, size } = p;
    const at = (e) => {
      const r = layer.getBoundingClientRect();
      return [(e.clientX - r.left) / r.width * size.w, (e.clientY - r.top) / r.height * size.h];
    };
    const between = (a, b) => [[Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[0], b[0]), Math.max(a[1], b[1])]];
    let down = null;
    let tapped = null;
    // a second finger: the two scroll, and the box begun was not meant
    layer.addEventListener("pointerdown", (e) => {
      if (e.isPrimary || !down) return;
      down = { scrolls: true, x: down.lastX, y: down.lastY };
      p.over = null;
      draw(page);
    });
    layer.addEventListener("pointerdown", (e) => {
      if (making || !e.isPrimary || e.button !== 0) return;
      down = { x: e.clientX, y: e.clientY, lastX: e.clientX, lastY: e.clientY, from: at(e), draws: false };
      p.cursor = null;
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
      down.draws ||= Math.hypot(e.clientX - down.x, e.clientY - down.y) > MOVED;
      if (down.draws) { p.over = between(down.from, at(e)); draw(page); }
    });
    const end = () => { down = null; p.over = null; };
    layer.addEventListener("pointerup", (e) => {
      if (!down || !e.isPrimary) return;
      const { from, draws, scrolls } = down;
      end();
      tapped = draws || scrolls ? null : from;
      if (draws) { put(page, between(from, at(e))); draw(page); }
    });
    layer.addEventListener("click", () => {
      const from = tapped;
      tapped = null;
      if (!from || making) return;
      const hit = now.findLast(({ page: of, box: [l, t, r, b] }) => of === page && from[0] >= l && from[0] <= r && from[1] >= t && from[1] <= b);
      if (hit) { pick(hit === picked ? null : hit); return; }
      const word = p.read?.length ? nearest(p.read, ...from) : null;
      if (word && word.away < 3) put(page, boxed(p.read, word.at, word.at)); else pick(null);
    });
    layer.addEventListener("pointercancel", () => { end(); draw(page); });
    layer.addEventListener("keydown", (e) => {
      if (e.target !== layer || making || !p.read?.length) return;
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
    if (!covering || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
    else if ((e.key === "Delete" || e.key === "Backspace") && picked) { e.preventDefault(); remove(); }
  };
  root.addEventListener("keydown", keys);

  function load(box, page, size) {
    if (!covering || near.has(page)) return;
    const layer = el("div", { className: "pdfv-cover", role: "group", tabIndex: 0,
      ariaLabel: `Page ${page + 1}. Arrow keys go from word to word, with Shift over several. Enter covers them.` });
    const p = { layer, size, read: null, over: null, cursor: null };
    near.set(page, p);
    box.append(layer);
    hand(page, p);
    ask({ do: "words", page }).then((r) => { p.read = r.words; }).catch(() => {}); // a page whose words cannot be read is covered by dragging
    draw(page);
  }

  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
    if (picked?.page === page) pick(null);
  }

  function open() {
    covering = true;
    wrong.replaceChildren();
    pages.parentElement.before(bars);
    show();
  }

  function stop(says = null) {
    covering = making = false;
    now = [];
    before = [];
    picked = null;
    [...near.keys()].forEach(unload);
    bars.remove();
    pages.inert = false;
    onDone(says);
  }

  // `then`: what the person goes on to
  function leave(then) {
    if (making) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard what you covered?", text: "The PDF stays as it is.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  const failed = (e) => {
    if (closed) return;
    making = false;
    wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    show();
  };

  // made and read back, and not written yet: where it goes is the person's to say
  async function make() {
    if (making || !holds()) return;
    making = true;
    picked = null;
    wrong.replaceChildren();
    show();
    let made;
    try { made = await ask({ do: "redact", boxes: now.map((c) => [c.page, c.box]) }); } catch (e) { failed(e); return; }
    if (closed) return;
    making = false;
    show();
    const left = made.left.map(({ text, pages: on }) => el("li", { text: `“${text}” on page${on.length === 1 ? "" : "s"} ${list(on.length > 12 ? [...on.slice(0, 12).map((n) => n + 1), `${on.length - 12} more`] : on.map((n) => n + 1))}` }));
    const p = choice = popup({ title: "Save the redacted PDF", className: "small", onclose: () => { choice = null; },
      body: el("div", { className: "pdfv-ask" },
        left.length ? el("c-notice", { tone: "warn", text: "What you covered can still be read elsewhere in this PDF:" }) : null,
        left.length ? el("ul", { className: "pdfv-left" }, left) : null,
        el("p", { className: "c-popup-text", text: `It is saved as “${made.name}”, beside the original. The original stays as it is.` })),
      foot: [button("Back", () => p.close()), button("Replace original", () => { p.close(); replace(); }), button("Save", () => { p.close(); write(false); }, "primary")] });
  }

  function replace() {
    choice = confirmPopup({ title: "Replace the original?", text: "The redacted PDF takes its place. Commonty still keeps the PDF as it was as an earlier version, with everything in it.", yes: "Replace", onclose: () => { choice = null; }, onyes: async () => { write(true); } });
  }

  async function write(over) {
    if (making) return;
    making = true;
    show();
    try {
      const r = await ask({ do: "redacted", replace: over });
      if (closed) return;
      const beside = r.beside ? " Another device changed this file too. Both versions are kept in Files." : "";
      stop(over ? `The original is replaced.${beside}` : `Saved as “${r.name}”, beside the original.`);
      if (over) onReplaced(r.session, r.pages);
    } catch (e) { failed(e); }
  }

  return { load, unload, open, holds, leave, close() { closed = true; choice?.close(); root.removeEventListener("keydown", keys); bars.remove(); } };
}
