// Movies' own settings page (docs/design/movies.md), opened from Movies' head, with
// a way back to Movies: posters and details from TMDB, subtitles and downloads.
// The choices are the person's, kept in their own storage, the same on every
// device; downloads are this device's. Moved out of Commonty's Settings.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, size, toast } from "../../app.js";
import { currentSpace, inOrg } from "../../space.js";
import * as kept from "../../here.js";
import { appSettings, section, toggle, select } from "../appsettings.js";

const ask = (action) => invoke("movies", { action: { space: null, ...action } });

// the languages offered, by the codes video files name them with
const LANGUAGES = ["eng", "fre", "ger", "spa", "ita", "por", "dut", "swe", "nor", "dan", "fin", "pol", "rus", "chi", "jpn", "kor", "ara", "hin", "tur", "gre", "heb"];
function langName(code) {
  try { return new Intl.DisplayNames([navigator.language], { type: "language" }).of(code) || code; } catch { return code; }
}

// what was removed from the library the header shows, each with Restore
function trash() {
  const space = currentSpace()?.id ?? null;
  const rows = el("div", { className: "card rows movies-trash" });
  const none = () => rows.replaceChildren(el("c-row", { icon: "trash", title: "Trash is empty" }));
  const day = (s) => new Date(s * 1000).toLocaleDateString([], { day: "numeric", month: "short", year: "numeric" });
  ask({ space, do: "trashed" }).then(({ titles }) => {
    if (!titles.length) { none(); return; }
    rows.replaceChildren(...titles.map((t) => {
      const back = el("c-button", { label: "Restore", variant: "secondary", size: "small" });
      const row = el("c-row", { icon: "film", title: t.year ? `${t.name} (${t.year})` : t.name, meta: `Removed ${day(t.trashed)}`, end: back });
      back.addEventListener("click", () => {
        back.disabled = true;
        ask({ space, do: "restore", id: t.id }).then(() => { row.remove(); if (!rows.children.length) none(); toast(`${t.name} restored`); }, (e) => { back.disabled = false; fail(e); });
      });
      return row;
    }));
  }).catch((e) => { rows.replaceChildren(el("c-row", { icon: "trash", title: "Trash could not be read" })); fail(e); });
  return rows;
}

export const moviesSettings = appSettings({ app: "movies", label: "Movies", load: async () => {
  const l = await ask({ do: "open" });
  const p = { language: l.subtitles?.language ?? "", size: l.subtitles?.size || "medium", lookup: l.lookup !== false,
    autoRemove: Boolean(l.downloads?.autoRemove), ahead: l.downloads?.ahead || 2 };
  const save = (change) => { Object.assign(p, change); ask({ do: "prefs", ...change }).catch(fail); };
  const langs = LANGUAGES.includes(p.language) || ["", "off"].includes(p.language) ? LANGUAGES : [p.language, ...LANGUAGES];
  const said = (n, word, bytes) => (n ? `${n} ${word}${n === 1 ? "" : "s"}${bytes ? ` · ${size(bytes)}` : ""}` : "Nothing downloaded");
  const here = el("c-row", { icon: "laptop", title: "On this device", meta: said(inOrg() ? Object.values(l.downloads?.videos ?? {}).length : 0, "video") });
  // the person's own are kept as every app keeps things, each a film or a season
  // (its files are not videos alone: subtitles too); a family's by Movies
  const count = inOrg()
    ? ask({ do: "downloads" }).then((d) => said(d.videos.length, "video", d.bytes))
    : kept.read().then(() => { const mine = kept.kept().things.filter((t) => t.app === "movies"); return said(mine.length, "download", mine.reduce((n, t) => n + (t.have ?? 0), 0)); });
  count.then((meta) => here.update({ meta })).catch(() => {}); // the row stands without its size
  return [
    section("Posters and details", el("c-row", { icon: "film", title: "Look up posters and details", meta: "Asks TMDB with a title and its year only",
      end: toggle("Look up posters and details", p.lookup, (on) => save({ lookup: on })) })),
    section("Subtitles",
      el("c-row", { icon: "cc", title: "Language", end: select("Subtitle language",
        [["", "Automatic"], ["off", "Off"], ...langs.map((c) => [c, langName(c)])], p.language, (v) => save({ language: v, size: p.size })) }),
      el("c-row", { icon: "text", title: "Size", end: select("Subtitle size",
        [["small", "Small"], ["medium", "Medium"], ["large", "Large"]], p.size, (v) => save({ language: p.language, size: v })) })),
    section("Downloads",
      el("c-row", { icon: "download", title: "Remove once watched", meta: "And download the next episodes",
        end: toggle("Remove once watched", p.autoRemove, (on) => save({ autoRemove: on, ahead: p.ahead })) }),
      el("c-row", { icon: "download", title: "Episodes kept ahead", end: select("Episodes kept ahead",
        [1, 2, 3, 4, 5, 8, 10].map((n) => [String(n), String(n)]), String(p.ahead), (v) => save({ autoRemove: p.autoRemove, ahead: Number(v) })) }),
      here),
    el("section", { className: "sect" }, el("h2", { text: "Trash" }), trash()),
  ];
} });

export const screens = { moviesSettings };
