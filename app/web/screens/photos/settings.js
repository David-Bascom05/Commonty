// Photos' own settings, opened from the menu in the header (docs/design/photos.md,
// Settings of Photos): what it does by itself, a switch each,
// and the way to have all of it as files
"use strict";

import { el } from "../../kit/dom.js";
import { fail, go, invoke } from "../../app.js";
import { appSettings, section } from "../appsettings.js";
import { onPhone } from "./phone.js";
import { switches } from "./switches.js";

export const photosSettings = appSettings({ app: "photos", label: "Photos", load: async () => {
  const by = switches({ fail, ask: (action) => invoke("photos", { action }) });
  await by.start();
  return [
    by.body.children.length ? section("Done by itself", by.body) : null,
    onPhone() ? null : section("Export", el("c-row", { icon: "down", title: "Your photos as ordinary files", meta: "In zips", action: "Export", onaction: () => go("photoExport") })),
  ];
} });

export const screens = { photosSettings };
