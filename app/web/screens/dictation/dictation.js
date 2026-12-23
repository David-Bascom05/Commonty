// Dictation (docs/design/dictation.md, The app): an app of its own with a
// left sidebar: Record, Meetings, Notes and Settings. Record is the main
// page (record first, then what was said); Meetings and Notes are the
// library, a small file system of saved texts, sorted and searched at once.
// Settings is a tab in Commonty Settings (screens/settings/dictation.js)
// that comes back here with Back. Everything is text: no audio is shown,
// kept or played here. The record bar takes modes by name, so another
// feature (the Live Translator) adds its own with `addMode`.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, go, fail, toast, when } from "../../app.js";

const ask = (action) => invoke("dictation", { action });

// the modes the record bar offers; others register here (name, label, what it does)
const modes = [
  { key: "dictate", label: "Dictate", hint: "Your words are typed where you were writing" },
  { key: "meeting", label: "Meeting", hint: "A transcript as it happens, your notes beside it, notes after" },
];
export function addMode(mode) {
  if (!modes.some((m) => m.key === mode.key)) modes.push(mode);
}

const SIDE = [
  ["dictation", "Record", "mic"],
  ["dictationMeetings", "Meetings", "film"],
  ["dictationNotes", "Notes", "note"],
];
const newId = () => crypto.randomUUID();

let state = null;
async function loadState() { state = await ask({ do: "state" }); return state; }

function sidebar(here) {
  return el("nav", { className: "dic-side", ariaLabel: "Dictation" },
    ...SIDE.map(([screen, label, ic]) => el("a", { href: "#", className: `dic-nav${screen === here ? " on" : ""}`,
      onclick: (e) => { e.preventDefault(); go(screen); } }, icon(ic, 18), label)),
    el("span", { className: "grow" }),
    el("a", { href: "#", className: "dic-nav", onclick: (e) => { e.preventDefault(); go("settings", { tab: "dictation" }); } }, icon("all", 18), "Settings"));
}

const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

// Record: the big button, the mode, and the last things said
let recording = null;

function recordBar(redraw) {
  let mode = modes[0].key;
  const pick = el("div", { className: "dic-modes", role: "tablist" });
  const button = el("button", { type: "button", className: "dic-rec", ariaLabel: "Record" }, icon("mic", 34));
  const time = el("span", { className: "dic-time", text: "" });
  const hint = el("p", { className: "dic-hint", text: modes[0].hint });
  let tick = null;
  const paint = () => {
    pick.replaceChildren(...modes.map((m) => el("button", { type: "button", role: "tab", ariaSelected: String(m.key === mode),
      className: `dic-mode${m.key === mode ? " on" : ""}`, disabled: !!recording, text: m.label,
      onclick: () => { mode = m.key; hint.textContent = m.hint; paint(); } })));
    button.classList.toggle("live", !!recording);
    button.ariaLabel = recording ? "Stop" : "Record";
    time.textContent = recording ? clock((Date.now() - recording.at) / 1000) : "";
  };
  button.onclick = async () => {
    try {
      if (!recording) {
        const m = modes.find((x) => x.key === mode);
        if (m.start) await m.start(); else await ask({ do: "start", mode });
        recording = { at: Date.now(), mode };
        tick = setInterval(paint, 500);
      } else {
        const m = modes.find((x) => x.key === recording.mode);
        const r = m.stop ? await m.stop() : await ask({ do: "stop" });
        clearInterval(tick); recording = null;
        if (r?.text) toast("Saved");
        redraw();
      }
    } catch (e) { clearInterval(tick); recording = null; fail(e); }
    paint();
  };
  paint();
  const note = el("input", { className: "dic-search", placeholder: "Your own note, at this moment", ariaLabel: "A note", maxLength: 2000,
    onkeydown: async (e) => { if (e.key === "Enter" && note.value.trim() && recording) { try { await ask({ do: "note", text: note.value }); note.value = ""; } catch (x) { fail(x); } } } });
  const bar = el("div", { className: "dic-bar" }, pick, button, time, hint, note);
  const sync = () => { note.hidden = !(recording && recording.mode === "meeting"); };
  const poll = setInterval(() => { if (!bar.isConnected) clearInterval(poll); else sync(); }, 500);
  sync();
  return bar;
}

// the models this device needs, downloaded once (each file hash-checked as it arrives)
function modelsCard(redraw) {
  const card = el("div", { className: "dic-models" });
  let timer = null;
  const paint = async () => {
    try {
      const { models } = await ask({ do: "models" });
      const need = models.filter((m) => !m.ready);
      if (!need.length) { clearInterval(timer); card.replaceChildren(); redraw?.(); return; }
      card.replaceChildren(el("p", { className: "dic-hint", text: "Dictation needs its models on this device. They are checked as they arrive and never leave it." }),
        ...need.map((m) => el("div", { className: "dic-model" },
          el("span", { className: "dic-name", text: `${m.name} · ${(m.size / 1e6).toFixed(0)} MB` }),
          m.got !== null && m.got !== undefined
            ? el("span", { className: "dic-meta", text: `${Math.round((m.got / m.size) * 100)}%` })
            : el("button", { type: "button", className: "dic-new", text: "Download", onclick: async () => { try { await ask({ do: "download", role: m.role }); clearInterval(timer); timer = setInterval(paint, 1000); paint(); } catch (e) { fail(e); } } }))));
    } catch (e) { fail(e); }
  };
  paint();
  card.leave = () => clearInterval(timer);
  return card;
}

function historyRow(r) {
  const row = el("div", { className: "dic-row" },
    el("div", { className: "dic-text" }, el("span", { className: "dic-say", text: r.text }),
      el("span", { className: "dic-meta", text: [when(r.at), r.app, r.lang].filter(Boolean).join(" · ") })),
    el("button", { type: "button", className: "dic-icon", ariaLabel: "Copy", onclick: () => navigator.clipboard?.writeText(r.text).then(() => toast("Copied")).catch(fail) }, icon("copy", 16)),
    el("button", { type: "button", className: "dic-icon", ariaLabel: "Save as a note", onclick: () => saveNote(r) }, icon("note", 16)),
    el("button", { type: "button", className: "dic-icon", ariaLabel: "Delete", onclick: async () => { try { await ask({ do: "deleteHistory", id: r.id }); row.remove(); } catch (e) { fail(e); } } }, icon("trash", 16)));
  return row;
}

async function saveNote(r) {
  try {
    await ask({ do: "put", entry: { id: newId(), kind: "dictation", folder: "", title: r.text.slice(0, 60), text: r.text, created: 0, edited: 0 } });
    toast("Saved to Notes");
  } catch (e) { fail(e); }
}

export const dictation = {
  frame: "app",
  service: "Dictation",
  search: false,
  render() {
    const page = el("div", { className: "dic-page" });
    const list = el("div", { className: "dic-list" });
    const query = el("input", { type: "search", className: "dic-search", placeholder: "Search what you said", ariaLabel: "Search what you said", autocomplete: "off" });
    const load = async () => {
      try {
        const r = await ask({ do: "history", query: query.value.trim() });
        list.replaceChildren(...(r.records.length ? r.records.map(historyRow)
          : [el("p", { className: "dic-empty", text: query.value ? "Nothing found." : "What you dictate shows up here." })]));
      } catch (e) { fail(e); }
    };
    query.addEventListener("input", load);
    const draw = () => {
      page.replaceChildren(sidebar("dictation"), el("main", { className: "dic-main" },
        el("div", { className: "dic-column" }, el("h1", { className: "dic-title", text: "Record" }), modelsCard(), recordBar(draw), query, list)));
      load();
    };
    draw();
    loadState().catch(fail);
    // the global shortcut is held while the app runs (X11 sessions)
    ask({ do: "hotkey" }).catch(() => {});
    return page;
  },
  leave() { if (recording) toast("Still recording", ""); },
};

// Meetings and Notes: the library as a small file system
function library(here, title, kinds, empty) {
  return {
    frame: "app",
    service: "Dictation",
    search: false,
    render() {
      const page = el("div", { className: "dic-page" });
      let folder = "";
      let sort = "newest";
      let open = null;
      const body = el("div", { className: "dic-column" });
      const query = el("input", { type: "search", className: "dic-search", placeholder: `Search ${title.toLowerCase()}`, ariaLabel: `Search ${title.toLowerCase()}`, autocomplete: "off" });
      const sorter = el("select", { className: "dic-select", ariaLabel: "Sort", onchange: () => { sort = sorter.value; load(); } },
        ...[["newest", "Newest"], ["oldest", "Oldest"], ["edited", "Last edited"], ["title", "Title"]].map(([v, l]) => el("option", { value: v, text: l })));
      const crumbs = () => el("div", { className: "dic-crumbs" },
        el("button", { type: "button", className: "dic-crumb", text: title, onclick: () => { folder = ""; load(); } }),
        ...folder.split("/").filter(Boolean).map((p, i, all) => el("button", { type: "button", className: "dic-crumb", text: p,
          onclick: () => { folder = all.slice(0, i + 1).join("/"); load(); } })));
      const entryRow = (e) => el("button", { type: "button", className: "dic-file", onclick: () => { open = e; draw(); } },
        icon(e.kind === "meeting" ? "film" : "note", 18),
        el("span", { className: "dic-name", text: e.title || "Untitled" }),
        el("span", { className: "dic-meta", text: when(e.edited) }));
      const draw = () => { page.replaceChildren(sidebar(here), el("main", { className: "dic-main" }, body)); };
      async function load() {
        try {
          const q = query.value.trim();
          const r = await ask({ do: "library", folder, sort, query: q, kinds });
          if (open) { body.replaceChildren(editor()); return; }
          body.replaceChildren(el("h1", { className: "dic-title", text: title }),
            el("div", { className: "dic-tools" }, query, sorter,
              el("button", { type: "button", className: "dic-new", text: "New note", onclick: () => { open = { id: newId(), kind: kinds.includes("meeting") ? "meeting" : "dictation", folder, title: "", text: "", created: 0, edited: 0 }; draw(); load(); } })),
            q ? null : crumbs(),
            ...(r.folders ?? []).map((f) => el("button", { type: "button", className: "dic-file", onclick: () => { folder = folder ? `${folder}/${f}` : f; load(); } }, icon("folder", 18), el("span", { className: "dic-name", text: f }))),
            ...(r.entries.length ? r.entries.map(entryRow) : (r.folders?.length ? [] : [el("p", { className: "dic-empty", text: q ? "Nothing found." : empty })])));
        } catch (e) { fail(e); }
      }
      function editor() {
        const e = open;
        const name = el("input", { className: "dic-name-edit", value: e.title, placeholder: "Title", ariaLabel: "Title", maxLength: 200 });
        const text = el("textarea", { className: "dic-edit", value: e.text, ariaLabel: "Text", spellcheck: true });
        const save = async () => {
          try { const r = await ask({ do: "put", entry: { ...e, title: name.value, text: text.value } }); open = r.entry; toast("Saved"); } catch (x) { fail(x); }
        };
        return el("div", { className: "dic-doc" },
          el("div", { className: "dic-tools" },
            el("button", { type: "button", className: "dic-crumb", onclick: () => { open = null; load(); } }, icon("back", 16), title),
            el("span", { className: "grow" }),
            el("button", { type: "button", className: "dic-icon", ariaLabel: "Copy", onclick: () => navigator.clipboard?.writeText(text.value).then(() => toast("Copied")).catch(fail) }, icon("copy", 16)),
            el("button", { type: "button", className: "dic-icon", ariaLabel: "Delete", onclick: () => confirmPopup({ title: "Delete this?", text: "It is gone from every device.", yes: "Delete",
              onyes: async () => { try { await ask({ do: "remove", id: e.id }); open = null; load(); } catch (x) { fail(x); throw x; } } }) }, icon("trash", 16)),
            el("button", { type: "button", className: "dic-new", text: "Save", onclick: save })),
          name, text);
      }
      query.addEventListener("input", () => { open = null; load(); });
      draw(); load();
      return page;
    },
  };
}

export const dictationMeetings = library("dictationMeetings", "Meetings", ["meeting"], "Meetings you record show up here, with the notes you wrote.");
export const dictationNotes = library("dictationNotes", "Notes", ["dictation", "transcript"], "Texts you save from what you said show up here.");

export const screens = { dictation, dictationMeetings, dictationNotes };
