// Photos' own settings, opened from the menu in the header (docs/design/photos.md,
// Settings of Photos): what it does by itself, a switch each
"use strict";

import { el } from "../../kit/dom.js";
import { fail, invoke } from "../../app.js";
import { appSettings, section } from "../appsettings.js";
import { switches } from "./switches.js";

export const photosSettings = appSettings({ app: "photos", label: "Photos", load: async () => {
  const by = switches({ fail, ask: (action) => invoke("photos", { action }) });
  await by.start();
  return by.body.children.length ? section("Done by itself", by.body) : el("div", { className: "empty", text: "Nothing to set yet" });
} });

export const screens = { photosSettings };
