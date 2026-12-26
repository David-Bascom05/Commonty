// Settings, Movies (docs/design/movies.md): posters and details from TMDB,
// subtitles and downloads. The choices are the person's, kept in their own
// storage, the same on every device; downloads are this device's
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, size, toast } from "../../app.js";
import { currentSpace } from "../../space.js";

const ask = (action) => invoke("movies", { action: { space: null, ...action } });

function section(title, body) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body);
}

// the languages offered, by the codes video files name them with
const LANGUAGES = ["eng", "fre", "ger", "spa", "ita", "por", "dut", "swe", "nor", "dan", "fin", "pol", "rus", "chi", "jpn", "kor", "ara", "hin", "tur", "gre", "heb"];
function langName(code) {
  try { return new Intl.DisplayNames([navigator.language], { type: "language" }).of(code) || code; } catch { return code; }
}

function select(label, options, value, change) {
  return el("c-select", { bare: true, size: "small", label, value, onchange: (e) => change(e.detail), options: options.map(([v, words]) => ({ value: v, label: words })) });
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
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
      const back = el("button", { type: "button", className: "act", text: "Restore", ariaLabel: `Restore ${t.name}` });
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

export function moviesTab() {
  const body = el("div", { className: "tab movies-tab" }, el("div", { className: "empty", text: "Loading…" }));
  ask({ do: "open" }).then((l) => {
    const p = { language: l.subtitles?.language ?? "", size: l.subtitles?.size || "medium", lookup: l.lookup !== false,
      autoRemove: Boolean(l.downloads?.autoRemove), ahead: l.downloads?.ahead || 2 };
    const save = (change) => { Object.assign(p, change); ask({ do: "prefs", ...change }).catch(fail); };
    const langs = LANGUAGES.includes(p.language) || !p.language ? LANGUAGES : [p.language, ...LANGUAGES];
    const held = Object.values(l.downloads?.videos ?? {}).length;
    const here = el("c-row", { icon: "laptop", title: "On this device", meta: held ? `${held} video${held === 1 ? "" : "s"}` : "Nothing downloaded" });
    body.replaceChildren(
      section("Posters and details", el("div", { className: "card rows" },
        el("c-row", { icon: "film", title: "Look up posters and details", meta: "Asks TMDB with a title and its year only",
          end: toggle("Look up posters and details", p.lookup, (on) => save({ lookup: on })) }))),
      section("Subtitles", el("div", { className: "card rows" },
        el("c-row", { icon: "file", title: "Language", end: select("Subtitle language",
          [["", "Off"], ...langs.map((c) => [c, langName(c)])], p.language, (v) => save({ language: v, size: p.size })) }),
        el("c-row", { icon: "file", title: "Size", end: select("Subtitle size",
          [["small", "Small"], ["medium", "Medium"], ["large", "Large"]], p.size, (v) => save({ language: p.language, size: v })) }))),
      section("Downloads", el("div", { className: "card rows" },
        el("c-row", { icon: "down", title: "Remove once watched", meta: "And download the next episodes",
          end: toggle("Remove once watched", p.autoRemove, (on) => save({ autoRemove: on, ahead: p.ahead })) }),
        el("c-row", { icon: "down", title: "Episodes kept ahead", end: select("Episodes kept ahead",
          [1, 2, 3, 4, 5, 8, 10].map((n) => [String(n), String(n)]), String(p.ahead), (v) => save({ autoRemove: p.autoRemove, ahead: Number(v) })) }),
        here)),
      section("Trash", trash()));
    ask({ do: "downloads" }).then((d) => {
      if (d.videos.length) here.update({ meta: `${d.videos.length} video${d.videos.length === 1 ? "" : "s"} · ${size(d.bytes)}` });
    }).catch(() => {});
  }).catch((e) => { body.replaceChildren(el("div", { className: "empty", text: "Movies could not be read" })); fail(e); });
  return body;
}
