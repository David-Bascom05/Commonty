// The graph of the photo's light (docs/design/photos.md, Adjust: the spec):
// how much of it is of each level, and a warning where detail is lost. Showing
// where paints those places over on the photo, red for too bright, blue for
// black.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { newest } from "./looked.js";
import { penOf } from "./phone.js";

const WIDE = 256, HIGH = 88;
const part = (v) => (v < 0.1 ? "" : `${v < 10 ? v.toFixed(1) : Math.round(v)}%`);

export function graph(ed) {
  let draw = null, asked = "", where = null;
  const ask = newest((tools) => invoke("photos", { action: { do: "graph", id: ed.id, recipe: { tools } } }), (g) => draw?.(g), (e) => ed.wrong(e));
  return {
    tools() {
      const canvas = el("canvas", { role: "img", ariaLabel: "Graph of light" }), dark = el("span", { className: "dark" }), bright = el("span", { className: "bright" });
      where = el("c-button", { label: "Show where", kind: "quiet", size: "tiny", onclick: () => { ed.over = ed.over ? null : { lost: true }; where.label = ed.over ? "Hide" : "Show where"; ed.paint(); } });
      const row = el("div", { className: "ph-lost" }, dark, where, bright);
      draw = (g) => {
        const d = devicePixelRatio, c = penOf(canvas);
        canvas.width = WIDE * d;
        canvas.height = HIGH * d;
        c.scale(d, d);
        // (the two ends are counted beside it: one burnt sky would flatten the rest)
        const most = Math.max(1, ...g.levels.flatMap((l) => l.slice(1, 255)));
        c.globalCompositeOperation = "lighter";
        [["#8a8f98", 0], ["#a02828", 1], ["#208038", 2], ["#2848b0", 3]].forEach(([color, k]) => {
          c.fillStyle = color;
          c.beginPath();
          c.moveTo(0, HIGH);
          g.levels[k].forEach((n, x) => c.lineTo(x + 0.5, HIGH - Math.min(1, Math.sqrt(n / most)) * (HIGH - 2)));
          c.lineTo(WIDE, HIGH);
          c.fill();
        });
        dark.textContent = part(g.lost.dark) && `${part(g.lost.dark)} black`;
        bright.textContent = part(g.lost.bright) && `${part(g.lost.bright)} too bright`;
        where.hidden = !dark.textContent && !bright.textContent && !ed.over;
      };
      where.hidden = true;
      asked = "";
      queueMicrotask(() => ed.paint());
      return el("div", { className: "ph-graph" }, canvas, row);
    },
    // (drawn with the photo: another edit has another graph)
    draw() {
      const now = JSON.stringify(ed.recipe.tools ?? {});
      if (now !== asked) { asked = now; ask.want(ed.recipe.tools ?? {}); }
    },
    let() { if (ed.over) { ed.over = null; if (where) where.label = "Show where"; ed.paint(); } },
    leave() { ask.leave(); },
  };
}
