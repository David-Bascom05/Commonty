// Pages' own settings page (docs/design/pages.md), opened from Pages' side bar, with a way
// back to Pages: choices that are the same on every device of the account. Moved out of
// Commonty's Settings.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, status, toast } from "../../app.js";
import { noteSwitches } from "../../shared/notify/switches.js";
import * as kept from "../../here.js";
import { exportAll } from "./export.js";
import { appSettings, section, toggle } from "../appsettings.js";

const ask = (action) => invoke("pages", { action });

export const pagesSettings = appSettings({ app: "pages", label: "Pages", load: async () => {
  const p = await ask({ do: "prefs_read" });
  const save = (change) => { Object.assign(p, change); ask({ do: "prefs", ...change }).catch(fail); };
  return [
    section("Opening", el("c-row", { icon: "file", title: "Open where I left off", meta: "Otherwise Pages opens on your first page",
      end: toggle("Open where I left off", p.resume !== false, (on) => save({ resume: on })) })),
    section("Typing", el("c-row", { icon: "code", title: "Markdown shortcuts", meta: "# for a heading, - for a list, [] for a to-do",
      end: toggle("Markdown shortcuts", p.shortcuts !== false, (on) => save({ shortcuts: on })) })),
    section("Notifications", noteSwitches({ app: "pages", kinds: [["mentioned", "Mentions of you in comments"]], settings: status?.settings ?? {}, set: (name, value) => invoke("set_setting", { name, value }).catch((e) => { fail(e); throw e; }) })),
    section("Export", el("c-row", { icon: "file", title: "All pages", meta: "One zip, with their pictures and files",
      end: el("c-button", { label: "Export", size: "small", variant: "quiet", onclick: () => exportAll({ ask, fail, toast }) }) })),
    section("On this device", el("c-row", { icon: "laptop", title: "Pictures and files in your pages", meta: "The words are always here",
      end: kept.button([{ app: "pages", id: "all", title: "All pages" }], { small: true }) })),
  ];
} });

export const screens = { pagesSettings };
