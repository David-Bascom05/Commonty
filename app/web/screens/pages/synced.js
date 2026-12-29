// Synced blocks: lines that stand in several places and are the same in all of them. At the
// line they are made at they stand below it, as in a toggle; each other place is an editor
// of its own over those lines, in the page they are in. What is written in one place is in
// the others with the next read (pages.js draws every place a page's lines stand)
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import { editor } from "../../shared/editor/editor.js";
import { behind, depths } from "../../shared/editor/nest.js";
import { inPage, within } from "./within.js";

const NONE = ["page", "database", "synced", "columns", "file", "photo", "attach", "button"];

const words = (blocks) => blocks.map((b) => b.text ?? "").filter(Boolean).join("\n");

// what was copied to stand somewhere else too, until the lock
let copied = null;
window.addEventListener("commonty-locked", () => { copied = null; });

// `p`: what Pages lends: sendOf, hostOf, first(page) the page's lines as they are now,
// add(part), titleOf(page), open(page, block), menu, unsync(page, block), toast, fail
export function synced(p) {
  const nameOf = (b, mirror) => b.synced || `${mirror.id}/${b.id}`;

  function head(b, mirror, more) {
    const at = () => nameOf(more.now(), mirror), other = Boolean(b.synced) && b.synced !== "gone";
    const button = el("c-button", { className: "pinside syname", variant: "quiet", size: "tiny", icon: "again", label: b.synced === "gone" ? "The lines that stood here were deleted" : "Synced block", onclick: () => open(), onkeydown: (e) => {
      const to = { ArrowUp: -1, ArrowDown: 1 }[e.key];
      if (!to) return;
      e.preventDefault();
      const m = mirror, next = to > 0 && more.into?.() ? null : m.blocks[m.v.ed.near(m, m.blocks.indexOf(more.now()), to)];
      if (next) m.v.ed.focusAt(next.id, to < 0 ? "end" : 0);
    } });
    const open = () => p.menu(button, [
      ...(b.synced === "gone" ? [] : [{ label: "Copy and sync", icon: "copy", onpick: () => copy(at(), more.lines()).catch(p.fail) }]),
      ...(other ? [{ label: `Open "${p.titleOf(b.synced.split("/")[0])}"`, icon: "full", onpick: () => p.open(...at().split("/")) }] : []),
      ...(b.synced === "gone" ? [] : [{ label: other ? "Unsync" : "Unsync all", icon: "x", onpick: () => p.unsync(mirror.id, more.now().id) }]),
      { label: "Delete", icon: "trash", danger: true, onpick: () => more.drop() },
    ], { label: "Synced block" });
    return el("div", { className: "syhead" }, button);
  }
  async function copy(name, lines) {
    copied = { name, text: words(lines) || "Synced block" };
    try { await navigator.clipboard.writeText(copied.text); } catch { p.fail("Could not copy"); return; }
    p.toast("Copied. Paste it where it should stand too");
  }

  // the line the others stand below
  function own(b, mirror) {
    const now = () => mirror.blocks.find((x) => x.id === b.id) ?? b, lines = () => within(mirror.blocks, b.id)?.blocks ?? [];
    const row = el("div", { className: "blk psynced", dataset: { id: b.id } }, head(b, mirror, { now, lines, drop: () => mirror.v.ed.dropLine(now(), mirror) }));
    if (!lines().length) row.append(el("c-button", { className: "syadd", variant: "quiet", size: "tiny", icon: "plus", label: "Add a line", onclick: () => addIn(now(), mirror) }));
    return row;
  }
  function addIn(b, mirror) {
    const { ed } = mirror.v, d = depths(mirror.blocks)[mirror.blocks.indexOf(b)], nb = ed.addLine(mirror, mirror.blocks.indexOf(b) + 1, b);
    ed.setDepth(nb, d + 1);
    ed.redraw(mirror, nb.id, 0);
    return nb;
  }

  // a place that shows them: an editor over those lines
  function place(b, mirror) {
    const had = mirror.v.insets.get(b.id);
    if (had?.name === b.synced) { had.says(b, mirror); return had.row; }
    let now = b, on = mirror;
    const [page, line] = b.synced.split("/"), box = el("div", { className: "sybox" });
    const v = { insets: new Map(), base: 1, line, part: true };
    const row = el("div", { className: "blk psynced shows", dataset: { id: b.id } }, head(b, mirror, { now: () => now, lines: () => v.mirror?.blocks ?? [], into: () => { const f = v.mirror?.blocks[0]; if (f) v.ed.focusAt(f.id, 0); return Boolean(f); },
      drop: () => on.v.ed.takeOut(now, on) }), box);
    const says = (x, m) => { now = x; on = m; row.dataset.id = x.id; row.className = "blk psynced shows"; };
    const past = (to) => { const next = on.blocks[on.v.ed.near(on, on.blocks.indexOf(now), to)]; if (next) on.v.ed.focusAt(next.id, to < 0 ? "end" : 0); return Boolean(next); };
    v.title = box;
    const send = p.sendOf(page);
    v.send = (edit, was, apart) => { for (const e of inPage(edit, line, v.base)) send(e, was, apart); };
    const gone = () => { box.replaceChildren(el("p", { className: "empty", text: "The lines that stood here were deleted" })); v.ed = null; };
    // the page's lines, read anew: those of this place
    v.takes = (data) => {
      const w = within(data.blocks, line);
      if (!w) { gone(); return null; }
      v.base = w.base;
      return { ...data, blocks: w.blocks };
    };
    // one line at least to write in
    v.fill = () => { if (!v.mirror.blocks.length && !box.querySelector(".syadd")) box.append(el("c-button", { className: "syadd", variant: "quiet", size: "tiny", icon: "plus", label: "Add a line", onclick: () => { const nb = v.ed.addLine(v.mirror, 0); v.ed.focusAt(nb.id, 0); v.fill(); } }));
      else if (v.mirror.blocks.length) box.querySelector(".syadd")?.remove(); };
    const ready = p.first(page).then((data) => {
      const mine = data && v.takes(data);
      if (!mine) { if (!data) gone(); return; }
      v.mirror = { id: page, title: data.title ?? "", blocks: mine.blocks, drawn: data.drawn, v };
      const host = p.hostOf(v), acts = Object.defineProperties({}, Object.getOwnPropertyDescriptors(host.acts));
      for (const k of ["comment", "moveout", "synced", "template", "show", "history", "export", "address"]) delete acts[k];
      v.ed = editor({ ...host, acts, label: "Synced block", columns: false, leaves: false, kinds: (k) => !NONE.includes(k.type), above: () => past(-1), drawn: () => {} });
      v.ed.redraw(v.mirror);
      box.replaceChildren(v.ed.holder);
      box.addEventListener("keydown", (e) => {
        if (e.key !== "ArrowDown" || e.defaultPrevented || e.shiftKey || e.ctrlKey || e.metaKey || e.altKey || v.ed.cursor()?.block !== v.mirror.blocks.at(-1)?.id) return;
        if (past(1)) e.preventDefault();
      });
      v.fill();
      p.add(v);
    }).catch(p.fail);
    mirror.v.insets.set(b.id, { name: b.synced, row, says, ready, draw() {}, part: v });
    return row;
  }

  // inside another such place it is only named: nothing stands in itself
  const inside = (b) => el("div", { className: "blk psynced", dataset: { id: b.id } }, el("span", { className: "empty", text: "Synced block" }));

  return {
    row: (b, mirror) => (mirror.v.part ? inside(b) : b.synced === "gone" ? el("div", { className: "blk psynced", dataset: { id: b.id } }, head(b, mirror, { now: () => b, lines: () => [], drop: () => mirror.v.ed.takeOut(b, mirror) }))
      : b.synced ? place(b, mirror) : own(b, mirror)),
    // an empty line becomes one, with a line in it to write in
    start(b, mirror) {
      const { ed, send } = mirror.v, last = mirror.blocks.at(-1) === b;
      ed.sendText(b, "");
      Object.assign(b, { type: "synced", synced: "" });
      send({ do: "set_prop", block: b.id, key: "synced", value: "" });
      const nb = addIn(b, mirror);
      if (last) { const end = ed.addLine(mirror, mirror.blocks.length, b); ed.setDepth(end, b.depth ?? 0); ed.redraw(mirror, nb.id, 0); }
    },
    // a line, and what stands in it, goes into one
    around(b, mirror) {
      const { ed } = mirror.v, i = mirror.blocks.indexOf(b), lines = mirror.blocks.slice(i, behind(depths(mirror.blocks), i)), d = depths(mirror.blocks).slice(i, i + lines.length);
      const s = ed.addLine(mirror, i, b);
      ed.setDepth(s, d[0]);
      Object.assign(s, { type: "synced", synced: "" });
      mirror.v.send({ do: "set_prop", block: s.id, key: "synced", value: "" });
      lines.forEach((x, n) => ed.setDepth(x, Math.min(d[n] + 1, 8)));
      ed.redraw(mirror, b.id, "end");
    },
    // what was copied goes in where it is pasted; says whether it was that
    paste(text, into, mirror) {
      if (!copied || mirror.v.part || text.replace(/\r\n?/g, "\n") !== copied.text) return false;
      const { ed } = mirror.v, bare = into && into.type === "text" && !into.text;
      const b = bare ? into : ed.addLine(mirror, into ? mirror.blocks.indexOf(into) + 1 : mirror.blocks.length, into);
      if (!bare && into) ed.setDepth(b, into.depth ?? 0);
      Object.assign(b, { type: "synced", synced: copied.name });
      mirror.v.send({ do: "set_prop", block: b.id, key: "synced", value: copied.name });
      ed.redraw(mirror, null, 0);
      if (mirror.blocks.at(-1) === b) ed.atEnd(); else mirror.v.ed.focusAt(mirror.blocks[mirror.blocks.indexOf(b) + 1].id, 0);
      return true;
    },
  };
}
