// Marking up a photo (docs/design/photos.md, Editing): the tools in the
// editor's strip, and the hands that draw, pick, move, resize and delete a
// mark. The marks are the recipe's; what the sums on them are is marks.js.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import { colourMenu } from "../../kit/colour.js";
import { hex, two } from "../../kit/colours.js";
import { iconButton } from "../../shared/photo/parts.js";
import { wordsLayer, wordsOnly, letWordsGo } from "./words.js";
import { bounds, hit, moved, handles, resized, evenly, level, erased, isLine, known } from "./marks.js";
import { corners, isPut, lined, ordered, putSized, sizeOf } from "./put.js";
import { another, asWords, letPutGo, paintCovers, paintPut, putRow } from "./putbar.js";
import { carried, css, scale } from "./frame.js";
import { dropper } from "./dropper.js";

const TOOLS = [["select", "Select", "V"], ["pen", "Pen", "P"], ["highlighter", "Highlighter", "H"], ["arrow", "Arrow", "A"], ["line", "Line", "L"], ["rect", "Rectangle", "R"], ["ellipse", "Ellipse", "E"], ["text", "Text", "T"], ["sticker", "Sticker", "S"], ["cover", "Cover", "C"], ["blur", "Blur", "B"], ["eraser", "Eraser", "X"]];
// what the width slider is for each, and how far it goes: the rest is a line's
const SIZES = { text: ["Size", 100, 400], words: ["Size", 100, 400], sticker: ["Size", 100, 100], blur: ["Blur", 60, 1000], eraser: ["Eraser", 100, 1000] };
const FONT = '"Public Sans", sans-serif';
// the look the next mark gets, kept while the app is open
const next = { color: "#E0A21B", opacity: 1, width: 0.006, highlight: 0.03, glow: 0.45, size: 0.05, blur: 0.02, eraser: 0.03, cover: { color: null } };
let kept = { recent: [], saved: [] };

export function markup(ed) {
  let tool = "pen", picked = -1, drawing = null, grip = null, words = null, drop = null, menu = null;
  let over = null; // where the eraser is, seen as a ring
  let aimed = false; // a finger down with the eyedropper: it picks where it is lifted
  const near = () => 8 / ed.box.w;
  const size = () => ed.box;
  const pen = document.createElement("canvas").getContext("2d");
  const wide = (m) => { pen.font = `700 100px ${FONT}`; return (pen.measureText(m.text).width / 100) * m.size; };
  const marks = () => ed.recipe.markup;
  const now = () => marks()[picked];

  // --- the strip
  const button = (name, label, key, f) => iconButton(label, name, f, { key });
  const ICONS = { sticker: "smile", cover: "redact" };
  const picks = TOOLS.map(([name, label, key]) => Object.assign(button(ICONS[name] ?? name, label, key, () => use(name)), { value: name }));
  const chip = el("button", { type: "button", className: "ph-chip", ariaLabel: "Colour", title: "Colour", ariaExpanded: "false", onclick: () => (menu ? shut() : open()) }); // filled with the colour itself
  const dropIt = button("dropper", "Pick a colour from the photo", "I", () => sample());
  const range = (label, min, max, format, f) => el("c-slider", { label, min, max, format, oninput: (e) => { f(e.detail); show(); ed.paint(); }, onchange: () => changed() });
  const thick = range("Width", 1, 60, String, (v) => { const k = kind(), [, , by] = SIZES[k] ?? [0, 0, 1000]; if (k === "eraser") next.eraser = v / by; else look(SIZES[k] ? { size: v / by } : { width: v / by }); });
  const clear = range("Opacity", 5, 100, (v) => `${v} %`, (v) => look({ opacity: v / 100 }));
  const bin = button("trash", "Delete", "Del", () => remove());
  const tools = el("div", { className: "ph-mk" }, el("div", { className: "ph-mk-tools", role: "toolbar", ariaLabel: "Tools" }, ...picks), el("i", { className: "ph-ed-line" }),
    chip, dropIt, thick, clear, bin);
  const more = putRow({
    now, at: () => picked, tool: () => tool, cover: next.cover, room: () => ed.room?.(), words: () => asWords(now(), wide, size()),
    // text that is given a style is words from then on (an `f` that takes nothing changes nothing)
    set(f, step = true) { if (!now()) return; const m = structuredClone(f.length && now().kind === "text" ? asWords(now(), wide, size()) : now()); f(m); replace(picked, m); show(); ed.paint(); if (step) ed.done(); },
    order(by) { const o = ordered(marks(), picked, by); if (o.i === picked) return; ed.recipe.markup = o.list; picked = o.i; show(); ed.paint(); ed.done(); },
    copy() { const m = now(); put(moved(another({ ...m, locked: undefined }), 0.03, 0.03, size(), wide)); },
    put, ed,
    add(more, from = ed.recipe) { if (!more.length) return; ed.recipe.markup = [...marks(), ...carried(more, ed.src, from, ed.recipe)]; picked = -1; show(); ed.paint(); ed.done(); },
  });
  tools.append(more.row);
  // one more mark, and it is the one picked
  function put(m) { ed.recipe.markup = [...marks(), m]; picked = marks().length - 1; tool = "select"; show(); ed.paint(); ed.done(); }

  // what is picked, else what is drawn next
  const kind = () => now()?.kind ?? tool;
  const isText = () => kind() === "text";
  const lights = () => (now() ? Boolean(now().highlighter) : tool === "highlighter");
  // the look shown: the picked mark's, else the next one's
  const looks = () => { const m = now(); return m ? { color: m.color, opacity: m.opacity ?? (m.highlighter ? 0.45 : 1), width: m.width, size: isPut(m) ? sizeOf(m) : m.size }
    : { color: next.color, opacity: tool === "highlighter" ? next.glow : next.opacity, width: tool === "highlighter" ? next.highlight : tool === "eraser" ? next.eraser : next.width, size: tool === "blur" ? next.blur : next.size }; };
  function look(to) {
    const m = now();
    if (m) replace(picked, { ...m, ...("color" in to && m.color ? { color: to.color } : {}), ...("opacity" in to && (m.color || isPut(m)) ? { opacity: to.opacity } : {}),
      ...("width" in to && m.width ? { width: to.width } : {}), ...("size" in to && m.size ? { size: to.size } : {}), ...("size" in to && m.kind === "sticker" ? putSized(m, to.size / sizeOf(m)) : {}) });
    if (to.color) next.color = to.color;
    if (to.opacity) next[lights() ? "glow" : "opacity"] = to.opacity;
    if (to.size && kind() !== "sticker") next[kind() === "blur" ? "blur" : "size"] = to.size;
    if (to.width) next[lights() ? "highlight" : "width"] = to.width;
    if (words) style();
  }
  const replace = (i, m) => { const list = [...marks()]; list[i] = m; ed.recipe.markup = list; };
  const changed = () => { if (now()) ed.done(); };
  function show() {
    const l = looks();
    for (const b of picks) b.ariaPressed = String(b.value === tool);
    dropIt.ariaPressed = String(Boolean(drop));
    chip.style.background = !l.color ? "" : `linear-gradient(${l.color}${two(l.opacity * 255)}, ${l.color}${two(l.opacity * 255)}), var(--checks)`;
    // a text's size, how far a blur goes, how large the eraser is, else a line's width
    const [name, most, by] = SIZES[kind()] ?? ["Width", 60, 1000], none = kind() === "cover" || (kind() === "sticker" && !now()), bare = kind() === "blur" || kind() === "eraser" || none;
    if (thick.label !== name) { thick.label = name; thick.min = name === "Blur" ? 5 : 1; thick.max = most; }
    thick.disabled = none;
    thick.value = Math.round((SIZES[kind()] && kind() !== "eraser" ? l.size : l.width) * by);
    // a blur and the eraser have neither
    clear.disabled = bare;
    chip.disabled = dropIt.disabled = bare || kind() === "sticker";
    // what a sticker or a cover has none of is not there
    chip.hidden = dropIt.hidden = none || kind() === "sticker";
    thick.hidden = clear.hidden = none;
    bin.hidden = none && !now();
    clear.value = Math.round(l.opacity * 100);
    bin.disabled = !now();
    ed.stage.dataset.tool = tool === "sticker" ? "select" : tool;
    more.draw();
  }
  function use(name) {
    drop?.stop();
    write();
    tool = name;
    if (name !== "select") picked = -1;
    if (["blur", "eraser", "sticker", "cover"].includes(name)) shut();
    over = null;
    show();
    ed.paint();
  }
  function remove() {
    if (!now()) return;
    ed.recipe.markup = marks().filter((_, i) => i !== picked);
    picked = -1;
    show();
    ed.paint();
    ed.done();
  }

  // --- the colour
  const used = () => {
    const l = looks(), c = l.color.toUpperCase() + two(l.opacity * 255);
    if (kept.recent[0] !== c) store({ do: "colourUsed", color: c });
  };
  // the account's, so the same on every device: each change is said on its own
  // (one at a time, so the last answer is the newest)
  let storing = null;
  const store = (action) => { storing = Promise.resolve(storing).then(() => invoke("photos", { action })).then((k) => { kept = k; }).catch(fail); };
  invoke("photos", { action: { do: "colours" } }).then((k) => { if (!storing) kept = k; }, () => { /* the menu shows none until one is used */ });
  let touched = false;
  function open() {
    const l = looks();
    touched = false;
    menu = colourMenu({ color: l.color, alpha: l.opacity, recent: kept.recent, saved: kept.saved, onpick: () => { shut(); sample(); },
      oninput: (c) => { touched = true; look({ color: c.color, opacity: Math.max(0.05, c.alpha) }); show(); ed.paint(); },
      onchange: () => changed(), onsave: (s) => store({ do: "colourSave", ...s }), onforget: (color) => store({ do: "colourForget", color }) });
    ed.stage.append(el("div", { className: "ph-menu" }, menu.el));
    place();
    room = new ResizeObserver(place);
    for (const e of [ed.stage, ...menu.el.children]) room.observe(e);
    chip.ariaExpanded = "true";
    document.addEventListener("pointerdown", away, true);
  }
  // over its button, inside the stage: again when the window's size changes, or its own (a colour saved)
  function place() {
    if (!menu) return;
    const at = chip.getBoundingClientRect(), r = ed.stage.getBoundingClientRect(), box = menu.el.parentNode.style;
    menu.el.style.maxHeight = `${r.height - 16}px`;
    box.left = `${Math.max(8, Math.min(r.width - menu.el.offsetWidth - 8, at.left + at.width / 2 - r.left - menu.el.offsetWidth / 2))}px`;
    box.bottom = `${Math.max(8, Math.min(r.bottom - at.top + 16, r.height - menu.el.offsetHeight - 8))}px`;
  }
  let room = null;
  const away = (e) => { if (!menu?.el.contains(e.target) && !chip.contains(e.target)) shut(); };
  function shut() {
    if (!menu) return;
    document.removeEventListener("pointerdown", away, true);
    room.disconnect();
    menu.el.parentNode.remove();
    menu = null;
    chip.ariaExpanded = "false";
    if (touched) used();
  }
  function sample() {
    if (drop) { drop.stop(); return; }
    write();
    drop = dropper(ed, (c) => {
      drop = null;
      if (c) { look({ color: hex(c) }); changed(); used(); }
      show();
      ed.paint();
    });
    show();
  }

  // --- words, written where they will stand
  function style() {
    const b = size(), m = words.mark, px = looks().size * b.w;
    words.input.style.cssText = `left:${b.x + m.at.x * b.w}px;top:${b.y + m.at.y * b.h - px * 0.95}px;font-size:${px}px;height:${px * 1.3}px;color:${looks().color};opacity:${looks().opacity}`;
    words.input.style.width = `${Math.max(1, wide({ text: words.input.value || " ", size: looks().size }) * b.w + px * 0.6)}px`;
  }
  function type(i, at) {
    const mark = i >= 0 ? marks()[i] : { kind: "text", at, text: "", color: next.color, opacity: next.opacity, size: next.size };
    picked = i;
    const input = el("input", { type: "text", className: "ph-words", maxLength: 250, value: mark.text, ariaLabel: "Text", spellcheck: false, oninput: () => { style(); ed.typing(); }, // the words where they will stand, in their own look
      onkeydown: (e) => { if (e.key === "Enter" || e.key === "Escape") { e.preventDefault(); e.stopPropagation(); write(); } } });
    words = { input, mark, i };
    ed.stage.append(input);
    style();
    show();
    ed.paint();
    input.focus();
  }
  // words typed and not on the photo yet are a change like any other
  const typed = () => Boolean(words) && words.input.value.trim() !== words.mark.text;
  function unwrite() {
    words?.input.remove();
    words = null;
  }
  function write() {
    if (!words) return;
    const { input, mark, i } = words, text = input.value.trim(), l = looks();
    unwrite();
    if (i >= 0 && !text) { picked = i; remove(); return; }
    if (text) {
      const m = { ...mark, text, color: l.color, opacity: l.opacity, size: l.size };
      if (i >= 0) replace(i, m); else { ed.recipe.markup = [...marks(), m]; picked = marks().length - 1; }
      tool = "select";
      ed.done();
      if (i < 0) used();
    }
    show();
    ed.paint();
  }

  // --- the hands
  const inside = (p) => ({ x: Math.min(1, Math.max(0, p.x)), y: Math.min(1, Math.max(0, p.y)) });
  const held = (p) => {
    if (!now() || now().locked) return null;
    const s = size();
    for (const [name, h] of Object.entries(handles(now(), s, wide))) if (Math.hypot((h.x - p.x) * s.w, (h.y - p.y) * s.h) < 14) return name;
    return null;
  };
  function down(e) {
    if (e.button || !ed.marking() || e.target.closest?.("button, input, .ph-menu")) return;
    if (drop) {
      if (e.pointerType !== "touch") drop.pick(e);
      else { aimed = e.isPrimary; if (aimed) drop.move(e); }
      return;
    }
    const p = ed.at(e);
    if (words) { write(); return; }
    if (tool === "select" || tool === "sticker") {
      const name = held(p);
      if (name) grip = { name, from: now(), at: p };
      else {
        picked = hit(marks(), p, size(), near(), wide);
        if (picked >= 0) tool = "select";
        if (picked >= 0 && !now().locked) grip = { name: null, from: now(), at: p };
        show();
        ed.paint();
      }
    } else if (tool === "eraser") {
      drawing = { start: p, at: p, was: marks() };
      rub(p);
    } else if (p.x < 0 || p.y < 0 || p.x > 1 || p.y > 1) return;
    else if (tool === "text") { e.preventDefault(); type(-1, p); return; } else {
      const l = looks();
      const base = { color: l.color, opacity: l.opacity, width: l.width };
      drawing = { start: p, mark: tool === "pen" || tool === "highlighter" ? { kind: "pen", points: [p], highlighter: tool === "highlighter", ...base }
        : tool === "line" ? { kind: "pen", points: [p, p], highlighter: false, ...base } : tool === "arrow" ? { kind: "arrow", from: p, to: p, ...base } : tool === "blur" ? { kind: "blur", rect: { ...p, w: 0, h: 0 }, size: l.size }
          : tool === "cover" ? { kind: "cover", rect: { ...p, w: 0, h: 0 }, ...(next.cover.color ? { color: next.cover.color } : {}) }
          : { kind: tool, rect: { ...p, w: 0, h: 0 }, ...base } };
    }
    if (grip || drawing) try { ed.stage.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
  }
  // the eraser taken to `p`: what it went over is gone
  function rub(p) {
    over = p;
    ed.recipe.markup = erased(marks(), drawing.at, p, next.eraser, size(), wide);
    drawing.at = p;
    ed.paint();
  }
  function move(e) {
    if (drop) { if (e.pointerType !== "touch" || aimed) drop.move(e); return; }
    if (grip) {
      const p = ed.at(e);
      if (grip.name) replace(picked, resized(grip.from, grip.name, p, size(), wide, e.shiftKey));
      else {
        // in line with what is there, where it comes near it; freely with Alt
        const s = size(), m = moved(grip.from, p.x - grip.at.x, p.y - grip.at.y, s, wide);
        grip.others ??= marks().filter((o, i) => i !== picked && known(o) && o.kind !== "pen").map((o) => bounds(o, s, wide));
        grip.line = e.altKey ? null : lined(bounds(m, s, wide), grip.others, { d: 6 / s.w, aspect: s.w / s.h });
        replace(picked, grip.line ? moved(m, grip.line.dx, grip.line.dy, s, wide) : m);
      }
      grip.moved = true;
      ed.paint();
      return;
    }
    if (tool === "eraser" && !drawing && ed.marking()) { over = e.pointerType === "touch" ? null : ed.at(e); ed.paint(); }
    if (!drawing) return;
    if (drawing.was) { for (const one of e.getCoalescedEvents?.() ?? [e]) rub(ed.at(one)); rub(ed.at(e)); return; }
    const m = drawing.mark, s = drawing.start, b = size(), straight = tool === "line" || m.kind === "arrow";
    // every place the hand was, not only the last of the frame
    const all = m.kind === "pen" && !straight ? e.getCoalescedEvents?.() ?? [e] : [e];
    for (const one of all.length ? all : [e]) {
      const p = inside(ed.at(one));
      if (straight) {
        // Shift: level, upright or at 45 degrees
        const to = e.shiftKey ? level(s, p, b) : p;
        if (m.kind === "arrow") m.to = to; else m.points = [s, to];
      } else if (m.kind === "pen") {
        const l = m.points[m.points.length - 1];
        if (Math.hypot((p.x - l.x) * b.w, (p.y - l.y) * b.h) >= 1.5) m.points.push(p);
      } else {
        // Shift: a square or a circle
        m.rect = e.shiftKey ? evenly(s, p, b) : { x: Math.min(s.x, p.x), y: Math.min(s.y, p.y), w: Math.abs(p.x - s.x), h: Math.abs(p.y - s.y) };
      }
    }
    ed.paint();
  }
  function up(e) {
    if (drop) {
      if (aimed && e.type === "pointerup") drop.pick(e); else if (aimed) drop.hide();
      aimed = false;
      return;
    }
    if (grip) { const did = grip.moved; grip = null; if (did) { ed.done(); ed.paint(); } return; }
    if (!drawing) return;
    if (drawing.was) { const did = drawing.was !== marks(); drawing = null; if (e.pointerType === "touch") over = null; if (did) ed.done(); ed.paint(); return; }
    const m = drawing.mark, b = size(), straight = tool === "line" || m.kind === "arrow";
    drawing = null;
    // a press that drew nothing leaves nothing, but a pen's makes a dot
    const [from, to] = m.kind === "arrow" ? [m.from, m.to] : m.points ?? [];
    const long = straight ? Math.hypot((to.x - from.x) * b.w, (to.y - from.y) * b.h) : m.kind === "pen" ? 99 : Math.max(m.rect.w * b.w, m.rect.h * b.h);
    if (e.type === "pointerup" && long > 4) { ed.recipe.markup = [...marks(), m]; ed.done(); if (m.color && m.kind !== "cover") used(); }
    ed.paint();
  }
  ed.stage.addEventListener("pointerdown", down);
  ed.stage.addEventListener("pointermove", move);
  ed.stage.addEventListener("pointerup", up);
  ed.stage.addEventListener("pointercancel", up);
  ed.stage.addEventListener("pointerleave", () => { if (over && !drawing) { over = null; ed.paint(); } });
  // a second finger: the picture is moved, what the first began is dropped
  ed.stage.addEventListener("two", () => { aimed = false; drop?.hide(); if (grip) { replace(picked, grip.from); grip = null; } if (drawing?.was) ed.recipe.markup = drawing.was; drawing = null; over = null; ed.paint(); });
  ed.stage.addEventListener("dblclick", (e) => {
    if (tool !== "select" || !ed.marking()) return;
    if (now()?.kind === "words") { more.row.querySelector("textarea")?.select(); return; }
    const i = hit(marks(), ed.at(e), size(), near(), wide);
    if (marks()[i]?.kind === "text") type(i);
  });

  // --- drawing
  // `who`: which of the photo's texts it is, `many` how many there are
  function one(g, m, W, H, who, many) {
    if (isPut(m)) { paintPut(g, m, W, H, () => ed.paint()); return; }
    if (m.kind === "blur" || m.kind === "cover" || !known(m)) return; // the photo's own, under them all (`blurs`)
    g.strokeStyle = g.fillStyle = m.color;
    g.lineWidth = Math.max(1, (m.width ?? 0.01) * W);
    g.lineCap = g.lineJoin = "round";
    g.globalAlpha = m.opacity ?? (m.highlighter ? 0.45 : 1);
    g.beginPath();
    if (m.kind === "pen") {
      m.points.forEach((p, i) => (i ? g.lineTo(p.x * W, p.y * H) : g.moveTo(p.x * W, p.y * H)));
      if (m.points.length === 1) g.lineTo(m.points[0].x * W, m.points[0].y * H);
    } else if (m.kind === "arrow") {
      const [x1, y1, x2, y2] = [m.from.x * W, m.from.y * H, m.to.x * W, m.to.y * H];
      const a = Math.atan2(y2 - y1, x2 - x1), h = g.lineWidth * 4;
      g.moveTo(x1, y1); g.lineTo(x2, y2);
      g.moveTo(x2 - h * Math.cos(a - 0.5), y2 - h * Math.sin(a - 0.5)); g.lineTo(x2, y2); g.lineTo(x2 - h * Math.cos(a + 0.5), y2 - h * Math.sin(a + 0.5));
    } else if (m.kind === "rect") g.rect(m.rect.x * W, m.rect.y * H, m.rect.w * W, m.rect.h * H);
    else if (m.kind === "ellipse") g.ellipse((m.rect.x + m.rect.w / 2) * W, (m.rect.y + m.rect.h / 2) * H, (m.rect.w * W) / 2, (m.rect.h * H) / 2, 0, 0, 2 * Math.PI);
    else {
      // drawn by this device as its export draws them, laid on when ready
      const l = wordsLayer(who, { text: m.text, x: m.at.x * W, y: m.at.y * H, px: m.size * W, color: m.color, wide: wide(m) / m.size, many }, () => ed.paint());
      if (l) g.drawImage(l.canvas, l.x, l.y, l.w, l.h);
      return;
    }
    g.stroke();
  }
  function draw(g, b) {
    g.save();
    g.translate(Math.round(b.x), Math.round(b.y));
    g.beginPath();
    g.rect(0, 0, b.w, b.h);
    g.clip();
    // a text is told by its words, and by its order among those alike
    const texts = marks().filter((m) => m.kind === "text"), whos = new Map();
    for (const m of texts) whos.set(m, `${texts.filter((x) => x.text === m.text).indexOf(m)} ${m.text}`);
    wordsOnly(new Set(whos.values()));
    paintCovers(g, ed.id, ed.recipe, drawing?.mark ? [...marks(), drawing.mark] : marks(), b.w, b.h, () => ed.paint());
    marks().forEach((m, i) => { if (words?.i !== i) one(g, m, b.w, b.h, whos.get(m), texts.length); });
    if (drawing?.mark) one(g, drawing.mark, b.w, b.h);
    g.restore();
    g.globalAlpha = 1;
    if (words) { style(); return; }
    if (over && tool === "eraser" && ed.marking()) {
      const px = devicePixelRatio;
      for (const [colour, width] of [["#0F1F33", 3.5], ["#fff", 1.5]]) { g.beginPath(); g.arc(b.x + over.x * b.w, b.y + over.y * b.h, (next.eraser * b.w) / 2, 0, 2 * Math.PI); g.strokeStyle = colour; g.lineWidth = width * px; g.stroke(); }
    }
    if (!now() || !ed.marking()) return;
    // what is picked: its box and the handles that resize it
    const d = devicePixelRatio, at = (p) => [b.x + p.x * b.w, b.y + p.y * b.h];
    for (const [v, across] of [[grip?.line?.x, true], [grip?.line?.y, false]]) if (v !== null && v !== undefined) {
      g.fillStyle = "#E0A21B"; // as a collage's lines, seen on any photo
      if (across) g.fillRect(b.x + v * b.w, b.y, d, b.h); else g.fillRect(b.x, b.y + v * b.h, b.w, d);
    }
    if (isPut(now())) {
      const c = corners(now(), size()).map(at);
      for (const [colour, dash] of [["#0F1F33", []], ["#fff", [5 * d, 4 * d]]]) { g.strokeStyle = colour; g.lineWidth = 1.5 * d; g.setLineDash(dash); g.beginPath(); c.forEach((p, i) => (i ? g.lineTo(...p) : g.moveTo(...p))); g.closePath(); g.stroke(); }
      g.setLineDash([]);
    } else if (now().kind !== "arrow" && !isLine(now())) {
      const q = bounds(now(), size(), wide), out = ((now().width ?? 0) * b.w) / 2 + 3 * d, [x, y] = at(q).map((v) => v - out);
      for (const [colour, dash] of [["#0F1F33", []], ["#fff", [5 * d, 4 * d]]]) { g.strokeStyle = colour; g.lineWidth = 1.5 * d; g.setLineDash(dash); g.strokeRect(x, y, q.w * b.w + 2 * out, q.h * b.h + 2 * out); }
      g.setLineDash([]);
    }
    if (!now().locked) for (const h of Object.values(handles(now(), size(), wide))) {
      const [x, y] = at(h);
      g.beginPath(); g.arc(x, y, 5.5 * d, 0, 2 * Math.PI);
      g.fillStyle = "#fff"; g.fill();
      g.strokeStyle = "#1D4470"; g.lineWidth = 2 * d; g.stroke();
    }
  }

  // what is blurred: the photo once more in each place, blurred by the page
  // as the export blurs it (photos-render, `blur`). `host` lies on the photo;
  // `k`: the page's pixels to one of the original's, `closer`: how much of
  // that is the zoom, which is put on after the blur, so it costs no more
  const panes = [];
  function blurs(host, picture, src, k, closer, filter) {
    const all = [...marks(), ...(drawing?.mark ? [drawing.mark] : [])].filter((m) => m.kind === "blur"), r = ed.recipe, b = size();
    while (panes.length > all.length) panes.pop().remove();
    while (panes.length < all.length) {
      const pane = el("div", { className: "ph-blur" }, el("div", {}, Object.assign(picture.cloneNode(), { draggable: false })));
      panes.push(pane);
      host.append(pane);
    }
    // (drawn anew by a tool, it is another picture)
    for (const p of panes) if (p.firstChild.firstChild.src !== picture.src) p.firstChild.replaceChildren(Object.assign(picture.cloneNode(), { draggable: false }));
    all.forEach((m, i) => {
      const s = panes[i].style, q = panes[i].firstChild.style, small = k / closer;
      s.cssText = `left:${m.rect.x * 100}%;top:${m.rect.y * 100}%;width:${m.rect.w * 100}%;height:${m.rect.h * 100}%`;
      q.cssText = `width:${src.w * small}px;height:${src.h * small}px`;
      q.transform = `translate(${-m.rect.x * b.w}px, ${-m.rect.y * b.h}px) scale(${closer}) ${css(src, r, small)}`;
      // (before the photo is drawn larger: by where it is drawn larger least)
      const on = (v) => Math.max(0, Math.min(1, v)), least = Math.min(...[[0, 0], [1, 0], [0, 1], [1, 1]].map(([x, y]) => scale({ x: on(m.rect.x + x * m.rect.w), y: on(m.rect.y + y * m.rect.h) }, src, r)));
      q.filter = `${filter} blur(${(m.size * b.w) / closer / least}px)`;
    });
  }

  function key(e) {
    if (e.key === "Escape") {
      if (menu) shut(); else if (drop) drop.stop(); else if (now()) { picked = -1; show(); ed.paint(); } else if (tool !== "select") use("select"); else return false;
      return true;
    }
    if (e.target.closest?.(".c-colour, input[type=range]")) return false;
    if ((e.key === "Delete" || e.key === "Backspace") && now()) { remove(); return true; }
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (by && now() && !now().locked) { const n = e.shiftKey ? 10 : 1; replace(picked, moved(now(), (by[0] * n) / size().w, (by[1] * n) / size().h, size(), wide)); ed.paint(); ed.done(); return true; }
    if (e.key === "[" || e.key === "]") { const i = thick.input; i.value = String(Number(i.value) + (e.key === "]" ? 1 : -1)); i.dispatchEvent(new Event("input")); i.dispatchEvent(new Event("change")); return true; }
    if (e.key.toLowerCase() === "i") { sample(); return true; }
    const t = TOOLS.find((x) => x[2] === e.key.toUpperCase());
    if (t) { use(t[0]); return true; }
    return false;
  }
  show();
  return {
    tools, picks, draw, blurs, key, typed,
    // the edit with the words being typed on it, as they would be written
    get whole() {
      if (!typed()) return ed.recipe;
      const { input, mark, i } = words, text = input.value.trim(), l = looks(), all = [...marks()];
      if (text) all.splice(i >= 0 ? i : all.length, 1, { ...mark, text, color: l.color, opacity: l.opacity, size: l.size });
      else all.splice(i, 1);
      return { ...ed.recipe, markup: all };
    },
    // what is being typed is not wanted
    drop() { unwrite(); show(); },
    // whether a press there is for moving the picture: nothing of ours is under it
    idle: (e) => tool === "select" && !drop && !words && !held(ed.at(e)) && hit(marks(), ed.at(e), size(), near(), wide) < 0,
    // put down whatever is in hand: another part, a step back, Save
    let() { shut(); drop?.stop(); write(); picked = -1; grip = drawing = null; show(); },
    leave() { shut(); drop?.stop(); unwrite(); letWordsGo(); letPutGo(); },
  };
}
