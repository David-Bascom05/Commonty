// Photos' own settings, opened from the menu in the header (docs/design/photos.md,
// Settings of Photos): what it does by itself, a switch each,
// and what is never to be in a memory again
"use strict";

import { fail, invoke } from "../../app.js";
import { appSettings, section } from "../appsettings.js";
import { awayList } from "./memories.js";
import { switches } from "./switches.js";

export const photosSettings = appSettings({ app: "photos", label: "Photos", load: async () => {
  const by = switches({ fail, ask: (action) => invoke("photos", { action }) });
  const away = awayList();
  await Promise.all([by.start(), away.start()]);
  return [section("Done by itself", by.body), away.list];
} });

export const screens = { photosSettings };
