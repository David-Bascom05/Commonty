// Translate's own settings page (docs/design/translator-app.md): the model
// files on this device, and Delete; how fast the voice may speak
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, size } from "../../app.js";
import { appSettings, section, select } from "../appsettings.js";

const ask = (action) => invoke("translate", { action });

export const translateSettings = appSettings({ app: "translate", label: "Translate", load: async () => {
  const rows = el("div");
  const draw = (s) => {
    const here = s.models.here;
    const row = el("c-row", { icon: "translate", title: "Translation files", meta: here ? size(here) : "Not downloaded",
      ...(here ? { action: "Delete", danger: true, confirm: "Delete the files?" } : {}) });
    row.onaction = () => ask({ do: "delete" }).then(draw, fail);
    const speed = select("Voice speed", [["normal", "Normal"], ["faster", "Faster"]], s.choices.faster ? "faster" : "normal",
      (v) => ask({ do: "set", faster: v === "faster" }).then(draw, fail));
    rows.replaceChildren(section("Files on this device", row),
      ...(s.voice.can ? [section("Voice", el("c-row", { icon: "speed", title: "Voice speed", end: speed }))] : []));
  };
  draw(await ask({ do: "state" }));
  return rows;
} });

export const screens = { translateSettings };
