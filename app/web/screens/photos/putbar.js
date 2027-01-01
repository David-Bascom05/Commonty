// Words, stickers and covers in the editor's Markup (docs/design/photos.md,
// Markup: the spec): their pictures, drawn by the device as the export draws
// them, and the tools of what is picked. The tools are pieces.js's, the same
// as a collage's; the sums are put.js's.
"use strict";

import "../../kit/tabs.js";
import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import { colourChip, newPieceId, orderTools, pieceDrawn, stickerStrip, stickerTools, wordsTools } from "./pieces.js";
import { drawnAs, faceOf, forgetDrawn, sizeOf } from "./put.js";

const MOST = 40; // pictures held, each as large as it is seen
const held = new Map(); // what it looks like -> { img, box, size, side }
const last = new Map(); // a mark -> what it looked like when it was last drawn
const asked = new Set();
let opening = 0; // another once the editor is left: what comes late is not kept
export function letPutGo() { held.clear(); last.clear(); asked.clear(); forgetDrawn(); covers = []; coverKey = ""; coverAsked = null; opening++; }

const picture = async (src) => { const img = el("img", { alt: "", src }); await img.decode(); return img; };

// one on the canvas, where the picture is W by H; `then` once it is drawn anew
export function paintPut(g, m, W, H, then) {
  const face = faceOf(m), size = sizeOf(m), side = Math.min(8192, Math.max(1, Math.round(W)));
  let l = held.get(face);
  // as sharp as it is seen: another only where it would be larger, or much smaller
  const fits = l && l.size * l.side >= size * side * 0.999 && l.size * l.side <= size * side * 2.5;
  if (!fits && !asked.has(face)) {
    const mine = opening;
    asked.add(face);
    pieceDrawn({ id: "x", ...m }, side).then(async (d) => {
      const img = d.src ? await picture(d.src) : null;
      if (mine !== opening) return;
      if (held.size >= MOST) held.delete(held.keys().next().value);
      held.set(face, { img, box: d, size, side });
      drawnAs(face, { l: d.left / side, t: d.top / side, w: d.width / side, h: d.height / side, size });
    }).catch((e) => { if (mine === opening) fail(e); }).finally(() => { if (mine === opening) { asked.delete(face); then(); } });
  }
  // (until then as it was: no blink between two letters)
  l ??= held.get(last.get(m.id));
  if (l === held.get(face) && l) last.set(m.id, face);
  if (!l?.img) return;
  const k = (size * W) / (l.size * l.side);
  g.save();
  g.translate(m.at.x * W, m.at.y * H);
  g.rotate(((m.at.turn ?? 0) * Math.PI) / 180);
  g.globalAlpha = 1; // its own is in its picture
  g.drawImage(l.img, l.box.left * k, l.box.top * k, l.box.width * k, l.box.height * k);
  g.restore();
}

// --- covers: one of a colour is that; one that looks like what is round it is
// the device's (photos-render, put.rs), one question at a time, the newest next
let covers = [], coverKey = "", coverAsked = null;
export function paintCovers(g, id, recipe, all, W, H, then) {
  const plain = all.filter((m) => m.kind === "cover" && !m.color), key = JSON.stringify([id, { ...recipe, markup: all.filter((m) => m.kind === "cover" || m.kind === "blur") }]);
  if (!plain.length) covers = [];
  else if (key !== coverKey && !coverAsked) {
    const mine = opening;
    coverAsked = key;
    invoke("photos", { action: { do: "markCovers", id, recipe: JSON.parse(key)[1] } }).then(async (c) => {
      const imgs = await Promise.all(c.covers.map((png) => picture(`data:image/png;base64,${png}`)));
      if (mine === opening) covers = imgs;
    }).catch((e) => { if (mine === opening) fail(e); }).finally(() => { if (mine !== opening) return; coverKey = coverAsked; coverAsked = null; then(); });
  }
  for (const m of all) {
    if (m.kind !== "cover") continue;
    // every pixel it touches, as the export has it
    const x = Math.floor(m.rect.x * W), y = Math.floor(m.rect.y * H), w = Math.ceil((m.rect.x + m.rect.w) * W) - x, h = Math.ceil((m.rect.y + m.rect.h) * H) - y;
    const img = m.color ? null : covers[plain.indexOf(m)];
    g.globalAlpha = 1;
    g.fillStyle = m.color ?? "#808080"; // until what is round it is known
    g.fillRect(x, y, w, h);
    if (img && w > 0 && h > 0) { g.imageSmoothingQuality = "high"; g.drawImage(img, x, y, w, h); }
  }
}

// --- the tools
// words written on the photo, as words with a style: they stay where they are
// (the font's own: its middle is 0.36 of its size over the line they stand on)
export function asWords(m, wide, size) {
  if (m.kind !== "text") return m;
  const { at, text, color, opacity, size: s, locked } = m;
  return { id: newPieceId(), kind: "words", at: { x: at.x + wide(m) / 2, y: at.y - (s * 0.3625 * size.w) / size.h }, text, font: "public-sans", weight: 700, size: s, color, align: "left", line: 1.2, ...(opacity === undefined ? {} : { opacity }), ...(locked ? { locked } : {}) };
}
export const newSticker = (s) => ({ id: newPieceId(), kind: "sticker", at: { x: 0.5, y: 0.5, w: s.tall > 1 ? 0.25 / s.tall : 0.25 }, ...s });
export const another = (m) => ({ ...structuredClone(m), ...(m.id ? { id: newPieceId() } : {}) });

// What else is offered while Cover is in hand, each a line here:
// `offer({ ed, add })` gives an element, or null where this photo has nothing
// to offer, or a promise of either. `add(marks, from)` puts several on as one
// step to undo; `from` is the edit their places are of, if not the one now.
export const COVER_OFFERS = [async (to) => (await import("./covertext.js")).offer(to)];

// the row under the tools: for what is picked, else for the tool in hand.
// `it`: { now(), set(f, step), order(by), copy(), put(mark), add, ed, cover }
export function putRow(it) {
  const row = el("div", { className: "ph-mk-more", role: "toolbar", ariaLabel: "More", hidden: true });
  let shown = "", asked = null; // the offers last asked for
  const coverTools = () => {
    const get = () => it.now() ?? it.cover, set = (color, step) => { it.cover.color = color; if (it.now()) it.set((m) => { if (color) m.color = color; else delete m.color; }, step); };
    const color = get().color ?? null;
    const tabs = el("c-tabs", { ariaLabel: "Cover", tabs: [{ key: "like", label: "Blend in" }, { key: "solid", label: "Colour" }], active: color ? "solid" : "like" });
    tabs.addEventListener("change", (e) => { set(e.detail === "solid" ? "#1B2420" : null, true); draw(true); });
    return [tabs, color && colourChip({ label: "Colour", color, oninput: (c) => set(c.slice(0, 7), false), onchange: () => set(get().color, true) })];
  };
  const draw = (anew = false) => {
    const m = it.now(), kind = m?.kind === "text" ? "words" : m?.kind, key = m ? `${it.at()} ${kind} ${Boolean(m.locked)}` : it.tool();
    if (key === shown && !anew) return;
    shown = key;
    const has = { get: it.now, set: it.set, wrong: fail, again: () => draw(true) };
    const own = m ? (kind === "words" ? wordsTools({ ...has, get: it.words }).filter((x) => !x.classList?.contains("pc-chip")) : kind === "sticker" ? stickerTools(has) : kind === "cover" ? coverTools() : [])
      : it.tool() === "sticker" ? stickerStrip({ wrong: fail, put: (s) => it.put(newSticker(s)) }) : it.tool() === "cover" ? coverTools() : [];
    row.replaceChildren(...own.filter(Boolean), ...(m ? orderTools({ ...has, copy: it.copy, order: it.order, mirror: kind === "sticker", keys: false }) : []));
    if (!m && it.tool() === "cover") {
      const turn = (asked = {});
      for (const offer of COVER_OFFERS) Promise.resolve().then(() => offer({ ed: it.ed, add: it.add })).then((x) => { if (x && turn === asked && shown === key) row.append(x); }, fail);
    }
    const empty = !row.childElementCount;
    if (!empty || !row.hidden) { row.hidden = empty; it.room(); }
  };
  return { row, draw };
}
