// Translate's own settings page (docs/design/translator-app.md): the model
// files on this device, and Delete
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, size } from "../../app.js";
import { appSettings, section } from "../appsettings.js";

const ask = (action) => invoke("translate", { action });

export const translateSettings = appSettings({ app: "translate", label: "Translate", load: async () => {
  const rows = el("div");
  const draw = (s) => {
    const here = s.models.here;
    const row = el("c-row", { icon: "translate", title: "Translation files", meta: here ? size(here) : "Not downloaded",
      ...(here ? { action: "Delete", danger: true, confirm: "Delete the files?" } : {}) });
    row.onaction = () => ask({ do: "delete" }).then(draw, fail);
    rows.replaceChildren(section("Files on this device", row));
  };
  draw(await ask({ do: "state" }));
  return rows;
} });

export const screens = { translateSettings };
