// Translate's own settings page (docs/design/translator-app.md): the model
// files on this device, and Delete; how fast the voice may speak
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, size } from "../../app.js";
import { appSettings, section, select } from "../appsettings.js";

const ask = (action) => invoke("translate", { action });

export const translateSettings = appSettings({ app: "translate", label: "Translate", load: async () => {
  let shown = [];
  const draw = (s) => {
    const here = s.models.here;
    const row = el("c-row", { icon: "translate", title: "Translation files", meta: here ? size(here) : "Not downloaded",
      ...(here ? { action: "Delete", danger: true, confirm: "Delete the files?" } : {}) });
    row.onaction = () => ask({ do: "delete" }).then(draw, fail);
    const speed = select("Voice speed", [["normal", "Normal"], ["faster", "Faster"]], s.choices.faster ? "faster" : "normal",
      (v) => ask({ do: "set", faster: v === "faster" }).then(draw, fail));
    const next = [section("Files on this device", row),
      ...(s.voice.can ? [section("Voice", el("c-row", { icon: "speed", title: "Voice speed", end: speed }))] : [])];
    // where they stand on the page, each a section of it
    shown[0]?.before(...next);
    for (const was of shown) was.remove();
    shown = next;
  };
  draw(await ask({ do: "state" }));
  return shown;
} });

export const screens = { translateSettings };
