// The editor's Filters (docs/design/photos.md, Filters: the spec): this photo
// through each look, the person's own among them, another photo's colours,
// vignette and grain. All of it is drawn by the device (photos_filters.rs).
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { confirmPopup } from "../../kit/popup.js";
import { toast } from "../../app.js";
import { TABS } from "./tabs.js";
import { askName, askPhoto, askPreset } from "./looks.js";

// What filters were before looks, for an edit that has one: steps of CSS
// filter functions at a strength, after the adjustments. The device draws the
// same (photos-core, recipe.rs, FILTERS; tests/web holds the two alike)
export const FILTERS = {
  Vivid: [["contrast", 1.12], ["saturate", 1.45]],
  Bright: [["brightness", 1.14], ["saturate", 1.08]],
  Warm: [["brightness", 1.03], ["saturate", 1.2], ["sepia", 0.28]],
  Soft: [["brightness", 1.07], ["contrast", 0.86], ["saturate", 0.92]],
  Faded: [["brightness", 1.1], ["contrast", 0.78], ["saturate", 0.72]],
  Vintage: [["brightness", 1.05], ["contrast", 0.92], ["saturate", 0.9], ["sepia", 0.42]],
  Sepia: [["sepia", 0.9]],
  Mono: [["grayscale", 1]],
  Noir: [["brightness", 0.95], ["grayscale", 1], ["contrast", 1.45]],
};
const none = (f) => (f === "sepia" || f === "grayscale" ? 0 : 1);
const round = (v) => Math.round(v * 1e4) / 1e4;

// what the photo is drawn through: its adjustments, then its filter
export function lookOf(r) {
  const own = [["brightness", 1 + r.brightness], ["contrast", 1 + r.contrast], ["saturate", 1 + r.saturation], ["sepia", Math.max(0, r.warmth) * 0.3]];
  const steps = (r.filter && FILTERS[r.filter.name]) || [];
  return [...own, ...steps.map(([f, full]) => [f, none(f) + (full - none(f)) * r.filter.strength])].map(([f, v]) => `${f}(${round(v)})`).join(" ");
}

// what lies over the photo, by the device alone (photos-core, over.rs): each
// slider's name, where it starts, its least, and what it is where nothing is said
const OVER = {
  vignette: [["Vignette", "amount", -100, 0], ["Size", "size", 0, 50], ["Softness", "soft", 0, 50]],
  grain: [["Grain", "amount", 0, 0], ["Size", "size", 0, 25]],
};
let open = null; // whose sliders are shown instead of the look's

const SIDE = 56; // a small picture's, on the page
const ACROSS = 16; // and how many stand side by side on the device's sheet

// the edit without its look: what the small pictures are made of
const under = (r) => { const { look: _, ...tools } = r.tools ?? {}; return { ...r, filter: null, markup: [], tools }; };

// the tab's tools: this photo as it is now, small through each look, and how
// strong the picked one is
export function filters(ed, invoke) {
  const ask = (what) => invoke("photos", { action: { do: "filters", ...what } });
  // what was drawn for this editor, as long as the photo is the same under it
  const had = (ed.looks ??= { said: null, sheet: null, key: "", left: 0 });
  const px = Math.max(16, Math.min(192, Math.round(SIDE * devicePixelRatio)));
  const row = el("div", { className: "ph-looks", role: "toolbar", ariaLabel: "Looks", onscroll: () => { had.left = row.scrollLeft; } });
  const now = () => ed.tool("look");
  const mine = (name) => had.said?.own.find((l) => l.name === name);
  let asked = 0;

  // the device sets a look or a match, as for a program; only the look is
  // taken, and only where nothing else was asked since
  async function set(what) {
    const n = ++asked;
    let a;
    try { a = await ask({ id: ed.id, recipe: ed.recipe, ask: what }); } catch (e) { ed.wrong(e); return; }
    if (n !== asked) return;
    if (a.refused) { ed.wrong(a.refused); return; }
    use(a.recipe.tools?.look ?? null);
    drawn();
  }
  function use(look) {
    ed.set({ filter: null, tools: { ...under(ed.recipe).tools, ...(look ? { look } : {}) } });
    ed.done();
    show();
  }
  const pick = (name) => { if (name === (now()?.name ?? "") && !ed.recipe.filter) return; if (name) set({ look: { name } }); else { asked++; use(null); } };

  const strong = el("c-slider", { label: "Strength", min: 0, max: 200, reset: 100, format: (v) => `${v} %`,
    oninput: (e) => { const l = now(); if (l) { const { v, ...rest } = l; ed.use("look", { ...rest, strength: e.detail }, v); } else if (ed.recipe.filter) ed.set({ filter: { ...ed.recipe.filter, strength: Math.min(1, e.detail / 100) } }); }, onchange: () => ed.done() });

  // one button a look: none, one the edit has that is in no list, the
  // person's own, the app's
  function tiles() {
    const s = had.said;
    if (!s) return;
    const all = [{ name: "" }, ...(s.at ? [{ name: s.at }] : []), ...s.own, ...s.looks];
    // kept in memory: WebKitGTK paints nothing of a GPU canvas put back in the page
    const paint = (at, i) => { if (had.sheet) at.getContext("2d", { willReadFrequently: true }).drawImage(had.sheet, (i % ACROSS) * had.px, Math.floor(i / ACROSS) * had.px, had.px, had.px, 0, 0, px, px); };
    // the same looks: their buttons stay, or a press just then lands on one that is gone
    const there = [...row.childNodes];
    if (there.length === all.length && all.every((l, i) => there[i].value === l.name)) {
      all.forEach((l, i) => { there[i].disabled = l.draws === false; paint(there[i].firstChild, i); });
      return;
    }
    row.replaceChildren(...all.map((l, i) => {
      const at = el("canvas", { width: px, height: px });
      paint(at, i);
      const b = iconButton(l.name || "No look", "photos", () => pick(l.name), { className: "ph-look" });
      b.value = l.name;
      b.disabled = l.draws === false;
      b.replaceChildren(at, el("span", { text: l.name || "None" }));
      return b;
    }));
    row.scrollLeft = had.left;
    show();
    // the one it has is seen, wherever it came to stand
    const on = [...row.childNodes].find((b) => b.ariaPressed === "true"), x = on?.offsetLeft - row.offsetLeft;
    if (on && (x < row.scrollLeft || x + on.offsetWidth > row.scrollLeft + row.clientWidth)) row.scrollLeft = x - row.clientWidth / 2;
    if (row.isConnected) ed.room();
  }
  async function drawn(again = false) {
    const l = now(), listed = had.said && (mine(l?.name) ?? had.said.looks.some((g) => g.name === l?.name));
    const key = JSON.stringify([under(ed.recipe), px, l && !listed ? [l.name, l.tools] : null]);
    if (key === had.key && !again) return;
    had.key = key;
    try {
      if (!had.said) { had.said = await ask({}); tiles(); }
      const { sheet, ...said } = await ask({ id: ed.id, recipe: ed.recipe, side: px });
      const bits = await createImageBitmap(new Blob([Uint8Array.from(atob(sheet), (c) => c.charCodeAt(0))], { type: "image/jpeg" }));
      if (key !== had.key) return;
      Object.assign(had, { said, sheet: bits, px });
      tiles();
    } catch (e) { had.key = ""; ed.wrong(e); }
  }

  const change = async (what, more = {}) => { const a = await ask({ change: what, ...more }); await drawn(true); return a; };
  const more = iconButton("More", "more", async () => {
    const { menu } = await import("../../kit/menu.js"), l = now(), own = mine(l?.name);
    menu(more, [
      { label: "Save as a look", icon: "plus", onpick: () => askName("Save as a look", "", "Save", async (name) => { await change({ make: { name } }, { recipe: ed.recipe }); toast(`${name} is in your looks`); }) },
      { label: "Bring in a Lightroom preset", icon: "download", onpick: () => askPreset(async (preset) => { const a = await change({ import: { preset } }); set({ look: { name: a.name } }); return a; }, ed.wrong) },
      // (once Adjust has a slider for each of its tools: a tab of its own file)
      ...(l && TABS.some((t) => t.name === "Adjust" && t.open) ? [{ label: "Open in Adjust", icon: "adjust", onpick: async () => { const r = ed.recipe; try { const a = await ask({ id: ed.id, recipe: r, open: true }); if (ed.recipe === r) ed.take(a.recipe); } catch (e) { ed.wrong(e); } } }] : []),
      ...(own ? ["-", { label: "Rename", icon: "read", onpick: () => askName("Rename", own.name, "Rename", async (name) => { await change({ rename: { look: own.id, name } }); if (now()?.name === own.name) { const { v, ...rest } = now(); ed.use("look", { ...rest, name }, v); ed.done(); await drawn(true); } }) },
        { label: "Delete", icon: "trash", danger: true, onpick: () => confirmPopup({ title: `Delete ${own.name}?`, text: "Photos that have it stay as they are.", yes: "Delete", onyes: () => change({ delete: { look: own.id } }).catch((e) => { ed.wrong(e); throw e; }) }) }] : []),
    ], { label: "More", align: "end" });
  });
  const match = iconButton("Match a photo", "photos", () => askPhoto((a) => invoke("photos", { action: a }), "Match a photo", ed.id, (id) => set({ match: { id } }), ed.wrong));
  const own = el("div", { className: "ph-over" });
  const overs = Object.entries(OVER).map(([name, rows]) => {
    const b = iconButton(rows[0][0], name, () => { open = open === name ? null : name; show(); ed.room(); });
    b.value = name;
    return b;
  });
  const dots = () => { for (const b of overs) { b.ariaPressed = String(b.value === open); b.classList.toggle("set", Boolean(ed.tool(b.value))); } };
  const sliders = (name) => OVER[name].map(([label, key, min, start]) => el("c-slider", { label, min, max: 100, from: min < 0 ? 0 : min, reset: start, value: ed.tool(name)?.[key] ?? start,
    oninput: (e) => {
      const { v: _, ...now } = ed.tool(name) ?? {}, to = { amount: 0, ...now, [key]: e.detail };
      // (with no amount it is not there, and its size says nothing)
      ed.use(name, to.amount ? to : null);
      dots();
    }, onchange: () => ed.done() }));
  function show() {
    dots();
    own.replaceChildren(...(open ? sliders(open) : [strong]));
    const l = now(), old = ed.recipe.filter;
    for (const b of row.childNodes) b.ariaPressed = String(!old && b.value === (l?.name ?? ""));
    strong.disabled = !l && !old;
    strong.value = l ? Math.round(l.strength ?? 100) : Math.round((old?.strength ?? 1) * 100);
  }
  tiles();
  show();
  drawn();
  requestAnimationFrame(() => { row.scrollLeft = had.left; });
  return [row, match, ...overs, more, own];
}
