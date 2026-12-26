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
import { bounds, hit, moved, handles, resized, evenly } from "./marks.js";
import { dropper } from "./dropper.js";

const TOOLS = [["select", "Select", "V"], ["pen", "Pen", "P"], ["highlighter", "Highlighter", "H"], ["arrow", "Arrow", "A"], ["rect", "Rectangle", "R"], ["ellipse", "Ellipse", "E"], ["text", "Text", "T"]];
const FONT = '"Public Sans", sans-serif';
// the look the next mark gets, kept while the app is open
const next = { color: "#E0A21B", opacity: 1, width: 0.006, highlight: 0.03, glow: 0.45, size: 0.05 };
let kept = { recent: [], saved: [] };

export function markup(ed) {
  let tool = "pen", picked = -1, drawing = null, grip = null, words = null, drop = null, menu = null;
  let aimed = false; // a finger down with the eyedropper: it picks where it is lifted
  const near = () => 8 / ed.box.w;
  const size = () => ed.box;
  const pen = document.createElement("canvas").getContext("2d");
  const wide = (m) => { pen.font = `700 100px ${FONT}`; return (pen.measureText(m.text).width / 100) * m.size; };
  const marks = () => ed.recipe.markup;
  const now = () => marks()[picked];

  // --- the strip
  const button = (name, label, key, f) => iconButton(label, name, f, { key });
  const picks = TOOLS.map(([name, label, key]) => Object.assign(button(name, label, key, () => use(name)), { value: name }));
  const chip = el("button", { type: "button", className: "ph-chip", ariaLabel: "Colour", title: "Colour", ariaExpanded: "false", onclick: () => (menu ? shut() : open()) }); // filled with the colour itself
  const dropIt = button("dropper", "Pick a colour from the photo", "I", () => sample());
  const range = (label, min, max, format, f) => el("c-slider", { label, min, max, format, oninput: (e) => { f(e.detail); show(); ed.paint(); }, onchange: () => changed() });
  const thick = range("Width", 1, 60, String, (v) => look(isText() ? { size: v / 400 } : { width: v / 1000 }));
  const clear = range("Opacity", 5, 100, (v) => `${v} %`, (v) => look({ opacity: v / 100 }));
  const bin = button("trash", "Delete", "Del", () => remove());
  const tools = el("div", { className: "ph-mk" }, el("div", { className: "ph-mk-tools", role: "toolbar", ariaLabel: "Tools" }, ...picks), el("i", { className: "ph-ed-line" }),
    chip, dropIt, thick, clear, bin);

  const isText = () => (now() ? now().kind === "text" : tool === "text");
  const lights = () => (now() ? Boolean(now().highlighter) : tool === "highlighter");
  // the look shown: the picked mark's, else the next one's
  const looks = () => { const m = now(); return m ? { color: m.color, opacity: m.opacity ?? (m.highlighter ? 0.45 : 1), width: m.width, size: m.size }
    : { color: next.color, opacity: tool === "highlighter" ? next.glow : next.opacity, width: tool === "highlighter" ? next.highlight : next.width, size: next.size }; };
  function look(to) {
    const m = now();
    if (m) replace(picked, { ...m, ...("color" in to ? { color: to.color } : {}), ...("opacity" in to ? { opacity: to.opacity } : {}),
      ...("width" in to && m.width ? { width: to.width } : {}), ...("size" in to && m.size ? { size: to.size } : {}) });
    if (to.color) next.color = to.color;
    if (to.opacity) next[lights() ? "glow" : "opacity"] = to.opacity;
    if (to.size) next.size = to.size;
    if (to.width) next[lights() ? "highlight" : "width"] = to.width;
    if (words) style();
  }
  const replace = (i, m) => { const list = [...marks()]; list[i] = m; ed.recipe.markup = list; };
  const changed = () => { if (now()) ed.done(); };
  function show() {
    const l = looks();
    for (const b of picks) b.ariaPressed = String(b.value === tool);
    dropIt.ariaPressed = String(Boolean(drop));
    chip.style.background = `linear-gradient(${l.color}${two(l.opacity * 255)}, ${l.color}${two(l.opacity * 255)}), var(--checks)`;
    // a text's size, else a line's width
    const name = isText() ? "Size" : "Width";
    if (thick.label !== name) { thick.label = name; thick.max = isText() ? 100 : 60; }
    thick.value = Math.round(isText() ? l.size * 400 : l.width * 1000);
    clear.value = Math.round(l.opacity * 100);
    bin.disabled = !now();
    ed.stage.dataset.tool = tool;
  }
  function use(name) {
    drop?.stop();
    write();
    tool = name;
    if (name !== "select") picked = -1;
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
    if (!now()) return null;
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
    if (tool === "select") {
      const name = held(p);
      if (name) grip = { name, from: now(), at: p };
      else {
        picked = hit(marks(), p, size(), near(), wide);
        if (picked >= 0) grip = { name: null, from: now(), at: p };
        show();
        ed.paint();
      }
    } else if (p.x < 0 || p.y < 0 || p.x > 1 || p.y > 1) return;
    else if (tool === "text") { e.preventDefault(); type(-1, p); return; } else {
      const l = looks();
      const base = { color: l.color, opacity: l.opacity, width: l.width };
      drawing = { start: p, mark: tool === "pen" || tool === "highlighter" ? { kind: "pen", points: [p], highlighter: tool === "highlighter", ...base }
        : tool === "arrow" ? { kind: "arrow", from: p, to: p, ...base } : { kind: tool, rect: { ...p, w: 0, h: 0 }, ...base } };
    }
    if (grip || drawing) try { ed.stage.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
  }
  function move(e) {
    if (drop) { if (e.pointerType !== "touch" || aimed) drop.move(e); return; }
    if (grip) {
      const p = ed.at(e);
      replace(picked, grip.name ? resized(grip.from, grip.name, p, size(), wide, e.shiftKey) : moved(grip.from, p.x - grip.at.x, p.y - grip.at.y, size(), wide));
      grip.moved = true;
      ed.paint();
      return;
    }
    if (!drawing) return;
    const m = drawing.mark, s = drawing.start, b = size();
    // every place the hand was, not only the last of the frame
    const all = m.kind === "pen" ? e.getCoalescedEvents?.() ?? [e] : [e];
    for (const one of all.length ? all : [e]) {
      const p = inside(ed.at(one));
      if (m.kind === "pen") {
        const l = m.points[m.points.length - 1];
        if (Math.hypot((p.x - l.x) * b.w, (p.y - l.y) * b.h) >= 1.5) m.points.push(p);
      } else if (m.kind === "arrow") m.to = p;
      else {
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
    if (grip) { const did = grip.moved; grip = null; if (did) ed.done(); return; }
    if (!drawing) return;
    const m = drawing.mark, b = size();
    drawing = null;
    // a press that drew nothing leaves nothing, but a pen's makes a dot
    const long = m.kind === "pen" ? 99 : m.kind === "arrow" ? Math.hypot((m.to.x - m.from.x) * b.w, (m.to.y - m.from.y) * b.h) : Math.max(m.rect.w * b.w, m.rect.h * b.h);
    if (e.type === "pointerup" && long > 4) { ed.recipe.markup = [...marks(), m]; ed.done(); used(); }
    ed.paint();
  }
  ed.stage.addEventListener("pointerdown", down);
  ed.stage.addEventListener("pointermove", move);
  ed.stage.addEventListener("pointerup", up);
  ed.stage.addEventListener("pointercancel", up);
  // a second finger: the picture is moved, what the first began is dropped
  ed.stage.addEventListener("two", () => { aimed = false; drop?.hide(); if (grip) { replace(picked, grip.from); grip = null; } drawing = null; ed.paint(); });
  ed.stage.addEventListener("dblclick", (e) => {
    if (tool !== "select" || !ed.marking()) return;
    const i = hit(marks(), ed.at(e), size(), near(), wide);
    if (marks()[i]?.kind === "text") type(i);
  });

  // --- drawing
  // `who`: which of the photo's texts it is, `many` how many there are
  function one(g, m, W, H, who, many) {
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
    marks().forEach((m, i) => { if (words?.i !== i) one(g, m, b.w, b.h, whos.get(m), texts.length); });
    if (drawing) one(g, drawing.mark, b.w, b.h);
    g.restore();
    g.globalAlpha = 1;
    if (words) { style(); return; }
    if (!now() || !ed.marking()) return;
    // what is picked: its box and the handles that resize it
    const d = devicePixelRatio, at = (p) => [b.x + p.x * b.w, b.y + p.y * b.h];
    if (now().kind !== "arrow") {
      const q = bounds(now(), size(), wide), out = ((now().width ?? 0) * b.w) / 2 + 3 * d, [x, y] = at(q).map((v) => v - out);
      for (const [colour, dash] of [["#0F1F33", []], ["#fff", [5 * d, 4 * d]]]) { g.strokeStyle = colour; g.lineWidth = 1.5 * d; g.setLineDash(dash); g.strokeRect(x, y, q.w * b.w + 2 * out, q.h * b.h + 2 * out); }
      g.setLineDash([]);
    }
    for (const h of Object.values(handles(now(), size(), wide))) {
      const [x, y] = at(h);
      g.beginPath(); g.arc(x, y, 5.5 * d, 0, 2 * Math.PI);
      g.fillStyle = "#fff"; g.fill();
      g.strokeStyle = "#1D4470"; g.lineWidth = 2 * d; g.stroke();
    }
  }

  function key(e) {
    if (e.key === "Escape") {
      if (menu) shut(); else if (drop) drop.stop(); else if (now()) { picked = -1; show(); ed.paint(); } else if (tool !== "select") use("select"); else return false;
      return true;
    }
    if (e.target.closest?.(".c-colour, input[type=range]")) return false;
    if ((e.key === "Delete" || e.key === "Backspace") && now()) { remove(); return true; }
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (by && now()) { const n = e.shiftKey ? 10 : 1; replace(picked, moved(now(), (by[0] * n) / size().w, (by[1] * n) / size().h, size(), wide)); ed.paint(); ed.done(); return true; }
    if (e.key === "[" || e.key === "]") { const i = thick.input; i.value = String(Number(i.value) + (e.key === "]" ? 1 : -1)); i.dispatchEvent(new Event("input")); i.dispatchEvent(new Event("change")); return true; }
    if (e.key.toLowerCase() === "i") { sample(); return true; }
    const t = TOOLS.find((x) => x[2] === e.key.toUpperCase());
    if (t) { use(t[0]); return true; }
    return false;
  }
  show();
  return {
    tools, draw, key, typed,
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
    leave() { shut(); drop?.stop(); unwrite(); letWordsGo(); },
  };
}
