// The switch in Adjust for how a camera's raw file is developed (rawlook.js)
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { lookOfRaw, toolsOfRaw } from "./rawlook.js";

// `saved()`: the edit as it is saved; `ready` once it can be developed here
export function rawLook(ed, saved, ready) {
  let on = false;
  return {
    opened(media) {
      if (media === 2) invoke("photos", { action: { do: "shot", id: ed.id } }).then((s) => { on = Boolean(s.raw) && s.raw !== "unread"; if (on) ready(); }, () => { /* the file is out of reach: nothing to develop */ });
    },
    tools: () => on ? toolsOfRaw(ed.recipe, saved()) : ed.recipe.tools,
    controls: () => on ? [el("i", { className: "ph-ed-line" }), el("label", { className: "ph-raw-look" }, el("span", { text: "Camera look" }), el("c-toggle", { label: "Camera look", checked: lookOfRaw(ed.recipe, saved()) === "camera",
      onchange: (e) => { ed.use("raw", { look: e.detail ? "camera" : "plain" }); ed.done(); } }))] : [],
  };
}
