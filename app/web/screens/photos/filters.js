// The editor's Filters (docs/design/photos.md, Filters: the spec): this photo
// through each look, the person's own among them, another photo's colours,
// vignette and grain. All of it is drawn by the device (photos_filters.rs).
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { confirmPopup } from "../../kit/popup.js";
import { toast } from "../../app.js";
import { TABS } from "./tabs.js";
import { SIDE, askName, askPhoto, askPreset, lookTiles, paintTiles, readSheet } from "./looks.js";

const round = (v) => Math.round(v * 1e4) / 1e4;
// what the page draws the photo through: the four adjustments from before tools
export const lookOf = (r) => `brightness(${round(1 + r.brightness)}) contrast(${round(1 + r.contrast)}) saturate(${round(1 + r.saturation)}) sepia(${round(Math.max(0, r.warmth) * 0.3)})`;

// what lies over the photo, by the device alone (photos-core, over.rs): each
// slider's name, where it starts, its least, and what it is where nothing is said
const OVER = {
  vignette: [["Vignette", "amount", -100, 0], ["Size", "size", 0, 50], ["Softness", "soft", 0, 50]],
  grain: [["Grain", "amount", 0, 0], ["Size", "size", 0, 25]],
};
let open = null; // whose sliders are shown instead of the look's

// the edit without its look: what the small pictures are made of
const under = (r) => { const { look: _, ...tools } = r.tools ?? {}; return { ...r, markup: [], tools }; };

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
    ed.set({ tools: { ...under(ed.recipe).tools, ...(look ? { look } : {}) } });
    ed.done();
    show();
  }
  const pick = (name) => { if (name === (now()?.name ?? "")) return; if (name) set({ look: { name } }); else { asked++; use(null); } };

  const strong = el("c-slider", { label: "Strength", min: 0, max: 200, reset: 100, format: (v) => `${v} %`,
    oninput: (e) => { const l = now(); if (l) { const { v, ...rest } = l; ed.use("look", { ...rest, strength: e.detail }, v); } }, onchange: () => ed.done() });

  function tiles() {
    const s = had.said;
    if (!s) return;
    // the same looks: their buttons stay, or a press just then lands on one that is gone
    if (paintTiles([...row.childNodes], s, had.sheet, had.px, px)) return;
    row.replaceChildren(...lookTiles(s, had.sheet, had.px, px, pick));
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
      const bits = await readSheet(sheet);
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
    const l = now();
    for (const b of row.childNodes) b.ariaPressed = String(b.value === (l?.name ?? ""));
    strong.disabled = !l;
    strong.value = Math.round(l?.strength ?? 100);
  }
  tiles();
  show();
  drawn();
  requestAnimationFrame(() => { row.scrollLeft = had.left; });
  return [row, match, ...overs, more, own];
}
