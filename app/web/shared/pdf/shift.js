// The page's own pictures moved, made another size and taken out. Each change
// is made in a draft of the PDF, whose pages are shown; the file has it once
// the person saves.
//
//   pdfShift(root, pages, { ask, onDraft, onSaved, onDone })
//     ->  { load(box, page, size), unload(page), open(), holds(), leave(then), close() }
//
// - all of it as in retype.js
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";

const LEAST = 4;           // the least side of a picture, in points, as `shifted.rs` has it
const touch = matchMedia("(pointer: coarse)").matches;
const HOW = touch ? "Tap a picture, then drag it, or drag its corner." : "Drag a picture, or drag its corner.";
const round = (v) => Math.round(v * 100) / 100;

export function pdfShift(root, pages, { ask, onDraft, onSaved, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, all }: the pictures as the file has them
  // the pictures changed, "page/which" -> its box, or null for one taken out. A value; undo is the one before
  let now = new Map();
  let before = [];
  let picked = null;         // "page/which"
  let draft = null;          // the session the changed pages are drawn from
  let drawing = null;        // what the draft under way is made of
  let shifting = false;
  let saving = false;
  let kept = false;          // saved, and nothing changed since
  let closed = false;

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const removes = button("Remove", remove);
  const undoes = button("Undo", undo);
  const leaves = button("Done", () => leave());
  const saves = button("Save", save, "primary");
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Edit pictures" }), said,
      el("span", { className: "pdfv-acts" }, removes, undoes, leaves, saves)), wrong);

  const holds = () => now.size > 0;
  const boxOf = (page, n) => { const id = `${page}/${n}`; return now.has(id) ? now.get(id) : near.get(page).all[n]; };
  const list = (of) => [...of].map(([id, box]) => [...id.split("/").map(Number), box]);
  const place = ([l, t, r, b], { w, h }) => ({ left: `${l / w * 100}%`, top: `${t / h * 100}%`, width: `${(r - l) / w * 100}%`, height: `${(b - t) / h * 100}%` });

  function draw(page) {
    const p = near.get(page);
    if (!p?.all) return;
    const had = [...p.layer.children].indexOf(document.activeElement);
    if (p.layer.children.length !== p.all.length) {
      p.layer.replaceChildren(...p.all.map((_, n) => {
        const b = el("button", { type: "button", ariaLabel: `Picture ${n + 1} on page ${page + 1}. Arrow keys move it, plus and minus change its size, Delete removes it.` }, el("i", { className: "pdfv-end" })); // a place on the page
        b.addEventListener("focus", () => pick(`${page}/${n}`));
        hand(b, page, n);
        return b;
      }));
    }
    p.all.forEach((_, n) => {
      const b = p.layer.children[n], box = boxOf(page, n);
      b.hidden = !box;
      b.classList.toggle("pdfv-picked", picked === `${page}/${n}`);
      if (box) Object.assign(b.style, place(box, p.size));
    });
    if (had >= 0 && !p.layer.children[had]?.hidden) p.layer.children[had].focus({ preventScroll: true });
  }

  const bare = () => { const all = [...near.values()]; return all.length > 0 && all.every((p) => p.all?.length === 0); };
  function show() {
    near.forEach((_, page) => draw(page));
    removes.disabled = saving || !picked;
    undoes.disabled = saving || !before.length;
    saves.disabled = saving || Boolean(drawing) || !holds();
    leaves.disabled = saving;
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    said.textContent = saving ? "Saving…" : holds() ? `${now.size} picture${now.size === 1 ? "" : "s"} changed` : kept ? "Saved" : bare() ? "No picture here can be changed." : HOW;
    pages.inert = saving;
  }
  function pick(id) {
    if (picked === id) return;
    picked = id;
    show();
  }

  const letGo = (id) => ask({ do: "close", session: id }).catch(() => {}); // a draft that is gone is what was asked for
  const failed = (e, what) => { if (!closed) wrong.replaceChildren(el("c-notice", { failure: `${what} ${String(e)}` })); };

  // the pages drawn as they are to be; what is changed meanwhile is drawn after it
  async function follow() {
    if (drawing) return;
    let last = null;
    while (shifting && !closed && last !== now) {
      const want = drawing = last = now;
      show();
      try {
        const made = want.size ? (await ask({ do: "shift", pictures: list(want) })).session : null;
        if (closed || !shifting) { if (made) letGo(made); break; }
        const old = draft;
        draft = made;
        onDraft(draft);
        if (old) letGo(old);
      } catch (e) {
        if (closed || !shifting) break;
        // it cannot be: it and what was changed after it are taken back
        const at = before.indexOf(want);
        if (at >= 0) before = before.slice(0, at);
        if (at >= 0 || now === want) now = before.pop() ?? new Map();
        failed(e, "Not changed.");
      }
    }
    drawing = null;
    if (!closed && shifting) show();
  }
  function change(id, box) {
    before.push(now);
    kept = false;
    now = new Map(now).set(id, box);
    wrong.replaceChildren();
    show();
    follow();
  }
  function undo() {
    if (saving || !before.length) return;
    now = before.pop();
    wrong.replaceChildren();
    show();
    follow();
  }
  function remove() {
    if (saving || !picked) return;
    const id = picked;
    picked = null;
    change(id, null);
  }

  // `box` with its right bottom corner pulled, its shape kept
  function sized([l, t, r, b], wide, { w, h }) {
    const by = Math.max(LEAST / Math.min(r - l, b - t), Math.min(wide / (r - l), (w - l) / (r - l), (h - t) / (b - t)));
    return [l, t, l + (r - l) * by, t + (b - t) * by].map(round);
  }
  function slid([l, t, r, b], dx, dy, { w, h }) {
    const x = Math.max(-l, Math.min(dx, w - r)), y = Math.max(-t, Math.min(dy, h - b));
    return [l + x, t + y, r + x, b + y].map(round);
  }

  function hand(b, page, n) {
    const id = `${page}/${n}`;
    let down = null;
    b.addEventListener("pointerdown", (e) => {
      if (saving || !e.isPrimary || e.button !== 0) return;
      const was = picked === id;
      pick(id);
      b.focus({ preventScroll: true });
      // a finger on one that is not picked may be meant to scroll
      if (e.pointerType === "touch" && !was) return;
      const { size, layer } = near.get(page);
      down = { x: e.clientX, y: e.clientY, by: size.w / layer.clientWidth, box: boxOf(page, n), corner: e.target.className === "pdfv-end", over: null };
      b.setPointerCapture(e.pointerId);
    });
    b.addEventListener("pointermove", (e) => {
      if (!down || !e.isPrimary) return;
      const dx = (e.clientX - down.x) * down.by, dy = (e.clientY - down.y) * down.by, { size } = near.get(page), { box } = down;
      if (!down.over && Math.hypot(dx, dy) <= 3 * down.by) return;
      const wide = (box[2] - box[0]) * Math.max((box[2] - box[0] + dx) / (box[2] - box[0]), (box[3] - box[1] + dy) / (box[3] - box[1]));
      down.over = down.corner ? sized(box, wide, size) : slid(box, dx, dy, size);
      Object.assign(b.style, place(down.over, size));
    });
    const end = (e, keeps) => {
      if (!down || !e.isPrimary) return;
      const { over } = down;
      down = null;
      if (over && keeps) change(id, over); else draw(page);
    };
    b.addEventListener("pointerup", (e) => end(e, true));
    b.addEventListener("pointercancel", (e) => end(e, false));
    b.addEventListener("keydown", (e) => {
      const box = boxOf(page, n), { size } = near.get(page), step = e.shiftKey ? 1 : 10;
      const by = { ArrowRight: [step, 0], ArrowLeft: [-step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
      const grows = { "+": step, "=": step, "-": -step, "_": -step }[e.key];
      if (saving || !box || e.ctrlKey || e.metaKey || (!by && !grows && e.key !== "Delete" && e.key !== "Backspace")) return;
      e.preventDefault();
      e.stopPropagation();
      if (by || grows) {
        const to = by ? slid(box, ...by, size) : sized(box, box[2] - box[0] + grows, size);
        if (to.some((v, i) => Math.abs(v - box[i]) > 0.01)) change(id, to);
      } else {
        picked = id;
        remove();
      }
    });
  }

  const keys = (e) => {
    if (!shifting || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
  };
  root.addEventListener("keydown", keys);

  function load(box, page, size) {
    if (!shifting || near.has(page)) return;
    const layer = el("div", { className: "pdfv-lines pdfv-shift", role: "group", ariaLabel: `Pictures on page ${page + 1}` });
    const p = { layer, size, all: null };
    near.set(page, p);
    box.append(layer);
    ask({ do: "shiftable", page }).then((r) => {
      if (closed || near.get(page) !== p) return;
      p.all = r.pictures;
      show();
    }).catch((e) => failed(e, `The pictures of page ${page + 1} cannot be changed.`));
  }
  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
  }

  function open() {
    shifting = true;
    kept = false;
    wrong.replaceChildren();
    pages.parentElement.before(bars);
    show();
  }
  function clear() {
    now = new Map();
    before = [];
    picked = null;
    [...near.keys()].forEach(unload);
  }
  function stop() {
    shifting = saving = false;
    if (draft) { const old = draft; draft = null; onDraft(null); letGo(old); }
    clear();
    bars.remove();
    pages.inert = false;
    onDone();
  }
  // `then`: what the person goes on to
  function leave(then) {
    if (saving) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The pictures stay as they were when you last saved.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  async function save() {
    if (saving || drawing || !holds()) return;
    saving = true;
    wrong.replaceChildren();
    show();
    try {
      const { session, beside } = await ask({ do: "save", shift: list(now) });
      if (closed) return;
      const old = draft;
      draft = null;
      // the pictures as the file has them now
      clear();
      onSaved(session);
      if (old) letGo(old);
      kept = true;
      if (beside) wrong.replaceChildren(el("c-notice", { text: "Another device changed this file too. Both versions are kept in Files." }));
    } catch (e) { failed(e, "Not saved."); }
    saving = false;
    if (closed) return;
    show();
  }

  return { load, unload, open, holds, leave, close() {
    closed = true;
    if (draft) letGo(draft);
    root.removeEventListener("keydown", keys);
    bars.remove();
  } };
}
