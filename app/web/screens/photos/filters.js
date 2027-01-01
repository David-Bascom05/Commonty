// The editor's filters (docs/design/photos.md, Editing): each some steps of
// CSS filter functions at a strength, after the adjustments. The device draws
// the same (photos-core, recipe.rs, FILTERS; tests/web holds the two alike).
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { css, left } from "./frame.js";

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
let open = null; // whose sliders are shown instead of the filter's

const SIDE = 56; // a small picture's, on the page

// the tab's tools: this photo as it is now, turned, cropped and adjusted, small
// through each filter, and how strong the picked one is
export function filters(ed, picture) {
  const { recipe, src } = ed, px = Math.round(SIDE * devicePixelRatio);
  const small = () => el("canvas", { width: px, height: px });
  // drawn once from the photo, and from that for each
  const one = small(), size = left(src, recipe), k = px / Math.min(size.w, size.h), g = one.getContext("2d", { willReadFrequently: true });
  g.imageSmoothingQuality = "high";
  g.setTransform(new DOMMatrix(`translate(${(px - size.w * k) / 2}px, ${(px - size.h * k) / 2}px) ${css(src, recipe, k)}`));
  g.drawImage(picture, 0, 0, src.w * k, src.h * k);
  const strong = el("c-slider", { label: "Strength", min: 0, max: 100, format: (v) => `${v} %`,
    oninput: (e) => { ed.set({ filter: { ...ed.recipe.filter, strength: e.detail / 100 } }); }, onchange: () => ed.done() });
  const picks = [null, ...Object.keys(FILTERS)].map((name) => {
    const at = small();
    // kept in memory: WebKitGTK paints nothing of a GPU canvas put back in the page
    at.getContext("2d", { willReadFrequently: true }).drawImage(one, 0, 0);
    at.style.filter = lookOf({ ...recipe, filter: name && { name, strength: 1 } });
    const b = iconButton(name ?? "No filter", "photos", () => {
      if (name === (ed.recipe.filter?.name ?? null)) return;
      ed.set({ filter: name && { name, strength: 1 } });
      ed.done();
      show();
    }, { className: "ph-look" });
    b.value = name ?? "";
    b.replaceChildren(at, el("span", { text: name ?? "None" }));
    return b;
  });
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
    const f = ed.recipe.filter;
    for (const b of picks) b.ariaPressed = String(b.value === (f?.name ?? ""));
    strong.disabled = !f;
    strong.value = Math.round((f?.strength ?? 1) * 100);
  }
  show();
  return [el("div", { className: "ph-looks", role: "toolbar", ariaLabel: "Filters" }, ...picks), el("i", { className: "ph-ed-line" }), ...overs, own];
}
