// 3D files in the frame (open.js): a part, or a part before and after.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { menuButton } from "../../kit/menu.js";
import "../../kit/button.js";
import "../../kit/iconbutton.js";
import { view3d, NoPicture, FACES } from "./view3d.js";

adopt("preview-3d", `
.pv-3d { position: relative; height: clamp(300px, calc(100vh - 330px), 900px); background: linear-gradient(var(--paper), var(--ground)); }
.pv.change .pv-3d { height: clamp(300px, 56vh, 640px); }
.pv-canvas { display: block; width: 100%; height: 100%; touch-action: none; cursor: grab; outline-offset: -2px; }
.pv-canvas.held { cursor: grabbing; }
.pv-cube { position: absolute; top: var(--s1); right: var(--s1); width: 92px; height: 92px; }
@media (max-width: 640px) { .pv-3d, .pv.change .pv-3d { height: min(62vh, 460px); } }
`);

const length = (v) => (v >= 1000 ? v.toFixed(0) : v >= 100 ? v.toFixed(1) : v >= 0.1 || v === 0 ? v.toFixed(2) : v.toPrecision(2)).replace(/(\.\d*?)0+$/, "$1").replace(/\.$/, "");
export const sizes = ({ min, max }) => `${min.map((v, k) => length(Math.round((max[k] - v) * 1e5) / 1e5)).join(" × ")} mm`;

export function make({ of, root, body, size, tools, offer, plainly }) {
  let eye;
  // the first of these in a browser takes it a moment: made while the file is read
  try { eye = view3d({ gone: plainly }); } catch (e) { throw e instanceof NoPicture ? Object.assign(e, { said: "This device can't draw 3D here." }) : e; }
  const models = {};
  const keys = el("span", { className: "pv-keys", hidden: true }, el("span", { className: "pv-key", text: "Added" }), el("span", { className: "pv-key gone", text: "Removed" }));
  function drawn(model) {
    if (!eye.root.isConnected) {
      body.replaceChildren(eye.root);
      const edges = el("c-iconbutton", { icon: "cube", label: "Edges", size: "small", pressed: true, onclick: () => { eye.edges = !eye.edges; edges.pressed = eye.edges; } });
      const views = menuButton(el("c-button", { label: "View", variant: "quiet", size: "small" }), () => [...FACES.map(([label, from]) => ({ label, onpick: () => eye.from(from) })), "-", { label: "Corner", onpick: () => eye.from([1, -1, 1]) }], { label: "View" });
      tools.replaceChildren(keys, views, edges, el("c-iconbutton", { icon: "full", label: "Fit", size: "small", onclick: () => eye.fit() }));
      root.view = eye;
    }
    size.textContent = sizes(model);
  }
  return {
    heard(data) {
      if (data.is === "first" || data.is === "done") {
        models.now = data.model;
        drawn(data.model);
        offer([["now", !of.change ? "3D" : of.old ? "Before" : "After"]]);
        return data.is === "done" ? "done" : true;
      }
      if (data.is === "pair") {
        models.old = data.old;
        models.now = data.now;
        drawn(data.now);
        const a = sizes(data.old), b = sizes(data.now);
        size.textContent = a === b ? b : `${a} → ${b}`;
        offer([["beside", "Side by side"]]);
        return true;
      }
      if (data.over) {
        models.over = data.over;
        if (!data.over.changed) keys.textContent = "The same shape";
        offer([["beside", "Side by side"], ["over", "Overlay"]]);
      }
      return "done";
    },
    show(way) {
      keys.hidden = way !== "over";
      if (way === "beside") eye.show([{ model: models.old, name: "Before" }, { model: models.now, name: "After" }], `${of.name} before and after`);
      else if (way === "over") eye.show([{ model: models.over }], `What changed in ${of.name}`);
      else eye.show([{ model: models.now }], `${of.name} in 3D`);
    },
    leave: () => eye.leave(),
  };
}
