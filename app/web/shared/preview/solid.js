// 3D files in the frame (open.js): a part, or a part before and after.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { menuButton } from "../../kit/menu.js";
import "../../kit/button.js";
import "../../kit/iconbutton.js";
import { side } from "./side.js";
import { tree } from "./tree.js";
import { view3d, NoPicture, FACES } from "./view3d.js";
import { sizes, told } from "./words.js";

const LONGEST = 20_000; // ms its reader may take to draw some of the parts

adopt("preview-3d", `
.pv-3d { position: relative; height: clamp(300px, calc(100vh - 330px), 900px); background: linear-gradient(var(--paper), var(--ground)); }
.pv.change .pv-3d { height: clamp(300px, 56vh, 640px); }
.pv-canvas { display: block; width: 100%; height: 100%; touch-action: none; cursor: grab; outline-offset: -2px; }
.pv-canvas.held { cursor: grabbing; }
.pv-cube { position: absolute; top: var(--s1); right: var(--s1); width: 92px; height: 92px; }
@media (max-width: 640px) { .pv-3d, .pv.change .pv-3d { height: min(62vh, 460px); } }
`);

export function make({ of, root, body, size, tools, offer, ask, plainly }) {
  // an OBJ file has no units
  const unit = of.kind === "obj" ? "" : "mm";
  let eye;
  // the first of these in a browser takes it a moment: made while the file is read
  try { eye = view3d({ gone: plainly }); } catch (e) { throw e instanceof NoPicture ? Object.assign(e, { said: "This device can't draw 3D here." }) : e; }
  const models = {}, by = side(eye.root);
  // the parts of an assembly, to be shown and hidden; its reader stays for that
  let said = false; // what is said of the change, and not only marked in the overlay
  let parts = null, late = 0, asked = 0;
  const hide = (hidden) => {
    clearTimeout(late);
    late = setTimeout(() => plainly("This file takes too long to draw."), LONGEST);
    ask({ hidden, no: ++asked });
  };
  const marks = [el("span", { className: "pv-key", text: "Added" }), el("span", { className: "pv-key gone", text: "Removed" })], words = el("span");
  const keys = el("span", { className: "pv-keys", hidden: true }, ...marks, words);
  function drawn(model) {
    if (!eye.root.isConnected) {
      body.replaceChildren(by.root);
      const edges = el("c-iconbutton", { icon: "cube", label: "Edges", size: "small", pressed: true, onclick: () => { eye.edges = !eye.edges; edges.pressed = eye.edges; } });
      const views = menuButton(el("c-button", { label: "View", variant: "quiet", size: "small" }), () => [...FACES.map(([label, from]) => ({ label, onpick: () => eye.from(from) })), "-", { label: "Corner", onpick: () => eye.from([1, -1, 1]) }], { label: "View" });
      tools.replaceChildren(keys, views, edges, el("c-iconbutton", { icon: "full", label: "Fit", size: "small", onclick: () => eye.fit() }), parts = el("span"));
      root.view = eye;
    }
    size.textContent = sizes(model, unit);
  }
  return {
    get asks() { return !!by.list.childElementCount; },
    heard(data) {
      // only the last asked for: an earlier one is what is shown no more
      if (data.is === "some") {
        if (data.no !== asked) return "done";
        clearTimeout(late);
        models.some = data.model;
        eye.show([{ model: data.model ?? models.now }], `${of.name} in 3D`);
        return "done";
      }
      if (data.is === "first" || data.is === "done") {
        models.now = data.model;
        drawn(data.model);
        if (data.left) size.textContent += `, ${data.left} ${data.left === 1 ? "part" : "parts"} not shown`;
        if (data.tree) {
          by.list.ariaLabel = "Parts";
          tree(by.list, data.tree, hide);
          parts.replaceWith(by.button("Parts"));
          by.fits();
        }
        offer([["now", !of.change ? "3D" : of.old ? "Before" : "After"]]);
        return data.is === "done" ? "done" : true;
      }
      if (data.is === "pair") {
        models.old = data.old;
        models.now = data.now;
        drawn(data.now);
        const a = sizes(data.old, unit), b = sizes(data.now, unit);
        size.textContent = a === b ? b : `${a} → ${b}`;
        offer([["beside", "Side by side"]]);
        return true;
      }
      if (data.over) {
        models.over = data.over;
        words.textContent = told(data.said, unit);
        words.hidden = !words.textContent;
        for (const m of marks) m.hidden = !data.said.changed;
        said = !data.said.changed;
        keys.hidden = !said;
        offer([["beside", "Side by side"], ["over", "Overlay"]]);
      }
      return "done";
    },
    show(way) {
      keys.hidden = way !== "over" && !said;
      if (way === "beside") eye.show([{ model: models.old, name: "Before" }, { model: models.now, name: "After" }], `${of.name} before and after`);
      else if (way === "over") eye.show([{ model: models.over }], `What changed in ${of.name}`);
      else eye.show([{ model: models.some ?? models.now }], `${of.name} in 3D`);
    },
    leave() { clearTimeout(late); by.leave(); eye.leave(); for (const k of Object.keys(models)) delete models[k]; },
  };
}
