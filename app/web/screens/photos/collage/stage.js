// A collage's page on the screen, and a hand on it: a photo moved within its
// place, or out of it to change places with another; the lines between photos;
// words and stickers moved, turned and sized; the same for a page of loose
// photos. Every photo is an element of its own, moved by its style alone, so a
// drag is one frame behind the finger; what is under and over the photos is
// drawn by the device, with the pixels a file of it has.
"use strict";

import { el } from "../../../kit/dom.js";
import { cells, lines, dragged, sides, viewBox, viewed } from "./cells.js";
import { pieceDrawn } from "../pieces.js";
import { ask } from "./ask.js";

const FAR = 5; // px a press may move and still be a press
const NEAR = 7; // px from a line it snaps to
const SIZES = [240, 480, 960, 1600, 2560];
const HANDS = 6; // pictures asked for at once

// pictures of photos as they are edited here, by how large they are needed
const had = new Map();
let waits = [], busy = 0;
const keyOf = (t, long) => `${t.kept ?? t.photo} ${long} ${t.edit ? JSON.stringify(t.edit) : ""}`;
function photo(t, long) {
  const key = keyOf(t, long);
  if (had.has(key)) { const v = had.get(key); had.delete(key); had.set(key, v); return v; }
  const one = { now: null, wait: null };
  one.wait = new Promise((done, wrong) => { waits.push({ t, long, done: (s) => { one.now = s; done(s); }, wrong: (e) => { had.delete(key); wrong(e); } }); });
  had.set(key, one);
  // (a page of 200 at two sizes)
  if (had.size > 500) had.delete(had.keys().next().value);
  next();
  return one;
}
function next() {
  while (busy < HANDS && waits.length) {
    // the small ones first: every photo is there at once, then sharp
    const i = waits.reduce((m, w, k) => (w.long < waits[m].long ? k : m), 0), [w] = waits.splice(i, 1);
    busy++;
    ask({ do: "collagePhoto", tile: w.t, long: w.long }).then((r) => w.done(`data:image/jpeg;base64,${r.jpeg}`), w.wrong).finally(() => { busy--; next(); });
  }
}
export function forgetPhotos() { had.clear(); waits = []; }

// `it`: model.js. `page()` the page shown, `pick(what)` told what was pressed,
// `room()` what the stage leaves free
export function stage(it, { page, pick, edit, wrong, room }) {
  const ground = el("img", { className: "co-ground", alt: "", draggable: false });
  const under = el("div", { className: "co-layer" }), marks = el("div", { className: "co-marks" });
  const sheet = el("div", { className: "co-page" }, ground, under, marks);
  const root = el("div", { className: "co-stage", tabIndex: 0, ariaLabel: "Collage" }, sheet);
  const tiles = new Map(), things = new Map();
  let side = 1, w = 1, h = 1, all = [], picked = null, grounds = "", hover = null;
  const aspect = () => it.now.size.w / it.now.size.h;
  const dpr = () => Math.min(3, devicePixelRatio || 1);
  const pieceOf = (id) => page().pieces.find((p) => p.id === id);
  const tileOf = (id) => page().tiles.find((t) => t.id === id);

  function fit() {
    const r = root.getBoundingClientRect(), m = room(), a = aspect();
    const bw = Math.max(60, r.width - m.l - m.r), bh = Math.max(60, r.height - m.t - m.b);
    w = Math.round(Math.min(bw, bh * a));
    h = Math.round(w / a);
    side = Math.min(w, h);
    // (each by itself: its ground is a style of it too)
    Object.assign(sheet.style, { left: `${Math.round(m.l + (bw - w) / 2)}px`, top: `${Math.round(m.t + (bh - h) / 2)}px`, width: `${w}px`, height: `${h}px` });
    draw();
  }

  const frameOf = (p, t) => t.frame ?? (p.free ? null : p.areas.find((a) => a.frame && a.tree && has(a.tree, t.id))?.frame) ?? null;
  const has = (n, id) => (typeof n === "string" ? n === id : n.parts.some((p) => has(p.node, id)));

  // one photo where it is now
  function place(c) {
    const p = page(), t = tileOf(c.tile);
    if (!t) return;
    let e = tiles.get(c.tile);
    if (!e) {
      e = el("div", { className: "co-tile", dataset: { tile: c.tile } }, el("div", {}, el("img", { alt: "", draggable: false })), el("i"));
      tiles.set(c.tile, e);
      under.append(e);
    }
    const [box, rim] = e.children, img = box.firstChild;
    let [x, y, tw, th] = [c.x * side, c.y * side, c.w * side, c.h * side];
    if (!c.turn) { const [l, u] = [Math.round(x), Math.round(y)]; [tw, th, x, y] = [Math.max(1, Math.round(x + tw) - l), Math.max(1, Math.round(y + th) - u), l, u]; }
    const f = frameOf(p, t), s = Math.min(tw, th), fw = f ? Math.round(f.width * s) : 0, ff = f ? Math.round(Math.max(f.foot ?? 0, f.width) * s) : 0;
    const iw = Math.max(1, tw - 2 * fw), ih = Math.max(1, th - fw - ff), v = viewBox(t, iw, ih);
    const round = Math.min(c.round * side, s / 2);
    e.style.cssText = `width:${tw}px;height:${th}px;transform:translate(${x}px,${y}px) rotate(${c.turn}deg);border-radius:${round}px;z-index:${zOf(t.z ?? 0, 0)}`;
    e.style.background = f ? f.color : "";
    e.style.boxShadow = f?.shadow ? `0 ${side * 0.008}px ${side * 0.03}px rgba(0, 0, 0, .34)` : "";
    box.style.cssText = `left:${fw}px;top:${fw}px;width:${iw}px;height:${ih}px;border-radius:${Math.max(0, round - fw)}px`;
    const [pw, ph] = [iw / v.w, ih / v.h];
    img.style.cssText = `width:${pw}px;height:${ph}px;transform:translate(${-v.x * pw}px,${-v.y * ph}px)`;
    const b = p.border;
    rim.style.cssText = b?.width ? `border-radius:${round}px;box-shadow:inset 0 0 0 ${b.width * side}px ${b.color}` : "";
    e.ariaLabel = "Photo";
    // as large as it is shown, once what is in hand is let go
    const need = Math.max(pw, ph) * dpr(), long = SIZES.find((n) => n >= need * 0.9) ?? SIZES.at(-1);
    show(e, img, t, e.dataset.long && hand ? Number(e.dataset.long) : long);
  }
  function show(e, img, t, long) {
    const key = keyOf(t, long);
    if (e.now === key) return;
    e.now = key;
    e.dataset.long = long;
    const put = (src) => { if (e.now === key || !img.src) Object.assign(img, { src }); e.classList.remove("waits"); };
    const sharp = photo(t, long);
    if (sharp.now) { put(sharp.now); return; }
    sharp.wait.then(put, (x) => { if (e.now === key) { e.classList.add("lost"); wrong(x); } });
    // what is there of it meanwhile
    const less = SIZES.map((n) => had.get(keyOf(t, n))?.now).filter(Boolean).at(-1);
    if (less) { Object.assign(img, { src: less }); return; }
    if (!img.src) e.classList.add("waits");
    if (long > SIZES[0]) photo(t, SIZES[0]).wait.then((src) => { if (e.now === key && !sharp.now) { Object.assign(img, { src }); e.classList.remove("waits"); } }, () => { /* the large one says so */ });
  }

  // which lies over which: loose photos and pieces share one order
  const zOf = (z, piece) => {
    const p = page(), order = [...new Set([...(p.free ? p.tiles.map((t) => t.z ?? 0) : []), ...p.pieces.map((x) => x.z ?? 0)])].sort((a, b) => a - b);
    return p.free || piece ? 2 + order.indexOf(z) * 2 + piece : 1;
  };

  function piece(x) {
    let e = things.get(x.id);
    if (!e) { e = el("div", { className: "co-thing", dataset: { piece: x.id } }, el("img", { alt: "", draggable: false })); things.set(x.id, e); under.append(e); }
    e.style.zIndex = zOf(x.z ?? 0, 1);
    const img = e.firstChild, px = Math.round(side * dpr()), turn = x.at.turn ?? 0;
    e.style.transform = `translate(${x.at.x * w}px,${x.at.y * h}px) rotate(${turn}deg) scale(${e.size ? grown(x) / e.size : 1})`;
    // while it is sized the picture it has is drawn larger; then drawn anew
    if (hand?.sizing === x.id && e.size) return;
    const n = (e.turn_ = (e.turn_ ?? 0) + 1), size = grown(x);
    pieceDrawn(x, px).then((d) => {
      if (n !== e.turn_ || !e.isConnected) return;
      const k = side / px;
      e.size = size;
      Object.assign(img, { src: d.src || "data:," });
      img.hidden = !d.src;
      e.style.transform = `translate(${x.at.x * w}px,${x.at.y * h}px) rotate(${turn}deg)`;
      e.box = { l: d.left * k, t: d.top * k, w: d.width * k, h: d.height * k };
      img.style.cssText = `left:${e.box.l}px;top:${e.box.t}px;width:${e.box.w}px;height:${e.box.h}px`;
      e.ariaLabel = x.kind === "words" ? x.text : x.kind === "month" ? "Calendar" : "Sticker";
      marked();
    }, wrong);
  }
  // how large a piece is, whatever it is
  const grown = (x) => (x.kind === "words" ? x.size : x.at.w);

  let groundTurn = 0;
  async function lie() {
    const p = page(), g = p.ground, of = g.kind === "photo" ? p.tiles.find((t) => t.id === g.tile) ?? p.tiles[0] : null;
    const key = JSON.stringify([g, of?.photo, of?.edit, w, h, p.id]);
    if (key === grounds) return;
    grounds = key;
    const n = ++groundTurn;
    sheet.style.background = g.kind === "color" ? g.color : g.kind === "fade" ? `linear-gradient(${180 + (g.turn ?? 0)}deg, ${g.from}, ${g.to})` : "";
    if (g.kind === "color" || g.kind === "fade") { ground.hidden = true; return; }
    const k = Math.min(dpr(), 2000 / Math.max(w, h));
    const d = await ask({ do: "collageGround", page: p, width: Math.round(w * k), height: Math.round(h * k) }).catch((e) => { grounds = ""; if (n === groundTurn) wrong(e); });
    if (!d || n !== groundTurn) return;
    Object.assign(ground, { src: `data:image/jpeg;base64,${d.jpeg}` });
    ground.hidden = false;
  }

  function draw() {
    const p = page();
    all = cells(p, aspect());
    const there = new Set(all.map((c) => c.tile)), set = new Set(p.pieces.map((x) => x.id));
    for (const [id, e] of tiles) if (!there.has(id)) { e.remove(); tiles.delete(id); }
    for (const [id, e] of things) if (!set.has(id)) { e.remove(); things.delete(id); }
    for (const c of all) place(c);
    for (const x of p.pieces) piece(x);
    if (picked && !(picked.tile ? there.has(picked.tile) : set.has(picked.piece))) { picked = null; pick(null); }
    sheet.classList.toggle("empty", !p.tiles.length && !p.pieces.length);
    lie();
    marked();
  }

  // ---- what is picked, its handle, the lines ----
  function marked(guides = []) {
    const out = guides.map((g) => el("i", { className: "co-guide", style: g }));
    if (hover) out.push(el("i", { className: "co-line on", style: lineStyle(hover) }));
    const box = picked && boxOf(picked);
    if (box) {
      const loose = picked.piece || page().free, locked = (picked.piece ? pieceOf(picked.piece) : tileOf(picked.tile))?.locked;
      const o = el("div", { className: "co-picked", style: `left:${box.x}px;top:${box.y}px;width:${box.w}px;height:${box.h}px;transform:rotate(${box.turn}deg)` });
      if (loose && !locked) o.append(el("i", { className: "co-handle" }));
      out.push(o);
    }
    marks.replaceChildren(...out);
  }
  // where a picked thing is on the page, in px before it is turned
  function boxOf({ tile, piece: id }) {
    if (tile) { const c = all.find((x) => x.tile === tile); return c && { x: c.x * side, y: c.y * side, w: c.w * side, h: c.h * side, turn: c.turn }; }
    const x = pieceOf(id), e = things.get(id);
    if (!x || !e?.box) return null;
    // (sized round its middle, which is where it is)
    const k = grown(x) / (e.size || 1), turn = x.at.turn ?? 0, mx = x.at.x * w, my = x.at.y * h, a = (turn * Math.PI) / 180;
    const cx = (e.box.l + e.box.w / 2) * k, cy = (e.box.t + e.box.h / 2) * k, bw = e.box.w * k, bh = e.box.h * k;
    return { x: mx + cx * Math.cos(a) - cy * Math.sin(a) - bw / 2, y: my + cx * Math.sin(a) + cy * Math.cos(a) - bh / 2, w: bw, h: bh, turn };
  }
  const lineStyle = (l) => (l.across ? `left:${l.x * side - 2}px;top:${l.y * side}px;width:4px;height:${l.h * side}px` : `left:${l.x * side}px;top:${l.y * side - 2}px;width:${l.w * side}px;height:4px`);

  // ---- a hand on it ----
  let hand = null;
  const fingers = new Map();
  const at = (e) => { const r = sheet.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
  const inBox = (q, b, more = 0) => {
    if (!b) return false;
    const a = (-b.turn * Math.PI) / 180, dx = q.x - b.x - b.w / 2, dy = q.y - b.y - b.h / 2;
    return Math.abs(dx * Math.cos(a) - dy * Math.sin(a)) <= b.w / 2 + more && Math.abs(dx * Math.sin(a) + dy * Math.cos(a)) <= b.h / 2 + more;
  };
  const px = (c) => ({ x: c.x * side, y: c.y * side, w: c.w * side, h: c.h * side, turn: c.turn });
  const lineAt = (q, near) => lines(page(), aspect()).filter((l) => (l.across ? Math.abs(q.x - l.x * side) <= near && q.y >= l.y * side && q.y <= (l.y + l.h) * side : Math.abs(q.y - l.y * side) <= near && q.x >= l.x * side && q.x <= (l.x + l.w) * side))
    .sort((a, b) => (a.across ? Math.abs(q.x - a.x * side) : Math.abs(q.y - a.y * side)) - (b.across ? Math.abs(q.x - b.x * side) : Math.abs(q.y - b.y * side)))[0];
  // the top one there: what is picked already goes first
  function thingAt(q, touch) {
    const more = touch ? 8 : 2, p = page();
    if (picked?.piece && inBox(q, boxOf(picked), more)) return picked;
    const order = [...p.pieces.map((x) => ({ piece: x.id, z: zOf(x.z ?? 0, 1) })), ...all.map((c, i) => ({ tile: c.tile, z: p.free ? zOf(tileOf(c.tile)?.z ?? 0, 0) : i / 1e4 }))].sort((a, b) => b.z - a.z);
    const t = order.find((o) => inBox(q, boxOf(o), o.piece ? more : 0) && (o.piece ? hitsInk(o.piece, q) : true));
    return t ? (t.piece ? { piece: t.piece } : { tile: t.tile }) : null;
  }
  // a large thing with little in it lets a press through to the photo under
  // it unless it is small enough to be meant
  const hitsInk = (id, q) => { const x = pieceOf(id), b = boxOf({ piece: id }); return !x?.locked && (b.w * b.h < w * h * 0.5 || inBox(q, { ...b, x: b.x + b.w * 0.1, y: b.y + b.h * 0.1, w: b.w * 0.8, h: b.h * 0.8 })); };
  const handleAt = (q, touch) => {
    const b = picked && (picked.piece || page().free) ? boxOf(picked) : null;
    if (!b || (picked.piece ? pieceOf(picked.piece) : tileOf(picked.tile))?.locked) return null;
    const a = (b.turn * Math.PI) / 180, mx = b.x + b.w / 2, my = b.y + b.h / 2, hx = mx + (b.w / 2) * Math.cos(a) - (b.h / 2) * Math.sin(a), hy = my + (b.w / 2) * Math.sin(a) + (b.h / 2) * Math.cos(a);
    return Math.hypot(q.x - hx, q.y - hy) <= (touch ? 24 : 13) ? { mx, my } : null;
  };

  const pick_ = (what) => { const same = JSON.stringify(what) === JSON.stringify(picked); picked = what; marked(); if (!same) pick(what); return same; };
  const where = (what) => (what.piece ? pieceOf(what.piece) : tileOf(what.tile));
  const set = (what, f) => it.set((c) => { const p = c.pages.find((x) => x.id === page().id); f(what.piece ? p.pieces.find((x) => x.id === what.piece) : p.tiles.find((x) => x.id === what.tile), p); }, false);

  // loose things snap to the page's middle and edges
  function snapped(what, x, y) {
    const b = boxOf(what), out = [];
    if (!b) return [x, y, out];
    const xs = [[w / 2, 0], [0, b.w / 2], [w, -b.w / 2]], ys = [[h / 2, 0], [0, b.h / 2], [h, -b.h / 2]];
    if (!(b.turn % 180)) { for (const [l, o] of xs) if (Math.abs(x - l - o) < NEAR) { x = l + o; out.push(`left:${l}px;top:0;width:1px;height:100%`); break; } }
    else if (Math.abs(x - w / 2) < NEAR) { x = w / 2; out.push("left:50%;top:0;width:1px;height:100%"); }
    if (!(b.turn % 180)) { for (const [l, o] of ys) if (Math.abs(y - l - o) < NEAR) { y = l + o; out.push(`left:0;top:${l}px;width:100%;height:1px`); break; } }
    else if (Math.abs(y - h / 2) < NEAR) { y = h / 2; out.push("left:0;top:50%;width:100%;height:1px"); }
    return [x, y, out];
  }
  const straight = (d) => { const t = ((((d + 180) % 360) + 360) % 360) - 180, near = Math.round(t / 45) * 45; return Math.abs(t - near) < 3 ? near : Math.round(t * 10) / 10; };
  // turned and sized from where it was
  function turned(what, was, by, deg) {
    set(what, (x) => {
      const k = Math.min(20, Math.max(0.05, by));
      if (x.kind === "words") x.size = Math.min(2, Math.max(0.012, was.size * k));
      else { const to = Math.min(4, Math.max(0.03, was.at.w * k)) / was.at.w; x.at.w = was.at.w * to; if (was.at.h) x.at.h = was.at.h * to; }
      x.at.turn = straight((was.at.turn ?? 0) + deg);
      if (!x.at.turn) delete x.at.turn;
    });
  }

  root.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const q = at(e), touch = e.pointerType !== "mouse";
    root.focus({ preventScroll: true });
    root.setPointerCapture(e.pointerId);
    fingers.set(e.pointerId, q);
    if (fingers.size === 2 && hand?.what) {
      const [a, b] = [...fingers.values()];
      hand = { ...hand, two: { d: Math.hypot(a.x - b.x, a.y - b.y), a: Math.atan2(b.y - a.y, b.x - a.x), m: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 } }, was: structuredClone(where(hand.what)), moved: true };
      pick_(hand.what);
      return;
    }
    if (fingers.size > 1) return;
    const handle = handleAt(q, touch);
    if (handle) { hand = { what: picked, turn: { ...handle, d: Math.hypot(q.x - handle.mx, q.y - handle.my), a: Math.atan2(q.y - handle.my, q.x - handle.mx) }, was: structuredClone(where(picked)), from: q, sizing: picked.piece }; return; }
    const what = thingAt(q, touch), line = !what?.piece && lineAt(q, touch ? 14 : 7);
    // its place is found now: an answer to a save may bring other nodes before it moves
    if (line) { hand = { line, way: path(page().areas[line.area].tree, line.node), was: line.node.parts.map((p) => p.share), from: q }; hover = line; marked(); return; }
    hand = { what, from: q, was: what && structuredClone(where(what)), touch };
  });

  const path = (root_, node, way = []) => { if (root_ === node) return way; if (typeof root_ === "string") return null; for (let i = 0; i < root_.parts.length; i++) { const r = path(root_.parts[i].node, node, [...way, i]); if (r) return r; } return null; };
  let frame = 0, last = null;
  root.addEventListener("pointermove", (e) => {
    if (fingers.has(e.pointerId)) fingers.set(e.pointerId, at(e));
    last = e;
    // one change a frame, however many moves came in it
    frame ||= requestAnimationFrame(() => { frame = 0; moved(last); });
  });
  function moved(e) {
    const q = at(e);
    if (!hand) {
      if (e.pointerType !== "mouse" || e.buttons) return;
      const handle = handleAt(q, false), what = handle ? picked : thingAt(q, false), l = !handle && !what?.piece ? lineAt(q, 7) : null;
      root.style.cursor = handle ? "nwse-resize" : l ? (l.across ? "col-resize" : "row-resize") : what ? "grab" : "";
      if (JSON.stringify(l && lineStyle(l)) !== JSON.stringify(hover && lineStyle(hover))) { hover = l; marked(); }
      return;
    }
    if (!hand.moved && Math.hypot(q.x - hand.from.x, q.y - hand.from.y) < FAR && !hand.two) return;
    hand.moved = true;
    const { what, was } = hand;
    if (hand.line) {
      const l = hand.line, by = (l.across ? q.x - hand.from.x : q.y - hand.from.y) / side;
      const [a, b] = dragged(l, was, by);
      it.set((c) => {
        const p = c.pages.find((x) => x.id === page().id);
        let n = p.areas[l.area].tree;
        for (const i of hand.way) n = n.parts[i].node;
        n.parts[l.i - 1].share = a;
        n.parts[l.i].share = b;
        p.hand = true;
      }, false);
      draw();
      hover = lines(page(), aspect()).find((x) => x.area === l.area && x.i === l.i && JSON.stringify(path(page().areas[l.area].tree, x.node)) === JSON.stringify(hand.way));
      marked();
      return;
    }
    if (!what) return;
    const loose = what.piece || page().free;
    if (loose && was.locked) return;
    if (hand.two) {
      const [a, b] = [...fingers.values()];
      if (!b) return;
      const d = Math.hypot(a.x - b.x, a.y - b.y) / Math.max(20, hand.two.d), deg = ((Math.atan2(b.y - a.y, b.x - a.x) - hand.two.a) * 180) / Math.PI, m = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
      if (loose) {
        hand.sizing = what.piece;
        turned(what, was, d, deg);
        set(what, (x) => { x.at.x = was.at.x + (m.x - hand.two.m.x) / w; x.at.y = was.at.y + (m.y - hand.two.m.y) / h; });
      } else {
        const c = px(all.find((x) => x.tile === what.tile));
        set(what, (t) => { t.view = viewed(was, c.w, c.h, { by: d, dx: (m.x - hand.two.m.x) / c.w, dy: (m.y - hand.two.m.y) / c.h, px: (hand.two.m.x - c.x) / c.w, py: (hand.two.m.y - c.y) / c.h }); });
      }
      draw();
      return;
    }
    if (hand.turn) {
      const t = hand.turn, d = Math.hypot(q.x - t.mx, q.y - t.my) / Math.max(4, t.d), deg = ((Math.atan2(q.y - t.my, q.x - t.mx) - t.a) * 180) / Math.PI;
      turned(what, was, d, deg);
      draw();
      return;
    }
    root.style.cursor = "grabbing";
    if (loose) {
      if (!hand.taken) { hand.taken = true; pick_(what); }
      const b = boxOf(what), ox = b ? b.x + b.w / 2 - where(what).at.x * w : 0, oy = b ? b.y + b.h / 2 - where(what).at.y * h : 0;
      const [x, y, guides] = snapped(what, was.at.x * w + q.x - hand.from.x + ox, was.at.y * h + q.y - hand.from.y + oy);
      set(what, (p) => { p.at.x = (x - ox) / w; p.at.y = (y - oy) / h; });
      draw();
      marked(guides);
      return;
    }
    // a photo in its place: moved within it, and taken out of it past its edge
    const c = all.find((x) => x.tile === what.tile), b = px(c), over = inBox(q, b, 6) ? null : all.find((x) => x.tile !== what.tile && inBox(q, px(x)));
    const out = !inBox(q, b, 6);
    if (out && !hand.ghost) {
      hand.ghost = tiles.get(what.tile).cloneNode(true);
      hand.ghost.classList.add("co-ghost");
      sheet.append(hand.ghost);
      tiles.get(what.tile).classList.add("away");
      set(what, (t) => { if (was.view) t.view = was.view; else delete t.view; });
      draw();
    }
    if (hand.ghost) {
      const k = Math.min(1, 150 / Math.max(b.w, b.h));
      hand.ghost.style.transform = `translate(${q.x - b.w / 2}px,${q.y - b.h / 2}px) scale(${k})`;
      for (const [id, e_] of tiles) e_.classList.toggle("takes", id === over?.tile);
      hand.over = over?.tile ?? null;
      return;
    }
    const a = (-b.turn * Math.PI) / 180, dx = q.x - hand.from.x, dy = q.y - hand.from.y;
    set(what, (t) => { t.view = viewed(was, b.w, b.h, { dx: (dx * Math.cos(a) - dy * Math.sin(a)) / b.w, dy: (dx * Math.sin(a) + dy * Math.cos(a)) / b.h }); });
    draw();
  }

  const up = (e) => {
    if (frame) { cancelAnimationFrame(frame); frame = 0; moved(last); }
    fingers.delete(e.pointerId);
    if (!hand || fingers.size) { if (hand) hand.lifting = true; return; }
    const { what, ghost, over, line } = hand, was = hand;
    hand = null;
    root.style.cursor = "";
    if (ghost) { ghost.remove(); for (const t of tiles.values()) t.classList.remove("takes", "away"); }
    if (line) { hover = null; }
    if (e.type === "pointercancel") { it.step(); draw(); return; }
    if (ghost && over) { it.change({ do: "swap", page: page().id, a: what.tile, b: over }).catch(wrong); return; }
    if (!was.moved) {
      // a second press lets it go; on words it writes in them
      const again = pick_(what);
      if (again && what) { if (what.piece && pieceOf(what.piece)?.kind === "words") edit(); else if (!what.piece) pick_(null); }
      if (!what) pick(null);
      return;
    }
    it.step();
    draw();
    if (was.two || was.turn) pick(picked);
  };
  root.addEventListener("pointerup", up);
  root.addEventListener("pointercancel", up);
  root.addEventListener("pointerleave", () => { if (!hand && hover) { hover = null; marked(); } });
  root.addEventListener("dragstart", (e) => e.preventDefault());
  let rests = 0;
  root.addEventListener("wheel", (e) => {
    const q = at(e), what = thingAt(q, false);
    if (!what || (picked && JSON.stringify(what) !== JSON.stringify(picked))) return;
    e.preventDefault();
    scaled(what, Math.exp(-e.deltaY / 500), q);
  }, { passive: false });
  // a little larger or smaller, by the wheel, a key or the slider
  function scaled(what, by, q = null) {
    const x = where(what);
    if (!x || x.locked) return;
    if (what.piece || page().free) turned(what, structuredClone(x), by, 0);
    else { const c = px(all.find((y) => y.tile === what.tile)); set(what, (t) => { t.view = viewed(t, c.w, c.h, { by, px: q ? (q.x - c.x) / c.w : 0.5, py: q ? (q.y - c.y) / c.h : 0.5 }); }); }
    draw();
    clearTimeout(rests);
    rests = setTimeout(() => it.step(), 300);
  }

  const seen = new ResizeObserver(fit);
  seen.observe(root);
  return {
    root, draw, fit,
    get picked() { return picked; },
    pick: pick_,
    scaled,
    cell: (id) => all.find((c) => c.tile === id),
    // by keys: a loose thing moved, a photo moved within its place
    nudge(dx, dy) {
      if (!picked || where(picked)?.locked) return;
      if (picked.piece || page().free) set(picked, (x) => { x.at.x += dx / w; x.at.y += dy / h; });
      else { const c = px(all.find((x) => x.tile === picked.tile)); set(picked, (t) => { t.view = viewed(t, c.w, c.h, { dx: dx / c.w, dy: dy / c.h }); }); }
      draw();
      clearTimeout(rests);
      rests = setTimeout(() => it.step(), 300);
    },
    // the next thing on the page, by Tab
    step(way) {
      const list = [...all.map((c) => ({ tile: c.tile })), ...page().pieces.map((x) => ({ piece: x.id }))];
      if (!list.length) return;
      const i = picked ? list.findIndex((x) => JSON.stringify(x) === JSON.stringify(picked)) : way > 0 ? -1 : 0;
      pick_(list[(i + way + list.length) % list.length]);
    },
    leave() { clearTimeout(rests); cancelAnimationFrame(frame); seen.disconnect(); },
  };
}
