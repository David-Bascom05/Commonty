// Marking up a photo (docs/design/photos.md, Editing): the tools in the
// editor's strip, and drawing with them over the photo.
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { wordsLayer } from "./words.js";
import { dropper } from "./dropper.js";
import { hex } from "./pixels.js";

const COLOURS = ["#E0A21B", "#B3401F", "#FFFFFF", "#1A1F1C", "#1D5C42", "#1D4470"];

// `ed`, the editor's: its stage, its recipe and where the photo is on the page
export function markup(ed) {
  let tool = "pen", colour = COLOURS[0], drawing = null, start = null, drop = null;
  const words = el("input", { type: "text", className: "ph-input", placeholder: "Text to place", ariaLabel: "Text to place" }); // on the editor's dark strip, which the kit's field has no form for
  const names = ["pen", "highlighter", "arrow", "rect", "ellipse", "text"].map((t) => el("button", { type: "button", className: "ph-btn", value: t, // on the dark strip
    text: t === "rect" ? "Rectangle" : t[0].toUpperCase() + t.slice(1), onclick: () => { tool = t; show(); } }));
  const chips = COLOURS.map((c) => el("button", { type: "button", value: c, ariaLabel: `Colour ${c}`, style: `background:${c}`, onclick: () => { colour = c; show(); } })); // a colour to press, not a button with words
  const own = el("button", { type: "button", hidden: true, onclick: () => { colour = own.value; show(); } }); // the same, for the colour picked
  const dropIt = iconButton("Pick a colour from the photo", "dropper", () => (drop ? drop.stop() : sample()), { key: "I" });
  function show() {
    for (const b of names) b.ariaPressed = String(b.value === tool);
    for (const b of [...chips, own]) b.ariaPressed = String(b.value === colour);
    dropIt.ariaPressed = String(Boolean(drop));
  }
  show();
  function sample() {
    drop = dropper(ed, (c) => {
      drop = null;
      if (c) { colour = own.value = hex(c); own.ariaLabel = `Colour ${colour}`; own.style.background = colour; own.hidden = false; }
      show();
    });
    show();
  }
  const at = (e) => { const p = ed.at(e); return { x: Math.min(1, Math.max(0, p.x)), y: Math.min(1, Math.max(0, p.y)) }; };
  const swap = (m) => { ed.recipe.markup = [...ed.recipe.markup.slice(0, -1), m]; drawing = m; ed.paint(); };
  const add = (m) => { ed.recipe.markup = [...ed.recipe.markup, m]; ed.paint(); };
  const mine = (e) => e.button === 0 && ed.marking() && !e.target.closest?.("button, input");
  ed.stage.addEventListener("pointerdown", (e) => {
    if (!mine(e)) return;
    if (drop) { drop.pick(e); return; }
    const a = at(e);
    if (tool === "text") { const text = words.value.trim(); if (text) { add({ kind: "text", at: a, text, color: colour, size: 0.05 }); ed.done(); } else words.focus(); return; }
    start = a;
    drawing = tool === "pen" || tool === "highlighter" ? { kind: "pen", points: [a], color: colour, width: tool === "highlighter" ? 0.03 : 0.008, highlighter: tool === "highlighter" }
      : tool === "arrow" ? { kind: "arrow", from: a, to: a, color: colour, width: 0.008 } : { kind: tool, rect: { x: a.x, y: a.y, w: 0.001, h: 0.001 }, color: colour, width: 0.008 };
    add(drawing);
    try { ed.stage.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
  });
  ed.stage.addEventListener("pointermove", (e) => {
    if (drop) { drop.move(e); return; }
    if (!drawing) return;
    const a = at(e);
    if (drawing.kind === "pen") swap({ ...drawing, points: [...drawing.points, a] });
    else if (drawing.kind === "arrow") swap({ ...drawing, to: a });
    else swap({ ...drawing, rect: { x: Math.min(start.x, a.x), y: Math.min(start.y, a.y), w: Math.max(0.001, Math.abs(a.x - start.x)), h: Math.max(0.001, Math.abs(a.y - start.y)) } });
  });
  const end = () => { if (drawing) { drawing = null; ed.done(); } };
  ed.stage.addEventListener("pointerup", end);
  ed.stage.addEventListener("pointercancel", end);
  // a second finger zooms: what the first began is no mark
  ed.stage.addEventListener("two", () => { if (drawing) { drawing = null; ed.recipe.markup = ed.recipe.markup.slice(0, -1); ed.paint(); } });

  return {
    tools: el("div", { className: "ph-mk" }, ...names, words, ...chips, own, dropIt),
    // a press that draws nothing moves the photo; here every one draws
    idle: () => false,
    key(e) {
      if (e.key === "Escape" && drop) { drop.stop(); return true; }
      if (e.key.toLowerCase() === "i") { if (drop) drop.stop(); else sample(); return true; }
      return false;
    },
    let() { drop?.stop(); drawing = null; },
    leave() { drop?.stop(); },
    // onto the canvas, where the photo is (`b`, in its pixels)
    draw(g, b) {
      const X = (x) => b.x + x * b.w, Y = (y) => b.y + y * b.h;
      // one that stands outside the picture is not seen there
      g.save();
      g.beginPath();
      g.rect(b.x, b.y, b.w, b.h);
      g.clip();
      for (const m of ed.recipe.markup) {
        g.strokeStyle = g.fillStyle = m.color;
        g.lineWidth = (m.width ?? 0.01) * b.w;
        g.lineCap = g.lineJoin = "round";
        g.globalAlpha = m.highlighter ? 0.45 : 1;
        g.beginPath();
        if (m.kind === "pen") { m.points.forEach((p, i) => (i ? g.lineTo(X(p.x), Y(p.y)) : g.moveTo(X(p.x), Y(p.y)))); g.stroke(); }
        else if (m.kind === "arrow") {
          const [x1, y1, x2, y2] = [X(m.from.x), Y(m.from.y), X(m.to.x), Y(m.to.y)];
          const a = Math.atan2(y2 - y1, x2 - x1), h = g.lineWidth * 4;
          g.moveTo(x1, y1); g.lineTo(x2, y2);
          g.moveTo(x2 - h * Math.cos(a - 0.5), y2 - h * Math.sin(a - 0.5)); g.lineTo(x2, y2); g.lineTo(x2 - h * Math.cos(a + 0.5), y2 - h * Math.sin(a + 0.5));
          g.stroke();
        } else if (m.kind === "rect") g.strokeRect(X(m.rect.x), Y(m.rect.y), m.rect.w * b.w, m.rect.h * b.h);
        else if (m.kind === "ellipse") { g.ellipse(X(m.rect.x + m.rect.w / 2), Y(m.rect.y + m.rect.h / 2), m.rect.w * b.w / 2, m.rect.h * b.h / 2, 0, 0, 2 * Math.PI); g.stroke(); }
        else {
          // drawn by this device as its export draws them, laid on when ready
          const l = wordsLayer(m.text, m.at.x * b.w, m.at.y * b.h, m.size * b.w, m.color, () => ed.paint());
          if (l) g.drawImage(l.canvas, b.x + l.left, b.y + l.top);
        }
      }
      g.restore();
    },
  };
}
