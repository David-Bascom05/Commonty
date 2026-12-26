// The editor (docs/design/photos.md, Editing). Loaded by photos.js only.
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { iconButton } from "../../shared/photo/parts.js";
import { invoke, go, fail, toast } from "../../app.js";
import { ready, screenUrl, decoded, forgetMonths, nowIn, leftHidden } from "./photos.js";
import { steps, plain, same } from "./steps.js";

// Words on a photo drawn by this device's renderer (photos-render, layer),
// the one its export uses, so the editor shows exactly what saving makes on
// every window engine: the words alone, laid over the editor's canvas. A
// layer not made yet is asked for and `then` called once it is
const layers = new Map(); // what and where -> { canvas, left, top } | null | "asked"
const MOST_LAYERS = 32;
function wordsLayer(text, x, y, px, color, then) {
  const key = JSON.stringify([text, x, y, px, color]);
  const had = layers.get(key);
  if (had !== undefined) return had === "asked" ? null : had;
  layers.set(key, "asked");
  while (layers.size > MOST_LAYERS) layers.delete(layers.keys().next().value);
  window.__wordsAsked = (window.__wordsAsked ?? 0) + 1;
  const asked = performance.now();
  invoke("photos", { action: { do: "textLayer", text, x, y, px } }).then((l) => {
    window.__wordsMs = performance.now() - asked;
    window.__wordsRenderMs = (l.renderUs ?? 0) / 1000;
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
    const cover = Uint8Array.from(atob(l.cover), (c) => c.charCodeAt(0));
    let made = null;
    if (l.width && l.height) {
      const d = new ImageData(l.width, l.height);
      for (let i = 0; i < cover.length; i++) { d.data[4 * i] = r; d.data[4 * i + 1] = g; d.data[4 * i + 2] = b; d.data[4 * i + 3] = cover[i]; }
      const canvas = el("canvas", { width: l.width, height: l.height });
      canvas.getContext("2d").putImageData(d, 0, 0);
      made = { canvas, left: l.left, top: l.top };
    }
    layers.set(key, made);
    then();
  }).catch((e) => { layers.delete(key); fail(e); }).finally(() => { window.__wordsDrawn = (window.__wordsDrawn ?? 0) + 1; });
  return null;
}

// Editing: rotate, crop and straighten, the four adjustments and markup,
// kept as a recipe; the original is never touched. Every step can be undone,
// "Revert to original" too, and nothing is kept until Save.
export const photoEdit = {
  frame: "app",
  service: "Photos",
  render(p) {
    nowIn(p.view === "hidden");
    let recipe = plain(), history = steps(recipe), saved = plain();
    // back to the photo; asked first only where edits would be lost
    const out = () => go("photo", { id: p.id, view: p.view, month: p.month });
    const leave = () => {
      if (same(recipe, saved)) { out(); return; }
      confirmPopup({ title: "Discard your edits?", text: "What you changed since the last save is not kept.", yes: "Discard", onyes: async () => out() });
    };
    // an open question takes its own Escape (kit/popup.js)
    const keys = (k) => {
      if (k.key !== "Escape" || k.defaultPrevented || document.querySelector(".c-veil")) return;
      k.preventDefault();
      if (k.target === words) words.blur(); else leave();
    };
    document.addEventListener("keydown", keys);
    photoEdit.leave = () => { document.removeEventListener("keydown", keys); leftHidden(); };
    const done = () => history.push(recipe);
    const holder = el("div", { className: "ph-edit-img" });
    ready().then(() => decoded(screenUrl(p.id))).then((i) => { if (i) { i.alt = ""; holder.replaceChildren(i); drawMarks(); } });
    // what was saved of its edits, to go on from or to undo
    ready().then(() => invoke("photos", { action: { do: "details", id: p.id } })).then((d) => {
      saved = { ...plain(), ...(d.edits ?? {}) };
      history = steps(saved);
      to(structuredClone(saved));
      panel.inert = false;
    }, fail);
    // markup is drawn on a canvas over the picture, from the recipe
    const svg = el("canvas", { className: "ph-mark" });
    const canvas = el("div", { className: "ph-edit-stage" }, holder, svg);
    const look = () => {
      holder.style.filter = `brightness(${1 + recipe.brightness}) contrast(${1 + recipe.contrast}) saturate(${1 + recipe.saturation}) sepia(${Math.max(0, recipe.warmth) * 0.3})`;
      canvas.style.transform = `rotate(${recipe.turns * 90 + recipe.straighten}deg) scaleX(${recipe.flip ? -1 : 1})`;
    };
    const sliders = [];
    const slider = (label, key, min = -100, max = 100) => {
      const times = key === "straighten" ? 1 : 100;
      const input = el("input", { type: "range", min, max, value: 0, oninput: () => { recipe[key] = Number(input.value) / times; look(); }, onchange: done });
      sliders.push(() => { input.value = String(recipe[key] * times); });
      return el("label", { className: "ph-slider" }, el("span", { text: label }), input);
    };
    // another step of what was done, shown everywhere
    const to = (r) => { if (!r) return; recipe = r; for (const s of sliders) s(); look(); drawMarks(); };
    let tool = "pen", colour = "#E0A21B", drawing = null;
    const words = el("input", { type: "text", className: "ph-input", placeholder: "Text to place", ariaLabel: "Text to place" });
    const tools = el("div", { className: "ph-tools" }, ...["pen", "highlighter", "arrow", "rect", "ellipse", "text"].map((t) =>
      el("button", { type: "button", className: "ph-btn", text: t === "rect" ? "Rectangle" : t[0].toUpperCase() + t.slice(1), onclick: () => { tool = t; } })));
    const colours = el("div", { className: "ph-colours" }, ...["#E0A21B", "#B3401F", "#FFFFFF", "#1A1F1C", "#1D5C42", "#1D4470"].map((c) =>
      el("button", { type: "button", ariaLabel: `Colour ${c}`, style: `background:${c}`, onclick: () => { colour = c; } })));
    const at = (e) => { const r = svg.getBoundingClientRect(); return { x: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), y: Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)) }; };
    const drawMarks = () => {
      const r = svg.getBoundingClientRect();
      svg.width = Math.max(1, Math.round(r.width * devicePixelRatio));
      svg.height = Math.max(1, Math.round(r.height * devicePixelRatio));
      const g = svg.getContext("2d");
      const W = svg.width, H = svg.height;
      for (const m of recipe.markup) {
        g.strokeStyle = g.fillStyle = m.color;
        g.lineWidth = (m.width ?? 0.01) * W;
        g.lineCap = g.lineJoin = "round";
        g.globalAlpha = m.highlighter ? 0.45 : 1;
        g.beginPath();
        if (m.kind === "pen") { m.points.forEach((p, i) => (i ? g.lineTo(p.x * W, p.y * H) : g.moveTo(p.x * W, p.y * H))); g.stroke(); }
        else if (m.kind === "arrow") {
          const [x1, y1, x2, y2] = [m.from.x * W, m.from.y * H, m.to.x * W, m.to.y * H];
          const a = Math.atan2(y2 - y1, x2 - x1), h = g.lineWidth * 4;
          g.moveTo(x1, y1); g.lineTo(x2, y2);
          g.moveTo(x2 - h * Math.cos(a - 0.5), y2 - h * Math.sin(a - 0.5)); g.lineTo(x2, y2); g.lineTo(x2 - h * Math.cos(a + 0.5), y2 - h * Math.sin(a + 0.5));
          g.stroke();
        } else if (m.kind === "rect") { g.strokeRect(m.rect.x * W, m.rect.y * H, m.rect.w * W, m.rect.h * H); }
        else if (m.kind === "ellipse") { g.ellipse((m.rect.x + m.rect.w / 2) * W, (m.rect.y + m.rect.h / 2) * H, m.rect.w * W / 2, m.rect.h * H / 2, 0, 0, 2 * Math.PI); g.stroke(); }
        else {
          // drawn by this device as its export draws them, laid on when ready
          const l = wordsLayer(m.text, m.at.x * W, m.at.y * H, m.size * W, m.color, drawMarks);
          if (l) g.drawImage(l.canvas, l.left, l.top);
        }
      }
      g.globalAlpha = 1;
    };
    svg.addEventListener("pointerdown", (e) => {
      const a = at(e);
      if (tool === "text") { const text = words.value.trim(); if (text) { recipe.markup.push({ kind: "text", at: a, text, color: colour, size: 0.05 }); done(); drawMarks(); } else words.focus(); return; }
      drawing = tool === "pen" || tool === "highlighter" ? { kind: "pen", points: [a], color: colour, width: tool === "highlighter" ? 0.03 : 0.008, highlighter: tool === "highlighter" }
        : tool === "arrow" ? { kind: "arrow", from: a, to: a, color: colour, width: 0.008 } : { kind: tool, rect: { x: a.x, y: a.y, w: 0.001, h: 0.001 }, color: colour, width: 0.008, start: a };
      recipe.markup.push(drawing);
      svg.setPointerCapture(e.pointerId);
    });
    svg.addEventListener("pointermove", (e) => {
      if (!drawing) return;
      const a = at(e);
      if (drawing.kind === "pen") drawing.points.push(a);
      else if (drawing.kind === "arrow") drawing.to = a;
      else { const s = drawing.start; drawing.rect = { x: Math.min(s.x, a.x), y: Math.min(s.y, a.y), w: Math.max(0.001, Math.abs(a.x - s.x)), h: Math.max(0.001, Math.abs(a.y - s.y)) }; }
      drawMarks();
    });
    svg.addEventListener("pointerup", () => { if (!drawing) return; delete drawing.start; drawing = null; done(); });
    const keep = async () => {
      const r = { ...recipe, markup: recipe.markup.map(({ start, ...m }) => m) };
      // nothing left of the edits: the photo has none, on every device
      try { await invoke("photos", { action: { do: "edit", id: p.id, recipe: same(r, plain()) ? null : r } }); forgetMonths(); toast("Saved"); out(); } catch (e) { fail(e); }
    };
    const revert = el("button", { type: "button", className: "ph-btn", text: "Revert to original", onclick: () => { to(plain()); done(); } });
    const save = el("button", { type: "button", className: "ph-btn primary", text: "Save", onclick: keep });
    const cancel = el("button", { type: "button", className: "ph-btn", text: "Cancel", onclick: leave }); // as Save beside it
    const back = iconButton("Back", "back", leave, { key: "Esc", className: "ph-edit-back" });
    // still until the saved edits are in; Back and Escape never are
    const panel = el("aside", { className: "ph-edit-panel", inert: true },
      el("h2", { text: "Crop and rotate" }),
      el("div", { className: "ph-tools" }, el("button", { type: "button", className: "ph-btn", text: "Rotate", onclick: () => { recipe.turns = (recipe.turns + 1) % 4; done(); look(); } }),
        el("button", { type: "button", className: "ph-btn", text: "Flip", onclick: () => { recipe.flip = !recipe.flip; done(); look(); } })),
      slider("Straighten", "straighten", -45, 45),
      el("h2", { text: "Adjust" }), slider("Brightness", "brightness"), slider("Contrast", "contrast"), slider("Warmth", "warmth"), slider("Saturation", "saturation"),
      el("h2", { text: "Markup" }), tools, words, colours,
      el("button", { type: "button", className: "ph-btn", text: "Undo", onclick: () => to(history.undo()) }),
      el("span", { className: "grow" }),
      revert, el("div", { className: "ph-edit-end" }, cancel, save));
    return el("div", { className: "ph-edit" }, el("div", { className: "ph-edit-left" }, back, canvas), panel);
  },
};
