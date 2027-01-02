// The collage's tools, one strip a tab (collage.js): how it is laid out, its
// shape, its look, its pages and photos, and what is done to one photo.
"use strict";

import { el } from "../../../kit/dom.js";
import { iconButton } from "../../../shared/photo/parts.js";
import { colourChip, popover } from "../pieces.js";
import { leastZoom } from "./cells.js";
import { offered } from "./good.js";
import { ask } from "./ask.js";

const act = (label, name, onclick, key) => iconButton(label, name, onclick, { key });
const line = () => el("i", { className: "ph-ed-line" });
let parts = null;
export const collageParts = () => (parts ??= ask({ do: "collageParts" }).catch((e) => { parts = null; throw e; }));

// small pictures of the collage as something would make it, one after another,
// so that they never hold up what the person does
let drawing = Promise.resolve();
function small(img, action, alive) {
  drawing = drawing.then(async () => {
    if (!alive()) return;
    const d = await ask({ do: "collagePreview", ...action, width: Math.round(64 * Math.min(2, devicePixelRatio)) });
    Object.assign(img, { src: `data:image/jpeg;base64,${d.jpeg}` });
  }).catch(() => { img.parentNode?.classList.add("lost"); });
}

// templates: each with this page's own photos in it
export function layout({ it, page, turn, change, wrong }) {
  const p = page(), list = el("div", { className: "co-list", role: "group", ariaLabel: "Templates" });
  collageParts().then(({ templates }) => {
    const all = [{ id: null, name: "Grid", group: "" }, ...offered(templates, p.tiles.length, p.template)];
    list.replaceChildren(...all.map((t) => {
      const on = !p.free && (p.template ?? null) === t.id, img = el("img", { alt: "" });
      const b = el("button", { type: "button", className: "co-card", ariaPressed: String(on), onclick: () => change({ do: "template", page: p.id, template: t.id }) }, el("span", {}, img), el("b", { text: t.name })); // a picture of the page with its name: the kit has no such tile
      if (on) requestAnimationFrame(() => { list.scrollLeft = b.offsetLeft - list.clientWidth / 2 + b.offsetWidth / 2; });
      small(img, { collage: it.now, page: p.id, change: { do: "template", page: p.id, template: t.id } }, () => list.isConnected);
      return b;
    }));
  }, wrong);
  const free = act("Loose photos", "spread", () => change({ do: "free", page: p.id, on: !p.free }));
  free.ariaPressed = String(Boolean(p.free));
  return [act("Shuffle", "shuffle", () => change({ do: "shuffle", page: p.id }), "S"), free, line(), list, turn];
}

const same = (a, b) => a.w === b.w && a.h === b.h && (a.unit ?? "px") === (b.unit ?? "px");
const said = (s) => (s.unit === "mm" ? `${s.w} × ${s.h} mm` : `${s.w} × ${s.h}`);
export function shape({ it, change, wrong }) {
  const list = el("div", { className: "co-list", role: "group", ariaLabel: "Shapes" }), now = it.now.size;
  const own = el("c-button", { label: "Own size", size: "small", variant: "secondary", onclick: async () => {
    let unit = now.unit ?? "px";
    const n = (label, value) => el("c-field", { label, type: "number", value: String(value), min: 1 });
    const w = n("Width", now.w), h = n("Height", now.h), bleed = n("Bleed, mm", now.bleed ?? 0);
    const units = el("c-tabs", { tabs: [{ key: "px", label: "Pixels" }, { key: "mm", label: "Millimetres" }], active: unit, ariaLabel: "In" });
    const shows = () => { bleed.hidden = unit !== "mm"; };
    units.addEventListener("change", (e) => { unit = e.detail; shows(); });
    shows();
    const box = await popover(own, { label: "Own size", side: "top", body: [units, el("div", { className: "co-two" }, w, h), bleed,
      el("c-button", { label: "Use it", size: "small", onclick: () => { change({ do: "size", size: { w: Number(w.value), h: Number(h.value), unit, ...(unit === "mm" && Number(bleed.value) ? { bleed: Number(bleed.value) } : {}) } }).then((ok) => ok && box.close()); } })] });
  } });
  collageParts().then(({ sizes }) => {
    let kind = "";
    list.replaceChildren(...sizes.flatMap((s) => {
      const k = 34 / Math.max(s.size.w, s.size.h), on = same(s.size, now);
      const b = el("button", { type: "button", className: "co-shape", ariaPressed: String(on), title: said(s.size), onclick: () => change({ do: "size", size: { ...s.size, ...(s.size.unit === "mm" && now.bleed ? { bleed: now.bleed } : {}) } }) }, // a drawing of the shape: the kit has no such tile
        el("span", {}, el("i", { style: `width:${Math.round(s.size.w * k)}px;height:${Math.round(s.size.h * k)}px` })), el("b", { text: s.name }));
      if (on) requestAnimationFrame(() => { list.scrollLeft = b.offsetLeft - list.clientWidth / 2 + b.offsetWidth / 2; });
      const first = s.kind !== kind;
      kind = s.kind;
      return first ? [el("h3", { text: kind }), b] : [b];
    }));
  }, wrong);
  return [list, own];
}

const COLORS = ["#FFFFFF", "#F4EBDD", "#FBD9DF", "#CFE6DA", "#CFE0F2", "#F5B700", "#1D4470", "#1B2420"];
const PAPERS = [["plain", "Paper"], ["kraft", "Kraft"], ["dots", "Dots"], ["lines", "Lines"], ["squares", "Squares"]];
export function looks({ page, set, turn }) {
  const p = page();
  const slide = (label, key, max, k = 1) => el("c-slider", { label, min: 0, max, step: max / 100, value: p[key] ?? 0, format: (v) => String(Math.round((v / max) * 100)),
    oninput: (e) => set((q) => { q[key] = e.detail * k; }, false), onchange: () => set(() => {}) });
  const border = () => el("div", { className: "co-border" }, el("c-slider", { label: "Border", min: 0, max: 0.04, step: 0.001, value: p.border?.width ?? 0, format: (v) => String(Math.round(v * 2500)),
    oninput: (e) => set((q) => { if (e.detail) q.border = { color: q.border?.color ?? "#FFFFFF", width: e.detail }; else delete q.border; }, false), onchange: () => set(() => {}) }),
  colourChip({ label: "Border colour", color: p.border?.color ?? "#FFFFFF", oninput: (c) => set((q) => { q.border = { width: q.border?.width || 0.006, color: c }; }, false), onchange: () => set(() => {}) }));
  const spacing = el("c-button", { label: "Spacing", size: "small", variant: "secondary", onclick: () => {
    popover(spacing, { label: "Spacing", side: "top", className: "pc-style", body: [slide("Between", "gap", 0.1), slide("Round the edge", "edge", 0.12), slide("Corners", "round", 0.15), border()] });
  } });
  const g = p.ground, to = (ground) => { set((q) => { q.ground = ground; }); turn(); };
  const dot = (label, on, style, onclick) => el("button", { type: "button", className: "co-dot", ariaLabel: label, title: label, ariaPressed: String(on), style, onclick }); // a background's own colour: the kit has no such dot
  const colors = COLORS.map((c) => dot(c, g.kind === "color" && g.color === c, `background:${c}`, () => to({ kind: "color", color: c })));
  const papers = PAPERS.map(([paper, label]) => { const b = dot(label, g.kind === "paper" && g.paper === paper, "", () => to({ kind: "paper", paper })); b.classList.add(`p-${paper}`); return b; });
  const own = colourChip({ label: "Any colour", color: g.kind === "color" ? g.color : "#8FB3D9", oninput: (c) => set((q) => { q.ground = { kind: "color", color: c }; }, false), onchange: () => set(() => {}) });
  own.classList.add("any");
  const fade = el("c-button", { label: "Two colours", size: "small", variant: g.kind === "fade" ? "primary" : "secondary", onclick: () => {
    if (g.kind !== "fade") { to({ kind: "fade", from: "#FFD9A0", to: "#E5788A", turn: 0 }); return; }
    const end = (key, label) => el("div", { className: "pc-line" }, el("span", { text: label }), colourChip({ label, color: g[key], oninput: (c) => set((q) => { q.ground[key] = c; }, false), onchange: () => set(() => {}) }));
    popover(fade, { label: "Two colours", side: "top", className: "pc-style", body: [end("from", "From"), end("to", "To"), el("c-slider", { label: "Direction", min: 0, max: 360, step: 15, value: g.turn ?? 0, format: (v) => `${v}°`, oninput: (e) => set((q) => { q.ground.turn = e.detail; }, false), onchange: () => set(() => {}) })] });
  } });
  const blur = el("c-button", { label: "Blurred photo", size: "small", variant: g.kind === "photo" ? "primary" : "secondary", disabled: !p.tiles.length, onclick: () => {
    // pressed again, the next photo's
    const i = p.tiles.findIndex((t) => t.id === g.tile);
    to({ kind: "photo", tile: p.tiles[g.kind === "photo" ? (Math.max(0, i) + 1) % p.tiles.length : 0].id, dim: 0 });
  } });
  return [spacing, line(), el("div", { className: "co-dots" }, ...colors, own, ...papers), line(), fade, blur];
}

// pages and the photos on them
export function pages({ it, page, show, add, change }) {
  const all = it.now.pages, i = all.findIndex((p) => p.id === page().id);
  const list = el("div", { className: "co-list", role: "group", ariaLabel: "Pages" }, ...all.map((p, n) => {
    const img = el("img", { alt: "" }), b = el("button", { type: "button", className: "co-card co-sheet", ariaPressed: String(n === i), ariaLabel: `Page ${n + 1}`, onclick: () => show(p.id) }, el("span", {}, img), el("b", { text: String(n + 1) })); // a picture of the page: the kit has no such tile
    small(img, { collage: it.now, page: p.id }, () => list.isConnected);
    return b;
  }));
  return [el("c-button", { label: "Add photos", icon: "plus", size: "small", onclick: () => add(page().id) }), line(), list,
    el("c-button", { label: "New page", icon: "plus", size: "small", variant: "secondary", onclick: () => add(null) }),
    all.length > 1 ? act("Remove page", "trash", () => change({ do: "removepage", page: page().id })) : null].filter(Boolean);
}

const plain = { turns: 0, flip: false, straighten: 0, crop: null, brightness: 0, contrast: 0, warmth: 0, saturation: 0, trim: null, markup: [] };
const FRAMES = [["None", null], ["White", { color: "#FFFFFF", width: 0.04 }], ["Instant", { color: "#FFFFFF", width: 0.05, foot: 0.18, shadow: true }], ["Black", { color: "#1B2420", width: 0.03 }], ["Gold", { color: "#C9A24B", width: 0.03 }]];
// one photo's tools
export function photoTools({ page, tile, set, stage, replace, remove, order, all, whole, wrong }) {
  const t = tile(), c = stage.cell(t.id), p = page();
  // (turned: so is its shape, and where the eye and its faces are)
  const turnBy = () => set((x) => {
    x.edit = { ...plain, ...(x.edit ?? {}), turns: ((x.edit?.turns ?? 0) + 1) % 4 };
    [x.w, x.h] = [x.h, x.w];
    x.focus = [1 - x.focus[1], x.focus[0]];
    if (x.faces) x.faces = x.faces.map((f) => ({ x: 1 - f.y - f.h, y: f.x, w: f.h, h: f.w }));
    delete x.view;
  });
  const mirror = () => set((x) => {
    const e = { ...plain, ...(x.edit ?? {}) };
    // (a photo on its side is mirrored the other way: turned twice more)
    x.edit = { ...e, flip: !e.flip, turns: (4 - e.turns) % 4, straighten: -e.straighten, crop: e.crop && { ...e.crop, x: 1 - e.crop.x - e.crop.w } };
    x.focus = [1 - x.focus[0], x.focus[1]];
    if (x.faces) x.faces = x.faces.map((f) => ({ ...f, x: 1 - f.x - f.w }));
    if (x.view) x.view = { ...x.view, x: 1 - x.view.x };
  });
  const lookNow = () => tile().edit?.tools?.look ?? null;
  const give = (x, look) => { const { look: _, ...tools } = x.edit?.tools ?? {}; x.edit = { ...plain, ...(x.edit ?? {}), tools: look ? { ...tools, look } : tools }; };
  const look = el("c-button", { label: lookNow()?.name ?? "Look", size: "small", variant: "secondary", icon: "filters", onclick: async () => {
    const { menu } = await import("../../../kit/menu.js"), now = lookNow()?.name ?? null;
    const pick = async (name) => { const to = name && (await ask({ do: "filters", look: name })).tool; set((x) => give(x, to)); look.label = name ?? "Look"; };
    try {
      const { own, looks } = await ask({ do: "filters" });
      menu(look, [...[null, ...[...own, ...looks].filter((l) => l.draws).map((l) => l.name)].map((name) => ({ label: name ?? "No look", checked: name === now, onpick: () => pick(name).catch(wrong) })), "-",
        { label: "This one on every photo", onpick: () => { const l = lookNow(); all((x) => give(x, l)); } }], { label: "Look" });
    } catch (e) { wrong(e); }
  } });
  const frame = el("c-button", { label: "Frame", size: "small", variant: "secondary", onclick: async () => {
    const { menu } = await import("../../../kit/menu.js"), now = JSON.stringify(tile().frame ?? null);
    const give = (x, f) => { if (f) x.frame = { ...f }; else delete x.frame; };
    menu(frame, [...FRAMES.map(([label, f]) => ({ label, checked: JSON.stringify(f) === now, onpick: () => set((x) => give(x, f)) })), "-", { label: "This one on every photo", onpick: () => all((x) => give(x, tile().frame)) }], { label: "Frame" });
  } });
  const zoom = c && !p.free ? el("c-slider", { label: "Size", bare: true, min: Math.round(leastZoom(t, c.w, c.h) * 100), max: 400, value: Math.round((t.view?.zoom ?? 1) * 100), reset: 100, format: (v) => `${v} %`, title: "Size",
    oninput: (e) => stage.scaled({ tile: t.id }, e.detail / 100 / (tile().view?.zoom ?? 1)) }) : null;
  const lock = p.free ? act("Lock", "padlock", () => { set((x) => { if (x.locked) delete x.locked; else x.locked = true; }); lock.ariaPressed = String(Boolean(tile().locked)); }) : null;
  if (lock) lock.ariaPressed = String(Boolean(t.locked));
  return [zoom, whole ? act("Edit photo", "adjust", whole, "E") : null, act("Turn", "turn-right", turnBy, "R"), act("Mirror", "flip", mirror), look, frame, ...(p.free ? [act("Forward", "to-front", () => order(1), "]"), act("Backward", "to-back", () => order(-1), "["), lock] : []), act("Replace", "repicture", replace), act("Remove", "trash", remove, "Delete")].filter(Boolean);
}
