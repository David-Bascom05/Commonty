// The editor's Adjust tab (docs/design/photos.md, Adjust: the spec): a group
// at a time, in it a tool at a time, each a symbol with its slider beside it.
// Auto sets the sliders as anyone could and says nothing else to the edit. The
// device draws (looked.js); nothing of the photo is worked out here.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { iconButton } from "../../shared/photo/parts.js";
import { curves } from "./curves.js";
import { mixer } from "./mixer.js";
import { graph } from "./graph.js";
import { masks } from "./masks.js";
import { newest } from "./looked.js";
import { card } from "./editorphone.js";

// name, symbol, the edit's own name, then its least, most and step
const GROUPS = [
  ["Light", [["Exposure", "brightness", "exposure", -5, 5, 0.05], ["Contrast", "contrast", "contrast"], ["Highlights", "highlights", "highlights"], ["Shadows", "shadows", "shadows"], ["Whites", "whites", "whites"], ["Blacks", "blacks", "blacks"]]],
  ["Colour", [["Temperature", "warmth", "temperature"], ["Tint", "tint", "tint"], ["Vibrance", "vibrance", "vibrance"], ["Saturation", "saturation", "saturation"]]],
  ["Detail", [["Sharpen", "sharpen", "sharpen", 0], ["Reduce noise", "noise", "noise", 0], ["Clarity", "clarity", "clarity"], ["Dehaze", "dehaze", "dehaze"]]],
  ["Advanced", [["Curves", "curve", "curves"], ["Colour mixer", "mixer", "mixer"], ["Masks", "mask", "masks"], ["Graph of light", "chart", "graph"]]],
];
const OWN = { curves, mixer, masks: (ed) => masks(ed, GROUPS.slice(0, 3)), graph };
const AUTO = "auto";

export function adjust(ed) {
  let group = "Light", before = "Light", much = 100, panel = null;
  const at = { Light: "exposure", Colour: "temperature", Detail: "sharpen", Advanced: "curves" };
  const own = Object.fromEntries(Object.entries(OWN).map(([name, open]) => [name, open(ed)]));
  // (let go and not answered yet: a step once it is)
  let owed = false;
  const auto = newest((m) => invoke("photos", { action: { do: "auto", id: ed.id, recipe: {}, much: m } }), (sets, last) => {
    ed.useAll(Object.fromEntries(Object.entries(sets).map(([n, amount]) => [n, amount ? { v: 1, amount } : null])));
    if (owed && last) { owed = false; ed.done(); }
    dots();
  }, (e) => { owed = false; ed.wrong(e); });
  const autoAt = (m, step) => { much = m; owed = step; auto.want(m); };

  let picks = [];
  const dots = () => { for (const b of picks) { b.ariaPressed = String(b.value === at[group]); b.classList.toggle("set", Boolean(ed.tool(b.value))); } };
  const put = () => { panel?.let?.(); panel?.close?.(); panel = null; };
  function slider([label, , name, min = -100, max = 100, step = 1]) {
    return el("c-slider", { label, min, max, step, from: 0, reset: 0, value: ed.tool(name)?.amount ?? 0,
      oninput: (e) => { ed.use(name, e.detail ? { amount: e.detail } : null); dots(); }, onchange: () => ed.done() });
  }

  const sliders = () => (at[group] === AUTO ? el("c-slider", { label: "How much", min: 0, max: 100, reset: 100, value: much, oninput: (e) => autoAt(e.detail, false), onchange: (e) => autoAt(e.detail, true) })
    : slider(GROUPS.find(([g]) => g === group)[1].find((t) => t[2] === at[group])));
  const opened = () => { panel = own[at[group]]; return panel.tools(() => dots()); };
  return {
    // a phone's: every tool in one row, by name, and the one in hand over it.
    // A tool with a page of its own has the room to itself, and a way back
    phone() {
      if (OWN[at[group]]) {
        picks = [];
        const back = iconButton("Back to Adjust", "back", () => { put(); group = before; ed.again(); });
        return [[back, el("span", { className: "pe-title", text: GROUPS[3][1].find((t) => t[2] === at[group])[0] })], opened()];
      }
      const named = (label, symbol, name, g) => {
        const b = iconButton(label, symbol, () => { put(); if (OWN[name]) before = group; group = g ?? group; at[group] = name; if (name === AUTO) autoAt(100, true); ed.again(); });
        b.value = name;
        return card(b);
      };
      picks = [named("Auto", "spark", AUTO), ...GROUPS.flatMap(([g, list]) => list.map(([label, symbol, name]) => named(label, symbol, name, g)))];
      dots();
      return [[sliders()], picks];
    },
    tools() {
      const list = GROUPS.find(([g]) => g === group)[1];
      const tabs = el("c-tabs", { className: "ph-groups", active: group, tabs: GROUPS.map(([key]) => ({ key, label: key })), onchange: (e) => { put(); group = e.detail; ed.again(); } });
      const wand = iconButton("Auto", "spark", () => { put(); at[group] = AUTO; autoAt(100, true); ed.again(); });
      wand.value = AUTO;
      picks = [wand, ...list.map(([label, symbol, name]) => Object.assign(iconButton(label, symbol, () => { put(); at[group] = name; ed.again(); }), { value: name }))];
      dots();
      const picked = at[group], shown = [OWN[picked] ? opened() : sliders()];
      return [el("div", { className: "ph-adjust" }, tabs, el("div", { className: "ph-adjusts" }, ...picks, ...(OWN[picked] ? [] : [el("i", { className: "ph-ed-line" }), ...shown])), ...(OWN[picked] ? shown : []))];
    },
    let() { panel?.let?.(); },
    idle: (e) => panel?.idle?.(e) ?? true,
    key: (e) => panel?.key?.(e) ?? false,
    draw: (g, b) => panel?.draw?.(g, b),
    leave() { put(); auto.leave(); for (const o of Object.values(own)) o.leave?.(); },
  };
}
