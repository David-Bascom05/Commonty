// Links on a PDF's pages: the person drags where one is to be and says where it
// goes, a page of the PDF or an address. The links it has are shown, and can be
// moved, changed and taken off.
//
//   pdfLinks(root, pages, { ask, sizes, onSaved, onDone })
//     ->  { load(box, page, size), unload(page), open(), holds(), leave(then), close() }
//
// - ask, load, unload: as in marks.js
// - sizes(): the pages' sizes, one for each
// - onSaved(session): the PDF saved
// - onDone(says): the person goes back to reading; says: what was done, if anything
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import "../../kit/select.js";
import { addressOf } from "./parts.js";

const SIZE = [120, 16];    // how large a click makes one, in points
const LEAST = 4;           // the sides of a link, in points, as `linked.rs` has it
const MOVED = 4;           // the window's pixels a pointer goes before it draws or moves
const click = matchMedia("(pointer: coarse)").matches ? "tap" : "click";
const HOW = `Drag over what is to be a link, or ${click} a link to change it.`;
const round = (v) => Math.round(v * 100) / 100;

export function pdfLinks(root, pages, { ask, sizes, onSaved, onDone }) {
  const near = new Map();    // page near the screen -> { layer, size, over, moves }
  const there = new Map();   // the links the PDF has, read with their page: id -> { id, at, page, box, to }
  // what is new, changed (id -> the link as it is to be) or taken off (id -> null). A value; undo is the one before
  let now = new Map();
  let before = [];
  let picked = null;         // an id
  let count = 0;
  let linking = false;
  let saving = false;
  let closed = false;
  let asking = null;         // the popup that asks where a link goes

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", () => leave());
  const saves = button("Save", save, "primary");
  const changes = button("Change", () => { const l = all().find((o) => o.id === picked); if (l) describe(l); });
  const deletes = button("Delete", remove);
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Links" }), said,
      el("span", { className: "pdfv-acts" }, changes, deletes, undoes, leaves, saves)), wrong);

  const holds = () => now.size > 0;
  const all = () => [...[...there.values()].filter((l) => !now.has(l.id)), ...[...now.values()].filter(Boolean)];
  const goes = ({ to }) => to.address ?? `Page ${to.page + 1}`;
  const place = ([l, t, r, b], { w, h }) => `left:${l / w * 100}%;top:${t / h * 100}%;width:${(r - l) / w * 100}%;height:${(b - t) / h * 100}%`;

  function draw(page) {
    const p = near.get(page);
    if (!p) return;
    const focused = p.layer.contains(document.activeElement) && document.activeElement !== p.layer;
    p.layer.replaceChildren(...all().filter((l) => l.page === page).map((l) => el("i", { className: "pdfv-field pdfv-link", role: "button", tabIndex: 0, ariaPressed: String(l.id === picked), dataset: { id: l.id },
      ariaLabel: `Link to ${goes(l)}`, title: goes(l), style: place(l.id === picked && p.over ? p.over : l.box, p.size) }, l.id === picked ? el("b", { className: "pdfv-end" }) : null)),
    ...(p.over && !p.moves ? [el("i", { className: "pdfv-field pdfv-link", style: place(p.over, p.size) })] : []));
    if (focused) (p.layer.querySelector('[aria-pressed="true"]') ?? p.layer).focus({ preventScroll: true });
  }

  function show() {
    near.forEach((_, page) => draw(page));
    undoes.disabled = saving || !before.length;
    saves.disabled = saving || !holds();
    leaves.disabled = deletes.disabled = changes.disabled = saving;
    deletes.hidden = changes.hidden = !picked;
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    const l = all().find((o) => o.id === picked), n = now.size;
    said.textContent = saving ? "Saving…" : l ? goes(l) : n ? `${n} link${n === 1 ? "" : "s"} changed` : HOW;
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
  const put = (l) => change(new Map(now).set(l.id, l), l.id);
  function remove() {
    if (saving || !picked) return;
    const next = new Map(now);
    if (there.has(picked)) next.set(picked, null); else next.delete(picked);
    change(next);
  }

  // asks where a link goes; one that is new is on the page only then
  function describe(l) {
    const of = sizes().length;
    const kind = el("c-select", { label: "Goes to", options: [{ value: "address", label: "An address" }, { value: "page", label: "A page of this PDF" }], value: l.to?.page === undefined ? "address" : "page" });
    const shown = l.to?.address?.replace(/^mailto:/i, "") ?? "";
    const address = el("c-field", { label: "Web or mail address", value: shown, placeholder: "https://example.org", maxlength: 2048 });
    const page = el("c-field", { label: `Page, 1 to ${of}`, value: l.to?.page === undefined ? "" : String(l.to.page + 1), maxlength: 6 });
    const which = () => { page.hidden = kind.value !== "page"; address.hidden = !page.hidden; };
    kind.addEventListener("change", which);
    which();
    const done = () => {
      let to;
      if (kind.value === "page") {
        const n = /^\d+$/.test(page.value.trim()) ? Number(page.value) : 0;
        if (n < 1 || n > of) { page.error = `Write a number from 1 to ${of}.`; page.focus(); return; }
        // how far down the page it went stays, where it is the same page
        to = l.to?.page === n - 1 ? l.to : { page: n - 1 };
      } else {
        const is = addressOf(address.value);
        if (!is) { address.error = "Write a web address or a mail address."; address.focus(); return; }
        // one that was not touched stays as the PDF writes it
        to = l.to?.address && address.value === shown ? l.to : { address: is };
      }
      asking.close();
      put({ ...l, to });
      near.get(l.page)?.layer.querySelector('[aria-pressed="true"]')?.focus({ preventScroll: true });
    };
    for (const f of [address, page]) f.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); done(); } });
    asking = popup({ title: l.to ? "Change this link" : "New link", className: "small", onclose: () => { asking = null; show(); }, body: el("div", { className: "pdfv-ask" }, kind, address, page),
      foot: [button("Cancel", () => asking.close()), button(l.to ? "Change" : "Add", done, "primary")] });
    (page.hidden ? address : page).focus();
  }

  function begin(page, box) {
    picked = null;
    describe({ id: `new${++count}`, page, box: box.map(round), to: null });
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
      const hit = all().find((l) => l.id === e.target.closest("[data-id]")?.dataset.id);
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
        const [wide, tall] = SIZE;
        begin(page, moved([0, 0, Math.min(wide, w), Math.min(tall, h)], from[0], from[1] - tall / 2, size));
      }
    });
    layer.addEventListener("pointercancel", () => { end(); draw(page); });
    layer.addEventListener("keydown", (e) => {
      if (saving) return;
      const by = { ArrowRight: [1, 0], ArrowLeft: [-1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      const id = e.target.dataset?.id, f = all().find((o) => o.id === id);
      if ((e.key === "Enter" || e.key === " ") && id) pick(id === picked ? null : id);
      else if (e.key === "Enter" && e.target === layer) {
        const [wide, tall] = SIZE;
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
    if (!linking || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
    else if ((e.key === "Delete" || e.key === "Backspace") && picked) { e.preventDefault(); remove(); }
  };
  root.addEventListener("keydown", keys);

  function load(box, page, size) {
    if (!linking || near.has(page)) return;
    const layer = el("div", { className: "pdfv-make", role: "group", tabIndex: 0,
      ariaLabel: `Page ${page + 1}. Enter puts a link on it. Arrow keys move one, with Shift they make it larger or smaller.` });
    const p = { layer, size, over: null, moves: false };
    near.set(page, p);
    box.append(layer);
    hand(page, p);
    draw(page);
    ask({ do: "links", page }).then(({ links }) => {
      if (closed || near.get(page) !== p) return;
      links.forEach((l, at) => { const id = `of${page} ${at}`; if (!there.has(id)) there.set(id, { id, at, page, box: l.box, to: l.address ? { address: l.address } : { page: l.page, down: l.down } }); });
      draw(page);
    }).catch((e) => { if (!closed && near.get(page) === p) wrong.replaceChildren(el("c-notice", { failure: e })); });
  }

  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
  }

  function open() {
    linking = true;
    wrong.replaceChildren();
    pages.parentElement.before(bars);
    show();
  }

  function stop(says = null) {
    linking = saving = false;
    now = new Map();
    before = [];
    picked = null;
    there.clear();
    [...near.keys()].forEach(unload);
    bars.remove();
    pages.inert = false;
    onDone(says);
  }

  // `then`: what the person goes on to
  function leave(then) {
    if (saving) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The links stay as they were when you last saved.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  async function save() {
    if (saving || !holds()) return;
    saving = true;
    picked = null;
    wrong.replaceChildren();
    show();
    // of a link the PDF has, only what is different
    const told = [...now].map(([id, l]) => {
      const was = there.get(id);
      if (!was) return { page: l.page, box: l.box, to: l.to };
      const which = { page: was.page, at: was.at };
      if (!l) return { ...which, off: true };
      return { ...which, ...(l.box === was.box ? {} : { box: l.box }), ...(l.to === was.to ? {} : { to: l.to }) };
    });
    try {
      const { session, beside } = await ask({ do: "save", links: told });
      if (closed) return;
      stop(`Saved.${beside ? " Another device changed this file too. Both versions are kept in Files." : ""}`);
      onSaved(session);
    } catch (e) {
      if (closed) return;
      saving = false;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
      show();
    }
  }

  return { load, unload, open, holds, leave, close() { closed = true; asking?.close(); root.removeEventListener("keydown", keys); bars.remove(); } };
}
