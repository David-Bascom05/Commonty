// Adjust's colour mixer (docs/design/photos.md, Adjust: the spec): hue,
// saturation and lightness of eight colours, one at a time, and a picker that
// takes the colour from the photo.
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { dropper } from "./dropper.js";
import { COLOURS, colourOf } from "./sums.js";

const big = (s) => s[0].toUpperCase() + s.slice(1);

export function mixer(ed) {
  let which = "red", drop = null;
  const now = () => ed.tool("mixer")?.[which] ?? [0, 0, 0];

  return {
    tools(changed) {
      const picks = COLOURS.map((c) => el("button", { type: "button", className: `ph-act ph-dot ${c}`, ariaLabel: big(c), title: big(c), onclick: () => { which = c; show(); } }, el("i"))); // a dot of its colour, which no kit button has
      const pick = iconButton("Pick a colour from the photo", "dropper", () => {
        if (drop) { drop.stop(); return; }
        drop = dropper(ed, (c) => {
          drop = null;
          pick.ariaPressed = "false";
          const name = c && colourOf(c);
          if (name) { which = name; show(); } else if (c) ed.waits("That place has no colour of its own");
        });
        pick.ariaPressed = "true";
      });
      const sliders = ["Hue", "Saturation", "Lightness"].map((label, i) => el("c-slider", { label, min: -100, max: 100, from: 0, reset: 0, value: now()[i],
        oninput: (e) => {
          const all = { ...ed.tool("mixer") }, mine = now().map((v, n) => (n === i ? e.detail : v));
          delete all.v;
          if (mine.some(Boolean)) all[which] = mine; else delete all[which];
          ed.use("mixer", Object.keys(all).length ? all : null);
          changed();
          dots();
        }, onchange: () => ed.done() }));
      const dots = () => picks.forEach((b, i) => { b.ariaPressed = String(COLOURS[i] === which); b.classList.toggle("set", Boolean(ed.tool("mixer")?.[COLOURS[i]])); });
      const show = () => { dots(); sliders.forEach((s, i) => { s.value = now()[i]; }); };
      show();
      return el("div", { className: "ph-mixer" }, el("div", { className: "ph-dots" }, ...picks, pick), el("div", { className: "ph-three" }, ...sliders));
    },
    idle: () => !drop,
    let() { drop?.stop(); },
  };
}
