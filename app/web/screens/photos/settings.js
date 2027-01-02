// Photos' own settings, opened from the menu in the header (docs/design/photos.md,
// Settings of Photos): what it does by itself, a switch each,
// what was put away from memories, what it tells of, and the way to have all of
// it as files
"use strict";

import { el } from "../../kit/dom.js";
import { fail, go, invoke, refresh, settingsWrite, status } from "../../app.js";
import { noteSwitches } from "../../shared/notify/switches.js";
import { appSettings, block, section } from "../appsettings.js";
import { lookedAt } from "./bylook.js";
import { awayList } from "./memories.js";
import { peopleModel } from "./peoplemodel.js";
import { onPhone } from "./phone.js";
import { selectModel } from "./selectmodel.js";
import { switches } from "./switches.js";

export const photosSettings = appSettings({ app: "photos", label: "Photos", load: async () => {
  const ask = (action) => invoke("photos", { action });
  const faces = peopleModel({ card: section, ask, fail });
  const things = selectModel({ card: section, ask, fail });
  const looked = lookedAt({ ask, fail });
  const by = switches({ fail, ask: (action) => ask(action).finally(() => { faces.read(); looked.read(); }) });
  const away = awayList();
  await Promise.all([by.start(), away.start(), things.read()]); // (the switches ask for the model too)
  return [by.body.children.length ? section("Done by itself", by.body, looked.line) : null, faces.card, things.card, away.list,
    block("News from shared albums", noteSwitches({ app: "photos", settings: status?.settings ?? {},
      set: (name, value) => settingsWrite(() => invoke("set_setting", { name, value })).then(refresh, (e) => { fail(e); throw e; }) })),
    onPhone() ? null : section("Export", el("c-row", { icon: "down", title: "Your photos as ordinary files", meta: "In zips", action: "Export", onaction: () => go("photoExport") }))];
} });

export const screens = { photosSettings };
